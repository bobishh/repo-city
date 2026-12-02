//! Lazily loads catalogued Tree-sitter grammars and keeps verified artifacts on disk.
use super::{Kind, Span};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    cell::RefCell,
    collections::HashMap,
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, mpsc},
    time::{Duration, Instant},
};
use tree_sitter::wasmtime::Engine;
use tree_sitter::{Language, Parser, Query, QueryCursor, StreamingIterator, WasmStore};

const CATALOG: &str =
    "https://raw.githubusercontent.com/bobishh/repo-city/main/config/syntax-grammars.json";
const BUNDLED: &str = include_str!("../../../../config/syntax-grammars.json");
const CATALOG_LIMIT: usize = 256 * 1024;
const GRAMMAR_LIMIT: usize = 16 * 1024 * 1024;
const RETRY_DELAY: Duration = Duration::from_secs(60);

static REGISTRY: OnceLock<Registry> = OnceLock::new();
static ENGINE: OnceLock<Engine> = OnceLock::new();
static CACHE_PATH: OnceLock<PathBuf> = OnceLock::new();
thread_local! {
    static PARSER: RefCell<Option<Parser>> = const { RefCell::new(None) };
}

#[derive(Deserialize)]
struct Catalog {
    schema: u32,
    grammars: HashMap<String, Entry>,
}

#[derive(Deserialize)]
struct Entry {
    name: String,
    url: String,
    sha256: String,
    highlights: String,
}

impl Catalog {
    fn parse(bytes: &[u8]) -> Option<Self> {
        let catalog: Self = serde_json::from_slice(bytes).ok()?;
        (catalog.schema == 1).then_some(catalog)
    }
}

impl Entry {
    fn valid(&self) -> bool {
        !self.name.is_empty()
            && self
                .name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
            && self.url.starts_with("https://github.com/")
            && self.url.contains("/releases/download/")
            && self.sha256.len() == 64
            && self.sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
    }
}

struct Grammar {
    language: Language,
    highlights: Query,
}

impl Grammar {
    fn load(entry: &Entry, bytes: &[u8]) -> Result<Self, String> {
        let mut store = WasmStore::new(ENGINE.get_or_init(Engine::default))
            .map_err(|error| error.to_string())?;
        let language = store
            .load_language(&entry.name, bytes)
            .map_err(|error| error.to_string())?;
        let highlights =
            Query::new(&language, &entry.highlights).map_err(|error| error.to_string())?;
        Ok(Self {
            language,
            highlights,
        })
    }
}

enum State {
    Pending,
    Ready(Arc<Grammar>),
    Unavailable(Instant),
}

struct Registry {
    requests: mpsc::SyncSender<String>,
    states: Arc<Mutex<HashMap<String, State>>>,
}

impl Registry {
    fn start(cache: PathBuf) -> Self {
        let (requests, incoming) = mpsc::sync_channel::<String>(16);
        let states = Arc::new(Mutex::new(HashMap::new()));
        let published = states.clone();
        let _ = std::thread::Builder::new()
            .name("syntax-grammars".into())
            .spawn(move || {
                let mut loader = Loader::new(cache);
                while let Ok(extension) = incoming.recv() {
                    let next = match loader.load(&extension) {
                        Some(grammar) => State::Ready(Arc::new(grammar)),
                        None => State::Unavailable(Instant::now() + RETRY_DELAY),
                    };
                    let Ok(mut states) = published.lock() else {
                        break;
                    };
                    states.insert(extension, next);
                }
            });
        Self { requests, states }
    }

    fn find(&self, extension: &str, request: bool) -> Option<Arc<Grammar>> {
        let mut states = self.states.lock().ok()?;
        match states.get(extension) {
            Some(State::Ready(grammar)) => return Some(grammar.clone()),
            Some(State::Pending) => return None,
            Some(State::Unavailable(retry)) if Instant::now() < *retry => return None,
            _ => {}
        }
        if request && self.requests.try_send(extension.into()).is_ok() {
            states.insert(extension.into(), State::Pending);
        }
        None
    }
}

pub(super) fn configure(cache: PathBuf) {
    CACHE_PATH.get_or_init(|| cache.clone());
    REGISTRY.get_or_init(|| Registry::start(cache));
}

fn grammar(path: &str, request: bool) -> Option<Arc<Grammar>> {
    let registry = REGISTRY.get()?;
    let extension = Path::new(path).extension()?.to_str()?;
    if extension.len() > 24 || !extension.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        return None;
    }
    registry.find(&extension.to_ascii_lowercase(), request)
}

pub(super) fn generation(path: &str) -> u32 {
    u32::from(grammar(path, false).is_some())
}

pub(super) fn highlight(path: &str, source: &str) -> Option<Vec<Span>> {
    let grammar = grammar(path, true)?;
    with_wasm_tree(&grammar.language, source, |tree| {
        let mut cursor = QueryCursor::new();
        let mut captures =
            cursor.captures(&grammar.highlights, tree.root_node(), source.as_bytes());
        let mut spans = Vec::new();
        while let Some((matched, index)) = captures.next() {
            let capture = matched.captures[*index];
            let name = grammar.highlights.capture_names()[capture.index as usize];
            let kind = match name.split('.').next().unwrap_or_default() {
                "comment" => Kind::Comment,
                "string" => Kind::String,
                "number" => Kind::Number,
                "type" => Kind::Type,
                "keyword" => Kind::Keyword,
                "function" => Kind::Function,
                _ => continue,
            };
            spans.push(Span {
                bytes: capture.node.byte_range(),
                kind,
            });
        }
        spans.sort_by_key(|span| (span.bytes.start, std::cmp::Reverse(span.bytes.end)));
        let mut end = 0;
        spans.retain(|span| {
            let retain = span.bytes.start >= end && !span.bytes.is_empty();
            if retain {
                end = span.bytes.end;
            }
            retain
        });
        spans
    })
}

pub(crate) fn with_wasm_tree<T>(
    language: &Language,
    source: &str,
    read: impl FnOnce(&tree_sitter::Tree) -> T,
) -> Option<T> {
    PARSER.with_borrow_mut(|slot| {
        if slot.is_none() {
            let mut parser = Parser::new();
            let store = WasmStore::new(ENGINE.get()?).ok()?;
            parser.set_wasm_store(store).ok()?;
            *slot = Some(parser);
        }
        let parser = slot.as_mut()?;
        parser.set_language(language).ok()?;
        let tree = parser.parse(source, None)?;
        Some(read(&tree))
    })
}

pub(crate) fn connection_catalog(url: &str) -> Option<Vec<u8>> {
    let path = CACHE_PATH.get()?.join("connection-catalog-v1.json");
    match fetch(&agent(), url, CATALOG_LIMIT) {
        Ok(bytes) if serde_json::from_slice::<serde_json::Value>(&bytes).is_ok() => {
            let _ = write_cache(&path, &bytes);
            Some(bytes)
        }
        _ => read_limited(File::open(path).ok()?, CATALOG_LIMIT).ok(),
    }
}

pub(crate) fn connection_language(name: &str, url: &str, digest: &str) -> Result<Language, String> {
    static LANGUAGES: OnceLock<Mutex<HashMap<(String, String), Language>>> = OnceLock::new();
    if name.is_empty()
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        || digest.len() != 64
        || !digest.bytes().all(|byte| byte.is_ascii_hexdigit())
        || !(url.starts_with("https://cdn.jsdelivr.net/npm/")
            || url.starts_with("https://raw.githubusercontent.com/"))
    {
        return Err("Invalid connection grammar catalog entry".into());
    }
    let key = (name.to_owned(), digest.to_owned());
    let mut languages = LANGUAGES
        .get_or_init(Mutex::default)
        .lock()
        .map_err(|error| error.to_string())?;
    if let Some(language) = languages.get(&key) {
        return Ok(language.clone());
    }
    let cache = CACHE_PATH
        .get()
        .ok_or("Connection grammar cache is unavailable")?;
    let path = cache.join(format!("{name}-{digest}.wasm"));
    let bytes = grammar_bytes(&path, digest, || fetch(&agent(), url, GRAMMAR_LIMIT))?;
    let mut store =
        WasmStore::new(ENGINE.get_or_init(Engine::default)).map_err(|error| error.to_string())?;
    let language = store
        .load_language(name, &bytes)
        .map_err(|error| error.to_string())?;
    languages.insert(key, language.clone());
    Ok(language)
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(8))
        .user_agent("Repo City syntax")
        .build()
}

struct Loader {
    cache: PathBuf,
    catalog: Catalog,
    checked: Option<Instant>,
    agent: ureq::Agent,
}

impl Loader {
    fn new(cache: PathBuf) -> Self {
        let catalog = File::open(cache.join("catalog-v1.json"))
            .ok()
            .and_then(|file| read_limited(file, CATALOG_LIMIT).ok())
            .and_then(|bytes| Catalog::parse(&bytes))
            .or_else(|| Catalog::parse(BUNDLED.as_bytes()))
            .expect("bundled grammar catalog");
        let agent = agent();
        Self {
            cache,
            catalog,
            checked: None,
            agent,
        }
    }

    fn entry(&self, extension: &str) -> Option<&Entry> {
        self.catalog
            .grammars
            .get(extension)
            .filter(|entry| entry.valid())
    }

    fn load(&mut self, extension: &str) -> Option<Grammar> {
        if let Some(entry) = self.entry(extension)
            && let Ok(bytes) = cached_grammar(&self.grammar_path(entry), &entry.sha256)
            && let Ok(grammar) = Grammar::load(entry, &bytes)
        {
            return Some(grammar);
        }
        if self
            .checked
            .is_none_or(|checked| checked.elapsed() >= RETRY_DELAY)
        {
            if let Ok(bytes) = fetch(&self.agent, CATALOG, CATALOG_LIMIT)
                && let Some(catalog) = Catalog::parse(&bytes)
            {
                let _ = write_cache(&self.cache.join("catalog-v1.json"), &bytes);
                self.catalog = catalog;
            }
            self.checked = Some(Instant::now());
        }
        let entry = self.entry(extension)?;
        let path = self.grammar_path(entry);
        let bytes = grammar_bytes(&path, &entry.sha256, || {
            fetch(&self.agent, &entry.url, GRAMMAR_LIMIT)
        })
        .ok()?;
        Grammar::load(entry, &bytes).ok()
    }

    fn grammar_path(&self, entry: &Entry) -> PathBuf {
        self.cache
            .join(format!("{}-{}.wasm", entry.name, entry.sha256))
    }
}

fn fetch(agent: &ureq::Agent, url: &str, limit: usize) -> Result<Vec<u8>, String> {
    let response = agent.get(url).call().map_err(|error| error.to_string())?;
    read_limited(response.into_reader(), limit)
}

fn read_limited(reader: impl Read, limit: usize) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    reader
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() > limit {
        return Err("Syntax resource exceeds its size limit".into());
    }
    Ok(bytes)
}

fn verify(bytes: &[u8], sha256: &str) -> Result<(), String> {
    if format!("{:x}", Sha256::digest(bytes)) == sha256 {
        Ok(())
    } else {
        Err("Syntax grammar checksum mismatch".into())
    }
}

fn cached_grammar(path: &Path, sha256: &str) -> Result<Vec<u8>, String> {
    let file = File::open(path).map_err(|error| error.to_string())?;
    let bytes = read_limited(file, GRAMMAR_LIMIT)?;
    verify(&bytes, sha256)?;
    Ok(bytes)
}

fn grammar_bytes(
    path: &Path,
    sha256: &str,
    download: impl FnOnce() -> Result<Vec<u8>, String>,
) -> Result<Vec<u8>, String> {
    if let Ok(bytes) = cached_grammar(path, sha256) {
        return Ok(bytes);
    }
    let bytes = download()?;
    verify(&bytes, sha256)?;
    let _ = write_cache(path, &bytes);
    Ok(bytes)
}

fn write_cache(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path.parent().expect("cache destination has a parent");
    fs::create_dir_all(parent)?;
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    temporary.write_all(bytes)?;
    temporary.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grammar_cache_reuses_verified_bytes_and_rejects_a_mismatched_download() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("swift.wasm");
        let payload = b"fixture grammar";
        let digest = "ac978ea0dfedd026f4576453115b24e076de205ffd39a2f7393339064162fd51";
        assert!(grammar_bytes(&path, digest, || Ok(b"wrong".to_vec())).is_err());
        assert!(!path.exists());
        assert_eq!(
            grammar_bytes(&path, digest, || Ok(payload.to_vec())).unwrap(),
            payload
        );
        assert_eq!(
            grammar_bytes(&path, digest, || Err("offline".into())).unwrap(),
            payload
        );
    }

    #[test]
    #[ignore = "downloads the pinned upstream grammar"]
    fn grammar_download_styles_an_open_swift_file_and_survives_offline() {
        let directory = tempfile::tempdir().unwrap();
        let cache = directory.path();
        let mut loader = Loader::new(cache.to_owned());
        let entry = loader.entry("swift").unwrap();
        let path = loader.grammar_path(entry);
        let bytes = grammar_bytes(&path, &entry.sha256, || {
            fetch(&loader.agent, &entry.url, GRAMMAR_LIMIT)
        })
        .unwrap();
        Grammar::load(entry, &bytes).unwrap();
        loader.agent = ureq::AgentBuilder::new()
            .proxy(ureq::Proxy::new("http://127.0.0.1:1").unwrap())
            .build();
        assert!(loader.load("swift").is_some());

        configure(cache.to_owned());
        let source = "func greet() -> String { \"Привет\" } // hello\nlet answer = 42\n";
        assert_eq!(super::super::highlight("Example.swift", source).len(), 2);
        let deadline = Instant::now() + Duration::from_secs(10);
        while generation("Example.swift") == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        let lines = super::super::highlight("Example.swift", source);
        for (row, token, kind) in [
            (0, "func", Kind::Keyword),
            (0, "greet", Kind::Function),
            (0, "String", Kind::Type),
            (0, "\"Привет\"", Kind::String),
            (0, "// hello", Kind::Comment),
            (1, "42", Kind::Number),
        ] {
            assert!(
                lines[row].spans.iter().any(|span| {
                    span.kind == kind && lines[row].text.get(span.bytes.clone()) == Some(token)
                }),
                "{token} should be {kind:?}"
            );
        }
    }
}

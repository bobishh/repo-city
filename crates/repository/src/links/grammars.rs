//! Lazily loads verified Tree-sitter grammars for native source relationships.
use sha2::{Digest, Sha256};
use std::{
    cell::RefCell,
    collections::HashMap,
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::Duration,
};
use tree_sitter::wasmtime::Engine;
use tree_sitter::{Language, Parser, WasmStore};

const CATALOG_LIMIT: usize = 256 * 1024;
const GRAMMAR_LIMIT: usize = 16 * 1024 * 1024;

static ENGINE: OnceLock<Engine> = OnceLock::new();
static CACHE_PATH: OnceLock<PathBuf> = OnceLock::new();
thread_local! {
    static PARSER: RefCell<Option<Parser>> = const { RefCell::new(None) };
}

pub(super) fn configure(cache: PathBuf) {
    CACHE_PATH.get_or_init(|| cache);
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
        .user_agent("Repo City connections")
        .build()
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
        return Err("Connection resource exceeds its size limit".into());
    }
    Ok(bytes)
}

fn verify(bytes: &[u8], sha256: &str) -> Result<(), String> {
    if format!("{:x}", Sha256::digest(bytes)) == sha256 {
        Ok(())
    } else {
        Err("Connection grammar checksum mismatch".into())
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
}

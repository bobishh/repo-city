//! Native highlighting from the same pinned grammar data as the web worker.
use super::{Kind, Line, Span, lines_with_spans};
use flate2::read::GzDecoder;
use serde::Deserialize;
use std::{
    collections::{HashMap, HashSet},
    io::Read,
    sync::{Arc, Mutex, OnceLock},
};
use syntactic::{Grammar, Registry, Scopes, Tokenizer};

const DEFINITIONS: &str = include_str!("../../../../config/textmate-catalog.json");
const GRAMMARS: &[u8] = include_bytes!("../../../../config/textmate-grammars.bin");

#[derive(Deserialize)]
struct Catalog {
    names: HashMap<String, String>,
    extensions: HashMap<String, String>,
    filenames: HashMap<String, String>,
    interpreters: HashMap<String, String>,
    entries: HashMap<String, Entry>,
}

#[derive(Deserialize)]
struct Entry {
    offset: usize,
    length: usize,
    dependencies: Vec<String>,
}

impl Catalog {
    fn scope(&self, path: &str, source: &str) -> Option<&str> {
        let name = path.rsplit(['/', '\\']).next()?.to_lowercase();
        if let Some(scope) = self.filenames.get(&name) {
            return Some(scope);
        }
        for (dot, _) in name.match_indices('.') {
            if let Some(scope) = self
                .names
                .get(&name[dot + 1..])
                .or_else(|| self.extensions.get(&name[dot..]))
            {
                return Some(scope);
            }
        }
        if let Some(scope) = self.names.get(name.rsplit('.').next()?) {
            return Some(scope);
        }
        source
            .strip_prefix("#!")?
            .split(['\r', '\n'])
            .next()?
            .split_whitespace()
            .filter_map(|token| token.rsplit('/').next())
            .find_map(|name| self.interpreters.get(&name.to_lowercase()))
            .map(String::as_str)
    }

    fn register<'a>(
        &'a self,
        scope: &'a str,
        seen: &mut HashSet<&'a str>,
        registry: &mut Registry,
    ) -> Option<()> {
        if !seen.insert(scope) {
            return Some(());
        }
        let entry = self.entries.get(scope)?;
        let bytes = GRAMMARS.get(entry.offset..entry.offset + entry.length)?;
        let mut grammar = String::new();
        GzDecoder::new(bytes).read_to_string(&mut grammar).ok()?;
        registry.add_json(&grammar).ok()?;
        for dependency in &entry.dependencies {
            self.register(dependency, seen, registry)?;
        }
        Some(())
    }
}

fn grammar(path: &str, source: &str) -> Option<Arc<Grammar>> {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    static LOADED: OnceLock<Mutex<HashMap<&str, Arc<Grammar>>>> = OnceLock::new();
    let catalog = CATALOG
        .get_or_init(|| serde_json::from_str(DEFINITIONS).expect("bundled TextMate catalog"));
    let scope = catalog.scope(path, source)?;
    let mut loaded = LOADED.get_or_init(Mutex::default).lock().ok()?;
    if let Some(grammar) = loaded.get(scope) {
        return Some(grammar.clone());
    }
    let mut registry = Registry::new();
    catalog.register(scope, &mut HashSet::new(), &mut registry)?;
    let grammar = registry.grammar(scope).ok()?;
    loaded.insert(scope, grammar.clone());
    Some(grammar)
}

fn color(scopes: &Scopes, text: &str) -> Kind {
    let mut kind = Kind::Plain;
    for scope in scopes.iter_inner_first() {
        let first = scope.split('.').next().unwrap_or_default();
        match first {
            "comment" => return Kind::Comment,
            "string" => return Kind::String,
            _ if scope.starts_with("punctuation.definition.comment") => return Kind::Comment,
            _ if scope.starts_with("punctuation.definition.string") => return Kind::String,
            _ if kind != Kind::Plain => {}
            "keyword" => kind = Kind::Keyword,
            "storage" if !scope.starts_with("storage.type.primitive") => kind = Kind::Keyword,
            "constant"
                if matches!(
                    text,
                    "true" | "false" | "nil" | "null" | "undefined" | "self" | "Self"
                ) =>
            {
                kind = Kind::Keyword
            }
            "constant" if scope.starts_with("constant.numeric") => kind = Kind::Number,
            _ if scope.starts_with("entity.name.function")
                || scope.starts_with("support.function") =>
            {
                kind = Kind::Function
            }
            "entity" | "constant" | "storage" => kind = Kind::Type,
            "support"
                if scope.starts_with("support.type") || scope.starts_with("support.class") =>
            {
                kind = Kind::Type
            }
            _ => {}
        }
    }
    kind
}

pub fn highlight(path: &str, source: &str) -> Vec<Line> {
    let Some(grammar) = grammar(path, source) else {
        return lines_with_spans(source, &[]);
    };
    let mut tokenizer = Tokenizer::new(grammar);
    let mut state = None;
    let mut tokens = Vec::new();
    let mut spans: Vec<Span> = Vec::new();
    let mut offset = 0;
    for raw in source.split_inclusive('\n') {
        let line = raw.trim_end_matches('\n').trim_end_matches('\r');
        state = Some(tokenizer.tokenize_line_into(line, state.as_ref(), &mut tokens));
        for token in &tokens {
            let bytes = token.start..token.end;
            let Some(text) = line.get(bytes.clone()) else {
                continue;
            };
            let kind = color(&token.scopes, text);
            if kind == Kind::Plain || bytes.is_empty() {
                continue;
            }
            let bytes = offset + bytes.start..offset + bytes.end;
            if let Some(previous) = spans.last_mut()
                && previous.kind == kind
                && previous.bytes.end == bytes.start
            {
                previous.bytes.end = bytes.end;
            } else {
                spans.push(Span { bytes, kind });
            }
        }
        offset += raw.len();
    }
    lines_with_spans(source, &spans)
}

//! Translate shared Tree-sitter query captures into import and declaration facts.
use super::{Import, Parsed};

#[derive(serde::Deserialize)]
pub(super) struct Capture {
    pub name: String,
    pub text: String,
    pub line: usize,
    pub last_line: usize,
}

pub(super) fn collect(parsed: &mut Parsed, captures: &[Capture]) {
    let get = |name| captures.iter().find(|capture| capture.name == name);
    if let Some(path) = get("import.path") {
        let span = get("import").unwrap_or(path);
        let text = &path.text;
        let literal = text
            .strip_prefix(['"', '\'', '`'])
            .and_then(|value| value.strip_suffix(['"', '\'', '`']))
            .unwrap_or(text);
        if !literal.contains('\\') {
            parsed.imports.push(Import {
                line: span.line,
                last_line: span.last_line,
                path: literal.into(),
                symbol: get("import.symbol")
                    .or_else(|| get("import.alias"))
                    .map(|capture| capture.text.clone()),
                module: false,
            });
        }
    }
    if let Some(package) = get("package.name") {
        parsed.package = Some(package.text.clone());
    }
    if let (Some(qualifier), Some(reference)) = (get("reference.qualifier"), get("reference.name"))
    {
        parsed
            .references
            .entry(qualifier.text.clone())
            .or_default()
            .insert(reference.text.clone());
    }
    for definition in captures
        .iter()
        .filter(|capture| capture.name == "definition.name")
    {
        let lines = parsed
            .definitions
            .entry(definition.text.clone())
            .or_default();
        if !lines.contains(&definition.line) {
            lines.push(definition.line);
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn extract(
    language: &tree_sitter::Language,
    query: &str,
    tree: &tree_sitter::Tree,
    source: &str,
) -> Result<Parsed, String> {
    use tree_sitter::{Query, QueryCursor, StreamingIterator};
    let query = Query::new(language, query).map_err(|error| error.to_string())?;
    let root = tree.root_node();
    let mut parsed = Parsed {
        partial: root.has_error(),
        ..Default::default()
    };
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(&query, root, source.as_bytes());
    while let Some(found) = matches.next() {
        let captures = found
            .captures
            .iter()
            .filter_map(|capture| {
                let node = capture.node;
                Some(Capture {
                    name: query.capture_names()[capture.index as usize].into(),
                    text: node.utf8_text(source.as_bytes()).ok()?.into(),
                    line: node.start_position().row + 1,
                    last_line: node.end_position().row + 1,
                })
            })
            .collect::<Vec<_>>();
        collect(&mut parsed, &captures);
    }
    Ok(parsed)
}

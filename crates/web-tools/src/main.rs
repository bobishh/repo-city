use std::{env, path::Path};
mod assets;
mod package;
#[cfg(test)]
mod tests;
mod verify;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn valid_id(id: &str) -> bool {
    id.len() == 24
        && id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn fingerprint<'a>(html: &'a str, attribute: &str) -> Option<&'a str> {
    let (_, tail) = html.split_once(&format!("{attribute}=\""))?;
    let (id, _) = tail.split_once('"')?;
    valid_id(id).then_some(id)
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["assets", path] => assets::build(Some(Path::new(path))),
        ["desktop"] => assets::build(None),
        ["package", path] => package::build(Path::new(path), false),
        ["package", path, "--prune"] => package::build(Path::new(path), true),
        ["verify", base, revision] => verify::deployment(base, revision),
        _ => Err("Expected assets DIR, desktop, package DIR [--prune] or verify URL SHA".into()),
    }
}

// Only browser assets are extracted. No package manager or install scripts run.
use crate::Result;
use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::{Compression, write::GzEncoder};
use serde_json::{Value, json};
use sha2::{Digest, Sha256, Sha512};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
};

fn unpack(dir: &Path, name: &str) -> Result<PathBuf> {
    let (url, integrity) = include_str!("../assets.tsv")
        .lines()
        .filter_map(|s| s.split_once('\t'))
        .find(|(url, _)| url.contains(&format!("/{name}/-/")))
        .ok_or("missing pinned asset")?;
    let file = url.rsplit('/').next().unwrap();
    let cache = env::var_os("REPO_CITY_ASSET_CACHE")
        .map(PathBuf::from)
        .unwrap_or_else(|| dir.into());
    fs::create_dir_all(&cache)?;
    let path = cache.join(file);
    if !path.exists() {
        let temp = tempfile::NamedTempFile::new_in(&cache)?;
        if !Command::new("curl")
            .args(["-fsSL", "--retry", "2", "--max-time", "90", url, "-o"])
            .arg(temp.path())
            .status()?
            .success()
        {
            return Err(format!("Could not download {file}").into());
        }
        temp.persist(&path)?;
    }
    if STANDARD.encode(Sha512::digest(fs::read(&path)?)) != integrity {
        return Err(format!("Checksum mismatch for {}", path.display()).into());
    }
    let dest = dir.join(name);
    fs::create_dir_all(&dest)?;
    if !Command::new("tar")
        .arg("-xzf")
        .arg(path)
        .arg("-C")
        .arg(&dest)
        .status()?
        .success()
    {
        return Err(format!("Could not extract {file}").into());
    }
    Ok(dest.join("package"))
}

fn copies(from: &Path, to: &Path, paths: &[(&str, &str)]) -> Result<()> {
    for (src, dst) in paths {
        let dest = to.join(dst);
        fs::create_dir_all(dest.parent().unwrap())?;
        fs::copy(from.join(src), dest).map_err(|e| format!("Copy {src} to {dst}: {e}"))?;
    }
    Ok(())
}

fn syntax(dir: &Path, starry: &Path, out: &Path) -> Result<()> {
    let parser = unpack(dir, "web-tree-sitter")?;
    copies(
        &parser,
        out,
        &[
            ("LICENSE", "licenses/web-tree-sitter-MIT.txt"),
            ("tree-sitter.js", "connections/tree-sitter.js"),
            ("tree-sitter.wasm", "connections/tree-sitter.wasm"),
        ],
    )?;
    let grammars = unpack(dir, "tree-sitter-wasm")?;
    copies(
        &grammars,
        out,
        &[("LICENSE", "licenses/tree-sitter-wasm-MIT.txt")],
    )?;
    for language in ["javascript", "typescript", "tsx", "rust"] {
        let name = format!("tree-sitter-{language}.wasm");
        fs::copy(
            grammars.join("wasm").join(&name),
            out.join("connections").join(name),
        )?;
    }
    copies(
        starry,
        out,
        &[
            ("lib/parse.js", "syntax/parse.js"),
            ("lib/theme.js", "syntax/theme.js"),
            ("lib/get-oniguruma.default.js", "syntax/get-oniguruma.js"),
            ("license", "syntax-licenses/starry-night-MIT.txt"),
            ("notice", "syntax-licenses/GRAMMAR-NOTICES.txt"),
        ],
    )?;
    fs::copy(
        "licenses/linguist-MIT.txt",
        out.join("syntax-licenses/linguist-MIT.txt"),
    )?;
    let mut entry = fs::read_to_string(starry.join("lib/index.js"))?
        .replace("'#get-oniguruma'", "'./get-oniguruma.js'");
    for (name, license) in [
        ("vscode-oniguruma", "LICENSE.txt"),
        ("vscode-textmate", "LICENSE.md"),
    ] {
        let package = unpack(dir, name)?;
        if name == "vscode-oniguruma" {
            copies(&package, out, &[("release/onig.wasm", "syntax/onig.wasm")])?;
        }
        fs::copy(
            package.join(license),
            out.join(format!("syntax-licenses/{name}.txt")),
        )?;
        // The upstream browser builds use UMD. Give each a private module export.
        let code = fs::read_to_string(package.join("release/main.js"))?;
        fs::write(
            out.join(format!("syntax/{name}.js")),
            format!(
                "const exports = {{}}, module = {{exports}};\n{code}\nexport default module.exports;\n"
            ),
        )?;
        entry = entry.replace(&format!("'{name}'"), &format!("'./{name}.js'"));
    }
    fs::write(out.join("syntax/starry.js"), entry)?;
    Ok(())
}

fn imports(starry: &Path, group: &str) -> Result<Vec<String>> {
    let source = fs::read_to_string(starry.join(format!("lib/{group}.js")))?;
    Ok(source
        .lines()
        .filter_map(|line| {
            line.split_once(" from '@wooorm/starry-night/")?
                .1
                .strip_suffix('\'')
                .map(|name| match name {
                    // Starry Night 3.11 re-exports the renamed Vue grammar.
                    "text.html.vue" => "source.vue".into(),
                    _ => name.into(),
                })
        })
        .collect())
}

pub fn build(out: Option<&Path>) -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let starry = unpack(tmp.path(), "starry-night")?;
    let all = imports(&starry, "all")?;
    if all.is_empty() {
        return Err("Empty grammar catalog".into());
    }
    let mut catalog =
        json!({"count":all.len(),"names":{},"extensions":{},"filenames":{},"interpreters":{}});
    let mut entries = json!({});
    let mut packed = Vec::new();
    let mut loaders = json!({});
    let common = imports(&starry, "common")?;
    // TextMate capture indices are numeric JS property names. Quote them for
    // JSON5 without modifying regular expressions embedded in strings.
    let fields = regex::Regex::new(r#"'(?:\\.|[^'\\])*'|"(?:\\.|[^"\\])*"|(\b[0-9]+):"#)?;
    if let Some(dir) = out {
        syntax(tmp.path(), &starry, dir)?;
        for name in ["syntax-source", "syntax-chunks"] {
            let folder = dir.join(name);
            if folder.exists() {
                fs::remove_dir_all(&folder)?;
            }
            fs::create_dir_all(folder)?;
        }
    }
    for (i, scope) in all.iter().chain(&common).enumerate() {
        let text = fs::read_to_string(starry.join(format!("lang/{scope}.js")))?;
        let (_, body) = text
            .split_once("const grammar = ")
            .ok_or("Missing grammar")?;
        let (body, _) = body
            .split_once("\nexport default grammar")
            .ok_or("Missing grammar export")?;
        let body = fields.replace_all(body, |c: &regex::Captures| match c.get(1) {
            Some(n) => format!("'{}':", n.as_str()),
            None => c[0].to_string(),
        });
        let grammar: Value = json5::from_str(&body).map_err(|e| format!("{scope}: {e}"))?;
        if grammar["scopeName"] != *scope {
            return Err(format!("Bad scope {scope}").into());
        }
        for field in ["names", "extensions", "extensionsWithDot"] {
            let key = if field == "names" {
                "names"
            } else {
                "extensions"
            };
            for item in grammar[field].as_array().into_iter().flatten() {
                catalog[key][item.as_str().ok_or("invalid alias")?.to_lowercase()] = json!(scope);
            }
        }
        if i >= all.len() {
            continue;
        }
        if let Some(dir) = out {
            let hash = format!("{:x}", Sha256::digest(text.as_bytes()));
            let chunk = format!("syntax-chunks/{scope}-{}.mjs", &hash[..12]);
            fs::write(dir.join(&chunk), &text)?;
            fs::write(dir.join(format!("syntax-source/{scope}.js")), &text)?;
            loaders[scope] = json!(format!("./{chunk}"));
        } else {
            let offset = packed.len();
            let mut encoder = GzEncoder::new(&mut packed, Compression::best());
            encoder.write_all(&serde_json::to_vec(&grammar)?)?;
            encoder.finish()?;
            entries[scope] = json!({"offset":offset,"length":packed.len()-offset,"dependencies":grammar.get("dependencies").cloned().unwrap_or(json!([]))});
        }
    }
    let upstream: Value = serde_json::from_slice(&fs::read("web/syntax-language-map.json")?)?;
    for language in upstream["languages"]
        .as_array()
        .ok_or("Invalid Linguist list")?
    {
        if !all.iter().any(|s| language["scope"] == *s) {
            continue;
        }
        for key in ["filenames", "interpreters"] {
            for name in language[key].as_array().into_iter().flatten() {
                catalog[key][name.as_str().ok_or("Invalid filename")?.to_lowercase()] =
                    language["scope"].clone();
            }
        }
    }
    catalog["extensions"][".lean"] = json!("source.lean4");
    catalog["names"]["lean"] = json!("source.lean4");
    catalog["names"]["lean3"] = json!("source.lean");
    if let Some(dir) = out {
        fs::write(
            dir.join("syntax/catalog.mjs"),
            format!("export const catalog = {catalog};\n"),
        )?;
        fs::write(
            dir.join("syntax/loaders.mjs"),
            format!("export const loaders = {loaders};\n"),
        )?;
    } else {
        catalog["entries"] = entries;
        fs::write("config/textmate-catalog.json", format!("{catalog}\n"))?;
        fs::write("config/textmate-grammars.bin", packed)?;
        copies(
            &starry,
            Path::new("licenses"),
            &[
                ("license", "starry-night-MIT.txt"),
                ("notice", "starry-night-NOTICE.txt"),
            ],
        )?;
    }
    Ok(())
}

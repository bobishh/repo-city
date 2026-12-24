use crate::{Result, fingerprint, valid_id};
use flate2::{Compression, write::GzEncoder};
use sha2::{Digest, Sha256};
#[cfg(unix)]
use std::os::unix::fs::symlink;
#[cfg(windows)]
use std::os::windows::fs::symlink_file as symlink;
use std::{fs, io::Write, path::Path};

const WASM: &str = "repo_city_bg.wasm";
const GZIP: &str = "repo_city_bg.wasm.gz";
const GLUE: &str = "repo_city.js";
const SHADER: &str = "webgpu-shader.mjs";

pub fn digest(glue: &[u8], wasm: &[u8], shader: &[u8]) -> String {
    let hash = Sha256::new()
        .chain_update(glue)
        .chain_update(wasm)
        .chain_update(shader);
    format!("{:x}", hash.finalize())[..24].to_string()
}

fn pack(dir: &Path, gpu: bool) -> Result<String> {
    let mut glue = fs::read_to_string(dir.join(GLUE))?;
    let mut shader = vec![];
    if gpu {
        let call = "const ret = arg0.createShaderModule(arg1);";
        if glue.matches(call).count() != 1 {
            return Err("Expected one createShaderModule call in wasm-bindgen glue".into());
        }
        glue = glue.replace(call, "const ret = createCityShaderModule(arg0, arg1);");
        glue.insert_str(
            0,
            "import { createCityShaderModule } from \"./webgpu-shader.mjs\";\n",
        );
        shader = include_bytes!("../../../web/webgpu-shader.mjs").to_vec();
        fs::write(dir.join(SHADER), &shader)?;
        fs::write(dir.join(GLUE), &glue)?;
    }
    let wasm = fs::read(dir.join(WASM))?;
    let id = digest(glue.as_bytes(), &wasm, &shader);
    let version = dir.join(&id);
    fs::create_dir_all(&version)?;
    fs::write(version.join(GLUE), glue)?;
    if gpu {
        fs::write(version.join(SHADER), shader)?;
    }
    let stage = tempfile::tempdir_in(dir)?;
    let file = fs::File::create(stage.path().join(GZIP))?;
    let mut encoder = GzEncoder::new(file, Compression::best());
    encoder.write_all(&wasm)?;
    encoder.finish()?;
    fs::rename(stage.path().join(GZIP), version.join(GZIP))?;
    symlink(Path::new(&id).join(GZIP), stage.path().join(GZIP))?;
    fs::rename(stage.path().join(GZIP), dir.join(GZIP))?;
    fs::remove_file(dir.join(WASM))?;
    Ok(id)
}

pub fn build(root: &Path, prune: bool) -> Result<()> {
    let index = root.join("index.html");
    let previous = match fs::read_to_string(&index) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        text => text?,
    };
    let gpu = pack(&root.join("game"), true)?;
    let gl = pack(&root.join("game-gl"), false)?;
    let html = include_str!("../../../web/index.html")
        .replace(
            "<html lang=\"en\">",
            &format!(
                "<html lang=\"en\" data-engine-build=\"{gpu}\" data-engine-gl-build=\"{gl}\">"
            ),
        )
        .replace(
            "src=\"./app.mjs\"",
            &format!("src=\"./app.mjs?v={gpu}-{gl}\""),
        );
    fs::write(index.with_extension("new"), html)?;
    fs::rename(index.with_extension("new"), index)?;
    if prune {
        // The outgoing page may still fetch its first engine after switching tabs.
        for (name, attr, id) in [
            ("game", "data-engine-build", gpu),
            ("game-gl", "data-engine-gl-build", gl),
        ] {
            let old = fingerprint(&previous, attr);
            for dir in fs::read_dir(root.join(name))? {
                let dir = dir?;
                let candidate = dir.file_name();
                let candidate = candidate.to_string_lossy();
                if !dir.file_type()?.is_dir()
                    || !valid_id(&candidate)
                    || candidate == id
                    || Some(candidate.as_ref()) == old
                {
                    continue;
                }
                let mut files = fs::read_dir(dir.path())?.collect::<std::io::Result<Vec<_>>>()?;
                files.sort_by_key(|f| f.file_name());
                let mut expected = vec![GLUE, GZIP];
                if name == "game" {
                    expected.push(SHADER);
                }
                if files.len() == expected.len()
                    && files.iter().zip(expected).all(|(f, s)| {
                        f.file_name() == s && f.file_type().is_ok_and(|t| t.is_file())
                    })
                {
                    fs::remove_dir_all(dir.path())?;
                }
            }
        }
    }
    Ok(())
}

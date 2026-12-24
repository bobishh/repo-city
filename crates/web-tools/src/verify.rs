use crate::{Result, fingerprint, package::digest};
use flate2::read::GzDecoder;
use std::{fs, io::Read, process::Command};
use url::Url;

const ORIGIN: &str = "https://repo-city.meta-uber-engineer.dev";
struct Response {
    headers: String,
    bytes: Vec<u8>,
}

impl Response {
    fn header(&self, name: &str) -> Result<&str> {
        self.headers
            .lines()
            .filter_map(|l| l.split_once(':'))
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.trim())
            .ok_or_else(|| format!("Missing header {name}").into())
    }
}

pub fn deployment(base: &str, revision: &str) -> Result<()> {
    let headers = tempfile::NamedTempFile::new()?;
    let check = |path: &str, status: u16, head: bool| -> Result<Response> {
        let mut curl = Command::new("curl");
        curl.args(["-qsS", "--max-time", "30", "--dump-header"])
            .arg(headers.path());
        if head {
            curl.arg("--head");
        }
        if path.ends_with("repo_city_bg.wasm") {
            curl.args(["-H", "Accept-Encoding: gzip"]);
        }
        let response = curl.arg(format!("{base}{path}")).output()?;
        if !response.status.success() {
            return Err(String::from_utf8_lossy(&response.stderr)
                .into_owned()
                .into());
        }
        let headers = fs::read_to_string(headers.path())?;
        let response = Response {
            headers: headers.trim_end().rsplit("\r\n\r\n").next().unwrap().into(),
            bytes: response.stdout,
        };
        if response.headers.split_whitespace().nth(1) != Some(&status.to_string())
            || response.header("x-repo-city-backend")? != "vps"
            || response.header("x-repo-city-revision")? != revision
        {
            return Err(format!("Unexpected status or revision at {path}").into());
        }
        Ok(response)
    };
    check("/up", 200, false)?;
    let html = String::from_utf8(check("/", 200, false)?.bytes)?;
    if html.contains("id=\"deployment-browser-script\"")
        != std::env::var_os("REPO_CITY_BROWSER_SCRIPT").is_some_and(|v| !v.is_empty())
    {
        return Err("Unexpected browser script configuration".into());
    }
    let gpu = fingerprint(&html, "data-engine-build").ok_or("Missing WebGPU build")?;
    let gl = fingerprint(&html, "data-engine-gl-build").ok_or("Missing WebGL build")?;
    if !html.contains(&format!("app.mjs?v={gpu}-{gl}")) {
        return Err("Unexpected entrypoint".into());
    }
    if check("/game/repo_city_bg.wasm", 200, true)?.header("content-encoding")? != "gzip" {
        return Err("Uncompressed canonical engine".into());
    }
    for (name, id) in [("game", gpu), ("game-gl", gl)] {
        let asset = |file: &str| check(&format!("/{name}/{id}/{file}"), 200, false);
        let wasm = asset("repo_city_bg.wasm")?;
        if wasm.header("content-type")? != "application/wasm"
            || wasm.header("content-encoding")? != "gzip"
        {
            return Err(format!("Wrong MIME or encoding on {name}").into());
        }
        let mut bytes = vec![];
        GzDecoder::new(&wasm.bytes[..]).read_to_end(&mut bytes)?;
        let shader = if name == "game" {
            asset("webgpu-shader.mjs")?.bytes
        } else {
            vec![]
        };
        if !bytes.starts_with(b"\0asm")
            || digest(&asset("repo_city.js")?.bytes, &bytes, &shader) != id
        {
            return Err(format!("Engine fingerprint mismatch on {name}").into());
        }
    }
    let session: serde_json::Value =
        serde_json::from_slice(&check("/github/session", 200, false)?.bytes)?;
    if session["enabled"] != true {
        return Err("GitHub login disabled".into());
    }
    for name in ["meta_mesh_bg.wasm", "room_host_bg.wasm"] {
        wasmparser::Validator::new()
            .validate_all(&check(&format!("/mesh/{name}"), 200, false)?.bytes)?;
    }
    check("/party/config", 404, false)?;
    let login = check("/github/login", 303, false)?;
    let url = Url::parse(login.header("location")?)?;
    if url.origin().ascii_serialization() != "https://github.com"
        || !url
            .query_pairs()
            .any(|(k, v)| k == "redirect_uri" && v == format!("{ORIGIN}/github/callback"))
    {
        return Err("Unexpected OAuth redirect".into());
    }
    let cookie = login.header("set-cookie")?;
    let parts: Vec<_> = cookie
        .split(';')
        .skip(1)
        .map(|s| s.trim().to_lowercase())
        .collect();
    if cookie
        .strip_prefix("__Host-repo-city-oauth=")
        .is_none_or(|s| s.is_empty() || s.starts_with(';'))
        || !["path=/", "secure", "httponly", "samesite=lax"]
            .iter()
            .all(|key| parts.iter().any(|p| p == key))
        || parts.iter().any(|s| s.starts_with("domain="))
    {
        return Err("Invalid OAuth flow cookie".into());
    }
    println!("Verified {revision}, both engines, GitHub login and MetaMesh.");
    Ok(())
}

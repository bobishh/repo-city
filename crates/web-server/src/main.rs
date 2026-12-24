mod github;
mod inventory;

use axum::{
    Router,
    body::Body,
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    response::{IntoResponse, Response},
};
use percent_encoding::percent_decode_str;
use regex::Regex;
use std::{
    env, io,
    path::{Component, Path, PathBuf},
    sync::{Arc, LazyLock},
};
use tokio::{fs, net::TcpListener};
use tokio_util::io::ReaderStream;
use url::Url;

struct Site {
    built: PathBuf,
    source: Option<PathBuf>,
    mesh: Option<PathBuf>,
    script: Option<String>,
    revision: Option<HeaderValue>,
    github: github::GitHub,
    inventory: inventory::Inventory,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let port = env::var("PORT")
        .unwrap_or_else(|_| "18791".into())
        .parse::<u16>()?;
    let address = env::var("BIND_ADDRESS").unwrap_or_else(|_| "127.0.0.1".into());
    let listener = TcpListener::bind((address.as_str(), port)).await?;
    let local_origin = format!("http://127.0.0.1:{}", listener.local_addr()?.port());
    let public_origin = env::var("PUBLIC_ORIGIN").unwrap_or_else(|_| local_origin.clone());
    let fixture = env::var("REPO_CITY_TEST_PARTY").as_deref() == Ok("1");
    let site = Site {
        built: env::var_os("REPO_CITY_WEB_ROOT")
            .map_or_else(|| PathBuf::from("web/dist"), PathBuf::from),
        source: fixture.then(|| PathBuf::from("web")),
        mesh: fixture
            .then(|| env::var_os("REPO_CITY_TEST_MESH_ASSETS"))
            .flatten()
            .map(PathBuf::from),
        script: env::var("BROWSER_SCRIPT")
            .ok()
            .filter(|value| !value.is_empty())
            .map(|value| browser_script(&value))
            .transpose()?,
        revision: env::var("REPO_CITY_REVISION")
            .ok()
            .filter(|value| !value.is_empty())
            .map(|value| HeaderValue::from_str(&value))
            .transpose()?,
        github: github::GitHub::new(
            &public_origin,
            env::var("GITHUB_CLIENT_ID").unwrap_or_default(),
            env::var("GITHUB_CLIENT_SECRET").unwrap_or_default(),
            env::var("GITHUB_APP_SLUG").unwrap_or_default(),
        )?,
        inventory: inventory::Inventory::default(),
    };
    if port == 0 {
        println!("{local_origin}");
    }
    axum::serve(
        listener,
        Router::new().fallback(dispatch).with_state(Arc::new(site)),
    )
    .await?;
    Ok(())
}

fn city_path(path: &str) -> bool {
    static CITY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^/([A-Za-z0-9_-]+)/([A-Za-z0-9_.-]+)(/pull/[1-9][0-9]{0,14})?/?$").unwrap()
    });
    let Some(parts) = CITY.captures(path) else {
        return false;
    };
    if matches!(&parts[2], "." | "..") {
        return false;
    }
    match &parts[1] {
        "assets" | "game" | "game-gl" | "mesh" | "licenses" | "connections" | "syntax"
        | "syntax-chunks" | "syntax-source" | "syntax-licenses" => false,
        "party" if &parts[2] == "config" => false,
        "github" if parts.get(3).is_none() => !matches!(
            &parts[2],
            "login"
                | "logout"
                | "session"
                | "callback"
                | "blame"
                | "api"
                | "public"
                | "inventory"
                | "review"
        ),
        _ => true,
    }
}

async fn dispatch(State(site): State<Arc<Site>>, request: Request) -> Response {
    let head = request.method() == Method::HEAD;
    let path = request.uri().path();
    let response = if city_path(path) {
        static_file(&site, request.method(), "/").await
    } else if path.starts_with("/github/inventory/") {
        site.inventory.handle(request.method(), request.uri()).await
    } else if path.starts_with("/github/") {
        site.github.handle(request).await
    } else {
        static_file(&site, request.method(), path).await
    };
    let (mut parts, body) = response.into_parts();
    parts
        .headers
        .insert("x-repo-city-backend", HeaderValue::from_static("vps"));
    parts.headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    parts.headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    if let Some(revision) = &site.revision {
        parts
            .headers
            .insert("x-repo-city-revision", revision.clone());
    }
    Response::from_parts(parts, if head { Body::empty() } else { body })
}

fn decode_path(value: &str) -> Option<std::borrow::Cow<'_, str>> {
    let bytes = value.as_bytes();
    if bytes.iter().enumerate().any(|(index, byte)| {
        *byte == b'%'
            && !bytes
                .get(index + 1..index + 3)
                .is_some_and(|escape| escape.iter().all(u8::is_ascii_hexdigit))
    }) {
        return None;
    }
    percent_decode_str(value).decode_utf8().ok()
}

async fn open_file(root: &Path, name: &str) -> Option<(fs::File, u64)> {
    let relative = Path::new(name);
    let visible = |part| match part {
        Component::Normal(name) => !name.as_encoded_bytes().starts_with(b"."),
        _ => false,
    };
    if !relative.components().all(visible) {
        return None;
    }
    let root = fs::canonicalize(root).await.ok()?;
    let target = fs::canonicalize(root.join(relative)).await.ok()?;
    if !target
        .strip_prefix(&root)
        .is_ok_and(|path| path.components().all(visible))
    {
        return None;
    }
    let metadata = fs::metadata(&target).await.ok()?;
    if !metadata.is_file() {
        return None;
    }
    Some((fs::File::open(target).await.ok()?, metadata.len()))
}

async fn static_file(site: &Site, method: &Method, path: &str) -> Response {
    use tokio::io::AsyncReadExt;

    if *method != Method::GET && *method != Method::HEAD {
        return (
            StatusCode::METHOD_NOT_ALLOWED,
            [(header::ALLOW, "GET, HEAD")],
        )
            .into_response();
    }
    let Some(name) = decode_path(path.strip_prefix('/').unwrap_or(path)) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let name = if name.is_empty() { "index.html" } else { &name };
    if name == "up" {
        return StatusCode::OK.into_response();
    }
    let mut target = None;
    let mut compressed = false;
    if let (Some(mesh), Some(asset)) = (&site.mesh, name.strip_prefix("mesh/")) {
        target = open_file(mesh, asset).await;
    }
    for root in site.source.iter().chain(std::iter::once(&site.built)) {
        if target.is_some() {
            break;
        }
        target = open_file(root, name).await;
        if target.is_none() && name.ends_with(".wasm") {
            target = open_file(root, &format!("{name}.gz")).await;
            compressed = target.is_some();
        }
    }
    let Some((mut file, mut length)) = target else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let body = if let Some(script) = site.script.as_ref().filter(|_| name == "index.html") {
        let mut source = String::new();
        if file.read_to_string(&mut source).await.is_err() {
            return StatusCode::BAD_REQUEST.into_response();
        }
        let html = source.replacen("</head>", &format!("{script}</head>"), 1);
        length = html.len() as u64;
        Body::from(html)
    } else if *method == Method::HEAD {
        Body::empty()
    } else {
        Body::from_stream(ReaderStream::new(file))
    };
    let mut response = Response::new(body);
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(content_type(name)),
    );
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(length));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    if compressed {
        headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
    }
    response
}

fn content_type(name: &str) -> &'static str {
    match Path::new(name).extension().and_then(|ext| ext.to_str()) {
        Some("html") => "text/html;charset=utf-8",
        Some("mjs" | "js") => "text/javascript;charset=utf-8",
        Some("css") => "text/css;charset=utf-8",
        Some("json") => "application/json",
        Some("wasm") => "application/wasm",
        Some("svg") => "image/svg+xml",
        Some("xml") => "application/xml;charset=utf-8",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        Some("woff2") => "font/woff2",
        Some("ttf") => "font/ttf",
        Some("txt") => "text/plain;charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn browser_script(configuration: &str) -> Result<String, io::Error> {
    static ATTRIBUTE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[a-z][a-z0-9]*(?:-[a-z][a-z0-9]*)*$").unwrap());
    #[derive(serde::Deserialize)]
    struct Script {
        src: String,
        #[serde(default)]
        data: std::collections::BTreeMap<String, String>,
    }
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "BROWSER_SCRIPT requires an HTTPS source and string data attributes.",
        )
    };
    let script: Script = serde_json::from_str(configuration).map_err(|_| invalid())?;
    if !Url::parse(&script.src).is_ok_and(|url| url.scheme() == "https") {
        return Err(invalid());
    }
    let escape = |value: &str| {
        value
            .replace('&', "&amp;")
            .replace('"', "&quot;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    let mut html = format!(
        r#"<script id="deployment-browser-script" defer src="{}""#,
        escape(&script.src)
    );
    for (name, value) in script.data {
        if !ATTRIBUTE.is_match(&name) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid browser script attribute.",
            ));
        }
        html.push_str(&format!(r#" data-{name}="{}""#, escape(&value)));
    }
    html.push_str("></script>");
    Ok(html)
}

fn header_text<'a>(headers: &'a HeaderMap, key: &str) -> Option<&'a str> {
    headers.get(key)?.to_str().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;
    use tower::ServiceExt;

    #[tokio::test]
    async fn serves_static_wasm_head_and_deployment_script_with_safe_paths() {
        let scratch = tempfile::tempdir().unwrap();
        let built = scratch.path().join("built");
        let source = scratch.path().join("source");
        let mesh = scratch.path().join("mesh");
        for root in [&built, &source, &mesh] {
            fs::create_dir(root).await.unwrap();
        }
        fs::write(
            built.join("index.html"),
            "<head></head><body>Repo City</body>",
        )
        .await
        .unwrap();
        fs::write(built.join("app.mjs"), "built script")
            .await
            .unwrap();
        fs::write(source.join("app.mjs"), "source script")
            .await
            .unwrap();
        fs::write(built.join("game.wasm.gz"), b"precompressed")
            .await
            .unwrap();
        fs::write(mesh.join("host.js"), "room host").await.unwrap();
        let assets = [
            ("/robots.txt", "text/plain;charset=utf-8"),
            ("/sitemap.xml", "application/xml;charset=utf-8"),
            ("/assets/og.jpg", "image/jpeg"),
            ("/game/engine.js", "text/javascript;charset=utf-8"),
            ("/game-gl/engine.js", "text/javascript;charset=utf-8"),
            ("/licenses/LICENSE-MIT", "application/octet-stream"),
        ];
        for (path, _) in assets {
            let target = built.join(&path[1..]);
            fs::create_dir_all(target.parent().unwrap()).await.unwrap();
            fs::write(target, path).await.unwrap();
        }
        fs::write(source.join(".hidden"), "hidden").await.unwrap();
        fs::write(scratch.path().join("outside"), "outside")
            .await
            .unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(scratch.path().join("outside"), source.join("symlink")).unwrap();

        let site = Site {
            built,
            source: Some(source),
            mesh: Some(mesh),
            script: Some(
                browser_script(
                    r#"{"src":"https://example.org/script?a=1&b=2","data":{"project":"x<\""}}"#,
                )
                .unwrap(),
            ),
            revision: Some(HeaderValue::from_static("abc123")),
            github: github::GitHub::new(
                "http://127.0.0.1:18791",
                String::new(),
                String::new(),
                String::new(),
            )
            .unwrap(),
            inventory: inventory::Inventory::default(),
        };
        let server = Router::new().fallback(dispatch).with_state(Arc::new(site));
        let request = |method, path| {
            server.clone().oneshot(
                Request::builder()
                    .method(method)
                    .uri(path)
                    .body(Body::empty())
                    .unwrap(),
            )
        };
        let health = request(Method::GET, "/up").await.unwrap();
        assert_eq!(health.status(), StatusCode::OK);
        assert_eq!(
            header_text(health.headers(), "x-repo-city-backend"),
            Some("vps")
        );
        assert_eq!(
            header_text(health.headers(), "x-repo-city-revision"),
            Some("abc123")
        );
        assert_eq!(
            header_text(health.headers(), "referrer-policy"),
            Some("no-referrer")
        );
        assert_eq!(
            header_text(health.headers(), "x-content-type-options"),
            Some("nosniff")
        );

        let index = request(Method::GET, "/").await.unwrap();
        let length = header_text(index.headers(), "content-length")
            .unwrap()
            .parse::<usize>()
            .unwrap();
        let html = to_bytes(index.into_body(), 4096).await.unwrap();
        assert_eq!(html.len(), length);
        let html = std::str::from_utf8(&html).unwrap();
        assert!(html.contains(r#"src="https://example.org/script?a=1&amp;b=2" data-project="x&lt;&quot;"></script></head>"#));

        for path in [
            "/rails/solid_queue",
            "/github/docs",
            "/owner/project.js/pull/123/?file=main.rs",
        ] {
            let response = request(Method::GET, path).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK, "{path}");
            assert_eq!(
                header_text(response.headers(), "content-type"),
                Some("text/html;charset=utf-8")
            );
            assert_eq!(to_bytes(response.into_body(), 4096).await.unwrap(), html);
        }
        for (path, mime) in assets {
            let response = request(Method::GET, path).await.unwrap();
            assert_eq!(header_text(response.headers(), "content-type"), Some(mime));
            assert_eq!(to_bytes(response.into_body(), 4096).await.unwrap(), path);
        }
        for path in [
            "/party/config",
            "/assets/missing.jpg",
            "/game/missing.js",
            "/owner/repo/pull/0",
            "/owner/repo/blob/main",
        ] {
            assert_eq!(
                request(Method::GET, path).await.unwrap().status(),
                StatusCode::NOT_FOUND
            );
        }
        for method in [Method::GET, Method::HEAD] {
            let wasm = request(method.clone(), "/game.wasm").await.unwrap();
            assert_eq!(wasm.status(), StatusCode::OK);
            assert_eq!(
                header_text(wasm.headers(), "content-type"),
                Some("application/wasm")
            );
            assert_eq!(header_text(wasm.headers(), "content-length"), Some("13"));
            assert_eq!(
                header_text(wasm.headers(), "content-encoding"),
                Some("gzip")
            );
            let bytes = to_bytes(wasm.into_body(), 4096).await.unwrap();
            assert_eq!(
                &bytes[..],
                if method == Method::GET {
                    &b"precompressed"[..]
                } else {
                    &[][..]
                }
            );
        }
        for (path, expected) in [
            ("/mesh/host.js", "room host"),
            ("/app.mjs", "source script"),
        ] {
            let response = request(Method::GET, path).await.unwrap();
            assert_eq!(
                header_text(response.headers(), "content-type"),
                Some("text/javascript;charset=utf-8")
            );
            assert_eq!(
                to_bytes(response.into_body(), 4096).await.unwrap(),
                expected
            );
        }
        for path in ["/.hidden", "/%2ehidden", "/%2e%2e/outside", "/symlink"] {
            assert_eq!(
                request(Method::GET, path).await.unwrap().status(),
                StatusCode::NOT_FOUND
            );
        }
        assert_eq!(
            request(Method::GET, "/%xy").await.unwrap().status(),
            StatusCode::BAD_REQUEST
        );
        let prohibited = request(Method::POST, "/up").await.unwrap();
        assert_eq!(prohibited.status(), StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(
            header_text(prohibited.headers(), "allow"),
            Some("GET, HEAD")
        );
    }

    #[test]
    fn deployment_script_rejects_insecure_sources_and_invalid_attributes() {
        for input in [
            r#"{"src":"http://example.org"}"#,
            r#"{"src":"https://example.org", "data":{"UpperCase":"bad"}}"#,
            r#"{"src":"https://example.org", "data":{"project":1}}"#,
            r#"{"src":"https://example.org", "data":null}"#,
        ] {
            assert!(browser_script(input).is_err());
        }
    }
}

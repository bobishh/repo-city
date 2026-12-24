use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::{Component, Path, PathBuf},
    process::{Child, Command, ExitCode, Stdio},
    sync::{Arc, OnceLock, mpsc},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

mod native;

struct Options {
    base_url: String,
    web_root: PathBuf,
    output: PathBuf,
    grep: String,
    grep_invert: Option<String>,
    list: bool,
}

impl Options {
    fn parse(web: &Path) -> Result<Self, String> {
        let port = env::var("REPO_CITY_TEST_PORT").unwrap_or_else(|_| "18791".into());
        let mut options = Self {
            base_url: format!("http://127.0.0.1:{port}"),
            web_root: env::var_os("REPO_CITY_WEB_ROOT")
                .map(PathBuf::from)
                .unwrap_or_else(|| web.join("dist")),
            output: env::var_os("REPO_CITY_TEST_OUTPUT")
                .map(PathBuf::from)
                .unwrap_or_else(|| env::temp_dir().join("repo-city-browser-tests")),
            grep: String::new(),
            grep_invert: None,
            list: false,
        };
        let mut args = env::args().skip(1);
        while let Some(arg) = args.next() {
            let mut value = || {
                args.next()
                    .ok_or_else(|| format!("Missing value after {arg}"))
            };
            match arg.as_str() {
                "--base-url" => options.base_url = value()?,
                "--web-root" => options.web_root = value()?.into(),
                "--output" => options.output = value()?.into(),
                "--grep" => options.grep = value()?,
                "--grep-invert" => options.grep_invert = Some(value()?),
                "--list" => options.list = true,
                _ => return Err(format!("Unknown option {arg}")),
            }
        }
        Ok(options)
    }
}

struct Server {
    source_web: PathBuf,
    built_web: PathBuf,
    output: PathBuf,
    origin: String,
    config: OnceLock<Value>,
    done: mpsc::Sender<bool>,
    native: native::NativeFixture,
}

const CONTROLLER: &str = r#"<!doctype html><meta charset=utf-8><title>Repo City browser tests</title>
<pre id="results"></pre>
<script type="module">
  import('/tests/runner/run.mjs').catch(async error => {
    document.querySelector('pre').textContent = error.stack;
    await fetch('/__browser-tests/result', { method: 'POST', body: JSON.stringify({ failed: 1, error: error.stack }) });
  });
</script>"#;

fn main() -> ExitCode {
    if env::args().any(|arg| arg == "--help" || arg == "-h") {
        println!(
            "repo-city-browser-tests [--base-url URL] [--web-root DIRECTORY] [--output DIRECTORY] [--grep REGEX] [--grep-invert REGEX] [--list]"
        );
        return ExitCode::SUCCESS;
    }
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<bool, Box<dyn std::error::Error>> {
    let source_web = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../web")
        .canonicalize()?;
    let options = Options::parse(&source_web)?;
    fs::create_dir_all(&options.output)?;
    let specs = fs::read_dir(source_web.join("tests"))?
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".spec.mjs"))
        .collect::<std::collections::BTreeSet<_>>();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let origin = format!("http://{}", listener.local_addr()?);
    let (done, result) = mpsc::channel();
    let server = Arc::new(Server {
        source_web,
        built_web: options.web_root,
        output: options.output,
        origin: origin.clone(),
        config: OnceLock::new(),
        done,
        native: native::NativeFixture::default(),
    });
    let mut browser = Browser::launch(&origin)?;
    let debugger = browser.debugger_url()?;
    server
        .config
        .set(json!({
            "debugger": debugger,
            "baseURL": options.base_url,
            "grep": options.grep,
            "grepInvert": options.grep_invert,
            "list": options.list,
            "specs": specs,
            "platform": env::consts::OS,
            "relay": env::var("REPO_CITY_TEST_MESH_RELAY").ok(),
            "nativeFixture": env::var_os("REPO_CITY_TEST_NATIVE_BINARY").is_some(),
        }))
        .expect("configure test controller once");
    let listener_server = Arc::clone(&server);
    thread::spawn(move || {
        for connection in listener.incoming() {
            let Ok(stream) = connection else { break };
            let server = Arc::clone(&listener_server);
            thread::spawn(move || {
                if let Err(error) = server.serve(stream)
                    && !matches!(
                        error.kind(),
                        io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionReset
                    )
                {
                    eprintln!("Test server connection: {error}");
                }
            });
        }
    });
    loop {
        match result.recv_timeout(Duration::from_secs(10)) {
            Ok(success) => {
                server.native.stop()?;
                return Ok(success);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if let Some(status) = browser.child.try_wait()? {
                    server.native.stop()?;
                    return Err(format!("Chromium exited before suite finished: {status}").into());
                }
            }
            Err(error) => return Err(error.into()),
        }
    }
}

struct Browser {
    child: Child,
    profile: PathBuf,
}

impl Browser {
    fn launch(origin: &str) -> io::Result<Self> {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let profile = env::temp_dir().join(format!(
            "repo-city-chromium-{}-{unique}",
            std::process::id()
        ));
        fs::create_dir(&profile)?;
        let mut command = Command::new(chromium());
        command
            .arg(format!("--user-data-dir={}", profile.display()))
            .arg("--remote-debugging-port=0")
            .arg(format!("--remote-allow-origins={origin}"))
            .args([
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-background-networking",
                "--disable-background-timer-throttling",
                "--disable-backgrounding-occluded-windows",
                "--disable-renderer-backgrounding",
                "--disable-features=CalculateNativeWinOcclusion",
                "--enable-unsafe-webgpu",
                "--window-size=1280,800",
            ]);
        if env::var("REPO_CITY_TEST_VISIBLE").as_deref() != Ok("1") {
            command.arg("--headless=new");
        }
        if env::var("REPO_CITY_TEST_GPU").as_deref() == Ok("hardware") {
            if cfg!(target_os = "macos") {
                command.arg("--use-angle=metal");
            }
        } else {
            command.args(["--enable-unsafe-swiftshader", "--use-angle=swiftshader"]);
            if cfg!(target_os = "linux") {
                command.args(["--use-vulkan=swiftshader", "--enable-features=Vulkan"]);
            }
        }
        match command
            .arg(format!("{origin}/__browser-tests/"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => Ok(Self { child, profile }),
            Err(error) => {
                let _ = fs::remove_dir_all(profile);
                Err(io::Error::new(
                    error.kind(),
                    format!(
                        "Could not launch Chromium ({:?}): {error}. Set CHROMIUM to its executable.",
                        command.get_program()
                    ),
                ))
            }
        }
    }

    fn debugger_url(&mut self) -> io::Result<String> {
        let active_port = self.profile.join("DevToolsActivePort");
        for _ in 0..300 {
            if let Ok(data) = fs::read_to_string(&active_port)
                && let Some((port, socket)) = data.lines().next().zip(data.lines().nth(1))
            {
                return Ok(format!("ws://127.0.0.1:{port}{socket}"));
            }
            if let Some(status) = self.child.try_wait()? {
                return Err(io::Error::other(format!(
                    "Chromium exited during startup: {status}"
                )));
            }
            thread::sleep(Duration::from_millis(100));
        }
        Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "Chromium did not open DevTools within 30 seconds",
        ))
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.profile);
    }
}

fn chromium() -> PathBuf {
    if let Some(path) = env::var_os("CHROMIUM") {
        return path.into();
    }
    let mac = Path::new("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome");
    if mac.is_file() {
        return mac.into();
    }
    if let Some(path) = env::var_os("PATH") {
        for directory in env::split_paths(&path) {
            for executable in ["google-chrome", "chromium", "chromium-browser"] {
                let path = directory.join(executable);
                if path.is_file() {
                    return path;
                }
            }
        }
    }
    "chromium".into()
}

impl Server {
    fn serve(&self, mut stream: TcpStream) -> io::Result<()> {
        stream.set_read_timeout(Some(Duration::from_secs(15)))?;
        stream.set_write_timeout(Some(Duration::from_secs(15)))?;
        let mut reader = BufReader::new(&mut stream);
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            return Ok(());
        }
        let mut request = line.split_whitespace();
        let method = request.next().unwrap_or("").to_owned();
        let url = request.next().unwrap_or("");
        let path = url.split('?').next().unwrap_or(url).to_owned();
        let mut origin = String::new();
        let mut size = 0;
        loop {
            line.clear();
            if reader.read_line(&mut line)? == 0 || line.trim().is_empty() {
                break;
            }
            if let Some((name, value)) = line.trim_end().split_once(':') {
                if name.eq_ignore_ascii_case("Origin") {
                    origin = value.trim().to_owned();
                } else if name.eq_ignore_ascii_case("Content-Length") {
                    size = value.trim().parse::<usize>().unwrap_or(0);
                }
            }
        }
        if method == "GET" {
            return match path.as_str() {
                "/__browser-tests/" => {
                    respond(&mut stream, "200 OK", "text/html", CONTROLLER.as_bytes())
                }
                "/__browser-tests/config" => respond(
                    &mut stream,
                    "200 OK",
                    "application/json",
                    self.config
                        .get()
                        .expect("test controller configured")
                        .to_string()
                        .as_bytes(),
                ),
                _ => self.serve_asset(&mut stream, &path),
            };
        }
        if method != "POST" || origin != self.origin || size > 32 * 1024 * 1024 {
            return respond(
                &mut stream,
                "403 Forbidden",
                "text/plain",
                b"Invalid test request",
            );
        }
        let mut body = vec![0; size];
        reader.read_exact(&mut body)?;
        if let Some(action) = path.strip_prefix("/__browser-tests/native/") {
            let result = match action {
                "start" => self.native.start(&body),
                "status" => self.native.status(),
                "stop" => self.native.stop(),
                _ => {
                    return respond(
                        &mut stream,
                        "404 Not Found",
                        "text/plain",
                        b"Unknown native test request",
                    );
                }
            };
            return match result {
                Ok(value) => respond(
                    &mut stream,
                    "200 OK",
                    "application/json",
                    value.to_string().as_bytes(),
                ),
                Err(error) => respond(
                    &mut stream,
                    "400 Bad Request",
                    "text/plain",
                    error.to_string().as_bytes(),
                ),
            };
        }
        match path.as_str() {
            "/__browser-tests/log" => println!("{}", String::from_utf8_lossy(&body)),
            "/__browser-tests/result" => {
                let result: Value = serde_json::from_slice(&body)?;
                if let Some(error) = result["error"].as_str() {
                    eprintln!("{error}");
                }
                respond(&mut stream, "200 OK", "text/plain", b"OK")?;
                let _ = self.done.send(result["failed"].as_u64() == Some(0));
                return Ok(());
            }
            _ => {
                let Some(name) = path.strip_prefix("/__browser-tests/output/") else {
                    return respond(
                        &mut stream,
                        "404 Not Found",
                        "text/plain",
                        b"Unknown test request",
                    );
                };
                let Some(relative) = decode_path(name) else {
                    return respond(
                        &mut stream,
                        "403 Forbidden",
                        "text/plain",
                        b"Invalid artifact path",
                    );
                };
                let file = self.output.join(relative);
                fs::create_dir_all(file.parent().expect("relative output filename"))?;
                fs::write(file, body)?;
            }
        }
        respond(&mut stream, "200 OK", "text/plain", b"OK")
    }

    fn serve_asset(&self, stream: &mut TcpStream, url: &str) -> io::Result<()> {
        let Some(path) = url.strip_prefix('/').and_then(decode_path) else {
            return respond(stream, "404 Not Found", "text/plain", b"Unknown test asset");
        };
        let first = path
            .components()
            .next()
            .and_then(|part| part.as_os_str().to_str());
        let single_module = path.components().count() == 1
            && matches!(
                path.extension().and_then(|ext| ext.to_str()),
                Some("mjs" | "js" | "json" | "css")
            );
        let asset =
            match first {
                Some("syntax" | "syntax-source" | "syntax-chunks" | "connections") => {
                    read_asset(&self.built_web, &path)
                }
                Some("tests" | "assets") => read_asset(&self.source_web, &path)
                    .or_else(|| read_asset(&self.built_web, &path)),
                _ if single_module => read_asset(&self.source_web, &path)
                    .or_else(|| read_asset(&self.built_web, &path)),
                _ => None,
            };
        let bytes = asset.or_else(|| {
            if matches!(
                url,
                "/assets/audio/radio-score.json"
                    | "/config/textmate-catalog.json"
                    | "/config/textmate-grammars.bin"
            ) {
                return fs::read(self.source_web.join("..").join(&path)).ok();
            }
            None
        });
        let Some(bytes) = bytes else {
            return respond(stream, "404 Not Found", "text/plain", b"Unknown test asset");
        };
        let mime = match path.extension().and_then(|ext| ext.to_str()) {
            Some("mjs" | "js") => "text/javascript",
            Some("html") => "text/html",
            Some("json") => "application/json",
            Some("css") => "text/css",
            Some("wasm") => "application/wasm",
            Some("png") => "image/png",
            Some("webm") => "video/webm",
            _ => "application/octet-stream",
        };
        respond(stream, "200 OK", mime, &bytes)
    }
}

fn decode_path(encoded: &str) -> Option<PathBuf> {
    let mut bytes = Vec::with_capacity(encoded.len());
    let mut input = encoded.bytes();
    while let Some(byte) = input.next() {
        bytes.push(if byte == b'%' {
            let high = (input.next()? as char).to_digit(16)?;
            let low = (input.next()? as char).to_digit(16)?;
            (high * 16 + low) as u8
        } else {
            byte
        });
    }
    let path = PathBuf::from(String::from_utf8(bytes).ok()?);
    (!path.as_os_str().is_empty()
        && path
            .components()
            .all(|part| matches!(part, Component::Normal(_))))
    .then_some(path)
}

fn read_asset(root: &Path, path: &Path) -> Option<Vec<u8>> {
    let root = root.canonicalize().ok()?;
    let path = root.join(path).canonicalize().ok()?;
    path.starts_with(&root)
        .then(|| fs::read(path).ok())
        .flatten()
}

fn respond(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
) -> io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n\r\n",
        body.len()
    )?;
    stream.write_all(body)
}

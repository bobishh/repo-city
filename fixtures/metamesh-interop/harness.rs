use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    env, fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Sender},
    },
    thread,
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(20);
const MATRIX_TIMEOUT: Duration = Duration::from_secs(600);
const SDK: &str = "sdk/packages/mesh-transport/transport-wasm";

struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

type Pending = Arc<Mutex<HashMap<u64, Sender<Value>>>>;

struct Lab {
    relay: String,
    input: Mutex<ChildStdin>,
    pending: Pending,
    next: AtomicU64,
}

impl Lab {
    fn start(executable: &Path) -> Result<(Self, Process)> {
        let mut process = Process(
            Command::new(executable)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()?,
        );
        let input = process.0.stdin.take().context("Missing lab stdin")?;
        let output = process.0.stdout.take().context("Missing lab stdout")?;
        let (ready, startup) = mpsc::channel();
        let pending = Pending::default();
        let replies = pending.clone();
        thread::spawn(move || {
            let mut lines = BufReader::new(output).lines();
            let first = lines
                .next()
                .and_then(|line| line.ok())
                .and_then(|line| serde_json::from_str::<Value>(&line).ok());
            if ready
                .send(first.and_then(|first| first["relay"].as_str().map(str::to_owned)))
                .is_err()
            {
                return;
            }
            for line in lines.map_while(Result::ok) {
                let Ok(reply) = serde_json::from_str::<Value>(&line) else {
                    break;
                };
                if let Some(id) = reply["id"].as_u64()
                    && let Some(sender) = replies.lock().unwrap().remove(&id)
                {
                    let _ = sender.send(reply);
                }
            }
            replies.lock().unwrap().clear();
        });
        let relay = startup
            .recv_timeout(TIMEOUT)
            .context("Native relay startup")?
            .context("Missing native relay URL")?;
        Ok((
            Self {
                relay,
                input: Mutex::new(input),
                pending,
                next: AtomicU64::new(0),
            },
            process,
        ))
    }

    fn call(&self, mut request: Value) -> Result<Value> {
        ensure!(request.is_object(), "Expected a native request object");
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        request["id"] = json!(id);
        let (sender, receiver) = mpsc::channel();
        self.pending.lock().unwrap().insert(id, sender);
        let result = (|| {
            {
                let mut input = self.input.lock().unwrap();
                writeln!(input, "{request}")?;
                input.flush()?;
            }
            let reply = receiver
                .recv_timeout(TIMEOUT)
                .with_context(|| format!("Native {}", request["op"]))?;
            if let Some(error) = reply["error"].as_str() {
                bail!("{error}");
            }
            Ok(reply["value"].clone())
        })();
        self.pending.lock().unwrap().remove(&id);
        result
    }
}

struct Server {
    host: String,
    files: HashMap<&'static str, (&'static str, Vec<u8>)>,
    lab: Option<Lab>,
    finished: Sender<Value>,
}

impl Server {
    fn serve(&self, mut socket: TcpStream) -> Result<()> {
        socket.set_read_timeout(Some(TIMEOUT))?;
        socket.set_write_timeout(Some(TIMEOUT))?;
        let mut input = BufReader::new(socket.try_clone()?);
        let mut line = String::new();
        input.read_line(&mut line)?;
        let request = line
            .split_whitespace()
            .take(2)
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let [method, path] = request.as_slice() else {
            return Ok(());
        };
        let mut length = 0;
        let mut valid_host = false;
        let mut json_body = false;
        loop {
            line.clear();
            if input.read_line(&mut line)? == 0 || line.trim().is_empty() {
                break;
            }
            if let Some((key, value)) = line.trim().split_once(':') {
                match key.to_ascii_lowercase().as_str() {
                    "content-length" => length = value.trim().parse()?,
                    "content-type" => json_body = value.trim() == "application/json",
                    "host" => valid_host = value.trim() == self.host,
                    _ => {}
                }
            }
        }

        if !valid_host {
            return respond(
                &mut socket,
                "400 Bad Request",
                "text/plain",
                b"Invalid host",
            );
        }
        let path = path.split('?').next().unwrap_or(path);
        if method == "GET" {
            if let Some((kind, data)) = self.files.get(path) {
                return respond(&mut socket, "200 OK", kind, data);
            }
            if path == "/relay" {
                let relay = self.lab.as_ref().map(|lab| lab.relay.as_str());
                return send_json(&mut socket, json!({"relay": relay}));
            }
        }
        if method == "POST" && json_body && length < 256 * 1024 {
            let mut bytes = vec![0; length];
            input.read_exact(&mut bytes)?;
            let body = serde_json::from_slice(&bytes)?;
            if path == "/native" {
                let result = self
                    .lab
                    .as_ref()
                    .context("No native relay in check mode")
                    .and_then(|lab| lab.call(body));
                return send_json(
                    &mut socket,
                    match result {
                        Ok(value) => json!({"value": value}),
                        Err(error) => json!({"error": error.to_string()}),
                    },
                );
            }
            if path == "/result" {
                send_json(&mut socket, json!({}))?;
                self.finished.send(body)?;
                return Ok(());
            }
        }
        respond(&mut socket, "404 Not Found", "text/plain", b"Not found")
    }
}

fn respond(socket: &mut TcpStream, status: &str, kind: &str, data: &[u8]) -> Result<()> {
    write!(
        socket,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        data.len()
    )?;
    socket.write_all(data)?;
    Ok(())
}

fn send_json(socket: &mut TcpStream, data: Value) -> Result<()> {
    respond(
        socket,
        "200 OK",
        "application/json",
        data.to_string().as_bytes(),
    )
}

fn assets(stage: &Path, fixture: &Path) -> Result<HashMap<&'static str, (&'static str, Vec<u8>)>> {
    let mut files = HashMap::from([
        ("/", ("text/html", b"<!doctype html><meta charset=utf-8><script type=module src=/matrix.mjs></script>".to_vec())),
        ("/peer", ("text/html", b"<!doctype html><meta charset=utf-8><script type=module src=/browser.mjs></script>".to_vec())),
    ]);
    for (url, kind, file) in [
        (
            "/browser.mjs",
            "text/javascript",
            fixture.join("browser.mjs"),
        ),
        (
            "/browser-checks.mjs",
            "text/javascript",
            fixture.join("browser-checks.mjs"),
        ),
        ("/matrix.mjs", "text/javascript", fixture.join("matrix.mjs")),
        (
            "/measure.mjs",
            "text/javascript",
            fixture.join("measure.mjs"),
        ),
        (
            "/measure.test.mjs",
            "text/javascript",
            fixture.join("measure.test.mjs"),
        ),
        (
            "/sdk/meta_mesh.js",
            "text/javascript",
            stage.join(SDK).join("meta_mesh.js"),
        ),
        (
            "/sdk/meta_mesh_bg.wasm",
            "application/wasm",
            stage.join(SDK).join("meta_mesh_bg.wasm"),
        ),
    ] {
        files.insert(
            url,
            (
                kind,
                fs::read(&file).with_context(|| file.display().to_string())?,
            ),
        );
    }
    Ok(files)
}

fn chrome(url: &str, profile: &Path) -> Result<Process> {
    let candidates = env::var_os("REPO_CITY_MESH_CHROME")
        .map(PathBuf::from)
        .map_or_else(
            || {
                [
                    "chromium",
                    "google-chrome",
                    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
                ]
                .map(PathBuf::from)
                .to_vec()
            },
            |executable| vec![executable],
        );
    for executable in candidates {
        let result = Command::new(&executable)
            .args([
                "--headless",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-background-timer-throttling",
                "--disable-backgrounding-occluded-windows",
                "--disable-renderer-backgrounding",
                "--host-resolver-rules=MAP stun.l.google.com ~NOTFOUND",
            ])
            .arg(format!("--user-data-dir={}", profile.display()))
            .arg(url)
            .stdout(Stdio::null())
            .spawn();
        match result {
            Ok(child) => return Ok(Process(child)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error).with_context(|| executable.display().to_string()),
        }
    }
    bail!("Chromium not found. Set REPO_CITY_MESH_CHROME to its executable.")
}

fn main() -> Result<()> {
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    let [mode, stage, fixture, native] = args.as_slice() else {
        bail!("Usage: repo-city-mesh-harness check|matrix STAGE FIXTURE NATIVE");
    };
    ensure!(mode == "check" || mode == "matrix", "Unknown mode {mode:?}");
    let stage = Path::new(stage);
    let fixture = Path::new(fixture);
    let (lab, _native) = if mode == "matrix" {
        let (lab, process) = Lab::start(Path::new(native))?;
        (Some(lab), Some(process))
    } else {
        (None, None)
    };
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let host = listener.local_addr()?.to_string();
    let (finished, result) = mpsc::channel();
    let server = Arc::new(Server {
        host: host.clone(),
        files: assets(stage, fixture)?,
        lab,
        finished,
    });
    thread::spawn(move || {
        for socket in listener.incoming().map_while(Result::ok) {
            let server = server.clone();
            thread::spawn(move || {
                if let Err(error) = server.serve(socket) {
                    eprintln!("Fixture server: {error:#}");
                }
            });
        }
    });
    let mut browser = chrome(
        &format!("http://{host}/?{}", mode.to_string_lossy()),
        &stage.join("chrome"),
    )?;
    let deadline = Instant::now() + MATRIX_TIMEOUT;
    let summary = loop {
        if let Ok(summary) = result.recv_timeout(Duration::from_secs(1)) {
            break summary;
        }
        if let Some(status) = browser.0.try_wait()? {
            bail!("Chromium exited before reporting results: {status}")
        }
        ensure!(Instant::now() < deadline, "Chromium fixture timed out");
    };
    for entry in summary["results"].as_array().into_iter().flatten() {
        println!("{entry}");
    }
    if let Some(error) = summary["error"].as_str() {
        bail!("{error}");
    }
    ensure!(summary["ok"] == true, "Fixture reported an invalid result");
    Ok(())
}

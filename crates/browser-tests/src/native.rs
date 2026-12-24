use serde_json::{Value, json};
use std::{
    env,
    io::{self, BufRead, BufReader, Read, Write},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[derive(Default)]
pub(crate) struct NativeFixture(Mutex<Option<Process>>);

struct Process {
    child: Child,
    invitation: Arc<Mutex<Option<String>>>,
    stderr: Option<JoinHandle<String>>,
    error: Option<String>,
}

impl NativeFixture {
    pub(crate) fn start(&self, body: &[u8]) -> io::Result<Value> {
        let binary = env::var_os("REPO_CITY_TEST_NATIVE_BINARY")
            .ok_or_else(|| io::Error::other("Native test binary is not configured"))?;
        let relay = env::var_os("REPO_CITY_TEST_MESH_RELAY")
            .ok_or_else(|| io::Error::other("MetaMesh test relay is not configured"))?;
        let command: Value = serde_json::from_slice(body)?;
        let mut active = self
            .0
            .lock()
            .map_err(|error| io::Error::other(error.to_string()))?;
        if active.is_some() {
            return Err(io::Error::other("A native test fixture is already open"));
        }
        let mut process = Command::new(binary);
        process
            .args(["native_browser_room_fixture", "--ignored", "--nocapture"])
            .env("REPO_CITY_MESH_RELAY", relay)
            .env_remove("REPO_CITY_TEST_BROWSER_INVITE")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(invitation) = command["invitation"].as_str() {
            process.env("REPO_CITY_TEST_BROWSER_INVITE", invitation);
        }
        let mut child = process.spawn()?;
        let stdout = child.stdout.take().expect("native fixture stdout");
        let mut stderr = child.stderr.take().expect("native fixture stderr");
        let invitation = Arc::new(Mutex::new(None));
        let expose = Arc::clone(&invitation);
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if line.starts_with("https://") && line.contains("#room=") {
                    *expose.lock().expect("native invitation") = Some(line);
                }
            }
        });
        *active = Some(Process {
            child,
            invitation,
            stderr: Some(thread::spawn(move || {
                let mut output = String::new();
                let _ = stderr.read_to_string(&mut output);
                output
            })),
            error: None,
        });
        Ok(json!({}))
    }

    pub(crate) fn status(&self) -> io::Result<Value> {
        let mut active = self
            .0
            .lock()
            .map_err(|error| io::Error::other(error.to_string()))?;
        let process = active
            .as_mut()
            .ok_or_else(|| io::Error::other("No native test fixture is open"))?;
        let status = process.child.try_wait()?;
        if let Some(status) = status
            && !status.success()
            && process.error.is_none()
        {
            let output = process
                .stderr
                .take()
                .and_then(|reader| reader.join().ok())
                .unwrap_or_default();
            process.error = Some(if output.is_empty() {
                format!("Native test exited {status}")
            } else {
                output
            });
        }
        let invitation = process
            .invitation
            .lock()
            .map_err(|error| io::Error::other(error.to_string()))?
            .clone();
        Ok(json!({"invitation": invitation, "error": process.error, "finished": status.is_some()}))
    }

    pub(crate) fn stop(&self) -> io::Result<Value> {
        let Some(mut process) = self
            .0
            .lock()
            .map_err(|error| io::Error::other(error.to_string()))?
            .take()
        else {
            return Ok(json!({}));
        };
        if let Some(mut input) = process.child.stdin.take() {
            let _ = input.write_all(b"done\n");
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        while process.child.try_wait()?.is_none() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(50));
        }
        if process.child.try_wait()?.is_none() {
            process.child.kill()?;
            process.child.wait()?;
        }
        Ok(json!({}))
    }
}

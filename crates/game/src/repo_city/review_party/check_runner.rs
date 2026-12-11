//! Execute a room's configured check against an isolated integration candidate.
use std::{path::Path, time::Duration};

#[cfg(unix)]
use std::{
    os::unix::process::CommandExt,
    path::PathBuf,
    process::{Command, Stdio},
    time::Instant,
};

pub(super) fn check(
    candidate: &Path,
    executable: &str,
    arguments: &[String],
) -> Result<(), String> {
    run(candidate, executable, arguments, Duration::from_secs(600))
}

#[cfg(unix)]
fn run(
    candidate: &Path,
    executable: &str,
    arguments: &[String],
    timeout: Duration,
) -> Result<(), String> {
    let candidate = candidate
        .canonicalize()
        .map_err(|error| error.to_string())?;
    let scratch = tempfile::tempdir().map_err(|error| error.to_string())?;
    let scratch_path = scratch
        .path()
        .canonicalize()
        .map_err(|error| error.to_string())?;
    let tools = tool_paths();
    let mut command = isolate(&candidate, &scratch_path, &tools)?;
    let search = tools.iter().filter(|path| path.ends_with("bin"));
    let path = std::env::join_paths(search).map_err(|error| error.to_string())?;
    command
        .arg(executable)
        .args(arguments)
        .current_dir(candidate)
        .env_clear()
        .env("PATH", path)
        .env("HOME", &scratch_path)
        .env("TMPDIR", &scratch_path)
        .env("LANG", "C")
        .env("CARGO_NET_OFFLINE", "true")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    if let Some(rustup) = tools.iter().find(|path| path.ends_with(".rustup")) {
        command.env("RUSTUP_HOME", rustup);
    }
    if let Some(registry) = tools.iter().find(|path| path.ends_with(".cargo/registry")) {
        let cargo = scratch_path.join(".cargo");
        std::fs::create_dir(&cargo).map_err(|error| error.to_string())?;
        std::os::unix::fs::symlink(registry, cargo.join("registry"))
            .map_err(|error| error.to_string())?;
        command.env("CARGO_HOME", cargo);
    }
    let mut child = command
        .spawn()
        .map_err(|error| format!("Could not start isolated room checks: {error}"))?;
    let deadline = Instant::now() + timeout;
    let result = loop {
        if Instant::now() >= deadline {
            break Err("Room verification timed out.".into());
        }
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break Ok(()),
            Ok(Some(status)) => {
                break Err(format!("Isolated room checks did not pass ({status})."));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(40)),
            Err(error) => break Err(error.to_string()),
        }
    };
    // The launcher created this process group for this check alone.
    unsafe { libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL) };
    let _ = child.wait();
    result
}

#[cfg(unix)]
fn tool_paths() -> Vec<PathBuf> {
    let mut tools = [
        "/usr/bin",
        "/bin",
        "/usr/sbin",
        "/sbin",
        "/usr/lib",
        "/usr/share",
        "/usr/local/bin",
        "/usr/local/lib",
        "/usr/local/share",
        "/opt/homebrew/bin",
        "/opt/homebrew/lib",
        "/opt/homebrew/share",
        "/opt/homebrew/opt",
        "/opt/homebrew/Cellar",
    ]
    .into_iter()
    .map(PathBuf::from)
    .collect::<Vec<_>>();
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        tools.extend([".cargo/bin", ".cargo/registry", ".rustup"].map(|path| home.join(path)));
    }
    tools.retain(|path| path.is_absolute() && path.exists());
    tools
}

#[cfg(target_os = "macos")]
fn isolate(candidate: &Path, scratch: &Path, tools: &[PathBuf]) -> Result<Command, String> {
    let entry = |path: &Path| -> Result<String, String> {
        let path = path.to_str().ok_or("Isolation requires UTF-8 paths.")?;
        if path.chars().any(|character| character.is_control()) {
            return Err("Isolation paths cannot contain control characters.".into());
        }
        Ok(format!(
            "(subpath \"{}\")",
            path.replace('\\', "\\\\").replace('"', "\\\"")
        ))
    };
    let mut read = Vec::new();
    for path in tools.iter().map(PathBuf::as_path).chain([
        Path::new("/System/Library"),
        Path::new("/Library/Developer"),
        Path::new("/Applications/Xcode.app"),
        candidate,
        scratch,
    ]) {
        read.push(entry(path)?);
        if let Ok(canonical) = path.canonicalize()
            && canonical != path
        {
            read.push(entry(&canonical)?);
        }
    }
    let profile = format!(
        r#"(version 1)
           (deny default)
           (import "dyld-support.sb")
           (allow process-exec process-fork sysctl-read)
           (allow signal (target self))
           (allow file-read-metadata)
           (allow file-read* file-map-executable {} (literal "/dev/null") (literal "/dev/urandom") (literal "/dev/random"))
           (allow file-write* {} {} (literal "/dev/null"))"#,
        read.join(" "),
        entry(candidate)?,
        entry(scratch)?,
    );
    let mut command = Command::new("/usr/bin/sandbox-exec");
    command.args(["-p", &profile, "--"]);
    Ok(command)
}

#[cfg(target_os = "linux")]
fn isolate(candidate: &Path, scratch: &Path, tools: &[PathBuf]) -> Result<Command, String> {
    let mut command = Command::new("/usr/bin/bwrap");
    command.args([
        "--unshare-all",
        "--die-with-parent",
        "--proc",
        "/proc",
        "--dev",
        "/dev",
        "--tmpfs",
        "/tmp",
    ]);
    for path in tools
        .iter()
        .cloned()
        .chain(["/lib", "/lib64", "/etc/ld.so.cache"].map(PathBuf::from))
    {
        if path.exists() {
            command.arg("--ro-bind").arg(&path).arg(&path);
        }
    }
    for path in [candidate, scratch] {
        command.arg("--bind").arg(path).arg(path);
    }
    command.arg("--chdir").arg(candidate).arg("--");
    Ok(command)
}

#[cfg(all(unix, not(any(target_os = "macos", target_os = "linux"))))]
fn isolate(_: &Path, _: &Path, _: &[PathBuf]) -> Result<Command, String> {
    Err("Isolated room verification is unavailable on this platform.".into())
}

#[cfg(not(unix))]
fn run(_: &Path, _: &str, _: &[String], _: Duration) -> Result<(), String> {
    Err("Isolated room verification is unavailable on this platform.".into())
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn check_can_write_to_candidate_and_has_a_deadline() {
        let candidate = tempfile::tempdir().unwrap();
        let result = run(
            candidate.path(),
            "/bin/sh",
            &["-c".into(), "printf checked > result".into()],
            Duration::from_secs(2),
        );
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(
            std::fs::read_to_string(candidate.path().join("result")).unwrap(),
            "checked"
        );
        let result = run(
            candidate.path(),
            "/bin/sleep",
            &["5".into()],
            Duration::from_millis(100),
        );
        assert_eq!(result.unwrap_err(), "Room verification timed out.");
    }
}

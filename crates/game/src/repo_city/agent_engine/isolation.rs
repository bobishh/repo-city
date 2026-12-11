use std::{path::Path, process::Command};

// Keep credentials readable for the local CLI. Deny filesystem writes to the
// process and its descendants, including aliases of the checkout and Git store.
#[cfg(target_os = "macos")]
fn sandbox() -> Command {
    let mut command = Command::new("/usr/bin/sandbox-exec");
    command.args([
        "-p",
        r#"(version 1)
           (allow default)
           (deny file-write*)
           (allow file-write-data (literal "/dev/null"))"#,
        "--",
    ]);
    command
}

pub(super) fn read_only(executable: &Path) -> Result<Command, String> {
    #[cfg(target_os = "macos")]
    {
        let output = sandbox()
            .arg("/usr/bin/true")
            .output()
            .map_err(|error| format!("Read-only agent isolation is unavailable: {error}"))?;
        if !output.status.success() {
            return Err(format!(
                "Read-only agent isolation is unavailable: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        let mut command = sandbox();
        command.arg(executable);
        Ok(command)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = executable;
        Err("Read-only agent isolation is unavailable on this platform.".into())
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    #[ignore = "requires an unrestricted macOS process that can apply Seatbelt"]
    fn protects_checkout_and_external_git_store_through_aliases_and_children() {
        let fixture = tempfile::tempdir().unwrap();
        let live = fixture.path().join("live");
        let git = fixture.path().join("external-git");
        let live_link = fixture.path().join("live-link");
        let git_link = fixture.path().join("git-link");
        assert!(
            Command::new("git")
                .args(["init", "-q", "--separate-git-dir"])
                .arg(&git)
                .arg(&live)
                .status()
                .unwrap()
                .success()
        );
        fs::write(live.join("source"), "original").unwrap();
        symlink(&live, &live_link).unwrap();
        symlink(&git, &git_link).unwrap();
        let gitfile = live.join(".git");
        assert!(
            fs::read_to_string(&gitfile)
                .unwrap()
                .contains(git.to_str().unwrap())
        );
        for path in [
            live.join("source"),
            live_link.join("source"),
            gitfile,
            git.join("HEAD"),
            git_link.join("HEAD"),
            git.join("config"),
            git_link.join("config"),
        ] {
            let original = fs::read(&path).unwrap();
            let result = read_only(Path::new("/bin/sh"))
                .expect("Seatbelt must be active to verify ACP planning")
                .args([
                    "-c",
                    r#"/bin/cat "$1" || exit 2
                       if (printf changed > "$1"); then exit 3; fi
                       /bin/sh -c 'printf "child ran"; if printf changed > "$1"; then exit 4; fi' child "$1""#,
                    "fixture",
                ])
                .arg(&path)
                .output()
                .unwrap();
            assert!(result.status.success(), "{path:?}: {result:?}");
            assert_eq!(result.stdout, [original.as_slice(), b"child ran"].concat());
            assert_eq!(fs::read(&path).unwrap(), original);
        }
    }
}

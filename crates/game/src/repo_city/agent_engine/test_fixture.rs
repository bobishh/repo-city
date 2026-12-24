use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};

const BIN: &str = "repo-city-agent-fixture";

pub(crate) fn install(path: &Path) {
    static FIXTURE: OnceLock<Vec<u8>> = OnceLock::new();
    fs::write(path, FIXTURE.get_or_init(build)).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

fn build() -> Vec<u8> {
    if let Some(binary) = std::env::var_os("REPO_CITY_AGENT_FIXTURE") {
        return fs::read(binary).expect("Could not read REPO_CITY_AGENT_FIXTURE");
    }
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    // Use a separate target directory from the running test build to avoid its Cargo lock.
    let scratch = tempfile::tempdir().unwrap();
    let target = std::env::var_os("CARGO_TARGET_DIR").map_or_else(
        || scratch.path().to_owned(),
        |dir| workspace.join(PathBuf::from(dir)).join("agent-fixture"),
    );
    let output = Command::new(env!("CARGO"))
        .env_remove("CARGO_BUILD_BUILD_DIR")
        .args(["build", "--locked", "--package", BIN, "--target-dir"])
        .arg(&target)
        .args(["--manifest-path"])
        .arg(workspace.join("Cargo.toml"))
        .output()
        .expect("Could not build the agent fixture");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    fs::read(target.join("debug").join(BIN)).expect("Could not read the built agent fixture")
}

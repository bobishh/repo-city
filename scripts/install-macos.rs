// Built directly with rustc so installation has no dependency on the app or Cargo.
use std::{
    env,
    ffi::CString,
    fs, io,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::Command,
};

fn swap(from: &Path, to: &Path, replacing: bool) -> io::Result<()> {
    unsafe extern "C" {
        fn renamex_np(
            from: *const std::ffi::c_char,
            to: *const std::ffi::c_char,
            flags: u32,
        ) -> i32;
    }
    const RENAME_SWAP: u32 = 2;
    const RENAME_EXCL: u32 = 4;
    let from = CString::new(from.as_os_str().as_bytes())?;
    let to = CString::new(to.as_os_str().as_bytes())?;
    let flags = if replacing { RENAME_SWAP } else { RENAME_EXCL };
    // SAFETY: Both NUL-terminated paths remain live for the synchronous call.
    if unsafe { renamex_np(from.as_ptr(), to.as_ptr(), flags) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn verify(app: &Path) -> io::Result<()> {
    if !Command::new("codesign")
        .args(["--verify", "--strict"])
        .arg(app)
        .status()?
        .success()
    {
        return Err(io::Error::other(format!(
            "Invalid signature on {}",
            app.display()
        )));
    }
    Ok(())
}

// Retain each previous copy until all destinations pass verification.
fn install(source: &Path, destinations: &[PathBuf]) -> io::Result<()> {
    let Some((dest, rest)) = destinations.split_first() else {
        return Ok(());
    };
    if dest.extension().is_none_or(|ext| ext != "app")
        || dest.is_symlink()
        || (dest.try_exists()? && !dest.is_dir())
        || source == dest
        || rest.contains(dest)
    {
        return Err(io::Error::other(format!(
            "Invalid destination {}",
            dest.display()
        )));
    }
    let parent = dest.parent().unwrap();
    fs::create_dir_all(parent)?;
    let stage = parent.join(format!(
        ".repo-city-install-{}-{}",
        std::process::id(),
        rest.len()
    ));
    fs::create_dir(&stage)?;
    let candidate = stage.join(dest.file_name().unwrap());
    let replacing = dest.try_exists()?;
    let result = (|| {
        if !Command::new("ditto")
            .arg(source)
            .arg(&candidate)
            .status()?
            .success()
        {
            return Err(io::Error::other("Could not copy app bundle"));
        }
        verify(&candidate)?;
        swap(&candidate, dest, replacing)
    })();
    if let Err(error) = result {
        let _ = fs::remove_dir_all(&stage);
        return Err(error);
    }
    let result = verify(dest).and_then(|()| install(source, rest));
    if result.is_err() {
        // Leave the old copy in staging if rollback itself fails.
        swap(dest, &candidate, replacing)?;
    }
    if let Err(error) = fs::remove_dir_all(&stage) {
        eprintln!("Could not clean {}: {error}", stage.display());
    }
    result
}

fn main() -> io::Result<()> {
    let args: Vec<PathBuf> = env::args_os().skip(1).map(PathBuf::from).collect();
    if args.len() < 2 {
        return Err(io::Error::other(
            "Expected source and destination app bundles",
        ));
    }
    verify(&args[0])?;
    install(&args[0], &args[1..])
}

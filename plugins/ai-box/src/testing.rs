//! What several tests need.

use std::{
    env, fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process,
    sync::atomic::{AtomicU32, Ordering},
    thread,
    time::Duration,
};

/// A new empty folder for one test.
pub fn temp_dir() -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let next = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = env::temp_dir().join(format!("mainlib-ai-box-{}-{next}", process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

/// A program of the shell. Another test may hold the new file open for a moment while it starts a
/// program, so it is tried until it runs.
pub fn script(file: &Path, text: &str) {
    fs::write(
        file,
        format!("#!/bin/bash\n[ \"$1\" = --is-ready ] && exit 0\n{text}\n"),
    )
    .unwrap();
    fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
    for _ in 0..200 {
        if process::Command::new(file)
            .arg("--is-ready")
            .status()
            .is_ok()
        {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("{} does not start", file.display());
}

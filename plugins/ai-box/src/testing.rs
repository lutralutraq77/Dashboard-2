//! What several tests need.

use std::{
    env, fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    process,
    sync::{
        OnceLock,
        atomic::{AtomicU32, Ordering},
    },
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

/// Where programs are looked for: first in `first`, then this computer's own ones. Without those that
/// ai-box can use, or a test would depend on what is installed here.
pub fn path_with(first: &Path) -> String {
    static OWN: OnceLock<PathBuf> = OnceLock::new();
    let own = OWN.get_or_init(|| {
        let own = temp_dir();
        for file in fs::read_dir("/usr/bin").unwrap().flatten() {
            let name = file.file_name();
            if !["ai-box", "podman", "docker", "systemd-run"].contains(&&*name.to_string_lossy()) {
                symlink(file.path(), own.join(name)).unwrap();
            }
        }
        own
    });
    format!("{}:{}", first.display(), own.display())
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

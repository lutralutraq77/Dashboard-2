//! What several tests need.

use std::{
    env, fs,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    process,
    sync::atomic::{AtomicU32, Ordering},
};

/// A new empty folder for one test.
pub fn temp_dir() -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let next = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = env::temp_dir().join(format!("mainlib-files-{}-{next}", process::id()));
    // As in `main`
    nix::sys::stat::umask(nix::sys::stat::Mode::empty());
    let _ = fs::remove_dir_all(&dir);
    make_dir(&dir);
    dir.canonicalize().unwrap()
}

/// A folder that only its owner may change, with those above it.
pub fn make_dir(dir: &Path) {
    let mut new = fs::DirBuilder::new();
    new.recursive(true).mode(0o755).create(dir).unwrap();
}

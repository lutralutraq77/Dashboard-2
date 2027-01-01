//! Projects that were made elsewhere: on the Files page, or with `ai-box program new` in a
//! terminal. They are folders in the space of AI Box that nobody put on the list yet.

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
};

use crate::{
    boxes::Boxes,
    files::{load, save},
};

/// Folders this program makes right now. They go on the list when they are ready.
#[derive(Default)]
pub struct Making(Mutex<HashSet<PathBuf>>);

impl Making {
    pub fn lock(&self) -> MutexGuard<'_, HashSet<PathBuf>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The folders in the space, without hidden ones and links.
fn folders_in(space: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(space) else {
        return Vec::new();
    };
    let real = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()));
    let seen = real.filter(|entry| !entry.file_name().as_encoded_bytes().starts_with(b"."));
    let mut folders: Vec<PathBuf> = seen.map(|entry| entry.path()).collect();
    folders.sort();
    folders
}

impl Boxes {
    /// Puts projects on the list that were made elsewhere, but none that a person took off it.
    pub fn find_new(&self) {
        // Waits for a folder that is being made, so that it is known as ours
        let making = self.making.lock();
        let Some(space) = self.state().space() else {
            return;
        };
        let folders = folders_in(&space);
        if space.is_dir() {
            self.forget_gone(&space);
        }
        // Looked at after the folders: a copy that starts now is not among them
        if self.state().is_working() {
            return;
        }
        let off = self.taken_off();
        for folder in folders {
            if making.contains(&folder) || off.contains(&folder) || self.state().has(&folder) {
                continue;
            }
            // One that AI Box refuses can still be added by hand, and then the page says why
            let _ = self.add_folder(folder);
        }
    }

    /// A folder that was taken off and is gone now can come back as another project. Without the
    /// space, which is a disk of its own, nothing is gone.
    fn forget_gone(&self, space: &Path) {
        let mut off = self.taken_off();
        let before = off.len();
        off.retain(|one| !one.starts_with(space) || one.is_dir());
        if off.len() < before {
            self.save_off(&off);
        }
    }

    fn save_off(&self, off: &[PathBuf]) {
        if let Err(error) = save(&self.files.taken_off(), &off) {
            eprintln!("{}: {error}", self.files.taken_off().display());
        }
    }

    fn taken_off(&self) -> Vec<PathBuf> {
        load(&self.files.taken_off()).unwrap_or_default()
    }

    /// Remembers whether a person took this folder off the list. Folders that are gone are
    /// forgotten, so a new project may have the same name.
    pub(crate) fn remember_off(&self, folder: &Path, is_off: bool) {
        let before = self.taken_off();
        let mut off = before.clone();
        off.retain(|one| one != folder && one.is_dir());
        if is_off {
            off.push(folder.to_path_buf());
        }
        if off != before {
            self.save_off(&off);
        }
    }
}

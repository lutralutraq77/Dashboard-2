//! What the plugin remembers, in `~/.local/state/mainlib/files`: stars, what agents may see, what can
//! be undone, copies that still run, and earlier versions. Only its owner can read it.

use std::{
    fs,
    io::{self, Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Serialize, de::DeserializeOwned};

/// Milliseconds since 1970.
pub fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |d| d.as_millis() as u64)
}

pub fn make_folder(folder: &Path) -> io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)
}

/// Writes a file that only its owner can read. It is complete or it is not there.
pub fn write(file: &Path, content: &[u8]) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        make_folder(folder)?;
    }
    let new = file.with_extension("new");
    let _ = fs::remove_file(&new);
    let mut out = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&new)?;
    out.write_all(content)?;
    out.sync_all()?;
    fs::rename(new, file)
}

/// A name that nobody can guess.
pub fn secret() -> io::Result<String> {
    let mut bytes = [0; 16];
    fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

#[derive(Clone)]
pub struct Store {
    pub folder: PathBuf,
}

impl Store {
    pub fn open(home: &Path) -> io::Result<Self> {
        let store = Self::at(home);
        make_folder(&store.folder)?;
        Ok(store)
    }

    /// The same without making its folder.
    pub fn at(home: &Path) -> Self {
        let folder = home.join(".local/state/mainlib/files");
        Self { folder }
    }

    pub fn save(&self, name: &str, value: &impl Serialize) {
        let saved = serde_json::to_vec(value)
            .map_err(io::Error::from)
            .and_then(|text| write(&self.folder.join(name), &text));
        if let Err(error) = saved {
            eprintln!("{name} could not be saved: {error}");
        }
    }

    pub fn remove(&self, name: &str) {
        let _ = fs::remove_file(self.folder.join(name));
    }

    /// What was saved. A file that cannot be read is kept beside, because the next save writes over it.
    pub fn load<T: DeserializeOwned + Default>(&self, name: &str) -> T {
        let file = self.folder.join(name);
        let Ok(text) = fs::read(&file) else {
            return T::default();
        };
        serde_json::from_slice(&text).unwrap_or_else(|error| {
            eprintln!("{name} makes no sense: {error}");
            let _ = fs::rename(&file, file.with_extension("broken"));
            T::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn what_is_saved_is_private_and_comes_back() {
        let store = Store::open(&temp_dir()).unwrap();
        assert_eq!(store.load::<Vec<u8>>("a.json"), Vec::<u8>::new());
        store.save("a.json", &[1, 2]);
        store.save("a.json", &[1, 2, 3]);
        assert_eq!(store.load::<Vec<u8>>("a.json"), [1, 2, 3]);
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&store.folder), 0o700);
        assert_eq!(mode(&store.folder.join("a.json")), 0o600);
        assert_eq!(fs::read_dir(&store.folder).unwrap().count(), 1);
    }

    #[test]
    fn a_broken_file_is_put_aside() {
        let store = Store::open(&temp_dir()).unwrap();
        fs::write(store.folder.join("a.json"), "{").unwrap();
        assert_eq!(store.load::<Vec<u8>>("a.json"), Vec::<u8>::new());
        assert_eq!(fs::read(store.folder.join("a.broken")).unwrap(), b"{");
        assert!(now() > 1_700_000_000_000);
    }
}

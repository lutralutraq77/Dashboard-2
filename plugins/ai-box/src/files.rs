//! What the plugin keeps for itself in the home folder: the list of projects and their chats.
//! Claude cannot reach it: a box holds one project folder and nothing else.

use std::{
    env, fs,
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Serialize, de::DeserializeOwned};

#[derive(Clone)]
pub struct Files {
    pub home: PathBuf,
    /// Everything here is of the plugin.
    pub state: PathBuf,
}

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

/// Writes a file only its owner can read. It is complete or it is not there.
pub fn save(file: &Path, value: &impl Serialize) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        make_folder(folder)?;
    }
    let new = file.with_extension("new");
    let mut out = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&new)?;
    out.write_all(&serde_json::to_vec(value)?)?;
    out.sync_all()?;
    fs::rename(new, file)
}

pub fn load<T: DeserializeOwned>(file: &Path) -> Option<T> {
    serde_json::from_slice(&fs::read(file).ok()?).ok()
}

impl Files {
    pub fn of_this_person() -> Result<Self, String> {
        let home = PathBuf::from(env::var_os("HOME").ok_or("HOME is not set")?);
        let files = Self::of(&home).map_err(|e| format!("{}: {e}", home.display()))?;
        make_folder(&files.state).map_err(|e| format!("{}: {e}", files.state.display()))?;
        Ok(files)
    }

    /// Without links in the way to the home folder, or `folders::too_much` would not know it.
    pub fn of(home: &Path) -> io::Result<Self> {
        let home = home.canonicalize()?;
        Ok(Self {
            state: home.join(".local/state/mainlib/ai-box"),
            home,
        })
    }

    pub fn projects(&self) -> PathBuf {
        self.state.join("projects")
    }

    pub fn project(&self, id: &str) -> PathBuf {
        self.projects().join(format!("{id}.json"))
    }

    /// The earlier chats of a project.
    pub fn chats(&self, id: &str) -> PathBuf {
        self.state.join("chats").join(id)
    }

    pub fn chat(&self, id: &str, n: u64) -> PathBuf {
        self.chats(id).join(format!("{n}.json"))
    }

    /// Where commits wait between the box and the other side.
    pub fn git(&self, id: &str) -> PathBuf {
        self.state.join("git").join(format!("{id}.git"))
    }

    /// Folders that a person took off the list.
    pub fn taken_off(&self) -> PathBuf {
        self.state.join("off.json")
    }

    pub fn models(&self) -> PathBuf {
        self.state.join("models.json")
    }

    /// Held by the program that has the boxes. Its plugin is in it.
    pub fn held(&self) -> PathBuf {
        self.state.join("held")
    }

    pub fn socket(&self) -> PathBuf {
        self.state.join("agents.sock")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn a_saved_file_is_private_and_comes_back() {
        let file = temp_dir().join("deep/x.json");
        assert_eq!(load::<Vec<u8>>(&file), None);
        save(&file, &[1, 2]).unwrap();
        assert_eq!(load(&file), Some(vec![1, 2]));
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let folder = file.parent().unwrap();
        assert_eq!(
            fs::metadata(folder).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            fs::read_dir(folder).unwrap().count(),
            1,
            "nothing is left over"
        );
    }
}

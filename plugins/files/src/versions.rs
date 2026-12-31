//! The versions of a file from before it was saved here, ten for each. They lie with what the plugin
//! remembers, so that only the person can read them, also of a file that others may read.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};

use plugin_kit::Refusal;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    keeper::{lock, new_id},
    paths::to_text,
    store::{Store, make_folder, now, write},
};

const KEPT: usize = 10;
/// Files with versions. The one that was saved longest ago goes first.
const MOST: usize = 500;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Version {
    pub id: String,
    /// When the file got this content, in milliseconds since 1970.
    pub when: i64,
}

type All = BTreeMap<String, Vec<Version>>;

pub struct Versions {
    store: Store,
    folder: PathBuf,
    /// By path, newest first.
    all: Mutex<All>,
}

impl Versions {
    pub fn open(store: &Store) -> Self {
        Self {
            folder: store.folder.join("versions"),
            all: Mutex::new(store.load("versions.json")),
            store: store.clone(),
        }
    }

    /// Keeps what a file holds now. Fails if it cannot, so that nothing is saved over it.
    pub fn keep(&self, path: &Path, content: &[u8], when: i64) -> Result<String, Refusal> {
        let id = new_id();
        make_folder(&self.folder)
            .and_then(|()| write(&self.folder.join(&id), content))
            .map_err(|e| {
                Refusal::new(format!("The version from before could not be kept: {e}."))
                    .hint("So nothing was saved.")
            })?;
        let mut all = lock(&self.all);
        let own = all.entry(to_text(path.as_os_str())).or_default();
        own.insert(
            0,
            Version {
                id: id.clone(),
                when,
            },
        );
        let old = own.split_off(own.len().min(KEPT));
        self.drop(&old);
        while all.len() > MOST {
            let newest = |own: &Vec<Version>| own.first().map(|v| v.id.clone());
            let oldest = all.iter().min_by_key(|(_, own)| newest(own));
            let Some(path) = oldest.map(|(path, _)| path.clone()) else {
                break;
            };
            self.drop(&all.remove(&path).unwrap_or_default());
        }
        self.store.save("versions.json", &*all);
        Ok(id)
    }

    fn drop(&self, versions: &[Version]) {
        for version in versions {
            let _ = fs::remove_file(self.folder.join(&version.id));
        }
    }

    pub fn list(&self, path: &Path) -> Value {
        let all = lock(&self.all);
        json!(
            all.get(&to_text(path.as_os_str()))
                .cloned()
                .unwrap_or_default()
        )
    }

    pub fn read(&self, path: &Path, id: &str) -> Result<Vec<u8>, Refusal> {
        let all = lock(&self.all);
        let own = all.get(&to_text(path.as_os_str()));
        let version = own.and_then(|own| own.iter().find(|v| v.id == id));
        let content = version.and_then(|v| fs::read(self.folder.join(&v.id)).ok());
        content.ok_or_else(|| Refusal::new("This version is not there any more."))
    }

    /// A file or a folder has another path now, and its versions go along.
    pub fn follow(&self, from: &Path, to: &Path) {
        let mut all = lock(&self.all);
        let moved = follow_all(&mut all, from, to);
        if moved {
            self.store.save("versions.json", &*all);
        }
    }

    /// Forgets files that are gone for longer than their copy in the Trash.
    pub fn tidy(&self) {
        let limit = now() - crate::trash::KEPT_DAYS * 24 * 3600 * 1000;
        let mut all = lock(&self.all);
        let gone = |path: &str, own: &[Version]| {
            let old = own
                .iter()
                .all(|v| v.id.parse().is_ok_and(|at: u64| at < limit));
            let path = PathBuf::from(crate::paths::from_text(path));
            old && matches!(path.symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
        };
        let paths: Vec<_> = all
            .iter()
            .filter(|(path, own)| gone(path, own))
            .map(|(path, _)| path.clone())
            .collect();
        if paths.is_empty() {
            return;
        }
        for path in paths {
            self.drop(&all.remove(&path).unwrap_or_default());
        }
        self.store.save("versions.json", &*all);
    }
}

fn follow_all(all: &mut All, from: &Path, to: &Path) -> bool {
    let inside = |path: &str| moved(path, from, to).map(|new| (path.to_string(), new));
    let moves: Vec<_> = all.keys().filter_map(|path| inside(path)).collect();
    for (old, new) in &moves {
        if let Some(own) = all.remove(old) {
            all.insert(new.clone(), own);
        }
    }
    !moves.is_empty()
}

/// The new path, as text, of something that was at or below `from`.
pub fn moved(path: &str, from: &Path, to: &Path) -> Option<String> {
    let (path, from) = (
        PathBuf::from(crate::paths::from_text(path)),
        from.to_path_buf(),
    );
    let below = path.strip_prefix(&from).ok()?;
    let new = match below.as_os_str().is_empty() {
        true => to.to_path_buf(),
        false => to.join(below),
    };
    Some(to_text(new.as_os_str()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;

    #[test]
    fn ten_versions_stay_and_go_along() {
        let store = Store::open(&temp_dir()).unwrap();
        let versions = Versions::open(&store);
        let file = Path::new("/a/b/file");
        let ids: Vec<_> = (0..12)
            .map(|n| versions.keep(file, format!("{n}").as_bytes(), n).unwrap())
            .collect();
        let list = versions.list(file);
        assert_eq!(list.as_array().unwrap().len(), KEPT);
        assert_eq!(
            (&list[0]["when"], &list[9]["when"]),
            (&json!(11), &json!(2))
        );
        assert_eq!(versions.read(file, &ids[11]).unwrap(), b"11");
        assert!(versions.read(file, &ids[0]).is_err(), "too old");
        assert!(versions.read(Path::new("/a/other"), &ids[11]).is_err());
        assert_eq!(
            fs::read_dir(store.folder.join("versions")).unwrap().count(),
            KEPT
        );
        versions.follow(Path::new("/a"), Path::new("/new"));
        // Also after the program started again
        let versions = Versions::open(&store);
        assert_eq!(versions.list(file), json!([]));
        assert_eq!(
            versions.read(Path::new("/new/b/file"), &ids[5]).unwrap(),
            b"5"
        );
        versions.tidy();
        assert_eq!(
            versions
                .list(Path::new("/new/b/file"))
                .as_array()
                .unwrap()
                .len(),
            10,
            "not old"
        );
    }

    #[test]
    fn only_what_is_inside_moves() {
        let to = |path: &str| moved(path, Path::new("/a/b"), Path::new("/c"));
        assert_eq!(to("/a/b").as_deref(), Some("/c"));
        assert_eq!(to("/a/b/x y").as_deref(), Some("/c/x y"));
        assert_eq!(to("/a/bc"), None);
        assert_eq!(to("/a"), None);
    }

    #[test]
    fn versions_of_a_file_that_is_gone_stay_as_long_as_the_trash() {
        const DAY: u64 = 24 * 3600 * 1000;
        let store = Store::open(&temp_dir()).unwrap();
        let versions = Versions::open(&store);
        let (young, old) = (Path::new("/gone/young"), Path::new("/gone/old"));
        for (file, days) in [(young, 29), (old, 31)] {
            versions.keep(file, b"a", 0).unwrap();
            let mut all = lock(&versions.all);
            let own = all.get_mut(&to_text(file.as_os_str())).unwrap();
            own[0].id = (now() - days * DAY).to_string();
        }
        versions.tidy();
        let many = |file: &Path| versions.list(file).as_array().unwrap().len();
        assert_eq!((many(young), many(old)), (1, 0));
    }

    #[test]
    fn only_so_many_files_have_versions() {
        let store = Store::open(&temp_dir()).unwrap();
        let versions = Versions::open(&store);
        for n in 0..=MOST {
            let file = PathBuf::from(format!("/a/{n}"));
            versions.keep(&file, b"", 0).unwrap();
        }
        let has = |n: usize| versions.list(Path::new(&format!("/a/{n}"))) != json!([]);
        assert!(!has(0));
        assert!((1..=MOST).all(has));
    }
}

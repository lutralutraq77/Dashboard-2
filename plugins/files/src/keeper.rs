//! Everything the program knows and does, for one person. The other files add to it: look.rs what is
//! shown, change.rs what is changed, jobs.rs copies, agents.rs what agents may.

use std::{
    collections::HashMap,
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
};

use nix::unistd::{Gid, Group, Uid, User};
use plugin_kit::{Events, Link, Refusal};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{
    agents::{Ask, Open, Said},
    disks::{is_own_tmp, mounts},
    finding::Finding,
    folder::{Folder, words, words_io},
    jobs::Jobs,
    passes::Passes,
    paths::{name_of, read, say, shown},
    sending::Sending,
    store::{Store, now},
    trash::Trash,
    undo::Change,
    uploads::Uploads,
    versions::Versions,
};

/// Where the program ai-box keeps the projects of everyone.
const BOXES: &str = "/srv/ai-box";

/// Who wants something.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Who {
    Person,
    Agent(String),
}

impl Who {
    pub fn is_person(&self) -> bool {
        *self == Self::Person
    }

    /// In front of what was done: `tidy: Moved a.txt`.
    pub fn before(&self, words: String) -> String {
        match self {
            Self::Person => words,
            Self::Agent(name) => format!("{name}: {words}"),
        }
    }
}

/// What is kept in state.json.
#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
pub struct State {
    /// Paths as text, in the order they were starred.
    pub starred: Vec<String>,
    /// What agents may see.
    pub open: Vec<Open>,
    pub asks: Vec<Ask>,
    /// What came of those, for the agents.
    pub said: Vec<Said>,
    pub undo: Vec<Change>,
}

pub struct Keeper {
    pub home: PathBuf,
    pub user: String,
    /// The part of the disk for AI Box, whether it is there or not.
    pub space: PathBuf,
    pub store: Store,
    pub trash: Trash,
    pub versions: Versions,
    pub events: Events,
    pub link: Link,
    pub jobs: Jobs,
    pub uploads: Uploads,
    pub sending: Sending,
    pub finding: Finding,
    pub passes: Passes,
    state: Mutex<State>,
    people: Mutex<HashMap<(bool, u32), String>>,
}

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // A request that crashed must not take the others along
    mutex.lock().unwrap_or_else(|broken| broken.into_inner())
}

/// A name that was never used before, for copies and the like.
pub fn new_id() -> String {
    static LAST: Mutex<u64> = Mutex::new(0);
    let mut last = lock(&LAST);
    *last = (*last + 1).max(now());
    last.to_string()
}

impl Keeper {
    pub fn open(home: &Path) -> Result<Arc<Self>, String> {
        let user = User::from_uid(Uid::effective()).ok().flatten();
        let user = user.map_or_else(|| Uid::effective().to_string(), |user| user.name);
        let space = Path::new(BOXES).join(&user);
        Self::open_with(home, &user, &space).map_err(|e| format!("{}: {e}", home.display()))
    }

    pub fn open_with(home: &Path, user: &str, space: &Path) -> io::Result<Arc<Self>> {
        let home = home.canonicalize()?;
        let store = Store::open(&home)?;
        let keeper = Arc::new(Self {
            user: user.into(),
            space: space.into(),
            trash: Trash::new(&home, space),
            versions: Versions::open(&store),
            events: Events::default(),
            link: Link::default(),
            jobs: Jobs::open(&store),
            uploads: Uploads::open(&store),
            sending: Sending::default(),
            finding: Finding::default(),
            passes: Passes::open(&store),
            state: Mutex::new(store.load("state.json")),
            people: Mutex::default(),
            home,
            store,
        });
        Ok(keeper)
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    /// Changes what is remembered, writes it down and tells the pages.
    pub fn change<T>(&self, run: impl FnOnce(&mut State) -> T) -> T {
        let mut state = self.state();
        let answer = run(&mut state);
        self.store.save("state.json", &*state);
        drop(state);
        self.tell();
        answer
    }

    /// Tells the pages that something is different now.
    pub fn tell(&self) {
        self.events.push("changed", json!({}));
    }

    pub fn say(&self, path: &Path) -> String {
        say(&self.home, path)
    }

    pub fn person(&self, uid: u32) -> String {
        let find = || User::from_uid(Uid::from_raw(uid)).ok().flatten();
        self.name(false, uid, || find().map(|user| user.name))
    }

    pub fn group(&self, gid: u32) -> String {
        let find = || Group::from_gid(Gid::from_raw(gid)).ok().flatten();
        self.name(true, gid, || find().map(|group| group.name))
    }

    /// One without a name is shown by its number.
    fn name(&self, group: bool, id: u32, find: impl FnOnce() -> Option<String>) -> String {
        let mut people = lock(&self.people);
        let name = people.entry((group, id));
        name.or_insert_with(|| find().unwrap_or_else(|| id.to_string()))
            .clone()
    }

    // Paths. What comes in is text from a page or an agent. What comes out is real, without links.

    /// A folder, or a file that a link leads to.
    pub fn real(&self, text: &str) -> Result<PathBuf, Refusal> {
        let path = read(&self.home, text)?;
        path.canonicalize().map_err(|e| self.why_not(&path, &e))
    }

    /// Something itself, also when it is a link. Only the folder around it is made real.
    pub fn item(&self, text: &str) -> Result<PathBuf, Refusal> {
        let path = read(&self.home, text)?;
        match (path.parent(), path.file_name()) {
            (Some(parent), Some(name)) => {
                let real = parent.canonicalize();
                Ok(real.map_err(|e| self.why_not(parent, &e))?.join(name))
            }
            _ => Ok(path),
        }
    }

    fn why_not(&self, path: &Path, error: &io::Error) -> Refusal {
        match error.kind() {
            io::ErrorKind::NotFound => {
                Refusal::new(format!("There is no {} here.", self.say(path)))
                    .hint("It may have been moved or deleted.")
            }
            io::ErrorKind::PermissionDenied => self.shut(path),
            _ => words_io(error, name_of(path)),
        }
    }

    /// Says whose folder keeps this person out.
    pub fn shut(&self, path: &Path) -> Refusal {
        let mut last = None;
        for step in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
            // The first that cannot be seen lies in the one that is closed
            let Ok(data) = fs::metadata(step) else { break };
            last = Some(std::os::unix::fs::MetadataExt::uid(&data));
        }
        let owner = last.map_or("its owner".into(), |uid| self.person(uid));
        Refusal::new(format!("Only {owner} may look in here."))
            .hint(format!("You are signed in as {}.", self.user))
            .code("closed")
    }

    /// Opens the folder around something.
    pub fn around(&self, path: &Path) -> Result<(Folder, std::ffi::OsString), Refusal> {
        Folder::around(path).map_err(|e| words(e, name_of(path)))
    }

    /// Why nothing in this folder can be changed, if so.
    pub fn closed(&self, folder: &Folder) -> Option<String> {
        if ["/tmp", "/var/tmp"]
            .iter()
            .any(|tmp| folder.path.starts_with(tmp))
            && is_own_tmp(&folder.path, &mounts())
        {
            return Some("This is not the server's own folder for short-lived files, which this page cannot reach. Use another one.".into());
        }
        folder.may_change().err()?;
        let path = &folder.path;
        let system = ["/etc", "/usr", "/boot"]
            .iter()
            .any(|s| path.starts_with(s));
        let owner = folder.own().map(|data| data.owner).unwrap_or(0);
        Some(match system || owner == 0 {
            true => "This belongs to the system. You can look, but only root can change it.".into(),
            false if owner == Uid::effective().as_raw() => {
                "You can look, but this folder is closed for changes.".into()
            }
            false => format!("Only {} can change what is in here.", self.person(owner)),
        })
    }

    /// Where the projects of AI Box are, if it is on this server.
    pub fn projects(&self) -> Option<PathBuf> {
        let projects = self.space.join("projects");
        projects.is_dir().then_some(projects)
    }

    /// Whether this is in AI Box, where Claude sees it.
    pub fn is_boxed(&self, path: &Path) -> bool {
        path.starts_with(self.space.join("projects"))
    }

    /// The project that something is in.
    pub fn project_of(&self, path: &Path) -> Option<String> {
        let below = path.strip_prefix(self.space.join("projects")).ok()?;
        below.components().next().map(|c| shown(c.as_os_str()))
    }

    /// Where a copy into this folder has to grow, if not in the folder itself.
    pub fn aside(&self, target: &Path) -> Option<PathBuf> {
        self.is_boxed(target).then(|| self.space.join("homes"))
    }

    /// Refuses what must never be moved, renamed or deleted, because this program needs it.
    pub fn must_stay(&self, path: &Path) -> Result<(), Refusal> {
        let own = crate::trash::is_own(&self.home, path);
        if own || self.home.starts_with(path) || path == self.space.join("projects") {
            return Err(Refusal::new(format!(
                "{} has to stay where it is.",
                self.say(path)
            )));
        }
        Ok(())
    }
}

/// `a.txt`, or `3 items`.
pub fn count<'a>(mut names: impl ExactSizeIterator<Item = &'a OsStr>) -> String {
    match names.len() {
        1 => names.next().map(shown).unwrap_or_default(),
        n => format!("{n} items"),
    }
}

pub fn count_paths(paths: &[PathBuf]) -> String {
    count(paths.iter().map(|path| name_of(path)))
}

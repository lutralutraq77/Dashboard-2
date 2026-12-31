//! The Trash, in the way that all Linux desktops share: https://specifications.freedesktop.org/trash
//! Each disk has its own, so that deleting never copies anything. A small file beside each thing says
//! where it was. Only what this plugin put there goes away by itself.

use std::{
    ffi::{OsStr, OsString},
    io::{Read, Write},
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    process::Command,
};

use nix::errno::Errno;
use plugin_kit::Refusal;

use crate::{
    disks::{disks, mounts, top_of},
    folder::{Data, Folder, words, words_io},
    paths::{from_text, name_of, numbered, to_text},
    store::{self, Store},
};

const FILES: &str = "files";
const INFO: &str = "info";
const END: &str = ".trashinfo";
/// Marks what this plugin threw away. Other programs pass over it.
const OURS: &str = "X-Mainlib=1";
pub const KEPT_DAYS: u64 = 30;
/// Longest name in the Trash, so that the ending and a number still fit.
const LONGEST: usize = 230;

pub struct Trash {
    home: PathBuf,
    user: u32,
    /// The part of the disk for AI Box. Its top belongs to root, and no box sees its folder `homes`.
    space: PathBuf,
    /// Where the list of the others is kept that this plugin used.
    store: Store,
}

const USED: &str = "trashes.json";

/// One thing in the Trash.
#[derive(Clone, Debug)]
pub struct Thrown {
    /// Where it lies now. This is also its name for the page.
    pub at: PathBuf,
    pub from: PathBuf,
    /// Milliseconds since 1970.
    pub when: u64,
    pub ours: bool,
    pub data: Data,
}

fn encode(path: &Path) -> String {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"/-_.~".contains(&b);
    let bytes = path.as_os_str().as_bytes().iter();
    bytes
        .map(|b| match plain(*b) {
            true => char::from(*b).to_string(),
            false => format!("%{b:02X}"),
        })
        .collect()
}

fn decode(text: &str) -> PathBuf {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let code = bytes.get(at + 1..at + 3).filter(|_| bytes[at] == b'%');
        let code = code.and_then(|code| std::str::from_utf8(code).ok());
        match code.and_then(|code| u8::from_str_radix(code, 16).ok()) {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    OsString::from_vec(out).into()
}

/// The time on the clock of this server, which is what the rules of the Trash ask for.
fn clock() -> String {
    let said = Command::new("date").arg("+%Y-%m-%dT%H:%M:%S").output();
    let said = said
        .ok()
        .and_then(|said| String::from_utf8(said.stdout).ok());
    let said = said.filter(|said| said.trim().len() == 19);
    said.map_or("1970-01-01T00:00:00".into(), |said| said.trim().into())
}

fn with_end(name: &OsStr) -> OsString {
    let mut name = name.to_os_string();
    name.push(END);
    name
}

/// Opens a folder of our own, and makes it if it is not there.
fn open_or_make(folder: &Folder, name: &str) -> nix::Result<Folder> {
    let name = OsStr::new(name);
    match folder.make(name, 0o700) {
        Err(Errno::EEXIST) => folder.inside(name),
        done => done,
    }
}

impl Trash {
    pub fn new(home: &Path, space: &Path) -> Self {
        Self {
            home: home.into(),
            space: space.into(),
            store: Store::at(home),
            user: nix::unistd::geteuid().as_raw(),
        }
    }

    pub fn own(&self) -> PathBuf {
        self.home.join(".local/share/Trash")
    }

    /// The Trash for things in this folder. It has to be on the same disk.
    fn for_folder(&self, folder: &Folder) -> Result<Folder, Refusal> {
        let own = self.own();
        let _ = store::make_folder(&own);
        let own = Folder::open(&own);
        let here = folder.disk().map_err(|e| words(e, name_of(&folder.path)))?;
        if let Ok(own) = own
            && own.disk().is_ok_and(|disk| disk == here)
        {
            return Ok(own);
        }
        let top = top_of(&folder.path);
        let open = || -> nix::Result<Folder> {
            let top = Folder::open(&top)?;
            if let Some(shared) = for_everyone(&top)
                && let Ok(mine) = open_or_make(&shared, &self.user.to_string())
            {
                return Ok(mine);
            }
            let top = match top.path == self.space {
                true => top.inside(OsStr::new("homes"))?,
                false => top,
            };
            let mine = open_or_make(&top, &format!(".Trash-{}", self.user))?;
            match mine.own()?.owner == self.user {
                true => Ok(mine),
                false => Err(Errno::EACCES),
            }
        };
        // One that could not be found again would swallow things
        let known = |trash: Folder| match self.remember(&trash.path) {
            true => Ok(trash),
            false => Err(Errno::EIO),
        };
        open().and_then(known).map_err(|_| {
            let (top, user) = (top.display(), self.user);
            let slash = if top.to_string().ends_with('/') { "" } else { "/" };
            Refusal::new("This disk has no Trash that you may use, so nothing was deleted.").hint(
                format!("Someone with sudo can make one: sudo install -d -m 700 -o {user} \"{top}{slash}.Trash-{user}\""),
            )
        })
    }

    /// Moves something to the Trash. Gives the place where it lies there.
    pub fn put(&self, folder: &Folder, name: &OsStr) -> Result<PathBuf, Refusal> {
        let wrong = |e: Errno| words(e, name);
        folder.look(name).map_err(wrong)?;
        let trash = self.for_folder(folder)?;
        if trash.path.starts_with(folder.path.join(name)) || folder.path.starts_with(&trash.path) {
            return Err(Refusal::new("The Trash itself cannot be deleted."));
        }
        let files = open_or_make(&trash, FILES).map_err(wrong)?;
        let info = open_or_make(&trash, INFO).map_err(wrong)?;
        let from = folder.path.join(name);
        let from = match trash.path == self.own() {
            true => from.as_path(),
            false => {
                let top = top_of(&folder.path);
                from.strip_prefix(top).unwrap_or(&from)
            }
        };
        let text = format!(
            "[Trash Info]\nPath={}\nDeletionDate={}\n{OURS}\n",
            encode(from),
            clock()
        );
        // The end of a long name is not needed here: where it was says all of it
        let short = match name.as_bytes().len() > LONGEST {
            true => OsStr::from_bytes(&name.as_bytes()[..LONGEST]),
            false => name,
        };
        for n in 1..10_000 {
            let new = match n {
                1 => short.to_os_string(),
                n => numbered(short, n),
            };
            // The small file comes first, because it keeps the name for us
            let mut note = match info.create(&with_end(&new), 0o600) {
                Err(Errno::EEXIST) => continue,
                note => note.map_err(wrong)?,
            };
            let moved = note
                .write_all(text.as_bytes())
                .map_err(|e| words_io(&e, name))
                .and_then(|()| folder.rename(name, &files, &new).map_err(wrong));
            match moved {
                Ok(()) => return Ok(files.path.join(new)),
                Err(refusal) => {
                    let _ = info.remove_file(&with_end(&new));
                    if files.has(&new) && folder.has(name) {
                        continue;
                    }
                    return Err(refusal);
                }
            }
        }
        Err(words(Errno::EEXIST, name))
    }

    /// The others that this plugin used, also on disks that are not found by themselves.
    fn used(&self) -> Vec<PathBuf> {
        let used: Vec<String> = self.store.load(USED);
        used.iter().map(|path| from_text(path).into()).collect()
    }

    /// Keeps where a Trash is. Says whether it will be found from now on.
    fn remember(&self, place: &Path) -> bool {
        let used = self.used();
        if used.iter().any(|one| one == place) {
            return true;
        }
        let all = used.iter().map(PathBuf::as_path).chain([place]);
        let all: Vec<String> = all.map(|path| to_text(path.as_os_str())).collect();
        self.store.save(USED, &all);
        self.used().iter().any(|one| one == place)
    }

    /// Every Trash of this person that is there now.
    fn places(&self) -> Vec<Folder> {
        let boxes = self.space.join(format!("homes/.Trash-{}", self.user));
        let mut all = vec![self.own(), boxes];
        for top in disks(&mounts()) {
            all.push(top.join(format!(".Trash/{}", self.user)));
            all.push(top.join(format!(".Trash-{}", self.user)));
        }
        all.extend(self.used());
        all.sort();
        all.dedup();
        let mine = |place: &Folder| place.own().is_ok_and(|data| data.owner == self.user);
        all.iter()
            .filter_map(|place| Folder::open(place).ok())
            .filter(mine)
            .collect()
    }

    fn read(&self, place: &Folder, name: &OsStr) -> Option<Thrown> {
        let info = place.inside(OsStr::new(INFO)).ok()?;
        let files = place.inside(OsStr::new(FILES)).ok()?;
        let (file, note) = info.read(&with_end(name)).ok()?;
        let mut text = String::new();
        file.take(64 * 1024).read_to_string(&mut text).ok()?;
        let from = decode(text.lines().find_map(|line| line.strip_prefix("Path="))?);
        let from = match from.is_absolute() {
            true => from,
            false => top_of(&place.path).join(from),
        };
        Some(Thrown {
            at: files.path.join(name),
            from,
            when: u64::try_from(note.time()).unwrap_or(0),
            ours: text.lines().any(|line| line == OURS),
            data: files.look(name).ok()?,
        })
    }

    /// Everything in the Trash, newest first.
    pub fn list(&self) -> Vec<Thrown> {
        let mut all = Vec::new();
        for place in self.places() {
            let names = place.inside(OsStr::new(INFO)).and_then(|info| info.names());
            for name in names.unwrap_or_default() {
                if let Some(name) = name.as_bytes().strip_suffix(END.as_bytes()) {
                    all.extend(self.read(&place, OsStr::from_bytes(name)));
                }
            }
        }
        all.sort_by(|a, b| b.when.cmp(&a.when).then_with(|| a.at.cmp(&b.at)));
        all
    }

    /// One thing in the Trash, by where it lies. Nothing else on the disk can be named here.
    pub fn find(&self, at: &Path) -> Result<Thrown, Refusal> {
        let place = at.parent().and_then(Path::parent);
        let place = self
            .places()
            .into_iter()
            .find(|p| place == Some(p.path.as_path()));
        let found = place.and_then(|place| self.read(&place, at.file_name()?));
        found
            .filter(|found| found.at == at)
            .ok_or_else(|| Refusal::new("This is no longer in the Trash.").hint("Load it again."))
    }

    /// Takes the small file away, once the thing itself is somewhere else.
    fn forget(&self, at: &Path) {
        if let (Some(place), Some(name)) = (at.parent().and_then(Path::parent), at.file_name())
            && let Ok(info) = Folder::open(&place.join(INFO))
        {
            let _ = info.remove_file(&with_end(name));
        }
    }

    /// Puts something back where it was, or beside what has its name now. Gives its place.
    pub fn restore(&self, at: &Path) -> Result<PathBuf, Refusal> {
        let thrown = self.find(at)?;
        let name = name_of(&thrown.from).to_os_string();
        let gone = |_| {
            let parent = thrown.from.parent().unwrap_or(Path::new("/"));
            let parent = crate::paths::say(&self.home, parent);
            Refusal::new(format!("{parent} is not there any more."))
                .hint("Make that folder again first.")
        };
        let (to, _) = Folder::around(&thrown.from).map_err(gone)?;
        let (files, lies) = Folder::around(at).map_err(|e| words(e, &name))?;
        let new = place(&to, &name, |new| files.rename(&lies, &to, new));
        let new = new.map_err(|e| words(e, &name))?;
        self.forget(at);
        Ok(to.path.join(new))
    }

    /// The only thing that cannot be undone.
    pub fn erase(&self, at: &Path) -> Result<(), Refusal> {
        let thrown = self.find(at)?;
        let name = name_of(&thrown.from);
        let (files, lies) = Folder::around(at).map_err(|e| words(e, name))?;
        open_up(&files, &lies);
        files.remove(&lies).map_err(|e| words(e, name))?;
        self.forget(at);
        Ok(())
    }

    /// What was here for longer than 30 days. Things of other programs stay.
    pub fn old(&self, now: u64) -> Vec<PathBuf> {
        let old = |t: &Thrown| t.ours && t.when + KEPT_DAYS * 24 * 3600 * 1000 < now;
        self.list()
            .into_iter()
            .filter(old)
            .map(|thrown| thrown.at)
            .collect()
    }
}

/// The Trash that the administrator made for everyone on a disk. It needs the sticky bit, or anyone could
/// take things out of it.
fn for_everyone(top: &Folder) -> Option<Folder> {
    let shared = top.inside(OsStr::new(".Trash")).ok()?;
    let mode = shared.own().ok()?.mode;
    (mode & 0o1000 != 0).then_some(shared)
}

/// Folders without the right to write keep what is in them, also from their owner.
pub fn open_up(folder: &Folder, name: &OsStr) {
    let Ok(data) = folder.look(name) else { return };
    if !data.is_folder() {
        return;
    }
    if data.mode & 0o700 != 0o700 {
        let _ = folder.set_mode(name, data.mode & 0o777 | 0o700);
    }
    if let Ok(inside) = folder.inside(name) {
        for name in inside.names().unwrap_or_default() {
            open_up(&inside, &name);
        }
    }
}

/// Tries a name, and then the same with a number behind it, until one is free.
pub fn place(
    folder: &Folder,
    name: &OsStr,
    mut put: impl FnMut(&OsStr) -> nix::Result<()>,
) -> nix::Result<OsString> {
    let mut new = name.to_os_string();
    for n in 2..10_000 {
        // Asking first keeps a folder from being tried in vain
        if !folder.has(&new) {
            match put(&new) {
                Err(Errno::EEXIST | Errno::ENOTEMPTY) => {}
                Err(error) => return Err(error),
                Ok(()) => return Ok(new),
            }
        }
        new = numbered(name, n);
    }
    Err(Errno::EEXIST)
}

/// The things in a folder that a program must not touch: its own Trash and what it remembers.
pub fn is_own(home: &Path, path: &Path) -> bool {
    [".local/share/Trash", ".local/state/mainlib/files"]
        .iter()
        .any(|own| home.join(own).starts_with(path) || path.starts_with(home.join(own)))
}

/// The note beside something in the Trash gets a time in the past, for the tests.
#[cfg(test)]
pub fn age(at: &Path, days: u64) {
    let info = Folder::open(&at.parent().unwrap().parent().unwrap().join(INFO)).unwrap();
    let when = (store::now() - days * 24 * 3600 * 1000) as i64;
    info.set_time(&with_end(at.file_name().unwrap()), when * 1_000_000)
        .unwrap();
}

/// Reads a note again, for the tests.
#[cfg(test)]
pub fn note(at: &Path) -> String {
    let info = at.parent().unwrap().parent().unwrap().join(INFO);
    std::fs::read_to_string(info.join(with_end(at.file_name().unwrap()))).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};

    fn start() -> (PathBuf, Trash, Folder) {
        let home = temp_dir();
        fs::create_dir(home.join("docs")).unwrap();
        fs::write(home.join("docs/a b%é.txt"), "one").unwrap();
        let folder = Folder::open(&home.join("docs")).unwrap();
        (
            home.clone(),
            Trash::new(&home, Path::new("/srv/none")),
            folder,
        )
    }

    #[test]
    fn what_is_deleted_can_come_back() {
        let (home, trash, docs) = start();
        let name = OsStr::new("a b%é.txt");
        let at = trash.put(&docs, name).unwrap();
        assert!(!docs.has(name));
        assert_eq!(at, home.join(".local/share/Trash/files/a b%é.txt"));
        let text = note(&at);
        assert!(text.starts_with("[Trash Info]\nPath=/"), "{text}");
        assert!(
            text.contains("/docs/a%20b%25%C3%A9.txt\nDeletionDate=20"),
            "{text}"
        );
        // A second one with the same name
        fs::write(home.join("docs/a b%é.txt"), "two").unwrap();
        let second = trash.put(&docs, name).unwrap();
        assert_eq!(second.file_name().unwrap(), "a b%é (2).txt");
        let list = trash.list();
        assert_eq!(list.len(), 2);
        assert!(
            list.iter()
                .all(|t| t.from == home.join("docs/a b%é.txt") && t.ours)
        );
        assert_eq!(trash.restore(&at).unwrap(), home.join("docs/a b%é.txt"));
        assert_eq!(
            trash.restore(&second).unwrap(),
            home.join("docs/a b%é (2).txt")
        );
        assert_eq!(fs::read(home.join("docs/a b%é (2).txt")).unwrap(), b"two");
        assert!(trash.list().is_empty());
        assert_eq!(
            fs::read_dir(home.join(".local/share/Trash/info"))
                .unwrap()
                .count(),
            0
        );
        assert!(trash.restore(&at).unwrap_err().error.contains("no longer"));
    }

    #[test]
    fn a_folder_that_is_gone_is_named() {
        let (home, trash, docs) = start();
        let at = trash.put(&docs, OsStr::new("a b%é.txt")).unwrap();
        fs::remove_dir(home.join("docs")).unwrap();
        let said = trash.restore(&at).unwrap_err();
        assert_eq!(said.error, "~/docs is not there any more.");
        assert_eq!(trash.list().len(), 1, "it is still there");
    }

    #[test]
    fn deleting_for_good_takes_all_of_it_and_nothing_else() {
        let (home, trash, _) = start();
        fs::create_dir_all(home.join("full/deep")).unwrap();
        fs::write(home.join("full/deep/x"), "").unwrap();
        fs::write(home.join("keep"), "mine").unwrap();
        symlink(home.join("keep"), home.join("full/link")).unwrap();
        fs::set_permissions(home.join("full/deep"), fs::Permissions::from_mode(0o500)).unwrap();
        let here = Folder::open(&home).unwrap();
        let at = trash.put(&here, OsStr::new("full")).unwrap();
        trash.erase(&at).unwrap();
        assert!(!at.exists() && trash.list().is_empty());
        assert_eq!(fs::read(home.join("keep")).unwrap(), b"mine");
        // Only what lies in the Trash can be named
        for bad in [
            "keep",
            "docs",
            ".local/share/Trash/info/x",
            ".local/share/Trash/files/none",
        ] {
            assert!(trash.erase(&home.join(bad)).is_err(), "{bad}");
        }
        assert!(home.join("keep").exists());
    }

    #[test]
    fn only_our_own_old_things_go_away() {
        let (home, trash, docs) = start();
        let old = trash.put(&docs, OsStr::new("a b%é.txt")).unwrap();
        fs::write(home.join("docs/new"), "").unwrap();
        let new = trash.put(&docs, OsStr::new("new")).unwrap();
        let place = home.join(".local/share/Trash");
        fs::write(place.join("files/theirs"), "").unwrap();
        let text = "[Trash Info]\nPath=/x/theirs\nDeletionDate=2020-01-01T00:00:00\n";
        fs::write(place.join("info/theirs.trashinfo"), text).unwrap();
        for (at, days) in [(&old, 31), (&new, 29), (&place.join("files/theirs"), 400)] {
            age(at, days);
        }
        assert_eq!(trash.old(store::now()), [old]);
        assert_eq!(trash.list().len(), 3);
    }

    #[test]
    fn the_trash_does_not_swallow_itself() {
        let (home, trash, docs) = start();
        let at = trash.put(&docs, OsStr::new("a b%é.txt")).unwrap();
        let here = Folder::open(&home).unwrap();
        assert!(trash.put(&here, OsStr::new(".local")).is_err());
        let files = Folder::open(at.parent().unwrap()).unwrap();
        assert!(trash.put(&files, at.file_name().unwrap()).is_err());
        assert!(!trash.own().starts_with(&trash.space));
        assert!(is_own(&home, &home.join(".local")) && is_own(&home, &at));
        assert!(!is_own(&home, &home.join(".local/share/x")));
        let long = "x".repeat(255);
        fs::write(home.join(&long), "").unwrap();
        let at = trash.put(&here, OsStr::new(&long)).unwrap();
        assert_eq!(trash.restore(&at).unwrap(), home.join(long));
    }

    #[test]
    fn closed_folders_are_opened_up_all_the_way_down() {
        let (home, _, docs) = start();
        let closed = |path: &str, mode| {
            fs::set_permissions(home.join(path), fs::Permissions::from_mode(mode)).unwrap();
        };
        fs::create_dir_all(home.join("docs/a/b")).unwrap();
        fs::write(home.join("docs/a/b/c"), "").unwrap();
        closed("docs/a/b/c", 0o400);
        closed("docs/a/b", 0o055);
        closed("docs/a", 0o500);
        open_up(&docs, OsStr::new("a"));
        let mode = |path: &str| home.join(path).metadata().unwrap().permissions().mode() & 0o777;
        assert_eq!(
            (mode("docs/a"), mode("docs/a/b"), mode("docs/a/b/c")),
            (0o700, 0o755, 0o400)
        );
    }

    #[test]
    fn a_trash_for_everyone_is_only_used_if_it_is_safe() {
        let top = temp_dir();
        let folder = Folder::open(&top).unwrap();
        assert!(for_everyone(&folder).is_none());
        fs::create_dir(top.join(".Trash")).unwrap();
        for (bits, good) in [(0o777, false), (0o1777, true)] {
            fs::set_permissions(top.join(".Trash"), fs::Permissions::from_mode(bits)).unwrap();
            assert_eq!(for_everyone(&folder).is_some(), good);
        }
    }
}

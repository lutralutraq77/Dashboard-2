//! What is to be copied: every file, folder and link below some chosen things, and reading them.

use std::{
    ffi::{OsStr, OsString},
    os::unix::fs::FileExt,
    path::{Path, PathBuf},
};

use nix::errno::Errno;
use plugin_kit::Refusal;
use serde::{Deserialize, Serialize};

use crate::{
    folder::{Folder, Kind, words, words_io},
    paths::{from_text, shown, to_text},
};

/// Bytes that are read at once.
pub const PIECE: usize = 1024 * 1024;
/// More than this is not one copy any more.
const MOST: usize = 2_000_000;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    Folder,
    File,
    /// Where it leads to, as text.
    Link(String),
}

/// One thing in a copy.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Entry {
    /// The number of the chosen thing that it belongs to.
    pub of: usize,
    /// Its path below that, as text. Empty for the chosen thing itself.
    pub below: String,
    pub what: What,
    pub size: u64,
    /// Nanoseconds since 1970.
    pub changed: i64,
    pub mode: u32,
}

impl Entry {
    pub fn is_file(&self) -> bool {
        self.what == What::File
    }

    pub fn name(&self) -> OsString {
        from_text(self.below.rsplit('/').next().unwrap_or_default())
    }
}

/// The chosen things, each with the folder that it is in.
pub struct Source {
    items: Vec<(Folder, OsString)>,
}

#[derive(Default)]
pub struct Listed {
    pub entries: Vec<Entry>,
    /// Names of things that cannot be copied, such as sockets.
    pub left_out: Vec<String>,
}

/// A path below an open folder, step by step.
pub fn down(folder: &Folder, below: &Path) -> nix::Result<Folder> {
    let mut now = folder.inside(below.components().next().ok_or(Errno::EINVAL)?.as_os_str())?;
    for part in below.components().skip(1) {
        now = now.inside(part.as_os_str())?;
    }
    Ok(now)
}

impl Source {
    /// `paths` are real ones, except that the last part may be a link.
    pub fn open(paths: &[PathBuf]) -> Result<Self, Refusal> {
        let open = |path: &PathBuf| {
            let name = crate::paths::name_of(path);
            let (folder, name) = Folder::around(path).map_err(|e| words(e, name))?;
            folder.look(&name).map_err(|e| words(e, &name))?;
            Ok((folder, name))
        };
        let items = paths.iter().map(open).collect::<Result<_, Refusal>>()?;
        Ok(Self { items })
    }

    /// For a move that was interrupted while it took the originals away: some may be gone already.
    pub fn open_what_is_left(paths: &[PathBuf]) -> Result<Self, Refusal> {
        let around = |path: &PathBuf| {
            Folder::around(path).map_err(|e| words(e, crate::paths::name_of(path)))
        };
        let items = paths.iter().map(around).collect::<Result<_, Refusal>>()?;
        Ok(Self { items })
    }

    /// How a file is now: its size and its time. Nothing if it is not a file any more.
    pub fn look(&self, entry: &Entry) -> Option<(u64, i64)> {
        let (folder, name) = self.place(entry.of, &entry.below).ok()?;
        let now = folder.look(&name).ok()?;
        (now.kind == Kind::File).then_some((now.size, now.changed))
    }

    pub fn items(&self) -> &[(Folder, OsString)] {
        &self.items
    }

    /// Everything there is. `go_on` can end it early.
    pub fn list(&self, go_on: &dyn Fn() -> bool) -> Result<Listed, Refusal> {
        let mut out = Listed::default();
        for (of, (folder, name)) in self.items.iter().enumerate() {
            walk(folder, name, of, Path::new(""), &mut out, go_on)?;
        }
        Ok(out)
    }

    fn place(&self, of: usize, below: &str) -> nix::Result<(Folder, OsString)> {
        let (folder, name) = self.items.get(of).ok_or(Errno::ENOENT)?;
        let below = PathBuf::from(from_text(below));
        let Some(last) = below.file_name() else {
            return Ok((folder.inside_again()?, name.clone()));
        };
        let top = folder.inside(name)?;
        let parent = below.parent().filter(|p| !p.as_os_str().is_empty());
        let parent = match parent {
            Some(parent) => down(&top, parent)?,
            None => top,
        };
        Ok((parent, last.to_os_string()))
    }

    /// Opens one file of the list.
    pub fn read(&self, entry: &Entry) -> Result<Reader, Refusal> {
        let name = entry.name();
        let open = || {
            let (folder, name) = self.place(entry.of, &entry.below)?;
            folder.read(&name)
        };
        let (file, _) = open().map_err(|e| words(e, &self.name(entry)))?;
        Ok(Reader { file, name })
    }

    pub fn name(&self, entry: &Entry) -> OsString {
        match entry.below.is_empty() {
            true => self.items[entry.of].1.clone(),
            false => entry.name(),
        }
    }

    /// Whether a file is still as it was on the list.
    pub fn is_same(&self, entry: &Entry) -> bool {
        let look = || {
            let (folder, name) = self.place(entry.of, &entry.below)?;
            folder.look(&name)
        };
        look().is_ok_and(|now| match &entry.what {
            What::File => {
                now.kind == Kind::File && now.size == entry.size && now.changed == entry.changed
            }
            What::Folder => now.is_folder(),
            What::Link(_) => now.kind == Kind::Link,
        })
    }

    /// Takes away what was moved, from the inside out. Something that changed or came in the meantime
    /// stays, with the folders around it. Gives the names of those.
    pub fn remove(&self, entries: &[Entry]) -> Vec<String> {
        let mut stayed = Vec::new();
        for entry in entries.iter().rev() {
            let remove = || {
                let (folder, name) = self.place(entry.of, &entry.below)?;
                match entry.what {
                    What::Folder => folder.remove_empty(&name),
                    _ => folder.remove_file(&name),
                }
            };
            let same = self.is_same(entry);
            let done = if same { remove() } else { Err(Errno::EBUSY) };
            // With the folder around it, if this was asked twice because the answer got lost
            let gone = match self.place(entry.of, &entry.below) {
                Ok((folder, name)) => !folder.has(&name),
                Err(error) => error == Errno::ENOENT,
            };
            if done.is_err() && !gone {
                stayed.push(shown(&self.name(entry)));
            }
        }
        stayed
    }
}

pub struct Reader {
    file: std::fs::File,
    name: OsString,
}

impl Reader {
    /// The bytes from `at`. Fewer than asked only at the end.
    pub fn piece(&self, at: u64, most: usize) -> Result<Vec<u8>, Refusal> {
        let mut bytes = vec![0; most];
        let mut have = 0;
        while have < most {
            match self.file.read_at(&mut bytes[have..], at + have as u64) {
                Ok(0) => break,
                Ok(n) => have += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(words_io(&e, &self.name)),
            }
        }
        bytes.truncate(have);
        Ok(bytes)
    }
}

fn walk(
    folder: &Folder,
    name: &OsStr,
    of: usize,
    below: &Path,
    out: &mut Listed,
    go_on: &dyn Fn() -> bool,
) -> Result<(), Refusal> {
    let wrong = |e: Errno| match e {
        Errno::EACCES => Refusal::new(format!("You may not look in {}.", shown(name)))
            .hint("Nothing was copied. Leave it out, or ask its owner."),
        e => words(e, name),
    };
    if !go_on() {
        return Err(Refusal::new("It was stopped."));
    }
    if out.entries.len() >= MOST {
        return Err(Refusal::new("These are too many files at once.").hint("Copy them in parts."));
    }
    let data = folder.look(name).map_err(wrong)?;
    let what = match data.kind {
        Kind::File => What::File,
        Kind::Folder => What::Folder,
        Kind::Link => What::Link(to_text(&folder.leads_to(name).map_err(wrong)?)),
        Kind::Other => {
            out.left_out.push(shown(name));
            return Ok(());
        }
    };
    let size = if what == What::File { data.size } else { 0 };
    out.entries.push(Entry {
        of,
        below: to_text(below.as_os_str()),
        what,
        size,
        changed: data.changed,
        mode: data.mode & 0o777,
    });
    if data.is_folder() {
        let inside = folder.inside(name).map_err(wrong)?;
        let mut names = inside.names().map_err(wrong)?;
        names.sort();
        for name in names {
            walk(&inside, &name, of, &below.join(&name), out, go_on)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;
    use std::{fs, os::unix::ffi::OsStrExt, os::unix::fs::symlink};

    fn start() -> PathBuf {
        let top = temp_dir();
        fs::create_dir_all(top.join("a/deep")).unwrap();
        fs::write(top.join("a/one"), "1").unwrap();
        fs::write(top.join("a/deep/two\n"), "22").unwrap();
        fs::write(top.join("a/deep").join(OsStr::from_bytes(b"\xff")), "").unwrap();
        fs::write(top.join("b"), "x".repeat(PIECE + 5)).unwrap();
        symlink("nowhere", top.join("a/link")).unwrap();
        nix::unistd::mkfifo(&top.join("a/pipe"), nix::sys::stat::Mode::S_IRWXU).unwrap();
        top
    }

    #[test]
    fn everything_is_on_the_list_and_can_be_read() {
        let top = start();
        let source = Source::open(&[top.join("a"), top.join("b")]).unwrap();
        let list = source.list(&|| true).unwrap();
        let all: Vec<_> = list.entries.iter().map(|e| (e.of, &*e.below)).collect();
        assert_eq!(
            &all[..4],
            [(0, ""), (0, "deep"), (0, "deep/two\n"), (0, all[3].1)]
        );
        assert_eq!(&all[4..], [(0, "link"), (0, "one"), (1, "")]);
        assert_eq!(list.entries[4].what, What::Link("nowhere".into()));
        assert_eq!(list.left_out, ["pipe"]);
        assert_eq!(
            list.entries.iter().map(|e| e.size).sum::<u64>(),
            1 + 2 + PIECE as u64 + 5
        );
        let big = source.read(&list.entries[6]).unwrap();
        assert_eq!(big.piece(0, PIECE).unwrap().len(), PIECE);
        assert_eq!(big.piece(PIECE as u64, PIECE).unwrap(), b"xxxxx");
        assert_eq!(
            source.read(&list.entries[2]).unwrap().piece(0, 9).unwrap(),
            b"22"
        );
        assert!(
            source.read(&list.entries[3]).is_ok(),
            "a name that is not text"
        );
        assert!(source.list(&|| false).is_err());
        assert!(Source::open(&[top.join("none")]).is_err());
    }

    #[test]
    fn a_folder_that_becomes_a_link_leads_nowhere() {
        let top = start();
        fs::create_dir(top.join("closed")).unwrap();
        fs::write(top.join("closed/one"), "secret").unwrap();
        fs::write(top.join("closed/two\n"), "secret").unwrap();
        let source = Source::open(&[top.join("a")]).unwrap();
        let list = source.list(&|| true).unwrap();
        fs::remove_dir_all(top.join("a/deep")).unwrap();
        symlink(top.join("closed"), top.join("a/deep")).unwrap();
        assert!(source.read(&list.entries[2]).is_err());
        assert!(!source.is_same(&list.entries[2]) && !source.is_same(&list.entries[1]));
        let stayed = source.remove(&list.entries);
        assert!(stayed.contains(&"deep".into()), "{stayed:?}");
        assert!(top.join("closed/two\n").exists());
        fs::rename(top.join("a"), top.join("old")).unwrap();
        symlink(top.join("closed"), top.join("a")).unwrap();
        assert!(source.read(&list.entries[5]).is_err());
    }

    #[test]
    fn what_changed_in_the_meantime_is_not_taken_away() {
        let top = start();
        fs::remove_file(top.join("a/pipe")).unwrap();
        let source = Source::open(&[top.join("a"), top.join("b")]).unwrap();
        let list = source.list(&|| true).unwrap();
        fs::write(top.join("a/one"), "longer").unwrap();
        fs::write(top.join("a/deep/new"), "").unwrap();
        let stayed = source.remove(&list.entries);
        assert_eq!(stayed, ["one", "deep", "a"]);
        assert!(top.join("a/one").exists() && top.join("a/deep/new").exists());
        assert!(!top.join("b").exists() && !top.join("a/deep/two\n").exists());
        assert!(!top.join("a/link").is_symlink());
    }

    #[test]
    fn asking_twice_to_take_away_is_no_trouble() {
        let top = start();
        fs::remove_file(top.join("a/pipe")).unwrap();
        let source = Source::open(&[top.join("a")]).unwrap();
        let list = source.list(&|| true).unwrap();
        assert!(source.remove(&list.entries).is_empty());
        assert!(source.remove(&list.entries).is_empty());
    }
}

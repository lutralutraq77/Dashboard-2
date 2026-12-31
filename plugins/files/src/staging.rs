//! Where a copy grows until it is complete: a hidden folder on the disk where it ends. Only finished
//! things get their name in the folder that the person chose, in one step each.

use std::{
    ffi::{OsStr, OsString},
    fs::File,
    os::unix::fs::FileExt,
    path::{Path, PathBuf},
    sync::Mutex,
};

use nix::{errno::Errno, unistd};
use plugin_kit::Refusal;
use serde::{Deserialize, Serialize};

use crate::{
    crc::Crc,
    folder::{Data, Folder, Kind, words, words_io},
    paths::{as_text, as_text_if, from_text},
    secrets,
    trash::{Trash, open_up, place},
    tree::{Entry, PIECE, What, down},
};

/// Names of these folders begin like this, and no list shows them.
pub const HALF: &str = ".mainlib-files-";

/// What to do with a name that is taken.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Same {
    #[default]
    Both,
    Replace,
    Skip,
}

/// Something that got its name.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Placed {
    #[serde(with = "as_text")]
    pub path: PathBuf,
    pub id: (u64, u64),
    /// Where the thing with the same name lies in the Trash now, and where it was.
    #[serde(with = "as_text_if")]
    pub replaced: Option<PathBuf>,
}

pub struct Staging {
    pub target: Folder,
    around: Folder,
    name: OsString,
    half: Folder,
    share: Option<u32>,
    /// Nothing secret and no link gets through.
    clean: bool,
    open: Mutex<Option<(usize, String, File)>>,
}

/// The rights of a new thing. In a folder that a group shares, the group gets what its owner has.
pub fn rights(mode: u32, share: Option<u32>) -> u32 {
    match share {
        Some(_) => mode | (mode & 0o700) >> 3,
        None => mode,
    }
}

/// The name of the hidden folder of one copy.
pub fn half_name(id: &str) -> OsString {
    format!("{HALF}{id}").into()
}

pub fn is_half(name: &OsStr) -> bool {
    name.to_string_lossy().starts_with(HALF)
}

impl Staging {
    /// Opens the hidden folder of the copy `id`, also one that was begun before. `aside` is where it
    /// has to be instead of the target, on the same disk.
    pub fn open(target: &Path, id: &str, aside: Option<&Path>) -> Result<Self, Refusal> {
        let wrong = |e| words(e, crate::paths::name_of(target));
        let target = Folder::open(target).map_err(wrong)?;
        target.may_change().map_err(wrong)?;
        let around = Folder::open(aside.unwrap_or(&target.path)).map_err(wrong)?;
        let name = half_name(id);
        let half = match around.make(&name, 0o700) {
            Err(Errno::EEXIST) => around.inside(&name),
            done => done,
        };
        Ok(Self {
            share: target.shared_with(),
            half: half.map_err(wrong)?,
            clean: aside.is_some(),
            open: Mutex::default(),
            target,
            around,
            name,
        })
    }

    fn at(&self, entry: &Entry) -> nix::Result<(Folder, OsString)> {
        let top = OsString::from(entry.of.to_string());
        let below = PathBuf::from(from_text(&entry.below));
        let Some(last) = below.file_name() else {
            return Ok((self.half.inside_again()?, top));
        };
        let top = self.half.inside(&top)?;
        let parent = below.parent().filter(|p| !p.as_os_str().is_empty());
        let parent = match parent {
            Some(parent) => down(&top, parent)?,
            None => top,
        };
        Ok((parent, last.to_os_string()))
    }

    /// Whether secrets and links stay out.
    pub fn is_clean(&self) -> bool {
        self.clean
    }

    pub fn make(&self, entry: &Entry) -> Result<(), Refusal> {
        if self.clean && matches!(entry.what, What::Link(_)) {
            return Err(secrets::refusal(&entry.name()));
        }
        let make = || {
            let (folder, name) = self.at(entry)?;
            let done = match &entry.what {
                What::Link(to) => folder.link(&name, &from_text(to)),
                // Its owner has to get in until it is finished
                _ => folder
                    .make(&name, rights(entry.mode, self.share) | 0o700)
                    .map(|_| ()),
            };
            match done {
                // From before this program started again, and perhaps finished already
                Err(Errno::EEXIST) if entry.what == What::Folder => {
                    folder.set_mode(&name, rights(entry.mode, self.share) | 0o700)
                }
                Err(Errno::EEXIST) => Ok(()),
                done => done,
            }
        };
        make().map_err(|e| words(e, &entry.name()))
    }

    /// Whether a file is complete already.
    pub fn has(&self, entry: &Entry) -> bool {
        let look = || {
            let (folder, name) = self.at(entry)?;
            folder.look(&name)
        };
        look().is_ok_and(|now: Data| {
            now.kind == Kind::File && now.size == entry.size && now.changed == entry.changed
        })
    }

    pub fn write(&self, entry: &Entry, at: u64, bytes: &[u8]) -> Result<(), Refusal> {
        let mut open = self.open.lock().unwrap_or_else(|e| e.into_inner());
        let is_it =
            |(of, below, _): &(usize, String, File)| *of == entry.of && *below == entry.below;
        if !open.as_ref().is_some_and(is_it) {
            let get = || {
                let (folder, name) = self.at(entry)?;
                match folder.create(&name, 0o600) {
                    Err(Errno::EEXIST) => match folder.append(&name) {
                        // Finished before, as one that nobody may change
                        Err(Errno::EACCES) => {
                            folder.set_mode(&name, 0o600)?;
                            folder.append(&name)
                        }
                        done => done,
                    },
                    done => done,
                }
            };
            let file = get().map_err(|e| words(e, &entry.name()))?;
            *open = Some((entry.of, entry.below.clone(), file));
        }
        let Some((_, _, file)) = &*open else {
            return Err(words(Errno::EIO, &entry.name()));
        };
        file.write_all_at(bytes, at)
            .map_err(|e| words_io(&e, &entry.name()))
    }

    /// Ends a file: its length, rights and time. Gives false if it turned out to be a secret, and is
    /// gone again. `name` is what it will be called.
    pub fn finish(&self, entry: &Entry, size: u64, name: &OsStr) -> Result<bool, Refusal> {
        self.write(entry, 0, &[])?;
        let open = self.open.lock().unwrap_or_else(|e| e.into_inner()).take();
        let finish = || {
            let (folder, staged) = self.at(entry)?;
            if let Some((_, _, file)) = &open {
                let to_errno = |e: std::io::Error| Errno::from_raw(e.raw_os_error().unwrap_or(5));
                file.set_len(size).map_err(to_errno)?;
                unistd::fsync(file)?;
            }
            // Something inside a folder is called there what it is called here
            let name = match entry.below.is_empty() {
                true => name,
                false => staged.as_os_str(),
            };
            if self.clean && secrets::is_file_as(&folder, &staged, name) {
                folder.remove_file(&staged)?;
                return Ok(false);
            }
            self.dress(&folder, &staged, entry)?;
            Ok(true)
        };
        finish().map_err(|e| words(e, name))
    }

    /// Ends a folder, once everything is in it.
    pub fn finish_folder(&self, entry: &Entry) -> Result<(), Refusal> {
        let finish = || {
            let (folder, name) = self.at(entry)?;
            self.dress(&folder, &name, entry)
        };
        finish().map_err(|e| words(e, &entry.name()))
    }

    fn dress(&self, folder: &Folder, name: &OsStr, entry: &Entry) -> nix::Result<()> {
        if let Some(group) = self.share
            && folder.look(name)?.group != group
        {
            // Someone who is not in the group can still have the file
            let _ = folder.give_to(name, group);
        }
        set_rights(folder, name, rights(entry.mode, self.share))?;
        folder.set_time(name, entry.changed)
    }

    pub fn number(&self, entry: &Entry) -> Result<u32, Refusal> {
        let wrong = |e| words(e, &entry.name());
        let (folder, name) = self.at(entry).map_err(wrong)?;
        let (file, _) = folder.read(&name).map_err(wrong)?;
        let mut crc = Crc::default();
        let mut at = 0;
        let mut bytes = vec![0; PIECE];
        loop {
            match file.read_at(&mut bytes, at) {
                Ok(0) => return Ok(crc.number()),
                Ok(n) => {
                    crc.add(&bytes[..n]);
                    at += n as u64;
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(words_io(&e, &name)),
            }
        }
    }

    /// Gives a finished thing its name in the target. Nothing if that is taken and it was to be skipped.
    pub fn put(
        &self,
        of: usize,
        name: &OsStr,
        same: Same,
        trash: &Trash,
    ) -> Result<Option<Placed>, Refusal> {
        let staged = OsString::from(of.to_string());
        if self.clean {
            // The other server sent it, so this looks at what is really there
            secrets::check(&self.half, &staged, name)?;
        }
        put(&self.half, &staged, &self.target, name, same, trash)
    }

    pub fn holds(&self, of: usize) -> bool {
        self.half.has(OsStr::new(&of.to_string()))
    }

    /// Takes the hidden folder away, with everything that did not get a name.
    pub fn clear(&self) {
        if self.around.remove(&self.name).is_err() {
            // Folders that were finished can be closed for changes
            open_up(&self.around, &self.name);
            let _ = self.around.remove(&self.name);
        }
        self.target.sync();
    }
}

/// Changes who may use something, and keeps that a folder passes on its group. Such a folder cannot be
/// changed from in here: systemd forbids that mark to this program, also where it was there before.
pub fn set_rights(folder: &Folder, name: &OsStr, bits: u32) -> nix::Result<()> {
    let now = folder.look(name)?;
    if now.mode & 0o777 == bits {
        return Ok(());
    }
    let special = if now.is_folder() {
        now.mode & 0o7000
    } else {
        0
    };
    folder.set_mode(name, bits | special)
}

/// Moves something on the same disk to a folder, under a name that is free or becomes free.
pub fn put(
    from: &Folder,
    old: &OsStr,
    to: &Folder,
    name: &OsStr,
    same: Same,
    trash: &Trash,
) -> Result<Option<Placed>, Refusal> {
    let wrong = |e| words(e, name);
    let id = from.look(old).map_err(wrong)?.id();
    let placed = |new: OsString, replaced| {
        Ok(Some(Placed {
            path: to.path.join(new),
            id,
            replaced,
        }))
    };
    match same {
        Same::Both => {
            let new = place(to, name, |new| from.rename(old, to, new)).map_err(wrong)?;
            placed(new, None)
        }
        Same::Skip => match from.rename(old, to, name) {
            Ok(()) => placed(name.into(), None),
            Err(Errno::EEXIST | Errno::ENOTEMPTY) => Ok(None),
            Err(e) => Err(wrong(e)),
        },
        Same::Replace => {
            let before = match to.has(name) {
                true => Some(trash.put(to, name)?),
                false => None,
            };
            match from.rename(old, to, name) {
                Ok(()) => placed(name.into(), before),
                Err(e) => {
                    // What was there must not be missing now
                    if let Some(before) = before {
                        let _ = trash.restore(&before);
                    }
                    Err(wrong(e))
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{make_dir, temp_dir};
    use std::{
        fs,
        os::unix::fs::{MetadataExt, PermissionsExt},
    };

    fn entry(of: usize, below: &str, what: What, size: u64) -> Entry {
        Entry {
            of,
            below: below.into(),
            what,
            size,
            changed: 1_600_000_000_000_000_000,
            mode: 0o640,
        }
    }

    fn start() -> (PathBuf, Trash) {
        let home = temp_dir();
        make_dir(&home.join("to"));
        make_dir(&home.join("aside"));
        (home.clone(), Trash::new(&home, Path::new("/srv/none")))
    }

    #[test]
    fn a_copy_grows_aside_and_gets_its_name_at_the_end() {
        let (home, trash) = start();
        let staging = Staging::open(&home.join("to"), "j1", None).unwrap();
        let top = Entry {
            mode: 0o550,
            ..entry(0, "", What::Folder, 0)
        };
        let file = entry(0, "deep/x", What::File, 6);
        staging.make(&top).unwrap();
        staging.make(&entry(0, "deep", What::Folder, 0)).unwrap();
        staging
            .make(&entry(0, "way", What::Link("/etc".into()), 0))
            .unwrap();
        staging.write(&file, 3, b"def").unwrap();
        staging.write(&file, 0, b"abc").unwrap();
        assert!(!staging.has(&file));
        // This program ended in the middle and starts again
        drop(staging);
        let staging = Staging::open(&home.join("to"), "j1", None).unwrap();
        staging.make(&top).unwrap();
        staging.write(&file, 0, b"abcdef and more").unwrap();
        assert!(staging.finish(&file, 6, OsStr::new("x")).unwrap());
        assert!(staging.has(&file) && staging.holds(0) && !staging.holds(1));
        let mut crc = Crc::default();
        crc.add(b"abcdef");
        assert_eq!(staging.number(&file).unwrap(), crc.number());
        staging.finish_folder(&top).unwrap();
        assert_eq!(
            fs::read_dir(home.join("to")).unwrap().count(),
            1,
            "only the hidden folder"
        );
        assert!(is_half(
            &fs::read_dir(home.join("to"))
                .unwrap()
                .next()
                .unwrap()
                .unwrap()
                .file_name()
        ));

        let placed = staging
            .put(0, OsStr::new("new"), Same::Both, &trash)
            .unwrap()
            .unwrap();
        assert_eq!(placed.path, home.join("to/new"));
        staging.clear();
        assert_eq!(fs::read_dir(home.join("to")).unwrap().count(), 1);
        assert_eq!(fs::read(home.join("to/new/deep/x")).unwrap(), b"abcdef");
        let data = fs::metadata(home.join("to/new/deep/x")).unwrap();
        assert_eq!((data.mtime(), data.mode() & 0o777), (1_600_000_000, 0o640));
        let data = fs::metadata(home.join("to/new")).unwrap();
        assert_eq!((data.mtime(), data.mode() & 0o777), (1_600_000_000, 0o550));
        assert_eq!(
            fs::read_link(home.join("to/new/way")).unwrap(),
            Path::new("/etc")
        );
    }

    #[test]
    fn taken_names_are_kept_skipped_or_replaced() {
        let (home, trash) = start();
        let staging = Staging::open(&home.join("to"), "j2", None).unwrap();
        let put = |text: &str, same| {
            let file = entry(0, "", What::File, text.len() as u64);
            staging.write(&file, 0, text.as_bytes()).unwrap();
            staging
                .finish(&file, file.size, OsStr::new("a.txt"))
                .unwrap();
            staging.put(0, OsStr::new("a.txt"), same, &trash).unwrap()
        };
        let read = |name: &str| fs::read_to_string(home.join("to").join(name)).unwrap();
        assert_eq!(put("1", Same::Replace).unwrap().replaced, None);
        assert_eq!(
            put("2", Same::Both).unwrap().path,
            home.join("to/a (2).txt")
        );
        assert_eq!(put("3", Same::Skip), None);
        assert_eq!((read("a.txt"), read("a (2).txt")), ("1".into(), "2".into()));
        let replaced = put("4", Same::Replace).unwrap().replaced.unwrap();
        assert_eq!(read("a.txt"), "4");
        assert_eq!(fs::read(&replaced).unwrap(), b"1");
        assert_eq!(trash.list().len(), 1);
    }

    #[test]
    fn nothing_secret_gets_into_ai_box() {
        let (home, _) = start();
        let aside = home.join("aside");
        let staging = Staging::open(&home.join("to"), "j3", Some(&aside)).unwrap();
        assert_eq!(
            fs::read_dir(home.join("to")).unwrap().count(),
            0,
            "a box would see it grow"
        );
        let file = entry(0, "", What::File, 11);
        assert!(staging.is_clean());
        for (text, name, good) in [
            ("PRIVATE KEY", "a.pem", false),
            ("PRIVATE KEY", "about.md", true),
            ("CERTIFICATE", "b.pem", true),
        ] {
            staging.write(&file, 0, text.as_bytes()).unwrap();
            assert_eq!(
                staging.finish(&file, 11, OsStr::new(name)).unwrap(),
                good,
                "{name}"
            );
            assert_eq!(staging.holds(0), good);
        }
        staging.clear();
        assert_eq!(fs::read_dir(aside).unwrap().count(), 0);
    }

    #[test]
    fn a_folder_of_a_group_shares_what_is_new() {
        assert_eq!(rights(0o644, None), 0o644);
        assert_eq!(rights(0o644, Some(5)), 0o664);
        assert_eq!(rights(0o755, Some(5)), 0o775);
        assert_eq!(rights(0o600, Some(5)), 0o660);
        let (home, trash) = start();
        fs::set_permissions(home.join("to"), fs::Permissions::from_mode(0o2775)).unwrap();
        let staging = Staging::open(&home.join("to"), "j4", None).unwrap();
        let file = entry(0, "", What::File, 0);
        staging.finish(&file, 0, OsStr::new("a")).unwrap();
        staging
            .make(&Entry {
                mode: 0o755,
                ..entry(1, "", What::Folder, 0)
            })
            .unwrap();
        for of in [0, 1] {
            let name = of.to_string();
            staging
                .put(of, OsStr::new(&name), Same::Both, &trash)
                .unwrap();
        }
        let mode = |name: &str| fs::metadata(home.join("to").join(name)).unwrap().mode() & 0o7777;
        assert_eq!((mode("0"), mode("1")), (0o660, 0o2775));
        let to = Folder::open(&home.join("to")).unwrap();
        set_rights(&to, OsStr::new("1"), 0o750).unwrap();
        assert_eq!(mode("1"), 0o2750, "it still passes on its group");
    }

    #[test]
    fn a_finished_file_can_be_finished_and_written_again() {
        let (home, _) = start();
        let staging = Staging::open(&home.join("to"), "j5", None).unwrap();
        let file = Entry {
            mode: 0o444,
            ..entry(0, "", What::File, 3)
        };
        for text in [b"one", b"two"] {
            staging.write(&file, 0, text).unwrap();
            // The answer to the first got lost
            assert!(staging.finish(&file, 3, OsStr::new("a")).unwrap());
            assert!(staging.finish(&file, 3, OsStr::new("a")).unwrap());
        }
        let half = home.join("to").join(half_name("j5")).join("0");
        assert_eq!(fs::read(&half).unwrap(), b"two");
        assert_eq!(fs::metadata(half).unwrap().mode() & 0o777, 0o444);
    }

    #[test]
    fn a_false_name_does_not_get_a_secret_into_ai_box() {
        let (home, trash) = start();
        let aside = home.join("aside");
        let staging = Staging::open(&home.join("to"), "j6", Some(&aside)).unwrap();
        let link = entry(0, "", What::Link("/etc".into()), 0);
        assert!(staging.make(&link).is_err());
        // Finished under a harmless name, or not at all
        let file = entry(1, "", What::File, 1);
        staging.write(&file, 0, b"x").unwrap();
        assert!(staging.finish(&file, 1, OsStr::new("a.txt")).unwrap());
        staging.make(&entry(2, "", What::Folder, 0)).unwrap();
        let inside = entry(2, ".env", What::File, 1);
        staging.write(&inside, 0, b"x").unwrap();
        for (of, name) in [(1, ".env"), (2, "app")] {
            let said = staging.put(of, OsStr::new(name), Same::Both, &trash);
            assert_eq!(said.unwrap_err().code.as_deref(), Some("secret"));
        }
        assert!(!staging.finish(&inside, 1, OsStr::new("a.txt")).unwrap());
        assert_eq!(fs::read_dir(home.join("to")).unwrap().count(), 0);
        let good = staging.put(1, OsStr::new("a.txt"), Same::Both, &trash);
        assert!(good.unwrap().is_some());
    }

    #[test]
    fn two_files_at_once_do_not_get_mixed_up() {
        let (home, _) = start();
        let staging = Staging::open(&home.join("to"), "j9", None).unwrap();
        staging.make(&entry(0, "", What::Folder, 0)).unwrap();
        let files = ["a", "b"].map(|name| entry(0, name, What::File, 2));
        let other = entry(1, "", What::File, 2);
        let all = [&files[0], &files[1], &other];
        for (at, letter) in [(0, "x"), (1, "y")] {
            for (n, file) in all.iter().enumerate() {
                staging
                    .write(file, at, format!("{letter}{n}").as_bytes())
                    .unwrap();
            }
        }
        for (n, file) in all.iter().enumerate() {
            staging.write(file, 1, n.to_string().as_bytes()).unwrap();
            assert!(staging.finish(file, 2, OsStr::new("a.txt")).unwrap());
            let mut crc = Crc::default();
            crc.add(format!("x{n}").as_bytes());
            assert_eq!(staging.number(file).unwrap(), crc.number());
        }
    }

    #[test]
    fn a_folder_goes_on_passing_on_its_group() {
        let (home, _) = start();
        let folder = Folder::open(&home).unwrap();
        let mode = |name: &str| fs::metadata(home.join(name)).unwrap().mode() & 0o7777;
        let set = |name: &str, bits: u32| {
            fs::set_permissions(home.join(name), fs::Permissions::from_mode(bits)).unwrap();
        };
        fs::write(home.join("file"), "").unwrap();
        set("to", 0o2755);
        set("file", 0o4755);
        for name in ["to", "file"] {
            set_rights(&folder, OsStr::new(name), 0o750).unwrap();
        }
        assert_eq!((mode("to"), mode("file")), (0o2750, 0o750));
    }
}

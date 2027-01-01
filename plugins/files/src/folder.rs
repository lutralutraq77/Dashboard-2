//! One open folder, and everything that can be done in it. All of it goes by the open folder and a plain
//! name, and no link is followed. So a folder that is swapped for a link in the meantime leads nowhere.

use std::{
    ffi::{OsStr, OsString},
    fs::File,
    os::{
        fd::{AsRawFd, OwnedFd},
        unix::ffi::{OsStrExt, OsStringExt},
    },
    path::{Component, Path, PathBuf},
};

use nix::{
    dir::Dir,
    errno::Errno,
    fcntl::{self, AT_FDCWD, AtFlags, OFlag, RenameFlags},
    sys::stat::{self, FileStat, Mode, SFlag, UtimensatFlags},
    sys::time::TimeSpec,
    unistd::{self, AccessFlags, Gid, UnlinkatFlags},
};
use plugin_kit::Refusal;

use crate::paths::{shown, to_text};

type Result<T> = nix::Result<T>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    File,
    Folder,
    Link,
    /// A device, a socket and the like. They are shown, and otherwise left alone.
    Other,
}

/// What Linux knows about something without opening it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Data {
    pub kind: Kind,
    pub size: u64,
    /// Nanoseconds since 1970.
    pub changed: i64,
    /// Who may do what, without the kind.
    pub mode: u32,
    pub owner: u32,
    pub group: u32,
    pub dev: u64,
    pub ino: u64,
}

impl Data {
    fn new(s: &FileStat) -> Self {
        let kind = match SFlag::from_bits_truncate(s.st_mode & SFlag::S_IFMT.bits()) {
            SFlag::S_IFREG => Kind::File,
            SFlag::S_IFDIR => Kind::Folder,
            SFlag::S_IFLNK => Kind::Link,
            _ => Kind::Other,
        };
        Self {
            kind,
            size: u64::try_from(s.st_size).unwrap_or(0),
            changed: s
                .st_mtime
                .saturating_mul(1_000_000_000)
                .saturating_add(s.st_mtime_nsec),
            mode: s.st_mode & 0o7777,
            owner: s.st_uid,
            group: s.st_gid,
            dev: s.st_dev,
            ino: s.st_ino,
        }
    }

    pub fn is_folder(&self) -> bool {
        self.kind == Kind::Folder
    }

    /// Milliseconds since 1970.
    pub fn time(&self) -> i64 {
        self.changed / 1_000_000
    }

    /// Differs after each change of what is in a file, also when a new file took its place.
    pub fn mark(&self) -> String {
        format!("{}.{}.{}", self.ino, self.size, self.changed)
    }

    /// The same thing, whatever happened inside.
    pub fn is_same(&self, id: (u64, u64)) -> bool {
        (self.dev, self.ino) == id
    }

    pub fn id(&self) -> (u64, u64) {
        (self.dev, self.ino)
    }
}

pub struct Folder {
    fd: OwnedFd,
    pub path: PathBuf,
}

/// Only the thing itself, not what a link leads to, and without waiting for a pipe.
const ITSELF: OFlag = OFlag::O_NOFOLLOW
    .union(OFlag::O_NONBLOCK)
    .union(OFlag::O_CLOEXEC);

const FOLDER: OFlag = OFlag::O_RDONLY
    .union(OFlag::O_DIRECTORY)
    .union(OFlag::O_CLOEXEC);

/// A new file, and never one that is there.
const NEW: OFlag = OFlag::O_RDWR
    .union(OFlag::O_CREAT)
    .union(OFlag::O_EXCL)
    .union(OFlag::O_NOFOLLOW)
    .union(OFlag::O_CLOEXEC);

const THROUGH: OFlag = OFlag::O_PATH
    .union(OFlag::O_DIRECTORY)
    .union(OFlag::O_NOFOLLOW)
    .union(OFlag::O_CLOEXEC);

fn mode(bits: u32) -> Mode {
    Mode::from_bits_truncate(bits)
}

impl Folder {
    /// Opens a real path, step by step. A link anywhere in it is an error.
    pub fn open(path: &Path) -> Result<Self> {
        let mut fd = fcntl::openat(AT_FDCWD, "/", THROUGH, Mode::empty())?;
        for part in path.components() {
            match part {
                Component::RootDir => {}
                Component::Normal(name) => fd = fcntl::openat(&fd, name, THROUGH, Mode::empty())?,
                _ => return Err(Errno::EINVAL),
            }
        }
        Ok(Self {
            fd,
            path: path.to_path_buf(),
        })
    }

    /// The folder that something is in, and its name there.
    pub fn around(path: &Path) -> Result<(Self, OsString)> {
        let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
            return Err(Errno::EBUSY);
        };
        Ok((Self::open(parent)?, name.to_os_string()))
    }

    pub fn inside(&self, name: &OsStr) -> Result<Self> {
        plain(name)?;
        let fd = fcntl::openat(&self.fd, name, THROUGH, Mode::empty())?;
        Ok(Self {
            fd,
            path: self.path.join(name),
        })
    }

    /// Another handle for the same folder.
    pub fn inside_again(&self) -> Result<Self> {
        Ok(Self {
            fd: fcntl::openat(&self.fd, ".", THROUGH, Mode::empty())?,
            path: self.path.clone(),
        })
    }

    pub fn own(&self) -> Result<Data> {
        Ok(Data::new(&stat::fstat(&self.fd)?))
    }

    /// The disk that this is on, and the place where it is mounted. Only between folders that have both
    /// in common can something get another place without being copied.
    pub fn disk(&self) -> Result<(u64, u64)> {
        let about = format!("/proc/self/fdinfo/{}", self.fd.as_raw_fd());
        let about = std::fs::read_to_string(about).unwrap_or_default();
        let mount = about.lines().find_map(|line| line.strip_prefix("mnt_id:"));
        let mount = mount.and_then(|number| number.trim().parse().ok());
        Ok((self.own()?.dev, mount.unwrap_or(0)))
    }

    /// Something in here itself, also when it is a link.
    pub fn look(&self, name: &OsStr) -> Result<Data> {
        plain(name)?;
        let flags = AtFlags::AT_SYMLINK_NOFOLLOW;
        Ok(Data::new(&stat::fstatat(&self.fd, name, flags)?))
    }

    /// What a link leads to in the end, or the thing itself. Only for showing.
    pub fn look_through(&self, name: &OsStr) -> Result<Data> {
        plain(name)?;
        Ok(Data::new(&stat::fstatat(&self.fd, name, AtFlags::empty())?))
    }

    pub fn has(&self, name: &OsStr) -> bool {
        !matches!(self.look(name), Err(Errno::ENOENT))
    }

    pub fn names(&self) -> Result<Vec<OsString>> {
        let flags = FOLDER;
        let mut dir = Dir::openat(&self.fd, ".", flags, Mode::empty())?;
        let mut names = Vec::new();
        for entry in dir.iter() {
            let entry = entry?;
            let name = entry.file_name().to_bytes();
            if name != b"." && name != b".." {
                names.push(OsString::from_vec(name.to_vec()));
            }
        }
        Ok(names)
    }

    fn allows(&self, what: AccessFlags) -> Result<()> {
        unistd::faccessat(&self.fd, ".", what, AtFlags::AT_EACCESS)
    }

    pub fn may_list(&self) -> bool {
        self.allows(AccessFlags::R_OK.union(AccessFlags::X_OK))
            .is_ok()
    }

    /// Whether things can be put in here and taken out, in the words of Linux if not.
    pub fn may_change(&self) -> Result<()> {
        self.allows(AccessFlags::W_OK.union(AccessFlags::X_OK))
    }

    pub fn may_read(&self, name: &OsStr) -> bool {
        self.may(name, AccessFlags::R_OK)
    }

    pub fn may_write(&self, name: &OsStr) -> bool {
        self.may(name, AccessFlags::W_OK)
    }

    fn may(&self, name: &OsStr, what: AccessFlags) -> bool {
        unistd::faccessat(&self.fd, name, what, AtFlags::AT_EACCESS).is_ok()
    }

    /// Opens a plain file for reading. Anything else is refused, because a pipe would wait for ever.
    pub fn read(&self, name: &OsStr) -> Result<(File, Data)> {
        plain(name)?;
        let flags = OFlag::O_RDONLY.union(ITSELF);
        let fd = fcntl::openat(&self.fd, name, flags, Mode::empty())?;
        let data = Data::new(&stat::fstat(&fd)?);
        match data.kind {
            Kind::File => Ok((File::from(fd), data)),
            Kind::Folder => Err(Errno::EISDIR),
            _ => Err(Errno::ENOTSUP),
        }
    }

    /// A new file. What has this name stays, and then this fails.
    pub fn create(&self, name: &OsStr, bits: u32) -> Result<File> {
        plain(name)?;
        Ok(File::from(fcntl::openat(&self.fd, name, NEW, mode(bits))?))
    }

    /// Goes on with a file of our own that `create` made before.
    pub fn append(&self, name: &OsStr) -> Result<File> {
        plain(name)?;
        let flags = OFlag::O_RDWR.union(ITSELF);
        let fd = fcntl::openat(&self.fd, name, flags, Mode::empty())?;
        match Data::new(&stat::fstat(&fd)?).kind {
            Kind::File => Ok(File::from(fd)),
            _ => Err(Errno::ENOTSUP),
        }
    }

    pub fn make(&self, name: &OsStr, bits: u32) -> Result<Self> {
        plain(name)?;
        stat::mkdirat(&self.fd, name, mode(bits))?;
        self.inside(name)
    }

    pub fn link(&self, name: &OsStr, to: &OsStr) -> Result<()> {
        plain(name)?;
        unistd::symlinkat(to, &self.fd, name)
    }

    pub fn leads_to(&self, name: &OsStr) -> Result<OsString> {
        plain(name)?;
        fcntl::readlinkat(&self.fd, name)
    }

    /// Gives something another name or place on the same disk. Never over something that is there.
    pub fn rename(&self, name: &OsStr, to: &Self, new: &OsStr) -> Result<()> {
        match self.rename_now(name, to, new) {
            Err(Errno::EACCES) => self.rename_closed(name, to, new),
            done => done,
        }
    }

    /// A folder that its owner closed for changes. Linux writes in it when it gets another place, so it
    /// is open for that moment.
    fn rename_closed(&self, name: &OsStr, to: &Self, new: &OsStr) -> Result<()> {
        let data = self.look(name)?;
        let is_closed = data.is_folder() && data.mode & 0o200 == 0;
        if !is_closed || self.set_mode(name, data.mode | 0o200).is_err() {
            return Err(Errno::EACCES);
        }
        let done = self.rename_now(name, to, new);
        let (folder, name) = match done {
            Ok(()) => (to, new),
            Err(_) => (self, name),
        };
        let _ = folder.set_mode(name, data.mode);
        done
    }

    fn rename_now(&self, name: &OsStr, to: &Self, new: &OsStr) -> Result<()> {
        plain(name)?;
        plain(new)?;
        let flags = RenameFlags::RENAME_NOREPLACE;
        match fcntl::renameat2(&self.fd, name, &to.fd, new, flags) {
            // Some disks of other systems cannot promise it, so this looks first
            Err(Errno::EINVAL | Errno::ENOSYS) if to.look(new) == Err(Errno::ENOENT) => {
                fcntl::renameat(&self.fd, name, &to.fd, new)
            }
            done => done,
        }
    }

    /// Puts a finished file in the place of another in one step.
    pub fn swap_in(&self, name: &OsStr, over: &OsStr) -> Result<()> {
        plain(name)?;
        plain(over)?;
        fcntl::renameat(&self.fd, name, &self.fd, over)
    }

    pub fn set_mode(&self, name: &OsStr, bits: u32) -> Result<()> {
        // Through an open handle, because Linux would follow a link here
        plain(name)?;
        let flags = OFlag::O_RDONLY.union(ITSELF);
        match fcntl::openat(&self.fd, name, flags, Mode::empty()) {
            Ok(fd) => stat::fchmod(&fd, mode(bits)),
            // Its owner may have closed it for themselves
            Err(Errno::EACCES) if self.look(name)?.kind != Kind::Link => stat::fchmodat(
                &self.fd,
                name,
                mode(bits),
                stat::FchmodatFlags::FollowSymlink,
            ),
            Err(error) => Err(error),
        }
    }

    /// Gives something new to a group that shares this folder, if this person is in it.
    pub fn give_to(&self, name: &OsStr, group: u32) -> Result<()> {
        plain(name)?;
        let group = Some(Gid::from_raw(group));
        unistd::fchownat(&self.fd, name, None, group, AtFlags::AT_SYMLINK_NOFOLLOW)
    }

    pub fn set_time(&self, name: &OsStr, changed: i64) -> Result<()> {
        plain(name)?;
        let time = TimeSpec::new(
            changed.div_euclid(1_000_000_000),
            changed.rem_euclid(1_000_000_000),
        );
        let flag = UtimensatFlags::NoFollowSymlink;
        stat::utimensat(&self.fd, name, &time, &time, flag)
    }

    pub fn remove_file(&self, name: &OsStr) -> Result<()> {
        plain(name)?;
        unistd::unlinkat(&self.fd, name, UnlinkatFlags::NoRemoveDir)
    }

    pub fn remove_empty(&self, name: &OsStr) -> Result<()> {
        plain(name)?;
        unistd::unlinkat(&self.fd, name, UnlinkatFlags::RemoveDir)
    }

    /// Deletes something with everything in it. Links in it are deleted, never followed.
    pub fn remove(&self, name: &OsStr) -> Result<()> {
        if !self.look(name)?.is_folder() {
            return self.remove_file(name);
        }
        let inside = self.inside(name)?;
        for one in inside.names()? {
            inside.remove(&one)?;
        }
        self.remove_empty(name)
    }

    /// The group that shares this folder: its members may change what is in here.
    pub fn shared_with(&self) -> Option<u32> {
        let own = self.own().ok()?;
        (own.mode & 0o020 != 0).then_some(own.group)
    }

    /// Writes to the disk that names in here changed.
    pub fn sync(&self) {
        let flags = FOLDER;
        if let Ok(fd) = fcntl::openat(&self.fd, ".", flags, Mode::empty()) {
            let _ = unistd::fsync(&fd);
        }
    }
}

/// Only names go in, or a path could lead out of the folder.
fn plain(name: &OsStr) -> Result<()> {
    let bytes = name.as_bytes();
    let bad = bytes.is_empty() || bytes == b"." || bytes == b".." || bytes.contains(&b'/');
    if bad { Err(Errno::EINVAL) } else { Ok(()) }
}

/// The code of a refusal when a move needs a copy.
pub const OTHER_DISK: &str = "other_disk";

/// What Linux said, in plain words. `name` is what it was about.
pub fn words(error: Errno, name: &OsStr) -> Refusal {
    // While something is copied it has no name yet
    let name = match name.is_empty() {
        true => "the copy".into(),
        false => shown(name),
    };
    let (text, hint) = match error {
        Errno::ENOENT => (
            format!("There is no {name} here."),
            "It may have been moved or deleted.",
        ),
        Errno::EACCES | Errno::EPERM => (
            format!("You may not do that with {name}."),
            "It belongs to someone else, or the system.",
        ),
        Errno::EROFS => (
            format!("{name} can only be looked at here."),
            "This belongs to the system, or its disk only allows reading.",
        ),
        Errno::ENOSPC | Errno::EDQUOT => (
            format!("There is no room left for {name}."),
            "Free some space, for example in the Trash.",
        ),
        Errno::EEXIST | Errno::ENOTEMPTY => {
            (format!("{name} is already there."), "Choose another name.")
        }
        Errno::ENOTDIR => (format!("{name} is not a folder."), ""),
        Errno::ELOOP => (
            format!("{name} is a link now, so it was left alone."),
            "Load the folder again.",
        ),
        Errno::EBUSY => (
            format!("{name} is in use by the system."),
            "A disk may be mounted there.",
        ),
        Errno::ENOTSUP | Errno::EISDIR => (format!("{name} is not a plain file."), ""),
        Errno::ENAMETOOLONG => (
            "That name is too long for this disk.".to_string(),
            "Choose a shorter one.",
        ),
        Errno::EINVAL => (
            format!("This disk does not take the name {name}."),
            "Leave out letters such as : ? * and \".",
        ),
        Errno::EXDEV => (
            format!("{name} is on another disk, so it cannot just get a new place."),
            "Copy it there first.",
        ),
        other => (format!("{name}: {}.", other.desc()), "Try again."),
    };
    let refusal = Refusal::new(text);
    let refusal = match error {
        Errno::EXDEV => refusal.code(OTHER_DISK),
        _ => refusal,
    };
    if hint.is_empty() {
        refusal
    } else {
        refusal.hint(hint)
    }
}

/// The same for the ordinary functions of Rust.
pub fn words_io(error: &std::io::Error, name: &OsStr) -> Refusal {
    match error.raw_os_error() {
        Some(number) => words(Errno::from_raw(number), name),
        None => Refusal::new(format!("{}: {error}.", to_text(name))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;
    use std::{
        fs,
        io::{Read, Write},
        os::unix::fs::{MetadataExt, PermissionsExt, symlink},
    };

    fn os(name: &str) -> &OsStr {
        OsStr::new(name)
    }

    #[test]
    fn links_are_never_followed() {
        let top = temp_dir();
        fs::create_dir_all(top.join("real/deep")).unwrap();
        fs::write(top.join("real/file"), "secret").unwrap();
        symlink(top.join("real"), top.join("way")).unwrap();
        symlink("file", top.join("real/other")).unwrap();
        assert!(Folder::open(&top.join("real/deep")).is_ok());
        assert_eq!(Folder::open(&top.join("way")).err(), Some(Errno::ENOTDIR));
        assert_eq!(
            Folder::open(&top.join("way/deep")).err(),
            Some(Errno::ENOTDIR)
        );
        let here = Folder::open(&top).unwrap();
        assert_eq!(here.inside(os("way")).err(), Some(Errno::ENOTDIR));
        assert_eq!(here.look(os("way")).unwrap().kind, Kind::Link);
        assert!(here.look_through(os("way")).unwrap().is_folder());
        let real = here.inside(os("real")).unwrap();
        assert_eq!(real.path, top.join("real"));
        assert_eq!(real.read(os("other")).err(), Some(Errno::ELOOP));
        assert_eq!(real.append(os("other")).err(), Some(Errno::ELOOP));
        assert_eq!(real.set_mode(os("other"), 0o777).err(), Some(Errno::ELOOP));
        assert_eq!(real.leads_to(os("other")).unwrap(), "file");
        // Deleting a folder with a link in it leaves alone what the link leads to
        here.make(os("bin"), 0o700)
            .unwrap()
            .link(os("out"), top.join("real").as_os_str())
            .unwrap();
        here.remove(os("bin")).unwrap();
        assert!(!top.join("bin").exists() && top.join("real/file").exists());
        here.remove(os("way")).unwrap();
        assert!(top.join("real/file").exists());
    }

    #[test]
    fn only_plain_names_go_in() {
        let top = temp_dir();
        fs::create_dir(top.join("a")).unwrap();
        fs::write(top.join("x"), "").unwrap();
        let here = Folder::open(&top.join("a")).unwrap();
        for bad in ["", ".", "..", "../x", "/etc/passwd", "a/b"] {
            assert_eq!(here.look(os(bad)).err(), Some(Errno::EINVAL), "{bad}");
            assert_eq!(here.read(os(bad)).err(), Some(Errno::EINVAL), "{bad}");
            assert!(here.create(os(bad), 0o600).is_err(), "{bad}");
            assert!(here.remove(os(bad)).is_err(), "{bad}");
            assert!(here.make(os(bad), 0o700).is_err(), "{bad}");
        }
        assert!(Folder::open(&top.join("a/../a")).is_err());
        assert_eq!(Folder::around(Path::new("/")).err(), Some(Errno::EBUSY));
        let (parent, name) = Folder::around(&top.join("x")).unwrap();
        assert_eq!((parent.path.as_path(), &*name), (&*top, os("x")));
    }

    #[test]
    fn nothing_is_replaced_by_accident() {
        let top = temp_dir();
        let here = Folder::open(&top).unwrap();
        here.create(os("a"), 0o600)
            .unwrap()
            .write_all(b"one")
            .unwrap();
        here.create(os("b"), 0o600)
            .unwrap()
            .write_all(b"two")
            .unwrap();
        assert_eq!(here.create(os("a"), 0o600).err(), Some(Errno::EEXIST));
        assert_eq!(
            here.rename(os("a"), &here, os("b")).err(),
            Some(Errno::EEXIST)
        );
        assert_eq!(fs::read(top.join("b")).unwrap(), b"two");
        here.rename(os("a"), &here, os("c")).unwrap();
        here.swap_in(os("c"), os("b")).unwrap();
        assert_eq!(fs::read(top.join("b")).unwrap(), b"one");
        let mut names = here.names().unwrap();
        names.sort();
        assert_eq!(names, ["b"]);
        assert!(here.has(os("b")) && !here.has(os("c")));
    }

    #[test]
    fn a_pipe_is_not_read() {
        let top = temp_dir();
        nix::unistd::mkfifo(&top.join("pipe"), mode(0o600)).unwrap();
        fs::write(top.join("file"), "text").unwrap();
        let here = Folder::open(&top).unwrap();
        assert_eq!(here.read(os("pipe")).err(), Some(Errno::ENOTSUP));
        assert_eq!(here.look(os("pipe")).unwrap().kind, Kind::Other);
        assert_eq!(here.read(os("..")).err(), Some(Errno::EINVAL));
        let (mut file, data) = here.read(os("file")).unwrap();
        let mut text = String::new();
        file.read_to_string(&mut text).unwrap();
        assert_eq!((&*text, data.size), ("text", 4));
    }

    #[test]
    fn rights_times_and_marks() {
        let top = temp_dir();
        let here = Folder::open(&top).unwrap();
        fs::write(top.join("a"), "1").unwrap();
        here.set_mode(os("a"), 0o640).unwrap();
        assert_eq!(
            fs::metadata(top.join("a")).unwrap().permissions().mode() & 0o777,
            0o640
        );
        here.set_time(os("a"), 1_500_000_000_250_000_000).unwrap();
        let data = here.look(os("a")).unwrap();
        assert_eq!(data.time(), 1_500_000_000_250);
        assert_eq!(data.mode, 0o640);
        assert_eq!(data.owner, fs::metadata(&top).unwrap().uid());
        assert!(data.is_same(data.id()) && !data.is_same((data.dev, data.ino + 1)));
        fs::write(top.join("b"), "2").unwrap();
        here.set_time(os("b"), data.changed).unwrap();
        assert_ne!(
            here.look(os("b")).unwrap().mark(),
            data.mark(),
            "another file"
        );
        assert_eq!(here.shared_with(), None);
        fs::set_permissions(&top, fs::Permissions::from_mode(0o770)).unwrap();
        assert_eq!(here.shared_with(), Some(fs::metadata(&top).unwrap().gid()));
        assert!(here.may_list() && here.may_change().is_ok());
        here.set_time(os("a"), -1).unwrap();
        assert_eq!(here.look(os("a")).unwrap().changed, -1);
    }

    #[test]
    fn errors_are_plain_words() {
        let full = words(Errno::ENOSPC, os(""));
        assert_eq!(full.error, "There is no room left for the copy.");
        for (error, part) in [
            (Errno::ENOENT, "There is no a"),
            (Errno::EACCES, "may not"),
            (Errno::ENOSPC, "no room"),
            (Errno::EEXIST, "already"),
            (Errno::EIO, "a: "),
        ] {
            let said = words(error, os("a"));
            assert!(said.error.contains(part), "{said:?}");
            assert!(said.hint.is_some());
        }
        let io = std::io::Error::from_raw_os_error(Errno::ENOENT as i32);
        assert_eq!(words_io(&io, os("a")), words(Errno::ENOENT, os("a")));
    }

    #[test]
    fn a_group_is_only_given_to_what_is_there() {
        let top = temp_dir();
        fs::write(top.join("a"), "").unwrap();
        let here = Folder::open(&top).unwrap();
        let own = here.look(os("a")).unwrap().group;
        assert!(here.give_to(os("a"), own).is_ok());
        assert_eq!(here.give_to(os("b"), own).err(), Some(Errno::ENOENT));
        assert_eq!(here.give_to(os("../b"), own).err(), Some(Errno::EINVAL));
    }
}

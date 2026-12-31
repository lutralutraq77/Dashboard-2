//! The disks of this server, from what Linux says is mounted, and how full they are.

use std::{
    collections::HashMap,
    ffi::OsString,
    fs,
    os::unix::{ffi::OsStringExt, fs::MetadataExt},
    path::{Path, PathBuf},
};

use nix::sys::statvfs::statvfs;
use serde::Serialize;

/// File systems that hold files of people. The others are made up by Linux, or hold the system.
const REAL: [&str; 23] = [
    "ext2", "ext3", "ext4", "xfs", "btrfs", "zfs", "bcachefs", "f2fs", "jfs", "reiserfs", "vfat",
    "exfat", "ntfs", "ntfs3", "fuseblk", "nfs", "nfs4", "cifs", "smb3", "9p", "virtiofs", "ceph",
    "overlay",
];
const MOST: usize = 24;

#[derive(Clone, Debug, PartialEq)]
pub struct Mount {
    pub at: PathBuf,
    /// The folder of the disk that is shown there.
    from: PathBuf,
    /// Linux's number for the disk.
    device: String,
    kind: String,
}

/// The names in /proc/self/mountinfo have \040 for a space.
fn unescape(text: &str) -> PathBuf {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let code = bytes.get(at + 1..at + 4).filter(|_| bytes[at] == b'\\');
        let code = code.and_then(|code| std::str::from_utf8(code).ok());
        match code.and_then(|code| u8::from_str_radix(code, 8).ok()) {
            Some(byte) => {
                out.push(byte);
                at += 4;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    OsString::from_vec(out).into()
}

pub fn parse(text: &str) -> Vec<Mount> {
    let line = |line: &str| {
        let (first, second) = line.split_once(" - ")?;
        let first: Vec<&str> = first.split(' ').collect();
        Some(Mount {
            at: unescape(first.get(4)?),
            from: unescape(first.get(3)?),
            device: first.get(2)?.to_string(),
            kind: second.split(' ').next()?.to_string(),
        })
    };
    text.lines().filter_map(line).collect()
}

pub fn mounts() -> Vec<Mount> {
    parse(&fs::read_to_string("/proc/self/mountinfo").unwrap_or_default())
}

/// Whether a program of systemd sees its own empty folder here instead of the server's `/tmp`.
pub fn is_own_tmp(path: &Path, mounts: &[Mount]) -> bool {
    let tmp = ["/tmp", "/var/tmp"]
        .iter()
        .find(|tmp| path.starts_with(tmp));
    tmp.is_some_and(|tmp| {
        let mount = mounts.iter().rfind(|mount| mount.at == Path::new(tmp));
        mount.is_some_and(|mount| mount.from.to_string_lossy().contains("/systemd-private-"))
    })
}

/// Each disk once, at its shortest path. A disk can be there several times, also because this program
/// sees some folders of the system in its own way.
pub fn disks(mounts: &[Mount]) -> Vec<PathBuf> {
    let mut found = HashMap::<&str, &Path>::new();
    for mount in mounts {
        let system = [
            "/boot",
            "/snap",
            "/var/lib/docker",
            "/var/lib/containers",
            "/efi",
        ];
        let real = REAL.contains(&mount.kind.as_str()) || mount.kind.starts_with("fuse.");
        let hidden = system.iter().any(|folder| mount.at.starts_with(folder));
        if !real || hidden && mount.at != Path::new("/") {
            continue;
        }
        let place = found.entry(&mount.device).or_insert(&mount.at);
        if mount.at.components().count() < place.components().count() {
            *place = &mount.at;
        }
    }
    let mut all: Vec<PathBuf> = found.into_values().map(Path::to_path_buf).collect();
    all.sort();
    all.truncate(MOST);
    all
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Room {
    pub size: u64,
    /// What this person can still use.
    pub free: u64,
}

pub fn room(path: &Path) -> Option<Room> {
    let s = statvfs(path).ok()?;
    let unit = s.fragment_size();
    let (all, free, mine) = (s.blocks(), s.blocks_free(), s.blocks_available());
    // What only root may use counts as neither
    let size = all.saturating_sub(free.saturating_sub(mine));
    Some(Room {
        size: size.saturating_mul(unit),
        free: mine.saturating_mul(unit),
    })
}

/// The top folder of the disk that something is on, as far as things can move there without a copy.
/// `path` is a real one.
pub fn top_of(path: &Path) -> PathBuf {
    top_among(path, &mounts())
}

fn top_among(path: &Path, mounts: &[Mount]) -> PathBuf {
    let device = |path: &Path| fs::symlink_metadata(path).map(|data| data.dev()).ok();
    let own = device(path);
    let mut top = path;
    while let Some(up) = top.parent() {
        // The same disk can be mounted in several places
        if device(up) != own || mounts.iter().any(|mount| mount.at == top) {
            break;
        }
        top = up;
    }
    top.to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_private_tmp_is_known() {
        let private = "/systemd-private-1f-mainlib-plugin-files@1000.service-x/tmp";
        let mounts = parse(&format!(
            "30 22 8:2 /tmp{private} /tmp rw - ext4 /dev/sda2 rw\n31 22 0:40 / /var/tmp rw - tmpfs tmpfs rw"
        ));
        assert!(is_own_tmp(Path::new("/tmp/a/b"), &mounts));
        assert!(!is_own_tmp(Path::new("/var/tmp"), &mounts));
        assert!(!is_own_tmp(Path::new("/tmpfiles"), &mounts));
        assert!(!is_own_tmp(Path::new("/tmp"), &[]));
    }

    const LINES: &str = "\
22 1 8:2 / / rw,relatime shared:1 - ext4 /dev/sda2 rw
23 22 8:2 /usr /usr ro,relatime shared:2 - ext4 /dev/sda2 rw
24 22 0:21 / /proc rw - proc proc rw
25 22 8:1 / /boot rw - ext4 /dev/sda1 rw
26 22 8:17 / /srv/media rw shared:9 - ext4 /dev/sdb1 rw
27 22 8:17 /Films /home/alex/films rw - ext4 /dev/sdb1 rw
28 22 0:44 / /mnt/my\\040disk rw - btrfs /dev/sdc rw
29 22 0:45 / /home/alex/remote rw - fuse.sshfs nas:/ rw
30 22 0:46 / /run/user/1000 rw - tmpfs tmpfs rw
broken line";

    #[test]
    fn each_real_disk_is_there_once() {
        let mounts = parse(LINES);
        assert_eq!(mounts.len(), 9);
        let disks = disks(&mounts);
        let all: Vec<_> = disks.iter().map(|d| d.to_str().unwrap()).collect();
        assert_eq!(
            all,
            ["/", "/home/alex/remote", "/mnt/my disk", "/srv/media"]
        );
    }

    #[test]
    fn letters_in_paths_come_back() {
        assert_eq!(unescape("/a\\040b\\134c"), Path::new("/a b\\c"));
        assert_eq!(unescape("/a\\"), Path::new("/a\\"));
        assert_eq!(unescape("/a\\9zz"), Path::new("/a\\9zz"));
    }

    #[test]
    fn a_disk_says_how_full_it_is() {
        let room = room(Path::new("/")).unwrap();
        assert!(room.size > 0 && room.free <= room.size);
        assert_eq!(super::room(Path::new("/not/there")), None);
        assert_eq!(top_of(Path::new("/")), Path::new("/"));
        // A folder of the same disk that is mounted once more is a place of its own
        let deep = crate::testing::temp_dir().join("a/b");
        crate::testing::make_dir(&deep);
        let line = format!("30 22 8:2 /x {} rw - ext4 /dev/sda2 rw", deep.display());
        assert_eq!(top_among(&deep, &parse(&line)), deep);
        assert!(deep.starts_with(top_among(&deep, &[])) && top_among(&deep, &[]) != deep);
        assert_eq!(top_of(Path::new("/proc/self/task")), Path::new("/proc"));
    }

    #[test]
    fn the_disks_of_this_computer_are_known() {
        assert!(mounts().iter().any(|mount| mount.at == Path::new("/")));
    }

    #[test]
    fn a_disk_is_known_by_its_shortest_path() {
        let line = |at: &str| format!("30 22 8:17 / {at} rw - ext4 /dev/sdb1 rw\n");
        for order in [["/srv/a", "/srv/b", "/c"], ["/c", "/srv/a", "/srv/b"]] {
            let text: String = order.iter().map(|at| line(at)).collect();
            assert_eq!(disks(&parse(&text)), [Path::new("/c")]);
        }
        // Of two that are as short, the first stays
        let text = line("/srv/a") + &line("/srv/b");
        assert_eq!(disks(&parse(&text)), [Path::new("/srv/a")]);
    }
}

//! Copying and moving, also when something goes wrong in the middle.

use std::os::unix::fs::symlink;

use super::*;
use crate::{
    jobs::Order,
    keeper::Who,
    staging::{Same, Staging},
    tree::Source,
};

/// A folder on another disk than the home folder of the tests. Linux always has this one.
struct Other(PathBuf);

impl Other {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let path = PathBuf::from(format!(
            "/dev/shm/mainlib-files-{}-{next}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        make_dir(&path);
        Self(path)
    }
}

impl Drop for Other {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn carry(paths: &[&str], to: &str, moves: bool, same: &str) -> Value {
    json!({ "do": "carry", "paths": paths, "to": to, "move": moves, "same": same })
}

#[test]
fn a_copy_is_the_same_as_the_original() {
    let place = Place::new();
    let path = place.put("a/run.sh", &"0123456789".repeat(300_000));
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    place.put("a/b/empty", "");
    place.dir("a/none");
    symlink("run.sh", place.path("a/link")).unwrap();
    place.dir("to");
    let done = place.ask(carry(&["~/a"], "~/to", false, "both"));
    assert_eq!(done["words"], "Copied a to ~/to");
    let new = place.path("to/a/run.sh");
    assert_eq!(fs::read(&new).unwrap(), fs::read(&path).unwrap());
    assert_eq!(mode(&new), 0o755);
    let time = |path: &Path| path.metadata().unwrap().modified().unwrap();
    assert_eq!(time(&new), time(&path));
    assert_eq!(
        fs::read_link(place.path("to/a/link")).unwrap(),
        Path::new("run.sh")
    );
    assert!(place.has("to/a/b/empty") && place.has("to/a/none"));
    assert_eq!(place.half(), Vec::<PathBuf>::new());
    place.undo();
    assert!(!place.has("to/a") && place.has("a/run.sh"));
}

#[test]
fn a_taken_name_is_dealt_with_as_wanted() {
    let place = Place::new();
    place.put("a.txt", "new");
    place.put("to/a.txt", "old");
    let taken = place.ask(json!({ "get": "taken", "path": "~/to", "names": ["a.txt", "b.txt"] }));
    assert_eq!(taken["taken"], json!(["a.txt"]));
    for moves in [false, true] {
        let skipped = place.ask(carry(&["~/a.txt"], "~/to", moves, "skip"));
        assert_eq!(skipped["words"], "Everything was there already.");
        assert_eq!(
            (place.read("to/a.txt"), place.read("a.txt")),
            ("old".into(), "new".into())
        );
        place.ask(carry(&["~/a.txt"], "~/to", moves, "both"));
        assert_eq!(
            (place.read("to/a.txt"), place.read("to/a (2).txt")),
            ("old".into(), "new".into())
        );
        place.undo();
        assert!(!place.has("to/a (2).txt") && place.has("a.txt"));
        place.ask(carry(&["~/a.txt"], "~/to", moves, "replace"));
        assert_eq!(
            (place.read("to/a.txt"), place.has("a.txt")),
            ("new".into(), !moves)
        );
        // The one that was replaced comes back too
        place.undo();
        assert_eq!(
            (place.read("to/a.txt"), place.read("a.txt")),
            ("old".into(), "new".into())
        );
    }
}

#[test]
fn a_copy_beside_the_original_gets_a_number() {
    let place = Place::new();
    place.put("a.txt", "x");
    place.ask(carry(&["~/a.txt"], "~", false, "both"));
    assert_eq!(place.read("a (2).txt"), "x");
    // Moving something to where it is does nothing
    let still = place.ask(carry(&["~/a.txt"], "~", true, "both"));
    assert_eq!(
        (&still["words"], &still["undo"]),
        (&json!("Everything was there already."), &json!(false))
    );
}

#[test]
fn a_folder_cannot_go_into_itself() {
    let place = Place::new();
    place.dir("a/b");
    symlink("a/b", place.path("way")).unwrap();
    for to in ["~/a", "~/a/b", "~/way"] {
        for moves in [false, true] {
            assert!(
                place
                    .refused(carry(&["~/a"], to, moves, "both"))
                    .contains("into itself"),
                "{to}"
            );
        }
    }
    place.dir("ab");
    place.ask(carry(&["~/a"], "~/ab", true, "both"));
    assert!(place.has("ab/a/b"));
}

#[test]
fn a_move_to_another_disk_can_be_taken_back() {
    let place = Place::new();
    let other = Other::new();
    place.put("a/x.txt", "x");
    symlink("/etc", place.path("a/etc")).unwrap();
    let to = other.0.to_str().unwrap();
    let done = place.ask(carry(&["~/a"], to, true, "both"));
    assert_eq!(done["words"], format!("Moved a to {to}"));
    assert!(!place.has("a"));
    assert_eq!(fs::read_to_string(other.0.join("a/x.txt")).unwrap(), "x");
    place.undo();
    place.quiet();
    assert_eq!(place.read("a/x.txt"), "x");
    assert!(!other.0.join("a").exists());
    assert_eq!(
        fs::read_link(place.path("a/etc")).unwrap(),
        Path::new("/etc")
    );
    assert_eq!(
        fs::read_dir(&other.0).unwrap().count(),
        0,
        "nothing is left behind"
    );
}

/// Writes down a copy as if the program ended in the middle of it.
fn interrupted(place: &Place, order: &Order, stage: &str, more: Value) {
    let mut job = json!({ "id": "7", "order": order, "stage": stage, "size": 6 });
    job.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    let state = place.path(".local/state/mainlib/files");
    fs::write(state.join("jobs.json"), json!([job]).to_string()).unwrap();
}

#[test]
fn a_copy_goes_on_after_a_restart() {
    let mut place = Place::new();
    let other = Other::new();
    place.put("a/one.txt", "one");
    place.put("a/two.txt", "two");
    let paths = [place.path("a")];
    // The first file is there, the second is half there
    let entries = Source::open(&paths)
        .unwrap()
        .list(&|| true)
        .unwrap()
        .entries;
    let staging = Staging::open(&other.0, "7", None).unwrap();
    staging.make(&entries[0]).unwrap();
    staging.write(&entries[1], 0, b"one").unwrap();
    assert!(
        staging
            .finish(&entries[1], 3, OsStr::new("one.txt"))
            .unwrap()
    );
    staging.write(&entries[2], 0, b"XX").unwrap();
    drop(staging);
    let order = Order::new(Who::Person, &paths, &other.0, true, Same::Both);
    interrupted(&place, &order, "running", json!({}));
    place.again();
    assert_eq!(place.ask(json!({ "get": "start" }))["jobs"][0]["what"], "a");
    place.keeper.resume();
    place.quiet();
    assert_eq!(
        fs::read_to_string(other.0.join("a/one.txt")).unwrap(),
        "one"
    );
    assert_eq!(
        fs::read_to_string(other.0.join("a/two.txt")).unwrap(),
        "two"
    );
    assert!(!place.has("a"));
    assert_eq!(fs::read_dir(&other.0).unwrap().count(), 1);
}

#[test]
fn what_changed_during_a_restart_is_not_deleted() {
    let mut place = Place::new();
    let other = Other::new();
    place.put("a/one.txt", "one");
    place.put("a/two.txt", "two");
    let paths = [place.path("a")];
    let entries = Source::open(&paths)
        .unwrap()
        .list(&|| true)
        .unwrap()
        .entries;
    // All of it has its name, and the program ended before it took the originals away
    make_dir(&other.0.join("a"));
    let placed = json!([{ "path": other.0.join("a"), "id": [1, 1], "replaced": null }]);
    let order = Order::new(Who::Person, &paths, &other.0, true, Same::Both);
    interrupted(&place, &order, "placing", json!({ "placed": placed }));
    let state = place.path(".local/state/mainlib/files");
    fs::write(state.join("list-7.json"), json!(entries).to_string()).unwrap();
    std::thread::sleep(Duration::from_millis(20));
    place.put("a/two.txt", "new");
    place.put("a/three.txt", "three");
    place.again();
    place.keeper.resume();
    place.quiet();
    assert!(!place.has("a/one.txt"));
    assert_eq!(
        (place.read("a/two.txt"), place.read("a/three.txt")),
        ("new".into(), "three".into())
    );
    assert!(!state.join("list-7.json").exists());
}

#[test]
fn a_paused_copy_waits_and_a_stopped_one_leaves_nothing() {
    let mut place = Place::new();
    place.put("a.txt", "a");
    place.dir("to");
    let order = Order::new(
        Who::Person,
        &[place.path("a.txt")],
        &place.path("to"),
        false,
        Same::Both,
    );
    for how in ["stop", "go"] {
        interrupted(&place, &order, "paused", json!({}));
        place.again();
        place.keeper.resume();
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(
            place.ask(json!({ "get": "start" }))["jobs"][0]["stage"],
            "paused"
        );
        assert!(!place.has("to/a.txt"));
        place.ask(json!({ "do": "job", "id": "7", "how": how }));
        place.quiet();
        assert_eq!(place.has("to/a.txt"), how == "go");
        assert_eq!(place.half(), Vec::<PathBuf>::new());
    }
    assert!(
        place
            .refused(json!({ "do": "job", "id": "7", "how": "go" }))
            .contains("ended already")
    );
}

#[test]
fn what_cannot_be_copied_is_named() {
    let place = Place::new();
    place.put("a/x.txt", "x");
    std::os::unix::net::UnixListener::bind(place.path("a/socket")).unwrap();
    place.dir("to");
    let done = place.ask(carry(&["~/a"], "~/to", false, "both"));
    assert_eq!(done["words"], "Copied a to ~/to. Left out: socket");
    assert!(
        place
            .refused(carry(&["~/a/socket"], "~/to", false, "both"))
            .contains("Nothing was added")
    );
    // A folder that would lose its size by itself is still complete
    assert!(
        place
            .refused(carry(&["~/gone"], "~/to", false, "both"))
            .contains("gone")
    );
}

#[test]
fn a_move_that_replaced_something_on_another_disk_can_be_taken_back() {
    let place = Place::new();
    let other = Other::new();
    place.put("a.txt", "new");
    fs::write(other.0.join("a.txt"), "old").unwrap();
    let to = other.0.to_str().unwrap();
    place.ask(carry(&["~/a.txt"], to, true, "replace"));
    let read = || fs::read_to_string(other.0.join("a.txt")).unwrap_or_default();
    assert_eq!(read(), "new");
    // It is in the Trash of that disk, and the page shows it
    let trash = place.ask(json!({ "get": "trash" }));
    assert!(trash.to_string().contains(to), "{trash}");
    place.undo();
    place.quiet();
    assert_eq!((place.read("a.txt"), read()), ("new".into(), "old".into()));
    assert_eq!(fs::read_dir(&other.0).unwrap().count(), 1);
}

#[test]
fn a_closed_folder_is_copied_moved_and_taken_back() {
    let place = Place::new();
    let other = Other::new();
    place.put("closed/in/x.txt", "x");
    place.dir("to");
    let close = |bits: u32| {
        let folder = place.path("closed");
        for one in [folder.join("in"), folder] {
            fs::set_permissions(one, fs::Permissions::from_mode(bits)).unwrap();
        }
    };
    close(0o555);
    place.ask(carry(&["~/closed"], "~/to", false, "both"));
    place.quiet();
    assert_eq!(place.read("to/closed/in/x.txt"), "x");
    assert_eq!(mode(&place.path("to/closed")), 0o555);
    assert!(place.half().is_empty());
    // To the Trash and back as well
    place.undo();
    assert!(!place.has("to/closed"));
    place.ask(carry(&["~/closed"], "~/to", true, "both"));
    assert_eq!(mode(&place.path("to/closed")), 0o555);
    place.undo();
    assert_eq!(place.read("closed/in/x.txt"), "x");
    // One that is stopped leaves nothing behind, also after its folders were finished
    let staging = Staging::open(&other.0, "8", None).unwrap();
    let list = Source::open(&[place.path("closed")]).unwrap();
    let entries = list.list(&|| true).unwrap().entries;
    entries[..2].iter().for_each(|e| staging.make(e).unwrap());
    let half = staging
        .write(&entries[2], 0, b"x")
        .and_then(|()| staging.finish(&entries[2], 1, OsStr::new("x.txt")));
    assert!(half.unwrap());
    staging.finish_folder(&entries[1]).unwrap();
    staging.finish_folder(&entries[0]).unwrap();
    // It begins again after a restart
    staging.make(&entries[0]).unwrap();
    assert_eq!(mode(&other.0.join(".mainlib-files-8/0")), 0o755);
    staging.finish_folder(&entries[0]).unwrap();
    staging.clear();
    assert_eq!(fs::read_dir(&other.0).unwrap().count(), 0);
    close(0o755);
}

#[test]
fn the_tile_says_how_far_a_copy_is() {
    let mut place = Place::new();
    let order = |moves: bool| {
        let paths = [place.path("a.txt")];
        Order::new(Who::Person, &paths, &place.path("to"), moves, Same::Both)
    };
    let (order, copy) = (order(true), order(false));
    for (stage, status) in [
        ("queued", "queued"),
        ("paused", "blocked"),
        ("placing", "running"),
    ] {
        interrupted(&place, &order, stage, json!({}));
        place.again();
        let tile = place.ask(json!({ "tile": "copies", "settings": {} }));
        assert_eq!(
            tile,
            json!({ "title": "Moving a.txt", "status": status, "progress": 0, "text": "" })
        );
    }
    interrupted(&place, &copy, "queued", json!({}));
    place.again();
    let tile = place.ask(json!({ "tile": "copies", "settings": {} }));
    assert_eq!(tile["title"], "Copying a.txt");
}

#[test]
fn a_move_that_was_nearly_done_only_takes_the_rest_away() {
    let mut place = Place::new();
    let other = Other::new();
    place.put("a.txt", "a");
    place.put("b.txt", "b");
    let paths = [place.path("a.txt"), place.path("b.txt")];
    let entries = Source::open(&paths)
        .unwrap()
        .list(&|| true)
        .unwrap()
        .entries;
    let placed = |name: &str| {
        fs::write(other.0.join(name), "").unwrap();
        json!({ "path": other.0.join(name), "id": [1, 1], "replaced": null })
    };
    let placed = json!([placed("a.txt"), placed("b.txt")]);
    let order = Order::new(Who::Person, &paths, &other.0, true, Same::Both);
    interrupted(&place, &order, "placing", json!({ "placed": placed }));
    let state = place.path(".local/state/mainlib/files");
    fs::write(state.join("list-7.json"), json!(entries).to_string()).unwrap();
    // The first original went before the program ended
    fs::remove_file(place.path("a.txt")).unwrap();
    place.again();
    place.keeper.resume();
    place.quiet();
    assert!(!place.has("b.txt"));
}

#[test]
fn a_move_on_one_disk_is_only_a_new_name() {
    let place = Place::new();
    let inode = |path: PathBuf| path.metadata().unwrap().ino();
    let before = inode(place.put("a.txt", "a"));
    place.dir("to");
    place.ask(carry(&["~/a.txt"], "~/to", true, "both"));
    assert_eq!(inode(place.path("to/a.txt")), before);
    place.ask(carry(&["~/to/a.txt"], "~", false, "both"));
    assert_ne!(inode(place.path("a.txt")), before);
}

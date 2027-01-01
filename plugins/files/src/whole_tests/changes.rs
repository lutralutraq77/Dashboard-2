//! New things, names, texts, rights, the Trash and undo.

use super::*;

#[test]
fn new_things_and_names_can_be_taken_back() {
    let place = Place::new();
    let made =
        place.ask(json!({ "do": "make", "folder": "~", "name": "Papers", "kind": "folder" }));
    assert_eq!(
        (&made["words"], &made["path"]),
        (&json!("Made Papers"), &json!(place.text("Papers")))
    );
    assert_eq!(mode(&place.path("Papers")), 0o755);
    place.ask(json!({ "do": "make", "folder": "~/Papers", "name": "notes.txt", "kind": "file" }));
    assert_eq!(mode(&place.path("Papers/notes.txt")), 0o644);
    let again = json!({ "do": "make", "folder": "~/Papers", "name": "notes.txt", "kind": "file" });
    assert!(place.refused(again).contains("already"));
    let taken = json!({ "do": "rename", "path": "~/Papers/notes.txt", "name": "../x" });
    assert!(place.refused(taken).contains("slash"));
    place.put("Papers/other.txt", "mine");
    let taken = json!({ "do": "rename", "path": "~/Papers/notes.txt", "name": "other.txt" });
    assert!(place.refused(taken).contains("already"));
    assert_eq!(place.read("Papers/other.txt"), "mine");

    place.ask(json!({ "do": "rename", "path": "~/Papers/notes.txt", "name": "n.txt" }));
    assert!(place.has("Papers/n.txt") && !place.has("Papers/notes.txt"));
    assert_eq!(place.undo()["words"], "Renamed notes.txt to n.txt");
    assert!(place.has("Papers/notes.txt") && !place.has("Papers/n.txt"));
    assert_eq!(place.undo()["words"], "Made notes.txt");
    assert!(!place.has("Papers/notes.txt"));
    place.undo();
    assert!(!place.has("Papers"));
    assert_eq!(
        place.refused(json!({ "do": "undo" })),
        "There is nothing to undo."
    );
}

#[test]
fn undo_never_touches_what_changed_since() {
    let place = Place::new();
    place.put("a.txt", "one");
    place.ask(json!({ "do": "rename", "path": "~/a.txt", "name": "b.txt" }));
    // Another program put something else there
    fs::remove_file(place.path("b.txt")).unwrap();
    place.put("b.txt", "of someone else");
    assert!(
        place
            .refused(json!({ "do": "undo" }))
            .contains("changed since then")
    );
    assert_eq!(place.read("b.txt"), "of someone else");
    // The name from before is taken
    place.put("c.txt", "one");
    place.ask(json!({ "do": "rename", "path": "~/c.txt", "name": "d.txt" }));
    place.put("c.txt", "two");
    assert!(
        place
            .refused(json!({ "do": "undo" }))
            .contains("Something else is called c.txt")
    );
    assert_eq!(
        (place.read("c.txt"), place.read("d.txt")),
        ("two".into(), "one".into())
    );
}

#[test]
fn a_text_is_saved_and_the_one_before_is_kept() {
    let place = Place::new();
    let path = place.put("a.conf", "one\r\ntwo\r\n");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    let text = place.ask(json!({ "get": "text", "path": "~/a.conf" }));
    // A browser only knows plain line ends
    let save = |text: &str, mark: &Value| json!({ "do": "save", "path": "~/a.conf", "text": text, "mark": mark });
    let saved = place.ask(save("one\nthree\n", &text["mark"]));
    assert_eq!(place.read("a.conf"), "one\r\nthree\r\n");
    assert_eq!(mode(&path), 0o640);
    // Someone else saves
    std::thread::sleep(Duration::from_millis(20));
    fs::write(&path, "theirs").unwrap();
    let conflict = place.ask(save("mine", &saved["mark"]));
    assert_eq!(conflict["text"], "theirs");
    assert!(
        conflict["conflict"]
            .as_str()
            .unwrap()
            .contains("Someone changed")
    );
    assert_eq!(place.read("a.conf"), "theirs");
    place.ask(save("mine", &conflict["mark"]));
    assert_eq!(place.read("a.conf"), "mine");

    let one = place.ask(json!({ "get": "one", "path": "~/a.conf" }));
    let versions = one["versions"].as_array().unwrap();
    assert_eq!(versions.len(), 2);
    let old = json!({ "get": "version", "path": "~/a.conf", "id": versions[1]["id"] });
    assert_eq!(place.ask(old)["text"], "one\r\ntwo\r\n");
    place.undo();
    assert_eq!(place.read("a.conf"), "theirs");
    // The next one back was saved over by someone else
    assert!(
        place
            .refused(json!({ "do": "undo" }))
            .contains("changed since")
    );
    // Versions stay with their file
    place.ask(json!({ "do": "rename", "path": "~/a.conf", "name": "b.conf" }));
    let one = place.ask(json!({ "get": "one", "path": "~/b.conf" }));
    assert_eq!(one["versions"].as_array().unwrap().len(), 2);
    assert_eq!(place.half(), Vec::<PathBuf>::new());
}

#[test]
fn a_file_with_two_names_stays_one_file() {
    let place = Place::new();
    let path = place.put("a.txt", "a long text");
    fs::hard_link(&path, place.path("b.txt")).unwrap();
    std::os::unix::fs::symlink("a.txt", place.path("link.txt")).unwrap();
    place.ask(json!({ "do": "save", "path": "~/link.txt", "text": "short" }));
    assert_eq!(
        (place.read("a.txt"), place.read("b.txt")),
        ("short".into(), "short".into())
    );
    assert!(place.path("link.txt").is_symlink());
}

#[test]
fn rights_are_changed_and_taken_back() {
    let place = Place::new();
    let path = place.put("run.sh", "true");
    place.ask(json!({ "do": "rights", "path": "~/run.sh", "mode": 0o750 }));
    assert_eq!(mode(&path), 0o750);
    place.undo();
    assert_eq!(mode(&path), 0o644);
}

#[test]
fn the_trash_gives_back_and_deletes_for_good() {
    let place = Place::new();
    place.put("a/x.txt", "x");
    place.put("b.txt", "b");
    let gone = place.ask(json!({ "do": "trash", "paths": ["~/a", "~/b.txt"] }));
    assert_eq!(gone["words"], "Moved 2 items to the Trash");
    assert!(!place.has("a") && !place.has("b.txt"));
    let trash = place.ask(json!({ "get": "trash" }));
    assert_eq!(
        (trash["rows"].as_array().unwrap().len(), &trash["size"]),
        (2, &json!(2))
    );
    place.undo();
    assert_eq!(
        (place.read("a/x.txt"), place.read("b.txt")),
        ("x".into(), "b".into())
    );

    place.ask(json!({ "do": "trash", "paths": ["~/a", "~/b.txt"] }));
    let trash = place.ask(json!({ "get": "trash" }));
    let id = |name: &str| {
        let rows = trash["rows"].as_array().unwrap().iter();
        rows.clone().find(|row| row["row"][0] == name).unwrap()["id"].clone()
    };
    assert_eq!(trash["rows"][0]["from"], "~");
    place.ask(json!({ "do": "restore", "ids": [id("b.txt")] }));
    assert!(place.has("b.txt") && !place.has("a"));
    // The change that threw both away cannot be undone any more, but this one can
    assert_eq!(place.undo()["words"], "Put back b.txt");
    assert!(!place.has("b.txt"));
    assert_eq!(
        place.refused(json!({ "do": "undo" })),
        "There is nothing to undo."
    );
    place.ask(json!({ "do": "erase", "ids": [id("a")] }));
    assert_eq!(place.ask(json!({ "get": "start" }))["trash"], 1);
    // Only what is in the Trash can be deleted for good
    place.put("c.txt", "c");
    ask(
        &place.keeper,
        json!({ "do": "erase", "ids": [place.text("c.txt")] }),
    )
    .unwrap_err();
    assert!(place.has("c.txt"));
}

#[test]
fn old_things_leave_the_trash_by_themselves() {
    let place = Place::new();
    place.put("a.txt", "a");
    place.put("b.txt", "b");
    place.ask(json!({ "do": "trash", "paths": ["~/a.txt"] }));
    let trash = place.ask(json!({ "get": "trash" }));
    let at = PathBuf::from(trash["rows"][0]["id"].as_str().unwrap());
    crate::trash::age(&at, 31);
    place.ask(json!({ "do": "trash", "paths": ["~/b.txt"] }));
    place.keeper.tidy();
    let trash = place.ask(json!({ "get": "trash" }));
    assert_eq!(trash["rows"].as_array().unwrap().len(), 1);
    assert_eq!(trash["rows"][0]["row"][0], "b.txt");
}

#[test]
fn what_everything_hangs_on_stays() {
    let place = Place::new();
    for path in [
        "~",
        "~/.local",
        "~/.local/share/Trash",
        "~/.local/state/mainlib/files",
    ] {
        make_dir(&place.path(".local/share/Trash"));
        assert!(
            place
                .refused(json!({ "do": "trash", "paths": [path] }))
                .contains("has to stay"),
            "{path}"
        );
        assert!(
            place
                .refused(json!({ "do": "rename", "path": path, "name": "x" }))
                .contains("has to stay")
        );
    }
}

#[test]
fn only_the_last_twenty_changes_are_remembered() {
    let mut place = Place::new();
    for n in 0..25 {
        place.ask(json!({ "do": "make", "folder": "~", "name": n.to_string(), "kind": "file" }));
    }
    // Also after a restart
    place.again();
    for _ in 0..20 {
        place.undo();
    }
    assert_eq!(
        place.refused(json!({ "do": "undo" })),
        "There is nothing to undo."
    );
    assert!(place.has("4") && !place.has("5"));
}

#[test]
fn a_path_through_a_link_means_the_real_folder() {
    let place = Place::new();
    place.put("real/a.txt", "a");
    std::os::unix::fs::symlink("real", place.path("way")).unwrap();
    place.ask(json!({ "do": "rename", "path": "~/way/a.txt", "name": "b.txt" }));
    assert_eq!(place.read("real/b.txt"), "a");
    // The link itself, not what it leads to
    place.ask(json!({ "do": "trash", "paths": ["~/way"] }));
    assert!(!place.has("way") && place.has("real/b.txt"));
}

#[test]
fn a_text_may_be_just_so_long() {
    let place = Place::new();
    let most = crate::look::LONGEST_TEXT as usize;
    let text = "x".repeat(most);
    place.put("a.txt", &text);
    let open = json!({ "get": "text", "path": "~/a.txt" });
    let mark = place.ask(open.clone())["mark"].clone();
    let save = |text: &str| json!({ "do": "save", "path": "~/a.txt", "text": text, "mark": mark });
    assert!(
        place
            .refused(save(&format!("{text}x")))
            .contains("too long")
    );
    place.ask(save(&"y".repeat(most)));
    assert!(place.read("a.txt") == "y".repeat(most));
    place.put("a.txt", &format!("{text}x"));
    assert!(place.refused(open).contains("too long"));
}

#[test]
fn a_folder_is_counted_with_all_that_is_in_it() {
    let place = Place::new();
    place.put("a/x", "123");
    place.put("a/b/y", "4567");
    place.put("z", "89");
    std::os::unix::fs::symlink("x", place.path("a/way")).unwrap();
    let count = |request: Value| {
        let sum = place.ask(request);
        (
            sum["files"].as_u64(),
            sum["size"].as_u64(),
            sum["cut"] == true,
        )
    };
    let one = json!({ "get": "count", "path": "~/a" });
    assert_eq!(count(one), (Some(3), Some(7), false));
    let both = json!({ "get": "count", "paths": ["~/a", "~/z"] });
    assert_eq!(count(both), (Some(4), Some(9), false));
}

#[test]
fn what_the_program_needs_stays() {
    let place = Place::new();
    for path in [
        "~".to_string(),
        place.top.to_str().unwrap().into(),
        place.top.join("space/projects").to_str().unwrap().into(),
        "~/.local/state/mainlib/files".into(),
        "~/.local".into(),
    ] {
        let rename = json!({ "do": "rename", "path": path, "name": "x" });
        assert!(place.refused(rename).contains("has to stay"), "{path}");
        let trash = json!({ "do": "trash", "paths": [path] });
        assert!(place.refused(trash).contains("has to stay"), "{path}");
    }
    let site = place.text("site");
    place.ask(json!({ "do": "rename", "path": site, "name": "shop" }));
    assert!(place.top.join("space/projects/shop").is_dir());
}

#[test]
fn only_a_file_with_one_name_is_swapped() {
    let place = Place::new();
    let inode = |path: &Path| path.metadata().unwrap().ino();
    let one = place.put("one.txt", "a longer text");
    let before = inode(&one);
    place.ask(json!({ "do": "save", "path": "~/one.txt", "text": "b" }));
    assert_ne!(
        inode(&one),
        before,
        "written beside it, and then swapped in"
    );
    let before = inode(&one);
    fs::hard_link(&one, place.path("two.txt")).unwrap();
    place.ask(json!({ "do": "save", "path": "~/one.txt", "text": "c" }));
    assert_eq!(place.read("two.txt"), "c");
    assert_eq!(
        (inode(&one), inode(&place.path("two.txt"))),
        (before, before)
    );
}

#[test]
fn the_page_sees_that_a_folder_changed() {
    let place = Place::new();
    place.dir("a");
    let stamp = || place.ask(json!({ "get": "stamp", "path": "~/a" }))["stamp"].clone();
    let before = stamp();
    assert_eq!((stamp(), before.is_string()), (before.clone(), true));
    let list = place.ask(json!({ "get": "list", "path": "~/a" }));
    assert_eq!(list["stamp"], before);
    std::thread::sleep(Duration::from_millis(20));
    place.put("a/new", "");
    assert_ne!(stamp(), before);
}

#[test]
fn each_star_is_kept_until_it_is_taken_away() {
    let place = Place::new();
    let star = |name: &str, on: bool| {
        place.dir(name);
        place.ask(json!({ "do": "star", "path": format!("~/{name}"), "on": on }));
        place.ask(json!({ "get": "start" }))["starred"].clone()
    };
    let (a, b) = (place.text("a"), place.text("b"));
    star("a", true);
    assert_eq!(star("b", true), json!([a, b]));
    assert_eq!(star("a", true), json!([b, a]));
    assert_eq!(star("b", false), json!([a]));
}

#[test]
fn the_home_folder_can_be_closed_but_not_what_is_around_it() {
    let place = Place::new();
    place.ask(json!({ "do": "rights", "path": "~", "mode": 0o700 }));
    assert_eq!(mode(&place.path("")), 0o700);
    let around = place.top.to_str().unwrap();
    let rights = json!({ "do": "rights", "path": around, "mode": 0o700 });
    assert!(place.refused(rights).contains("has to stay"));
}

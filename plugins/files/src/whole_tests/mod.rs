//! Everything together, as the page, agents and another server use it.

mod agents;
mod boxed;
mod changes;
mod copies;
mod far;
mod sends;

use std::{
    ffi::OsStr,
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use plugin_kit::{Answer, By, Caller, Kind};
use serde_json::{Value, json};

use crate::{
    api::{answer, ask},
    keeper::Keeper,
    paths::to_text,
    testing::{make_dir, temp_dir},
};

/// A home folder and a space for AI Box with one project, both empty, and the program on them.
struct Place {
    keeper: Arc<Keeper>,
    top: PathBuf,
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.top);
    }
}

impl Place {
    fn new() -> Self {
        let top = temp_dir();
        for folder in ["home", "space/homes", "space/projects/site"] {
            make_dir(&top.join(folder));
        }
        Self {
            keeper: open(&top),
            top,
        }
    }

    /// As if the program was started again.
    fn again(&mut self) {
        self.keeper = open(&self.top);
    }

    fn path(&self, below: &str) -> PathBuf {
        match below.strip_prefix("site") {
            Some(rest) => self
                .top
                .join("space/projects/site")
                .join(rest.trim_start_matches('/')),
            None => self.top.join("home").join(below),
        }
    }

    fn text(&self, below: &str) -> String {
        to_text(self.path(below).as_os_str())
    }

    fn put(&self, below: &str, content: &str) -> PathBuf {
        let path = self.path(below);
        make_dir(path.parent().unwrap());
        fs::write(&path, content).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        path
    }

    fn dir(&self, below: &str) -> PathBuf {
        make_dir(&self.path(below));
        self.path(below)
    }

    fn has(&self, below: &str) -> bool {
        self.path(below).symlink_metadata().is_ok()
    }

    fn read(&self, below: &str) -> String {
        fs::read_to_string(self.path(below)).unwrap()
    }

    #[track_caller]
    fn ask(&self, request: Value) -> Value {
        ask(&self.keeper, request.clone()).unwrap_or_else(|no| panic!("{request}: {no:?}"))
    }

    #[track_caller]
    fn refused(&self, request: Value) -> String {
        match ask(&self.keeper, request.clone()) {
            Ok(answer) => panic!("{request} was done: {answer}"),
            Err(refusal) => refusal.error,
        }
    }

    fn agent(&self, name: &str, words: &[&str]) -> Answer {
        let by = By {
            kind: Kind::Agent,
            name: name.into(),
        };
        let caller = Caller {
            user: "alex".into(),
            by,
            via: None,
        };
        let command = json!({ "words": words, "settings": { "why": "To tidy up" } });
        answer(&self.keeper, &caller, &json!({ "command": command }))
    }

    #[track_caller]
    fn undo(&self) -> Value {
        self.ask(json!({ "do": "undo" }))
    }

    /// Waits until no copy runs any more.
    #[track_caller]
    fn quiet(&self) {
        wait(|| self.keeper.jobs.ids().is_empty());
    }

    /// Hidden folders of copies that were left behind.
    fn half(&self) -> Vec<PathBuf> {
        fn look(folder: &Path, out: &mut Vec<PathBuf>) {
            for one in fs::read_dir(folder).into_iter().flatten().flatten() {
                if crate::staging::is_half(&one.file_name()) {
                    out.push(one.path());
                } else if one.file_type().is_ok_and(|kind| kind.is_dir()) {
                    look(&one.path(), out);
                }
            }
        }
        let mut out = Vec::new();
        look(&self.top, &mut out);
        out
    }
}

fn open(top: &Path) -> Arc<Keeper> {
    Keeper::open_with(&top.join("home"), "alex", &top.join("space")).unwrap()
}

#[track_caller]
fn wait(is_so: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !is_so() {
        assert!(Instant::now() < end, "it took too long");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn mode(path: &Path) -> u32 {
    path.metadata().unwrap().mode() & 0o7777
}

fn names(list: &Value) -> Vec<String> {
    let rows = list["rows"].as_array().unwrap().iter();
    rows.map(|row| row[0].as_str().unwrap().into()).collect()
}

#[test]
fn a_folder_is_shown_with_every_kind_of_name() {
    let place = Place::new();
    use std::os::unix::ffi::OsStrExt;
    for name in [
        &b"a b.txt"[..],
        b"line\nbreak",
        b"bad\xff",
        "Grüße 🎉".as_bytes(),
        b"-rf",
    ] {
        fs::write(place.dir("odd").join(OsStr::from_bytes(name)), "x").unwrap();
    }
    std::os::unix::fs::symlink("/etc", place.path("odd/to-etc")).unwrap();
    std::os::unix::fs::symlink("nowhere", place.path("odd/lost")).unwrap();
    let list = place.ask(json!({ "get": "list", "path": "~/odd" }));
    assert_eq!(names(&list).len(), 7);
    assert_eq!(list["closed"], Value::Null);
    let bad = to_text(OsStr::from_bytes(b"bad\xff"));
    assert!(names(&list).contains(&bad));
    // It comes back as the same file
    let path = format!("~/odd/{bad}");
    let one = place.ask(json!({ "get": "one", "path": path }));
    assert_eq!((&one["text"], &one["edit"]), (&json!("x"), &json!(true)));
    place.ask(json!({ "do": "rename", "path": path, "name": "good" }));
    assert!(place.has("odd/good"));
    let rows = list["rows"].as_array().unwrap();
    let kind = |name: &str| rows.iter().find(|row| row[0] == name).unwrap()[1].clone();
    assert_eq!(
        (kind("to-etc"), kind("lost"), kind("a b.txt")),
        (json!("D"), json!("x"), json!("f"))
    );
    let from = place.ask(json!({ "get": "list", "path": "~/odd", "after": "line\nbreak" }));
    assert!(
        names(&from)
            .iter()
            .all(|name| name.as_str() > "line\nbreak")
    );
}

#[test]
fn what_cannot_be_shown_says_why() {
    let place = Place::new();
    place.put("a.txt", "x");
    let list = |path: &str| place.refused(json!({ "get": "list", "path": path }));
    assert_eq!(list("~/gone"), "There is no ~/gone here.");
    assert_eq!(list("~/a.txt"), "That is a file, not a folder.");
    assert_eq!(list("~/../x"), "That is not a whole path.");
    assert_eq!(
        place.refused(json!({ "get": "nonsense" })),
        "There is nothing like that here."
    );
    assert_eq!(
        place.refused(json!({ "do": "nonsense" })),
        "This plugin cannot do that."
    );
}

#[test]
fn the_page_starts_with_the_places_that_are_there() {
    let place = Place::new();
    let start = place.ask(json!({ "get": "start" }));
    assert_eq!(start["folders"], json!([]), "nothing is made up");
    assert_eq!((&start["trash"], &start["undo"]), (&json!(0), &Value::Null));
    assert_eq!(
        start["box"]["path"],
        to_text(place.top.join("space/projects").as_os_str())
    );
    place.dir("Downloads");
    place.dir("Work");
    place.ask(json!({ "do": "star", "path": "~/Work", "on": true }));
    let start = place.ask(json!({ "get": "start" }));
    assert_eq!(start["folders"], json!([place.text("Downloads")]));
    assert_eq!(start["starred"], json!([place.text("Work")]));
    // A star stays with its folder, and one on nothing is not shown
    place.ask(json!({ "do": "rename", "path": "~/Work", "name": "Job" }));
    assert_eq!(
        place.ask(json!({ "get": "start" }))["starred"],
        json!([place.text("Job")])
    );
    fs::remove_dir(place.path("Job")).unwrap();
    assert_eq!(place.ask(json!({ "get": "start" }))["starred"], json!([]));
    fs::remove_dir_all(place.top.join("space")).unwrap();
    assert_eq!(place.ask(json!({ "get": "start" }))["box"], Value::Null);
}

#[test]
fn the_search_finds_names_and_text() {
    let place = Place::new();
    place.put("a/Report.txt", "nothing");
    place.put("a/b/other.txt", "one\n  The REPORT is here \n");
    place.put("c.txt", "none");
    let find = |deep: bool, inside: bool| {
        let mut all = place.ask(json!({ "get": "find", "path": "~", "words": "report",
            "deep": deep, "inside": inside }));
        while all["done"] != true {
            all = place.ask(json!({ "get": "find", "id": all["id"], "from": 0 }));
        }
        all["hits"].as_array().unwrap().clone()
    };
    assert_eq!(find(false, true).len(), 0);
    let names = find(true, false);
    assert_eq!(names.len(), 1);
    assert_eq!(
        (&names[0]["row"][0], &names[0]["in"]),
        (&json!("Report.txt"), &json!(place.text("a")))
    );
    let text = find(true, true);
    assert_eq!(text.len(), 2);
    let line = text
        .iter()
        .find(|hit| hit["row"][0] == "other.txt")
        .unwrap();
    assert_eq!(line["line"], "Line 2: The REPORT is here");
    assert_eq!(
        place.refused(json!({ "get": "find", "path": "~", "words": " " })),
        "Say what to look for."
    );
}

#[test]
fn tiles_show_what_is_there() {
    let place = Place::new();
    let tile = |which: &str, folder: &str| {
        place.ask(json!({ "tile": which, "settings": { "folder": folder } }))
    };
    assert_eq!(
        tile("newest", "")["status"],
        "failed",
        "there is no Downloads yet"
    );
    place.dir("Downloads");
    assert_eq!(tile("newest", "")["text"], "No files in here yet.");
    for n in 0..6 {
        let path = place.put(&format!("Downloads/{n}.txt"), "12345");
        let time = std::time::UNIX_EPOCH + Duration::from_secs(n * 100);
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(time)
            .unwrap();
    }
    place.put("Downloads/.hidden", "");
    let newest = tile("newest", "~/Downloads");
    assert_eq!(newest["title"], "Newest in Downloads");
    let tasks = newest["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), 4);
    assert_eq!(
        (&tasks[0]["title"], &tasks[0]["text"]),
        (&json!("5.txt"), &json!("5 B"))
    );
    assert_eq!(tasks[0]["open"], place.text("Downloads/5.txt"));
    assert_eq!(tile("copies", "")["text"], "Nothing is being copied.");
}

#[test]
fn a_file_says_what_it_is() {
    let place = Place::new();
    let one = |path: &str| place.ask(json!({ "get": "one", "path": path }));
    place.put("cat.png", &"x".repeat(5000));
    place.put("long.txt", &"0123456789".repeat(50_000));
    place.put("site/app.js", "x");
    place.put("site/.env", "x");
    assert_eq!(one("~/cat.png")["show"], "picture");
    let long = one("~/long.txt");
    assert_eq!(long["text"].as_str().unwrap().len(), 64 * 1024);
    let hidden = |name: &str| one(&place.text(name))["box"]["hidden"].clone();
    assert_eq!(hidden("site/app.js"), false);
    assert_eq!(hidden("site/.env"), true);
    assert_eq!(hidden("site"), false);
}

#[test]
fn each_disk_is_there_once() {
    let place = Place::new();
    let start = place.ask(json!({ "get": "start" }));
    let disks = start["disks"].as_array().unwrap().iter();
    let mut paths: Vec<_> = disks.map(|disk| disk["path"].as_str().unwrap()).collect();
    assert_eq!(paths[0], "/");
    let all = paths.len();
    paths.sort();
    paths.dedup();
    assert_eq!(paths.len(), all);
}

#[test]
fn a_short_search_is_answered_at_once() {
    let place = Place::new();
    place.put("report.txt", "");
    let all = place.ask(json!({ "get": "find", "path": "~", "words": "report",
        "deep": true, "inside": false }));
    let hits = all["hits"].as_array().unwrap().len();
    assert_eq!((&all["done"], hits), (&json!(true), 1));
}

#[test]
fn a_picture_comes_in_pieces() {
    let place = Place::new();
    let picture = "0123456789".repeat(400_000);
    place.put("cat.png", &picture);
    let mut got: Vec<u8> = Vec::new();
    loop {
        let piece = place.ask(json!({ "get": "picture", "path": "~/cat.png", "from": got.len() }));
        let bytes = plugin_kit::base64::decode(piece["data"].as_str().unwrap()).unwrap();
        got.extend(&bytes);
        assert_eq!(
            (&piece["next"], &piece["size"]),
            (&json!(got.len()), &json!(4_000_000))
        );
        if bytes.is_empty() || got.len() == picture.len() {
            break;
        }
    }
    assert!(got == picture.as_bytes());
}

#[test]
fn owners_have_names() {
    let place = Place::new();
    assert_eq!(place.keeper.person(0), "root");
    assert_eq!(place.keeper.group(0), "root");
    // One that has none, and it is remembered apart from a group with that number
    assert_eq!(place.keeper.person(4_000_111), "4000111");
}

#[test]
fn a_text_can_be_edited_if_nothing_in_it_would_get_lost() {
    let place = Place::new();
    let edit = |name: &str, text: &str| {
        place.put(name, text);
        let one = place.ask(json!({ "get": "one", "path": format!("~/{name}") }));
        (one["edit"].clone(), one["cut"].clone())
    };
    let (yes, no) = (json!(true), json!(false));
    assert_eq!(edit("a.txt", "one\ntwo\n"), (yes.clone(), no.clone()));
    assert_eq!(edit("b.txt", "one\r\ntwo\n"), (no.clone(), no.clone()));
    assert_eq!(edit("c.svg", "<svg/>"), (no.clone(), no.clone()));
    let long = "one\n".repeat(120_000);
    assert_eq!(edit("d.txt", &long), (no, yes));
}

#[test]
fn a_link_says_what_it_leads_to() {
    let place = Place::new();
    place.put("odd/file.txt", "x");
    std::os::unix::fs::symlink("file.txt", place.path("odd/way")).unwrap();
    std::os::unix::fs::symlink("/dev/null", place.path("odd/null")).unwrap();
    let list = place.ask(json!({ "get": "list", "path": "~/odd" }));
    let rows = list["rows"].as_array().unwrap();
    let kind = |name: &str| rows.iter().find(|row| row[0] == name).unwrap()[1].clone();
    assert_eq!((kind("file.txt"), kind("way")), (json!("f"), json!("F")));
    assert_ne!(kind("null"), "D");
}

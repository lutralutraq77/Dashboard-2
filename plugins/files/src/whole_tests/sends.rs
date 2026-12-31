//! Uploads and downloads.

use super::*;
use plugin_kit::base64;

/// All bytes of a download, as the dashboard gets them.
#[track_caller]
fn fetch(place: &Place, paths: &[&str]) -> (String, Vec<u8>) {
    let ready = place.ask(json!({ "do": "download", "paths": paths }));
    let mut bytes = Vec::new();
    loop {
        let request = json!({ "get": "download", "id": ready["download"], "at": bytes.len() });
        let piece = place.ask(request.clone());
        // An answer can get lost, and then the same piece is asked for again
        assert_eq!(place.ask(request), piece);
        bytes.extend(base64::decode(piece["data"].as_str().unwrap()).unwrap());
        assert_eq!(piece["next"], bytes.len());
        if piece["end"] == true {
            break;
        }
    }
    assert_eq!(ready["size"], bytes.len(), "the size was known before");
    (ready["name"].as_str().unwrap().into(), bytes)
}

fn number(bytes: &[u8], at: usize, long: usize) -> usize {
    bytes[at..at + long]
        .iter()
        .rev()
        .fold(0, |sum, b| sum << 8 | usize::from(*b))
}

/// Reads a .zip from the list at its end, as programs do. Gives names, contents and kinds with rights.
fn unzip(bytes: &[u8]) -> Vec<(String, Vec<u8>, u32)> {
    let end = bytes.len() - 22;
    assert_eq!(&bytes[end..end + 4], b"PK\x05\x06");
    let mut at = number(bytes, end + 16, 4);
    let mut out = Vec::new();
    for _ in 0..number(bytes, end + 10, 2) {
        assert_eq!(&bytes[at..at + 4], b"PK\x01\x02");
        let (crc, size) = (number(bytes, at + 16, 4), number(bytes, at + 24, 4));
        let (name, more) = (number(bytes, at + 28, 2), number(bytes, at + 30, 2));
        let mode = number(bytes, at + 40, 2) as u32;
        let head = number(bytes, at + 42, 4);
        let text = String::from_utf8(bytes[at + 46..at + 46 + name].to_vec()).unwrap();
        assert_eq!(&bytes[head..head + 4], b"PK\x03\x04");
        let from = head + 30 + number(bytes, head + 26, 2) + number(bytes, head + 28, 2);
        let content = bytes[from..from + size].to_vec();
        let mut check = crate::crc::Crc::default();
        check.add(&content);
        assert_eq!(check.number() as usize, crc, "{text}");
        assert_eq!(number(bytes, from + size + 4, 4), crc);
        out.push((text, content, mode));
        at += 46 + name + more;
    }
    assert_eq!(at, end);
    out
}

#[test]
fn a_file_is_sent_as_it_is() {
    let place = Place::new();
    let long = "0123456789abcdef".repeat(300_000);
    place.put("Grüße.bin", &long);
    place.put("empty", "");
    let (name, bytes) = fetch(&place, &["~/Grüße.bin"]);
    assert_eq!(
        (name.as_str(), bytes == long.as_bytes()),
        ("Grüße.bin", true)
    );
    assert_eq!(fetch(&place, &["~/empty"]), ("empty".into(), vec![]));
}

#[test]
fn several_things_are_sent_as_one_zip() {
    let place = Place::new();
    let long = "0123456789abcdef".repeat(300_000);
    place.put("Films/a.txt", "a");
    place.put("Films/deep/b.bin", &long);
    place.dir("Films/none");
    place.put("other/a.txt", "2");
    std::os::unix::fs::symlink("a.txt", place.path("Films/link")).unwrap();
    let (name, bytes) = fetch(&place, &["~/Films"]);
    assert_eq!(name, "Films.zip");
    let files = unzip(&bytes);
    let names: Vec<_> = files.iter().map(|(name, ..)| name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Films/",
            "Films/a.txt",
            "Films/deep/",
            "Films/deep/b.bin",
            "Films/link",
            "Films/none/"
        ]
    );
    assert!(files[3].1 == long.as_bytes());
    assert_eq!((files[1].2, files[4].2 & 0o170_000), (0o100_644, 0o120_000));
    assert_eq!(files[4].1, b"a.txt");
    // Two with one name, from different folders
    let (name, bytes) = fetch(&place, &["~/Films/a.txt", "~/other/a.txt"]);
    let files = unzip(&bytes);
    assert_eq!(
        (name.as_str(), &*files[1].0, &*files[1].1),
        ("files.zip", "a (2).txt", &b"2"[..])
    );
    let (name, _) = fetch(&place, &["~/Films/a.txt", "~/Films/deep"]);
    assert_eq!(name, "Films.zip");
}

#[test]
fn a_file_that_changes_ends_the_download() {
    let place = Place::new();
    let path = place.put("a.txt", "one");
    let ready = place.ask(json!({ "do": "download", "paths": ["~/a.txt"] }));
    std::thread::sleep(Duration::from_millis(20));
    fs::write(path, "two").unwrap();
    let piece = json!({ "get": "download", "id": ready["download"], "at": 0 });
    assert!(place.refused(piece).contains("changed while it was sent"));
    assert!(
        place
            .refused(json!({ "get": "download", "id": "x", "at": 0 }))
            .contains("has ended")
    );
    assert!(
        place
            .refused(json!({ "do": "download", "paths": [] }))
            .contains("Say what")
    );
    std::os::unix::net::UnixListener::bind(place.path("socket")).unwrap();
    let nothing = json!({ "do": "download", "paths": ["~/socket"] });
    assert_eq!(place.refused(nothing), "This cannot be downloaded.");
}

#[test]
fn an_upload_gets_its_name_when_it_is_complete() {
    let place = Place::new();
    place.put("a.txt", "old");
    let begin = |size: usize| {
        place.ask(json!({ "do": "upload", "to": "~", "name": "a.txt", "size": size }))["upload"]
            .clone()
    };
    let piece = |id: &Value, at: usize, text: &str| json!({ "do": "move-part", "id": id, "at": at, "data": base64::encode(text.as_bytes()) });
    let id = begin(6);
    place.ask(piece(&id, 0, "abc"));
    assert!(
        place
            .refused(json!({ "do": "uploaded", "id": id }))
            .contains("missing")
    );
    assert!(
        place.refused(piece(&id, 5, "f")).contains("missing"),
        "a hole"
    );
    assert!(place.refused(piece(&id, 3, "defg")).contains("longer"));
    let list = place.ask(json!({ "get": "list", "path": "~" }));
    assert!(
        !names(&list).iter().any(|name| name.starts_with(".mainlib")),
        "it stays out of sight"
    );
    // The same piece twice does no harm
    place.ask(piece(&id, 0, "abc"));
    place.ask(piece(&id, 3, "def"));
    let done = place.ask(json!({ "do": "uploaded", "id": id }));
    assert_eq!(
        (&done["name"], &done["undo"]),
        (&json!("a (2).txt"), &json!(true))
    );
    assert_eq!(
        (place.read("a.txt"), place.read("a (2).txt")),
        ("old".into(), "abcdef".into())
    );
    assert_eq!(mode(&place.path("a (2).txt")), 0o644);
    place.undo();
    assert!(!place.has("a (2).txt"));
    let empty = begin(0);
    place.ask(json!({ "do": "uploaded", "id": empty }));
    assert_eq!(place.read("a (2).txt"), "");

    let id = begin(3);
    place.ask(json!({ "do": "stop-upload", "id": id }));
    assert!(place.refused(piece(&id, 0, "abc")).contains("has ended"));
    begin(3);
    place
        .keeper
        .end_old_uploads(crate::store::now() + 25 * 3600 * 1000);
    assert_eq!(place.half(), Vec::<PathBuf>::new());
}

#[test]
fn an_upload_that_nobody_goes_on_with_ends_after_a_day() {
    const HOUR: u64 = 3600 * 1000;
    let place = Place::new();
    let up = place.ask(json!({ "do": "upload", "to": "~", "name": "a.txt", "size": 2 }));
    let piece =
        json!({ "do": "move-part", "id": up["upload"], "at": 0, "data": base64::encode(b"a") });
    place.ask(piece.clone());
    let now = crate::store::now();
    place.keeper.end_old_uploads(now + 23 * HOUR);
    place.ask(piece.clone());
    place.keeper.end_old_uploads(now + 25 * HOUR);
    assert!(place.refused(piece).contains("ended"));
    assert_eq!(place.half(), Vec::<PathBuf>::new());
}

#[test]
fn many_things_with_one_name_all_come_along() {
    let place = Place::new();
    let paths: Vec<_> = (0..4)
        .map(|n| {
            place.put(&format!("{n}/a.txt"), &n.to_string());
            format!("~/{n}/a.txt")
        })
        .collect();
    let paths: Vec<_> = paths.iter().map(String::as_str).collect();
    let (_, bytes) = fetch(&place, &paths);
    let files = unzip(&bytes);
    let names: Vec<_> = files.iter().map(|(name, ..)| name.as_str()).collect();
    assert_eq!(names, ["a.txt", "a (2).txt", "a (3).txt", "a (4).txt"]);
    assert_eq!(files[3].1, b"3");
}

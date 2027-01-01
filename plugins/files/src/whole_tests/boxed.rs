//! AI Box: no way lets a password, a key or a link into a project.

use std::os::unix::fs::symlink;

use super::*;

pub const KEY: &str = concat!("-----BEGIN OPENSSH ", "PRIVATE KEY-----\nabc\n");

fn add(paths: &[&str]) -> Value {
    json!({ "do": "box", "paths": paths, "project": "site", "new": false })
}

#[test]
fn a_project_gets_a_copy_without_secrets() {
    let place = Place::new();
    place.put("app/main.rs", "fn main() {}");
    place.put("app/.env", "TOKEN=1");
    place.put("app/deep/tls.pem", KEY);
    symlink("/etc", place.path("app/etc")).unwrap();
    let projects = place.ask(json!({ "get": "projects" }));
    assert_eq!(projects["projects"], json!(["site"]));
    let out = place.ask(json!({ "get": "stays-out", "paths": ["~/app"] }));
    let mut out: Vec<_> = out["out"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o.as_str().unwrap())
        .collect();
    out.sort_unstable();
    assert_eq!(out, [".env", "etc", "tls.pem"]);
    let done = place.ask(add(&["~/app"]));
    let words = done["words"].as_str().unwrap();
    assert!(
        words.starts_with("Copied app to site in AI Box. Left out: "),
        "{words}"
    );
    assert_eq!(place.read("site/app/main.rs"), "fn main() {}");
    for out in ["site/app/.env", "site/app/deep/tls.pem", "site/app/etc"] {
        assert!(!place.has(out), "{out}");
    }
    assert!(place.has("app/.env"), "the original stays complete");
    assert_eq!(place.half(), Vec::<PathBuf>::new());
}

#[test]
fn no_way_lets_a_secret_in() {
    let place = Place::new();
    place.put(".env", "TOKEN=1");
    place.put("server.key", KEY);
    place.put("folder/id_ed25519", "x");
    symlink("/etc/passwd", place.path("link")).unwrap();
    let site = place.text("site");
    // By itself, and by moving
    for path in ["~/.env", "~/server.key", "~/link"] {
        assert_eq!(place.refused(add(&[path])), "Nothing was added.", "{path}");
        let moves = json!({ "do": "carry", "paths": [path], "to": site, "move": true });
        assert!(place.refused(moves).contains("stay behind"), "{path}");
    }
    let moves = json!({ "do": "carry", "paths": ["~/folder"], "to": site, "move": true });
    assert!(place.refused(moves).contains("id_ed25519"));
    // By name, by text and by upload
    place.put("site/plain.key", "public");
    let plain = place.text("site/plain.key");
    let rename = json!({ "do": "rename", "path": plain, "name": ".env" });
    assert!(place.refused(rename).contains("stays out of AI Box"));
    assert!(
        place
            .refused(json!({ "do": "save", "path": plain, "text": KEY }))
            .contains("stays out")
    );
    let make = json!({ "do": "make", "folder": site, "name": ".env", "kind": "file" });
    assert!(place.refused(make).contains("stays out"));
    let upload = json!({ "do": "upload", "to": site, "name": ".env", "size": 1 });
    assert!(place.refused(upload).contains("stays out"));
    let id = place.ask(json!({ "do": "upload", "to": site, "name": "a.key", "size": KEY.len() }));
    let data = plugin_kit::base64::encode(KEY.as_bytes());
    place.ask(json!({ "do": "move-part", "id": id["upload"], "at": 0, "data": data }));
    assert!(
        place
            .refused(json!({ "do": "uploaded", "id": id["upload"] }))
            .contains("stays out")
    );
    // Out of the Trash
    place.put("site/later.key", "fine");
    place.ask(json!({ "do": "trash", "paths": [place.text("site/later.key")] }));
    let trash = place.ask(json!({ "get": "trash" }));
    let at = trash["rows"][0]["id"].as_str().unwrap();
    fs::write(at, KEY).unwrap();
    assert!(
        place
            .refused(json!({ "do": "restore", "ids": [at] }))
            .contains("stays out")
    );
    assert!(place.refused(json!({ "do": "undo" })).contains("stays out"));
    let left: Vec<_> = fs::read_dir(place.path("site"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert_eq!(left, ["plain.key"]);
    assert_eq!(place.half(), Vec::<PathBuf>::new());
}

#[test]
fn a_new_project_is_made_by_ai_box_itself() {
    let place = Place::new();
    place.put("a.txt", "a");
    let new = json!({ "do": "box", "paths": ["~/a.txt"], "project": " shop ", "new": true });
    let program = place.put(".local/bin/ai-box", "");
    let script = |text: &str| {
        // Written under another name first, or Linux may still see it as open for writing
        let new = program.with_extension("new");
        fs::write(&new, format!("#!/bin/sh\n{text}\n")).unwrap();
        fs::set_permissions(&new, fs::Permissions::from_mode(0o755)).unwrap();
        fs::rename(&new, &program).unwrap();
    };
    script("echo 'ai-box: There is a project called shop already.' >&2; exit 1");
    assert_eq!(
        place.refused(new.clone()),
        "There is a project called shop already."
    );
    let projects = place.top.join("space/projects");
    script(&format!(
        "[ \"$*\" = 'program new shop' ] && mkdir '{0}/shop' && echo '{{\"path\":\"{0}/shop\"}}'",
        projects.display()
    ));
    let done = place.ask(new);
    assert_eq!(done["words"], "Copied a.txt to shop in AI Box");
    assert_eq!(
        fs::read_to_string(projects.join("shop/a.txt")).unwrap(),
        "a"
    );
    // Nothing goes beside the projects
    let projects = projects.to_str().unwrap();
    let beside = json!({ "do": "carry", "paths": ["~/a.txt"], "to": projects });
    assert_eq!(place.refused(beside), "Only projects belong in here.");
}

#[test]
fn without_ai_box_the_page_is_told() {
    let place = Place::new();
    fs::remove_dir_all(place.top.join("space")).unwrap();
    let refusal = ask(&place.keeper, json!({ "get": "projects" })).unwrap_err();
    assert_eq!(refusal.code.as_deref(), Some("no_box"));
}

#[test]
fn new_files_with_the_name_of_a_secret_stay_out_too() {
    let place = Place::new();
    let make = |folder: &str, name: &str, kind: &str| json!({ "do": "make", "folder": folder, "name": name, "kind": kind });
    let site = place.text("site");
    assert!(
        place
            .refused(make(&site, ".env", "file"))
            .contains("AI Box")
    );
    place.ask(make(&site, "app.js", "file"));
    place.ask(make("~", ".env", "file"));
    place.ask(make("~", "docs", "folder"));
    assert!(place.has("site/app.js") && place.has(".env") && place.has("docs"));
}

#[test]
fn outside_of_ai_box_a_key_is_a_file_like_any_other() {
    let place = Place::new();
    place.put("plain.key", "public");
    place.put("site/a.txt", "a");
    let save = |path: &str, text: &str| json!({ "do": "save", "path": path, "text": text });
    place.ask(save("~/plain.key", KEY));
    place.ask(save(&place.text("site/a.txt"), "b"));
    assert_eq!(place.read("plain.key"), KEY);
    assert_eq!(place.read("site/a.txt"), "b");
}

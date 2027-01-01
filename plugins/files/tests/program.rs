//! The program as systemd starts it, and what the dashboard makes of plugin.yaml.

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::{
        fd::OwnedFd,
        unix::net::{UnixListener, UnixStream},
    },
    path::Path,
    process::{Command, Stdio},
};

use mainlib::plugins::manifest::Manifest;
use serde_json::{Value, json};

const PROGRAM: &str = env!("CARGO_BIN_EXE_mainlib-files");

#[test]
fn the_page_and_agents_reach_the_program() {
    let home = std::env::temp_dir().join(format!("mainlib-files-reach-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(home.join("Documents")).unwrap();
    let listener = UnixListener::bind(home.join("socket")).unwrap();
    let mut child = Command::new(PROGRAM)
        .env("HOME", &home)
        .stdin(Stdio::from(OwnedFd::from(listener)))
        .spawn()
        .unwrap();
    let ask = |kind: &str, request: Value| -> Value {
        let mut stream = UnixStream::connect(home.join("socket")).unwrap();
        let by = json!({ "kind": kind, "name": "alex" });
        let line = json!({ "user": "alex", "by": by, "request": request });
        writeln!(stream, "{line}").unwrap();
        let mut answer = String::new();
        BufReader::new(stream).read_line(&mut answer).unwrap();
        serde_json::from_str(&answer).unwrap()
    };
    let start = ask("person", json!({ "get": "start" }));
    let list = ask("person", json!({ "get": "list", "path": "~" }));
    let command = |words: Value| ask("agent", json!({ "command": { "words": words } }));
    let (help, closed) = (command(json!(["help"])), command(json!(["list", "~"])));
    child.kill().unwrap();
    child.wait().unwrap();
    fs::remove_dir_all(&home).unwrap();

    assert_eq!(start["ok"], true, "{start}");
    assert_eq!(start["starred"], json!([]), "nothing is made up");
    assert_eq!(start["open"], json!([]), "agents see nothing at first");
    assert!(list.to_string().contains("Documents"), "{list}");
    assert_eq!(help["ok"], true, "{help}");
    assert_eq!(closed["ok"], false, "{closed}");
}

#[test]
fn the_dashboard_accepts_plugin_yaml() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    let text = fs::read_to_string(folder.join("plugin.yaml")).unwrap();
    let manifest = Manifest::parse(&text).unwrap();
    assert_eq!(manifest.program.as_deref(), Some("mainlib-files"));
    assert_eq!(manifest.version, env!("CARGO_PKG_VERSION"));
    assert!(folder.join("web").join(&manifest.page).is_file());
}

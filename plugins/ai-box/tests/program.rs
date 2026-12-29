//! The program as systemd starts it and as agents call it, and what the dashboard makes of
//! plugin.yaml.

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::{
        fd::OwnedFd,
        unix::net::{UnixListener, UnixStream},
    },
    path::Path,
    process::{Command, Stdio},
    thread,
    time::Duration,
};

use mainlib::plugins::manifest::Manifest;
use serde_json::{Value, json};

const PROGRAM: &str = env!("CARGO_BIN_EXE_mainlib-ai-box");

#[test]
fn the_page_and_agents_reach_the_same_program() {
    let home = std::env::temp_dir().join(format!("mainlib-ai-box-reach-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    let agent = |words: &[&str]| {
        let mut command = Command::new(PROGRAM);
        command.args(words).env("HOME", &home).output().unwrap()
    };
    let alone = agent(&["do", "help"]);
    assert!(!alone.status.success());
    assert!(String::from_utf8_lossy(&alone.stderr).contains("does not run"));

    let listener = UnixListener::bind(home.join("socket")).unwrap();
    let mut child = Command::new(PROGRAM)
        .env("HOME", &home)
        .env("SHELL", "/bin/sh")
        .stdin(Stdio::from(OwnedFd::from(listener)))
        .spawn()
        .unwrap();
    let mut stream = UnixStream::connect(home.join("socket")).unwrap();
    let by = json!({ "kind": "person", "name": "alex" });
    let line = json!({ "user": "alex", "by": by, "request": { "get": "all" } });
    writeln!(stream, "{line}").unwrap();
    let mut answer = String::new();
    BufReader::new(stream).read_line(&mut answer).unwrap();
    let state: Value = serde_json::from_str(&answer).unwrap();
    let socket = home.join(".local/state/mainlib/ai-box/agents.sock");
    for _ in 0..100 {
        if socket.exists() {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    let help = agent(&["do", "help"]);
    let wrong = agent(&["do", "fly", "--as", "robot"]);
    child.kill().unwrap();
    child.wait().unwrap();
    fs::remove_dir_all(&home).unwrap();

    assert_eq!(state["ok"], true, "{state}");
    assert_eq!(state["projects"], json!([]), "nothing is made up");
    assert!(help.status.success(), "{help:?}");
    let help: Value = serde_json::from_slice(&help.stdout).unwrap();
    assert!(!help["commands"].as_array().unwrap().is_empty(), "{help}");
    assert!(!wrong.status.success(), "{wrong:?}");
}

#[test]
fn the_dashboard_accepts_plugin_yaml() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    let text = fs::read_to_string(folder.join("plugin.yaml")).unwrap();
    let manifest = Manifest::parse(&text).unwrap();
    assert_eq!(manifest.program.as_deref(), Some("mainlib-ai-box"));
    assert_eq!(manifest.version, env!("CARGO_PKG_VERSION"));
    assert!(folder.join("web").join(&manifest.page).is_file());
}

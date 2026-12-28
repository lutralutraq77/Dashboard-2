//! The program itself, started the way the dashboard and the Workflow plugin start it.

use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixListener,
    process::{Command, Output, Stdio},
};

fn run(args: &[&str], input: &str) -> Output {
    let home = std::env::temp_dir().join(format!("mainlib-agents-program-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_mainlib-agents"))
        .args(args)
        .env_clear()
        .env("HOME", home)
        .env("PATH", "/no/programs")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // It may have ended without reading anything
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    child.wait_with_output().unwrap()
}

#[test]
fn a_step_answers_with_one_line_of_json() {
    let out = run(&["step"], r#"{"id":"r1","prompt":"Hello"}"#);
    let text = String::from_utf8(out.stdout).unwrap();
    assert_eq!(text.lines().count(), 1, "{text}");
    let answer: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(answer["status"], "failed");
    assert!(answer["error"].is_string(), "{text}");
}

/// What Claude's program runs after each tool of an agent, to hear the pinned note.
#[test]
fn an_agent_hears_its_note_after_a_tool_but_a_helper_does_not() {
    let folder = std::env::temp_dir().join(format!("mainlib-agents-note-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let (socket, config) = (folder.join("s"), folder.join("tools.json"));
    let _ = std::fs::remove_file(&socket);
    let env = serde_json::json!({ "MAINLIB_AGENTS_SOCKET": socket, "MAINLIB_AGENT": "a1", "MAINLIB_AGENT_TOKEN": "t" });
    let tools = serde_json::json!({ "mcpServers": { "dashboard": { "env": env } } });
    std::fs::write(&config, tools.to_string()).unwrap();
    let listener = UnixListener::bind(&socket).unwrap();
    let asked = std::thread::spawn(move || {
        let mut calls = Vec::new();
        for answer in [r#"{"Ok":"Keep to it"}"#, r#"{"Ok":""}"#] {
            let (mut stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            writeln!(stream, "{answer}").unwrap();
            calls.push(line);
        }
        calls
    });
    let config = config.to_str().unwrap();
    let after = |hook: &str| String::from_utf8(run(&["note", config], hook).stdout).unwrap();
    assert_eq!(after(r#"{"agent_id":"h1"}"#), "", "it asks nothing");
    let words: serde_json::Value = serde_json::from_str(&after("{}")).unwrap();
    assert_eq!(
        words["hookSpecificOutput"],
        serde_json::json!({ "hookEventName": "PostToolUse", "additionalContext": "Keep to it" })
    );
    assert_eq!(after("{}"), "", "nothing new");
    let calls = asked.join().unwrap();
    assert!(calls[0].contains(r#""agent":"a1""#) && calls[0].contains(r#""tool":"note""#));
    // Without the dashboard the agent works on
    std::fs::remove_file(&socket).unwrap();
    let alone = run(&["note", config], "{}");
    assert!(alone.status.success() && alone.stdout.is_empty());
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn it_explains_itself_and_needs_its_socket() {
    let help = run(&["help"], "");
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("mainlib-agents step"));
    let alone = run(&[], "");
    assert!(!alone.status.success());
    assert!(!alone.stderr.is_empty());
}

//! Files and changes, with the real desk.py. The stand-in for a box is only a shell in the folder.

use super::*;

impl Server {
    pub(super) fn folder(&self) -> PathBuf {
        self.files.home.join("site")
    }

    pub(super) fn write(&self, path: &str, text: &str) {
        let path = self.folder().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    pub(super) fn text(&self, path: &str) -> String {
        fs::read_to_string(self.folder().join(path)).unwrap()
    }

    fn get(&self, what: &str, path: &str) -> Value {
        self.good(json!({ "get": what, "id": "site", "path": path }))
    }

    fn does(&self, what: &str, path: &str, more: Value) -> Result<Value, Refusal> {
        let mut request = json!({ "do": what, "id": "site", "path": path });
        request
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        self.ask(request)
    }

    fn code(&self, what: &str, path: &str, more: Value) -> String {
        self.does(what, path, more)
            .unwrap_err()
            .code
            .unwrap_or_default()
    }

    /// Under a name of its own, because not every computer has one set up for git.
    fn run_git(&self, args: &[&str]) -> std::process::Output {
        let mut git = std::process::Command::new("git");
        for who in ["AUTHOR", "COMMITTER"] {
            git.env(format!("GIT_{who}_NAME"), "Claude")
                .env(format!("GIT_{who}_EMAIL"), "c@localhost");
        }
        git.args(args).current_dir(self.folder()).output().unwrap()
    }

    pub(super) fn git(&self, args: &[&str]) -> String {
        let output = self.run_git(args);
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().into()
    }

    fn changes(&self) -> Vec<(String, String)> {
        let all = self.get("changes", "")["files"].clone();
        let word = |value: &Value| value.as_str().unwrap().to_string();
        all.as_array()
            .unwrap()
            .iter()
            .map(|one| (word(&one["state"]), word(&one["path"])))
            .collect()
    }
}

/// A project with one commit of these files.
pub(super) fn with_versions(files: &[(&str, &str)]) -> Server {
    let server = Server::start();
    server.good(json!({ "do": "versions", "id": "site" }));
    for (path, text) in files {
        server.write(path, text);
    }
    server.git(&["add", "--all"]);
    server.git(&["commit", "--quiet", "-m", "first"]);
    server
}

fn pair(state: &str, path: &str) -> (String, String) {
    (state.into(), path.into())
}

#[test]
fn files_are_listed_read_and_written() {
    let server = Server::start();
    for (path, text) in [
        ("b.txt", "b"),
        ("A.txt", "a"),
        ("src/deep/x.rs", "fn"),
        (".git/config", "x"),
        (".env", "KEY=1"),
    ] {
        server.write(path, text);
    }
    let list = server.get("files", "");
    let names: Vec<_> = list["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| one["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["src", ".env", "A.txt", "b.txt"]);
    assert_eq!(list["hidden"], json!([".env"]));
    assert_eq!(
        server.get("files", "src/deep")["entries"][0]["name"],
        "x.rs"
    );
    // In a real box it is empty. The page says so, whatever is in it here
    assert_eq!(
        server.get("file", ".env"),
        json!({ "kind": "hidden", "size": 0 })
    );

    let file = server.get("file", "b.txt");
    assert_eq!(
        (&file["kind"], &file["text"]),
        (&json!("text"), &json!("b"))
    );
    let saved = server
        .does(
            "write",
            "b.txt",
            json!({ "text": "ü\n", "stamp": file["stamp"] }),
        )
        .unwrap();
    assert_eq!(server.text("b.txt"), "ü\n");
    // Claude was faster
    server.write("b.txt", "from Claude");
    assert_eq!(
        server.code(
            "write",
            "b.txt",
            json!({ "text": "x", "stamp": saved["stamp"] })
        ),
        "changed"
    );
    assert_eq!(server.text("b.txt"), "from Claude");
    // A new file never takes the place of another one
    assert_eq!(
        server.code("write", "b.txt", json!({ "text": "x" })),
        "there"
    );
    server
        .does("write", "new/CLAUDE.md", json!({ "text": "Be kind." }))
        .unwrap();
    assert_eq!(server.text("new/CLAUDE.md"), "Be kind.");
    assert_eq!(
        server.code("write", "conf/.env", json!({ "text": "x" })),
        "secret"
    );
    server.does("folder", "empty", json!({})).unwrap();
    assert!(server.folder().join("empty").is_dir());
    server.does("remove", "new", json!({})).unwrap();
    assert!(!server.folder().join("new").exists());
    assert_eq!(server.code("remove", "new", json!({})), "gone");
    assert!(server.does("remove", "", json!({})).is_err());
    assert!(server.folder().exists());
}

#[test]
fn nothing_leads_out_of_the_project() {
    let server = Server::start();
    fs::write(server.files.home.join("diary"), "mine").unwrap();
    server.write("in/here", "x");
    for (link, to) in [
        ("out", "../diary"),
        ("up", ".."),
        ("dangling", "../new"),
        ("fine", "in/here"),
    ] {
        std::os::unix::fs::symlink(to, server.folder().join(link)).unwrap();
    }
    let read = |path: &str| server.ask(json!({ "get": "file", "id": "site", "path": path }));
    for path in [
        "../diary",
        "/etc/passwd",
        "in/../../diary",
        "out",
        "up/diary",
        ".git/config",
        "in/.git/x",
    ] {
        assert!(read(path).is_err(), "{path}");
        assert!(
            server.does("write", path, json!({ "text": "x" })).is_err(),
            "{path}"
        );
    }
    assert!(
        server
            .does("write", "dangling", json!({ "text": "x" }))
            .is_err()
    );
    assert!(!server.files.home.join("new").exists());
    assert_eq!(read("fine").unwrap()["text"], "x");
    // The link goes, and not what it leads to
    server.does("remove", "out", json!({})).unwrap();
    server.does("remove", "up", json!({})).unwrap();
    assert_eq!(
        fs::read_to_string(server.files.home.join("diary")).unwrap(),
        "mine"
    );
}

#[test]
fn files_go_up_and_down_in_parts() {
    let server = Server::start();
    let part = |at: usize, data: &str| {
        server.does("part", "", json!({ "item": "a1", "at": at, "data": data }))
    };
    part(0, "AAEC").unwrap();
    assert!(part(0, "AAEC").is_err());
    part(3, "/w==").unwrap();
    server
        .does("put", "pics/a.bin", json!({ "item": "a1" }))
        .unwrap();
    assert_eq!(
        fs::read(server.folder().join("pics/a.bin")).unwrap(),
        [0, 1, 2, 255]
    );
    let piece = server.good(json!({ "get": "piece", "id": "site", "path": "pics/a.bin", "at": 1 }));
    assert_eq!(
        (&piece["size"], &piece["data"]),
        (&json!(4), &json!("AQL/"))
    );
    assert_eq!(server.get("file", "pics/a.bin")["kind"], "other");
    part(0, "AAEC").unwrap();
    assert_eq!(
        server.code("put", "pics/a.bin", json!({ "item": "a1" })),
        "there"
    );
    server
        .does("put", "pics/a.bin", json!({ "item": "a1", "over": true }))
        .unwrap();
    assert_eq!(
        fs::read(server.folder().join("pics/a.bin")).unwrap(),
        [0, 1, 2]
    );
    assert!(server.does("put", "x", json!({ "item": "../x" })).is_err());
    server.write("p.PNG", "not really");
    let picture = server.get("file", "p.PNG");
    assert_eq!(
        (&picture["kind"], &picture["type"]),
        (&json!("picture"), &json!("image/png"))
    );
}

#[test]
fn changes_are_shown_put_back_and_committed() {
    let long: String = (0..30).map(|n| format!("line {n}\n")).collect();
    let server = with_versions(&[
        ("a.txt", "one\ntwo\n"),
        ("gone.txt", "x\n"),
        ("old.txt", &long),
        ("ü b.txt", "x\n"),
    ]);
    assert!(server.changes().is_empty());
    server.write("a.txt", "one\n2\nthree\n");
    server.write("ü b.txt", "y\n");
    server.write("new/n.txt", "n\nm");
    fs::remove_file(server.folder().join("gone.txt")).unwrap();
    server.git(&["mv", "old.txt", "moved.txt"]);
    // Claude added one already, and the secrets with it
    server.write("staged.txt", "s\n");
    server.write(".env", "");
    server.git(&["add", "staged.txt", ".env"]);
    let mut changes = server.changes();
    changes.sort();
    assert_eq!(
        changes,
        [
            pair("changed", "a.txt"),
            pair("changed", "ü b.txt"),
            pair("gone", "gone.txt"),
            pair("moved", "moved.txt"),
            pair("new", "new/n.txt"),
            pair("new", "staged.txt")
        ]
    );
    let all = server.get("changes", "");
    let one = |path: &str| {
        all["files"]
            .as_array()
            .unwrap()
            .iter()
            .find(|one| one["path"] == path)
            .unwrap()
            .clone()
    };
    let lines = |path: &str| (one(path)["more"].clone(), one(path)["less"].clone());
    assert_eq!(lines("a.txt"), (json!(2), json!(1)));
    assert_eq!(lines("new/n.txt"), (json!(2), json!(0)));
    assert_eq!(lines("gone.txt"), (json!(0), json!(1)));
    assert_eq!(lines("moved.txt"), (json!(0), json!(0)));
    assert_eq!(all["branch"], "main");
    assert_eq!(all["log"][0]["text"], "first");

    let diff = |path: &str| {
        server.get("diff", path)["diff"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert!(diff("a.txt").ends_with("@@ -1,2 +1,3 @@\n one\n-two\n+2\n+three\n"));
    assert!(diff("new/n.txt").contains("+n\n+m"));
    assert!(diff("gone.txt").contains("\n-x"));
    assert!(diff("moved.txt").contains("rename from old.txt"));
    assert!(
        server
            .ask(json!({ "get": "diff", "id": "site", "path": ".env" }))
            .is_err()
    );

    for path in ["ü b.txt", "gone.txt", "moved.txt", "new/n.txt"] {
        server.does("back", path, json!({})).unwrap();
    }
    assert_eq!(
        (
            server.text("ü b.txt"),
            server.text("gone.txt"),
            server.text("old.txt")
        ),
        ("x\n".into(), "x\n".into(), long)
    );
    assert!(
        !server.folder().join("new/n.txt").exists() && !server.folder().join("moved.txt").exists()
    );
    assert_eq!(
        server.changes(),
        [pair("changed", "a.txt"), pair("new", "staged.txt")]
    );

    let commit = |paths: &[&str], text: &str| {
        server.ask(json!({ "do": "commit", "id": "site", "paths": paths, "text": text }))
    };
    assert!(
        commit(&[], "x").is_err()
            && commit(&["a.txt"], " ").is_err()
            && commit(&[".env"], "x").is_err()
    );
    commit(&["a.txt"], "Count better").unwrap();
    assert_eq!(
        server.git(&["log", "-1", "--format=%s %an", "--name-only"]),
        format!(
            "Count better {}\n\na.txt",
            server.files.home.file_name().unwrap().to_str().unwrap()
        )
    );
    commit(&["staged.txt"], "More").unwrap();
    assert!(server.changes().is_empty());
    let committed = server.git(&["ls-tree", "--name-only", "HEAD"]);
    assert!(!committed.contains(".env"), "{committed}");
}

#[test]
fn a_file_that_went_or_moved_can_be_committed() {
    let long: String = (0..30).map(|n| format!("line {n}\n")).collect();
    let server = with_versions(&[("a", "1\n"), ("b", "2\n"), ("old", &long)]);
    server.git(&["rm", "--quiet", "a"]);
    fs::remove_file(server.folder().join("b")).unwrap();
    server.git(&["mv", "old", "new"]);
    let paths: Vec<_> = server.changes().into_iter().map(|(_, path)| path).collect();
    assert_eq!(paths.len(), 3);
    server.good(json!({ "do": "commit", "id": "site", "paths": paths, "text": "Tidy up" }));
    assert_eq!(server.git(&["ls-tree", "--name-only", "HEAD"]), "new");
    assert!(server.changes().is_empty());
}

#[test]
fn a_project_without_versions_can_begin_with_them() {
    let server = Server::start();
    assert_eq!(server.get("changes", "")["git"], false);
    server.write("a", "1\n");
    server.good(json!({ "do": "start", "id": "site" }));
    assert_eq!(server.code("versions", "", json!({})), "running");
    server.good(json!({ "do": "end", "id": "site" }));
    server.until("quiet");
    // The same for a box that was opened in a terminal
    std::fs::write(server.tools.join("open"), "").unwrap();
    assert_eq!(server.code("versions", "", json!({})), "running");
    std::fs::remove_file(server.tools.join("open")).unwrap();
    server.good(json!({ "do": "versions", "id": "site" }));
    assert_eq!(server.changes(), [pair("new", "a")]);
    assert!(
        server.get("diff", "a")["diff"]
            .as_str()
            .unwrap()
            .contains("+1")
    );
    server.good(json!({ "do": "commit", "id": "site", "paths": ["a"], "text": "Begin" }));
    assert_eq!(server.git(&["log", "--format=%s"]), "Begin");
    assert!(
        server
            .bad(json!({ "do": "versions", "id": "site" }))
            .contains("already")
    );
}

#[test]
fn agents_look_but_do_not_touch() {
    let server = with_versions(&[("a", "1\n")]);
    server.write("a", "2\n");
    assert_eq!(
        server.agent("files site").unwrap()["entries"][0]["name"],
        "a"
    );
    assert_eq!(server.agent("file site a").unwrap()["text"], "2\n");
    assert_eq!(
        server.agent("changes site").unwrap()["files"][0]["path"],
        "a"
    );
    assert!(
        server.agent("diff site a").unwrap()["diff"]
            .as_str()
            .unwrap()
            .contains("+2")
    );
    let agent = Caller {
        by: By {
            kind: Kind::Agent,
            name: "x".into(),
        },
        ..Caller::person("alex")
    };
    for action in [
        "write", "part", "put", "folder", "remove", "back", "commit", "versions",
    ] {
        let request =
            json!({ "do": action, "id": "site", "path": "a", "paths": ["a"], "text": "x" });
        let refused = Api(server.boxes.clone())
            .answer(&agent, request)
            .unwrap_err();
        assert_eq!(refused.code.as_deref(), Some("only_people"), "{action}");
    }
    assert_eq!(server.text("a"), "2\n");
}

#[test]
fn a_box_for_files_does_not_get_in_the_way() {
    let server = Server::start();
    server.get("files", "");
    fs::write(server.tools.join("open"), "").unwrap();
    // It is ours, so nobody typed ai-box in a terminal
    assert_eq!(server.get("look", "")["elsewhere"], false);
    fs::remove_file(server.tools.join("open")).unwrap();
    server.good(json!({ "do": "forget", "id": "site" }));
    fs::write(server.tools.join("open"), "").unwrap();
    assert_eq!(
        server.get("look", "")["elsewhere"],
        true,
        "the box for files is closed"
    );
    fs::remove_file(server.tools.join("open")).unwrap();
    // It opens again by itself
    server.get("files", "");
    server.good(json!({ "do": "off", "id": "site" }));
}

#[test]
fn a_box_that_does_not_open_says_why() {
    let server = Server::start();
    let text =
        include_str!("../stand-in.sh").replace("exec bash", r#"fail "The network guard is off.""#);
    script(&server.tools.join("ai-box"), &text);
    let refused = server
        .ask(json!({ "get": "files", "id": "site" }))
        .unwrap_err();
    assert_eq!(refused.error, "The box closed. The network guard is off.");
    assert_eq!(refused.code.as_deref(), Some("closed"));
}

/// Two sides that changed the same line of `a`. Theirs also has `new`.
fn with_a_clash() -> Server {
    let server = with_versions(&[("a", "1\n"), ("b", "1\n"), (".env", "KEY=1\n")]);
    server.git(&["checkout", "--quiet", "-b", "theirs"]);
    server.write("a", "theirs\n");
    server.write("new", "x\n");
    server.git(&["add", "--all"]);
    server.git(&["commit", "--quiet", "-m", "theirs"]);
    server.git(&["checkout", "--quiet", "main"]);
    server.write("a", "mine\n");
    server.git(&["commit", "--quiet", "-am", "mine"]);
    let merge = server.run_git(&["merge", "--quiet", "theirs"]);
    assert!(!merge.status.success());
    // It stopped at the clash, and not before it began
    server.git(&["rev-parse", "--verify", "MERGE_HEAD"]);
    server
}

#[test]
fn two_sides_that_were_joined_by_hand_can_be_committed() {
    let server = with_a_clash();
    let commit = |paths: &[&str]| json!({ "paths": paths, "text": "Join" });
    assert_eq!(server.changes(), [pair("new", "new"), pair("clash", "a")]);
    assert_eq!(server.code("commit", "", commit(&["a", "new"])), "clash");
    assert_eq!(server.code("commit", "", commit(&["new"])), "joining");
    server.write("a", "both\n");
    assert_eq!(server.changes(), [pair("new", "new"), pair("changed", "a")]);
    // What is left out would go in unseen, or be lost
    assert_eq!(server.code("commit", "", commit(&["a"])), "joining");
    // But not what has nothing to do with it
    server.write("b", "2\n");
    server.does("commit", "", commit(&["a", "new"])).unwrap();
    assert_eq!(server.git(&["show", "HEAD:a"]), "both");
    assert_eq!(
        server.git(&["rev-parse", "HEAD^2"]),
        server.git(&["rev-parse", "theirs"])
    );
    assert_eq!(server.changes(), [pair("changed", "b")]);
}

#[test]
fn a_merge_never_takes_a_hidden_file_along() {
    let server = with_a_clash();
    server.write("a", "both\n");
    // In the box it looks empty, and Claude adds everything
    server.write(".env", "");
    server.git(&["add", "--all"]);
    let commit = json!({ "paths": ["a", "new"], "text": "Join" });
    server.does("commit", "", commit).unwrap();
    assert_eq!(server.git(&["show", "HEAD:.env"]), "KEY=1");
}

#[test]
fn no_hook_runs_for_a_commit_from_the_page() {
    let server = with_versions(&[("a", "1\n")]);
    for hook in [
        "pre-commit",
        "prepare-commit-msg",
        "commit-msg",
        "post-commit",
    ] {
        crate::testing::script(
            &server.folder().join(".git/hooks").join(hook),
            "touch ../hooked; touch hooked; exit 0",
        );
    }
    server.write("a", "2\n");
    server
        .does("commit", "", json!({ "paths": ["a"], "text": "Two" }))
        .unwrap();
    assert!(!server.folder().join("hooked").exists());
}

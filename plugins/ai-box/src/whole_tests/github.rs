//! Sending and fetching commits. The other side is a folder that git finds under a made-up address.

use super::{desk::with_versions, *};

const ADDRESS: &str = "https://git.example/me/site";

impl Server {
    /// An empty repository at the address.
    fn far(&self) -> PathBuf {
        let far = self.files.home.join("far/me/site");
        fs::create_dir_all(&far).unwrap();
        self.far_git(&["init", "--quiet", "--bare", "--initial-branch=main"]);
        let map = format!(
            "[url \"file://{}/\"]\n\tinsteadOf = https://git.example/\n[user]\n\tname = Alex\n\temail = alex@example.com\n",
            self.files.home.join("far").display()
        );
        fs::write(self.files.home.join(".gitconfig"), map).unwrap();
        far
    }

    fn far_git(&self, args: &[&str]) -> String {
        let far = self.files.home.join("far/me/site");
        let output = std::process::Command::new("git")
            .args(args)
            .current_dir(far)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().into()
    }

    /// Somebody else sends a commit.
    fn somebody(&self, file: &str) {
        let copy = temp_dir().join("copy");
        let far = self.files.home.join("far/me/site");
        let git = |args: &[&str]| {
            let who = ["-c", "user.name=Kim", "-c", "user.email=kim@example.com"];
            let done = std::process::Command::new("git")
                .args(who)
                .args(args)
                .current_dir(copy.parent().unwrap())
                .output()
                .unwrap();
            assert!(
                done.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&done.stderr)
            );
        };
        git(&["clone", "--quiet", far.to_str().unwrap(), "copy"]);
        fs::write(copy.join(file), "from Kim\n").unwrap();
        git(&["-C", "copy", "add", "--all"]);
        git(&[
            "-C",
            "copy",
            "commit",
            "--quiet",
            "-m",
            &format!("Kim's {file}"),
        ]);
        git(&["-C", "copy", "push", "--quiet", "origin", "HEAD"]);
    }

    /// Does one of the three and says how it ended.
    fn sync(&self, request: Value) -> Value {
        let mut request = request;
        request["id"] = json!("site");
        self.good(request);
        wait_for("the commits", || self.site()["sync"]["busy"] == "");
        self.site()["sync"].clone()
    }

    fn compare(&self) -> Value {
        let sync = self.sync(json!({ "do": "compare" }));
        assert_eq!(sync["failed"], Value::Null);
        sync["ready"].clone()
    }

    fn save_all(&self, text: &str) {
        self.git(&["add", "--all"]);
        self.git(&["commit", "--quiet", "-m", text]);
    }
}

fn texts(commits: &Value) -> Vec<&str> {
    commits
        .as_array()
        .unwrap()
        .iter()
        .map(|one| one["text"].as_str().unwrap())
        .collect()
}

#[test]
fn commits_are_seen_first_and_then_sent() {
    let server = with_versions(&[("a", "1\n")]);
    server.far();
    assert!(
        server
            .bad(json!({ "do": "compare", "id": "site" }))
            .contains("where the commits go")
    );
    server.good(json!({ "do": "remote", "id": "site", "address": ADDRESS }));
    assert_eq!(server.site()["remote"], ADDRESS);

    let ready = server.compare();
    assert_eq!(
        (&ready["branch"], &ready["is_new"], &ready["address"]),
        (&json!("main"), &json!(true), &json!(ADDRESS))
    );
    assert_eq!(texts(&ready["send"]), ["first"]);
    assert_eq!(ready["files"], json!(["a"]));
    assert_eq!(ready["head"], server.git(&["rev-parse", "HEAD"]));
    let send = |ready: &Value, to: &str| json!({ "do": "send", "id": "site", "head": ready["head"], "to": to });
    assert!(
        server
            .bad(json!({ "do": "send", "id": "site", "head": "abc" }))
            .contains("Look first")
    );
    assert!(server.bad(send(&ready, "-f")).contains("name"));
    // What Claude adds after the person has looked does not go along
    server.write("later", "x\n");
    server.save_all("later");
    let sent = server.sync(send(&ready, ""));
    assert_eq!(
        (&sent["done"], &sent["failed"]),
        (&json!("sent"), &Value::Null)
    );
    assert_eq!(server.far_git(&["log", "--format=%s", "main"]), "first");
    assert!(
        server.bad(send(&ready, "")).contains("Look first"),
        "one look is for one time"
    );
    assert_eq!(server.git(&["rev-parse", "origin/main"]), ready["head"]);

    server.write(".github/workflows/x.yml", "on: push\n");
    server.save_all("robots");
    let ready = server.compare();
    assert_eq!(
        (&ready["is_new"], &ready["workflows"]),
        (&json!(false), &json!(true))
    );
    assert_eq!(texts(&ready["send"]), ["robots", "later"]);
    server.sync(send(&ready, "try/robots"));
    assert_eq!(
        server.far_git(&["log", "--format=%s", "try/robots"]),
        "robots\nlater\nfirst"
    );
    assert_eq!(server.far_git(&["log", "--format=%s", "main"]), "first");
}

#[test]
fn new_commits_come_in_when_nothing_has_to_be_merged() {
    let server = with_versions(&[("a", "1\n")]);
    server.far();
    server.good(json!({ "do": "remote", "id": "site", "address": ADDRESS }));
    let ready = server.compare();
    server.sync(json!({ "do": "send", "head": ready["head"] }));
    server.somebody("kim");
    let ready = server.compare();
    assert_eq!(
        (texts(&ready["get"]), texts(&ready["send"])),
        (vec!["Kim's kim"], vec![])
    );
    assert!(
        server
            .bad(json!({ "do": "send", "id": "site", "head": ready["head"] }))
            .contains("new commits")
    );
    assert_eq!(server.sync(json!({ "do": "fetch" }))["done"], "new");
    assert_eq!(server.text("kim"), "from Kim\n");
    assert_eq!(server.sync(json!({ "do": "fetch" }))["done"], "same");

    // Both sides went on, and that is for Claude to put together
    server.somebody("kim2");
    server.write("mine", "x\n");
    server.save_all("mine");
    let ready = server.compare();
    assert_eq!(
        (texts(&ready["get"]), texts(&ready["send"])),
        (vec!["Kim's kim2"], vec!["mine"])
    );
    assert_eq!(server.sync(json!({ "do": "fetch" }))["done"], "both");
    assert!(!server.folder().join("kim2").exists());
    server.git(&["merge", "--quiet", "--no-edit", "origin/main"]);
    let ready = server.compare();
    assert_eq!(ready["get"], json!([]));
    server.sync(json!({ "do": "send", "head": ready["head"] }));
    assert_eq!(server.far_git(&["rev-parse", "main"]), ready["head"]);
}

#[test]
fn what_goes_wrong_is_said() {
    let server = with_versions(&[("a", "1\n")]);
    server.far();
    server.good(json!({ "do": "remote", "id": "site", "address": "https://git.example/no/where" }));
    let sync = server.sync(json!({ "do": "compare" }));
    assert!(
        sync["failed"]
            .as_str()
            .unwrap()
            .contains("no such repository"),
        "{sync}"
    );
    assert_eq!(sync["ready"], Value::Null);
    assert!(
        server
            .bad(json!({ "do": "remote", "id": "site", "address": "ext::sh" }))
            .contains("not the address")
    );
    // Another address makes what was seen worthless
    server.good(json!({ "do": "remote", "id": "site", "address": ADDRESS }));
    let ready = server.compare();
    server.good(json!({ "do": "remote", "id": "site", "address": "https://git.example/no/where" }));
    assert!(
        server
            .bad(json!({ "do": "send", "id": "site", "head": ready["head"] }))
            .contains("Look first")
    );
    server.good(json!({ "do": "remote", "id": "site", "address": ADDRESS }));
    server.git(&["checkout", "--quiet", "--detach"]);
    let sync = server.sync(json!({ "do": "compare" }));
    assert!(
        sync["failed"].as_str().unwrap().contains("on no branch"),
        "{sync}"
    );
}

#[test]
fn agents_send_nothing() {
    let server = with_versions(&[("a", "1\n")]);
    server.git(&[
        "config",
        "remote.origin.url",
        "https://name:key@git.example/x",
    ]);
    assert_eq!(
        server.good(json!({ "get": "remote", "id": "site" }))["origin"],
        ""
    );
    server.git(&["config", "remote.origin.url", ADDRESS]);
    assert_eq!(
        server.good(json!({ "get": "remote", "id": "site" }))["origin"],
        ADDRESS
    );
    let agent = Caller {
        by: By {
            kind: Kind::Agent,
            name: "x".into(),
        },
        ..Caller::person("alex")
    };
    for request in [
        json!({ "get": "remote" }),
        json!({ "do": "remote", "address": ADDRESS }),
        json!({ "do": "compare" }),
        json!({ "do": "send", "head": "x" }),
        json!({ "do": "fetch" }),
        json!({ "do": "new", "name": "x" }),
    ] {
        let mut request = request;
        request["id"] = json!("site");
        let refused = Api(server.boxes.clone())
            .answer(&agent, request.clone())
            .unwrap_err();
        assert_eq!(refused.code.as_deref(), Some("only_people"), "{request}");
    }
}

#[test]
fn a_new_project_is_empty_or_a_copy() {
    let server = Server::start();
    server.far();
    let space = server.tools.join("space");
    fs::create_dir(&space).unwrap();
    server.good(json!({ "do": "check" }));
    let new = |name: &str, address: &str| json!({ "do": "new", "name": name, "address": address });
    assert_eq!(server.good(new("Fresh", ""))["id"], "fresh");
    assert!(space.join("Fresh/.git").is_dir());
    assert!(server.bad(new("Fresh", "")).contains("already"));

    // A wrong name is heard of before anything is copied
    assert!(server.bad(new("Fresh", ADDRESS)).contains("already"));
    assert_eq!(server.all()["server"]["work"]["kind"], "");
    assert_eq!(server.all()["server"]["failed"], Value::Null);

    // Nothing is left of a copy that did not work
    server.good(new("Lost", "https://git.example/no/where"));
    wait_for("the end", || server.all()["server"]["work"]["kind"] == "");
    let failed = server.all()["server"]["failed"].clone();
    assert_eq!(failed["kind"], "copy");
    assert!(
        failed["text"]
            .as_str()
            .unwrap()
            .contains("no such repository"),
        "{failed}"
    );
    assert!(!space.join("Lost").exists());

    server.somebody("kim");
    server.good(new("Copy", ADDRESS));
    wait_for("the end", || server.all()["server"]["work"]["kind"] == "");
    assert_eq!(server.all()["server"]["failed"], Value::Null);
    assert_eq!(
        fs::read_to_string(space.join("Copy/kim")).unwrap(),
        "from Kim\n"
    );
    let all = server.all();
    let copy = all["projects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|one| one["id"] == "copy")
        .unwrap();
    assert_eq!(copy["remote"], ADDRESS);
    server.good(json!({ "do": "off", "id": "copy" }));
    assert!(!server.files.git("copy").exists());
    assert!(space.join("Copy/kim").exists(), "the folder stays");
}

#[test]
fn half_a_copy_does_not_stay() {
    let server = Server::start();
    server.far();
    let space = server.tools.join("space");
    fs::create_dir(&space).unwrap();
    server.good(json!({ "do": "check" }));
    // It arrives, but no disk can hold a file with such a name
    let blob = server.far_git(&["hash-object", "-w", "/dev/null"]);
    let entry = format!("100644,{blob},{}", "x".repeat(300));
    server.far_git(&["update-index", "--add", "--cacheinfo", &entry]);
    let tree = server.far_git(&["write-tree"]);
    let who = ["-c", "user.name=Kim", "-c", "user.email=kim@example.com"];
    let commit = server.far_git(&[&who[..], &["commit-tree", &tree, "-m", "long"]].concat());
    server.far_git(&["update-ref", "refs/heads/main", &commit]);

    server.good(json!({ "do": "new", "name": "Copy", "address": ADDRESS }));
    wait_for("the end", || server.all()["server"]["work"]["kind"] == "");
    assert_eq!(server.all()["server"]["failed"]["kind"], "copy");
    assert_eq!(server.all()["projects"].as_array().unwrap().len(), 1);
    assert!(!space.join("Copy").exists());
}

#[test]
fn commits_that_could_not_be_taken_in_can_be_got_again() {
    let server = with_versions(&[("a", "1\n")]);
    server.far();
    server.good(json!({ "do": "remote", "id": "site", "address": ADDRESS }));
    let ready = server.compare();
    server.sync(json!({ "do": "send", "head": ready["head"] }));
    server.somebody("kim");
    server.compare();
    // A name in the way of the one that git needs
    server.git(&["update-ref", "-d", "refs/remotes/origin/main"]);
    server.git(&["update-ref", "refs/remotes/origin/main/x", "HEAD"]);
    let sync = server.sync(json!({ "do": "fetch" }));
    assert!(sync["failed"].as_str().unwrap().contains("git"), "{sync}");
    server.git(&["update-ref", "-d", "refs/remotes/origin/main/x"]);
    assert_eq!(server.sync(json!({ "do": "fetch" }))["done"], "new");
    assert_eq!(server.text("kim"), "from Kim\n");
}

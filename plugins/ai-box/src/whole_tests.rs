//! The whole program with a stand-in for ai-box and for Claude, see stand-in.sh.

mod desk;
mod github;
mod past;
mod planning;
mod tools;

use std::{
    fs,
    path::PathBuf,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use plugin_kit::{By, Caller, Kind, Program, Refusal};
use serde_json::{Value, json};

use crate::{
    api::{Api, ForAgents},
    boxes::Boxes,
    files::Files,
    outside::Outside,
    testing::{path_with, script, temp_dir},
};

struct Server {
    /// Where the stand-in keeps its things.
    tools: PathBuf,
    files: Files,
    boxes: Arc<Boxes>,
}

impl Server {
    /// Everything is ready, and the project `site` is on the list.
    fn start() -> Self {
        let server = Self::empty();
        for file in ["built", "token"] {
            fs::write(server.tools.join(file), "").unwrap();
        }
        server.good(json!({ "do": "check" }));
        fs::create_dir(server.files.home.join("site")).unwrap();
        assert_eq!(
            server.good(json!({ "do": "add", "path": "site" }))["id"],
            "site"
        );
        server
    }

    fn empty() -> Self {
        let (tools, home) = (temp_dir(), temp_dir());
        script(&tools.join("ai-box"), include_str!("stand-in.sh"));
        let files = Files {
            state: home.join(".local/state/mainlib/ai-box"),
            home,
        };
        let boxes = Self::open(&tools, &files);
        Self {
            tools,
            files,
            boxes,
        }
    }

    fn open(tools: &std::path::Path, files: &Files) -> Arc<Boxes> {
        let path = path_with(tools);
        Boxes::open(files.clone(), Outside::new(path, None))
    }

    fn ask(&self, request: Value) -> Result<Value, Refusal> {
        Api(self.boxes.clone()).answer(&Caller::person("alex"), request)
    }

    fn good(&self, request: Value) -> Value {
        self.ask(request.clone())
            .unwrap_or_else(|refusal| panic!("{request}: {refusal:?}"))
    }

    fn bad(&self, request: Value) -> String {
        self.ask(request.clone())
            .expect_err(&request.to_string())
            .error
    }

    fn agent(&self, command: &str) -> Result<Value, Refusal> {
        let by = By {
            kind: Kind::Person,
            name: "helper".into(),
        };
        let caller = Caller {
            by,
            ..Caller::person("alex")
        };
        let request = json!({ "do": "command", "text": command });
        ForAgents(self.boxes.clone()).answer(&caller, request)
    }

    fn has(&self, file: &str) -> bool {
        self.tools.join(file).exists()
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.tools.join(file)).unwrap_or_default()
    }

    fn all(&self) -> Value {
        self.good(json!({ "get": "all" }))
    }

    fn site(&self) -> Value {
        self.all()["projects"][0].clone()
    }

    fn chat(&self) -> Vec<Value> {
        let chat = self.good(json!({ "get": "chat", "id": "site" }));
        chat["entries"].as_array().unwrap().clone()
    }

    fn say(&self, text: &str) {
        self.good(json!({ "do": "say", "id": "site", "text": text }));
    }

    /// Waits until the project is in this state.
    fn until(&self, state: &str) {
        wait_for(state, || self.site()["state"] == state);
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.ask(json!({ "do": "end", "id": "site" }));
        let _ = self.ask(json!({ "do": "close-shell", "id": "site" }));
    }
}

fn wait_for(what: &str, is_so: impl Fn() -> bool) {
    let start = Instant::now();
    while !is_so() {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "waited for: {what}"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_chat_from_its_start_to_its_end() {
    let server = Server::start();
    assert_eq!(server.site()["state"], "quiet");
    assert!(
        server
            .bad(json!({ "do": "say", "id": "site", "text": "x" }))
            .contains("No chat is running")
    );
    server.good(json!({ "do": "start", "id": "site", "text": "hello" }));
    server.until("open");
    let chat = server.chat();
    assert_eq!(chat[0], json!({ "kind": "you", "text": "hello" }));
    assert_eq!(chat[1], json!({ "kind": "claude", "text": "Hello" }));
    assert_eq!(
        chat[2],
        json!({ "kind": "tool", "tool": "t1", "text": "Running ls", "then": "Ran ls",
            "done": true, "failed": false, "out": "a file" })
    );
    assert_eq!(chat.len(), 3);
    let call = server.read("calls");
    let call = call.lines().find(|line| line.contains(" -p ")).unwrap();
    assert!(
        call.starts_with(server.files.home.join("site").to_str().unwrap()),
        "{call}"
    );

    // What runs is not replaced by a slip
    let again = server
        .ask(json!({ "do": "start", "id": "site" }))
        .unwrap_err();
    assert_eq!(again.code.as_deref(), Some("running"));
    for action in ["off", "forget"] {
        assert!(
            server
                .bad(json!({ "do": action, "id": "site" }))
                .contains("still running")
        );
    }
    assert!(
        server
            .bad(json!({ "do": "uninstall" }))
            .contains("still open")
    );

    server.good(json!({ "do": "end", "id": "site" }));
    server.until("quiet");
    assert_eq!(server.chat().len(), 3, "an end is no trouble");

    // Going on keeps what was said, and names the conversation
    assert_eq!(server.site()["goes_on"], true);
    server.good(json!({ "do": "goon", "id": "site" }));
    assert_eq!(server.chat().len(), 3);
    // A new chat in its place starts from nothing
    server.good(json!({ "do": "start", "id": "site", "over": true }));
    assert!(server.chat().is_empty());
    assert_eq!(server.site()["goes_on"], false);
}

#[test]
fn the_conversation_that_goes_on_is_named() {
    let server = Server::start();
    script(
        &server.tools.join("ai-box"),
        &include_str!("stand-in.sh").replace("| cut -c1-200", ""),
    );
    server.good(json!({ "do": "start", "id": "site", "text": "hello" }));
    server.until("open");
    server.good(json!({ "do": "end", "id": "site" }));
    server.until("quiet");
    assert!(!server.read("calls").contains("--resume"));
    server.good(json!({ "do": "goon", "id": "site" }));
    let named = "--resume 11111111-2222-3333-4444-555555555555";
    wait_for("the start", || server.read("calls").contains(named));
}

#[test]
fn only_a_person_opens_the_site_that_claude_asks_for() {
    let server = Server::start();
    server.good(json!({ "do": "start", "id": "site", "text": "site:PyPI.org" }));
    server.until("asks");
    let ask = server.chat()[1].clone();
    assert_eq!(
        ask,
        json!({ "kind": "ask", "site": "pypi.org", "why": "to download it", "answer": null, "over": false })
    );
    let answer = |choice: &str| json!({ "do": "answer", "id": "site", "n": 1, "choice": choice });
    let by = By {
        kind: Kind::Agent,
        name: "x".into(),
    };
    let agent = Caller {
        by,
        ..Caller::person("alex")
    };
    let refused = Api(server.boxes.clone())
        .answer(&agent, answer("once"))
        .unwrap_err();
    assert_eq!(refused.code.as_deref(), Some("only_people"));
    assert!(!server.has("once"));

    server.good(answer("once"));
    assert_eq!(server.read("once"), "pypi.org\n");
    server.until("open");
    assert_eq!(server.chat()[1]["answer"], "once");
    assert_eq!(
        server.chat()[2]["text"],
        "It is open: The user opened pypi.org. Try again."
    );
    assert_eq!(server.bad(answer("always")), "This question is over.");

    server.say("site:a.example");
    server.until("asks");
    server.good(json!({ "do": "answer", "id": "site", "n": 4, "choice": "no" }));
    server.until("open");
    let last = server.chat().pop().unwrap();
    assert!(
        last["text"].as_str().unwrap().contains("The user said no."),
        "{last}"
    );
    server.say("site:b.example");
    server.until("asks");
    server.good(json!({ "do": "answer", "id": "site", "n": 7, "choice": "always" }));
    assert_eq!(server.read("sites"), "b.example\n");
    assert_eq!(server.read("once"), "pypi.org\n");
}

#[test]
fn a_question_for_the_home_network_never_reaches_the_person() {
    let server = Server::start();
    server.good(json!({ "do": "start", "id": "site" }));
    for (n, site) in ["192.168.1.1", "*", "*.com"].iter().enumerate() {
        server.say(&format!("site:{site}"));
        server.until("open");
        let chat = server.chat();
        assert_eq!(chat.len(), 2 * (n + 1));
        assert!(chat.iter().all(|entry| entry["kind"] != "ask"), "{chat:?}");
    }
}

#[test]
fn a_site_that_cannot_be_opened_keeps_its_question() {
    let server = Server::start();
    server.good(json!({ "do": "start", "id": "site", "text": "site:refuse.example" }));
    server.until("asks");
    let answer = json!({ "do": "answer", "id": "site", "n": 1, "choice": "always" });
    assert!(server.bad(answer).contains("Not a site's name"));
    assert_eq!(server.site()["state"], "asks");
    // An answer that never came ends with the chat
    server.good(json!({ "do": "end", "id": "site" }));
    server.until("quiet");
    assert_eq!(server.chat()[1]["over"], true);
}

#[test]
fn claude_can_be_stopped_and_goes_on() {
    let server = Server::start();
    server.good(json!({ "do": "start", "id": "site", "text": "slow" }));
    server.until("working");
    server.good(json!({ "do": "stop", "id": "site" }));
    server.until("open");
    assert!(server.chat().iter().all(|entry| entry["kind"] != "trouble"));
    server.say("wrong");
    server.until("open");
    assert_eq!(
        server.chat().pop().unwrap(),
        json!({ "kind": "trouble", "text": "it broke" })
    );
}

#[test]
fn a_box_that_closes_by_itself_says_why() {
    let server = Server::start();
    for (text, why) in [
        ("secret", "pick Go on"),
        ("crash", "The box closed. The network guard is off."),
    ] {
        server.good(json!({ "do": "start", "id": "site", "text": text }));
        server.until("quiet");
        let last = server.chat().pop().unwrap();
        assert_eq!(last["kind"], "trouble");
        assert!(last["text"].as_str().unwrap().contains(why), "{last}");
    }
}

#[test]
fn a_chat_that_does_not_end_is_ended() {
    let server = Server::start();
    server.good(json!({ "do": "start", "id": "site", "text": "stay" }));
    server.until("working");
    server.good(json!({ "do": "end", "id": "site" }));
    assert_eq!(server.site()["state"], "ending");
    server.until("quiet");
    assert!(server.read("calls").contains("stopped\n"));
    assert_eq!(server.chat().len(), 1, "an end is no trouble");
}

#[test]
fn a_new_chat_never_takes_the_place_of_one_that_is_still_closing() {
    let server = Server::start();
    server.good(json!({ "do": "start", "id": "site", "text": "stay" }));
    server.until("working");
    let error = server.bad(json!({ "do": "start", "id": "site", "over": true }));
    assert_eq!(error, "The old chat is still closing.");
    server.until("quiet");
    server.good(json!({ "do": "start", "id": "site", "text": "hello" }));
    server.until("open");
}

#[test]
fn a_message_that_waited_is_a_turn_of_its_own() {
    let server = Server::start();
    server.good(json!({ "do": "start", "id": "site", "text": "twice" }));
    wait_for("the second turn", || server.chat().len() == 3);
    let texts: Vec<_> = server
        .chat()
        .iter()
        .map(|entry| entry["text"].clone())
        .collect();
    assert_eq!(texts, ["twice", "One", "Two"]);
    assert_eq!(server.site()["state"], "working");
}

#[test]
fn a_box_that_does_not_read_holds_up_nobody() {
    let server = Server::start();
    server.good(json!({ "do": "start", "id": "site", "text": "stay" }));
    server.until("working");
    let start = Instant::now();
    for _ in 0..2 {
        server.good(json!({ "do": "say", "id": "site", "text": "a".repeat(150_000) }));
    }
    server.good(json!({ "do": "stop", "id": "site" }));
    assert!(start.elapsed() < Duration::from_secs(3));
}

#[test]
fn after_a_restart_the_last_chat_is_there() {
    let server = Server::start();
    server.good(json!({ "do": "start", "id": "site", "text": "site:a.example" }));
    server.until("asks");
    let later = Server {
        tools: server.tools.clone(),
        files: server.files.clone(),
        boxes: Server::open(&server.tools, &server.files),
    };
    assert_eq!(later.site()["state"], "quiet");
    assert_eq!(later.site()["goes_on"], true);
    assert_eq!(later.chat()[1]["over"], true);
}

#[test]
fn folders_are_added_once_and_only_good_ones() {
    let server = Server::empty();
    fs::write(server.tools.join("sites"), "a.example\n").unwrap();
    let home = &server.files.home;
    for folder in [".ssh", "one", "two/one", "odd"] {
        fs::create_dir_all(home.join(folder)).unwrap();
    }
    fs::write(home.join("odd/refused"), "").unwrap();
    let add = |path: &str| json!({ "do": "add", "path": path });
    assert_eq!(server.good(add("one"))["id"], "one");
    assert_eq!(
        server.good(add(home.join("two/one").to_str().unwrap()))["id"],
        "one-2"
    );
    assert_eq!(
        server.read("sites"),
        "a.example\n",
        "what was open stays open"
    );
    assert!(server.read("calls").contains("program sites"));
    for (path, why) in [
        ("one", "on the list already"),
        ("", "whole home folder"),
        (".ssh", "holds keys"),
        ("nope", "no such folder"),
        ("odd", "a comma, a quote"),
    ] {
        assert!(server.bad(add(path)).contains(why), "{path}");
    }
    server.good(json!({ "do": "off", "id": "one" }));
    assert!(server.has("forgotten"));
    assert_eq!(server.read("sites"), "", "its sites are closed again");
    fs::remove_dir(home.join("two/one")).unwrap();
    let left = Server::open(&server.tools, &server.files).all();
    assert_eq!(left["projects"].as_array().unwrap().len(), 1);
    assert_eq!(left["projects"][0]["id"], "one-2");
    let list = server.good(json!({ "get": "folders", "path": "" }));
    assert_eq!(list["folders"][1]["name"], "odd");
    // A folder that is gone does not keep its project on the list
    server.good(json!({ "do": "off", "id": "one-2" }));
    assert_eq!(server.all()["projects"], json!([]));
}

#[test]
fn a_folder_outside_the_space_is_copied_in_first() {
    let server = Server::start();
    assert_eq!(
        server.site()["outside"],
        false,
        "nobody knows of a space yet"
    );
    let space = server.tools.join("space");
    fs::create_dir(&space).unwrap();
    server.good(json!({ "do": "check" }));
    assert_eq!(server.site()["outside"], true);

    // A new folder: it is on the list once it is copied
    let home = &server.files.home;
    fs::create_dir(home.join("shop")).unwrap();
    fs::write(home.join("shop/code"), "x").unwrap();
    fs::write(server.tools.join("slow"), "").unwrap();
    let added = server.good(json!({ "do": "add", "path": "shop" }));
    assert_eq!(added, json!({ "copying": true }));
    let work = server.all()["server"]["work"].clone();
    assert_eq!(
        (&work["kind"], &work["name"]),
        (&json!("move"), &json!("shop"))
    );
    let busy = server.bad(json!({ "do": "move", "id": "site" }));
    assert!(busy.contains("busy"), "{busy}");
    fs::write(server.tools.join("go"), "").unwrap();
    wait_for("the copy", || server.all()["server"]["work"]["kind"] == "");
    let shop = server.all()["projects"][1].clone();
    assert_eq!(shop["path"], json!(space.join("shop")));
    assert_eq!(shop["outside"], false);
    assert_eq!(fs::read_to_string(space.join("shop/code")).unwrap(), "x");
    assert!(home.join("shop/code").exists());

    // The same folder again gets a name of its own. If it can't go on the list, we hear where it is
    server.good(json!({ "do": "add", "path": "shop" }));
    wait_for("the second copy", || {
        server.all()["projects"][2]["path"] == json!(space.join("shop-2"))
    });
    wait_for("the end of it", || {
        server.all()["server"]["work"]["kind"] == ""
    });
    fs::create_dir(home.join("odd")).unwrap();
    fs::write(home.join("odd/refused"), "").unwrap();
    server.good(json!({ "do": "add", "path": "odd" }));
    wait_for("the refusal", || {
        let failed = server.all()["server"]["failed"].clone();
        let place = space.join("odd").display().to_string();
        failed["kind"] == "move" && failed["text"].as_str().unwrap().contains(&place)
    });

    // One from before there was a space keeps its place on the list, and its chat
    server.good(json!({ "do": "move", "id": "site" }));
    wait_for("the move", || server.site()["outside"] == false);
    assert_eq!(server.site()["path"], json!(space.join("site")));
    wait_for("the end of it", || {
        server.all()["server"]["work"]["kind"] == ""
    });
    let again = server.bad(json!({ "do": "move", "id": "site" }));
    assert!(again.contains("already"), "{again}");
    let saved = Server::open(&server.tools, &server.files).all();
    assert_eq!(saved["projects"][0]["path"], json!(space.join("site")));
}

#[test]
fn a_project_outside_the_space_can_go_without_moving() {
    let server = Server::start();
    let before = server.boxes.events.wait(0, Duration::ZERO)[0].seq;
    fs::create_dir(server.tools.join("space")).unwrap();
    server.good(json!({ "do": "check" }));
    let news = server.boxes.events.wait(before, Duration::from_secs(1));
    let told = news.iter().find(|event| event.kind == "project");
    assert_eq!(told.unwrap().data["outside"], true, "the page hears of it");

    let twice = server.bad(json!({ "do": "add", "path": "site" }));
    assert!(twice.contains("on the list already"), "{twice}");
    server.good(json!({ "do": "forget", "id": "site" }));
    assert!(server.tools.join("forgotten").exists());
    server.good(json!({ "do": "off", "id": "site" }));
    assert_eq!(server.all()["projects"], json!([]));
    assert!(server.files.home.join("site").is_dir());
}

#[test]
fn projects_made_elsewhere_come_on_the_list_by_themselves() {
    let server = Server::start();
    let space = server.tools.join("space");
    let paths = || -> Vec<Value> {
        let all = server.boxes.all();
        let projects = all["projects"].as_array().unwrap().iter();
        projects.map(|project| project["path"].clone()).collect()
    };
    let site = json!(server.files.home.join("site"));
    for name in ["photos", ".half", "odd"] {
        fs::create_dir_all(space.join(name)).unwrap();
    }
    fs::write(space.join("notes.txt"), "").unwrap();
    fs::write(space.join("odd/refused"), "").unwrap();
    std::os::unix::fs::symlink(&server.files.home, space.join("link")).unwrap();
    let photos = json!(space.join("photos"));
    server.good(json!({ "do": "check" }));
    assert_eq!(
        paths(),
        [site.clone(), photos.clone()],
        "no link, hidden or odd one"
    );

    // One that a person takes off stays off, also after a restart
    server.good(json!({ "do": "off", "id": "photos" }));
    server.good(json!({ "do": "check" }));
    assert_eq!(paths(), std::slice::from_ref(&site));
    let again = Server::open(&server.tools, &server.files);
    again.check();
    again.find_new();
    assert_eq!(again.all()["projects"].as_array().unwrap().len(), 1);

    // It comes back when it is added by hand, or when it is a new one with that name
    server.good(json!({ "do": "add", "path": space.join("photos") }));
    assert_eq!(paths(), [site.clone(), photos.clone()]);
    server.good(json!({ "do": "off", "id": "photos" }));
    fs::remove_dir(space.join("photos")).unwrap();
    let made = server.good(json!({ "do": "new", "name": "other" }));
    fs::create_dir(space.join("photos")).unwrap();
    // Opening the page is enough
    server.all();
    wait_for("the new one", || {
        paths() == [site.clone(), json!(space.join("other")), photos.clone()]
    });
    assert_eq!(made["id"], "other");
}

#[test]
fn a_name_can_be_used_again_after_its_folder_is_gone() {
    let server = Server::start();
    let space = server.tools.join("space");
    fs::create_dir(&space).unwrap();
    server.good(json!({ "do": "check" }));
    let ids = || -> Vec<String> {
        server.boxes.find_new();
        let all = server.boxes.all();
        let projects = all["projects"].as_array().unwrap().iter();
        projects.map(|p| p["id"].as_str().unwrap().into()).collect()
    };
    let before = ids();
    for made_here in [false, true] {
        match made_here {
            true => drop(server.good(json!({ "do": "new", "name": "blog" }))),
            false => fs::create_dir(space.join("blog")).unwrap(),
        }
        assert!(ids().contains(&"blog".into()));
        server.good(json!({ "do": "off", "id": "blog" }));
        assert_eq!(ids(), before);
        fs::remove_dir_all(space.join("blog")).unwrap();
        assert_eq!(ids(), before);
        // Another project with that name, made elsewhere
        fs::create_dir(space.join("blog")).unwrap();
        assert!(ids().contains(&"blog".into()), "{made_here}");
        server.good(json!({ "do": "off", "id": "blog" }));
        fs::remove_dir_all(space.join("blog")).unwrap();
        ids();
    }
    // Without its disk, what was taken off is not forgotten
    fs::create_dir(space.join("blog")).unwrap();
    ids();
    server.good(json!({ "do": "off", "id": "blog" }));
    fs::rename(&space, server.tools.join("away")).unwrap();
    ids();
    fs::rename(server.tools.join("away"), &space).unwrap();
    assert_eq!(ids(), before);
}

#[test]
fn a_folder_that_is_still_being_made_waits() {
    let server = Server::start();
    fs::create_dir(server.tools.join("space")).unwrap();
    server.good(json!({ "do": "check" }));
    let path = server.boxes.new_folder("blog").unwrap();
    server.boxes.find_new();
    assert_eq!(server.boxes.all()["projects"].as_array().unwrap().len(), 1);
    fs::create_dir(server.tools.join("space/shop")).unwrap();
    server.boxes.begin_work("move").unwrap();
    server.boxes.find_new();
    assert_eq!(server.boxes.all()["projects"].as_array().unwrap().len(), 1);
    server.boxes.end_work(Ok(()));
    server.boxes.find_new();
    let all = server.boxes.all();
    assert_eq!(all["projects"].as_array().unwrap().len(), 2);
    assert_eq!(all["projects"][1]["id"], "shop");
    assert!(path.is_dir());
}

#[test]
fn a_new_project_is_empty_and_on_the_list() {
    let server = Server::start();
    fs::create_dir(server.tools.join("space")).unwrap();
    server.good(json!({ "do": "check" }));
    let made = server.good(json!({ "do": "new", "name": " blog " }));
    assert_eq!(made["id"], "blog");
    let path = server.tools.join("space/blog");
    assert!(path.is_dir());
    assert_eq!(server.all()["projects"][1]["path"], json!(path));
    assert!(
        server
            .bad(json!({ "do": "new", "name": "blog" }))
            .contains("already")
    );
    for name in ["", "  ", "-x"] {
        assert!(
            server
                .bad(json!({ "do": "new", "name": name }))
                .contains("a name")
        );
    }
    let by = By {
        kind: Kind::Agent,
        name: "helper".into(),
    };
    let caller = Caller {
        by,
        ..Caller::person("alex")
    };
    for request in [
        json!({ "do": "new", "name": "x" }),
        json!({ "do": "move", "id": "blog" }),
    ] {
        let refused = Api(server.boxes.clone())
            .answer(&caller, request)
            .unwrap_err();
        assert_eq!(refused.code.as_deref(), Some("only_people"));
    }
}

#[test]
fn what_claude_can_see_and_reach() {
    let server = Server::start();
    let change = |open: Value, close: Value| {
        server.good(json!({ "do": "sites", "id": "site", "open": open, "close": close }))
    };
    let reach = change(json!(["python", "a.example"]), json!([]));
    assert_eq!(reach["reach"]["others"], json!(["a.example"]));
    change(json!(["*"]), json!(["a.example"]));
    assert_eq!(
        server.read("sites"),
        "*\nfiles.pythonhosted.org\npypi.org\n"
    );
    let look = server.good(json!({ "get": "look", "id": "site" }));
    assert_eq!(look["reach"]["every"], true);
    assert_eq!(
        (&look["files"], &look["hidden"]),
        (&json!(3), &json!([".env"]))
    );
    assert_eq!(look["elsewhere"], false);
    fs::write(server.tools.join("open"), "").unwrap();
    assert_eq!(
        server.good(json!({ "get": "look", "id": "site" }))["elsewhere"],
        true
    );
    assert!(
        server
            .bad(json!({ "do": "forget", "id": "site" }))
            .contains("still running")
    );
    fs::remove_file(server.tools.join("open")).unwrap();

    fs::write(server.tools.join("git"), ".git/hooks/x\n").unwrap();
    server.good(json!({ "get": "look", "id": "site" }));
    assert_eq!(server.site()["git"], json!([".git/hooks/x"]));
    server.good(json!({ "do": "seen", "id": "site" }));
    assert_eq!(server.site()["git"], json!([]));
    assert!(!server.has("git"));
}

#[test]
fn git_settings_that_changed_in_a_chat_are_shown_after_it() {
    let server = Server::start();
    server.good(json!({ "do": "start", "id": "site", "text": "hello" }));
    server.until("open");
    fs::write(server.tools.join("git"), ".git/config\n").unwrap();
    server.good(json!({ "do": "end", "id": "site" }));
    wait_for("git", || server.site()["git"] == json!([".git/config"]));
}

#[test]
fn deleting_the_chats_clears_the_page_too() {
    let server = Server::start();
    server.good(json!({ "do": "start", "id": "site", "text": "hello" }));
    server.until("open");
    server.good(json!({ "do": "end", "id": "site" }));
    server.until("quiet");
    server.good(json!({ "do": "forget", "id": "site" }));
    assert!(server.has("forgotten") && server.chat().is_empty());
    assert_eq!(server.site()["goes_on"], false);
}

#[test]
fn a_password_in_git_stops_the_start() {
    let server = Server::start();
    fs::write(server.files.home.join("site/password"), "").unwrap();
    let refused = server
        .ask(json!({ "do": "start", "id": "site" }))
        .unwrap_err();
    assert_eq!(refused.code.as_deref(), Some("password"));
    assert_eq!(server.site()["state"], "quiet");
}

#[test]
fn building_and_signing_in() {
    let server = Server::empty();
    server.good(json!({ "do": "check" }));
    let work = || server.all()["server"].clone();
    assert_eq!(
        (&work()["ability"]["built"], &work()["installed"]),
        (&json!(false), &json!(true))
    );
    assert!(server.bad(json!({ "do": "login" })).contains("not built"));
    fs::write(server.tools.join("no-internet"), "").unwrap();
    server.good(json!({ "do": "build" }));
    wait_for("the second step", || work()["work"]["step"] == 2);
    assert!(server.bad(json!({ "do": "build" })).contains("busy"));
    fs::write(server.tools.join("go"), "").unwrap();
    wait_for("the failure", || work()["failed"]["kind"] == "build");
    let why = work()["failed"]["text"].as_str().unwrap().to_string();
    assert!(why.contains("could not resolve"), "{why}");
    assert_eq!(why.lines().count(), 12, "only the end is kept: {why}");
    fs::remove_file(server.tools.join("no-internet")).unwrap();
    server.good(json!({ "do": "build" }));
    wait_for("the box", || work()["ability"]["built"] == true);
    assert_eq!(
        (&work()["failed"], &work()["work"]["kind"]),
        (&Value::Null, &json!(""))
    );

    assert!(
        server
            .bad(json!({ "do": "code", "code": "good#code" }))
            .contains("Nobody waits")
    );
    let link = || work()["work"]["link"] == "https://claude.ai/oauth/authorize?a=b";
    server.good(json!({ "do": "login" }));
    wait_for("the address", link);
    assert!(
        server
            .bad(json!({ "do": "code", "code": "a b" }))
            .contains("not the code")
    );
    server.good(json!({ "do": "code", "code": "wrong#code" }));
    wait_for("the refusal", || work()["failed"]["kind"] == "login");
    server.good(json!({ "do": "login" }));
    wait_for("the address", link);
    server.good(json!({ "do": "cancel-login" }));
    wait_for("the end", || work()["work"]["kind"] == "");
    assert_eq!(work()["failed"], Value::Null, "giving up is no trouble");
    server.good(json!({ "do": "login" }));
    wait_for("the address", link);
    server.good(json!({ "do": "code", "code": " good#code\n" }));
    wait_for("the sign-in", || work()["ability"]["signed_in"] == true);
    let state = server.all().to_string();
    assert!(!state.contains("good#code"));
}

#[test]
fn nothing_starts_before_everything_is_ready() {
    let server = Server::empty();
    let start = json!({ "do": "start", "id": "site" });
    fs::create_dir(server.files.home.join("site")).unwrap();
    server.good(json!({ "do": "add", "path": "site" }));
    fs::write(
        server.tools.join("problem"),
        r#"{"program":2,"problems":[{"kind":"snap","text":"Docker is a snap."}]}"#,
    )
    .unwrap();
    server.good(json!({ "do": "check" }));
    assert_eq!(server.bad(start.clone()), "Docker is a snap.");
    fs::remove_file(server.tools.join("problem")).unwrap();
    server.good(json!({ "do": "check" }));
    assert!(server.bad(start.clone()).contains("not built"));
    fs::write(server.tools.join("built"), "").unwrap();
    server.good(json!({ "do": "check" }));
    assert!(server.bad(start).contains("not signed in"));

    let kind = || server.all()["server"]["ability"]["problems"][0]["kind"].clone();
    fs::write(server.tools.join("problem"), r#"{"program":1}"#).unwrap();
    server.good(json!({ "do": "check" }));
    assert_eq!(kind(), "version");
    fs::remove_file(server.tools.join("ai-box")).unwrap();
    server.good(json!({ "do": "check" }));
    assert_eq!(kind(), "missing");
}

#[test]
fn an_older_ai_box_is_named_as_the_reason() {
    let server = Server::empty();
    script(
        &server.tools.join("ai-box"),
        "echo 'ai-box: Unknown command: program' >&2; exit 1",
    );
    server.good(json!({ "do": "check" }));
    let problem = server.all()["server"]["ability"]["problems"][0].clone();
    assert!(
        problem["text"].as_str().unwrap().contains("too old"),
        "{problem}"
    );
}

#[test]
fn removing_ai_box_takes_the_list_along() {
    let server = Server::start();
    server.good(json!({ "do": "uninstall" }));
    wait_for("the end", || server.all()["server"]["work"]["kind"] == "");
    let all = server.all();
    assert_eq!(
        (&all["projects"], &all["server"]["ability"]["built"]),
        (&json!([]), &json!(false))
    );
    assert!(server.files.home.join("site").exists());
}

#[test]
fn a_look_inside() {
    let server = Server::start();
    server.good(json!({ "do": "shell", "id": "site", "text": "touch made" }));
    wait_for("the file", || server.files.home.join("site/made").exists());
    assert_eq!(server.site()["shell"], true);
    assert!(
        server
            .bad(json!({ "do": "off", "id": "site" }))
            .contains("still running")
    );
    server.good(json!({ "do": "close-shell", "id": "site" }));
    wait_for("the end", || server.site()["shell"] == false);
}

#[test]
fn agents_use_chats_and_nothing_else() {
    let server = Server::start();
    server.agent("start site hello\nand more").unwrap();
    let state = server.agent("wait site").unwrap();
    assert_eq!(state["state"], "open", "{state}");
    let chat = server.agent("read site").unwrap();
    assert_eq!(
        chat["entries"][0],
        json!({ "kind": "you", "text": "hello\nand more", "by": "helper" })
    );
    assert_eq!(
        server.agent("start site").unwrap_err().code.as_deref(),
        Some("running")
    );
    assert_eq!(server.agent("sites site").unwrap()["sites"], json!([]));
    for command in [
        "fly",
        "look",
        "help me",
        "state site",
        "add /etc",
        "answer site",
    ] {
        assert!(server.agent(command).is_err(), "{command}");
    }
    let by = By {
        kind: Kind::Agent,
        name: "x".into(),
    };
    let agent = Caller {
        by,
        ..Caller::person("alex")
    };
    for action in [
        "add",
        "off",
        "forget",
        "seen",
        "sites",
        "answer",
        "shell",
        "close-shell",
        "check",
        "build",
        "update",
        "login",
        "code",
        "cancel-login",
        "uninstall",
    ] {
        let request = json!({ "do": action, "id": "site", "over": true });
        let refused = Api(server.boxes.clone())
            .answer(&agent, request)
            .unwrap_err();
        assert_eq!(refused.code.as_deref(), Some("only_people"), "{action}");
    }
    let folders = Api(server.boxes.clone()).answer(&agent, json!({ "get": "folders" }));
    assert!(folders.is_err());
    server.agent("end site").unwrap();
    server.until("quiet");
}

#[test]
fn the_newest_claude_is_fetched_on_request() {
    let server = Server::start();
    fs::write(server.tools.join("go"), "").unwrap();
    server.good(json!({ "do": "update" }));
    wait_for("the update", || {
        server.read("calls").contains("ai-box update\n")
    });
    wait_for("its end", || server.all()["server"]["work"]["kind"] == "");
    assert!(!server.read("calls").contains("program build"));
}

#[test]
fn the_page_gets_the_events_and_the_help() {
    let server = Server::start();
    let api = Api(server.boxes.clone());
    assert!(std::ptr::eq(api.events().unwrap(), &server.boxes.events));
    assert_eq!(
        server.good(json!({ "get": "help" })),
        crate::commands::help()
    );
}

/// What a page shows that only heard the events since `seq`.
fn heard(server: &Server, seq: u64) -> (Vec<Value>, Value, usize) {
    let (mut first, mut entries) = (None, Vec::new());
    let (mut state, mut works) = (Value::Null, 0);
    for event in server.boxes.events.wait(seq, Duration::ZERO) {
        let data = event.data;
        match event.kind.as_str() {
            "cleared" => (first, entries) = (None, Vec::new()),
            "entry" => {
                let n = data["n"].as_u64().unwrap();
                let at = (n - *first.get_or_insert(n)) as usize;
                assert!(at <= entries.len(), "an entry is missing before {data}");
                match entries.get_mut(at) {
                    Some(old) => *old = data["entry"].clone(),
                    None => entries.push(data["entry"].clone()),
                }
            }
            "more" => {
                let at = (data["n"].as_u64().unwrap() - first.unwrap()) as usize;
                let text = entries[at]["text"].as_str().unwrap();
                entries[at]["text"] = json!(format!("{text}{}", data["more"].as_str().unwrap()));
            }
            "project" => state = data["state"].clone(),
            "server" => works += 1,
            other => panic!("{other}"),
        }
    }
    (entries, state, works)
}

#[test]
fn the_page_hears_all_that_happens() {
    let server = Server::start();
    let start = server.boxes.events.wait(0, Duration::ZERO)[0].seq;
    for _ in 0..3 {
        server.good(json!({ "do": "start", "id": "site", "text": "hello", "over": true }));
        server.until("open");
        server.say("hello");
        server.until("open");
        assert_eq!(heard(&server, start), (server.chat(), json!("open"), 0));
        assert_eq!(server.chat().len(), 6);
        // A question that nobody answers is over when the chat is
        server.say("site:a.example");
        server.until("asks");
        assert_eq!(heard(&server, start), (server.chat(), json!("asks"), 0));
    }
    server.good(json!({ "do": "end", "id": "site" }));
    server.until("quiet");
    server.good(json!({ "do": "forget", "id": "site" }));
    assert_eq!(heard(&server, start), (vec![], json!("quiet"), 0));
    server.good(json!({ "do": "start", "id": "site", "text": "hello" }));
    server.until("open");
    assert_eq!(heard(&server, start).0, server.chat());
    server.good(json!({ "do": "check" }));
    assert!(heard(&server, start).2 > 0);
}

#[test]
fn a_box_that_ends_in_peace_is_no_trouble() {
    let server = Server::start();
    server.good(json!({ "do": "start", "id": "site", "text": "bye" }));
    server.until("quiet");
    assert_eq!(server.chat().len(), 1);
}

#[test]
fn results_belong_to_their_own_action() {
    let server = Server::start();
    server.good(json!({ "do": "start", "id": "site", "text": "both" }));
    server.until("open");
    let chat = server.chat();
    let of = |n: usize| (chat[n]["done"] == true, chat[n]["out"].as_str().unwrap());
    assert_eq!((of(1), of(2)), ((true, "first"), (true, "")));
}

#[test]
fn a_question_for_many_sites_at_once_never_reaches_the_person() {
    let server = Server::start();
    server.good(json!({ "do": "start", "id": "site", "text": "site:*.example.com" }));
    server.until("open");
    assert!(server.chat().iter().all(|entry| entry["kind"] != "ask"));
}

#[test]
fn waiting_ends_with_an_answer_or_a_question() {
    let server = Server::start();
    server.good(json!({ "do": "start", "id": "site", "text": "hello" }));
    let wait = json!({ "get": "wait", "id": "site" });
    assert_eq!(server.good(wait.clone())["state"], "open");
    server.say("site:a.example");
    server.until("asks");
    let start = Instant::now();
    assert_eq!(server.good(wait)["state"], "asks");
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[test]
fn the_longest_message_still_goes() {
    let server = Server::start();
    server.good(json!({ "do": "start", "id": "site" }));
    server.say(&"a".repeat(crate::settings::MESSAGE));
    let more = "a".repeat(crate::settings::MESSAGE + 1);
    let error = server.bad(json!({ "do": "say", "id": "site", "text": more }));
    assert_eq!(error, "The message is too long.");
}

/// What was said to Claude Code, of one kind.
fn told(server: &Server, kind: &str) -> Vec<Value> {
    let lines = server.read("told");
    let lines = lines
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap());
    let of = |line: &Value| line["request"]["subtype"] == kind || line["type"] == kind;
    lines.filter(of).collect()
}

fn offers(server: &Server) {
    let model = |id: &str, name: &str| json!({ "value": id, "resolvedModel": id, "description": name, "supportedEffortLevels": ["low", "high"] });
    let mut usual = model("claude-a-1", "A 1 · Good");
    usual["value"] = "default".into();
    let mut small = model("claude-c-3", "C 3");
    small["supportedEffortLevels"] = json!([]);
    let response = json!({ "models": [usual, model("claude-b-2", "B 2"), small],
        "commands": [{ "name": "tidy", "description": "Tidy up" }] });
    let answer = json!({ "type": "control_response",
        "response": { "request_id": "begin", "subtype": "success", "response": response } });
    fs::write(server.tools.join("offers"), format!("{answer}\n")).unwrap();
}

#[test]
fn the_choices_reach_a_chat_at_its_start_and_while_it_runs() {
    let server = Server::start();
    offers(&server);
    let usual =
        json!({ "model": "", "effort": "", "thinking": true, "search": true, "memory": true });
    assert_eq!(server.site()["with"], usual);
    assert!(
        server
            .bad(json!({ "do": "choose", "id": "site", "model": "claude-b-2" }))
            .contains("model")
    );
    server.good(json!({ "do": "choose", "id": "site", "effort": "low", "search": false }));
    assert!(!server.has("told"));
    server.good(json!({ "do": "start", "id": "site", "text": "hello" }));
    server.until("open");
    // The usual model is not asked for
    assert!(told(&server, "set_model").is_empty());
    let settings = told(&server, "apply_flag_settings");
    assert_eq!(settings.len(), 1);
    assert_eq!(settings[0]["request"]["settings"]["effortLevel"], "low");
    assert_eq!(
        settings[0]["request"]["settings"]["permissions"]["deny"],
        json!(["WebSearch"])
    );

    // Claude said what there is, and the next start of this program knows it too
    let models = server.all()["server"]["models"].clone();
    assert_eq!(models["usual"], "claude-a-1");
    assert_eq!(models["list"][1]["name"], "B 2");
    let skills = server.good(json!({ "get": "chat", "id": "site" }))["skills"].clone();
    assert_eq!(
        skills,
        json!([{ "name": "tidy", "about": "Tidy up", "own": true }])
    );
    let again = Server::open(&server.tools, &server.files);
    assert_eq!(again.all()["server"]["models"], models);
    assert_eq!(again.all()["projects"][0]["with"]["effort"], "low");

    server.good(json!({ "do": "choose", "id": "site", "model": "claude-b-2" }));
    wait_for("the model", || told(&server, "set_model").len() == 1);
    assert_eq!(
        told(&server, "set_model")[0]["request"]["model"],
        "claude-b-2"
    );
    wait_for("the settings", || {
        told(&server, "apply_flag_settings").len() == 2
    });
    // The same again is no change
    server.good(json!({ "do": "choose", "id": "site", "model": "claude-b-2" }));
    server.good(json!({ "do": "choose", "id": "site", "effort": "high" }));
    wait_for("the settings", || {
        told(&server, "apply_flag_settings").len() == 3
    });
    assert_eq!(told(&server, "set_model").len(), 1);

    server.good(json!({ "do": "start", "id": "site", "over": true, "text": "hello" }));
    server.until("open");
    assert_eq!(told(&server, "set_model").len(), 2);
}

#[test]
fn a_model_that_claude_refuses_is_not_shown_as_chosen() {
    let server = Server::start();
    server.good(json!({ "do": "start", "id": "site", "text": "hello" }));
    server.until("open");
    let choose = |model: &str| server.good(json!({ "do": "choose", "id": "site", "model": model }));
    choose("claude-haiku-5-5");
    wait_for("the model", || told(&server, "set_model").len() == 1);
    server.say("hello");
    server.until("open");
    fs::write(server.tools.join("no-model"), "").unwrap();
    choose("claude-fable-5-2");
    wait_for("the old one", || {
        server.site()["with"]["model"] == "claude-haiku-5-5"
    });
    let last = server.chat().pop().unwrap();
    assert_eq!(
        last["text"],
        "Claude could not change to claude-fable-5-2. Not in your plan"
    );
}

#[test]
fn an_effort_comes_back_when_the_model_without_it_is_refused() {
    let server = Server::start();
    offers(&server);
    server.good(json!({ "do": "start", "id": "site", "text": "hello" }));
    server.until("open");
    server.good(json!({ "do": "choose", "id": "site", "effort": "high" }));
    fs::write(server.tools.join("no-model"), "").unwrap();
    let choose = |model: &str| server.good(json!({ "do": "choose", "id": "site", "model": model }));
    let settings = || told(&server, "apply_flag_settings");
    wait_for("the first effort", || {
        settings()
            .last()
            .is_some_and(|line| line.to_string().contains("high"))
    });
    let before = settings().len();
    choose("claude-c-3");
    wait_for("the old one", || server.site()["with"]["model"] == "");
    assert_eq!(server.site()["with"]["effort"], "high");
    wait_for("the effort", || settings().len() == before + 2);
    let last = settings().pop().unwrap();
    assert!(last.to_string().contains("high"), "{last}");
    // A model that is taken keeps it away
    fs::remove_file(server.tools.join("no-model")).unwrap();
    choose("claude-c-3");
    server.say("hello");
    server.until("open");
    assert_eq!(server.site()["with"]["effort"], "");
}

#[test]
fn thinking_is_shown_when_it_is_on() {
    let server = Server::start();
    server.good(json!({ "do": "start", "id": "site", "text": "think" }));
    server.until("open");
    let chat = server.chat();
    assert_eq!(chat[1], json!({ "kind": "thought", "text": "Hmm" }));
    assert_eq!(chat[2]["text"], "Done");
    server.good(json!({ "do": "choose", "id": "site", "thinking": false }));
    server.say("think");
    server.until("open");
    let kinds: Vec<_> = server
        .chat()
        .iter()
        .map(|entry| entry["kind"].clone())
        .collect();
    assert_eq!(kinds, ["you", "thought", "claude", "you", "claude"]);
}

#[test]
fn files_go_with_a_message_once() {
    let server = Server::start();
    let attach = |name: &str| {
        let file = server.good(json!({ "do": "attach", "name": name, "data": "6162" }));
        file["file"].clone()
    };
    let (one, two) = (attach("a.txt"), attach("b.txt"));
    server.good(json!({ "do": "attach", "item": one, "at": 2, "data": "63" }));
    server.good(json!({ "do": "start", "id": "site", "files": [one] }));
    server.until("open");
    assert_eq!(
        server.chat()[0],
        json!({ "kind": "you", "text": "Look at the attached file.", "files": ["a.txt"] })
    );
    let content = told(&server, "user")[0]["message"]["content"].clone();
    assert_eq!(content[0]["source"]["data"], "abc");
    assert_eq!(content[1]["text"], "Look at the attached file.");
    let gone = server.bad(json!({ "do": "say", "id": "site", "text": "x", "files": [one] }));
    assert_eq!(gone, "That file is not here any more.");
    server.good(json!({ "do": "detach", "item": two }));
    server.bad(json!({ "do": "say", "id": "site", "text": "x", "files": [two] }));
    let (one, two) = (attach("a.txt"), attach("b.txt"));
    server.good(json!({ "do": "say", "id": "site", "files": [one, two] }));
    server.until("open");
    assert_eq!(told(&server, "user").len(), 2);
    assert_eq!(
        told(&server, "user")[1]["message"]["content"][2]["text"],
        "Look at the attached files."
    );
}

#[test]
fn research_goes_on_after_the_first_words_and_can_be_stopped() {
    let server = Server::start();
    let empty = json!({ "do": "say", "id": "site", "text": " ", "research": true });
    server.good(json!({ "do": "start", "id": "site", "text": "cats", "research": true }));
    server.until("behind");
    assert_eq!(server.bad(empty), "The message is empty.");
    assert_eq!(
        server.chat()[0],
        json!({ "kind": "you", "text": "cats", "research": true })
    );
    assert_eq!(
        told(&server, "user")[0]["message"]["content"],
        "/deep-research cats"
    );
    server.good(json!({ "do": "stop", "id": "site" }));
    server.until("open");
    // Only the helper, not the program that Claude left running
    let stopped = told(&server, "stop_task");
    assert_eq!(stopped.len(), 1);
    assert_eq!(stopped[0]["request"]["task_id"], "w1");
    assert!(told(&server, "interrupt").is_empty());
}

#[test]
fn agents_choose_how_claude_works_but_not_what_it_keeps() {
    let server = Server::start();
    for command in [
        "choose site effort high",
        "choose site thinking off",
        "choose site model claude-haiku-5-5",
    ] {
        server.agent(command).unwrap();
    }
    assert_eq!(
        server.site()["with"],
        json!({ "model": "claude-haiku-5-5", "effort": "high", "thinking": false, "search": true, "memory": true })
    );
    for command in [
        "choose site",
        "choose site thinking maybe",
        "choose site memory off",
        "choose site effort huge",
        "choose other effort high",
    ] {
        assert!(server.agent(command).is_err(), "{command}");
    }
    let caller = Caller::person("alex");
    for what in ["search", "memory"] {
        let request = json!({ "do": "choose", "id": "site", what: false });
        let refused = ForAgents(server.boxes.clone())
            .answer(&caller, request)
            .unwrap_err();
        assert_eq!(refused.code.as_deref(), Some("only_people"));
    }
}

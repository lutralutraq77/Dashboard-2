//! Keeping every chat of a project.

use super::*;

impl Server {
    fn past(&self) -> Value {
        self.good(json!({ "get": "chat", "id": "site" }))["past"].clone()
    }

    fn end(&self) {
        self.good(json!({ "do": "end", "id": "site" }));
        self.until("quiet");
    }

    fn one_chat(&self, text: &str) {
        self.good(json!({ "do": "start", "id": "site", "text": text }));
        self.until("open");
        self.end();
    }
}

#[test]
fn an_earlier_chat_can_be_read_and_gone_on_with() {
    let server = Server::start();
    assert_eq!(server.past(), json!([]));
    server.one_chat("hello first");
    server.one_chat("hello second");
    let past = server.past();
    assert_eq!(past.as_array().unwrap().len(), 1);
    assert_eq!(
        (&past[0]["n"], &past[0]["title"]),
        (&json!(0), &json!("hello first"))
    );
    let read = |n: u64| server.ask(json!({ "get": "past", "id": "site", "chat": n }));
    let old = read(0).unwrap();
    assert_eq!(old["title"], "hello first");
    assert_eq!(old["entries"].as_array().unwrap().len(), 3);
    assert_eq!(read(7).unwrap_err().error, "There is no such chat.");

    // Also after a restart of this program
    let later = Server {
        tools: server.tools.clone(),
        files: server.files.clone(),
        boxes: Server::open(&server.tools, &server.files),
    };
    later.good(json!({ "do": "check" }));
    let seq = later
        .boxes
        .events
        .wait(0, Duration::ZERO)
        .last()
        .unwrap()
        .seq;
    later.good(json!({ "do": "goon", "id": "site", "chat": 0, "text": "hello again" }));
    later.until("open");
    let texts: Vec<_> = later.chat().iter().map(|one| one["text"].clone()).collect();
    assert_eq!(
        (&texts[0], &texts[3]),
        (&json!("hello first"), &json!("hello again"))
    );
    // The two changed places
    let past = later.past();
    assert_eq!(past.as_array().unwrap().len(), 1);
    assert_eq!(
        (&past[0]["n"], &past[0]["title"]),
        (&json!(1), &json!("hello second"))
    );
    assert!(!server.files.chat("site", 0).exists() && server.files.chat("site", 1).exists());
    let events = later.boxes.events.wait(seq, Duration::ZERO);
    let cleared = events.iter().find(|event| event.kind == "cleared").unwrap();
    assert_eq!(
        cleared.data["again"], true,
        "its entries are asked for again"
    );

    // One that runs is only ended when the person says so
    let other = json!({ "do": "goon", "id": "site", "chat": 1 });
    assert!(later.bad(other).contains("A chat is running"));
    later.good(json!({ "do": "goon", "id": "site", "chat": 1, "over": true }));
    assert_eq!(later.chat()[0]["text"], "hello second");
    assert!(
        later
            .bad(json!({ "do": "goon", "id": "site", "chat": 1, "over": true }))
            .contains("no such chat")
    );
    later.end();
}

#[test]
fn an_earlier_chat_goes_on_as_its_own_conversation() {
    let server = Server::start();
    script(
        &server.tools.join("ai-box"),
        &include_str!("../stand-in.sh")
            .replace("| cut -c1-200", "")
            .replace("11111111", "$(cat $here/which)"),
    );
    // The stand-in writes the name of its conversation in single quotes
    let text = fs::read_to_string(server.tools.join("ai-box")).unwrap();
    let text = text.replace(
        r#""session_id":"$(cat $here/which)-"#,
        r#""session_id":"'"$(cat "$here/which")"'-"#,
    );
    fs::write(server.tools.join("ai-box"), text).unwrap();
    for which in ["aaaaaaaa", "bbbbbbbb"] {
        fs::write(server.tools.join("which"), which).unwrap();
        server.one_chat("hello");
    }
    server.good(json!({ "do": "goon", "id": "site", "chat": 0 }));
    let named = "--resume aaaaaaaa-2222-3333-4444-555555555555";
    wait_for("the start", || server.read("calls").contains(named));
}

#[test]
fn an_empty_chat_is_not_kept_and_deleting_takes_all() {
    let server = Server::start();
    server.good(json!({ "do": "start", "id": "site" }));
    server.end();
    server.one_chat("hello");
    assert_eq!(server.past(), json!([]));
    server.one_chat("hello");
    assert!(server.files.chats("site").exists());
    server.good(json!({ "do": "forget", "id": "site" }));
    assert_eq!(server.past(), json!([]));
    assert!(!server.files.chats("site").exists());
    server.one_chat("hello");
    server.one_chat("hello");
    server.good(json!({ "do": "off", "id": "site" }));
    assert!(!server.files.chats("site").exists());
}

#[test]
fn a_chat_that_cannot_be_kept_is_not_lost() {
    let server = Server::start();
    server.one_chat("hello");
    // A file where the folder should be
    fs::write(server.files.state.join("chats"), "").unwrap();
    let error = server.bad(json!({ "do": "start", "id": "site" }));
    assert!(error.contains("could not be kept"), "{error}");
    assert_eq!(server.chat().len(), 3);
}

#[test]
fn agents_read_earlier_chats_but_do_not_bring_them_back() {
    let server = Server::start();
    server.one_chat("hello");
    server.one_chat("hello");
    assert_eq!(server.agent("chats site").unwrap()["chats"][0]["n"], 0);
    assert_eq!(server.agent("old site 0").unwrap()["title"], "hello");
    assert!(server.agent("old site x").is_err());
    let request = json!({ "do": "goon", "id": "site", "chat": 0 });
    let refused = ForAgents(server.boxes.clone())
        .answer(&Caller::person("alex"), request)
        .unwrap_err();
    assert_eq!(refused.code.as_deref(), Some("only_people"));
}

#[test]
fn the_list_names_each_chat_of_a_project() {
    let server = Server::start();
    let site = server.site();
    assert_eq!((&site["title"], &site["past"]), (&json!(""), &json!([])));
    server.one_chat("hello first");
    server.one_chat("hello second");
    let site = server.site();
    assert_eq!(site["title"], "hello second");
    assert_eq!(site["past"][0]["title"], "hello first");
    assert_eq!(site["past"], server.past());
}

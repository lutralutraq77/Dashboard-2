//! Agents in a closed box, through the same program. The chats themselves are tested in the AI Box
//! plugin, so the stand-in for ai-box only knows the two questions that come before one.

use plugin_kit::{Program, Via};

use super::*;
use crate::api::Api;

const ALL: &str = r#"{ "in": "box", "get": "all" }"#;

fn all() -> Value {
    serde_json::from_str(ALL).unwrap()
}

fn install_ai_box(home: &Path) {
    let bin = home.join(".local/bin");
    fs::create_dir_all(&bin).unwrap();
    let file = bin.join("ai-box");
    let text = r#"#!/bin/sh
case "$*" in
"program state") echo '{"program":2,"signed_in":true,"built":true,"problems":[]}' ;;
"program look") echo '{"problem":null,"files":0,"used":0,"free":1,"hidden":[],"sites":[],"always":[]}' ;;
esac"#;
    fs::write(&file, text).unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
    // A program that another test starts can hold the new file open a moment longer
    let starts = |_| {
        thread::sleep(Duration::from_millis(10));
        std::process::Command::new(&file).status().is_ok()
    };
    assert!((0..500).any(starts));
}

/// What the pages hear until `done`, from the event after `since`.
fn hear(place: &Place, since: u64, done: impl Fn(&Value) -> bool) -> Vec<Value> {
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        let new = place.office.events.wait(since, Duration::from_millis(100));
        let new: Vec<_> = new.into_iter().filter(|e| e.kind == "box").collect();
        let new: Vec<_> = new.into_iter().map(|e| e.data).collect();
        if new.iter().any(&done) {
            return new;
        }
        assert!(Instant::now() < until, "{new:?}");
    }
}

#[test]
fn a_box_request_goes_to_the_boxes_and_their_news_comes_back() {
    let place = Place::new();
    let home = place.office.files.home.clone();
    install_ai_box(&home);
    let boxes = home.join(".local/state/mainlib/ai-box");
    place.ok(json!({ "get": "everything" }));
    assert!(!boxes.exists(), "the boxes open when they are first used");

    let since = place.office.events.wait(0, Duration::ZERO)[0].seq;
    assert_eq!(place.ok(all())["projects"], json!([]));
    assert!(boxes.is_dir());
    fs::create_dir(home.join("site")).unwrap();
    let added = place.ok(json!({ "in": "box", "do": "add", "path": "site" }));
    assert_eq!(added["id"], "site");
    assert_eq!(place.ok(all())["projects"][0]["id"], "site");
    // An agent on the server is something else
    assert_eq!(
        place.ok(json!({ "get": "everything" }))["agents"],
        json!([])
    );
    let is_site = |news: &Value| news["type"] == "project" && news["data"]["id"] == "site";
    let heard = hear(&place, since, is_site);
    assert!(
        heard.iter().all(|news| news["type"] != "again"),
        "{heard:?}"
    );
    place.ok(json!({ "in": "box", "do": "off", "id": "site" }));
    fs::create_dir(home.join("shop")).unwrap();
    place.ok(json!({ "in": "box", "do": "add", "path": "shop" }));
    let heard = hear(&place, since, |news| news["data"]["id"] == "shop");
    let gone = heard.iter().filter(|news| news["type"] == "gone");
    assert_eq!(gone.count(), 1, "all news comes once: {heard:?}");
}

#[test]
fn another_server_gets_nothing_of_the_boxes() {
    let place = Place::new();
    let api = Api(place.office.clone());
    let via = |allow: bool| Caller {
        via: Some(Via {
            server: "nas".into(),
            allow,
        }),
        ..alex()
    };
    let refused = api.answer(&via(true), all()).unwrap_err();
    assert!(refused.error.contains("own server"), "{refused:?}");
    let event = |kind: &str| plugin_kit::Event {
        seq: 1,
        kind: kind.into(),
        data: Value::Null,
    };
    assert!(!api.hears(&via(true), &event("box")));
    assert!(api.hears(&via(false), &event("agent")));
    assert!(api.hears(&alex(), &event("box")));
}

#[test]
fn an_agent_looks_at_boxes_but_leaves_their_walls() {
    let place = Place::new();
    let agent = Caller {
        by: By {
            kind: Kind::Agent,
            name: "helper".into(),
        },
        ..alex()
    };
    assert!(place.office.answer_request(&agent, all()).is_ok());
    let sites = json!({ "in": "box", "do": "sites", "id": "site", "open": ["example.com"] });
    let refused = place.office.answer_request(&agent, sites).unwrap_err();
    assert_eq!(refused.code.as_deref(), Some("only_people"));
}

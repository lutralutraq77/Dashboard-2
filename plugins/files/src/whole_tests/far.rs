//! Copies between two servers. A thread plays the two dashboards between the two programs.

use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::{UnixListener, UnixStream},
    sync::atomic::{AtomicU32, Ordering},
};

use plugin_kit::{
    Message, Server, Via,
    link::{News, What, Wish},
    to_json,
};

use super::*;
use crate::api::Api;

struct Two {
    main: Place,
    nas: Place,
}

fn via(kind: Kind, allow: bool) -> Caller {
    let name = if kind == Kind::Person {
        "alex"
    } else {
        "files"
    };
    Caller {
        user: "alex".into(),
        by: By {
            kind,
            name: name.into(),
        },
        via: Some(Via {
            server: "main".into(),
            allow,
        }),
    }
}

impl Two {
    /// Each `lose`th answer gets lost on the way.
    fn new(lose: u32) -> Self {
        let two = Self {
            main: Place::new(),
            nas: Place::new(),
        };
        let socket = two.main.top.join("socket");
        let listener = UnixListener::bind(&socket).unwrap();
        let main = Arc::new(Api(two.main.keeper.clone()));
        std::thread::spawn(move || plugin_kit::serve(&listener, main));
        let mut there = UnixStream::connect(socket).unwrap();
        let first = Message {
            caller: Caller::person("alex"),
            request: Value::Null,
            link: Some(vec![Server {
                name: "nas".into(),
                up: true,
                allow: true,
            }]),
        };
        writeln!(there, "{}", json!(first)).unwrap();
        let nas = two.nas.keeper.clone();
        std::thread::spawn(move || {
            let count = AtomicU32::new(0);
            for line in BufReader::new(&there).lines().map_while(Result::ok) {
                let Ok(wish) = serde_json::from_str::<Wish>(&line) else {
                    continue;
                };
                let What::Ask { request, .. } = wish.what else {
                    continue;
                };
                let mut said = to_json(answer(&nas, &via(Kind::Plugin, false), &request));
                if lose > 0 && count.fetch_add(1, Ordering::SeqCst) % lose == lose - 1 {
                    said = json!({ "ok": false, "error": "Lost.", "code": "no_answer" });
                }
                let news = News::Answer {
                    id: wish.id,
                    answer: said,
                };
                writeln!(&there, "{}", json!(news)).unwrap();
            }
        });
        wait(|| two.main.keeper.link.is_connected());
        two
    }

    fn pass(&self, request: Value) -> Answer {
        answer(&self.nas.keeper, &via(Kind::Person, true), &request)
    }
}

#[test]
fn files_come_from_the_other_server() {
    let two = Two::new(0);
    let long = "0123456789abcdef".repeat(100_000);
    two.nas.put("Films/a.bin", &long);
    two.nas.put("Films/deep/b.txt", "b");
    let pass = two
        .pass(json!({ "do": "pass", "paths": ["~/Films"], "move": true }))
        .unwrap();
    let from = json!({ "server": "nas", "pass": pass["pass"] });
    let carry =
        json!({ "do": "carry", "paths": pass["paths"], "to": "~", "move": true, "from": from });
    let done = two.main.ask(carry);
    assert_eq!(done["words"], "Moved Films to ~");
    assert_eq!(done["undo"], false);
    assert!(two.main.read("Films/a.bin") == long);
    assert_eq!(two.main.read("Films/deep/b.txt"), "b");
    assert!(!two.nas.has("Films"));
    // The pass was for once
    let part = json!({ "do": "move-part", "pass": pass["pass"], "op": "list", "from": 0 });
    answer(&two.nas.keeper, &via(Kind::Plugin, false), &part).unwrap_err();
}

#[test]
fn files_go_to_the_other_server_even_if_answers_get_lost() {
    let two = Two::new(7);
    two.main.put("a/one.txt", "one");
    two.main.put("a/two.txt", "two");
    two.nas.put("a/one.txt", "there before");
    let pass = two
        .pass(json!({ "do": "pass", "to": "~", "move": false }))
        .unwrap();
    let into = json!({ "server": "nas", "pass": pass["pass"], "clean": pass["clean"] });
    let carry = json!({ "do": "carry", "paths": ["~/a"], "to": two.nas.text(""), "same": "both", "into": into });
    two.main.ask(carry);
    two.main.quiet();
    assert_eq!(two.nas.read("a (2)/one.txt"), "one");
    assert_eq!(two.nas.read("a (2)/two.txt"), "two");
    assert_eq!(two.nas.read("a/one.txt"), "there before");
    assert!(!two.nas.has("a (3)"), "nothing was put there twice");
    assert_eq!(two.nas.half(), Vec::<PathBuf>::new());
}

#[test]
fn secrets_stay_out_of_ai_box_on_the_other_server_too() {
    let two = Two::new(0);
    two.main.put("a/.env", "TOKEN=1");
    two.main
        .put("a/server.key", "-----BEGIN OPENSSH PRIVATE KEY-----\n");
    two.main.put("a/fine.txt", "fine");
    let pass = json!({ "do": "pass", "to": two.nas.text("site") });
    let pass = two.pass(pass).unwrap();
    assert_eq!(pass["clean"], true);
    let into = json!({ "server": "nas", "pass": pass["pass"], "clean": true });
    let to = two.nas.text("site");
    two.main
        .ask(json!({ "do": "carry", "paths": ["~/a"], "to": to, "into": into }));
    assert!(two.nas.has("site/a/fine.txt"));
    assert!(!two.nas.has("site/a/.env") && !two.nas.has("site/a/server.key"));
    let moves = json!({ "do": "pass", "to": two.nas.text("site"), "move": true });
    assert!(
        two.pass(moves)
            .unwrap_err()
            .error
            .contains("cannot be moved into AI Box")
    );
}

#[test]
fn a_pass_opens_only_what_it_was_made_for() {
    let two = Two::new(0);
    two.nas.put("a.txt", "a");
    two.nas.put("secret.txt", "s");
    let by_itself = |request: Value| answer(&two.nas.keeper, &via(Kind::Plugin, true), &request);
    // Without a pass the other program gets nothing, whatever it asks
    for request in [
        json!({ "get": "list", "path": "~" }),
        json!({ "do": "trash", "paths": ["~/a.txt"] }),
        json!({ "do": "pass", "paths": ["~/a.txt"] }),
    ] {
        assert!(
            by_itself(request)
                .unwrap_err()
                .error
                .contains("permission for this copy")
        );
    }
    let pass = two
        .pass(json!({ "do": "pass", "paths": ["~/a.txt"] }))
        .unwrap()["pass"]
        .clone();
    let part = |op: &str, more: Value| {
        let mut request = json!({ "do": "move-part", "pass": pass, "op": op });
        request
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        by_itself(request)
    };
    let list = part("list", json!({ "from": 0 })).unwrap();
    assert_eq!(list["entries"].as_array().unwrap().len(), 1);
    let mut entry = list["entries"][0].clone();
    assert_eq!(
        part("piece", json!({ "entry": entry, "at": 0, "most": 10 })).unwrap()["data"],
        base("a")
    );
    // It was only for copying, so nothing can be taken away or put there
    part("remove", json!({ "entries": [entry] })).unwrap_err();
    part(
        "write",
        json!({ "entry": entry, "at": 0, "data": base("x") }),
    )
    .unwrap_err();
    entry["below"] = "../secret.txt".into();
    part("piece", json!({ "entry": entry, "at": 0, "most": 10 })).unwrap_err();
    assert!(two.nas.has("a.txt"));
    // A key that does not let the person allow things there lets them see nothing
    let shy = answer(
        &two.nas.keeper,
        &via(Kind::Person, false),
        &json!({ "get": "start" }),
    );
    assert_eq!(shy.unwrap_err().code.as_deref(), Some("not_allowed"));
    two.nas
        .keeper
        .end_old_passes(crate::store::now() + 8 * 24 * 3600 * 1000);
    part("list", json!({ "from": 0 })).unwrap_err();
}

fn base(text: &str) -> String {
    plugin_kit::base64::encode(text.as_bytes())
}

//! Agents only see what was opened to them, and change nothing without a yes.

use std::os::unix::fs::symlink;

use super::*;

fn open_to(place: &Place, path: &str, may: Value) {
    place.ask(json!({ "do": "access", "path": path, "may": may }));
}

#[track_caller]
fn no(answer: Answer) -> String {
    answer.unwrap_err().error
}

#[test]
fn nothing_is_open_until_a_person_opens_it() {
    let place = Place::new();
    place.put("open/a.txt", "a");
    place.put("closed/b.txt", "b");
    for words in [
        &["list", "~"][..],
        &["read", "~/open/a.txt"],
        &["find", "a", "~"],
        &["trash", "~/open/a.txt"],
    ] {
        assert!(
            no(place.agent("tidy", words)).contains("is not open to agents"),
            "{words:?}"
        );
    }
    open_to(&place, "~/open", json!("look"));
    let gone = no(place.agent("tidy", &["read", "~/open/x.txt"]));
    assert!(gone.contains("There is no"), "{gone}");
    let list = place.agent("tidy", &["list", "~/open"]).unwrap();
    assert_eq!(list["items"][0]["name"], "a.txt");
    assert_eq!(
        place.agent("tidy", &["read", "~/open/a.txt"]).unwrap()["text"],
        "a"
    );
    assert_eq!(
        place.agent("tidy", &["find", "A", "~/open"]).unwrap()["found"][0]["path"],
        "~/open/a.txt"
    );
    assert_eq!(
        no(place.agent("tidy", &["trash", "~/open/a.txt"])),
        "Agents may only look in ~/open."
    );
    // No way out: by a link, by .. or by the name of a folder beside it
    symlink("../closed", place.path("open/way")).unwrap();
    symlink("../closed/b.txt", place.path("open/file")).unwrap();
    place.put("open2/c.txt", "c");
    for path in [
        "~/open/way",
        "~/open/way/b.txt",
        "~/open/file",
        "~/open/../closed/b.txt",
        "~/open2/c.txt",
    ] {
        for verb in ["list", "read"] {
            place.agent("tidy", &[verb, path]).unwrap_err();
        }
    }
    assert_eq!(
        place.agent("tidy", &["find", "b", "~/open"]).unwrap()["found"],
        json!([])
    );
    // What is closed sounds the same whether it is there or not
    let there = no(place.agent("tidy", &["read", "~/closed/b.txt"]));
    let not = no(place.agent("tidy", &["read", "~/closed/x.txt"]));
    assert_eq!(there.replace("b.txt", "x.txt"), not);
    open_to(&place, "~/open", Value::Null);
    place.agent("tidy", &["list", "~/open"]).unwrap_err();
}

#[test]
fn some_places_stay_closed_whatever_was_opened() {
    let place = Place::new();
    place.put("a.txt", "a");
    open_to(&place, "~", json!("change"));
    for path in [
        "~/.local/state/mainlib",
        "~/.local/state/mainlib/files/state.json",
    ] {
        place.agent("tidy", &["list", path]).unwrap_err();
        place.agent("tidy", &["read", path]).unwrap_err();
        assert!(
            place
                .refused(json!({ "do": "access", "path": "~/.local/state/mainlib", "may": "look" }))
                .contains("always stays closed")
        );
    }
    // Nor can they be moved with what is around them, to be read there
    for words in [
        &["move", "~/.local", "~/x"][..],
        &["copy", "~/.local", "~/x"],
        &["trash", "~/.local"],
    ] {
        place.dir("x");
        assert!(
            no(place.agent("tidy", words)).contains("not open"),
            "{words:?}"
        );
    }
    let list = place.agent("tidy", &["list", "~/.local/state"]).unwrap();
    assert_eq!(list["items"], json!([]));
    let site = place.text("site");
    assert!(no(place.agent("tidy", &["copy", "~/a.txt", &site])).contains("not open"));
}

#[test]
fn an_agent_asks_and_the_person_answers() {
    let place = Place::new();
    place.put("open/a.txt", "a");
    place.dir("open/to");
    open_to(&place, "~/open", json!("ask"));
    let asked = place
        .agent("tidy", &["move", "~/open/a.txt", "~/open/to"])
        .unwrap();
    assert_eq!(asked["state"], "waits for your person");
    assert!(place.has("open/a.txt"));
    let asks = place.ask(json!({ "get": "start" }))["asks"].clone();
    assert_eq!(
        (&asks[0]["agent"], &asks[0]["why"]),
        (&json!("tidy"), &json!("To tidy up"))
    );
    assert_eq!(asks[0]["title"], "move a.txt to ~/open/to");
    assert_eq!(asks[0]["rows"][0]["note"], "~/open to ~/open/to");
    let id = asked["id"].as_str().unwrap();
    assert_eq!(
        place.agent("tidy", &["asked", id]).unwrap()["state"],
        "waits for your person"
    );
    place.agent("other", &["asked", id]).unwrap_err();
    let done = place.ask(json!({ "do": "answer", "id": id, "yes": true }));
    assert_eq!(done["words"], "tidy: Moved a.txt to ~/open/to");
    assert!(place.has("open/to/a.txt"));
    assert_eq!(
        place.agent("tidy", &["asked", id]).unwrap()["state"],
        "done"
    );
    // What came of it is nobody else's business
    place.agent("other", &["asked", id]).unwrap_err();
    assert!(
        place
            .refused(json!({ "do": "answer", "id": id, "yes": true }))
            .contains("answered already")
    );

    let asked = place.agent("tidy", &["trash", "~/open/to/a.txt"]).unwrap();
    let no = place.ask(json!({ "do": "answer", "id": asked["id"], "yes": false }));
    assert_eq!(no["words"], "tidy was told no. Nothing changed.");
    assert!(place.has("open/to/a.txt"));
}

#[test]
fn a_yes_is_only_for_what_the_agent_saw() {
    let place = Place::new();
    place.put("open/a.txt", "a");
    open_to(&place, "~/open", json!("ask"));
    let asked = place
        .agent("tidy", &["write", "~/open/a.txt", "new"])
        .unwrap();
    // The texts can be long, so they only come for the one that is opened
    let ask = &place.ask(json!({ "get": "start" }))["asks"][0];
    assert_eq!((&ask["texts"], &ask["after"]), (&json!(true), &Value::Null));
    let ask = &place.ask(json!({ "get": "ask", "id": asked["id"] }));
    assert_eq!(
        (&ask["before"], &ask["after"]),
        (&json!("a"), &json!("new"))
    );
    std::thread::sleep(Duration::from_millis(20));
    fs::write(place.path("open/a.txt"), "important").unwrap();
    let yes = |id: &Value| json!({ "do": "answer", "id": id, "yes": true });
    assert!(
        place
            .refused(yes(&asked["id"]))
            .contains("Something changed since")
    );
    assert_eq!(place.read("open/a.txt"), "important");
    // Closing the folder takes the question's ground away
    let asked = place.agent("tidy", &["trash", "~/open/a.txt"]).unwrap();
    open_to(&place, "~/open", Value::Null);
    assert!(place.refused(yes(&asked["id"])).contains("not open"));
    assert!(place.has("open/a.txt"));
}

#[test]
fn an_agent_that_may_change_undoes_only_its_own() {
    let place = Place::new();
    place.put("open/a.txt", "a");
    open_to(&place, "~/open", json!("change"));
    let written = place
        .agent("tidy", &["write", "~/open/new.txt", "some", "text"])
        .unwrap();
    assert_eq!(
        (&written["state"], &written["words"]),
        (&json!("done"), &json!("tidy: Made new.txt"))
    );
    assert_eq!(place.read("open/new.txt"), "some text");
    place
        .agent("tidy", &["write", "~/open/a.txt", "b"])
        .unwrap();
    place.ask(json!({ "do": "make", "folder": "~", "name": "mine", "kind": "file" }));
    assert!(no(place.agent("other", &["undo"])).contains("has changed nothing"));
    place.agent("tidy", &["undo"]).unwrap();
    assert_eq!(place.read("open/a.txt"), "a");
    // A person can take back everything, newest first
    assert_eq!(place.undo()["words"], "Made mine");
    assert_eq!(place.undo()["words"], "tidy: Made new.txt");
    assert!(!place.has("open/new.txt"));
}

#[test]
fn a_narrower_folder_counts_more() {
    let place = Place::new();
    place.put("open/private/a.txt", "a");
    place.dir("open/to");
    open_to(&place, "~/open", json!("change"));
    open_to(&place, "~/open/private", json!("look"));
    place
        .agent("tidy", &["trash", "~/open/private/a.txt"])
        .unwrap_err();
    // Also not together with the folder around it
    place
        .agent("tidy", &["trash", "~/open/private"])
        .unwrap_err();
    place
        .agent("tidy", &["copy", "~/open/private/a.txt", "~/open/to"])
        .unwrap();
    assert!(place.has("open/to/a.txt"));
}

#[test]
fn a_person_can_try_the_commands() {
    let place = Place::new();
    place.put("open/a.txt", "a");
    let tries = |words: &[&str]| {
        ask(
            &place.keeper,
            json!({ "get": "try", "command": { "words": words } }),
        )
    };
    assert!(
        !tries(&["help"]).unwrap()["commands"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(no(tries(&["list", "~/open"])).contains("not open"));
    open_to(&place, "~/open", json!("change"));
    assert_eq!(
        tries(&["trash", "~/open/a.txt"]).unwrap()["state"],
        "would be done at once"
    );
    open_to(&place, "~/open", json!("ask"));
    assert_eq!(
        tries(&["trash", "~/open/a.txt"]).unwrap()["state"],
        "would wait for your person"
    );
    assert!(place.has("open/a.txt"));
    assert_eq!(no(tries(&["fly"])), "I do not know that command.");
    assert_eq!(
        no(tries(&["move", "~/open/a.txt"])),
        "Something is missing."
    );
    assert_eq!(place.ask(json!({ "get": "start" }))["asks"], json!([]));
}

#[test]
fn an_agent_only_has_its_commands() {
    let place = Place::new();
    let by = By {
        kind: Kind::Agent,
        name: "tidy".into(),
    };
    let caller = Caller {
        user: "alex".into(),
        by,
        via: None,
    };
    for request in [
        json!({ "get": "list", "path": "~" }),
        json!({ "do": "access", "path": "~", "may": "change" }),
    ] {
        assert!(no(answer(&place.keeper, &caller, &request)).contains("uses the commands"));
    }
}

#[test]
fn a_narrower_folder_stays_narrower_under_another_name() {
    let place = Place::new();
    place.put("open/private/a.txt", "a");
    place.put("wide/x", "");
    open_to(&place, "~/open", json!("change"));
    open_to(&place, "~/open/private", json!("look"));
    place.ask(json!({ "do": "rename", "path": "~/open/private", "name": "mine" }));
    let trash = |path: &str| place.agent("tidy", &["trash", path]);
    assert!(no(trash("~/open/mine/a.txt")).contains("only look"));
    // Also after a move, and when it comes back
    open_to(&place, "~/wide", json!("change"));
    place.ask(json!({ "do": "carry", "paths": ["~/open/mine"], "to": "~/wide", "move": true, "same": "both" }));
    assert!(no(trash("~/wide/mine/a.txt")).contains("only look"));
    place.undo();
    assert!(no(trash("~/open/mine/a.txt")).contains("only look"));
}

#[test]
fn an_agent_undoes_only_where_it_may_still_change() {
    let place = Place::new();
    open_to(&place, "~", json!("change"));
    let write = |name: &str| place.agent("tidy", &["write", name, "text"]).unwrap();
    for name in ["~/one.txt", "~/two.txt", "~/three.txt"] {
        write(name);
    }
    open_to(&place, "~", json!("look"));
    assert!(no(place.agent("tidy", &["undo"])).contains("only look"));
    open_to(&place, "~", Value::Null);
    assert!(no(place.agent("tidy", &["undo"])).contains("not open"));
    assert!(place.has("three.txt"));
    open_to(&place, "~", json!("ask"));
    let asked = place.agent("tidy", &["undo"]).unwrap();
    assert_eq!(asked["state"], "waits for your person");
    let ask = &place.ask(json!({ "get": "start" }))["asks"][0];
    assert_eq!(ask["title"], "take back: Made three.txt");
    assert_eq!(ask["rows"][0]["name"], "three.txt");
    assert!(place.has("three.txt"));
    let done = place.ask(json!({ "do": "answer", "id": asked["id"], "yes": true }));
    assert_eq!(done["undo"], false);
    assert!(!place.has("three.txt") && place.has("two.txt"));
}

#[test]
fn a_text_of_an_agent_has_an_end() {
    let place = Place::new();
    open_to(&place, "~", json!("ask"));
    let long = "x".repeat(400 * 1024 + 1);
    let answer = place.agent("tidy", &["write", "~/a.txt", &long]);
    assert!(no(answer).contains("too long"));
    place
        .agent("tidy", &["write", "~/a.txt", &long[1..]])
        .unwrap();
}

#[test]
fn one_agent_can_have_rules_of_its_own() {
    let place = Place::new();
    for path in ["docs/a.txt", "docs/private/b.txt", "photos/c.txt"] {
        place.put(path, "x");
    }
    let rule = |path: &str, agent: &str, may: &str| {
        place.ask(json!({ "do": "access", "path": path, "agent": agent, "may": may }));
    };
    let list = |agent: &str, path: &str| {
        let list = place.agent(agent, &["list", path])?;
        let items = list["items"].as_array().unwrap().iter();
        Ok::<_, plugin_kit::Refusal>(items.map(|i| i["name"].clone()).collect::<Vec<_>>())
    };
    rule("~/docs", "", "look");
    rule("~/docs", "tidy", "change");
    rule("~/photos", " tidy ", "look");
    assert_eq!(list("other", "~/docs").unwrap(), ["a.txt", "private"]);
    assert!(no(place.agent("other", &["trash", "~/docs/a.txt"])).contains("only look"));
    list("other", "~/photos").unwrap_err();
    assert_eq!(list("tidy", "~/photos").unwrap(), ["c.txt"]);

    // The nearest folder counts, for whoever it is, and one can be closed inside an open one
    rule("~/docs/private", "", "nothing");
    for agent in ["tidy", "other"] {
        assert_eq!(list(agent, "~/docs").unwrap(), ["a.txt"]);
        list(agent, "~/docs/private").unwrap_err();
        let found = place.agent(agent, &["find", "x", "~/docs"]).unwrap();
        assert!(!found.to_string().contains("private"), "{found}");
    }
    // Not with the folder around it either
    for words in [&["trash", "~/docs"][..], &["copy", "~/docs", "~/docs"]] {
        assert!(no(place.agent("tidy", words)).contains("not open to you"));
    }
    rule("~/docs/private", "tidy", "look");
    assert_eq!(list("tidy", "~/docs/private").unwrap(), ["b.txt"]);
    // One agent can be left out of what is open to all
    rule("~/docs", "nosy", "nothing");
    list("nosy", "~/docs").unwrap_err();

    // The page shows who may do something else here
    let one = place.ask(json!({ "get": "one", "path": "~/docs/a.txt" }));
    assert_eq!(one["agents"], "look");
    assert_eq!(one["some"], json!([["nosy", null], ["tidy", "change"]]));
    let start = place.ask(json!({ "get": "start" }));
    assert_eq!(start["known"], json!(["other", "tidy", "nosy"]));

    // Taking one rule away leaves the others
    place.ask(json!({ "do": "access", "path": "~/docs", "agent": "tidy", "may": null }));
    assert!(no(place.agent("tidy", &["trash", "~/docs/a.txt"])).contains("only look"));
    // Rules go along with their folder, each for itself
    rule("~/docs", "tidy", "change");
    place.ask(json!({ "do": "rename", "path": "~/docs", "name": "papers" }));
    list("nosy", "~/papers").unwrap_err();
    place.agent("tidy", &["trash", "~/papers/a.txt"]).unwrap();
}

#[test]
fn a_new_rule_takes_the_place_of_none() {
    let place = Place::new();
    place.dir("docs");
    let new = |agent: &str| json!({ "do": "access", "path": "~/docs", "agent": agent, "may": "look", "new": true });
    place.ask(json!({ "do": "access", "path": "~/docs", "agent": "", "may": "nothing" }));
    assert!(place.refused(new("")).contains("already"));
    place.ask(new("tidy"));
    assert!(place.refused(new("tidy")).contains("already"));
    assert!(place.refused(new(&"x".repeat(65))).contains("No agent"));
    let missing = json!({ "do": "access", "path": "~/none", "may": "look", "new": true });
    assert!(place.refused(missing).contains("There is no"));
    let open = &place.ask(json!({ "get": "start" }))["open"];
    assert_eq!(open[0]["may"], "nothing");
    assert_eq!(open.as_array().unwrap().len(), 2);
}

#[test]
fn a_very_long_folder_is_cut_for_an_agent() {
    let place = Place::new();
    let folder = place.dir("many");
    open_to(&place, "~/many", json!("look"));
    let fill = |from: usize, to: usize| {
        for n in from..to {
            fs::File::create(folder.join(n.to_string())).unwrap();
        }
        let list = place.agent("tidy", &["list", "~/many"]).unwrap();
        (
            list["items"].as_array().unwrap().len(),
            list["more"] == true,
        )
    };
    assert_eq!(fill(0, 5000), (5000, false));
    assert_eq!(fill(5000, 5002), (5000, true));
}

#[test]
fn there_are_only_so_many_rules_and_questions() {
    let place = Place::new();
    place.put("open/a.txt", "a");
    let rule = |n: usize| json!({ "do": "access", "path": "~/open", "agent": format!("a{n}"), "may": "ask" });
    for n in 0..200 {
        place.ask(rule(n));
    }
    place.refused(rule(200));
    // One that is there can still be changed
    place.ask(rule(7));
    let long =
        |n: usize| json!({ "do": "access", "path": "~/open", "agent": "x".repeat(n), "may": null });
    place.ask(long(64));
    assert!(place.refused(long(65)).contains("name like that"));

    for n in 0..20 {
        let name = format!("~/open/{n}.txt");
        place.agent("a1", &["write", &name, "x"]).unwrap();
    }
    place
        .agent("a1", &["write", "~/open/more.txt", "x"])
        .unwrap_err();
    // Another agent is not kept waiting by that
    place
        .agent("a2", &["write", "~/open/more.txt", "x"])
        .unwrap();
}

#[test]
fn a_person_can_try_what_an_agent_would_be_told() {
    let place = Place::new();
    let tried = |words: &[&str]| {
        place.refused(json!({ "get": "try", "command": { "words": words, "settings": {} } }))
    };
    assert!(tried(&["undo"]).contains("changed nothing yet"));
    assert!(tried(&["jump"]).contains("do not know"));
    place.put("many/x", "");
    open_to(&place, "~/many", json!("look"));
    for n in 0..201 {
        place.put(&format!("many/report-{n}"), "");
    }
    let found = place.agent("tidy", &["find", "report", "~/many"]).unwrap();
    assert_eq!(found["found"].as_array().unwrap().len(), 200);
}

#[test]
fn the_text_of_a_file_can_be_the_lines_below() {
    let place = Place::new();
    open_to(&place, "~", json!("change"));
    let write = |words: &[&str], body: &str| {
        let command = json!({ "words": words, "settings": {}, "body": body });
        let caller = Caller {
            user: "alex".into(),
            by: By {
                kind: Kind::Agent,
                name: "tidy".into(),
            },
            via: None,
        };
        answer(&place.keeper, &caller, &json!({ "command": command }))
    };
    write(&["write", "~/a.txt"], "one\ntwo\n").unwrap();
    assert_eq!(place.read("a.txt"), "one\ntwo\n");
    write(&["write", "~/a.txt", "three", "four"], "").unwrap();
    assert_eq!(place.read("a.txt"), "three four");
    write(&["write", "~/a.txt"], "").unwrap_err();
    assert_eq!(place.read("a.txt"), "three four");
}

//! What an agent may do without asking.

use super::{
    moves::{linked, two},
    *,
};

impl Place {
    fn start_with(&self, more: Value) -> String {
        let mut new = json!({ "do": "start", "text": "Hello", "folder": self.project });
        for (key, value) in more.as_object().unwrap() {
            new[key] = value.clone();
        }
        self.ok(new)["id"].as_str().unwrap().to_string()
    }

    /// The arguments that the program was started with the last time.
    fn last_args(&self) -> String {
        let args = self.file("args");
        let at = args.rfind("-p --output-format").unwrap();
        args[at..].to_string()
    }
}

#[test]
fn without_a_choice_everything_stays_as_it_was() {
    let place = Place::new();
    for (own_copy, rights, mode) in [(true, "edit", "acceptEdits"), (false, "ask", "default")] {
        let id = place.start("Hello", own_copy);
        assert_eq!(place.is(&id, "done")["rights"], rights);
        let args = place.last_args();
        assert!(
            args.contains(&format!("--permission-mode {mode}")),
            "{args}"
        );
        assert!(!args.contains("--tools"), "{args}");
    }
}

#[test]
fn an_agent_that_may_only_read_never_gets_to_do_more() {
    let place = Arc::new(Place::new());
    let id = place.start_with(json!({ "text": "wait", "rights": "read", "own_copy": true }));
    place.works(&id);
    let args = place.last_args();
    assert!(args.contains("--permission-mode default"));
    assert!(args.contains("--tools Read,Glob,Grep,WebFetch,WebSearch,AskUserQuestion"));
    assert!(args.contains("--strict-mcp-config"));
    assert!(args.contains("You may only read here"));
    // Not even with a yes from before
    let desk = place.office.desk(&id).unwrap();
    let make = json!({ "command": "make" });
    desk.lock().agent.grant("Bash", &make, false);
    for (tool, input) in [
        ("Bash", make),
        ("Write", json!({ "file_path": "a", "content": "b" })),
        ("mcp__other__do", json!({})),
    ] {
        let answer = place.wish(&id, tool, input).join().unwrap();
        assert_eq!(answer["behavior"], "deny", "{tool}");
    }
    assert_eq!(place.agent(&id)["asks"], json!([]), "nobody is asked");
    // The web is still asked for
    let waiting = place.wish(&id, "WebFetch", json!({ "url": "https://example.org" }));
    place.until(&id, "asking", |a| a["status"] == "blocked");
    place.ok(json!({ "do": "stop", "id": id }));
    waiting.join().unwrap();
    place.is(&id, "paused");
}

#[test]
fn a_person_changes_what_an_agent_may_do() {
    let place = Place::new();
    let id = place.start("Hello", false);
    place.is(&id, "done");
    let rights = |to: &str| json!({ "do": "rights", "id": id, "rights": to });
    place.refused(rights("everything"));
    place.refused(json!({ "do": "rights", "id": id }));
    let program = Caller {
        by: By {
            kind: Kind::Agent,
            name: "x".into(),
        },
        ..alex()
    };
    assert!(
        place
            .office
            .answer_request(&program, rights("edit"))
            .is_err()
    );
    // From another server only less
    let far = |request: Value| place.office.answer_request(&linked(true), request);
    assert!(far(rights("edit")).is_err());
    far(rights("read")).unwrap();
    // Saying the same again is not more
    far(rights("read")).unwrap();
    assert!(far(rights("ask")).is_err());
    assert_eq!(place.agent(&id)["rights"], "read");
    place.ok(rights("edit"));
    let lines = place.agent(&id)["log"].as_array().unwrap().len();
    place.ok(rights("edit"));
    assert_eq!(place.agent(&id)["log"].as_array().unwrap().len(), lines);
    place.ok(json!({ "do": "send", "id": id, "text": "Hello" }));
    place.until(&id, "done again", |_| place.texts(&id).len() == 4);
    assert!(place.last_args().contains("--permission-mode acceptEdits"));
}

#[test]
fn a_role_brings_what_its_agents_may_do() {
    let place = Place::new();
    let id = place.start_with(json!({ "role": "Reviewer" }));
    assert_eq!(place.is(&id, "done")["rights"], "read");
    let id = place.start_with(json!({ "role": "Reviewer", "rights": "ask" }));
    assert_eq!(place.is(&id, "done")["rights"], "ask");
    place.ok(json!({ "do": "role-save", "name": "Quick", "rights": "edit" }));
    place.refused(json!({ "do": "role-save", "name": "Quick", "rights": "all" }));
    let id = place.start_with(json!({ "role": "Quick" }));
    assert_eq!(place.is(&id, "done")["rights"], "edit");

    let quick = || {
        let everything = place.ok(json!({ "get": "everything" }));
        let roles = everything["roles"].as_array().unwrap().clone();
        roles.into_iter().find(|r| r["name"] == "Quick").unwrap()
    };
    place.ok(json!({ "do": "role-save", "was": "Quick", "name": "Quick", "text": "Be quick" }));
    assert_eq!(quick()["rights"], "edit");
    place.ok(json!({ "do": "role-save", "was": "Quick", "name": "Quick", "rights": null }));
    assert_eq!(quick()["rights"], Value::Null);
    place.ok(json!({ "do": "role-save", "was": "Quick", "name": "Quick", "rights": "edit" }));

    // An agent does not start one that may do more than usual
    let program = Caller {
        by: By {
            kind: Kind::Agent,
            name: "x".into(),
        },
        ..alex()
    };
    let new = json!({ "do": "start", "text": "Hello", "folder": place.project, "rights": "edit" });
    let answer = place.office.answer_request(&program, new).unwrap();
    let id = answer["id"].as_str().unwrap();
    assert_eq!(place.is(id, "done")["rights"], "ask");

    // Through the link nobody gets an agent that changes the project itself without asking
    let new = |more: &str| {
        let mut new = json!({ "do": "start", "text": "Hello", "folder": place.project });
        new[more] = if more == "role" { "Quick" } else { "edit" }.into();
        place.office.answer_request(&linked(true), new)
    };
    assert!(new("rights").is_err());
    let id = new("role").unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(place.is(&id, "done")["rights"], "ask");
}

#[test]
fn asking_before_each_change_ends_what_was_always_allowed() {
    let place = Place::new();
    let id = place.start("Hello", true);
    place.is(&id, "done");
    let desk = place.office.desk(&id).unwrap();
    let write = json!({ "file_path": "a", "content": "b" });
    desk.lock().agent.grant("Write", &write, false);
    place.ok(json!({ "do": "rights", "id": id, "rights": "ask" }));
    assert!(!desk.lock().agent.may("Write", &write));
    // More does not take anything away
    desk.lock().agent.grant("Write", &write, false);
    place.ok(json!({ "do": "rights", "id": id, "rights": "edit" }));
    assert!(desk.lock().agent.may("Write", &write));
}

#[test]
fn every_try_of_a_task_gets_the_permission_that_was_chosen() {
    let place = Place::new();
    let new = json!({
        "do": "start", "text": "Hello", "folder": place.project, "rights": "read",
        "tries": "claude-opus-5-6, claude-haiku-5-5",
    });
    let ids: Vec<String> = serde_json::from_value(place.ok(new)["ids"].clone()).unwrap();
    assert_eq!(ids.len(), 2);
    for id in &ids {
        assert_eq!(place.is(id, "done")["rights"], "read");
    }
}

#[test]
fn less_than_usual_moves_along_and_more_does_not() {
    let (main, nas) = two();
    for (here, there) in [("read", "read"), ("ask", "ask"), ("edit", "ask")] {
        let id = main.start("Hello", false);
        main.is(&id, "done");
        main.ok(json!({ "do": "rights", "id": id, "rights": here }));
        let new = main.move_to(&id, &nas);
        assert_eq!(nas.agent(&new)["rights"], there, "{here}");
    }
    // One with a branch of its own may do more, unless a person said less
    let id = main.start("Hello", true);
    main.is(&id, "done");
    main.ok(json!({ "do": "rights", "id": id, "rights": "ask" }));
    let new = main.move_to(&id, &nas);
    assert_eq!(nas.agent(&new)["rights"], "ask");
}

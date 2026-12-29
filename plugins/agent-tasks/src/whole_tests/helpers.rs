//! An agent with a helper on another server: two whole programs, with a test in between that
//! brings the requests over, or does not.

use std::{collections::HashSet, sync::Mutex};

use plugin_kit::{Program, Server, Via};

use super::{
    moves::{linked, two},
    *,
};
use crate::{
    helpers::{Missed, Reach, missed},
    local,
    office::message,
    record::{From, Job, Queued, Status},
    settings::{HELPER_ANSWER, LONGEST_MESSAGE, MOST_AGENTS, MOST_ASKED},
};

#[derive(Clone, Copy, PartialEq)]
enum Line {
    Good,
    /// Nothing arrives.
    Cut,
    /// What is asked is done, but the answer is lost.
    Deaf,
    /// The dashboard there answers, but it does not reach the program.
    Quiet,
    /// A person took nas off the dashboard.
    Unlinked,
}

/// The way from main to nas.
struct Way {
    nas: Mutex<Arc<Office>>,
    line: Mutex<Line>,
    asked: Mutex<Vec<Value>>,
}

/// The Agents plugin of the other server, by itself.
fn program(server: &str) -> Caller {
    Caller {
        by: By {
            kind: Kind::Plugin,
            name: "agent-tasks".into(),
        },
        via: Some(Via {
            server: server.into(),
            allow: false,
        }),
        ..alex()
    }
}

impl Reach for Way {
    fn servers(&self) -> Vec<Server> {
        let line = *self.line.lock().unwrap();
        if line == Line::Unlinked {
            return Vec::new();
        }
        vec![Server {
            name: "nas".into(),
            up: line != Line::Cut,
            allow: true,
        }]
    }

    fn ask(&self, server: &str, request: Value) -> Result<Value, Missed> {
        assert_eq!(server, "nas");
        self.asked.lock().unwrap().push(request.clone());
        let line = *self.line.lock().unwrap();
        if line == Line::Cut {
            return Err(Missed::Away);
        }
        if line == Line::Quiet {
            let refusal = plugin_kit::Refusal::new("Agents could not be reached.");
            return Err(missed(refusal.code("no_answer")));
        }
        let nas = self.nas.lock().unwrap().clone();
        let answer = nas.answer_request(&program("main"), request);
        match line {
            Line::Deaf => Err(Missed::Away),
            _ => answer.map_err(Missed::No),
        }
    }
}

struct Two {
    main: Place,
    nas: Place,
    way: Arc<Way>,
}

impl Two {
    fn new() -> Self {
        let (main, nas) = two();
        let way = Arc::new(Way {
            nas: Mutex::new(nas.office.clone()),
            line: Mutex::new(Line::Good),
            asked: Mutex::default(),
        });
        main.office.courier.reach_by(way.clone());
        Self { main, nas, way }
    }

    fn line(&self, line: Line) {
        *self.way.line.lock().unwrap() = line;
    }

    fn setup(&self) -> Value {
        json!({ "server": "nas", "folder": self.nas.project })
    }

    fn both(&self, id: &str) -> Value {
        let folder = &self.nas.project;
        json!({ "do": "both", "id": id, "server": "nas", "folder": folder })
    }

    /// An agent that is at work and has a helper.
    fn lead(&self) -> String {
        let id = self.main.start("Hello", true);
        self.main.is(&id, "done");
        self.main.ok(self.both(&id));
        self.main
            .ok(json!({ "do": "send", "id": id, "text": "wait" }));
        self.main.works(&id);
        id
    }

    fn give(&self, id: &str, text: &str) -> Result<String, String> {
        self.main.call(id, "ask_helper", json!({ "text": text }))
    }

    /// The program on main after a restart.
    fn again(&self) -> Place {
        let office = open(&self.main.office.files, &self.main.bin);
        office.courier.reach_by(self.way.clone());
        Place {
            office,
            bin: self.main.bin.clone(),
            project: self.main.project.clone(),
        }
    }

    fn asked(&self) -> usize {
        self.way.asked.lock().unwrap().len()
    }

    fn visit(&self) {
        self.main.office.visit_helpers(false, &HashSet::new());
    }

    /// The agents on nas that help.
    fn helpers(&self) -> Vec<String> {
        let all = self.nas.ok(json!({ "get": "everything" }));
        let all = all["agents"].as_array().unwrap().iter();
        all.filter(|a| !a["leads"].is_null())
            .map(|a| a["id"].as_str().unwrap().to_string())
            .collect()
    }

    fn helper(&self, id: &str) -> Value {
        self.main.agent(id)["helper"].clone()
    }

    /// Its work is brought to nas. Gives the helper's id there.
    fn hire(&self, id: &str, text: &str) -> String {
        self.give(id, text).unwrap();
        self.visit();
        self.helpers().pop().unwrap()
    }
}

fn near(value: &Value, wanted: f64) {
    let value = value.as_f64().unwrap();
    assert!((value - wanted).abs() < 1e-9, "{value} is not {wanted}");
}

#[test]
fn an_agent_asks_its_helper_and_goes_on_with_the_answer() {
    let two = Two::new();
    let id = two.main.start("Hello", true);
    let before = two.main.is(&id, "done");
    assert_eq!(before["helper"], json!(null));
    two.main.ok(two.both(&id));
    assert_eq!(two.main.agent(&id)["status"], "done");
    assert_eq!(two.helpers().len(), 0);
    two.main
        .ok(json!({ "do": "send", "id": id, "text": "wait" }));
    two.main.works(&id);
    let heard = two.main.file("prompts");
    assert!(heard.contains("You now have a helper: an agent on the server nas"));
    let tools = two.main.office.files.folder_of(&id).join("tools.json");
    let tools = fs::read_to_string(tools).unwrap();
    assert!(tools.contains(r#""MAINLIB_AGENT_HELPER":"nas""#), "{tools}");

    let plan = json!({ "steps": [{ "title": "Here" }, { "title": "There" }] });
    two.main.call(&id, "plan", plan).unwrap();
    let ask = |step: &str| {
        let input = json!({ "text": "Please write it", "step": step });
        two.main.call(&id, "ask_helper", input)
    };
    assert!(ask("s9").unwrap_err().contains("no step s9"));
    assert_eq!(two.helper(&id)["job"], json!(null));
    assert!(ask("s2").unwrap().contains("nas"));
    let agent = two.main.agent(&id);
    assert_eq!(agent["steps"][1]["on"], "nas");
    assert_eq!(agent["steps"][0]["on"], "");
    assert_eq!(agent["helper"]["job"]["step"], "s2");
    assert!(ask("s1").unwrap_err().contains("still works"));

    two.visit();
    let there = two.helpers().pop().unwrap();
    let helper = two.nas.is(&there, "done");
    assert_eq!(helper["title"], "Helper: Hello");
    assert_eq!(helper["leads"]["server"], "main");
    assert!(helper["branch"]["name"].is_string());
    assert_eq!(two.nas.texts(&there)[0], "Please write it");
    let heard = two.nas.file("prompts");
    assert!(heard.starts_with("You help \"Hello\", an agent on the server main."));
    let first = two.nas.ok(json!({ "get": "chat", "id": there }))["messages"][0].clone();
    assert_eq!(first["by"], "main");

    two.visit();
    let agent = two.main.agent(&id);
    assert_eq!(agent["helper"]["job"], json!(null));
    assert_eq!(agent["helper"]["seen"]["id"], there.as_str());
    assert_eq!(agent["helper"]["seen"]["status"], "done");
    assert_eq!(agent["helper"]["seen"]["files"][0]["path"], "new.txt");
    let words = agent["queue"][0]["text"].as_str().unwrap();
    assert!(
        words.starts_with("Your helper on nas answered:\n\n"),
        "{words}"
    );
    assert!(words.contains("Written"), "{words}");
    assert!(
        words.contains("differ from the project: new.txt."),
        "{words}"
    );
    assert!(words.contains("not from the person"), "{words}");
    near(&agent["spent"], 0.2);
    near(&agent["cost"], 0.1);

    // The answer starts the next run by itself, and is no message of a person
    for step in ["s1", "s2"] {
        let done = json!({ "step": step, "note": "ok" });
        two.main.call(&id, "step_done", done).unwrap();
    }
    two.main.go();
    two.main.until(&id, "done with the answer", |a| {
        a["status"] == "done" && a["queue"] == json!([])
    });
    let chat = two.main.ok(json!({ "get": "chat", "id": id }));
    assert_eq!(chat["messages"][4]["by"], "nas");
    assert_eq!(chat["messages"][5]["from"], "agent");

    // The next job goes to the same helper, which remembers
    two.main
        .ok(json!({ "do": "send", "id": id, "text": "wait" }));
    two.main.works(&id);
    assert_eq!(two.hire(&id, "And more"), there);
    two.nas.is(&there, "done");
    assert_eq!(two.nas.texts(&there)[2], "And more");
    assert!(two.nas.file("args").contains("--resume"));
    assert_eq!(two.nas.file("prompts").matches("You help").count(), 1);
}

#[test]
fn an_agent_whose_helper_works_is_not_done() {
    let two = Two::new();
    let id = two.lead();
    let there = two.hire(&id, "wait there");
    two.nas.works(&there);
    two.main.go();
    let agent = two.main.is(&id, "ready");
    assert_eq!(agent["helper"]["job"]["sent"], true);
    let merge = json!({ "do": "merge", "id": id });
    assert!(two.main.refused(merge).contains("has finished"));
    // Nothing is told before the helper is done
    two.visit();
    let seen = two.helper(&id)["seen"].clone();
    assert_eq!(seen["status"], "running");
    assert_eq!(two.main.agent(&id)["queue"], json!([]));
    two.nas.go();
    two.nas.is(&there, "done");
    two.visit();
    two.main.is(&id, "done");
    assert!(two.main.texts(&id)[4].contains("Waiting and done"));
}

#[test]
fn a_job_is_done_once_when_answers_are_lost() {
    let two = Two::new();
    let id = two.lead();
    two.line(Line::Cut);
    two.give(&id, "Say one").unwrap();
    two.visit();
    let helper = two.helper(&id);
    assert_eq!(
        (&helper["away"], &helper["job"]["sent"]),
        (&json!(true), &json!(false))
    );
    assert_eq!(two.helpers().len(), 0);

    two.line(Line::Deaf);
    two.visit();
    let there = two.helpers().pop().unwrap();
    two.nas.is(&there, "done");
    assert_eq!(two.helper(&id)["job"]["sent"], false);
    two.visit();
    // Also after the program there was started again
    let bin = &two.nas.bin;
    *two.way.nas.lock().unwrap() = open(&two.nas.office.files, bin);
    two.line(Line::Good);
    two.visit();
    let helper = two.helper(&id);
    assert_eq!(
        (&helper["away"], &helper["job"]),
        (&json!(false), &json!(null))
    );
    assert_eq!(two.nas.file("count").trim(), "1");
    assert_eq!(two.main.agent(&id)["queue"].as_array().unwrap().len(), 1);

    // The second job of the same helper too
    *two.way.nas.lock().unwrap() = two.nas.office.clone();
    two.line(Line::Deaf);
    two.give(&id, "Say two").unwrap();
    two.visit();
    two.nas.until(&there, "done again", |a| a["cost"] == 0.2);
    two.nas.is(&there, "done");
    two.visit();
    two.line(Line::Good);
    two.visit();
    assert_eq!(two.nas.file("count").trim(), "2");
    assert_eq!(two.main.agent(&id)["queue"].as_array().unwrap().len(), 2);
}

#[test]
fn a_program_that_starts_again_on_nas_is_waited_for() {
    let two = Two::new();
    let id = two.lead();
    two.line(Line::Quiet);
    two.give(&id, "Say one").unwrap();
    two.visit();
    let helper = two.helper(&id);
    assert_eq!(helper["away"], true);
    assert_eq!(helper["job"]["sent"], false);

    two.line(Line::Good);
    two.visit();
    let there = two.helpers().pop().unwrap();
    two.nas.is(&there, "done");
    // And so while it is asked how far it is
    two.line(Line::Quiet);
    two.visit();
    let helper = two.helper(&id);
    assert_eq!(helper["away"], true);
    assert_eq!(helper["job"]["sent"], true);
    two.line(Line::Good);
    two.visit();
    assert!(two.helper(&id)["job"].is_null());
    assert_eq!(two.helper(&id)["away"], false);

    // One without work is seldom looked at, until it cannot be reached
    two.line(Line::Quiet);
    two.visit();
    assert_eq!(two.helper(&id)["away"], false);
    two.main.office.visit_helpers(true, &HashSet::new());
    assert_eq!(two.helper(&id)["away"], true);
    two.line(Line::Good);
    two.visit();
    assert_eq!(two.helper(&id)["away"], false);
}

#[test]
fn what_waits_for_nas_outlives_a_restart_here() {
    let two = Two::new();
    let id = two.lead();
    two.line(Line::Cut);
    two.give(&id, "Say it").unwrap();
    two.main.go();
    two.main.is(&id, "ready");
    let again = two.again();
    again.office.revive();
    two.line(Line::Good);
    again.office.visit_helpers(false, &HashSet::new());
    let there = two.helpers().pop().unwrap();
    two.nas.is(&there, "done");
    again.office.visit_helpers(false, &HashSet::new());
    again.is(&id, "done");
    assert!(again.texts(&id)[4].contains("Hello there"));
}

#[test]
fn both_together_stay_within_the_limit() {
    let two = Two::new();
    let id = two.lead();
    // 0.10 are spent, and half of the rest is kept for the helper
    let lines = two.main.file("args");
    let last = lines.lines().rfind(|l| l.contains("--model")).unwrap();
    assert!(last.contains("--max-budget-usd 2.4500"), "{last}");
    let there = two.hire(&id, "wait there");
    near(&two.helper(&id)["limit"], 2.45);
    near(&two.nas.agent(&there)["limit"], 2.45);
    two.nas.works(&there);
    // What the helper may still spend is not there for the next run
    two.main.go();
    two.main.is(&id, "ready");
    let desk = two.main.office.desk(&id).unwrap();
    near(
        &json!(two.main.office.budget_beside_helper(&desk)),
        5.0 - 0.2 - 2.45,
    );
    two.nas.go();
    two.nas.is(&there, "done");
    two.visit();
    two.main.is(&id, "done");
    near(&two.main.agent(&id)["spent"], 0.3 + 0.1);
    near(
        &json!(two.main.office.budget_beside_helper(&desk)),
        4.6 / 2.0,
    );

    // Only what it may still spend is kept for its next job, and nothing for a free model
    let as_it_was = desk.lock().agent.helper.clone().unwrap();
    let budget_with = |model: &str| {
        let mut helper = as_it_was.clone();
        (helper.limit, helper.cost) = (1.1, 0.1);
        helper.job = Some(Job {
            name: "j1".into(),
            text: "More".into(),
            step: None,
            sent: true,
        });
        helper.with.model = model.into();
        desk.lock().agent.helper = Some(helper);
        json!(two.main.office.budget_beside_helper(&desk))
    };
    near(&budget_with(&as_it_was.with.model), 4.6 - 1.0);
    near(&budget_with(&format!("{}qwen", local::PREFIX)), 4.6);
    desk.lock().agent.helper = Some(as_it_was);

    // Nothing left is nothing for the helper
    two.main
        .ok(json!({ "do": "limits", "id": id, "limit": 0.41 }));
    two.main
        .ok(json!({ "do": "send", "id": id, "text": "wait" }));
    two.main.works(&id);
    let refused = two.give(&id, "More").unwrap_err();
    assert!(refused.contains("leaves nothing"), "{refused}");
    two.main.go();
    two.main.is(&id, "done");
    two.main
        .ok(json!({ "do": "limits", "id": id, "limit": 0.1 }));
    two.main.ok(json!({ "do": "send", "id": id, "text": "Hi" }));
    two.main.is(&id, "failed");
    let texts = two.main.texts(&id);
    assert!(texts.last().unwrap().contains("together with its helper"));
}

#[test]
fn an_agent_gives_its_helper_only_so_much_work() {
    let two = Two::new();
    let id = two.lead();
    assert!(two.give(&id, " ").unwrap_err().contains("say in text"));
    let desk = two.main.office.desk(&id).unwrap();
    let asked = |n: u32| desk.lock().agent.helper.as_mut().unwrap().asked = n;
    asked(MOST_ASKED);
    let longest = "x".repeat(LONGEST_MESSAGE);
    assert!(two.give(&id, &longest).unwrap_err().contains("20 times"));
    let longer = longest + "x";
    assert!(two.give(&id, &longer).unwrap_err().contains("too long"));
    asked(MOST_ASKED - 1);
    two.hire(&id, "Say it");
    assert_eq!(two.helper(&id)["asked"], MOST_ASKED);
    two.main.go();
    two.main.is(&id, "ready");
    // An answer does not count as a message of the person, that one does
    two.nas.is(&two.helpers()[0], "done");
    two.visit();
    two.main.is(&id, "done");
    assert_eq!(two.helper(&id)["asked"], MOST_ASKED);
    two.main.ok(json!({ "do": "send", "id": id, "text": "Hi" }));
    two.main.is(&id, "done");
    assert_eq!(two.helper(&id)["asked"], 0);
}

#[test]
fn a_helper_waits_for_people_like_any_agent() {
    let two = Two::new();
    let id = two.lead();
    let there = two.hire(&id, "wait there");
    two.nas.works(&there);
    let nas = &two.nas;
    thread::scope(|s| {
        let input = json!({ "tool_name": "Bash", "input": { "command": "make" } });
        let wish = s.spawn(|| nas.call(&there, "approve", input).unwrap());
        let agent = nas.until(&there, "asking", |a| a["status"] == "blocked");
        two.visit();
        let helper = two.helper(&id);
        assert_eq!(helper["seen"]["asks"], true);
        assert!(!helper["job"].is_null());
        // Its lead cannot allow anything, in no way
        let ask = agent["asks"][0]["id"].clone();
        let allow = json!({ "do": "allow", "id": there, "ask": ask, "how": "once" });
        let refused = nas.office.answer_request(&program("main"), allow.clone());
        assert!(refused.is_err());
        nas.ok(allow);
        assert!(wish.join().unwrap().contains(r#""behavior":"allow""#));
    });
    // Stopped by a person, it stays so, and its lead goes on waiting
    nas.ok(json!({ "do": "stop", "id": there }));
    nas.is(&there, "paused");
    two.visit();
    assert_eq!(two.helper(&id)["seen"]["status"], "paused");
    assert!(!two.helper(&id)["job"].is_null());
    nas.ok(json!({ "do": "continue", "id": there }));
    nas.is(&there, "done");
    two.visit();
    assert_eq!(two.helper(&id)["job"], json!(null));
}

#[test]
fn a_helper_that_fails_says_why() {
    let two = Two::new();
    let id = two.lead();
    let there = two.hire(&id, "fail");
    two.nas.is(&there, "failed");
    two.visit();
    let words = two.main.agent(&id)["queue"][0]["text"].to_string();
    assert!(words.contains("could not finish"), "{words}");
    assert!(words.contains("API Error: 401"), "{words}");
    // Asked again, it goes on
    two.hire(&id, "Say it");
    two.nas.is(&there, "done");

    // What cannot start there is told too, and the next job can work
    let desk = two.main.office.desk(&id).unwrap();
    two.visit();
    desk.lock().agent.helper.as_mut().unwrap().key = "other".into();
    desk.lock().agent.helper.as_mut().unwrap().started = false;
    desk.lock().agent.helper.as_mut().unwrap().folder = "/nowhere".into();
    two.give(&id, "Say it").unwrap();
    two.visit();
    let queue = two.main.agent(&id)["queue"].clone();
    let words = queue[2]["text"].as_str().unwrap();
    assert!(
        words.contains("could not take this: There is no such folder"),
        "{words}"
    );
    assert_eq!(two.helper(&id)["job"], json!(null));
}

#[test]
fn a_helper_that_was_removed_is_not_waited_for() {
    let two = Two::new();
    let id = two.lead();
    let there = two.hire(&id, "Say it");
    two.nas.is(&there, "done");
    two.nas.ok(json!({ "do": "remove", "id": there }));
    two.visit();
    let agent = two.main.agent(&id);
    let words = agent["queue"][0]["text"].as_str().unwrap();
    assert!(words.contains("was removed there"), "{words}");
    let new = two.hire(&id, "Say it again");
    assert_ne!(new, there);
    two.nas.is(&new, "done");
    two.visit();
    // The first one's cost counts as far as it was known
    near(&two.main.agent(&id)["helper"]["cost"], 0.2);
    two.nas.ok(json!({ "do": "remove", "id": new }));
    let key = two.helper(&id)["key"].clone();
    // Without a job nobody has to be told
    let waiting = two.main.agent(&id)["queue"].clone();
    two.visit();
    assert!(two.helper(&id)["started"].as_bool().unwrap());
    two.main.office.visit_helpers(true, &HashSet::new());
    let agent = two.main.agent(&id);
    assert_eq!(agent["helper"]["started"], false);
    assert_eq!(agent["helper"]["seen"], json!(null));
    // What nas still has under the old name is not about the next one
    assert_ne!(agent["helper"]["key"], key);
    assert_eq!(agent["queue"], waiting);
    near(&agent["helped"], 0.2);
    near(&agent["spent"], 0.3);
}

#[test]
fn taking_the_helper_away_stops_it_and_keeps_what_it_did() {
    let two = Two::new();
    let id = two.lead();
    let there = two.hire(&id, "wait there");
    two.nas.works(&there);
    two.main.go();
    two.main.is(&id, "ready");
    two.main.ok(json!({ "do": "both-end", "id": id }));
    assert_eq!(two.helper(&id)["ending"], true);
    two.visit();
    // Its run has to end first. Only then its cost is known
    assert_eq!(two.helper(&id)["ending"], true);
    two.nas.is(&there, "paused");
    two.visit();
    let agent = two.main.agent(&id);
    assert_eq!(agent["helper"], json!(null));
    near(&agent["helped"], 0.1);
    assert_eq!(agent["status"], "done");
    let chat = two.main.ok(json!({ "get": "chat", "id": id }));
    let last = chat["messages"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(
        (&last["by"], &last["parts"][0]["text"]),
        (&json!("nas"), &json!("Waiting"))
    );

    // There it is an agent like any other
    let helper = two.nas.is(&there, "paused");
    assert_eq!(helper["leads"], json!(null));
    assert!(PathBuf::from(helper["branch"]["tree"].as_str().unwrap()).exists());
    two.nas
        .ok(json!({ "do": "send", "id": there, "text": "Hi" }));
    two.nas.is(&there, "done");
    assert!(
        two.nas
            .file("prompts")
            .contains("You do not help \"Hello\"")
    );

    // The agent hears it once, and has no such tool
    two.main
        .ok(json!({ "do": "send", "id": id, "text": "wait" }));
    two.main.works(&id);
    assert!(two.give(&id, "x").unwrap_err().contains("no helper"));
    let heard = two.main.file("prompts");
    assert!(heard.contains("took your helper on nas away"));
    assert!(heard.contains("The last it said was:\n\nWaiting"));
    two.main.go();
    two.main.is(&id, "done");
    two.main.refused(json!({ "do": "both-end", "id": id }));
    // Another one can come
    two.main.ok(two.both(&id));
}

#[test]
fn a_helper_can_be_taken_away_while_nas_is_away() {
    let two = Two::new();
    let id = two.lead();
    let there = two.hire(&id, "wait there");
    two.nas.works(&there);
    // What was brought is not brought again, only looked at
    two.visit();
    assert_eq!(
        two.way.asked.lock().unwrap().last().unwrap()["get"],
        "helper"
    );
    let end = json!({ "do": "both-end", "id": id });
    two.line(Line::Cut);
    two.main.ok(end.clone());
    // A second click is not another wish
    two.main.ok(end.clone());
    two.visit();
    let helper = two.helper(&id);
    assert_eq!(
        (&helper["ending"], &helper["away"]),
        (&json!(true), &json!(true))
    );
    assert!(two.give(&id, "x").unwrap_err().contains("no helper"));
    // The answer gets lost, and the second one is the same
    two.line(Line::Deaf);
    two.visit();
    two.nas.is(&there, "paused");
    two.visit();
    assert_eq!(two.helper(&id)["away"], true);
    two.line(Line::Good);
    two.visit();
    assert_eq!(two.helper(&id), json!(null));
    assert!(two.main.texts(&id).contains(&"Waiting".to_string()));

    // If it never comes back, a person can give the helper up
    two.main.ok(two.both(&id));
    two.line(Line::Cut);
    two.give(&id, "Say it").unwrap();
    two.main.ok(end.clone());
    two.visit();
    two.main.ok(end);
    assert_eq!(two.helper(&id), json!(null));
}

#[test]
fn the_page_hears_of_a_helper_only_when_something_changed() {
    let two = Two::new();
    let id = two.lead();
    let there = two.hire(&id, "wait there");
    two.nas.works(&there);
    two.visit();
    let events = &two.main.office.events;
    let start = events.wait(0, Duration::ZERO)[0].seq;
    two.visit();
    assert_eq!(events.wait(start, Duration::ZERO).len(), 0);
    two.line(Line::Cut);
    two.visit();
    let new = events.wait(start, Duration::ZERO);
    assert!(new.iter().any(|e| e.data["helper"]["away"] == true));
}

#[test]
fn a_helper_that_never_worked_goes_without_a_word() {
    let two = Two::new();
    let id = two.main.start("Hello", true);
    two.main.is(&id, "done");
    two.main.ok(two.both(&id));
    let asked = two.way.asked.lock().unwrap().len();
    two.main.ok(json!({ "do": "both-end", "id": id }));
    assert_eq!(two.helper(&id), json!(null));
    assert_eq!(two.way.asked.lock().unwrap().len(), asked);
    two.main.ok(json!({ "do": "send", "id": id, "text": "Hi" }));
    two.main.is(&id, "done");
    assert!(!two.main.file("prompts").contains("helper"));
}

#[test]
fn a_new_agent_can_start_with_a_helper() {
    let two = Two::new();
    let new = |help: Value| json!({ "do": "start", "text": "wait", "folder": two.main.project, "help": help });
    let id = two.main.ok(new(two.setup()))["id"].clone();
    let id = id.as_str().unwrap();
    two.main.works(id);
    assert!(two.main.file("prompts").contains("You now have a helper"));
    let helper = two.helper(id);
    assert_eq!(helper["own_copy"], true);
    assert_eq!(helper["with"], two.main.agent(id)["with"]);
    assert_eq!(
        two.main.ok(json!({ "get": "everything" }))["helpers"][0]["name"],
        "nas"
    );

    let refused = |help: Value, words: &str| {
        let refused = two.main.refused(new(help));
        assert!(refused.contains(words), "{refused}");
    };
    refused(
        json!({ "server": "nas", "folder": "/nowhere" }),
        "no such folder",
    );
    refused(json!({ "server": "x", "folder": "/" }), "no server x");
    refused(json!({ "folder": "/" }), "which server");
    let with = |name: &str, value: Value| {
        let mut setup = two.setup();
        setup[name] = value;
        setup
    };
    refused(with("model", json!("dream")), "On nas: That model");
    refused(with("effort", json!("huge")), "effort");
    let bare = crate::testing::temp_dir();
    let plain = json!({ "server": "nas", "folder": bare, "own_copy": true });
    refused(plain, "no Git branch");
    let mut many = new(two.setup());
    many["tries"] = json!("opus,sonnet");
    assert!(two.main.refused(many).contains("Several tries"));
    let robot = Caller {
        by: By {
            kind: Kind::Agent,
            name: "x".into(),
        },
        ..alex()
    };
    for caller in [robot, linked(true)] {
        let refused = two
            .main
            .office
            .answer_request(&caller, new(two.setup()))
            .unwrap_err();
        assert!(refused.error.contains("person"), "{refused:?}");
        assert!(
            two.main
                .office
                .answer_request(&caller, two.both(id))
                .is_err()
        );
    }
    two.line(Line::Cut);
    refused(two.setup(), "does not answer");
    two.line(Line::Good);

    // A folder without Git is fine without a branch
    let plain = json!({ "server": "nas", "folder": bare, "model": "haiku", "effort": "low" });
    let id = two.main.ok(new(plain))["id"].clone();
    let helper = two.helper(id.as_str().unwrap());
    assert_eq!(helper["own_copy"], false);
    assert_eq!(helper["with"]["model"], "claude-haiku-5-5");
    assert_eq!(helper["with"]["effort"], "low");
    let agents = two.nas.ok(json!({ "get": "everything" }))["agents"].clone();
    assert_eq!(agents, json!([]));
}

#[test]
fn a_full_server_takes_no_helper() {
    let two = Two::new();
    let id = two.main.start("Hello", true);
    two.main.is(&id, "done");
    let one = two.nas.start("Hello", false);
    let one = two.nas.office.desk(&one).unwrap().lock().agent.clone();
    let more = (1..MOST_AGENTS).map(|n| crate::record::Agent {
        id: format!("a{n}"),
        queue: Vec::new(),
        ..one.clone()
    });
    two.nas.office.settle_in(more.collect());
    assert!(two.main.refused(two.both(&id)).contains("too many"));
}

#[test]
fn who_leads_or_helps_stays_and_is_not_one_of_several() {
    let two = Two::new();
    let id = two.lead();
    let there = two.hire(&id, "Say it");
    two.nas.is(&there, "done");
    assert!(two.main.refused(two.both(&id)).contains("on nas already"));
    two.main.go();
    two.main.is(&id, "ready");
    for (place, id, words) in [
        (&two.main, &id, "helper on nas"),
        (&two.nas, &there, "helper of Hello on main"),
    ] {
        let about = place.ok(json!({ "get": "moving", "id": id }));
        assert!(
            about["stops"]["error"].to_string().contains(words),
            "{about}"
        );
        let pack = json!({ "do": "move-pack", "id": id, "server": "x" });
        assert!(place.refused(pack).contains(words));
    }
    // Neither is one of several tries
    let new =
        json!({ "do": "start", "text": "Hi", "folder": two.main.project, "tries": "opus,haiku" });
    let tries = two.main.ok(new)["ids"].clone();
    let refused = two.main.refused(two.both(tries[0].as_str().unwrap()));
    assert!(refused.contains("several tries"));
    // A helper gets no helper
    let way = Way {
        nas: Mutex::new(two.main.office.clone()),
        line: Mutex::new(Line::Good),
        asked: Mutex::default(),
    };
    two.nas.office.courier.reach_by(Arc::new(way));
    let more = json!({ "do": "both", "id": there, "server": "nas", "folder": two.main.project });
    assert!(two.nas.refused(more).contains("helper of Hello already"));
}

#[test]
fn a_program_reaches_only_its_own_helpers() {
    let two = Two::new();
    let id = two.lead();
    two.hire(&id, "Say it");
    let key = two.helper(&id)["key"].clone();
    let nas = &two.nas.office;
    let look = json!({ "get": "helper", "key": key });
    assert!(nas.answer_request(&program("main"), look.clone()).is_ok());
    let refused = nas.answer_request(&program("other"), look.clone());
    assert_eq!(refused.unwrap_err().field.as_deref(), Some("key"));
    let mut near = program("main");
    near.via = None;
    assert!(nas.answer_request(&near, look.clone()).is_err());
    // A person has no use for these, and a program none for the others
    assert!(nas.answer_request(&alex(), look).is_err());
    for request in [
        json!({ "get": "everything" }),
        json!({ "command": "state" }),
        json!({ "do": "start", "text": "Hi", "folder": two.nas.project }),
        json!({ "do": "stop", "id": two.helpers()[0], "key": "k" }),
        json!({ "tile": "state" }),
        json!({ "do": "helper-ask", "key": "../k", "job": "j", "text": "x" }),
    ] {
        let refused = nas.answer_request(&program("main"), request.clone());
        assert!(refused.is_err(), "{request}");
    }
    assert_eq!(two.helpers().len(), 1);
}

#[test]
fn a_job_that_cannot_be_right_starts_no_helper() {
    let two = Two::new();
    let ask = |job: &str, text: &str, known: bool| {
        let request = json!({
            "do": "helper-ask", "key": "k", "job": job, "text": text, "known": known,
            "title": "Big", "folder": two.nas.project, "own_copy": false, "model": "haiku",
            "effort": "low", "limit": 1.0, "minutes": 5,
        });
        two.nas.office.answer_request(&program("main"), request)
    };
    let longest = "x".repeat(LONGEST_MESSAGE);
    for (job, text, known, field) in [
        ("j", " ", false, "text"),
        ("j", &format!("{longest}x"), false, "text"),
        ("", "x", false, "job"),
        // The one it knows was removed
        ("j", "x", true, "key"),
    ] {
        let refused = ask(job, text, known).unwrap_err();
        assert_eq!(refused.field.as_deref(), Some(field), "{}", refused.error);
    }
    assert_eq!(two.helpers().len(), 0);
    ask("j", &longest, false).unwrap();
    assert_eq!(two.helpers().len(), 1);
}

#[test]
fn another_server_cannot_give_a_helper_more_than_usual() {
    let two = Two::new();
    let ask = |job: &str| {
        let request = json!({
            "do": "helper-ask", "key": "k", "job": job, "text": "Say it", "title": "Big",
            "folder": two.nas.project, "own_copy": false, "model": "haiku", "effort": "low",
            "limit": 900.0, "minutes": 900,
        });
        let answer = two.nas.office.answer_request(&program("main"), request);
        let id = answer.unwrap()["id"].as_str().unwrap().to_string();
        two.nas.is(&id, "done")
    };
    let first = ask("one");
    near(&first["limit"], 5.0);
    assert_eq!(first["minutes"], 60);
    assert_eq!(first["branch"], json!(null));
    near(&ask("two")["limit"], 5.1);
}

#[test]
fn a_very_long_answer_is_cut() {
    let two = Two::new();
    let id = two.lead();
    let there = two.hire(&id, "Say it");
    two.nas.is(&there, "done");
    let agent = two.nas.office.desk(&there).unwrap().lock().agent.clone();
    let long = format!("Begin{}End", "é".repeat(HELPER_ANSWER));
    let long = crate::office::message(crate::record::From::Agent, &long);
    two.nas.office.say(&agent, &long);
    two.visit();
    let queue = two.main.agent(&id)["queue"].clone();
    let words = queue[0]["text"].as_str().unwrap();
    // The end matters most
    assert!(words.contains("The beginning is left out") && !words.contains("Begin"));
    assert!(words.contains("éEnd"), "{words}");
    let count = words.matches('é').count();
    assert!((HELPER_ANSWER - 100..HELPER_ANSWER).contains(&count));
}

#[test]
fn removing_the_agent_lets_its_helper_go() {
    let two = Two::new();
    let id = two.lead();
    let there = two.hire(&id, "wait there");
    two.nas.works(&there);
    two.main.go();
    two.main.is(&id, "ready");
    // It hears that also when nas was away, and this program started again
    two.line(Line::Cut);
    two.main.ok(json!({ "do": "remove", "id": id }));
    two.visit();
    let again = two.again();
    two.line(Line::Good);
    let visit = || again.office.visit_helpers(false, &HashSet::new());
    visit();
    let helper = two.nas.is(&there, "paused");
    assert_eq!(helper["title"], "Helper: Hello");
    assert!(!helper["leads"].is_null());
    visit();
    assert!(two.nas.agent(&there)["leads"].is_null());
    let asked = two.asked();
    visit();
    assert_eq!(two.asked(), asked);
}

#[test]
fn a_helper_that_was_given_up_still_hears_it() {
    let two = Two::new();
    let id = two.lead();
    let there = two.hire(&id, "Say it");
    two.nas.is(&there, "done");
    two.line(Line::Cut);
    let end = json!({ "do": "both-end", "id": id });
    two.main.ok(end.clone());
    assert!(
        two.main
            .office
            .visit_helpers(false, &HashSet::new())
            .contains("nas")
    );
    two.main.ok(end);
    two.line(Line::Good);
    // Not in a round that leaves nas alone
    let nas = HashSet::from(["nas".to_string()]);
    assert!(two.main.office.visit_helpers(false, &nas).is_empty());
    assert!(!two.nas.agent(&there)["leads"].is_null());
    two.visit();
    assert!(two.nas.agent(&there)["leads"].is_null());
}

#[test]
fn a_helper_whose_first_answer_was_lost_hears_that_it_is_given_up() {
    let two = Two::new();
    let id = two.lead();
    two.line(Line::Deaf);
    let there = two.hire(&id, "wait there");
    two.nas.works(&there);
    assert_eq!(two.helper(&id)["started"], false);
    let end = json!({ "do": "both-end", "id": id });
    two.main.ok(end.clone());
    two.main.ok(end);
    assert_eq!(two.helper(&id), json!(null));
    // Nobody asks a server that is not on the dashboard any more
    two.line(Line::Unlinked);
    let asked = two.asked();
    two.visit();
    assert_eq!(two.asked(), asked);
    two.line(Line::Good);
    two.visit();
    two.nas.is(&there, "paused");
}

#[test]
fn an_old_answer_is_not_taken_for_a_new_one() {
    let two = Two::new();
    let id = two.lead();
    let there = two.hire(&id, "Say one");
    two.nas.is(&there, "done");
    two.visit();
    // Taken away before nas has heard of the next job
    two.line(Line::Cut);
    two.give(&id, "Say two").unwrap();
    two.main.ok(json!({ "do": "both-end", "id": id }));
    two.line(Line::Good);
    two.visit();
    let agent = two.main.agent(&id);
    assert_eq!(agent["helper"], json!(null));
    let news = agent["helper_news"].as_str().unwrap();
    assert!(
        news.contains("nothing yet of what you asked last"),
        "{news}"
    );
    assert!(!news.contains("Hello there"));

    // With another one, it hears of both
    two.main.ok(two.both(&id));
    let news = two.main.agent(&id)["helper_news"].to_string();
    assert!(news.contains("Work alone now") && news.contains("You now have a helper"));
    // One that it never heard of is not mentioned
    two.main.ok(json!({ "do": "both-end", "id": id }));
    let news = two.main.agent(&id)["helper_news"].to_string();
    assert!(news.contains("Work alone now") && !news.contains("You now have"));
}

#[test]
fn work_that_a_person_took_out_of_the_queue_is_not_called_done() {
    for how in ["unqueue", "clear"] {
        let two = Two::new();
        let id = two.lead();
        let there = two.hire(&id, "Say one");
        two.nas.is(&there, "done");
        two.visit();
        // A person there keeps it busy
        two.nas
            .ok(json!({ "do": "send", "id": there, "text": "wait" }));
        two.nas.works(&there);
        two.give(&id, "Say two").unwrap();
        two.visit();
        let item = two.nas.agent(&there)["queue"][0]["id"].clone();
        two.nas.ok(json!({ "do": how, "id": there, "item": item }));
        two.nas.go();
        two.nas.is(&there, "done");
        two.visit();
        let queue = two.main.agent(&id)["queue"].clone();
        let words = queue[1]["text"].as_str().unwrap();
        assert!(words.contains("out of the queue"), "{how}: {words}");
        // The next one is done again
        two.give(&id, "Say three").unwrap();
        two.visit();
        two.nas.is(&there, "done");
        two.visit();
        let queue = two.main.agent(&id)["queue"].clone();
        let words = queue[2]["text"].as_str().unwrap();
        assert!(words.contains("Hello there"), "{words}");
    }
}

#[test]
fn a_helper_is_done_only_when_nothing_is_left_to_do() {
    let two = Two::new();
    let id = two.lead();
    let there = two.hire(&id, "Say it");
    two.nas.is(&there, "done");
    let look = json!({ "get": "helper", "key": two.helper(&id)["key"] });
    let desk = two.nas.office.desk(&there).unwrap();
    let open_with = |status: Status, busy: bool, waits: bool| {
        {
            let mut state = desk.lock();
            (state.agent.status, state.busy) = (status, busy);
            state.agent.queue.clear();
            if waits {
                let next = Queued {
                    id: "m1".into(),
                    text: "Next".into(),
                    with: state.agent.with.clone(),
                    answer: false,
                    auto: false,
                    same: false,
                    by: String::new(),
                };
                state.agent.queue.push(next);
            }
        }
        let answer = two
            .nas
            .office
            .answer_request(&program("main"), look.clone());
        answer.unwrap()["open"] == true
    };
    assert!(!open_with(Status::Done, false, false));
    assert!(open_with(Status::Done, true, false));
    assert!(open_with(Status::Done, false, true));
    assert!(open_with(Status::Paused, false, false));
    // What waits behind a failure waits for a person
    assert!(!open_with(Status::Failed, false, true));
    assert!(!open_with(Status::Failed, false, false));
}

#[test]
fn work_in_the_queue_there_has_no_words_yet() {
    let two = Two::new();
    let id = two.lead();
    let there = two.hire(&id, "Say one");
    two.nas.is(&there, "done");
    two.visit();
    two.nas
        .ok(json!({ "do": "send", "id": there, "text": "wait" }));
    two.nas.works(&there);
    two.give(&id, "Say two").unwrap();
    two.visit();
    two.main.ok(json!({ "do": "both-end", "id": id }));
    two.visit();
    two.nas.is(&there, "paused");
    two.visit();
    let news = two.main.agent(&id)["helper_news"].to_string();
    assert!(
        news.contains("nothing yet of what you asked last"),
        "{news}"
    );
}

#[test]
fn only_what_comes_after_the_last_tool_goes_back() {
    let two = Two::new();
    let id = two.lead();
    let there = two.hire(&id, "Say several things");
    two.nas.is(&there, "done");
    two.visit();
    let queue = two.main.agent(&id)["queue"].clone();
    let words = queue[0]["text"].as_str().unwrap();
    assert!(words.contains(":\n\nThree"), "{words}");
    assert!(!words.contains("Two"), "{words}");
}

#[test]
fn what_it_said_before_it_was_asked_is_no_answer() {
    let two = Two::new();
    let id = two.lead();
    let there = two.hire(&id, "Say it");
    two.nas.is(&there, "done");
    let look = json!({ "get": "helper", "key": two.helper(&id)["key"] });
    let says = || {
        let answer = two
            .nas
            .office
            .answer_request(&program("main"), look.clone());
        answer.unwrap()["text"].clone()
    };
    assert_eq!(says(), "Hello there");
    let mut next = message(From::Person, "Say more");
    next.by = "main".into();
    let desk = two.nas.office.desk(&there).unwrap();
    two.nas.office.say(&desk.lock().agent, &next);
    assert_eq!(says(), "");
}

#[test]
fn a_step_that_the_helper_does_stays_in_a_new_plan() {
    let two = Two::new();
    let id = two.lead();
    let plan = |titles: &[&str]| {
        let steps: Vec<_> = titles.iter().map(|t| json!({ "title": t })).collect();
        two.main
            .call(&id, "plan", json!({ "steps": steps }))
            .unwrap()
    };
    plan(&["Here", "There"]);
    let step = two.main.agent(&id)["steps"][1]["id"].clone();
    let ask = json!({ "text": "Say it", "step": step });
    two.main.call(&id, "ask_helper", ask).unwrap();
    plan(&["Here", "There", "Then"]);
    let steps = two.main.agent(&id)["steps"].clone();
    assert_eq!(steps.as_array().unwrap().len(), 3);
    let given = steps.as_array().unwrap().iter().find(|s| s["id"] == step);
    assert_eq!(given.unwrap()["on"], "nas");
}

#[test]
fn an_agent_that_waited_ends_like_any_other() {
    let two = Two::new();
    let id = two.main.start("Hello", true);
    two.main.is(&id, "done");
    two.main.ok(two.both(&id));
    two.main
        .ok(json!({ "do": "send", "id": id, "text": "wait" }));
    two.main.works(&id);
    let there = two.hire(&id, "Say it");
    let tree = two.main.agent(&id)["branch"]["tree"].clone();
    fs::write(PathBuf::from(tree.as_str().unwrap()).join("new.txt"), "x").unwrap();
    two.main.go();
    two.main.is(&id, "ready");
    two.nas.is(&there, "done");
    assert_eq!(two.main.agent(&id)["branch"]["commits"], 0);
    two.main.ok(json!({ "do": "both-end", "id": id }));
    two.visit();
    let agent = two.main.agent(&id);
    assert_eq!(agent["status"], "done");
    assert_eq!(agent["branch"]["commits"], 1);
}

#[test]
fn try_again_and_the_reason_of_a_failure_are_about_the_agent() {
    let two = Two::new();
    let id = two.lead();
    let there = two.hire(&id, "wait there");
    two.nas.works(&there);
    two.main
        .ok(json!({ "do": "send", "id": id, "text": "fail" }));
    two.main.go();
    two.main.is(&id, "failed");
    let tile = || {
        let tile = two
            .main
            .ok(json!({ "get": "tile", "tile": "state", "settings": {} }));
        tile["tasks"][0].clone()
    };
    two.main.ok(json!({ "do": "both-end", "id": id }));
    two.visit();
    two.nas.is(&there, "paused");
    two.visit();
    assert_eq!(two.helper(&id), json!(null));
    assert!(
        tile()["text"].as_str().unwrap().contains("401"),
        "{}",
        tile()
    );
    two.main.ok(json!({ "do": "again", "id": id }));
    two.main.is(&id, "failed");
    assert!(two.main.file("prompts").trim_end().ends_with("\nfail"));
}

#[test]
fn a_tile_says_what_the_helper_does() {
    let two = Two::new();
    let id = two.lead();
    let there = two.hire(&id, "wait there");
    two.nas.works(&there);
    two.main.go();
    two.main.is(&id, "ready");
    let tile = || {
        let tile = two
            .main
            .ok(json!({ "get": "tile", "tile": "state", "settings": {} }));
        let task = &tile["tasks"][0];
        format!("{} {}", task["status"], task["text"]).replace('"', "")
    };
    two.visit();
    assert_eq!(tile(), "running Its helper on nas works");
    // One without a helper just waits, with steps left
    let other = two.nas.start("wait", true);
    two.nas.works(&other);
    let plan = json!({ "steps": [{ "title": "Later" }] });
    two.nas.call(&other, "plan", plan).unwrap();
    two.nas.ok(json!({ "do": "stop", "id": other }));
    two.nas.is(&other, "paused");
    let there_says = || {
        let tile = two
            .nas
            .ok(json!({ "get": "tile", "tile": "state", "settings": {} }));
        let tasks = tile["tasks"].as_array().unwrap().clone();
        let task = tasks.into_iter().find(|t| t["open"] == *other).unwrap();
        format!("{} {}", task["status"], task["text"]).replace('"', "")
    };
    assert_eq!(there_says(), "queued Paused");
    two.nas
        .ok(json!({ "do": "send", "id": other, "text": "Hi" }));
    two.nas.is(&other, "ready");
    assert_eq!(there_says(), "queued Ready for your next message");
    two.nas.ok(json!({ "do": "stop", "id": there }));
    two.nas.is(&there, "paused");
    two.visit();
    assert_eq!(tile(), "blocked Its helper on nas needs you");
    two.line(Line::Cut);
    two.visit();
    assert_eq!(tile(), "running Its helper on nas does not answer");
    two.main.ok(json!({ "do": "both-end", "id": id }));
    two.main.ok(json!({ "do": "both-end", "id": id }));
    assert!(tile().starts_with("done"), "{}", tile());
}

#[test]
fn a_helper_is_no_reason_for_the_buttons_that_send_by_themselves() {
    let two = Two::new();
    two.nas
        .ok(json!({ "do": "button-save", "name": "Test", "text": "Test it", "auto": true }));
    let id = two.lead();
    let there = two.hire(&id, "write it");
    two.nas.is(&there, "done");
    assert_eq!(two.nas.texts(&there).len(), 2);
    let own = two.nas.start("write it", true);
    two.nas
        .until(&own, "tested", |_| two.nas.texts(&own).len() == 4);
}

#[test]
fn the_dashboard_gets_the_link_and_may_pass_on_programs() {
    let two = Two::new();
    let api = crate::api::Api(two.main.office.clone());
    let link = &two.main.office.courier.dashboard;
    assert!(std::ptr::eq(Program::link(&api).unwrap(), link));
    assert!(api.is_open_to_programs());
}

#[test]
fn the_courier_works_by_itself() {
    let two = Two::new();
    let events = &two.main.office.events;
    let start = events.wait(0, Duration::ZERO)[0].seq;
    two.main.office.look_after_helpers();
    let id = two.lead();
    two.give(&id, "Say it").unwrap();
    two.main.until(&id, "answered", |a| {
        a["queue"][0]["text"].to_string().contains("Hello there")
    });
    let new = events.wait(start, Duration::from_secs(1));
    // The page hears that there is a server for helpers
    let again = new.iter().filter(|e| e.kind == "again").count();
    assert_eq!(again, 1);
}

#[test]
fn a_helper_only_reads_for_as_long_as_its_lead_does() {
    let two = Two::new();
    let id = two.lead();
    let rights = |to: &str| {
        two.main
            .ok(json!({ "do": "rights", "id": id, "rights": to }))
    };
    rights("read");
    let there = two.hire(&id, "Look at this");
    assert_eq!(two.nas.is(&there, "done")["rights"], "read");
    two.visit();
    rights("edit");
    assert_eq!(two.hire(&id, "Write it"), there);
    let done = |a: &Value| a["status"] == "done" && a["tokens"]["input"] == 200;
    assert_eq!(two.nas.until(&there, "done again", done)["rights"], "edit");
}

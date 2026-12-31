//! Plans, questions and steps, with a stand-in for Claude of their own.

use super::*;

fn start() -> Server {
    let server = Server::start();
    script(&server.tools.join("usual"), include_str!("../stand-in.sh"));
    script(&server.tools.join("ai-box"), include_str!("planning.sh"));
    server
}

impl Server {
    fn last_told(&self) -> Value {
        let told = self.read("told");
        serde_json::from_str(told.lines().last().unwrap()).unwrap()
    }

    /// What Claude Code was answered.
    fn answered(&self) -> Value {
        wait_for("an answer", || {
            self.read("told").contains("control_response")
        });
        self.last_told()["response"]["response"].clone()
    }
}

#[test]
fn nothing_is_changed_before_the_plan_has_a_yes() {
    let server = start();
    server.good(json!({ "do": "choose", "id": "site", "plan": true }));
    assert_eq!(server.site()["plan"], true);
    server.good(json!({ "do": "start", "id": "site", "text": "write" }));
    server.until("open");
    assert!(server.read("told").contains(r#""mode":"plan""#));
    assert!(
        server
            .read("words")
            .contains("--permission-prompt-tool stdio")
    );
    let no = server.answered();
    assert_eq!(no["behavior"], "deny");
    assert!(no["message"].as_str().unwrap().contains("ExitPlanMode"));
    // Looking around is part of planning
    server.say("read");
    server.until("open");
    assert_eq!(
        server.answered(),
        json!({ "behavior": "allow", "updatedInput": { "url": "b" } })
    );
    // Without a plan, the walls of the box are enough
    // An agent may ask for a plan, but not go without one
    let by = By {
        kind: Kind::Agent,
        name: "helper".into(),
    };
    let agent = Caller {
        by,
        ..Caller::person("alex")
    };
    let choose = |on: bool| {
        let request = json!({ "do": "choose", "id": "site", "plan": on });
        Api(server.boxes.clone()).answer(&agent, request)
    };
    assert!(choose(true).is_ok());
    let refused = choose(false).unwrap_err();
    assert_eq!(refused.code.as_deref(), Some("only_people"));
    assert_eq!(server.site()["plan"], true);
    server.good(json!({ "do": "choose", "id": "site", "plan": false }));
    server.say("write");
    server.until("open");
    assert_eq!(server.answered()["behavior"], "allow");
}

#[test]
fn a_person_says_yes_or_no_to_a_plan() {
    let server = start();
    server.good(json!({ "do": "start", "id": "site", "text": "plan-it" }));
    server.until("asks");
    let entry = server.chat()[1].clone();
    assert_eq!(
        entry,
        json!({ "kind": "plan", "text": "# First this", "answer": null, "words": "", "over": false })
    );
    let answer = |n: u64, yes: bool, text: &str| json!({ "do": "plan", "id": "site", "n": n, "yes": yes, "text": text });
    let by = By {
        kind: Kind::Agent,
        name: "x".into(),
    };
    let agent = Caller {
        by,
        ..Caller::person("alex")
    };
    let refused = Api(server.boxes.clone())
        .answer(&agent, answer(1, true, ""))
        .unwrap_err();
    assert_eq!(refused.code.as_deref(), Some("only_people"));
    assert_eq!(server.bad(answer(0, true, "")), "This question is over.");
    assert!(
        server
            .bad(answer(1, false, &"x".repeat(20_001)))
            .contains("too long")
    );
    // It still waits after all of that
    assert_eq!(server.site()["state"], "asks");
    server.good(answer(1, false, " smaller "));
    server.until("open");
    let no = server.answered();
    assert_eq!(no["behavior"], "deny");
    assert!(
        no["message"]
            .as_str()
            .unwrap()
            .ends_with("They said: smaller")
    );
    assert_eq!(server.chat()[1]["answer"], false);
    assert_eq!(server.chat()[1]["words"], "smaller");
    assert_eq!(server.bad(answer(1, true, "")), "This question is over.");

    server.say("plan-it");
    server.until("asks");
    server.good(answer(3, true, "with tests"));
    server.until("open");
    let yes = server.answered();
    assert_eq!(yes["behavior"], "allow");
    assert_eq!(
        yes["updatedInput"]["plan"],
        "# First this\n\nThe user adds: with tests"
    );
}

#[test]
fn questions_are_answered_one_by_one_or_skipped() {
    let server = start();
    server.good(json!({ "do": "start", "id": "site", "text": "ask-me" }));
    server.until("asks");
    let entry = server.chat()[1].clone();
    assert_eq!(entry["questions"][0]["text"], "Which one?");
    assert_eq!(
        entry["questions"][0]["offers"],
        json!([{ "label": "Red", "about": "warm" }])
    );
    assert_eq!(entry["questions"][1]["many"], true);
    let answer =
        |n: u64, answers: Value| json!({ "do": "reply", "id": "site", "n": n, "answers": answers });
    for few in [json!(["Red"]), json!(["Red", " "])] {
        assert!(server.bad(answer(1, few)).contains("every question"));
    }
    server.good(answer(1, json!(["Red", "a, b"])));
    server.until("open");
    // Under the exact words of the question, or Claude Code would not find it
    assert_eq!(
        server.answered()["updatedInput"]["answers"],
        json!({ "Which  one?": "Red", "More?": "a, b" })
    );
    assert_eq!(server.chat()[1]["answers"], json!(["Red", "a, b"]));

    server.say("ask-me");
    server.until("asks");
    server.good(answer(3, json!([])));
    server.until("open");
    assert_eq!(server.answered()["behavior"], "deny");
    // Stopping leaves nothing that waits
    server.say("ask-me");
    server.until("asks");
    server.good(json!({ "do": "stop", "id": "site" }));
    server.until("open");
    assert_eq!(server.chat()[5]["over"], true);
    assert_eq!(server.bad(answer(5, json!([]))), "This question is over.");
}

#[test]
fn the_steps_stay_with_their_chat() {
    let server = start();
    server.good(json!({ "do": "start", "id": "site", "text": "steps" }));
    server.until("open");
    let steps = json!([{ "id": "1", "text": "Look", "stage": "now" }, { "id": "2", "text": "Build", "stage": "open" }]);
    assert_eq!(server.site()["steps"], steps);
    server.good(json!({ "do": "start", "id": "site", "over": true }));
    assert_eq!(server.site()["steps"], json!([]));
    server.good(json!({ "do": "goon", "id": "site", "chat": 0, "over": true }));
    assert_eq!(server.site()["steps"], steps);
}

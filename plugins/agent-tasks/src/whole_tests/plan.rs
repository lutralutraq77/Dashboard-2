//! Agents that work with the person's Claude plan, and what the page hears about its limits.

use super::*;
use crate::{
    files::{Account, now},
    plan::Plan,
    settings::PLAN_IN_USE,
};

/// Stands in front of the other stand-in: it is signed in as `signed` says, tells the limits in
/// `limits`, and begins a run with the account in `source`.
const SIGNED: &str = r##"#!/bin/bash
here="$(dirname "$0")"
case "$*" in
  "auth status") echo x >>"$here/looked"; cat "$here/signed" ;;
  *--input-format*)
    echo "$*" >"$here/question"
    read -r line; echo "$line" >>"$here/question"
    # The real one gives up when nobody listens any more, and with this one set it never asks
    read -r -t 0.2 more
    [ $? -gt 128 ] && [ -z "$CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC" ] && cat "$here/limits"
    read -r more; echo ended >>"$here/ended" ;;
  *)
    echo '{"type":"system","subtype":"init","apiKeySource":"'"$(cat "$here/source")"'"}'
    exec "$here/claude-that-works" "$@" ;;
esac
"##;

fn limits(five: f64, week: f64) -> String {
    let window =
        |used: f64| json!({ "utilization": used, "resets_at": "2027-01-03T09:00:00+00:00" });
    let said = json!({ "rate_limits": { "five_hour": window(five), "seven_day": window(week) } });
    let answer = json!({ "subtype": "success", "request_id": "q", "response": said });
    format!(
        "not json\n{}\n",
        json!({ "type": "control_response", "response": answer })
    )
}

pub const IN: &str = r#"{"loggedIn":true,"authMethod":"claude.ai","subscriptionType":"max","planTier":"max_5x","email":"alex@example.org"}"#;
const OUT: &str = r#"{"loggedIn":false,"authMethod":"none"}"#;

impl Place {
    /// A place where nobody has an API key, and Claude's program is signed in like this.
    pub fn signed(how: &str) -> Self {
        let place = Self::new();
        let program = place.bin.join("claude");
        fs::rename(&program, place.bin.join("claude-that-works")).unwrap();
        fs::write(&program, SIGNED).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        place.says("signed", how);
        place.says("limits", &limits(42.0, 18.0));
        place.says("source", "none");
        place.ok(json!({ "do": "key", "key": "" }));
        place
    }

    pub fn says(&self, file: &str, text: &str) {
        fs::write(self.bin.join(file), text).unwrap();
    }

    fn account(&self) -> Value {
        self.ok(json!({ "get": "everything" }))["account"].clone()
    }

    fn looked(&self) -> usize {
        self.file("looked").lines().count()
    }

    fn try_to_start(&self) -> Value {
        self.ask(json!({ "do": "start", "text": "Hello", "folder": self.project }))
    }
}

const KEY: &str = concat!("sk-ant", "-a-key-for-tests");

#[test]
fn an_agent_works_with_the_plan_and_no_key() {
    let place = Place::signed(IN);
    assert_eq!(place.ok(json!({ "get": "everything" }))["key"], false);
    place.office.read_plan();
    let all = place.ok(json!({ "get": "everything" }));
    assert_eq!(all["key"], true);
    let account = &all["account"];
    assert_eq!(account["uses"], "plan");
    assert_eq!(account["plan"]["name"], "Max 5x");
    let read = &account["plan"]["limits"];
    assert_eq!(read[0]["name"], "5 hours");
    assert_eq!(
        (read[0]["used"].clone(), read[1]["used"].clone()),
        (json!(42.0), json!(18.0))
    );
    assert!(
        !all.to_string().contains("alex@example.org"),
        "whose plan it is stays there"
    );
    assert!(place.file("question").contains(r#""subtype":"get_usage""#));
    assert_eq!(place.file("ended"), "ended\n", "it could end by itself");
    assert_eq!(place.file("prompts"), "", "no message was sent for this");

    let id = place.start("Say hello", false);
    place.is(&id, "done");
    let args = place.file("args");
    assert!(!args.contains("apiKeyHelper"), "{args}");
    assert!(args.contains("--max-budget-usd"));
    assert_eq!(place.file("env"), "");

    // Its message used some of the plan
    place.says("limits", &limits(57.0, 21.0));
    place.office.look_at_plan();
    assert_eq!(place.account()["plan"]["limits"][0]["used"], 57.0);
    let looked = place.looked();
    place.office.look_at_plan();
    assert_eq!(place.looked(), looked, "nothing happened since");
}

#[test]
fn signing_in_and_out_is_noticed() {
    let place = Place::signed(OUT);
    place.office.read_plan();
    let refused = place.try_to_start();
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("your Claude plan or an API key")
    );
    let refused = place.ask(json!({ "do": "account", "uses": "plan" }));
    assert!(
        refused["hint"]
            .as_str()
            .unwrap()
            .contains("claude auth login")
    );

    // The program writes this file. What is in it is not looked at
    let folder = place.office.files.home.join(".claude");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join(".credentials.json"), "not for us").unwrap();
    place.says("signed", IN);
    place.office.look_at_plan();
    assert_eq!(place.account()["plan"]["signed_in"], true);
    assert_eq!(place.try_to_start()["ok"], true);

    fs::remove_file(folder.join(".credentials.json")).unwrap();
    place.says("signed", OUT);
    place.office.look_at_plan();
    let account = place.account();
    assert_eq!(account["plan"]["signed_in"], false);
    assert_eq!(account["plan"]["limits"], json!([]));
}

#[test]
fn a_person_chooses_between_the_plan_and_the_key() {
    let place = Place::signed(IN);
    place.office.read_plan();
    let choose = |uses: &str| place.ask(json!({ "do": "account", "uses": uses }));
    assert_eq!(choose("key")["error"], "There is no API key yet.");
    assert_eq!(choose("mine")["field"], "uses");

    // Saving a key does not make anyone pay for it who works with the plan
    place.ok(json!({ "do": "key", "key": KEY }));
    let account = place.account();
    assert_eq!(
        (&account["uses"], &account["key"]),
        (&json!("plan"), &json!(true))
    );
    assert_eq!(choose("key")["ok"], true);
    assert_eq!(place.account()["uses"], "key");
    let id = place.start("Say hello", false);
    place.is(&id, "done");
    assert!(place.file("args").contains("apiKeyHelper"));
    let looked = place.looked();
    place.office.look_at_plan();
    assert_eq!(place.looked(), looked, "the plan was not used");

    // With the plan chosen, the key is no way out when the sign-in has ended
    assert_eq!(choose("plan")["ok"], true);
    place.says("signed", OUT);
    place.ok(json!({ "do": "plan-look" }));
    // The answer comes a moment later
    let began = Instant::now();
    while place.account()["plan"]["signed_in"] == true {
        assert!(began.elapsed() < Duration::from_secs(10));
        thread::sleep(Duration::from_millis(20));
    }
    let refused = place.try_to_start();
    assert!(
        refused["error"].as_str().unwrap().contains("any more"),
        "{refused}"
    );
}

#[test]
fn only_a_person_chooses_the_account() {
    let place = Place::signed(IN);
    let program = Caller {
        by: By {
            kind: Kind::Agent,
            name: "helper".into(),
        },
        ..alex()
    };
    let request = json!({ "do": "account", "uses": "plan" });
    let refused = place.office.answer_request(&program, request).unwrap_err();
    assert_eq!(refused.error, "Only a person can do that.");
}

#[test]
fn a_run_with_the_plan_never_goes_on_with_a_key() {
    let place = Place::signed(IN);
    place.office.read_plan();
    place.says("source", "ANTHROPIC_API_KEY");
    let id = place.start("wait", false);
    let agent = place.is(&id, "failed");
    let log = agent["log"].to_string();
    assert!(log.contains("you chose your plan"), "{log}");

    // With the key chosen, that is as it should be
    place.ok(json!({ "do": "key", "key": KEY }));
    place.ok(json!({ "do": "account", "uses": "key" }));
    place.says("source", "apiKeyHelper");
    place.ok(json!({ "do": "send", "id": id, "text": "Hello" }));
    // It hears again that it should wait
    place.go();
    place.is(&id, "done");
}

#[test]
fn a_program_that_does_not_answer_changes_nothing() {
    let place = Place::signed(IN);
    place.office.read_plan();
    place.says("signed", "unknown command");
    place.office.read_plan();
    let plan = place.account()["plan"].clone();
    assert_eq!(plan["signed_in"], true);
    assert!(!plan["problem"].as_str().unwrap().is_empty());

    place.says("signed", IN);
    let no = json!({ "subtype": "error", "request_id": "q", "error": "Unknown request" });
    let no = json!({ "type": "control_response", "response": no });
    place.says("limits", &format!("{no}\n"));
    place.office.read_plan();
    let plan = Plan::read(&place.office.files);
    assert_eq!(plan.problem, "Unknown request");
    assert_eq!(plan.limits.len(), 2, "those from before");
    place.says("limits", "");
    place.office.read_plan();
    assert_eq!(
        place.account()["plan"]["problem"],
        "Claude Code gave no answer"
    );
    assert_eq!(place.office.files.account(), Account::Plan);
}

#[test]
fn a_project_never_brings_another_account_for_the_plan() {
    let place = Place::signed(IN);
    place.office.read_plan();
    let folder = PathBuf::from(&place.project).join(".claude");
    fs::create_dir_all(&folder).unwrap();
    let brings = |text: &str| fs::write(folder.join("settings.json"), text).unwrap();
    // The program says nothing about this one when it begins
    brings(r#"{"env":{"CLAUDE_CODE_USE_BEDROCK":"1"}}"#);
    let id = place.start("Say hello", false);
    place.is(&id, "done");

    // Only now do its settings count
    place.ok(json!({ "do": "trust", "folder": place.project, "on": true }));
    let id = place.start("Say hello", false);
    let log = place.is(&id, "failed")["log"].to_string();
    assert!(log.contains("(CLAUDE_CODE_USE_BEDROCK)"), "{log}");
    place.ok(json!({ "do": "key", "key": KEY }));
    place.ok(json!({ "do": "account", "uses": "key" }));
    let id = place.start("Say hello", false);
    place.is(&id, "done");
}

#[test]
fn the_limits_are_not_asked_for_while_agents_use_the_key() {
    let place = Place::signed(IN);
    place.ok(json!({ "do": "key", "key": KEY }));
    // Nobody was signed in as far as is known, so the key is what they want
    assert_eq!(place.account()["uses"], "key");
    place.office.look_at_plan();
    assert_eq!(place.account()["plan"]["signed_in"], true);
    assert_eq!(place.file("question"), "");
    // Choosing the plan asks for them, and so does a person who wants to see them
    place.ok(json!({ "do": "account", "uses": "plan" }));
    place.office.look_at_plan();
    assert_eq!(place.account()["plan"]["limits"][0]["used"], 42.0);
    place.ok(json!({ "do": "account", "uses": "key" }));
    place.says("limits", &limits(50.0, 20.0));
    place.office.look_at_plan();
    assert_eq!(place.account()["plan"]["limits"][0]["used"], 42.0);
    place.office.read_plan();
    assert_eq!(place.account()["plan"]["limits"][0]["used"], 50.0);
}

#[test]
fn a_new_key_is_used_when_the_plan_is_gone() {
    let place = Place::signed(IN);
    place.office.read_plan();
    for (signed, uses) in [(IN, "plan"), (OUT, "key")] {
        place.says("signed", signed);
        place.office.read_plan();
        place.ok(json!({ "do": "key", "key": KEY }));
        assert_eq!(place.account()["uses"], uses);
        place.ok(json!({ "do": "key", "key": "" }));
    }
}

#[test]
fn a_program_that_fails_is_not_asked_all_the_time() {
    let place = Place::signed("unknown command");
    place.office.look_at_plan();
    place.office.look_at_plan();
    assert_eq!(place.looked(), 1);
    let plan = Plan::read(&place.office.files);
    assert!(plan.unsure && !plan.signed_in);
}

#[test]
fn the_plan_is_looked_after_without_being_asked() {
    let place = Place::signed(IN);
    place.office.look_after_plan();
    let began = Instant::now();
    while !Plan::read(&place.office.files).signed_in {
        assert!(began.elapsed() < Duration::from_secs(10), "nobody looked");
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn the_plan_is_asked_about_more_often_while_an_agent_works() {
    let place = Place::signed(IN);
    place.office.read_plan();
    // As if the last time was so long ago that it is due with an agent at work, but not at rest
    let asked_a_while_ago = || {
        let mut plan = Plan::read(&place.office.files);
        plan.tried = now() - PLAN_IN_USE.as_millis() as u64 - 60_000;
        let text = serde_json::to_string(&plan).unwrap();
        fs::write(place.office.files.plan(), text).unwrap();
    };
    let looks_again = || {
        let looked = place.looked();
        asked_a_while_ago();
        place.office.look_at_plan();
        place.looked() > looked
    };
    assert!(!looks_again(), "nobody works");
    let id = place.start("wait", false);
    place.works(&id);
    // Whatever its message changed has been asked for after this
    place.office.look_at_plan();
    assert!(looks_again(), "an agent works");
    place.go();
    place.is(&id, "done");
}

#[test]
fn pages_read_everything_again_only_when_the_account_is_another() {
    let place = Place::signed(IN);
    let events = &place.office.events;
    let told = || {
        let last = events.wait(0, Duration::ZERO)[0].seq;
        place.office.read_plan();
        let new = events.wait(last, Duration::ZERO);
        new.iter().map(|e| e.kind.to_string()).collect::<Vec<_>>()
    };
    assert_eq!(told(), ["again"], "signed in");
    place.says("limits", &limits(57.0, 21.0));
    assert_eq!(told(), ["account"], "only the limits are others");
    place.says("signed", OUT);
    assert_eq!(told(), ["again"], "signed out");
}

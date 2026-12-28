//! Memory, roles, buttons, the pinned note and several tries of one task, in whole runs. The
//! stand-in here reports how full its memory is, and works only when its own folder says so.

use super::*;
use crate::{lists::Button, settings::NOTE_EVERY};

const CLAUDE: &str = r##"#!/bin/bash
here="$(dirname "$0")"
session=none
for a in "$@"; do
  case "$last" in --session-id|--resume) session="$a" ;; esac
  last="$a"
done
prompt="$(cat)"
args="$*"; printf '%s \n' "${args//$'\n'/ }" >>"$here/args"
printf '%s\n' "$prompt" >>"$here/prompts"
env | grep ^CLAUDE_CODE >"$here/env"
mkdir -p "$HOME/.claude/projects/-x"; touch "$HOME/.claude/projects/-x/$session.jsonl"
said() { echo '{"type":"assistant","parent_tool_use_id":null,"message":{"content":['"$1"'],"usage":{"input_tokens":'"${2:-5000}"',"output_tokens":0}}}'; }
text() { echo '{"type":"stream_event","parent_tool_use_id":null,"event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"'"$1"'"}}}'; }
end() { echo '{"type":"result","subtype":"'"$1"'","is_error":false,"result":"","total_cost_usd":0.5,"usage":{}}'; exit 0; }
trap 'end error_during_execution' INT
case "$prompt" in *"Slowly"*) text Waiting; while [ ! -e "$here/go" ] && kill -0 $PPID 2>/dev/null; do sleep 0.02; done ;; esac
case "$prompt" in *"Full"*) said "" 7000; echo '{"type":"system","subtype":"compact_boundary","compact_metadata":{"pre_tokens":7000,"post_tokens":1500}}' ;; esac
case "$prompt" in *"then wait"*) text Waiting; while [ ! -e "$here/go" ] && kill -0 $PPID 2>/dev/null; do sleep 0.02; done ;; esac
case "$prompt" in *"Edit"*)
  said '{"type":"tool_use","id":"t1","name":"Write","input":{"file_path":"new.txt"}}'
  echo "$session $RANDOM" >new.txt
  echo '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"ok"}]}}' ;;
esac
case "$prompt" in *"Peek"*)
  said '{"type":"tool_use","id":"t2","name":"Read","input":{"file_path":"new.txt"}}'
  echo '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t2","content":"ok"}]}}' ;;
esac
case "$prompt" in *word.txt*) text "$(cat word.txt)" ;; *) text "Fine" ;; esac
end success
"##;

fn place() -> Arc<Place> {
    let place = Place::new();
    fs::write(place.bin.join("claude"), CLAUDE).unwrap();
    Arc::new(place)
}

fn add_model(place: &Place, name: &str, memory: Option<u64>) {
    let model = crate::local::Local {
        name: name.into(),
        via: "Ollama".into(),
        url: "http://127.0.0.1:9".into(),
        think: false,
        memory,
    };
    crate::local::add(&place.office.files.settings, &model).unwrap();
}

fn runs(place: &Place) -> Vec<String> {
    place.file("args").lines().map(String::from).collect()
}

impl Place {
    fn send(&self, id: &str, text: &str, model: &str) {
        self.ok(json!({ "do": "send", "id": id, "text": text, "model": model }));
        self.is(id, "done");
    }

    fn tries(&self, task: &str, limit: f64) -> Vec<String> {
        let folder = self.project.display().to_string();
        let tries = json!([
            { "role": "Bug fixer" },
            { "model": "claude-haiku-5-5", "effort": "low" },
            { "role": "Reviewer", "model": "claude-opus-5-6" },
        ]);
        let new = json!({ "do": "start", "text": task, "folder": folder, "limit": limit, "tries": tries });
        serde_json::from_value(self.ok(new)["ids"].clone()).unwrap()
    }

    fn messages(&self, id: &str) -> Vec<(String, bool)> {
        let chat = self.ok(json!({ "get": "chat", "id": id }));
        let all = chat["messages"].as_array().unwrap().iter();
        let sent = all.filter(|m| m["from"] == "person");
        sent.map(|m| {
            let text = m["parts"][0]["text"].as_str().unwrap().to_string();
            (text, m["auto"] == true)
        })
        .collect()
    }
}

#[test]
fn an_agent_fits_itself_to_the_memory_of_its_model() {
    let place = place();
    add_model(&place, "small", Some(8_192));
    add_model(&place, "big", Some(65_536));
    let folder = place.project.display().to_string();
    let new = json!({ "do": "start", "text": "Hello", "folder": folder, "model": "local:small" });
    let id = place.ok(new)["id"].as_str().unwrap().to_string();
    let agent = place.is(&id, "done");
    let memory = &agent["memory"];
    assert_eq!(
        (&memory["size"], &memory["used"]),
        (&json!(8192), &json!(3700))
    );
    assert_eq!(
        (&memory["light"], &memory["known"]),
        (&json!(true), &json!(true))
    );
    assert_eq!(
        (&memory["shorten"], &memory["small"]),
        (&json!(6092), &json!(false))
    );
    assert!(runs(&place)[0].contains("--tools Read,Edit,Write,Bash,Glob,Grep --system-prompt"));
    let env = place.file("env");
    assert!(
        env.contains("CLAUDE_CODE_MAX_CONTEXT_TOKENS=20116"),
        "{env}"
    );

    // It fills up, and Claude's program shortens the chat
    place.send(&id, "Full", "local:small");
    let agent = place.agent(&id);
    assert_eq!(agent["memory"]["used"], 1500);
    assert!(
        agent["log"]
            .to_string()
            .contains("older part of the chat was shortened")
    );
    assert!(runs(&place)[1].contains("--resume"));

    // Another setup needs a new conversation, which begins with the old one in words
    place.send(&id, "Edit it", "local:big");
    let last = runs(&place).remove(2);
    assert!(
        last.contains("--session-id") && last.contains("--append-system-prompt"),
        "{last}"
    );
    assert!(!last.contains("--tools "));
    assert!(
        place
            .file("prompts")
            .contains("This is how it went:\n\nPerson: Hello\n\nYou: Fine")
    );
    assert_eq!(place.agent(&id)["memory"]["used"], 5000);
    // The same setup goes on
    place.send(&id, "And now", "claude-opus-5-6");
    let last = runs(&place).remove(3);
    assert!(last.contains("--resume"), "{last}");
    assert!(
        place
            .file("env")
            .contains("CLAUDE_CODE_AUTO_COMPACT_WINDOW=400000")
    );
    assert_eq!(place.agent(&id)["memory"]["size"], 1_000_000);

    // A chat keeps what is known about its memory
    let chat = place.agent(&id)["chat"].clone();
    place.ok(json!({ "do": "remove", "id": id }));
    let id = place.ok(json!({ "do": "chat-open", "chat": chat }))["id"].clone();
    assert_eq!(place.agent(id.as_str().unwrap())["used"], 5000);
}

#[test]
fn a_model_with_too_little_memory_does_not_start() {
    let place = place();
    add_model(&place, "tiny", Some(4_096));
    add_model(&place, "unknown", None);
    let folder = place.project.display().to_string();
    let start =
        |model: &str| json!({ "do": "start", "text": "Hi", "folder": folder, "model": model });
    let words = place.refused(start("local:tiny"));
    assert!(words.starts_with("4k of memory is too small") && words.contains("Context length"));
    let id = place.ok(start("local:unknown"))["id"]
        .as_str()
        .unwrap()
        .to_string();
    let memory = place.is(&id, "done")["memory"].clone();
    assert_eq!(
        (&memory["known"], &memory["size"]),
        (&json!(false), &json!(8000))
    );

    // Made too small while an agent waits
    let set = |size: &str| json!({ "do": "model-memory", "name": "unknown", "memory": size });
    assert!(place.refused(set("lots")).contains("as a number"));
    assert_eq!(place.ok(set("4k"))["fit"]["small"], true);
    let desk = place.office.desk(&id).unwrap();
    desk.lock().agent.go_on("m9".into()).unwrap();
    place.office.start(&desk);
    place.is(&id, "failed");
    assert!(place.texts(&id).last().unwrap().contains("too small"));
    let locals = place.ok(json!({ "get": "everything" }))["locals"].clone();
    assert_eq!(locals[0]["fit"]["small"], true);
    assert_eq!(
        place.ok(json!({ "command": "fit memory=16k" }))["fit"]["light"],
        true
    );
}

#[test]
fn the_server_of_a_model_says_how_much_it_remembers() {
    use crate::memory::tests::server;
    let place = place();
    let add = |name: &str, url: &str, more: Value| {
        let mut new = json!({ "do": "model-add", "name": name, "url": url });
        for (key, value) in more.as_object().unwrap() {
            new[key] = value.clone();
        }
        new
    };
    let everything = || place.ok(json!({ "get": "everything" }));
    let settled = || {
        let until = Instant::now() + Duration::from_secs(20);
        while everything()["tries"]
            .as_object()
            .unwrap()
            .values()
            .any(|v| v == "")
        {
            assert!(Instant::now() < until);
            thread::sleep(Duration::from_millis(10));
        }
    };
    let good = server(
        "/props",
        r#"{"default_generation_settings":{"n_ctx":16384}}"#,
    );
    let asked = place.ok(json!({ "do": "model-ask", "name": "a", "url": good }));
    assert_eq!(
        (&asked["memory"], &asked["fit"]["light"]),
        (&json!(16384), &json!(true))
    );
    place.ok(add("a", &good, json!({})));
    settled();
    assert_eq!(everything()["locals"][0]["memory"], 16384);
    place.ok(add("b", &good, json!({ "memory": "32k" })));
    settled();
    assert_eq!(everything()["locals"][1]["memory"], 32000);
    assert!(
        place
            .refused(add("c", &good, json!({ "memory": "4k" })))
            .contains("too small")
    );
    let tiny = server(
        "/props",
        r#"{"default_generation_settings":{"n_ctx":4096}}"#,
    );
    place.ok(add("d", &tiny, json!({})));
    settled();
    assert!(
        everything()["tries"]["d"]
            .as_str()
            .unwrap()
            .contains("too small")
    );

    // One that was added without a size gets it once it has worked
    let model = crate::local::Local {
        name: "old".into(),
        via: String::new(),
        url: good,
        think: false,
        memory: None,
    };
    crate::local::add(&place.office.files.settings, &model).unwrap();
    let id = place.start("Hello", false);
    place.is(&id, "done");
    place.send(&id, "Go", "local:old");
    place.until(&id, "learned", |a| a["memory"]["size"] == 16384);
}

#[test]
fn a_role_gives_a_new_agent_its_start_and_stays_as_it_was() {
    let place = place();
    place.ok(json!({ "command": "role-save name=Reviewer text=\"Only look.\" limit=3" }));
    let folder = place.project.display().to_string();
    let start = |more: Value| {
        let mut new = json!({ "do": "start", "text": "Hi", "folder": folder, "role": "Reviewer" });
        for (key, value) in more.as_object().unwrap() {
            new[key] = value.clone();
        }
        new
    };
    let id = place.ok(start(json!({})))["id"]
        .as_str()
        .unwrap()
        .to_string();
    let agent = place.is(&id, "done");
    assert_eq!(
        agent["role"],
        json!({ "name": "Reviewer", "text": "Only look." })
    );
    assert_eq!(agent["with"]["model"], "claude-sonnet-5-6");
    assert_eq!(agent["with"]["effort"], "high");
    assert_eq!(
        (&agent["limit"], &agent["minutes"]),
        (&json!(3.0), &json!(30))
    );
    assert!(runs(&place)[0].contains("Your role is: Reviewer. Only look."));
    let own = json!({ "model": "claude-haiku-5-5", "limit": 1, "minutes": 5 });
    let other = place.ok(start(own))["id"].as_str().unwrap().to_string();
    let agent = place.is(&other, "done");
    assert_eq!(agent["with"]["model"], "claude-haiku-5-5");
    assert_eq!(agent["with"]["effort"], "medium", "of its own model");
    assert_eq!(
        (&agent["limit"], &agent["minutes"]),
        (&json!(1.0), &json!(5))
    );

    let new = json!({ "do": "role-save", "was": "Reviewer", "name": "Critic", "text": "Be kind." });
    place.ok(new.clone());
    assert!(place.refused(new).contains("no role Reviewer"));
    assert!(place.refused(start(json!({}))).contains("no role Reviewer"));
    assert_eq!(place.agent(&id)["role"]["name"], "Reviewer");
    let roles = place.ok(json!({ "get": "everything" }))["roles"].clone();
    assert_eq!(
        (&roles[1]["name"], &roles[1]["limit"]),
        (&json!("Critic"), &json!(3.0))
    );
    assert!(
        place
            .refused(json!({ "do": "role-save", "name": "X", "limit": 0 }))
            .contains("imit")
    );
    place.ok(json!({ "do": "role-remove", "name": "Critic" }));
    place.refused(json!({ "do": "role-remove", "name": "Critic" }));
}

#[test]
fn a_button_sends_by_itself_once_for_each_job_that_changed_files() {
    let place = place();
    place.ok(
        json!({ "do": "button-save", "name": "Run the tests", "text": "Test it", "auto": true }),
    );
    for own_copy in [true, false] {
        let id = place.start("Hello", own_copy);
        place.is(&id, "done");
        let sent = || place.messages(&id);
        assert_eq!(sent().len(), 1, "nothing changed");
        place.ok(json!({ "do": "send", "id": id, "text": "Edit it" }));
        place.until(&id, "tested", |_| sent().len() == 3);
        place.is(&id, "done");
        assert_eq!(sent()[2], ("Test it".to_string(), true));
        assert!(
            place.agent(&id)["log"]
                .to_string()
                .contains("Sent by itself: Run the tests")
        );
        place.send(&id, "Thanks", "claude-opus-5-6");
        assert_eq!(sent().len(), 4, "nothing changed since");
        // At the limit it is not sent, and the agent stays done
        let cost = place.agent(&id)["cost"].as_f64().unwrap();
        place.ok(json!({ "do": "limits", "id": id, "limit": cost + 0.01 }));
        let desk = place.office.desk(&id).unwrap();
        desk.lock().agent.session_cost = 0.0;
        place.send(&id, "Edit more", "claude-opus-5-6");
        assert_eq!(sent().len(), 5);
        assert!(place.agent(&id)["log"].to_string().contains("Not sent"));
    }
}

#[test]
fn what_a_button_changes_never_presses_it_again() {
    let place = place();
    place.ok(
        json!({ "do": "button-save", "name": "Again", "text": "Edit once more", "auto": true }),
    );
    let id = place.start("Edit it", true);
    place.until(&id, "sent once", |_| place.messages(&id).len() == 2);
    place.is(&id, "done");
    place.send(&id, "Thanks", "claude-opus-5-6");
    assert_eq!(place.messages(&id).len(), 3);
}

#[test]
fn continuing_or_repeating_what_a_button_sent_is_no_new_job() {
    let place = place();
    place.ok(
        json!({ "do": "button-save", "name": "Again", "text": "Edit, then wait", "auto": true }),
    );
    let id = place.start("Edit it", true);
    place.until(&id, "waits", |_| {
        place.messages(&id).len() == 2 && place.file("prompts").contains("then wait")
    });
    place.works(&id);
    place.ok(json!({ "do": "stop", "id": id }));
    place.is(&id, "paused");
    place.go();
    let branch = place.agent(&id)["branch"].clone();
    let tree = std::path::PathBuf::from(branch["tree"].as_str().unwrap());
    for how in ["continue", "again"] {
        // The files change each time, or no button would be pressed anyway
        std::fs::write(tree.join("more.txt"), how).unwrap();
        git(&tree, &["add", "-A"]);
        let who = ["-c", "user.name=a", "-c", "user.email=a@b"];
        git(&tree, &[&who[..], &["commit", "-qm", how]].concat());
        place.ok(json!({ "do": how, "id": id }));
        place.is(&id, "done");
    }
    let sent = place.messages(&id);
    assert_eq!(sent.iter().filter(|(_, auto)| *auto).count(), 1, "{sent:?}");
}

#[test]
fn what_was_said_before_a_new_chat_is_told_too() {
    let place = place();
    add_model(&place, "small", Some(16_384));
    let id = place.start("Paint it blue", false);
    place.is(&id, "done");
    place.ok(json!({ "do": "new-chat", "id": id }));
    place.send(&id, "And the door", "local:small");
    let prompts = place.file("prompts");
    assert!(
        prompts.contains("how it went:\n\nPerson: Paint it blue\n\nYou: Fine\n\nAnd the door"),
        "{prompts}"
    );
}

#[test]
fn an_agent_from_a_past_chat_keeps_its_role() {
    let place = place();
    let folder = place.project.display().to_string();
    let new = json!({ "do": "start", "text": "Look", "folder": folder, "role": "Reviewer" });
    let id = place.ok(new)["id"].as_str().unwrap().to_string();
    let chat = place.is(&id, "done")["chat"].clone();
    place.ok(json!({ "do": "remove", "id": id }));
    let opened = place.ok(json!({ "do": "chat-open", "chat": chat }));
    let agent = place.agent(opened["id"].as_str().unwrap());
    assert_eq!(agent["role"]["name"], "Reviewer");
}

#[test]
fn a_pinned_note_comes_back_when_the_chat_was_shortened() {
    let place = place();
    let id = place.start("Hello", false);
    place.is(&id, "done");
    place.ok(json!({ "do": "pin", "id": id, "text": "No database" }));
    place.ok(json!({ "do": "send", "id": id, "text": "Full, then wait" }));
    place.works(&id);
    let hear = || place.call(&id, "note", Value::Null).unwrap();
    assert!(hear().ends_with(": No database"));
    assert_eq!(hear(), "");
    place.go();
    place.is(&id, "done");
}

#[test]
fn a_pinned_note_goes_with_every_message_and_again_while_it_works() {
    let place = place();
    let id = place.start("Hello", false);
    place.is(&id, "done");
    let pin = |text: &str| json!({ "do": "pin", "id": id, "text": text });
    assert!(place.refused(pin(&"x".repeat(501))).contains("500"));
    place.ok(pin(" No database "));
    place.ok(json!({ "do": "send", "id": id, "text": "Slowly" }));
    place.works(&id);
    assert!(
        place
            .file("prompts")
            .contains("Slowly\n\nThe person pinned this note.")
    );
    assert_eq!(
        place.messages(&id)[1].0,
        "Slowly",
        "the chat shows what was typed"
    );
    let hear = || place.call(&id, "note", Value::Null).unwrap();
    for _ in 1..NOTE_EVERY {
        assert_eq!(hear(), "");
    }
    assert!(hear().ends_with(": No database"));
    assert_eq!(hear(), "");
    place.ok(pin("No tests"));
    assert!(hear().ends_with(": No tests"));
    assert_eq!(hear(), "");
    place.ok(pin(""));
    assert!(hear().contains("removed the pinned note"));
    for _ in 0..=NOTE_EVERY {
        assert_eq!(hear(), "");
    }
    place.go();
    place.is(&id, "done");
    assert!(place.call(&id, "note", Value::Null).is_err());
    let log = place.agent(&id)["log"].to_string();
    assert!(log.contains("You pinned a note") && log.contains("You removed the pinned note"));
    // Told once, not with every message
    place.send(&id, "More", "claude-opus-5-6");
    assert!(!place.file("prompts").contains("The person removed"));
}

#[test]
fn three_tries_share_a_start_and_a_limit_and_one_is_kept() {
    let place = place();
    let before = git(&place.project, &["rev-parse", "HEAD"]);
    let ids = place.tries("Edit it", 6.0);
    let agents: Vec<_> = ids.iter().map(|id| place.is(id, "done")).collect();
    for (agent, letter) in agents.iter().zip(["A", "B", "C"]) {
        assert_eq!(agent["title"], format!("Edit it, try {letter}"));
        assert_eq!(agent["attempt"]["letter"], letter);
        assert_eq!(agent["attempt"]["group"], agents[0]["attempt"]["group"]);
        assert_eq!(agent["branch"]["from"], before);
        assert_eq!(
            agent["branch"]["name"],
            format!("edit-it-try-{}", letter.to_lowercase())
        );
    }
    assert_eq!(agents[0]["role"]["name"], "Bug fixer");
    assert_eq!(
        (&agents[1]["role"], &agents[1]["with"]["effort"]),
        (&Value::Null, &json!("low"))
    );
    assert_eq!(agents[2]["with"]["model"], "claude-opus-5-6");
    let sum: f64 = runs(&place)
        .iter()
        .map(|run| {
            let part = run.split("--max-budget-usd ").nth(1).unwrap();
            part.split(' ').next().unwrap().parse::<f64>().unwrap()
        })
        .sum();
    assert!(sum <= 6.0 + 1.5, "each got at most a fair part: {sum}");

    assert!(
        place
            .refused(json!({ "do": "merge", "id": ids[0] }))
            .contains("several tries")
    );
    place.ok(json!({ "do": "limits", "id": ids[0], "limit": 4 }));
    assert_eq!(place.agent(&ids[2])["limit"], 4.0);
    let kept = place.ok(json!({ "do": "keep", "id": ids[1] }));
    assert_eq!(kept["removed"], json!([ids[2], ids[0]]));
    let all = || place.ok(json!({ "get": "everything" }))["agents"].clone();
    place.until(&ids[1], "alone", |_| all().as_array().unwrap().len() == 1);
    let agent = place.until(&ids[1], "charged", |a| a["limit"] == 3.0);
    assert_eq!(
        (&agent["title"], &agent["attempt"]),
        (&json!("Edit it"), &Value::Null)
    );
    let branches = git(&place.project, &["branch", "--format=%(refname:short)"]);
    assert_eq!(branches, "edit-it-try-b\nmain");
    assert!(place.project.join("new.txt").exists());
    assert!(
        place
            .refused(json!({ "do": "keep", "id": ids[1] }))
            .contains("not one of several")
    );
}

#[test]
fn a_try_that_cannot_be_merged_removes_nothing() {
    let place = place();
    let ids = place.tries("Edit it", 6.0);
    ids.iter().for_each(|id| drop(place.is(id, "done")));
    fs::write(place.project.join("new.txt"), "mine").unwrap();
    crate::git::commit(&place.project, "Mine", "").unwrap();
    let answer = place.ok(json!({ "do": "keep", "id": ids[0] }));
    assert_eq!(answer["conflicts"], json!(["new.txt"]));
    for id in &ids {
        assert_eq!(place.agent(id)["attempt"]["title"], "Edit it");
    }
    // Without the others, one try is an agent like any other
    for id in &ids[1..] {
        place.ok(json!({ "do": "remove", "id": id, "branch_too": true }));
    }
    let last = place.agent(&ids[0]);
    assert_eq!(
        (&last["attempt"], &last["limit"]),
        (&Value::Null, &json!(5.0))
    );
}

#[test]
fn keeping_one_try_stops_the_others() {
    let place = place();
    let ids = place.tries("Edit it", 6.0);
    ids.iter().for_each(|id| drop(place.is(id, "done")));
    for text in ["Slowly", "Next"] {
        place.ok(json!({ "do": "send", "id": ids[1], "text": text }));
    }
    place.works(&ids[1]);
    let keep = |id: &str| json!({ "do": "keep", "id": id });
    assert!(place.refused(keep(&ids[1])).contains("working"));
    // While one works, there is still something for another
    place.send(&ids[0], "Edit more", "claude-opus-5-6");
    for run in &runs(&place)[3..] {
        assert!(run.contains("--max-budget-usd 1.5000"), "{run}");
    }
    place.ok(keep(&ids[0]));
    place.until(&ids[0], "alone", |a| a["limit"] == 5.0);
    let everything = place.ok(json!({ "get": "everything" }));
    assert_eq!(everything["agents"].as_array().unwrap().len(), 1);
    let branches = git(&place.project, &["branch", "--format=%(refname:short)"]);
    assert_eq!(branches, "edit-it-try-a\nmain");
}

#[test]
fn tries_start_all_or_not_at_all() {
    let place = place();
    let folder = place.project.display().to_string();
    let start =
        |tries: Value| json!({ "do": "start", "text": "Hi", "folder": folder, "tries": tries });
    let models = "claude-opus-5-6,claude-haiku-5-5";
    assert!(place.refused(start(json!("a,b"))).contains("not known"));
    assert!(
        place
            .refused(start(json!([{}, {}, {}, {}])))
            .contains("1 to 3")
    );
    assert!(place.refused(start(json!([]))).contains("1 to 3"));
    assert!(place.refused(start(json!([1]))).contains("list of ways"));
    let mut plain = start(json!(models));
    plain["folder"] = place.bin.display().to_string().into();
    assert!(place.refused(plain).contains("no Git branch"));

    // The second one cannot get its copy
    let trees = place.office.files.state.join("trees");
    fs::create_dir_all(&trees).unwrap();
    git(&place.project, &["config", "core.worktree", "/nowhere"]);
    let failed = place.ask(start(json!(models)));
    assert_eq!(failed["ok"], false);
    git(&place.project, &["config", "--unset", "core.worktree"]);
    assert_eq!(
        git(&place.project, &["branch", "--format=%(refname:short)"]),
        "main"
    );

    let mut both = start(json!(models));
    both["role"] = "Reviewer".into();
    let ids = place.ok(both)["ids"].clone();
    let agent = place.is(ids[1].as_str().unwrap(), "done");
    assert_eq!(agent["with"]["model"], "claude-haiku-5-5");
    assert_eq!(
        (&agent["role"]["name"], &agent["limit"]),
        (&json!("Reviewer"), &json!(2.0))
    );
    assert_eq!(
        place.ok(json!({ "get": "everything" }))["agents"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn an_agent_says_how_its_tests_went() {
    let place = place();
    let ids = place.tries("Slowly", 6.0);
    place.works(&ids[0]);
    place
        .call(&ids[0], "plan", json!({ "title": "Other", "steps": ["x"] }))
        .unwrap();
    assert_eq!(place.agent(&ids[0])["title"], "Slowly, try A");
    place
        .call(&ids[0], "step_done", json!({ "step": "s1", "note": "" }))
        .unwrap();
    let done = json!({ "summary": "Good", "tests": "24 of 24\npass" });
    place.call(&ids[0], "finish", done).unwrap();
    assert_eq!(place.agent(&ids[0])["tests"], "24 of 24 pass");
    place.go();
    ids.iter().for_each(|id| drop(place.is(id, "done")));
}

#[test]
fn only_people_decide_what_costs_or_removes() {
    let place = place();
    let robot = Caller {
        by: By {
            kind: Kind::Agent,
            name: "x".into(),
        },
        ..alex()
    };
    for what in [
        "pin",
        "keep",
        "role-save",
        "role-remove",
        "button-save",
        "button-remove",
        "model-memory",
        "model-ask",
    ] {
        let refused = place.office.answer_request(&robot, json!({ "do": what }));
        assert!(
            refused.unwrap_err().error.contains("Only a person"),
            "{what}"
        );
    }
}

#[test]
fn one_agent_works_in_the_folder_itself_unless_told_otherwise() {
    let place = place();
    let id = place.start("Hello", false);
    assert_eq!(place.is(&id, "done")["branch"], Value::Null);
}

#[test]
fn tries_as_a_list_of_models_share_the_effort_and_get_no_buttons() {
    let place = place();
    place.ok(json!({ "do": "button-save", "name": "Test", "text": "Test it", "auto": true }));
    let folder = place.project.display().to_string();
    let new = json!({
        "do": "start", "text": "Edit it", "folder": folder, "effort": "low",
        "tries": "claude-opus-5-6, claude-haiku-5-5",
    });
    let ids: Vec<String> = serde_json::from_value(place.ok(new)["ids"].clone()).unwrap();
    assert_eq!(ids.len(), 2);
    for (id, model) in ids.iter().zip(["claude-opus-5-6", "claude-haiku-5-5"]) {
        let agent = place.is(id, "done");
        assert_eq!(
            agent["with"],
            json!({ "model": model, "effort": "low", "thinking": agent["with"]["thinking"] })
        );
    }
    // The buttons are looked at just after a run, so give the last one a moment
    std::thread::sleep(std::time::Duration::from_millis(200));
    for id in &ids {
        assert_eq!(place.messages(id).len(), 1);
    }
}

#[test]
fn a_note_has_a_longest_length_and_a_button_can_go() {
    let place = place();
    let id = place.start("Hello", false);
    place.is(&id, "done");
    let longest = "é".repeat(crate::settings::LONGEST_NOTE);
    place.ok(json!({ "do": "pin", "id": id, "text": longest }));
    place.refused(json!({ "do": "pin", "id": id, "text": format!("{longest}é") }));
    assert_eq!(place.agent(&id)["pin"], longest);

    let count = || {
        let buttons: Vec<Button> = crate::lists::read(&place.office.files.buttons()).unwrap();
        buttons.iter().filter(|b| b.name == "Mine").count()
    };
    place.ok(json!({ "do": "button-save", "name": "Mine", "text": "Go" }));
    assert_eq!(count(), 1);
    place.ok(json!({ "do": "button-remove", "name": "Mine" }));
    assert_eq!(count(), 0);
    place.refused(json!({ "do": "button-remove", "name": "Mine" }));
}

#[test]
fn reading_a_file_is_no_change_that_presses_a_button() {
    let place = place();
    place.ok(json!({ "do": "button-save", "name": "Test", "text": "Test it", "auto": true }));
    let id = place.start("Peek", false);
    place.is(&id, "done");
    // The next message comes after the buttons were looked at
    place.send(&id, "Thanks", "claude-opus-5-6");
    assert_eq!(place.messages(&id).len(), 2);
    assert!(place.agent(&id)["log"].to_string().contains("new.txt"));
}

#[test]
fn a_model_that_cannot_use_a_tool_is_not_added() {
    let place = place();
    let model = crate::local::Local {
        name: "chatty".into(),
        via: String::new(),
        url: "http://127.0.0.1:1".into(),
        think: false,
        memory: None,
    };
    let program = place.bin.join("claude");
    let tried = || crate::run::try_model(&place.office, &program, &model);
    assert_eq!(tried(), Ok(()));
    // Nobody knows its size yet, so it is tried as the smallest one
    let env = place.file("env");
    assert!(env.contains("MAX_OUTPUT_TOKENS=1000"), "{env}");

    let script = CLAUDE.replace("$(cat word.txt)", "I cannot read files");
    std::fs::write(&program, script).unwrap();
    assert!(tried().unwrap_err().contains("could not use a tool"));
}

#[test]
fn what_a_removed_try_spent_still_counts_for_the_others() {
    let place = place();
    let ids = place.tries("Edit it", 6.0);
    for id in &ids {
        place.is(id, "done");
    }
    place.ok(json!({ "do": "remove", "id": ids[2], "branch_too": true }));
    place.send(&ids[0], "Go on", "claude-opus-5-6");
    let last = runs(&place).pop().unwrap();
    let budget = last.split("--max-budget-usd ").nth(1).unwrap();
    // Three runs took 1.50 of the 6 dollars, and two tries share the rest
    let budget: f64 = budget.split(' ').next().unwrap().parse().unwrap();
    assert!((budget - 2.25).abs() < 0.01, "{budget}");
}

#[test]
fn several_tries_count_for_the_most_agents() {
    let place = place();
    let most = crate::settings::MOST_AGENTS;
    for _ in 0..most - 1 {
        place.start("Hello", false);
    }
    let folder = place.project.display().to_string();
    let start =
        |tries: Value| json!({ "do": "start", "text": "Hi", "folder": folder, "tries": tries });
    let two = start(json!("claude-opus-5-6,claude-haiku-5-5"));
    assert!(place.refused(two).contains("at most"));
    place.start("Hello", false);
    assert!(place.refused(start(Value::Null)).contains("at most"));
}

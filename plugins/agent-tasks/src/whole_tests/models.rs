//! New models show up when Claude's program knows them, and the program is kept up to date.

use std::sync::atomic::Ordering;

use super::*;
use crate::{files::now, models::Known, record::Status, settings::UPDATE_EVERY};

/// Stands in front of the other stand-in: it says which models there are, and updates itself.
const NEWER: &str = r##"#!/bin/bash
here="$(dirname "$0")"
case "$*" in
  update)
    echo x >>"$here/updates"
    env | grep -E '^(DISABLE_|CLAUDE)' >"$here/update-env"
    while [ -e "$here/hold" ]; do sleep 0.02; done
    if [ -e "$here/broken" ]; then echo "Current version: 1"; echo "No network"; exit 1; fi
    if [ -e "$here/next" ]; then mv "$here/next" "$here/said"; touch "$0"; fi
    echo "Successfully updated from 1 to version 2" ;;
  *--input-format*)
    echo "$*" >"$here/question"; cat >>"$here/question"; echo x >>"$here/asked"; cat "$here/said" ;;
  *) exec "$here/claude-that-works" "$@" ;;
esac
"##;

fn answer(version: &str, models: &[&str]) -> String {
    let models: Vec<_> = models
        .iter()
        .map(|id| json!({ "value": id, "resolvedModel": id, "displayName": id }))
        .collect();
    let said = json!({ "models": models, "claude_code_version": version });
    let line = json!({ "type": "control_response", "response": { "subtype": "success", "response": said } });
    format!("not json\n{line}\n")
}

impl Place {
    /// Starts an update that lasts until the file `hold` is removed.
    fn hold(&self) {
        fs::write(self.bin.join("hold"), "").unwrap();
        // The last run may hold on for a moment after its agent is ready
        let until = Instant::now() + Duration::from_secs(20);
        while self.ask(json!({ "do": "update" }))["ok"] != true {
            assert!(Instant::now() < until);
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// A place where the program knows these models.
    fn knowing(models: &[&str]) -> Self {
        let place = Self::new();
        let program = place.bin.join("claude");
        fs::rename(&program, place.bin.join("claude-that-works")).unwrap();
        fs::write(&program, NEWER).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(place.bin.join("said"), answer("3.0.0", models)).unwrap();
        place
    }

    fn times(&self, what: &str) -> usize {
        self.file(what).lines().count()
    }

    fn shown(&self) -> Vec<String> {
        let all = self.ok(json!({ "get": "everything" }));
        let models = all["models"].as_array().unwrap();
        let ids = models.iter().map(|m| m["id"].as_str().unwrap().to_string());
        ids.collect()
    }

    fn known(&self, change: impl Fn(&mut Known)) {
        let mut known = Known::read(&self.office.files);
        change(&mut known);
        known.save(&self.office.files);
    }

    fn settled(&self) -> Value {
        let until = Instant::now() + Duration::from_secs(20);
        while self.office.updating.load(Ordering::SeqCst) {
            assert!(Instant::now() < until, "the update never ended");
            thread::sleep(Duration::from_millis(10));
        }
        self.ok(json!({ "get": "everything" }))["program"].clone()
    }
}

const NEW: [&str; 3] = ["claude-opus-6-1", "claude-sonnet-6", "claude-fable-6"];

#[test]
fn a_new_model_shows_up_when_the_program_knows_it() {
    let place = Place::knowing(&NEW);
    assert_eq!(place.shown()[0], "claude-opus-5-6");
    place.office.learn_models();
    assert_eq!(place.shown(), NEW);
    let all = place.ok(json!({ "get": "everything" }));
    assert_eq!(all["models"][0]["name"], "Opus 6.1");
    assert_eq!(all["models"][0]["usual"], "medium");
    assert_eq!(all["models"][2]["usual"], "high");
    assert_eq!(all["program"]["version"], "3.0.0");
    let older = all["older"].as_array().unwrap();
    assert!(older.contains(&json!({ "id": "claude-opus-5-6", "name": "Opus 5.6" })));
    // It was a question to the program, and no message to a model
    let question = place.file("question");
    assert!(question.contains(r#""subtype":"initialize""#), "{question}");
    assert!(question.contains("disableAllHooks"));
    assert_eq!(place.file("prompts"), "");

    // A new agent gets the newest, and the old one still works for who asks for it
    let folder = place.project.display().to_string();
    let start = |more: Value| {
        let mut new = json!({ "do": "start", "text": "Hello", "folder": folder });
        for (key, value) in more.as_object().unwrap() {
            new[key] = value.clone();
        }
        let id = place.ok(new)["id"].as_str().unwrap().to_string();
        place.is(&id, "done")["with"]["model"].clone()
    };
    assert_eq!(start(json!({})), "claude-opus-6-1");
    assert_eq!(start(json!({ "model": "sonnet" })), "claude-sonnet-6");
    assert_eq!(
        start(json!({ "model": "claude-opus-5-6" })),
        "claude-opus-5-6"
    );
    assert_eq!(start(json!({ "role": "Reviewer" })), "claude-sonnet-6");
    let tries = json!({ "do": "start", "text": "Hello", "folder": folder, "tries": "opus, fable" });
    let ids = place.ok(tries)["ids"].clone();
    for (id, model) in ids.as_array().unwrap().iter().zip([NEW[0], NEW[2]]) {
        assert_eq!(place.agent(id.as_str().unwrap())["with"]["model"], model);
    }
    let none =
        json!({ "do": "start", "text": "Hello", "folder": folder, "model": "claude-opus-9" });
    assert!(place.refused(none).contains("not known"));
}

#[test]
fn roles_have_the_newest_models_until_a_person_chooses() {
    let place = Place::knowing(&NEW);
    place.office.learn_models();
    let models = || {
        let all = place.ok(json!({ "get": "everything" }));
        let roles = all["roles"].as_array().unwrap().clone();
        let one = |r: &Value| {
            format!(
                "{} {}",
                r["model"].as_str().unwrap(),
                r["effort"].as_str().unwrap()
            )
        };
        roles.iter().map(one).collect::<Vec<_>>()
    };
    // There is no newer Haiku in the list
    let first = [
        "claude-opus-6-1 high",
        "claude-sonnet-6 high",
        "claude-haiku-5-5 medium",
    ];
    assert_eq!(models(), first);
    // A change that is refused leaves them with the newest
    place.refused(json!({ "do": "role-save", "name": "Reviewer", "limit": 0 }));
    place.refused(json!({ "do": "role-remove", "name": "Nobody" }));
    assert!(!place.office.files.roles().exists());
    place.known(|k| k.models.rotate_right(1));
    place.ok(json!({ "do": "role-save", "name": "Mine" }));
    place.ok(json!({ "do": "role-save", "name": "Other", "model": "opus", "effort": "low" }));
    place.ok(json!({ "do": "role-save", "name": "Mine", "text": "Be kind" }));
    let mut want = first.to_vec();
    want.extend(["claude-fable-6 high", "claude-opus-6-1 low"]);
    assert_eq!(models(), want);
    place.refused(json!({ "do": "role-save", "name": "Mine", "limit": 0 }));
    // From now on the file counts
    place.known(|k| *k = Known::default());
    assert_eq!(models(), want);
}

#[test]
fn a_program_that_does_not_answer_changes_no_list() {
    let place = Place::knowing(&NEW);
    fs::write(place.bin.join("said"), "Error: unknown option").unwrap();
    place.office.learn_models();
    assert_eq!(place.shown()[0], "claude-opus-5-6");
    let program = &place.ok(json!({ "get": "everything" }))["program"];
    assert!(program["unread"].as_str().unwrap().contains("did not say"));
    // It is not asked again until it changes
    place.known(|k| k.tried = now());
    place.office.look_at_program();
    assert_eq!(place.times("asked"), 1);
    fs::write(place.bin.join("said"), answer("3.0.0", &NEW)).unwrap();
    let program = fs::File::options()
        .append(true)
        .open(place.bin.join("claude"));
    program
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH)
        .unwrap();
    place.office.look_at_program();
    assert_eq!(
        (place.times("asked"), place.shown()),
        (2, NEW.map(String::from).to_vec())
    );
    assert_eq!(place.settled()["unread"], "");
}

#[test]
fn the_program_is_updated_once_a_day() {
    let place = Place::knowing(&["claude-opus-5-6"]);
    fs::write(place.bin.join("next"), answer("3.1.0", &NEW)).unwrap();
    place.office.learn_models();
    let day = UPDATE_EVERY.as_millis() as u64;
    place.known(|k| k.tried = now() - day + 60_000);
    place.office.look_at_program();
    place.settled();
    assert_eq!(place.times("updates"), 0);
    place.known(|k| k.tried = now() - day);
    place.office.look_at_program();
    let program = place.settled();
    assert_eq!(
        (place.times("updates"), place.shown()),
        (1, NEW.map(String::from).to_vec())
    );
    assert_eq!(
        (&program["version"], &program["problem"]),
        (&json!("3.1.0"), &json!(""))
    );
    assert!(program["tried"].as_u64().unwrap() > now() - 60_000);
    // It would not look for a newer one with these
    assert_eq!(place.file("update-env"), "");
    place.office.look_at_program();
    place.settled();
    assert_eq!(place.times("updates"), 1);
}

#[test]
fn a_person_can_turn_updates_off_and_still_ask_for_one() {
    let place = Place::knowing(&NEW);
    let settings = place.office.files.home.join(".claude/settings.json");
    crate::files::write(&settings, r#"{"env":{"DISABLE_AUTOUPDATER":"1"}}"#).unwrap();
    place.office.look_at_program();
    assert_eq!(place.settled()["by_itself"], false);
    assert_eq!(place.times("updates"), 0);
    fs::write(place.bin.join("broken"), "").unwrap();
    place.ok(json!({ "command": "update" }));
    let program = place.settled();
    assert_eq!(
        (place.times("updates"), &program["problem"]),
        (1, &json!("No network"))
    );
    fs::remove_file(place.bin.join("broken")).unwrap();
    place.ok(json!({ "do": "update" }));
    assert_eq!(place.settled()["problem"], "");
    let agent = Caller {
        by: By {
            kind: Kind::Agent,
            name: "helper".into(),
        },
        ..alex()
    };
    let asked = place
        .office
        .answer_request(&agent, json!({ "do": "update" }));
    assert!(asked.unwrap_err().error.contains("Only a person"));
}

#[test]
fn an_update_waits_for_agents_and_agents_wait_for_it() {
    let place = Place::knowing(&NEW);
    let id = place.start("wait", false);
    place.works(&id);
    assert!(
        place
            .refused(json!({ "do": "update" }))
            .contains("agent is working")
    );
    assert_eq!(place.settled()["updating"], false);
    place.go();
    place.is(&id, "done");

    place.hold();
    assert!(place.refused(json!({ "do": "update" })).contains("already"));
    let all = place.ok(json!({ "get": "everything" }));
    assert_eq!(all["program"]["updating"], true);
    let next = place.start("Hello", false);
    thread::sleep(Duration::from_millis(200));
    assert_eq!(place.agent(&next)["status"], "running");
    assert_eq!(place.times("count"), 1);
    assert_eq!(
        place.file("count").trim(),
        "1",
        "the program was started during an update"
    );
    fs::remove_file(place.bin.join("hold")).unwrap();
    place.is(&next, "done");
    assert_eq!(place.file("count").trim(), "2");
    place.settled();
}

#[test]
fn a_message_that_waits_for_an_update_is_not_lost() {
    let place = Place::knowing(&NEW);
    place.hold();
    let id = place.start("Hello", false);
    let waits = |id: &str| {
        let until = Instant::now() + Duration::from_secs(20);
        while place.agent(id)["doing"] != crate::settings::WAITS {
            assert!(Instant::now() < until, "{}", place.agent(id));
            thread::sleep(Duration::from_millis(10));
        }
    };
    waits(&id);
    assert_eq!(place.agent(&id)["queue"][0]["text"], "Hello");
    // The page is told once, not at every look
    let since = place.agent(&id)["doing_since"].clone();
    thread::sleep(Duration::from_millis(350));
    assert_eq!(place.agent(&id)["doing_since"], since);

    // After a restart it is still the first message, and nothing was cut off
    let mut kept = place.office.desk(&id).unwrap().lock().agent.clone();
    assert!(!kept.revive(now()));
    assert!(kept.queue.len() == 1 && kept.has_next());
    assert_ne!(kept.status, Status::Running);

    // Stop ends the waiting at once
    place.ok(json!({ "do": "stop", "id": id }));
    let desk = place.office.desk(&id).unwrap();
    let until = Instant::now() + Duration::from_secs(20);
    while desk.lock().busy {
        assert!(Instant::now() < until, "it still waits");
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(place.agent(&id)["queue"].as_array().unwrap().len(), 1);
    place.ok(json!({ "do": "continue", "id": id }));
    waits(&id);
    fs::remove_file(place.bin.join("hold")).unwrap();
    place.is(&id, "done");
    assert_eq!(place.file("count").trim(), "1");
    place.settled();
}

#[test]
fn the_plugin_asks_for_the_models_by_itself() {
    let place = Place::knowing(&NEW);
    place.known(|k| k.tried = now());
    place.office.look_after_program();
    let until = Instant::now() + Duration::from_secs(20);
    while place.shown() != NEW {
        assert!(Instant::now() < until, "{:?}", place.shown());
        thread::sleep(Duration::from_millis(10));
    }
}

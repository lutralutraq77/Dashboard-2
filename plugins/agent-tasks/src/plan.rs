//! The person's Claude plan, such as Pro or Max: whether Claude's program is signed in with it,
//! and how much of its limits is used. The person signs in to that program themselves, in a
//! terminal. Nothing here asks for the sign-in, reads it or passes it on: the program only says
//! what it works with.

use std::{path::Path, sync::atomic::Ordering, thread, time::Duration};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    claude,
    files::{Account, Files, Time, now, read, write},
    models::stamp,
    office::{Done, Office, no},
    run,
    settings::{LOOK_AT_SIGN_IN, PLAN_AT_REST, PLAN_IN_USE},
};

/// How long Claude's program may take for an answer. For the limits it asks Anthropic.
const ANSWERS: Duration = Duration::from_secs(20);
/// What the person types in a terminal. The program does the rest.
pub const SIGN_IN: &str = "claude auth login";

/// One of the plan's limits, such as the one for five hours.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Limit {
    pub name: String,
    /// Percent.
    pub used: f64,
    /// When it starts again, as the program wrote it.
    pub resets: Option<String>,
}

/// What Claude's program said about its account the last time. Kept in plan.json.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Plan {
    /// It is signed in with a plan, and would use that.
    pub signed_in: bool,
    /// Such as Max 5x.
    pub name: String,
    /// The program's own settings bring another account, such as an API key, a token or a cloud
    /// provider. It would be used in place of the plan.
    pub has_own_key: bool,
    pub limits: Vec<Limit>,
    /// What goes over the limits is charged, because the person switched that on at Claude.
    pub extra: bool,
    /// When the limits were asked for, and why that did not work.
    pub read: Time,
    pub problem: String,
    /// When the program was last asked for anything, and whether it said which account it has.
    pub tried: Time,
    pub unsure: bool,
    /// How the files with the sign-in and the settings were then. Another one is asked about again.
    pub stamp: String,
}

/// Which files hold the sign-in and the program's settings now. Only their size and time are
/// looked at.
fn sign_in(home: &Path) -> String {
    let files = [".credentials.json", "settings.json"];
    files
        .map(|name| stamp(&home.join(".claude").join(name)))
        .join("\n")
}

impl Plan {
    pub fn read(files: &Files) -> Self {
        read(&files.plan()).unwrap_or_default()
    }

    fn save(&self, files: &Files) {
        let text = serde_json::to_string(self).unwrap_or_default();
        if let Err(error) = write(&files.plan(), &text) {
            eprintln!("could not keep what is known about the plan: {error}");
        }
    }

    /// Asks the program which account it has, and for the limits if `limits` is set.
    fn refresh(&mut self, program: &Path, path: &str, files: &Files, limits: bool) {
        self.problem.clear();
        self.tried = now();
        // From before asking: what changes meanwhile is asked about again
        self.stamp = sign_in(&files.home);
        match ask_account(program, path, files) {
            Ok(said) => self.take_account(&said),
            Err(problem) => self.problem = problem,
        }
        self.unsure = !self.problem.is_empty();
        if !self.signed_in {
            self.limits.clear();
        } else if limits && self.problem.is_empty() {
            self.read = now();
            match ask_limits(program, path, files) {
                Ok(said) => self.take_limits(&said),
                Err(problem) => self.problem = problem,
            }
        }
    }

    fn take_account(&mut self, said: &Value) {
        let word = |name: &str| said[name].as_str().unwrap_or_default();
        self.signed_in = said["loggedIn"] == true && word("authMethod") == "claude.ai";
        let others = !matches!(word("authMethod"), "claude.ai" | "console" | "none" | "");
        self.has_own_key = said["loggedIn"] == true && others;
        self.name = match self.signed_in {
            true => name_of(word("subscriptionType"), word("planTier")),
            false => String::new(),
        };
    }

    /// Without numbers, those from before stay.
    fn take_limits(&mut self, said: &Value) {
        let limits = &said["rate_limits"];
        if !limits.is_object() {
            self.problem = "Claude Code did not say how much of the plan is used".into();
            return;
        }
        self.limits = limits_in(limits);
        self.extra = limits["extra_usage"]["is_enabled"] == true;
    }

    /// Whether the program should be asked again.
    fn is_due(&self, now: Time, stamp: &str, wanted: bool, busy: bool) -> bool {
        let every = if busy { PLAN_IN_USE } else { PLAN_AT_REST };
        let old = now.saturating_sub(self.tried) >= every.as_millis() as u64;
        self.stamp != stamp || (wanted && (self.signed_in || self.unsure) && old)
    }
}

/// The name of a plan as people say it: Pro, or Max 5x.
fn name_of(kind: &str, tier: &str) -> String {
    let full = if tier.starts_with(kind) { tier } else { kind };
    let mut words = full.split('_').filter(|w| !w.is_empty());
    let first = words.next().unwrap_or_default();
    let mut letters = first.chars();
    let first = letters.next().map(|c| c.to_uppercase().to_string());
    let name = first.unwrap_or_default() + letters.as_str();
    let name: Vec<_> = std::iter::once(name.as_str()).chain(words).collect();
    name.join(" ").chars().take(40).collect()
}

fn limits_in(said: &Value) -> Vec<Limit> {
    let one = |name: &str, window: &Value| {
        let resets = window["resets_at"].as_str().filter(|t| t.len() <= 40);
        Some(Limit {
            name: name.chars().take(40).collect(),
            used: window["utilization"].as_f64()?.clamp(0.0, 100.0),
            resets: resets.map(String::from),
        })
    };
    let known = [
        ("five_hour", "5 hours"),
        ("seven_day", "Week"),
        ("seven_day_opus", "Week, Opus"),
        ("seven_day_sonnet", "Week, Sonnet"),
    ];
    let mut limits: Vec<Limit> = known
        .iter()
        .filter_map(|(key, name)| one(name, &said[key]))
        .collect();
    for model in said["model_scoped"].as_array().into_iter().flatten() {
        let name = format!("Week, {}", model["display_name"].as_str().unwrap_or("?"));
        if limits.iter().all(|l| l.name != name) {
            limits.extend(one(&name, model));
        }
    }
    limits
}

fn ask_account(program: &Path, path: &str, files: &Files) -> Result<Value, String> {
    let mut command = claude::clean(program, path, files);
    command.args(["auth", "status"]);
    let (_, said) = run::output(command, &files.home, String::new(), ANSWERS)?;
    let start = said.find('{');
    let end = said.rfind('}');
    let answer = start.zip(end).and_then(|(a, b)| said.get(a..=b));
    let answer = answer.and_then(|text| serde_json::from_str(text).ok());
    answer.ok_or("Claude Code did not say how it is signed in".into())
}

/// This sends no message to a model, so it uses nothing of the plan.
fn ask_limits(program: &Path, path: &str, files: &Files) -> Result<Value, String> {
    let mut command = claude::question(program, path, files);
    // With this one set, Claude Code takes the limits for something that it need not ask. These
    // two keep the rest of it quiet.
    command
        .env_remove("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC")
        .env("DISABLE_TELEMETRY", "1")
        .env("DISABLE_ERROR_REPORTING", "1");
    let request = json!({ "subtype": "get_usage", "skip_behaviors": true });
    run::question(command, &files.home, request, ANSWERS)
}

impl Office {
    /// Starts looking after the plan. Signing in is noticed within seconds.
    pub fn look_after_plan(self: &std::sync::Arc<Self>) {
        let office = self.clone();
        thread::spawn(move || {
            loop {
                office.look_at_plan();
                thread::sleep(LOOK_AT_SIGN_IN);
            }
        });
    }

    /// Asks about the plan again if something may have changed.
    pub fn look_at_plan(&self) {
        // Whoever waits here finds the answer of the one before
        let _turn = self.asking_plan.lock().unwrap_or_else(|e| e.into_inner());
        let wanted = self.files.account() == Account::Plan;
        let busy = wanted && self.desks().iter().any(|d| d.lock().live.is_some());
        let used = self.used_plan.swap(false, Ordering::SeqCst);
        let stamp = sign_in(&self.files.home);
        if used || Plan::read(&self.files).is_due(now(), &stamp, wanted, busy) {
            self.ask_plan(wanted || used);
        }
    }

    /// Asks about the plan and its limits now, also when agents use the key.
    pub fn read_plan(&self) {
        self.used_plan.store(true, Ordering::SeqCst);
        self.look_at_plan();
    }

    fn ask_plan(&self, limits: bool) {
        let Some(program) = &self.program else { return };
        if self.updating.load(Ordering::SeqCst) {
            return;
        }
        let before = Plan::read(&self.files);
        let mut plan = before.clone();
        plan.refresh(program, &self.path, &self.files, limits);
        plan.save(&self.files);
        if (plan.signed_in, &plan.name) != (before.signed_in, &before.name) {
            // The models that can be used follow from it
            self.tell_all();
        } else {
            self.events.push("account", self.about_account());
        }
    }

    /// Which account Claude's models are used with, and what is known about the plan.
    pub fn about_account(&self) -> Value {
        let plan = Plan::read(&self.files);
        json!({
            "uses": self.files.account(),
            "key": self.files.key().is_some(),
            "plan": {
                "signed_in": plan.signed_in,
                "name": plan.name,
                "has_own_key": plan.has_own_key,
                "limits": plan.limits,
                "extra": plan.extra,
                "read": plan.read,
                "problem": plan.problem,
            },
            "sign_in": SIGN_IN,
        })
    }

    /// The person chooses what agents use from now on. A run that goes on keeps what it has.
    pub fn choose_account(&self, wanted: &str) -> Done {
        let plan = match wanted {
            "plan" if !Plan::read(&self.files).signed_in => {
                return Err(no("Claude Code is not signed in with a Claude plan here.")
                    .hint(format!("Run {SIGN_IN} in a terminal on this server first.")));
            }
            "key" if self.files.key().is_none() => {
                return Err(no("There is no API key yet.").field("key"));
            }
            "plan" => true,
            "key" => false,
            _ => return Err(no("Say what agents use: plan or key.").field("uses")),
        };
        let saved = self.files.choose_plan(plan);
        saved.map_err(|e| crate::office::sentence(e.to_string()))?;
        // The numbers may be old by now
        self.used_plan.fetch_or(plan, Ordering::SeqCst);
        self.tell_all();
        Ok(())
    }
}

/// Why Claude's models cannot be used now, if so.
pub fn missing(files: &Files) -> Option<&'static str> {
    match files.account() {
        Account::Key => None,
        Account::Plan if Plan::read(files).signed_in => None,
        Account::Plan if files.key().is_some() => Some(
            "Claude Code is not signed in with your plan any more, and you chose the plan and not your API key",
        ),
        Account::Plan => Some("Claude's models need your Claude plan or an API key"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::files;

    #[test]
    fn a_plan_has_the_name_that_people_say() {
        for (kind, tier, name) in [
            ("max", "max_5x", "Max 5x"),
            ("pro", "", "Pro"),
            ("pro", "pro", "Pro"),
            ("team", "default_raven", "Team"),
            ("", "", ""),
        ] {
            assert_eq!(name_of(kind, tier), name, "{kind} {tier}");
        }
    }

    #[test]
    fn only_a_plan_counts_as_one() {
        let mut plan = Plan::default();
        let mut say = |logged_in: bool, method: &str| {
            plan.take_account(&json!({
                "loggedIn": logged_in, "authMethod": method, "subscriptionType": "max",
            }));
            (plan.signed_in, plan.has_own_key, plan.name.clone())
        };
        assert_eq!(say(true, "claude.ai"), (true, false, "Max".into()));
        // These are billed for each use
        assert_eq!(say(true, "api_key_helper"), (false, true, "".into()));
        assert_eq!(say(true, "api_key"), (false, true, "".into()));
        assert_eq!(say(true, "oauth_token"), (false, true, "".into()));
        assert_eq!(say(true, "third_party"), (false, true, "".into()));
        assert_eq!(say(true, "console"), (false, false, "".into()));
        assert_eq!(say(false, "none"), (false, false, "".into()));
        assert_eq!(say(false, "claude.ai"), (false, false, "".into()));
    }

    #[test]
    fn the_limits_come_from_what_the_program_says() {
        let week = "2027-01-03T09:00:00+00:00";
        let said = json!({ "rate_limits": {
            "five_hour": { "utilization": 42, "resets_at": "2026-12-29T03:00:00+00:00" },
            "seven_day": { "utilization": 118.5, "resets_at": week },
            "seven_day_opus": null,
            "seven_day_sonnet": { "utilization": null, "resets_at": week },
            "model_scoped": [
                { "display_name": "Fable", "utilization": 7.5, "resets_at": null },
                { "display_name": "Fable", "utilization": 9, "resets_at": null },
            ],
            "extra_usage": { "is_enabled": true },
        } });
        let mut plan = Plan::default();
        plan.take_limits(&said);
        let limits: Vec<_> = plan
            .limits
            .iter()
            .map(|l| (l.name.as_str(), l.used))
            .collect();
        assert_eq!(
            limits,
            [("5 hours", 42.0), ("Week", 100.0), ("Week, Fable", 7.5)]
        );
        assert_eq!(plan.limits[1].resets.as_deref(), Some(week));
        assert!(plan.extra && plan.problem.is_empty());

        // An answer without numbers takes none away
        plan.take_limits(&json!({ "rate_limits": null }));
        assert_eq!(plan.limits.len(), 3);
        assert!(!plan.problem.is_empty());
    }

    #[test]
    fn it_is_asked_again_when_something_changed_or_time_went_by() {
        let plan = Plan {
            signed_in: true,
            tried: 1000,
            stamp: "s".into(),
            ..Plan::default()
        };
        let (soon, later) = (
            PLAN_IN_USE.as_millis() as u64,
            PLAN_AT_REST.as_millis() as u64,
        );
        assert!(!plan.is_due(999 + soon, "s", true, true));
        assert!(plan.is_due(1000 + soon, "s", true, true));
        assert!(!plan.is_due(1000 + soon, "s", true, false));
        assert!(plan.is_due(1000 + later, "s", true, false));
        // Agents use the key
        assert!(!plan.is_due(1000 + later, "s", false, false));
        assert!(plan.is_due(1000, "another", false, false));
        let out = Plan {
            signed_in: false,
            ..plan
        };
        assert!(!out.is_due(1000 + later, "s", true, true));
        // The program did not say whether it is signed in
        let unsure = Plan {
            unsure: true,
            ..out
        };
        assert!(!unsure.is_due(999 + soon, "s", true, true));
        assert!(unsure.is_due(1000 + later, "s", true, false));
    }

    #[test]
    fn what_was_chosen_is_never_changed_for_another_account() {
        let files = files();
        let signed_in = |on: bool| {
            Plan {
                signed_in: on,
                ..Plan::default()
            }
            .save(&files);
        };
        assert!(missing(&files).unwrap().contains("API key"));
        signed_in(true);
        assert_eq!((files.account(), missing(&files)), (Account::Plan, None));
        files.set_key(concat!("sk-ant", "-1")).unwrap();
        // Nothing was chosen, so it stays as it was before there was a plan
        assert_eq!((files.account(), missing(&files)), (Account::Key, None));
        files.choose_plan(true).unwrap();
        assert_eq!((files.account(), missing(&files)), (Account::Plan, None));
        signed_in(false);
        assert!(missing(&files).unwrap().contains("any more"));
        files.choose_plan(false).unwrap();
        assert_eq!((files.account(), missing(&files)), (Account::Key, None));
    }
}

//! Which of Claude's models there are. Claude's program says so itself, without a message and
//! without a key, so a new model shows up as soon as the program knows it. `update.rs` keeps the
//! program up to date.

use std::{
    fs,
    path::Path,
    time::{Duration, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    claude,
    files::{Files, Time, read, write},
    run,
    settings::{MODELS, usual_effort},
};

/// How long Claude's program may take to say which models it knows.
const ANSWERS: Duration = Duration::from_secs(20);

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Model {
    /// What it is called with, such as claude-opus-5-6.
    pub id: String,
    /// What people see, such as Opus 5.6.
    pub name: String,
}

/// What is known about Claude's program and its models. Kept in models.json.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Known {
    /// The first one is chosen for a new agent.
    pub models: Vec<Model>,
    /// Models that were in the list before. Agents and roles may still use them.
    pub older: Vec<Model>,
    pub version: String,
    /// Which file the program was when it was asked. Another one is asked again.
    pub stamp: String,
    /// Why it did not say which models it knows.
    pub unread: String,
    /// When a newer program was last looked for, and why that did not work.
    pub tried: Time,
    pub problem: String,
}

impl Default for Known {
    fn default() -> Self {
        Self {
            models: built_in(),
            older: Vec::new(),
            version: String::new(),
            stamp: String::new(),
            unread: String::new(),
            tried: 0,
            problem: String::new(),
        }
    }
}

fn built_in() -> Vec<Model> {
    let model = |(id, name): (&str, &str)| Model {
        id: id.into(),
        name: name.into(),
    };
    MODELS.map(model).to_vec()
}

impl Known {
    pub fn read(files: &Files) -> Self {
        let known: Option<Self> = read(&files.models());
        known.filter(|k| !k.models.is_empty()).unwrap_or_default()
    }

    pub fn save(&self, files: &Files) {
        let text = serde_json::to_string(self).unwrap_or_default();
        if let Err(error) = write(&files.models(), &text) {
            eprintln!("could not keep the list of models: {error}");
        }
    }

    /// The model for a new agent.
    pub fn first(&self) -> &str {
        &self.models[0].id
    }

    /// Every model that an agent may use: the list, and those that left it.
    fn all(&self) -> Vec<Model> {
        let mut all = self.models.clone();
        for model in self.older.iter().cloned().chain(built_in()) {
            if all.iter().all(|m| m.id != model.id) {
                all.push(model);
            }
        }
        all
    }

    /// Those that are not in the list any more.
    pub fn gone(&self) -> Vec<Model> {
        self.all().split_off(self.models.len())
    }

    pub fn has(&self, id: &str) -> bool {
        self.all().iter().any(|m| m.id == id)
    }

    /// A model by its id, its name such as Opus 5.6, or its kind: opus is the newest Opus.
    pub fn find(&self, wanted: &str) -> Option<String> {
        let all = self.all();
        let same = |m: &&Model| m.id == wanted || m.name.eq_ignore_ascii_case(wanted);
        let kind = |m: &&Model| kind_of(&m.id).0.eq_ignore_ascii_case(wanted);
        // Of the same version, the plain one goes before one with [1m]
        let newest = |m: &&Model| (kind_of(&m.id).1, !m.id.ends_with(']'));
        let found = all.iter().find(same);
        found
            .or_else(|| self.models.iter().filter(kind).max_by_key(newest))
            .map(|m| m.id.clone())
    }

    /// The model of the same kind that is in the list now.
    pub fn newest(&self, id: &str) -> String {
        self.find(&kind_of(id).0).unwrap_or_else(|| id.into())
    }

    /// Takes in what the program said. Models that it does not name any more stay usable.
    fn learn(&mut self, version: String, said: Vec<Model>) {
        let before = self.all();
        self.models = with_newer(said);
        self.older = before;
        self.older = self.gone();
        self.version = version;
    }

    /// Asks the program, and keeps the list as it was if that does not work.
    pub fn refresh(&mut self, program: &Path, path: &str, files: &Files) {
        self.stamp = stamp(program);
        self.unread = match ask(program, path, files) {
            Ok((version, said)) => {
                self.learn(version, said);
                String::new()
            }
            Err(problem) => problem,
        };
    }

    /// The list for the page, with the effort each model usually gets.
    pub fn view(&self) -> Vec<Value> {
        let view = |m: &Model| serde_json::json!({ "id": m.id, "name": m.name, "usual": usual_effort(&m.id) });
        self.models.iter().map(view).collect()
    }
}

/// Which file a program is now. An update changes it.
pub fn stamp(program: &Path) -> String {
    let Ok(file) = program.canonicalize() else {
        return String::new();
    };
    let about = fs::metadata(&file).ok();
    let changed = about.as_ref().and_then(|a| a.modified().ok());
    let changed = changed.and_then(|t| t.duration_since(UNIX_EPOCH).ok());
    format!(
        "{} {} {}",
        file.display(),
        about.map_or(0, |a| a.len()),
        changed.map_or(0, |t| t.as_nanos())
    )
}

/// The kind of a model and its version: opus and 5, 6 for claude-opus-5-6. A date at the end
/// does not count.
fn kind_of(id: &str) -> (String, Vec<u32>) {
    let plain = id.strip_prefix("claude-").unwrap_or(id);
    let plain = plain.split('[').next().unwrap_or_default();
    let (numbers, words): (Vec<&str>, Vec<&str>) = plain
        .split('-')
        .partition(|part| part.parse::<u32>().is_ok());
    let version = numbers.iter().filter(|n| n.len() < 8);
    (
        words.join("-"),
        version.filter_map(|n| n.parse().ok()).collect(),
    )
}

/// The name of a model as people say it, from its id.
fn name_of(id: &str) -> Option<String> {
    let (kind, version) = kind_of(id.strip_prefix("claude-").map(|_| id)?);
    let mut letters = kind.chars();
    let first = letters.next()?.to_uppercase();
    if version.is_empty() {
        return None;
    }
    let version: Vec<_> = version.iter().map(u32::to_string).collect();
    let long = if id.ends_with("[1m]") { " (1M)" } else { "" };
    Some(format!(
        "{first}{} {}{long}",
        letters.as_str(),
        version.join(".")
    ))
}

/// An older program does not know the newest models, but this plugin may.
fn with_newer(mut said: Vec<Model>) -> Vec<Model> {
    for model in built_in() {
        let (kind, version) = kind_of(&model.id);
        let same = |m: &Model| kind_of(&m.id).0 == kind;
        let Some(at) = said.iter().position(same) else {
            continue;
        };
        if said.iter().all(|m| !same(m) || kind_of(&m.id).1 < version) {
            said.insert(at, model);
        }
    }
    said
}

/// Asks Claude's program for its version and its models. This sends no message to a model.
fn ask(program: &Path, path: &str, files: &Files) -> Result<(String, Vec<Model>), String> {
    let mut command = claude::clean(program, path, files);
    command.args([
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--setting-sources",
        "user",
        "--strict-mcp-config",
        "--no-session-persistence",
        // Nothing starts here, so the person's own hooks for a start stay out
        "--settings",
        r#"{"disableAllHooks":true}"#,
    ]);
    let question =
        r#"{"type":"control_request","request_id":"models","request":{"subtype":"initialize"}}"#;
    let (_, said) = run::output(command, &files.home, format!("{question}\n"), ANSWERS)?;
    let mut lines = said
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok());
    let answer = lines.find(|l| l["type"] == "control_response");
    let answer = answer.map(|mut a| a["response"]["response"].take());
    let models = answer.as_ref().map(models_in).unwrap_or_default();
    if models.is_empty() {
        return Err("Claude's program did not say which models it knows".into());
    }
    let version = answer.and_then(|a| Some(a["claude_code_version"].as_str()?.to_string()));
    Ok((version.unwrap_or_default(), models))
}

fn models_in(answer: &Value) -> Vec<Model> {
    let mut models: Vec<Model> = Vec::new();
    for one in answer["models"].as_array().into_iter().flatten() {
        let id = one["resolvedModel"].as_str().or(one["value"].as_str());
        let Some(id) = id.filter(|id| is_id(id)) else {
            continue;
        };
        if models.iter().any(|m| m.id == id) {
            continue;
        }
        let shown = one["displayName"].as_str().unwrap_or(id);
        models.push(Model {
            name: name_of(id).unwrap_or_else(|| shown.chars().take(60).collect()),
            id: id.into(),
        });
    }
    models
}

/// It becomes an argument and goes into files. Short names such as `opus` are left out: they do
/// not say which model it is.
fn is_id(id: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric() || "-._[]:/@".contains(c);
    id.starts_with("claude-") && id.len() <= 100 && id.chars().all(plain)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::files::tests::files;

    fn list(ids: &[&str]) -> Vec<Model> {
        let model = |id: &&str| Model {
            id: id.to_string(),
            name: name_of(id).unwrap_or_default(),
        };
        ids.iter().map(model).collect()
    }

    fn ids(models: &[Model]) -> Vec<&str> {
        models.iter().map(|m| m.id.as_str()).collect()
    }

    #[test]
    fn a_name_comes_from_the_id() {
        for (id, name) in [
            ("claude-opus-5-6", Some("Opus 5.6")),
            ("claude-opus-6", Some("Opus 6")),
            ("claude-opus-5[1m]", Some("Opus 5 (1M)")),
            ("claude-haiku-4-5-20251001", Some("Haiku 4.5")),
            ("claude-3-5-sonnet-20241022", Some("Sonnet 3.5")),
            ("claude-next", None),
            ("claude-7", None),
            ("opus", None),
            ("gpt-6", None),
        ] {
            assert_eq!(name_of(id).as_deref(), name, "{id}");
        }
        for (id, name) in MODELS {
            assert_eq!(name_of(id).as_deref(), Some(name));
        }
    }

    #[test]
    fn the_programs_answer_becomes_a_list() {
        let long = format!("claude-{}", "x".repeat(94));
        let answer = json!({ "models": [
            { "value": "default", "resolvedModel": "claude-opus-6-1", "displayName": "Default" },
            { "value": "opus", "resolvedModel": "claude-opus-6-1", "displayName": "Opus" },
            { "value": "saga", "resolvedModel": "claude-saga", "displayName": "Saga" },
            // Older versions only gave the short name
            { "value": "haiku", "displayName": "Haiku" },
            { "value": "default", "displayName": "Default" },
            { "value": "--help" }, { "value": "claude-a b" }, { "value": "" }, { "value": &long }, 5,
        ] });
        let models = models_in(&answer);
        assert_eq!(ids(&models), ["claude-opus-6-1", "claude-saga"]);
        let names: Vec<_> = models.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["Opus 6.1", "Saga"]);
        assert!(models_in(&json!({})).is_empty());
        assert!(is_id(&long[..100]));
    }

    #[test]
    fn an_older_program_does_not_hide_the_models_known_here() {
        let old = with_newer(list(&[
            "claude-opus-5[1m]",
            "claude-sonnet-5-6",
            "claude-haiku-6",
        ]));
        assert_eq!(
            ids(&old),
            [
                "claude-opus-5-6",
                "claude-opus-5[1m]",
                "claude-sonnet-5-6",
                "claude-haiku-6"
            ]
        );
    }

    #[test]
    fn a_model_that_left_the_list_can_still_be_used() {
        let mut known = Known::default();
        assert_eq!(known.first(), MODELS[0].0);
        assert!(known.gone().is_empty());
        let new = ["claude-opus-6-1", "claude-sonnet-5-6"];
        known.learn("3.0.0".into(), list(&new));
        known.learn("3.0.1".into(), list(&["claude-opus-7"]));
        assert_eq!(
            (known.first(), known.version.as_str()),
            ("claude-opus-7", "3.0.1")
        );
        assert!(known.has("claude-opus-6-1") && known.has("claude-opus-5-6"));
        assert!(!known.has("claude-opus-9") && !known.has("opus"));
        let gone = known.gone();
        assert_eq!(gone.len(), 5, "each is there once: {gone:?}");
        assert!(!ids(&gone).contains(&"claude-opus-7"));

        let find = |wanted: &str| known.find(wanted);
        assert_eq!(find("Opus").as_deref(), Some("claude-opus-7"));
        assert_eq!(find("opus 6.1").as_deref(), Some("claude-opus-6-1"));
        assert_eq!(find("claude-opus-5-6").as_deref(), Some("claude-opus-5-6"));
        assert_eq!(find("gpt"), None);
        // No Sonnet is in the list now, so there is no newest one
        assert_eq!(find("sonnet"), None);
        assert_eq!(known.newest("claude-opus-5-6"), "claude-opus-7");
        assert_eq!(known.newest("claude-sonnet-5-6"), "claude-sonnet-5-6");

        // Whatever the order of the program
        let mixed = [
            "claude-opus-7",
            "claude-opus-7-1[1m]",
            "claude-opus-7-1",
            "claude-haiku-9",
        ];
        known.learn("3.0.2".into(), list(&mixed));
        assert_eq!(known.find("opus").as_deref(), Some("claude-opus-7-1"));
    }

    #[test]
    fn what_is_known_is_kept() {
        let files = files();
        assert_eq!(Known::read(&files), Known::default());
        let mut known = Known::default();
        known.learn("3.0.0".into(), list(&["claude-opus-6-1"]));
        known.save(&files);
        assert_eq!(Known::read(&files), known);
        write(&files.models(), r#"{"models":[]}"#).unwrap();
        assert_eq!(Known::read(&files), Known::default());
    }

    #[test]
    fn another_file_is_another_program() {
        let dir = crate::testing::temp_dir();
        let [one, two, link] = ["one", "two", "claude"].map(|name| dir.join(name));
        fs::write(&one, "1").unwrap();
        fs::write(&two, "22").unwrap();
        std::os::unix::fs::symlink(&one, &link).unwrap();
        let first = stamp(&link);
        assert!(first.contains("/one 1 "), "{first}");
        assert_eq!(first, stamp(&one));
        fs::remove_file(&link).unwrap();
        assert_eq!(stamp(&link), "");
        std::os::unix::fs::symlink(&two, &link).unwrap();
        assert_ne!(first, stamp(&link));
        // The same file, installed again
        fs::File::open(&one)
            .unwrap()
            .set_modified(UNIX_EPOCH)
            .unwrap();
        assert_ne!(first, stamp(&one));
    }
}

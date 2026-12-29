//! One AI step for another plugin, such as Workflow: `mainlib-agents step` reads JSON, runs
//! Claude's program once and prints one line of JSON. The result is kept by its id, so asking
//! again never runs, or pays for, the same step twice.

use std::{
    fs::{self, File, TryLockError},
    io::{self, Read},
    path::{Path, PathBuf},
    time::Duration,
};

use serde::{Deserialize, Serialize};

use crate::{
    claude,
    files::{Files, write},
    local::{self, Local},
    memory,
    models::Known,
    record::{Choice, Tokens},
    run,
    settings::{LIMIT, usual_effort},
    update,
};

#[derive(Deserialize)]
struct Step {
    id: String,
    /// What sort of step it is, such as summary. Only for the instructions.
    #[serde(default)]
    kind: String,
    prompt: String,
    /// What the step works on: text, or any JSON.
    #[serde(default)]
    input: serde_json::Value,
    #[serde(default)]
    model: String,
    #[serde(default)]
    effort: String,
    /// Without it the step may change files in `folder`. It can never run commands.
    #[serde(default = "yes")]
    read_only: bool,
    #[serde(default)]
    folder: String,
    #[serde(default)]
    token_budget: Option<u64>,
    /// Seconds.
    #[serde(default)]
    time_limit: Option<u64>,
}

fn yes() -> bool {
    true
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Outcome {
    Done,
    Failed,
    /// It was cut off, so nobody knows how far it came. It is not run again.
    Unknown,
}

#[derive(Debug, Deserialize, PartialEq, Serialize)]
struct Outcomes {
    status: Outcome,
    text: String,
    tokens: Tokens,
    cost: f64,
    error: Option<String>,
}

fn failed(status: Outcome, error: impl Into<String>) -> Outcomes {
    Outcomes {
        status,
        text: String::new(),
        tokens: Tokens::default(),
        cost: 0.0,
        error: Some(error.into()),
    }
}

pub fn command() -> Result<(), String> {
    let mut text = String::new();
    io::stdin()
        .take(8 * 1024 * 1024)
        .read_to_string(&mut text)
        .map_err(|e| e.to_string())?;
    let files = Files::of_this_person()?;
    let path = claude::persons_path(&files.home);
    let outcome = match serde_json::from_str(&text) {
        Ok(step) => perform(&step, &files, &path),
        Err(error) => failed(
            Outcome::Failed,
            format!("The step could not be read: {error}"),
        ),
    };
    println!(
        "{}",
        serde_json::to_string(&outcome).map_err(|e| e.to_string())?
    );
    Ok(())
}

fn perform(step: &Step, files: &Files, path: &str) -> Outcomes {
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    if step.id.is_empty() || step.id.len() > 150 || !step.id.chars().all(plain) {
        return failed(Outcome::Failed, "The id may have letters, digits, - and _");
    }
    let file = files.state.join("steps").join(format!("{}.json", step.id));
    let mark = file.with_extension("begun");
    // Whoever holds the lock runs the step. Anyone else waits here for the result.
    let lock = write_mark(&mark).and_then(|()| File::open(&mark));
    let lock = match lock {
        Ok(lock) => lock,
        Err(error) => return failed(Outcome::Failed, format!("{}: {error}", mark.display())),
    };
    let first = match lock.try_lock() {
        Ok(()) => true,
        Err(TryLockError::WouldBlock) => lock.lock().is_err(),
        Err(TryLockError::Error(error)) => return failed(Outcome::Failed, error.to_string()),
    };
    if let Some(known) = fs::read_to_string(&file)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
    {
        return known;
    }
    let begun = fs::read_to_string(&mark).is_ok_and(|text| !text.is_empty());
    if begun || !first {
        return failed(Outcome::Unknown, "This step was cut off before it was done");
    }
    // An update can take minutes. A step that is given up until then has not begun
    let _in_use = update::in_use(files);
    if let Err(error) = fs::write(&mark, "begun") {
        return failed(Outcome::Failed, format!("{}: {error}", mark.display()));
    }
    let outcome = attempt(step, files, path).unwrap_or_else(|e| failed(Outcome::Failed, e));
    if let Err(error) = write(&file, &serde_json::to_string(&outcome).unwrap_or_default()) {
        eprintln!("could not keep the result of a step: {error}");
    }
    outcome
}

/// Makes the file that says a step has begun, empty at first.
fn write_mark(mark: &Path) -> io::Result<()> {
    if !mark.exists() {
        write(mark, "")?;
    }
    Ok(())
}

/// A model by its id, its name such as Opus 5.6, or its kind such as opus.
fn model(wanted: &str, known: &Known) -> Result<String, String> {
    if wanted.is_empty() {
        return Ok(known.first().into());
    }
    if wanted.starts_with(local::PREFIX) {
        return Ok(wanted.into());
    }
    let found = known.find(wanted);
    found.ok_or_else(|| format!("The model {wanted} is not known here"))
}

fn attempt(step: &Step, files: &Files, path: &str) -> Result<Outcomes, String> {
    let model = model(&step.model, &Known::read(files))?;
    let effort = if step.effort.is_empty() {
        usual_effort(&model)
    } else {
        &step.effort
    };
    let with = Choice {
        effort: effort.into(),
        thinking: true,
        model: model.clone(),
    };
    let mut locals = local::read(&files.settings)?;
    let name = model.strip_prefix(local::PREFIX);
    let unknown = |m: &&mut Local| Some(m.name.as_str()) == name && m.memory.is_none();
    if let Some(local) = locals.iter_mut().find(unknown) {
        local.memory = memory::ask(local).ok();
    }
    let program = claude::find(path).ok_or("Claude's program is not installed for this person")?;
    let mut command = claude::command(&program, path, files, &with, &locals)?;
    let (place, tools) = match (step.read_only, step.folder.as_str()) {
        (true, "") => (files.state.join("steps"), ""),
        (true, folder) => (PathBuf::from(folder), "Read,Glob,Grep"),
        (false, "") => return Err("A step that changes files needs a folder".into()),
        (false, folder) => (PathBuf::from(folder), "Read,Glob,Grep,Edit,Write"),
    };
    if !place.is_dir() {
        return Err(format!("There is no folder {}", place.display()));
    }
    command.args(claude::output_args());
    command.args([
        "--model",
        model.strip_prefix(local::PREFIX).unwrap_or(&model),
    ]);
    if !model.starts_with(local::PREFIX) {
        command.args(["--effort", effort, "--max-budget-usd", &LIMIT.to_string()]);
    }
    command.args([
        "--tools",
        tools,
        "--allowedTools",
        tools,
        "--setting-sources",
        "user",
        "--strict-mcp-config",
        "--no-session-persistence",
        "--permission-prompts",
        "none",
        "--permission-mode",
        if step.read_only {
            "default"
        } else {
            "acceptEdits"
        },
    ]);
    let kind = if step.kind.is_empty() {
        "step"
    } else {
        &step.kind
    };
    command.args([
        "--append-system-prompt",
        &format!(
            "You do one {kind} step of an automated workflow. Nobody can answer questions. \
         Your last message is the result that the next step gets, so give only that."
        ),
    ]);
    let prompt = match &step.input {
        serde_json::Value::Null => step.prompt.clone(),
        serde_json::Value::String(text) => format!("{}\n\n<input>\n{text}\n</input>", step.prompt),
        other => format!("{}\n\n<input>\n{other}\n</input>", step.prompt),
    };
    let longest = Duration::from_secs(step.time_limit.unwrap_or(600).clamp(1, 24 * 3600));
    let plan = run::uses_plan(&with, &command);
    let out = run::plain_with(command, &place, prompt, longest, step.token_budget, plan)?;
    let used = out.tokens.input + out.tokens.output;
    let over = step.token_budget.filter(|most| used > *most);
    let error = match (over, out.problem) {
        (Some(most), _) => Some(format!(
            "It used {used} tokens, more than its budget of {most}"
        )),
        (None, problem) => problem,
    };
    Ok(Outcomes {
        status: if error.is_none() {
            Outcome::Done
        } else {
            Outcome::Failed
        },
        text: out.text,
        tokens: out.tokens,
        cost: if model.starts_with(local::PREFIX) {
            0.0
        } else {
            out.cost
        },
        error,
    })
}

#[cfg(test)]
mod tests {
    use std::{thread, time::Instant};

    use serde_json::{Value, json};

    use super::*;
    use crate::whole_tests::Place;

    fn step(changes: Value) -> Step {
        let mut step = json!({ "id": "run-1", "prompt": "Hello" });
        for (key, value) in changes.as_object().unwrap() {
            step[key] = value.clone();
        }
        serde_json::from_value(step).unwrap()
    }

    fn perform_in(place: &Place, changes: Value) -> Outcomes {
        perform(&step(changes), &place.office.files, &place.office.path)
    }

    #[test]
    fn a_step_takes_the_newest_model() {
        let files = crate::files::tests::files();
        let mut known = Known::default();
        assert_eq!(model("", &known).unwrap(), "claude-opus-5-6");
        known.models[0].id = "claude-opus-6-1".into();
        known.models[0].name = "Opus 6.1".into();
        known.save(&files);
        let known = Known::read(&files);
        for (wanted, id) in [
            ("", "claude-opus-6-1"),
            ("opus", "claude-opus-6-1"),
            ("opus 6.1", "claude-opus-6-1"),
            ("Opus 5.6", "claude-opus-5-6"),
            ("local:x", "local:x"),
        ] {
            assert_eq!(model(wanted, &known).unwrap(), id, "{wanted}");
        }
        assert!(
            model("gpt", &known)
                .unwrap_err()
                .contains("gpt is not known")
        );
    }

    #[test]
    fn a_step_runs_once_and_its_result_is_kept() {
        let place = Place::new();
        let first = perform_in(&place, json!({ "input": { "a": 1 }, "model": "haiku 5.5" }));
        assert_eq!(
            (first.status, first.text.as_str()),
            (Outcome::Done, "Hello there")
        );
        assert_eq!(
            (first.tokens.input, first.tokens.output, first.cost),
            (100, 10, 0.1)
        );
        assert!(
            place
                .file("prompts")
                .contains("<input>\n{\"a\":1}\n</input>")
        );
        let args = place.file("args");
        assert!(args.contains("--model claude-haiku-5-5"));
        assert!(
            args.contains("--tools  --allowedTools"),
            "it gets no tools: {args}"
        );
        assert_eq!(perform_in(&place, json!({ "prompt": "Other" })), first);
        assert_eq!(place.file("count").trim(), "1");
    }

    #[test]
    fn a_step_with_the_plan_uses_no_key() {
        let place = Place::signed(crate::whole_tests::plan::IN);
        place.office.read_plan();
        let good = perform_in(&place, json!({}));
        assert_eq!(
            (good.status, good.text.as_str()),
            (Outcome::Done, "Hello there")
        );
        assert!(!place.file("args").contains("apiKeyHelper"));
        place.says("source", "apiKeyHelper");
        let bad = perform_in(&place, json!({ "id": "run-2", "prompt": "wait" }));
        assert_eq!(bad.status, Outcome::Failed);
        assert!(bad.error.unwrap().contains("you chose your plan"));
    }

    #[test]
    fn a_step_with_the_key_goes_on_when_the_program_says_so() {
        let place = Place::signed(crate::whole_tests::plan::IN);
        let key = concat!("sk-ant", "-a-key-for-tests");
        place.office.files.set_key(key).unwrap();
        place.says("source", "apiKeyHelper");
        let good = perform_in(&place, json!({}));
        assert_eq!((good.status, good.error), (Outcome::Done, None));
        assert!(place.file("args").contains("apiKeyHelper"));
    }

    #[test]
    fn a_step_that_waits_for_an_update_has_not_begun() {
        let place = Place::new();
        let files = &place.office.files;
        let update = File::create(files.state.join("program.lock")).unwrap();
        update.lock().unwrap();
        thread::scope(|scope| {
            let step = scope.spawn(|| perform_in(&place, json!({})));
            thread::sleep(Duration::from_millis(300));
            let mark = files.state.join("steps/run-1.begun");
            assert_eq!(fs::read_to_string(mark).unwrap(), "");
            update.unlock().unwrap();
            assert_eq!(step.join().unwrap().status, Outcome::Done);
        });
    }

    #[test]
    fn a_step_asks_a_local_model_for_the_size_of_its_memory() {
        let place = Place::new();
        let body = r#"{"models":[{"name":"m","model":"m","context_length":65536}]}"#;
        let url = memory::tests::server("/api/ps", body);
        let model = Local {
            name: "m".into(),
            via: "Ollama".into(),
            url,
            think: false,
            memory: None,
        };
        local::add(&place.office.files.settings, &model).unwrap();
        fs::write(
            place.bin.join("claude"),
            "#!/bin/bash\nenv >\"$(dirname \"$0\")/env\"\n",
        )
        .unwrap();
        perform_in(&place, json!({ "model": "local:m" }));
        let env = place.file("env");
        assert!(env.contains("CLAUDE_CODE_MAX_OUTPUT_TOKENS=8192"), "{env}");
    }

    #[test]
    fn a_step_that_was_cut_off_is_not_run_again() {
        let place = Place::new();
        let mark = place.office.files.state.join("steps/run-1.begun");
        write(&mark, "begun").unwrap();
        assert_eq!(perform_in(&place, json!({})).status, Outcome::Unknown);
        assert_eq!(place.file("count"), "");
    }

    #[test]
    fn asking_while_it_runs_waits_for_the_same_result() {
        let place = Place::new();
        thread::scope(|scope| {
            let first = scope.spawn(|| perform_in(&place, json!({ "prompt": "wait" })));
            while place.file("count").trim() != "1" {
                thread::sleep(Duration::from_millis(5));
            }
            let second = scope.spawn(|| perform_in(&place, json!({ "prompt": "wait" })));
            thread::sleep(Duration::from_millis(50));
            place.go();
            let first = first.join().unwrap();
            assert_eq!(first.text, "Waiting and done");
            assert_eq!(second.join().unwrap(), first);
        });
        assert_eq!(place.file("count").trim(), "1");
    }

    #[test]
    fn limits_and_mistakes_are_told() {
        let place = Place::new();
        let began = Instant::now();
        let slow = perform_in(&place, json!({ "prompt": "wait", "time_limit": 1 }));
        assert!(slow.error.unwrap().contains("longer than 1 seconds"));
        assert!(began.elapsed() < Duration::from_secs(8));
        let error = |changes: Value| {
            let outcome = perform_in(&place, changes);
            assert_eq!(outcome.status, Outcome::Failed);
            outcome.error.unwrap()
        };
        assert!(error(json!({ "id": "b", "token_budget": 50 })).contains("budget of 50"));
        assert!(error(json!({ "id": "c", "prompt": "fail" })).contains("401"));
        assert!(error(json!({ "id": "d", "model": "gpt" })).contains("gpt"));
        assert!(error(json!({ "id": "e", "read_only": false })).contains("needs a folder"));
        assert!(error(json!({ "id": "../x" })).contains("id"));
        assert!(error(json!({ "id": "f", "folder": "/no/such" })).contains("no folder"));
    }

    #[test]
    fn a_step_may_change_files_only_in_the_folder_it_was_given() {
        let place = Place::new();
        let folder = place.project.display().to_string();
        let done = perform_in(
            &place,
            json!({ "prompt": "write", "read_only": false, "folder": folder }),
        );
        assert_eq!(done.status, Outcome::Done);
        assert!(place.project.join("new.txt").exists());
        let args = place.file("args");
        assert!(args.contains("--allowedTools Read,Glob,Grep,Edit,Write"));
        assert!(args.contains("--permission-prompts none --permission-mode acceptEdits"));
    }
}

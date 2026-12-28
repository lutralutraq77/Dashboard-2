//! Keeps Claude's program up to date. A run turns the program's own updates off, so on a server
//! where nobody else starts it, it would stay old, and so would its list of models.

use std::{
    fs::{self, File, TryLockError},
    path::Path,
    sync::{Arc, atomic::Ordering},
    thread,
};

use serde_json::{Value, json};

use crate::{
    claude,
    files::{Files, now},
    models::{Known, stamp},
    office::{Done, Office, no},
    record::line,
    run,
    settings::{LOOK_FOR_PROGRAM, UPDATE_EVERY, UPDATE_FOR},
};

/// Where the person and the server's administrator can turn updates off.
const MANAGED: &str = "/etc/claude-code/managed-settings.json";
const OFF: [&str; 3] = [
    "DISABLE_AUTOUPDATER",
    "DISABLE_UPDATES",
    "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC",
];

fn lock_file(files: &Files) -> Option<File> {
    fs::create_dir_all(&files.state).ok()?;
    let mut options = File::options();
    let options = options.create(true).truncate(false).write(true);
    options.open(files.state.join("program.lock")).ok()
}

/// Held while Claude's program works, here or for a step of a workflow. An update waits for
/// that, and whoever wants to start the program waits for an update.
pub fn in_use(files: &Files) -> Option<File> {
    let file = lock_file(files)?;
    file.lock_shared().ok()?;
    Some(file)
}

/// The same for who does not want to stand still: an error while the program is being updated.
pub fn try_in_use(files: &Files) -> Result<Option<File>, TryLockError> {
    let Some(file) = lock_file(files) else {
        return Ok(None);
    };
    match file.try_lock_shared() {
        Err(TryLockError::WouldBlock) => Err(TryLockError::WouldBlock),
        _ => Ok(Some(file)),
    }
}

fn turns_off(settings: &Value) -> bool {
    OFF.iter().any(|name| match &settings["env"][name] {
        Value::String(text) => is_on(text),
        other => *other == true || *other == 1,
    })
}

fn is_on(text: &str) -> bool {
    ["1", "true", "yes", "on"].contains(&text.trim().to_lowercase().as_str())
}

/// Whether the program may be updated without being asked. These are the program's own settings.
fn by_itself(home: &Path, managed: &Path) -> bool {
    let off = |file: &Path| {
        let text = fs::read_to_string(file).unwrap_or_default();
        serde_json::from_str(&text).is_ok_and(|settings| turns_off(&settings))
    };
    !off(&home.join(".claude/settings.json")) && !off(managed)
}

/// What came of an update, from what the program printed. No problem is an empty text.
fn problem_in(worked: bool, said: &str) -> String {
    if worked && (said.contains("up to date") || said.contains("to version ")) {
        return String::new();
    }
    let usual = [
        "Current version",
        "Checking for",
        "New version",
        "Installing",
        "Using ",
    ];
    let mut lines = said.lines().map(str::trim).filter(|l| !l.is_empty());
    let words = lines.find(|l| !usual.iter().any(|u| l.starts_with(u)));
    words.map_or("The update did not work".into(), line)
}

fn update(program: &Path, path: &str, files: &Files) -> String {
    let mut command = claude::clean(program, path, files);
    // Without these it would not look for a newer one
    command
        .env_remove("DISABLE_AUTOUPDATER")
        .env_remove("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC")
        .arg("update");
    match run::output(command, &files.home, String::new(), UPDATE_FOR) {
        Ok((worked, said)) => problem_in(worked, &said),
        Err(problem) => problem,
    }
}

impl Office {
    /// Starts looking after the program and its list of models.
    pub fn look_after_program(self: &Arc<Self>) {
        let office = self.clone();
        thread::spawn(move || {
            // The list may also depend on the account, so it is asked for at every start
            office.learn_models();
            loop {
                office.look_at_program();
                thread::sleep(LOOK_FOR_PROGRAM);
            }
        });
    }

    /// Asks for the models again if the program was changed, and updates it once a day.
    pub fn look_at_program(self: &Arc<Self>) {
        let Some(program) = &self.program else { return };
        let known = Known::read(&self.files);
        if known.stamp != stamp(program) && !self.updating.load(Ordering::SeqCst) {
            self.learn_models();
        }
        let due = now().saturating_sub(known.tried) >= UPDATE_EVERY.as_millis() as u64;
        if due && by_itself(&self.files.home, Path::new(MANAGED)) {
            // If an agent works now, the next look tries again
            let _ = self.update_program();
        }
    }

    pub fn learn_models(&self) {
        let Some(program) = &self.program else { return };
        let _turn = self.learning.lock().unwrap_or_else(|e| e.into_inner());
        let before = Known::read(&self.files);
        let mut known = before.clone();
        known.refresh(program, &self.path, &self.files);
        if known != before {
            known.save(&self.files);
            self.tell_all();
        }
    }

    /// Looks for a newer program and installs it, while no agent works.
    pub fn update_program(self: &Arc<Self>) -> Done {
        let Some(program) = self.program.clone() else {
            return Err(
                no("Claude's program is not installed for you on this server.")
                    .hint(format!("See {}.", claude::INSTALL)),
            );
        };
        let lock = lock_file(&self.files);
        let lock = lock.ok_or_else(|| no("The folder of this plugin cannot be written."))?;
        if self.updating.swap(true, Ordering::SeqCst) {
            return Err(no("It is being updated already."));
        }
        if lock.try_lock().is_err() {
            self.updating.store(false, Ordering::SeqCst);
            return Err(no("An agent is working with Claude's program.")
                .hint("Try again when it has finished."));
        }
        self.tell_all();
        let office = self.clone();
        thread::spawn(move || {
            let problem = update(&program, &office.path, &office.files);
            {
                let _turn = office.learning.lock().unwrap_or_else(|e| e.into_inner());
                let mut known = Known::read(&office.files);
                (known.tried, known.problem) = (now(), problem);
                known.save(&office.files);
            }
            office.learn_models();
            drop(lock);
            office.updating.store(false, Ordering::SeqCst);
            // A newer program may say more about the plan
            office.used_plan.store(true, Ordering::SeqCst);
            office.tell_all();
        });
        Ok(())
    }

    /// What the page says about Claude's program.
    pub fn about_program(&self, known: &Known) -> Value {
        json!({
            "version": known.version,
            "tried": known.tried,
            "problem": known.problem,
            "unread": known.unread,
            "updating": self.updating.load(Ordering::SeqCst),
            "by_itself": by_itself(&self.files.home, Path::new(MANAGED)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{files::write, testing::temp_dir};

    #[test]
    fn the_programs_own_settings_turn_updates_off() {
        let home = temp_dir();
        let own = home.join(".claude/settings.json");
        let managed = home.join("managed.json");
        let with = |file: &Path, text: &str| {
            write(file, text).unwrap();
            let on = by_itself(&home, &managed);
            fs::remove_file(file).unwrap();
            on
        };
        assert!(by_itself(&home, &managed));
        for off in [
            r#"{"env":{"DISABLE_AUTOUPDATER":"1"}}"#,
            r#"{"env":{"DISABLE_AUTOUPDATER":"True"}}"#,
            r#"{"env":{"DISABLE_AUTOUPDATER":true}}"#,
            r#"{"env":{"DISABLE_UPDATES":1}}"#,
            r#"{"env":{"CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC":"1"}}"#,
        ] {
            assert!(!with(&own, off) && !with(&managed, off), "{off}");
        }
        for on in [
            r#"{"env":{"DISABLE_AUTOUPDATER":"0"}}"#,
            r#"{"env":{"DISABLE_AUTOUPDATER":false,"OTHER":"1"}}"#,
            "{}",
            "not json",
        ] {
            assert!(with(&own, on) && with(&managed, on), "{on}");
        }
    }

    #[test]
    fn what_the_program_says_about_an_update_is_understood() {
        // As version 2.1.358 says it
        let start = "Current version: 2.1.250\nChecking for updates to latest version...\n";
        let is = |worked, more: &str| problem_in(worked, &format!("{start}{more}"));
        assert_eq!(is(true, "Claude Code is up to date (2.1.250)\n"), "");
        let new = "New version available: 2.1.358 (current: 2.1.250)\nInstalling update...\nUsing global installation update method...\n";
        let done = format!("{new}Successfully updated from 2.1.250 to version 2.1.358");
        assert_eq!(is(true, &done), "");
        assert_eq!(
            is(false, "Couldn't check for updates\nMore about that"),
            "Couldn't check for updates"
        );
        assert_eq!(is(false, &format!("{new}No permission")), "No permission");
        assert_eq!(
            problem_in(true, "Updates are disabled by your administrator."),
            "Updates are disabled by your administrator."
        );
        assert_eq!(
            is(false, "Claude Code is up to date"),
            "Claude Code is up to date"
        );
        assert_eq!(is(false, ""), "The update did not work");
    }

    #[test]
    fn an_update_and_work_keep_out_of_each_others_way() {
        let files = crate::files::tests::files();
        let work = in_use(&files).unwrap();
        let more = in_use(&files).unwrap();
        let update = lock_file(&files).unwrap();
        let third = try_in_use(&files).unwrap();
        assert!(third.is_some() && update.try_lock().is_err());
        drop((work, more, third));
        assert!(update.try_lock().is_ok());
        assert!(try_in_use(&files).is_err());
        let waits = lock_file(&files).unwrap();
        assert!(waits.try_lock_shared().is_err());
    }
}

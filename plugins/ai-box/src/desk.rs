//! The files of a project and their changes. All of it is done by a small program (desk.py) in a box
//! of its own, with the same walls as Claude's: a link or a git setting that Claude made could lead
//! anywhere, and in there it leads to nothing.

use std::{
    io::BufReader,
    path::Path,
    sync::{
        Arc, Mutex, MutexGuard, TryLockError,
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use plugin_kit::Refusal;
use serde_json::{Value, json};

use crate::{
    boxes::{Boxes, Done, next_line},
    outside::{Outside, Stopper, reason, writer},
    settings::{DESK_IDLE, MESSAGE, SHORT, TO_CLOSE},
};

const PROGRAM: &str = include_str!("desk.py");

pub struct Desk {
    input: Sender<String>,
    stopper: Stopper,
    /// Its answers, in the order of the requests. One request at a time.
    answers: Mutex<Receiver<String>>,
    used: Sender<()>,
    /// What ai-box said when the box closed. Nothing while it is open.
    closed: Arc<Mutex<Option<String>>>,
}

fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

impl Desk {
    /// Opens the box. `closed` is called when it is gone.
    fn open(
        outside: &Outside,
        folder: &Path,
        closed: impl FnOnce() + Send + 'static,
    ) -> Result<Self, Refusal> {
        let words = |e: std::io::Error| Refusal::new(format!("The box could not be started: {e}."));
        let mut running = outside.start(folder, &["shell"]).map_err(words)?;
        let (out, err) = (running.child.stdout.take(), running.child.stderr.take());
        let input = running.input().map(writer);
        let input = input.ok_or_else(|| Refusal::new("The box takes no input."))?;
        // Python takes the place of the shell, and the lines after this one are for it
        let start = format!("exec python3 -I -u -c {}\n", quoted(PROGRAM));
        let _ = input.send(start);
        let stopper = running.stopper();

        let (used, uses) = mpsc::channel::<()>();
        let idle = stopper.clone();
        thread::spawn(move || {
            while let Ok(()) = uses.recv_timeout(DESK_IDLE) {}
            idle.stop();
        });
        let said = thread::spawn(move || {
            let mut last = String::new();
            let mut lines = err.map(BufReader::new);
            while let Some(line) = lines.as_mut().and_then(next_line) {
                if !line.trim().is_empty() {
                    last = line;
                }
            }
            last
        });
        let (answer, answers) = mpsc::channel();
        let why = Arc::new(Mutex::new(None));
        let end = why.clone();
        thread::spawn(move || {
            let mut lines = out.map(BufReader::new);
            while let Some(line) = lines.as_mut().and_then(next_line) {
                let _ = answer.send(line);
            }
            let _ = running.child.wait();
            let said = said.join().unwrap_or_default();
            *end.lock().unwrap_or_else(|broken| broken.into_inner()) = Some(reason(&said));
            closed();
        });
        Ok(Self {
            input,
            stopper,
            answers: Mutex::new(answers),
            used,
            closed: why,
        })
    }

    fn why_closed(&self) -> Option<String> {
        let closed = self.closed.lock();
        closed.unwrap_or_else(|broken| broken.into_inner()).clone()
    }

    /// One question at a time. Waiting for another one to end doesn't count as an answer that is late.
    fn my_turn(&self, limit: Duration) -> Result<MutexGuard<'_, mpsc::Receiver<String>>, Refusal> {
        let end = Instant::now() + limit;
        loop {
            match self.answers.try_lock() {
                Ok(answers) => return Ok(answers),
                Err(TryLockError::Poisoned(broken)) => return Ok(broken.into_inner()),
                Err(TryLockError::WouldBlock) if Instant::now() < end => {
                    thread::sleep(Duration::from_millis(20));
                }
                Err(TryLockError::WouldBlock) => {
                    return Err(
                        Refusal::new("The box is busy with something that takes longer.")
                            .hint("Wait a moment and try again.")
                            .code("busy"),
                    );
                }
            }
        }
    }

    pub fn ask(&self, request: &Value, limit: Duration) -> Done {
        let answers = self.my_turn(limit)?;
        let end = Instant::now() + limit;
        let _ = self.used.send(());
        let _ = self.input.send(format!("{request}\n"));
        let heard = loop {
            let left = end.saturating_duration_since(Instant::now());
            match answers.recv_timeout(left.min(DESK_IDLE / 2)) {
                // It works on something long, which is not idle
                Err(RecvTimeoutError::Timeout) if Instant::now() < end => {
                    let _ = self.used.send(());
                }
                heard => break heard,
            }
        };
        let line = match heard {
            Ok(line) => line,
            Err(RecvTimeoutError::Timeout) => {
                // Its answer would come to the next question
                self.stopper.stop();
                return Err(Refusal::new("This took too long.")
                    .hint("Try again, or ask Claude to do it.")
                    .code("late"));
            }
            Err(RecvTimeoutError::Disconnected) => {
                let said = (0..20).find_map(|_| {
                    thread::sleep(Duration::from_millis(50));
                    self.why_closed()
                });
                let said = said.unwrap_or_default();
                return Err(Refusal::new(format!("The box closed. {said}")).code("closed"));
            }
        };
        let mut answer: Value = serde_json::from_str(&line)
            .map_err(|_| Refusal::new("The answer from the box could not be read."))?;
        match answer["error"].as_str() {
            None => Ok(answer["ok"].take()),
            Some(error) => {
                let refusal = Refusal::new(crate::chat::line(error, 500));
                Err(match answer["code"].as_str() {
                    Some(code) => refusal.code(code),
                    None => refusal,
                })
            }
        }
    }

    pub fn stop(&self) {
        self.stopper.stop();
    }
}

/// Whether ai-box would hide a file with this name. A new one would be open to the Claude that runs.
fn is_secret(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or_default();
    let has = |ends: &[&str]| ends.iter().any(|end| name.ends_with(end));
    let starts = [".env", "id_rsa", "id_dsa", "id_ecdsa", "id_ed25519"];
    !has(&[".example", ".sample", ".template", ".pub"])
        && (starts.iter().any(|start| name.starts_with(start))
            || has(&[".env", ".p12", ".pfx", ".kdbx", ".ppk"])
            || [".netrc", ".pypirc", ".git-credentials"].contains(&name))
}

fn no_secrets(path: &str, hidden: &Value) -> Result<(), Refusal> {
    let mut listed = hidden.as_array().into_iter().flatten();
    let below = format!("{path}/");
    if listed
        .clone()
        .any(|file| file.as_str().is_some_and(|file| file.starts_with(&below)))
    {
        return Err(Refusal::new(
            "There is a file with secrets in this folder, so it can't be changed here.",
        )
        .hint("Delete it on the server itself.")
        .code("secret"));
    }
    if is_secret(path) || listed.any(|file| file == path) {
        return Err(Refusal::new(
            "A file with this name holds secrets, so it can't be changed here.",
        )
        .hint("Change it on the server itself. Claude never sees what is in it.")
        .code("secret"));
    }
    Ok(())
}

impl Boxes {
    /// Asks the desk of a project, and opens it if it is not there.
    pub(crate) fn desk(self: &Arc<Self>, id: &str, request: &Value, limit: Duration) -> Done {
        let desk = {
            let mut state = self.state();
            let path = state.project(id)?.path.clone();
            self.is_ready(&state)?;
            let there = state
                .desks
                .get(id)
                .filter(|desk| desk.why_closed().is_none());
            match there.cloned() {
                Some(desk) => desk,
                None => {
                    let (this, name) = (Arc::downgrade(self), id.to_string());
                    let desk = Desk::open(self.outside(), &path, move || {
                        if let Some(this) = this.upgrade() {
                            let mut state = this.state();
                            // Not a new one that has taken its place
                            let gone = state.desks.get(&name);
                            if gone.is_some_and(|desk| desk.why_closed().is_some()) {
                                state.desks.remove(&name);
                            }
                        }
                    })?;
                    let desk = Arc::new(desk);
                    state.desks.insert(id.into(), desk.clone());
                    desk
                }
            }
        };
        desk.ask(request, limit)
    }

    /// Closes the desk of a project and waits until its box is gone.
    pub(crate) fn close_desk(&self, id: &str) {
        let desk = self.state().desks.get(id).cloned();
        if let Some(desk) = desk {
            desk.stop();
            let end = Instant::now() + TO_CLOSE;
            while desk.why_closed().is_none() && Instant::now() < end {
                thread::sleep(Duration::from_millis(20));
            }
        }
    }

    fn hidden(&self, id: &str) -> Done {
        let path = self.path(id)?;
        Ok(self.look_at(&path)?["hidden"].take())
    }

    /// What the page and agents may read: `files`, `file`, `piece`, `changes` and `diff`.
    pub fn read_desk(self: &Arc<Self>, id: &str, what: &str, request: &Value) -> Done {
        let path = request["path"].as_str().unwrap_or_default();
        let mut ask = match what {
            "files" => json!({ "do": "list", "path": path }),
            "file" => json!({ "do": "read", "path": path }),
            "piece" => {
                json!({ "do": "piece", "path": path, "at": request["at"].as_u64().unwrap_or(0) })
            }
            "diff" => json!({ "do": "diff", "path": path }),
            _ => json!({ "do": "changes" }),
        };
        let hidden = self.hidden(id)?;
        let is_hidden = hidden
            .as_array()
            .is_some_and(|all| all.iter().any(|one| one == path));
        ask["hidden"] = hidden.clone();
        let mut answer = self.desk(id, &ask, SHORT)?;
        match what {
            "files" => answer["hidden"] = hidden,
            "file" if is_hidden => answer = json!({ "kind": "hidden", "size": 0 }),
            "changes" => answer["who"] = self.who(),
            _ => {}
        }
        Ok(answer)
    }

    /// What a person does with files: `write`, `part`, `put`, `folder`, `remove` and `back`.
    pub fn use_desk(self: &Arc<Self>, id: &str, what: &str, request: &Value) -> Done {
        let path = request["path"].as_str().unwrap_or_default();
        let hidden = self.hidden(id)?;
        if what != "part" {
            no_secrets(path, &hidden)?;
        }
        let ask = json!({ "do": what, "path": path, "hidden": hidden, "text": request["text"],
            "stamp": request["stamp"], "item": request["item"], "at": request["at"],
            "data": request["data"], "over": request["over"] });
        self.desk(id, &ask, SHORT)
    }

    /// Commits the files that the person picked, under their name.
    pub fn commit(self: &Arc<Self>, id: &str, paths: &[String], text: &str) -> Done {
        if text.trim().is_empty() {
            return Err(Refusal::new("Say in a few words what changed.").field("text"));
        }
        if text.len() > MESSAGE {
            return Err(Refusal::new("The text is too long.").field("text"));
        }
        if paths.is_empty() {
            return Err(Refusal::new("Pick at least one file.").field("paths"));
        }
        let who = self.who();
        let ask = json!({ "do": "commit", "paths": paths, "text": text.trim(), "hidden": self.hidden(id)?,
            "name": who["name"], "email": who["email"] });
        self.desk(id, &ask, SHORT)
    }

    /// The person's name for commits, from their own git settings.
    fn who(&self) -> Value {
        let ask = |what: &str| {
            let said = self.git(&self.files.home, &["config", "--global", "--get", what]);
            said.ok()
                .map(|said| crate::chat::line(&said, 200))
                .filter(|word| !word.is_empty())
        };
        let (name, email) = (ask("user.name"), ask("user.email"));
        let login = self.files.home.file_name().unwrap_or_default();
        let login = login.to_string_lossy();
        json!({ "known": name.is_some() && email.is_some(), "email": email.unwrap_or_else(|| format!("{login}@localhost")),
            "name": name.unwrap_or_else(|| login.into_owned()) })
    }

    /// Starts keeping versions of a project. This is done outside, where git's settings can be
    /// written, and only while no box could put something else in its place.
    pub fn keep_versions(self: &Arc<Self>, id: &str) -> Done {
        let path = self.path(id)?;
        self.close_desk(id);
        // It could also run in a terminal
        let elsewhere = self.look_at(&path)?["running"] == true;
        let state = self.state();
        if elsewhere || state.is_open(id) || state.desks.contains_key(id) {
            return Err(Refusal::new("Claude is still running in this project.")
                .hint("End the chat first.")
                .code("running"));
        }
        if path.join(".git").symlink_metadata().is_ok() {
            return Err(Refusal::new("This project keeps versions already."));
        }
        let made = self.git(&path, &["init", "--quiet", "--initial-branch=main"]);
        made.map_err(|why| Refusal::new(format!("git could not start here: {why}")))?;
        Ok(json!({}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{path_with, script, temp_dir};

    #[test]
    fn names_of_secrets_are_those_of_ai_box() {
        for name in [
            ".env",
            "a/.env.local",
            "prod.env",
            "id_rsa",
            "x/id_ed25519",
            "a.p12",
            ".netrc",
        ] {
            assert!(is_secret(name), "{name}");
        }
        for name in [
            ".env.example",
            "id_rsa.pub",
            "environment",
            "env",
            "a.pem",
            ".env/readme",
            "",
        ] {
            assert!(!is_secret(name), "{name}");
        }
        assert!(no_secrets("a.pem", &json!(["a.pem"])).is_err());
        assert!(no_secrets("b.pem", &json!(["a.pem"])).is_ok());
    }

    #[test]
    fn a_folder_with_secrets_in_it_stays() {
        let hidden = json!(["config/keys/.env", "note"]);
        for path in ["config", "config/keys", "note", "config/keys/.env"] {
            let refused = no_secrets(path, &hidden).unwrap_err();
            assert_eq!(refused.code.as_deref(), Some("secret"), "{path}");
        }
        for path in ["conf", "config/other", "notes"] {
            assert!(no_secrets(path, &hidden).is_ok(), "{path}");
        }
    }

    #[test]
    fn a_question_that_waits_for_its_turn_does_not_close_the_box() {
        let dir = temp_dir();
        let slow = "while read -r line; do sleep 0.6; echo '{\"ok\":'\"$line\"'}'; done";
        script(&dir.join("ai-box"), "exec bash");
        script(&dir.join("python3"), slow);
        let outside = Outside::new(path_with(&dir), None);
        let desk = Arc::new(Desk::open(&outside, &dir, || ()).unwrap());
        let ask = |n: u64, limit: u64| {
            let desk = desk.clone();
            thread::spawn(move || desk.ask(&json!(n), Duration::from_millis(limit)))
        };
        let first = ask(1, 5000);
        thread::sleep(Duration::from_millis(100));
        let (hasty, patient) = (ask(2, 100), ask(3, 1000));
        assert_eq!(
            hasty.join().unwrap().unwrap_err().code.as_deref(),
            Some("busy")
        );
        assert_eq!(first.join().unwrap().unwrap(), 1);
        assert_eq!(patient.join().unwrap().unwrap(), 3);
        desk.stop();
    }
}

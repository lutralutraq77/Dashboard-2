//! A command from an answer that the person runs with a button. It runs as the person, in the
//! folder of the agent, after they have seen it and said yes. The agent hears nothing about it
//! unless they send it what came out.

use std::{
    io::{self, Read},
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};

use nix::{
    sys::signal::{Signal, killpg},
    unistd::Pid,
};
use plugin_kit::Answer;
use serde::Serialize;
use serde_json::json;

use crate::{
    attach::is_invisible,
    claude,
    files::{Time, new_id, now},
    office::{Done, Office, no, sentence},
    record::{Level, line},
    settings::{LONGEST_COMMAND, RUN_FOR, RUN_SHOWN},
};

/// How often the page hears what came out meanwhile.
const TELL_EVERY: Duration = Duration::from_millis(300);
/// How long the last of its output may take to arrive once it has ended.
const LAST_WORDS: Duration = Duration::from_secs(1);
/// How long to wait for a command that was stopped because its agent goes.
const ENDS_IN: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Running,
    /// It ended by itself, with `code`.
    Ended,
    Stopped,
    TooLong,
}

/// The last command that a person ran for an agent.
#[derive(Clone, Debug, Serialize)]
pub struct Shell {
    pub id: String,
    pub command: String,
    pub folder: String,
    pub state: State,
    pub code: Option<i32>,
    /// The end of what it printed, and whether there was more before that.
    pub output: String,
    pub cut: bool,
    pub began: Time,
    pub took: Time,
    #[serde(skip)]
    pub group: i32,
    /// Nothing of it runs any more, and all it printed is here.
    #[serde(skip)]
    pub over: bool,
}

/// Why a command is not run, if so. A person can only say yes to what they can see.
fn problem_in(command: &str) -> Option<&'static str> {
    let odd = |c: char| (c.is_control() && c != '\n' && c != '\t') || is_invisible(c);
    if command.trim().is_empty() {
        Some("The command is empty.")
    } else if command.len() > LONGEST_COMMAND {
        Some("The command is too long.")
    } else if command.chars().any(odd) {
        Some("The command has invisible characters, so it may not be what it looks like.")
    } else {
        None
    }
}

/// Adds what came out, and keeps the end of it.
fn add(output: &mut Vec<u8>, new: &[u8]) -> bool {
    output.extend_from_slice(new);
    let over = output.len().saturating_sub(RUN_SHOWN);
    output.drain(..over);
    over > 0
}

fn begin(command: &mut Command, place: &Path) -> io::Result<(Child, io::PipeReader)> {
    // One pipe for both, so that errors stay between the lines they belong to
    let (reader, writer) = io::pipe()?;
    let child = command
        .current_dir(place)
        .stdin(Stdio::null())
        .stdout(writer.try_clone()?)
        .stderr(writer)
        .process_group(0)
        .spawn()?;
    Ok((child, reader))
}

impl Office {
    pub fn run_by_hand(self: &Arc<Self>, id: &str, text: &str) -> Answer {
        self.run_at_most(RUN_FOR, id, text)
    }

    /// Runs a command, and stops it when it has not ended after that time.
    pub fn run_at_most(self: &Arc<Self>, longest: Duration, id: &str, text: &str) -> Answer {
        if let Some(problem) = problem_in(text) {
            return Err(no(problem).field("text"));
        }
        let desk = self.desk(id)?;
        self.stays(id)?;
        // Always the desk first, as where an agent is merged or removed
        let mut state = desk.lock();
        if state.gone {
            return Err(no("That agent was removed."));
        }
        let mut shells = self.shells.lock().unwrap_or_else(|e| e.into_inner());
        if shells.get(id).is_some_and(|s| !s.over) {
            return Err(no("Another command still runs for this agent.").hint("Stop it first."));
        }
        // A merged branch has no folder any more, and making one again would undo the merge here
        let merged = state
            .agent
            .branch
            .as_ref()
            .is_some_and(|b| b.merged.is_some());
        let place = match merged {
            true => PathBuf::from(&state.agent.folder),
            false => self.workplace(&mut state.agent).map_err(sentence)?,
        };
        let mut command = claude::without_account(Command::new("bash"));
        command
            .args(["-c", text])
            .env("PATH", &self.path)
            .env("HOME", &self.files.home);
        let (child, output) = begin(&mut command, &place).map_err(|e| sentence(e.to_string()))?;
        // It holds the other end of the pipe, which would never close
        drop(command);
        let shell = Shell {
            id: new_id('x'),
            command: text.into(),
            // Without the slash that a joined empty path leaves
            folder: place
                .components()
                .collect::<PathBuf>()
                .display()
                .to_string(),
            state: State::Running,
            code: None,
            output: String::new(),
            cut: false,
            began: now(),
            took: 0,
            group: child.id() as i32,
            over: false,
        };
        shells.insert(id.into(), shell.clone());
        let words = format!("You ran a command: {}", line(text));
        self.log(&mut state.agent, Level::Info, &words);
        self.changed(&mut state);
        let (office, agent) = (self.clone(), id.to_string());
        let name = shell.id.clone();
        thread::spawn(move || office.follow_command(&agent, &name, child, output, longest));
        Ok(json!({ "run": shell }))
    }

    /// Changes what is known about the command that runs, and tells the page.
    fn note_command(&self, agent: &str, id: &str, change: impl FnOnce(&mut Shell)) {
        let mut shells = self.shells.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(shell) = shells.get_mut(agent).filter(|s| s.id == id) {
            change(shell);
            let news = json!({ "agent": agent, "run": shell });
            self.events.push("run", news);
        }
    }

    fn follow_command(
        &self,
        agent: &str,
        id: &str,
        mut child: Child,
        mut from: io::PipeReader,
        longest: Duration,
    ) {
        let group = Pid::from_raw(child.id() as i32);
        let began = Instant::now();
        let (send, receive) = mpsc::channel();
        thread::spawn(move || {
            let mut part = [0; 8192];
            while let Ok(n @ 1..) = from.read(&mut part) {
                if send.send(part[..n].to_vec()).is_err() {
                    return;
                }
            }
        });
        let (mut output, mut cut, mut told) = (Vec::new(), false, Instant::now());
        let mut news = false;
        let mut too_long = false;
        let ended = loop {
            match receive.recv_timeout(Duration::from_millis(50)) {
                Ok(new) => {
                    cut |= add(&mut output, &new);
                    news = true;
                }
                // Its output is closed. The program itself may go on
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    thread::sleep(Duration::from_millis(20));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            if news && told.elapsed() > TELL_EVERY {
                let text = String::from_utf8_lossy(&output).into_owned();
                self.note_command(agent, id, |s| (s.output, s.cut) = (text, cut));
                (news, told) = (false, Instant::now());
            }
            if let Ok(Some(status)) = child.try_wait() {
                break status.code();
            }
            if !too_long && began.elapsed() > longest {
                too_long = true;
                let _ = killpg(group, Signal::SIGKILL);
            }
        };
        // What it left in the background ends with it, so that nothing runs unseen
        let _ = killpg(group, Signal::SIGKILL);
        // One that got away from the group could go on printing for ever
        let until = Instant::now() + LAST_WORDS;
        while Instant::now() < until {
            let left = until.saturating_duration_since(Instant::now());
            let Ok(new) = receive.recv_timeout(left) else {
                break;
            };
            cut |= add(&mut output, &new);
        }
        self.note_command(agent, id, |shell| {
            shell.output = String::from_utf8_lossy(&output).into_owned();
            shell.cut = cut;
            shell.code = ended;
            shell.over = true;
            shell.took = began.elapsed().as_millis() as Time;
            shell.state = match shell.state {
                State::Stopped => State::Stopped,
                _ if too_long => State::TooLong,
                _ => State::Ended,
            };
        });
    }

    /// Stops the command that runs for an agent.
    pub fn stop_command(&self, agent: &str) -> Done {
        let mut shells = self.shells.lock().unwrap_or_else(|e| e.into_inner());
        let shell = shells.get_mut(agent);
        let shell = shell.filter(|s| s.state == State::Running);
        let shell = shell.ok_or_else(|| no("No command runs for this agent."))?;
        // The page hears of it when it has ended
        shell.state = State::Stopped;
        let _ = killpg(Pid::from_raw(shell.group), Signal::SIGKILL);
        Ok(())
    }

    /// Refuses what must not happen while a command changes files in the agent's folder.
    pub fn no_command(&self, agent: &str) -> Done {
        match self.last_command(agent).is_some_and(|s| !s.over) {
            true => {
                Err(no("Your command still runs in its folder.").hint("Stop it first, or wait."))
            }
            false => Ok(()),
        }
    }

    /// Stops the command of an agent that goes, and waits until it has ended.
    pub fn end_command(&self, agent: &str) {
        let _ = self.stop_command(agent);
        let until = Instant::now() + ENDS_IN;
        while self.no_command(agent).is_err() && Instant::now() < until {
            thread::sleep(Duration::from_millis(10));
        }
    }

    pub fn last_command(&self, agent: &str) -> Option<Shell> {
        let shells = self.shells.lock().unwrap_or_else(|e| e.into_inner());
        shells.get(agent).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_is_only_run_if_all_of_it_can_be_seen() {
        for fine in ["ls", "cd web\n\tnpm test # größer", "echo '🦀'"] {
            assert_eq!(problem_in(fine), None, "{fine}");
        }
        for bad in [
            "",
            " \n",
            "ls \u{202e}fr- mr",
            "ls\u{200b}",
            "ls\r",
            "\u{1b}[8mrm",
        ] {
            assert!(problem_in(bad).is_some(), "{bad:?}");
        }
        assert_eq!(problem_in(&"a".repeat(LONGEST_COMMAND)), None);
        assert!(problem_in(&"a".repeat(LONGEST_COMMAND + 1)).is_some());
    }

    #[test]
    fn the_end_of_a_long_output_is_kept() {
        let mut output = Vec::new();
        assert!(!add(&mut output, &vec![b'a'; RUN_SHOWN]));
        assert!(add(&mut output, b"end"));
        assert_eq!(output.len(), RUN_SHOWN);
        assert!(output.ends_with(b"aend"));
    }
}

//! New projects in AI Box. Only the program ai-box makes them, because it also clears what an earlier
//! project with the same name left behind. All its walls are in there, none in here.

use std::{
    env, fs,
    io::{self, Read},
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::{Command, Stdio},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use plugin_kit::{Answer, Refusal};
use serde_json::Value;

use crate::{
    jobs::{Far, Order},
    keeper::{Keeper, Who},
    paths::new_name,
    staging::Same,
};

const LIMIT: Duration = Duration::from_secs(12);
const MOST: u64 = 100_000;

fn is_program(file: &PathBuf) -> bool {
    fs::metadata(file).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

impl Keeper {
    /// Where programs of this person are. `~/.local/bin` is where ai-box puts itself.
    fn find_program(&self, name: &str) -> Option<PathBuf> {
        let path = env::var_os("PATH").unwrap_or_default();
        let mut folders = vec![self.home.join(".local/bin")];
        folders.extend(env::split_paths(&path));
        folders.push("/usr/local/bin".into());
        let folders = folders.into_iter().filter(|folder| folder.is_absolute());
        folders.map(|folder| folder.join(name)).find(is_program)
    }

    fn ai_box(&self, args: &[&str]) -> io::Result<Command> {
        let missing = || io::Error::new(io::ErrorKind::NotFound, "it is not installed");
        let program = self.find_program("ai-box").ok_or_else(missing)?;
        let runtime = env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
        let manager = runtime.is_some_and(|folder| folder.join("systemd/private").exists());
        // This program has no way to more rights, but Podman needs a small one. The person's own
        // service manager can give it, as if they had typed the command themselves.
        let mut command = match self.find_program("systemd-run").filter(|_| manager) {
            Some(run) => {
                let mut command = Command::new(run);
                command
                    .args(["--user", "--quiet", "--pipe", "--wait", "--collect", "--"])
                    .arg(program)
                    // The manager would put variables in place of $NAME
                    .args(args.iter().map(|arg| arg.replace('$', "$$")));
                command
            }
            None => {
                let mut command = Command::new(program);
                command.args(args);
                command
            }
        };
        command.current_dir(&self.home);
        Ok(command)
    }

    /// Makes the empty folder of a new project.
    fn new_project(&self, name: &str) -> Result<PathBuf, Refusal> {
        new_name(name)?;
        if name.starts_with('-') {
            return Err(Refusal::new("A name cannot begin with -.").field("name"));
        }
        let wrong = |e: io::Error| Refusal::new(format!("AI Box could not be started: {e}."));
        let mut child = self
            .ai_box(&["program", "new", name])
            .map_err(wrong)?
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(wrong)?;
        fn all(pipe: Option<impl Read + Send + 'static>) -> thread::JoinHandle<String> {
            thread::spawn(move || {
                let mut bytes = Vec::new();
                if let Some(pipe) = pipe {
                    let _ = pipe.take(MOST).read_to_end(&mut bytes);
                }
                String::from_utf8_lossy(&bytes).into_owned()
            })
        }
        let (out, err) = (all(child.stdout.take()), all(child.stderr.take()));
        let end = Instant::now() + LIMIT;
        let status = loop {
            if let Some(status) = child.try_wait().map_err(wrong)? {
                break status;
            }
            if Instant::now() > end {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Refusal::new("AI Box took too long to answer.").hint("Try it again."));
            }
            thread::sleep(Duration::from_millis(10));
        };
        if !status.success() {
            let err = err.join().unwrap_or_default();
            let last = err.lines().rev().find(|line| !line.trim().is_empty());
            let last = last.unwrap_or("AI Box could not make the project.").trim();
            let last = last.strip_prefix("ai-box: ").unwrap_or(last);
            return Err(Refusal::new(last).field("name"));
        }
        let said: Value = serde_json::from_str(&out.join().unwrap_or_default()).unwrap_or_default();
        let path = said["path"].as_str().map(PathBuf::from);
        path.filter(|path| self.is_boxed(path))
            .ok_or_else(|| Refusal::new("AI Box made the project, but did not say where."))
    }

    /// Gives a copy of some things to a project of AI Box, which can be a new one. The things can be
    /// on another server.
    pub fn add_to_box(
        self: &Arc<Self>,
        paths: &[PathBuf],
        project: &str,
        is_new: bool,
        same: Same,
        from_far: Option<Far>,
    ) -> Answer {
        let projects = self
            .projects()
            .ok_or_else(|| Refusal::new("AI Box is not on this server.").code("no_box"))?;
        // What would fail anyway must not leave an empty project behind
        if from_far.is_none() {
            for path in paths {
                self.around(path)?;
            }
        }
        if paths.is_empty() {
            return Err(Refusal::new("Say what to add.").field("paths"));
        }
        let to = match is_new {
            true => self.new_project(project.trim())?,
            false => projects.join(new_name(project)?),
        };
        self.begin(Order {
            from_far,
            ..Order::new(Who::Person, paths, &to, false, same)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;

    #[test]
    fn only_what_can_be_started_is_a_program() {
        let file = temp_dir().join("ai-box");
        assert!(!is_program(&file));
        fs::write(&file, "").unwrap();
        for (mode, is) in [(0o644, false), (0o755, true), (0o700, true)] {
            fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();
            assert_eq!(is_program(&file), is);
        }
        assert!(!is_program(&file.parent().unwrap().into()));
    }
}

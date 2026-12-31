//! Starts `ai-box`, the program that makes the boxes. All the walls are in there, none in here.
//!
//! The dashboard starts this plugin without a way to more rights, but Podman needs a small one to set
//! up a box. So ai-box is started by the person's own service manager where there is one, as if they
//! had typed the command themselves.

use std::{
    env, fs,
    io::{self, Read, Write},
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use nix::{
    sys::signal::{Signal, kill, killpg},
    unistd::Pid,
};

/// Most of what a program says that is kept, in bytes.
const MOST: u64 = 8 * 1024 * 1024;

pub struct Outside {
    /// Where programs are looked for.
    path: String,
    /// The folder of the person's own service manager, if they have one.
    manager: Option<PathBuf>,
}

pub struct Said {
    pub good: bool,
    pub out: String,
    pub err: String,
}

impl Said {
    /// Why it failed, in the words of ai-box.
    pub fn reason(&self) -> String {
        reason(&self.err)
    }
}

/// The last thing that ai-box said, without its name in front.
pub fn reason(err: &str) -> String {
    let mut lines = err
        .lines()
        .rev()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    let last = lines.next().unwrap_or("ai-box failed without a word.");
    crate::chat::line(last.strip_prefix("ai-box: ").unwrap_or(last), 1000)
}

/// A program that goes on, such as a chat.
pub struct Running {
    pub child: Child,
    unit: Option<String>,
}

/// Ends such a program from anywhere.
#[derive(Clone)]
pub struct Stopper {
    pid: Pid,
    unit: Option<String>,
}

impl Stopper {
    /// Asks it to end. ai-box then takes its boxes away.
    pub fn stop(&self) {
        match &self.unit {
            Some(unit) => {
                let stop = ["--user", "--no-block", "stop", unit];
                let _ = quiet(Command::new("systemctl").args(stop)).status();
            }
            None => {
                let _ = kill(self.pid, Signal::SIGTERM);
            }
        }
    }
}

impl Running {
    /// Only while nobody has waited for the child, or its number could be somebody else's.
    pub fn stopper(&self) -> Stopper {
        Stopper {
            pid: Pid::from_raw(self.child.id() as i32),
            unit: self.unit.clone(),
        }
    }

    pub fn input(&mut self) -> Option<ChildStdin> {
        self.child.stdin.take()
    }
}

fn quiet(command: &mut Command) -> &mut Command {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
}

/// The search path of the person's own shell, which knows where they install things.
fn persons_path(home: &Path) -> String {
    let shell = env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
    let (send, receive) = mpsc::channel();
    // Someone's profile can hang, and then the short list has to do
    thread::spawn(move || {
        let output = Command::new(shell)
            .args(["-lc", "printf '\\n%s' \"$PATH\""])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output();
        let _ = send.send(output);
    });
    let output = receive.recv_timeout(Duration::from_secs(5)).ok();
    let text = output
        .and_then(Result::ok)
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
    let path = text
        .as_deref()
        .and_then(|t| t.lines().last())
        .filter(|p| p.contains('/'));
    let path = path.map_or_else(|| env::var("PATH").unwrap_or_default(), String::from);
    format!("{path}:{}", home.join(".local/bin").display())
}

impl Outside {
    pub fn of_this_person(home: &Path) -> Self {
        let runtime = env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
        Self::new(persons_path(home), runtime)
    }

    pub fn new(path: String, manager: Option<PathBuf>) -> Self {
        Self { path, manager }
    }

    fn find(&self, program: &str) -> Option<PathBuf> {
        env::split_paths(&self.path)
            .filter(|folder| folder.is_absolute())
            .map(|folder| folder.join(program))
            .find(|file| {
                fs::metadata(file).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            })
    }

    pub fn is_installed(&self) -> bool {
        self.find("ai-box").is_some()
    }

    /// Whether the person's own service manager runs.
    pub fn has_manager(&self) -> bool {
        let manager = self.manager.as_ref();
        manager.is_some_and(|folder| folder.join("systemd/private").exists())
            && self.find("systemd-run").is_some()
    }

    /// Whether Podman is there, but nothing that could give it its rights.
    pub fn needs_manager(&self) -> bool {
        self.find("podman").is_some() && !self.has_manager()
    }

    fn command(&self, folder: &Path, args: &[&str]) -> io::Result<(Command, Option<String>)> {
        let missing = || io::Error::new(io::ErrorKind::NotFound, "ai-box is not installed");
        let program = self.find("ai-box").ok_or_else(missing)?;
        if !self.has_manager() {
            let mut command = Command::new(program);
            command
                .args(args)
                .current_dir(folder)
                .env("PATH", &self.path);
            return Ok((command, None));
        }
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let next = NEXT.fetch_add(1, Ordering::SeqCst);
        let unit = format!("mainlib-ai-box-{}-{next}.service", std::process::id());
        let mut command = Command::new("systemd-run");
        command
            .args(["--user", "--quiet", "--pipe", "--wait", "--collect"])
            .args(["--property=KillMode=mixed", "--property=TimeoutStopSec=20"])
            .arg(format!("--unit={unit}"))
            .arg(format!("--setenv=PATH={}", self.path))
            .arg(format!("--working-directory={}", folder.display()))
            .arg("--")
            .arg(program)
            // The manager would put variables in place of $NAME
            .args(args.iter().map(|arg| arg.replace('$', "$$")))
            .env("PATH", &self.path);
        Ok((command, Some(unit)))
    }

    /// Starts ai-box with open pipes.
    pub fn start(&self, folder: &Path, args: &[&str]) -> io::Result<Running> {
        let (mut command, unit) = self.command(folder, args)?;
        let child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        Ok(Running { child, unit })
    }

    /// Runs the person's own git, with their settings. Never in a folder that a box could have
    /// changed: git runs what the settings in there name. `protocols` are the ways it may reach
    /// anything else. After `limit` it is ended, with all that it started.
    pub fn git(
        &self,
        home: &Path,
        folder: &Path,
        protocols: &str,
        args: &[&str],
        limit: Duration,
    ) -> Result<String, String> {
        let mut command = Command::new(self.find("git").ok_or("git is not installed.")?);
        for (name, _) in env::vars_os() {
            if name.to_string_lossy().starts_with("GIT_") {
                command.env_remove(name);
            }
        }
        let mut child = command
            .args(args)
            .current_dir(folder)
            .env("HOME", home)
            .env("GIT_ALLOW_PROTOCOL", protocols)
            // Nobody sits at this terminal, so a question would wait for ever
            .env("GIT_TERMINAL_PROMPT", "0")
            .env_remove("DISPLAY")
            .env("PATH", &self.path)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // With what it starts itself, such as ssh, so that all of it can be ended
            .process_group(0)
            .spawn()
            .map_err(|e| e.to_string())?;
        let (out, err) = (child.stdout.take(), child.stderr.take());
        let out = thread::spawn(move || all_of(out));
        let err = thread::spawn(move || all_of(err));
        let end = Instant::now() + limit;
        let status = loop {
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                break status;
            }
            if Instant::now() > end {
                let _ = killpg(Pid::from_raw(child.id() as i32), Signal::SIGKILL);
                let _ = child.wait();
                return Err("git took too long, so it was stopped.".into());
            }
            thread::sleep(Duration::from_millis(5));
        };
        match status.success() {
            true => Ok(out.join().unwrap_or_default()),
            // What matters can be in any line of it
            false => Err(crate::chat::line(&err.join().unwrap_or_default(), 1000)),
        }
    }

    /// Runs ai-box to its end, or until it took too long.
    pub fn ask(
        &self,
        folder: &Path,
        args: &[&str],
        input: &str,
        limit: Duration,
    ) -> Result<Said, String> {
        let words = |e: io::Error| format!("ai-box could not be started: {e}.");
        let mut running = self.start(folder, args).map_err(words)?;
        let stopper = running.stopper();
        if let Some(mut pipe) = running.input() {
            // It may end without reading
            let _ = pipe.write_all(input.as_bytes());
        }
        let (out, err) = (running.child.stdout.take(), running.child.stderr.take());
        let out = thread::spawn(move || all_of(out));
        let err = thread::spawn(move || all_of(err));
        let end = Instant::now() + limit;
        let mut late = false;
        let status = loop {
            if let Some(status) = running.child.try_wait().map_err(words)? {
                break status;
            }
            if Instant::now() > end {
                if late {
                    let _ = running.child.kill();
                } else {
                    stopper.stop();
                }
                late = true;
                thread::sleep(Duration::from_secs(1));
            }
            thread::sleep(Duration::from_millis(10));
        };
        if late {
            return Err("ai-box took too long to answer.".into());
        }
        Ok(Said {
            good: status.success(),
            out: out.join().unwrap_or_default(),
            err: err.join().unwrap_or_default(),
        })
    }
}

/// Writes to a program from a thread of its own, in order. It closes the pipe once nobody can say
/// anything more.
pub fn writer(mut pipe: ChildStdin) -> mpsc::Sender<String> {
    let (send, texts) = mpsc::channel::<String>();
    thread::spawn(move || {
        for text in texts {
            if pipe.write_all(text.as_bytes()).is_err() {
                return;
            }
        }
    });
    send
}

fn all_of(pipe: Option<impl Read>) -> String {
    let mut bytes = Vec::new();
    if let Some(mut pipe) = pipe {
        let _ = pipe.by_ref().take(MOST).read_to_end(&mut bytes);
        // The rest is thrown away, so that the program does not wait for a reader
        let _ = io::copy(&mut pipe, &mut io::sink());
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{path_with, script, temp_dir};

    const SHORT: Duration = Duration::from_secs(10);

    fn with(name: &str, text: &str) -> (PathBuf, Outside) {
        let dir = temp_dir();
        script(&dir.join(name), text);
        let outside = Outside::new(path_with(&dir), None);
        (dir, outside)
    }

    #[test]
    fn it_runs_in_the_folder_and_says_what_went_wrong() {
        let (dir, outside) = with(
            "ai-box",
            "pwd; cat; echo \"$1\"; echo 'ai-box: Not now.' >&2; exit 3",
        );
        let said = outside.ask(&dir, &["a $HOME b"], "in\n", SHORT).unwrap();
        assert_eq!(said.out, format!("{}\nin\na $HOME b\n", dir.display()));
        assert!(!said.good);
        assert_eq!(said.reason(), "Not now.");
        assert_eq!(reason(" \n"), "ai-box failed without a word.");
    }

    #[test]
    fn what_hangs_is_ended() {
        let (dir, outside) = with("ai-box", "exec sleep 60");
        let start = Instant::now();
        let said = outside.ask(&dir, &[], "", Duration::from_millis(100));
        assert_eq!(said.err().unwrap(), "ai-box took too long to answer.");
        assert!(start.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn git_that_hangs_is_ended_with_what_it_started() {
        let (dir, outside) = with("git", "sleep 60 & echo $! > child; wait");
        let start = Instant::now();
        let said = outside.git(&dir, &dir, "none", &["x"], Duration::from_millis(500));
        assert!(said.unwrap_err().contains("too long"));
        assert!(start.elapsed() < Duration::from_secs(10));
        let child = fs::read_to_string(dir.join("child")).unwrap();
        // Gone, or only waiting to be counted out. The kernel can need a moment for that.
        let gone = || {
            let state = fs::read_to_string(format!("/proc/{}/stat", child.trim()));
            state.map_or(true, |state| state.contains(") Z "))
        };
        while !gone() {
            assert!(start.elapsed() < Duration::from_secs(10), "it still runs");
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn without_ai_box_nothing_starts() {
        let (dir, outside) = with("podman", "");
        assert!(!outside.is_installed() && outside.needs_manager());
        let error = outside.ask(&dir, &[], "", SHORT).err().unwrap();
        assert!(error.contains("not installed"), "{error}");
        fs::write(dir.join("ai-box"), "").unwrap();
        assert!(
            !outside.is_installed(),
            "a file that cannot be run is not a program"
        );
    }

    #[test]
    fn the_persons_service_manager_starts_it_where_there_is_one() {
        let (dir, _) = with("systemd-run", "printf '%s\\n' \"$@\"");
        script(&dir.join("ai-box"), "");
        script(&dir.join("podman"), "");
        fs::create_dir_all(dir.join("run/systemd")).unwrap();
        let path = path_with(&dir);
        let outside = Outside::new(path.clone(), Some(dir.join("run")));
        assert!(!outside.has_manager() && outside.needs_manager());
        fs::write(dir.join("run/systemd/private"), "").unwrap();
        assert!(outside.has_manager() && !outside.needs_manager());
        let said = outside
            .ask(&dir, &["-p", "cost $5"], "", SHORT)
            .unwrap()
            .out;
        let lines: Vec<&str> = said.lines().collect();
        for word in ["--user", "--pipe", "--wait"] {
            assert!(lines.contains(&word), "{said}");
        }
        assert!(lines.contains(&format!("--setenv=PATH={path}").as_str()));
        assert!(lines.contains(&format!("--working-directory={}", dir.display()).as_str()));
        let program = dir.join("ai-box").display().to_string();
        assert_eq!(lines[lines.len() - 4..], ["--", &program, "-p", "cost $$5"]);
    }

    #[test]
    fn the_path_ends_with_the_persons_own_programs() {
        assert!(persons_path(Path::new("/home/alex")).ends_with("/home/alex/.local/bin"));
    }
}

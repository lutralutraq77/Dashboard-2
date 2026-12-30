//! Looking inside: a shell in a box of its own, with the same walls as Claude's. The page sends one
//! command at a time and gets what it prints.

use std::{
    io::BufReader,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    thread,
};

use plugin_kit::Refusal;
use serde_json::{Value, json};

use crate::{
    boxes::next_line,
    outside::{Outside, Stopper, reason, writer},
    record::cut,
    settings::SHELL_IDLE,
};

/// Most that is shown of one command, in bytes.
const MOST: usize = 200_000;

/// About how much is sent to the page at once.
const PIECE: usize = 16_000;

pub struct Shell {
    input: mpsc::Sender<String>,
    stopper: Stopper,
    /// Comes before the number that a command ended with. Nobody inside knows it.
    mark: String,
    busy: Arc<AtomicBool>,
    used: mpsc::Sender<()>,
}

/// A word that cannot be guessed.
fn secret() -> std::io::Result<String> {
    let mut bytes = [0; 16];
    std::io::Read::read_exact(&mut std::fs::File::open("/dev/urandom")?, &mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// As one word for the shell, whatever is in it.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

impl Shell {
    /// `tell` hears `{text}`, `{done}` with the number of the command, and `{closed, why}`.
    pub fn open(
        outside: &Outside,
        folder: &Path,
        tell: impl Fn(Value) + Send + Sync + 'static,
    ) -> Result<Self, Refusal> {
        let words = |e: std::io::Error| Refusal::new(format!("The box could not be started: {e}."));
        let mark = secret().map_err(words)?;
        let mut running = outside.start(folder, &["shell"]).map_err(words)?;
        let (out, err) = (running.child.stdout.take(), running.child.stderr.take());
        let input = running
            .input()
            .map(writer)
            .ok_or_else(|| Refusal::new("The box takes no input."))?;
        let stopper = running.stopper();
        let busy = Arc::new(AtomicBool::new(false));

        let (used, uses) = mpsc::channel::<()>();
        let idle = stopper.clone();
        let is_busy = busy.clone();
        thread::spawn(move || {
            loop {
                match uses.recv_timeout(SHELL_IDLE) {
                    Ok(()) => {}
                    Err(RecvTimeoutError::Timeout) if is_busy.load(Ordering::SeqCst) => {}
                    Err(RecvTimeoutError::Timeout) => return idle.stop(),
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        });

        // Commands print to the first pipe. In the second is what ai-box says itself.
        let said = thread::spawn(move || {
            let mut said = String::new();
            let mut lines = err.map(BufReader::new);
            while let Some(line) = lines.as_mut().and_then(next_line) {
                said.push_str(&line);
                said.push('\n');
                if said.len() > MOST {
                    said.clear();
                }
            }
            said
        });
        let (sign, free) = (mark.clone(), busy.clone());
        thread::spawn(move || {
            let mut lines = out.map(BufReader::new);
            let mut size = 0;
            let mut ready = String::new();
            while let Some(line) = lines.as_mut().and_then(next_line) {
                // What a command prints may end without a new line, right before the mark
                let (mut text, code) = match line.rsplit_once(&sign) {
                    Some((text, code)) => (text.to_string(), Some(code.trim().to_string())),
                    None => (format!("{line}\n"), None),
                };
                if !text.is_empty() && size < MOST {
                    size += text.len();
                    if size >= MOST {
                        cut(&mut text, MOST / 10);
                        text.push_str("\n(The rest is not shown.)\n");
                    }
                    ready.push_str(&text);
                }
                // Lines that come at once go in one piece, or the page could not keep up
                let more = lines.as_ref().is_some_and(|l| l.buffer().contains(&b'\n'));
                if !ready.is_empty() && (code.is_some() || !more || ready.len() > PIECE) {
                    tell(json!({ "text": std::mem::take(&mut ready) }));
                }
                if let Some(code) = code {
                    size = 0;
                    free.store(false, Ordering::SeqCst);
                    tell(json!({ "done": code.parse::<u8>().unwrap_or(1) }));
                }
            }
            if !ready.is_empty() {
                tell(json!({ "text": ready }));
            }
            let good = running.child.wait().is_ok_and(|status| status.success());
            let said = said.join().unwrap_or_default();
            let why = (!good && !said.trim().is_empty()).then(|| reason(&said));
            tell(json!({ "closed": true, "why": why }));
        });
        Ok(Self {
            input,
            stopper,
            mark,
            busy,
            used,
        })
    }

    pub fn run(&mut self, text: &str) -> Result<(), Refusal> {
        if self.busy.swap(true, Ordering::SeqCst) {
            return Err(Refusal::new("The last command still runs.")
                .hint("Wait for it, or close the box to end it.")
                .code("busy"));
        }
        let _ = self.used.send(());
        // Without input of its own, or it would read the next command
        let line = format!(
            "eval {} </dev/null 2>&1; printf '%s %s\\n' {} $?\n",
            quoted(text),
            self.mark
        );
        let sent = self.input.send(line);
        sent.map_err(|_| Refusal::new("The box is closed.").hint("Try again."))
    }

    /// Whether a command still runs.
    pub fn is_busy(&self) -> bool {
        self.busy.load(Ordering::SeqCst)
    }

    pub fn close(&self) {
        self.stopper.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{path_with, script, temp_dir};
    use std::{path::PathBuf, sync::mpsc::Receiver, time::Duration};

    fn open(text: &str) -> (PathBuf, Shell, Receiver<Value>) {
        let dir = temp_dir();
        script(&dir.join("ai-box"), text);
        let outside = Outside::new(path_with(&dir), None);
        let (send, news) = mpsc::channel();
        let shell = Shell::open(&outside, &dir, move |value| {
            let _ = send.send(value);
        });
        (dir, shell.unwrap(), news)
    }

    #[test]
    fn many_lines_come_in_few_pieces() {
        let (_, mut shell, news) = open("exec bash");
        shell.run("seq 30000").unwrap();
        assert!(shell.is_busy());
        let mut all = String::new();
        let mut pieces = 0;
        loop {
            let one = news.recv_timeout(Duration::from_secs(10)).unwrap();
            if one["done"] == 0 {
                break;
            }
            all.push_str(one["text"].as_str().unwrap());
            pieces += 1;
        }
        assert!(all.starts_with("1\n2\n3\n") && all.ends_with("\n30000\n"));
        assert!(pieces < 500, "{pieces}");
        assert!(!shell.is_busy());
    }

    /// Everything until a command ended or the box closed.
    fn until_done(news: &Receiver<Value>) -> (String, Value) {
        let mut text = String::new();
        loop {
            let one = news.recv_timeout(Duration::from_secs(20)).unwrap();
            match one["text"].as_str() {
                Some(more) => text.push_str(more),
                None => return (text, one),
            }
        }
    }

    #[test]
    fn commands_run_one_after_the_other() {
        let (dir, mut shell, news) = open("exec bash");
        shell
            .run("echo \"it's\"; cd /; ls /nope >/dev/null; cat; printf end")
            .unwrap();
        let (text, done) = until_done(&news);
        assert!(
            text.starts_with("it's\nls: ") && text.ends_with("\nend"),
            "{text}"
        );
        assert_eq!(done, json!({ "done": 0 }));
        shell.run("pwd; false").unwrap();
        assert_eq!(until_done(&news), ("/\n".into(), json!({ "done": 1 })));
        // A half command does no harm to the next one
        shell.run("echo 'open").unwrap();
        assert_ne!(until_done(&news).1["done"], 0);
        // Without `exec`, the sleep could outlive this stand-in for a box and hold its pipe
        shell.run("exec sleep 60").unwrap();
        assert_eq!(shell.run("echo no").unwrap_err().code.unwrap(), "busy");
        shell.close();
        assert_eq!(until_done(&news).1["closed"], true);
        assert!(dir.exists());
    }

    #[test]
    fn endless_output_is_cut() {
        let (_, mut shell, news) = open("exec bash");
        shell.run("seq 100000").unwrap();
        let (text, done) = until_done(&news);
        assert!(text.ends_with("(The rest is not shown.)\n") && text.len() < MOST + 100);
        assert_eq!(done["done"], 0);
        shell.run("echo again").unwrap();
        assert_eq!(until_done(&news).0, "again\n");
    }

    #[test]
    fn a_box_that_does_not_open_says_why() {
        let (_, _shell, news) = open("echo 'ai-box: The network guard is off.' >&2; exit 1");
        let (_, closed) = until_done(&news);
        assert_eq!(
            closed,
            json!({ "closed": true, "why": "The network guard is off." })
        );
    }
}

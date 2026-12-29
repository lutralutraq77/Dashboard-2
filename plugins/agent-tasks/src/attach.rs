//! Files that a person puts in a message: a log, a picture, a screenshot. The page sends them in
//! parts, because a request has at most a million bytes. They wait in `uploads/` until the
//! message is sent, and then belong to the agent, in its own folder and not in the project. The
//! agent gets their paths with the message, and may read them without asking.

use std::{
    fs,
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    time::SystemTime,
};

use plugin_kit::Answer;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    files::{Message, PartKind, is_id, new_id},
    moves::from_hex,
    office::{Done, Office, no, sentence},
    record::Agent,
    settings::{LARGEST_FILE, MOST_ATTACHED, UPLOAD_KEPT},
};

/// A file of a message.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Attached {
    pub id: String,
    pub name: String,
    pub size: u64,
    /// The message that it is for: one that waits, or one in the chat.
    pub to: String,
}

/// A name that is harmless as a file and in a line of text. What it ends with tells what it is.
fn harmless(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let odd = |c: char| c.is_control() || is_invisible(c);
    let kept: String = last.chars().filter(|c| !odd(*c)).collect();
    let kept = kept.trim().trim_start_matches(['.', '-']);
    let letters = kept.chars().count();
    match (kept, letters) {
        ("", _) => "file".into(),
        (kept, 0..=80) => kept.into(),
        (kept, _) => {
            let start: String = kept.chars().take(60).collect();
            let end: String = kept.chars().skip(letters - 20).collect();
            format!("{start}…{end}")
        }
    }
}

/// Letters that show nothing, or turn the order of the others around.
pub fn is_invisible(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}')
}

fn failed(error: io::Error) -> plugin_kit::Refusal {
    sentence(error.to_string())
}

/// The one file in a folder of `uploads/`.
fn only_file(folder: &Path) -> Option<(PathBuf, String, u64)> {
    let entry = fs::read_dir(folder).ok()?.flatten().next()?;
    let name = entry.file_name().into_string().ok()?;
    Some((entry.path(), name, entry.metadata().ok()?.len()))
}

fn make_folder(folder: &Path) -> io::Result<()> {
    let mut make = fs::DirBuilder::new();
    make.recursive(true).mode(0o700).create(folder)
}

/// What the agent hears about the files of its message.
pub fn in_words(files: &[(PathBuf, String)]) -> String {
    let lines = files
        .iter()
        .map(|(path, _)| format!("- {}", path.display()));
    let lines: Vec<_> = lines.collect();
    format!(
        "The person attached these files. Look at them with the Read tool:\n{}",
        lines.join("\n")
    )
}

impl Office {
    fn uploads(&self) -> PathBuf {
        self.files.state.join("uploads")
    }

    fn upload(&self, id: &str) -> Done<PathBuf> {
        let folder = self.uploads().join(id);
        match is_id(id) && folder.is_dir() {
            true => Ok(folder),
            false => Err(no("That file is not here any more.").hint("Attach it again.")),
        }
    }

    fn files_of(&self, agent: &str) -> PathBuf {
        self.files.folder_of(agent).join("files")
    }

    /// Takes one part of a file. Without an id it is the first one, and the answer has the id.
    pub fn attach(&self, id: &str, name: &str, at: u64, data: &str) -> Answer {
        let part = from_hex(data).ok_or_else(|| no("That part is broken.").field("data"))?;
        let (folder, id) = match id {
            "" => {
                self.tidy_uploads();
                let id = new_id('f');
                let folder = self.uploads().join(&id);
                make_folder(&folder).map_err(failed)?;
                let file = folder.join(harmless(name));
                let mut new = fs::OpenOptions::new();
                let made = new.write(true).create_new(true).mode(0o600).open(file);
                made.map_err(failed)?;
                (folder, id)
            }
            id => (self.upload(id)?, id.to_string()),
        };
        let broken = || no("That file is not here any more.").hint("Attach it again.");
        let (file, name, size) = only_file(&folder).ok_or_else(broken)?;
        if at != size {
            return Err(no("That part does not follow the one before.").field("at"));
        }
        let size = size + part.len() as u64;
        if size > LARGEST_FILE {
            let _ = fs::remove_dir_all(&folder);
            let words = format!("A file can have {} MB at most.", LARGEST_FILE / 1024 / 1024);
            return Err(no(words).field("data"));
        }
        let out = fs::OpenOptions::new().append(true).open(file);
        out.and_then(|mut out| out.write_all(&part))
            .map_err(failed)?;
        Ok(json!({ "file": id, "name": name, "size": size }))
    }

    /// The person took a file out again before the message was sent.
    pub fn detach(&self, id: &str) -> Done {
        fs::remove_dir_all(self.upload(id)?).map_err(failed)
    }

    /// Removes what was never sent.
    pub fn tidy_uploads(&self) {
        let old = |entry: &fs::DirEntry| {
            let changed = entry.metadata().and_then(|m| m.modified());
            let age = changed.map(|t| SystemTime::now().duration_since(t).unwrap_or_default());
            age.is_ok_and(|age| age > UPLOAD_KEPT)
        };
        let entries = fs::read_dir(self.uploads()).into_iter().flatten().flatten();
        for entry in entries.filter(old) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }

    /// Whether these files can go with a message.
    pub fn check_files(&self, ids: &[String]) -> Done {
        if ids.len() > MOST_ATTACHED {
            let words = format!("A message can have {MOST_ATTACHED} files at most.");
            return Err(no(words).field("files"));
        }
        ids.iter()
            .try_for_each(|id| self.upload(id).map(drop).map_err(|r| r.field("files")))
    }

    /// Gives an agent a copy of each file, for the message `to`. The uploads stay, because each
    /// try of a task gets its own.
    pub fn give_files(&self, agent: &mut Agent, ids: &[String], to: &str) -> Done {
        for id in ids {
            let (file, name, size) = only_file(&self.upload(id)?)
                .ok_or_else(|| no("That file is not here any more.").field("files"))?;
            // A name of its own, or the file of a message sent before could be replaced
            let own = new_id('f');
            let folder = self.files_of(&agent.id).join(&own);
            make_folder(&folder)
                .and_then(|()| fs::copy(file, folder.join(&name)))
                .map_err(failed)?;
            agent.files.push(Attached {
                id: own,
                name,
                size,
                to: to.into(),
            });
        }
        Ok(())
    }

    /// Gives the files of a message to one that says the same again. They are copies, so that
    /// taking that one back leaves the first with its files.
    pub fn repeat_files(&self, agent: &mut Agent, from: &str, to: &str) -> Done {
        let place = self.files_of(&agent.id);
        let its: Vec<_> = agent
            .files
            .iter()
            .filter(|f| f.to == from)
            .cloned()
            .collect();
        for file in its {
            let own = new_id('f');
            let folder = place.join(&own);
            make_folder(&folder)
                .and_then(|()| {
                    let old = place.join(&file.id).join(&file.name);
                    fs::copy(old, folder.join(&file.name))
                })
                .map_err(failed)?;
            agent.files.push(Attached {
                id: own,
                to: to.into(),
                ..file
            });
        }
        Ok(())
    }

    /// The messages of a chat with a line for each file, for an agent that starts again.
    pub fn with_files_named(&self, agent: &Agent, mut messages: Vec<Message>) -> Vec<Message> {
        for message in &mut messages {
            let mut here = self.files_for(agent, &message.id).into_iter();
            let files = message
                .parts
                .iter_mut()
                .filter(|p| p.kind == PartKind::File);
            for part in files {
                part.text = match here.next() {
                    Some((path, _)) => format!("(Attached file: {})", path.display()),
                    None => format!("(Attached file {}, which is not on this server)", part.text),
                };
                part.kind = PartKind::Text;
            }
        }
        messages
    }

    pub fn forget_uploads(&self, ids: &[String]) {
        for folder in ids.iter().filter_map(|id| self.upload(id).ok()) {
            let _ = fs::remove_dir_all(folder);
        }
    }

    /// The files of a message, with their paths.
    pub fn files_for(&self, agent: &Agent, message: &str) -> Vec<(PathBuf, String)> {
        let place = self.files_of(&agent.id);
        let of = agent.files.iter().filter(|f| f.to == message);
        of.map(|f| (place.join(&f.id).join(&f.name), f.name.clone()))
            .collect()
    }

    /// Whether a tool only reads a file that the person attached.
    pub fn reads_attached(&self, agent: &Agent, tool: &str, input: &Value) -> bool {
        let real = |path: &Path| fs::canonicalize(path).ok();
        let wanted = input["file_path"].as_str().and_then(|p| real(Path::new(p)));
        let place = self.files_of(&agent.id);
        let is_it = |f: &Attached| real(&place.join(&f.id).join(&f.name)) == wanted;
        tool == "Read" && wanted.is_some() && agent.files.iter().any(is_it)
    }

    /// Deletes the files of messages that were taken out of the queue.
    pub fn drop_files(&self, agent: &mut Agent, messages: &[String]) {
        let place = self.files_of(&agent.id);
        agent.files.retain(|f| {
            let stays = !messages.contains(&f.to);
            if !stays {
                let _ = fs::remove_dir_all(place.join(&f.id));
            }
            stays
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_can_do_no_harm() {
        for (name, kept) in [
            ("photo.png", "photo.png"),
            ("../../.ssh/config", "config"),
            ("C:\\logs\\a b.txt", "a b.txt"),
            (".bashrc", "bashrc"),
            ("--help", "help"),
            ("two\nlines\u{202e}gnp.exe", "twolinesgnp.exe"),
            ("..", "file"),
            ("", "file"),
        ] {
            assert_eq!(harmless(name), kept, "{name}");
        }
        let long = harmless(&format!("{}.png", "é".repeat(300)));
        assert!(
            long.ends_with(".png") && long.chars().count() == 81,
            "{long}"
        );
    }
}

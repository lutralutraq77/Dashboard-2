//! The commands of agents: `files list FOLDER` and the like. The dashboard takes the line apart, and
//! knows which of them change something from plugin.yaml.

use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

use plugin_kit::{Answer, Refusal};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    agents::Want,
    finding::{Hit, Walk, Wanted},
    folder::{Kind, words},
    keeper::{Keeper, Who},
    paths::{name_of, new_name, shown, to_text},
};

const MOST_FOUND: usize = 200;
const MOST_LISTED: usize = 5000;

/// One line, taken apart by the dashboard.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Command {
    /// Without the word files in front.
    pub words: Vec<String>,
    /// What was written as name=value, such as why="…".
    pub settings: HashMap<String, String>,
    /// The lines after the first one.
    pub body: String,
}

fn missing(what: &str) -> Refusal {
    Refusal::new("Something is missing.").hint(format!("Use: files {what}"))
}

impl Command {
    fn why(&self) -> &str {
        self.settings.get("why").map_or("", String::as_str)
    }

    fn word<'a>(&'a self, at: usize, usage: &str) -> Result<&'a str, Refusal> {
        let word = self.words.get(at).map(String::as_str);
        word.ok_or_else(|| missing(usage))
    }
}

impl Keeper {
    pub fn command(self: &Arc<Self>, agent: &str, command: &Command) -> Answer {
        let verb = command.words.first().map_or("help", String::as_str);
        match verb {
            "help" => Ok(help()),
            "list" => self.list_for_agent(agent, command.word(1, "list FOLDER")?),
            "read" => self.read_for_agent(&self.for_agent(agent, command.word(1, "read FILE")?)?),
            "find" => {
                let usage = "find WORDS FOLDER";
                self.find_for_agent(agent, command.word(1, usage)?, command.word(2, usage)?)
            }
            "asked" => self.asked(agent, command.word(1, "asked ID")?),
            "undo" => {
                // The folders can be closed by now, so this is asked for like any other change
                let last = self.last_of(&Who::Agent(agent.into()))?;
                let paths = last.places();
                let (id, words) = (last.id, last.words);
                self.want(agent, Want::Undo { id, words, paths }, command.why())
            }
            _ => self.want(agent, self.wanted(agent, verb, command)?, command.why()),
        }
    }

    /// What the page shows to a person who tries a command: the answer of an agent, but nothing is
    /// changed.
    pub fn try_command(self: &Arc<Self>, command: &Command) -> Answer {
        let verb = command.words.first().map_or("help", String::as_str);
        match verb {
            "help" | "list" | "read" | "find" | "asked" => self.command("", command),
            "undo" => Err(Refusal::new("This agent has changed nothing yet.")),
            _ => {
                let state = self.would(&self.wanted("", verb, command)?)?;
                Ok(json!({ "state": state, "note": "Not done, because you only tried it." }))
            }
        }
    }

    fn wanted(&self, agent: &str, verb: &str, command: &Command) -> Result<Want, Refusal> {
        let text = |path: &std::path::Path| to_text(path.as_os_str());
        Ok(match verb {
            "write" => {
                let usage = "write FILE TEXT";
                let named = command.word(1, usage)?;
                let body = match command.words.get(2) {
                    Some(_) => command.words[2..].join(" "),
                    None if command.body.is_empty() => return Err(missing(usage)),
                    None => command.body.clone(),
                };
                // A link would lead somewhere else than it looks
                let path = self.item_for_agent(agent, named)?;
                let path = match path.symlink_metadata() {
                    Ok(_) => self.for_agent(agent, named)?,
                    Err(_) => path,
                };
                new_name(&to_text(name_of(&path)))?;
                Want::Write { path, text: body }
            }
            "move" | "copy" => {
                let usage = format!("{verb} FILE FOLDER");
                let from = self.item_for_agent(agent, command.word(1, &usage)?)?;
                let to = self.for_agent(agent, command.word(2, &usage)?)?;
                Want::Carry {
                    paths: vec![text(&from)],
                    to: text(&to),
                    moves: verb == "move",
                }
            }
            "trash" => Want::Trash {
                paths: vec![text(
                    &self.item_for_agent(agent, command.word(1, "trash FILE")?)?,
                )],
            },
            _ => {
                return Err(Refusal::new("I do not know that command.").hint("Try files help."));
            }
        })
    }

    fn list_for_agent(&self, agent: &str, text: &str) -> Answer {
        let path = self.for_agent(agent, text)?;
        let folder = self.open_folder(&path)?;
        let mut names = folder.names().map_err(|e| words(e, name_of(&path)))?;
        names.sort();
        let more = names.len() > MOST_LISTED;
        let item = |name: &std::ffi::OsString| {
            let data = folder.look(name).ok()?;
            let kind = match data.kind {
                Kind::Folder => "folder",
                Kind::File => "file",
                Kind::Link => "link",
                Kind::Other => "other",
            };
            self.is_open(agent, &path.join(name))
                .then(|| json!({ "name": shown(name), "kind": kind, "bytes": data.size, "changed": data.time() }))
        };
        let items: Vec<_> = names.iter().take(MOST_LISTED).filter_map(item).collect();
        Ok(json!({ "folder": self.say(&path), "items": items, "more": more }))
    }

    fn find_for_agent(&self, agent: &str, text: &str, folder: &str) -> Answer {
        let path = self.for_agent(agent, folder)?;
        let folder = self.open_folder(&path)?;
        let end = Instant::now() + Duration::from_secs(12);
        let mut found = Vec::new();
        let mut hit = |hit: Hit| {
            let path = hit.folder.path.join(hit.name);
            found.push(json!({ "path": self.say(&path), "line": hit.line }));
            found.len() < MOST_FOUND
        };
        let wanted = Wanted::new(path, text, true, true);
        let mut walk = Walk {
            wanted: &wanted,
            others: crate::disks::disks(&crate::disks::mounts()),
            hit: &mut hit,
            shut: &mut || {},
            enter: &|path| self.is_open(agent, path),
            go_on: &|| Instant::now() < end,
        };
        let all = walk.run(&folder);
        Ok(json!({ "found": found, "more": !all }))
    }
}

fn help() -> Value {
    json!({
        "commands": [
            "files list FOLDER", "files read FILE", "files find WORDS FOLDER",
            "files write FILE TEXT", "files move FILE FOLDER", "files copy FILE FOLDER",
            "files trash FILE", "files undo", "files asked ID",
        ],
        "notes": "What changes something waits for a person, unless the folder allows it. \
            Say why with why=\"…\".",
    })
}

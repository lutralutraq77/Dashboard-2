//! What agents may see and do: only the folders that a person opened to them, and changes only after a
//! yes unless the folder allows them. An agent never deletes for good, changes rights, opens folders
//! or puts something in AI Box.

use std::{path::Path, path::PathBuf, sync::Arc};

use plugin_kit::{Answer, Refusal};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    folder::{Folder, words},
    jobs::Order,
    keeper::{Keeper, Who, new_id},
    look::{LONGEST_TEXT, read_text},
    paths::{as_text, from_text, name_of, shown, to_text},
    staging::Same,
    store::now,
    text::as_text as text_of,
};

/// Questions of one agent that can wait at once.
const MOST_ASKS: usize = 20;
/// Names of agents that are remembered.
const MOST_KNOWN: usize = 100;
/// Folders on the list, for all agents and for single ones.
const MOST_OPEN: usize = 200;
/// Answers that an agent can still ask for.
const MOST_ANSWERS: usize = 50;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum May {
    /// For a folder inside one that is open, or for one agent among others.
    Nothing,
    Look,
    Ask,
    Change,
}

/// What agents may do in a folder, with all that is in it.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Open {
    /// As text.
    pub path: String,
    pub may: May,
    /// Only for the agent with this name. Empty for all of them.
    #[serde(default)]
    pub agent: String,
}

/// What an agent wants to do. All paths are real ones.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Want {
    Carry {
        paths: Vec<String>,
        to: String,
        moves: bool,
    },
    Trash {
        paths: Vec<String>,
    },
    Write {
        #[serde(with = "as_text")]
        path: PathBuf,
        text: String,
    },
    /// Takes back a change of the same agent.
    Undo {
        id: String,
        words: String,
        paths: Vec<String>,
    },
}

/// Something that waits for a yes.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Ask {
    pub id: String,
    pub agent: String,
    pub why: String,
    pub when: u64,
    pub want: Want,
    /// How the files were when the agent asked. A yes is only for these.
    pub marks: Vec<String>,
}

/// What came of a question.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Said {
    pub id: String,
    pub agent: String,
    pub state: String,
    pub words: String,
}

fn paths_of(texts: &[String]) -> Vec<PathBuf> {
    texts.iter().map(|text| from_text(text).into()).collect()
}

impl Want {
    fn paths(&self) -> Vec<PathBuf> {
        match self {
            Self::Carry { paths, .. } | Self::Trash { paths } | Self::Undo { paths, .. } => {
                paths_of(paths)
            }
            Self::Write { path, .. } => vec![path.clone()],
        }
    }
}

/// The mark of something as it is now, or nothing if it is not there.
fn mark(path: &Path) -> String {
    let look = || {
        let (folder, name) = Folder::around(path)?;
        folder.look(&name)
    };
    look().map(|data| data.mark()).unwrap_or_default()
}

impl Ask {
    /// For the page. The texts of a file are long, so they only come `with_texts`.
    pub fn show(&self, keeper: &Keeper, with_texts: bool) -> Value {
        let paths = self.want.paths();
        let what = match paths.len() {
            1 => shown(name_of(&paths[0])),
            n => format!("{n} files"),
        };
        let place = |path: &Path| keeper.say(path.parent().unwrap_or(Path::new("/")));
        let row = |path: &PathBuf, to: Option<&Path>| {
            let from = place(path);
            let note = match to {
                Some(to) => format!("{from} to {}", keeper.say(to)),
                None => from,
            };
            json!({ "name": shown(name_of(path)), "note": note })
        };
        let mut answer = json!({ "id": self.id, "agent": self.agent, "why": self.why,
            "when": self.when });
        let (title, rows): (_, Vec<_>) = match &self.want {
            Want::Carry { to, moves, .. } => {
                let to = PathBuf::from(from_text(to));
                let verb = if *moves { "move" } else { "copy" };
                (
                    format!("{verb} {what} to {}", keeper.say(&to)),
                    paths.iter().map(|path| row(path, Some(&to))).collect(),
                )
            }
            Want::Trash { .. } => (
                format!("move {what} to the Trash"),
                paths.iter().map(|path| row(path, None)).collect(),
            ),
            Want::Write { path, text } => {
                answer["texts"] = true.into();
                if with_texts {
                    let before = keeper
                        .text(&to_text(path.as_os_str()))
                        .map(|text| text["text"].clone());
                    answer["after"] = text.as_str().into();
                    answer["before"] = before.unwrap_or("".into());
                }
                (format!("write {what}"), vec![row(path, None)])
            }
            Want::Undo { words, .. } => {
                let own = format!("{}: ", self.agent);
                let words = words.strip_prefix(&own).unwrap_or(words);
                (
                    format!("take back: {words}"),
                    paths.iter().map(|path| row(path, None)).collect(),
                )
            }
        };
        answer["title"] = title.into();
        answer["rows"] = rows.into();
        answer
    }
}

impl Keeper {
    /// Closed to agents, whatever was opened: what the dashboard itself remembers, with its keys, the
    /// Trash and AI Box.
    fn never(&self) -> [PathBuf; 4] {
        [
            self.home.join(".local/state/mainlib"),
            self.home.join(".config/mainlib"),
            self.trash.own(),
            self.space.clone(),
        ]
    }

    /// What one agent may do with something: the rule of the nearest folder around it counts. Where
    /// that folder has one for all and one for this agent, its own counts. The name "" is for all.
    pub fn may(&self, agent: &str, path: &Path) -> Option<May> {
        if self.never().iter().any(|never| path.starts_with(never)) {
            return None;
        }
        let state = self.state();
        let around = state.open.iter().filter(|open| {
            let folder = PathBuf::from(from_text(&open.path));
            path.starts_with(folder) && (open.agent.is_empty() || open.agent == agent)
        });
        let nearest = around.max_by_key(|open| (open.path.len(), !open.agent.is_empty()));
        nearest
            .map(|open| open.may)
            .filter(|may| *may > May::Nothing)
    }

    /// The agents for which something else counts here than for all, and what.
    pub fn differ_here(&self, path: &Path) -> Vec<(String, Option<May>)> {
        let all = self.may("", path);
        let mut names: Vec<String> = self.state().open.iter().map(|o| o.agent.clone()).collect();
        names.sort();
        names.dedup();
        let own = names.into_iter().map(|name| (self.may(&name, path), name));
        own.filter(|(may, _)| *may != all)
            .map(|(may, name)| (name, may))
            .collect()
    }

    /// Keeps the name of an agent that came by, so that a person can choose it.
    pub fn meet(&self, agent: &str) {
        let is_new = !self.state().known.iter().any(|known| known == agent);
        if is_new {
            self.change(|state| {
                state.known.push(agent.into());
                let over = state.known.len().saturating_sub(MOST_KNOWN);
                state.known.drain(..over);
            });
        }
    }

    /// A new rule never takes the place of one that is there.
    pub fn new_access(&self, path: &Path, agent: &str, may: May) -> Answer {
        let (text, name) = (to_text(path.as_os_str()), agent.trim());
        let mut open = self.state().open.clone().into_iter();
        if open.any(|open| open.path == text && open.agent == name) {
            return Err(
                Refusal::new("There is a rule for that already.").hint("Change it in the list.")
            );
        }
        self.set_access(path, agent, Some(may))
    }

    /// Makes a rule for a folder, or takes it away. `agent` is the only one it is for, or empty.
    pub fn set_access(&self, path: &Path, agent: &str, may: Option<May>) -> Answer {
        let agent = agent.trim();
        if agent.chars().count() > 64 || agent.chars().any(char::is_control) {
            return Err(Refusal::new("No agent has a name like that.").field("agent"));
        }
        let text = to_text(path.as_os_str());
        if may.is_some() {
            self.open_folder(path)?;
            if self.never().iter().any(|never| path.starts_with(never)) {
                return Err(Refusal::new(format!(
                    "{} always stays closed to agents.",
                    self.say(path)
                )));
            }
        }
        let is_it = |open: &Open| open.path == text && open.agent == agent;
        let fits = self.change(|state| {
            let fits = state.open.len() < MOST_OPEN;
            match (may, state.open.iter_mut().find(|open| is_it(open))) {
                (Some(may), Some(open)) => open.may = may,
                (Some(may), None) if fits => state.open.push(Open {
                    path: text.clone(),
                    may,
                    agent: agent.into(),
                }),
                (Some(_), None) => return false,
                (None, _) => state.open.retain(|open| !is_it(open)),
            }
            true
        });
        match fits {
            true => Ok(json!({})),
            false => {
                Err(Refusal::new("There are too many rules already.").hint("Take some away first."))
            }
        }
    }

    fn not_open(&self, path: &Path) -> Refusal {
        Refusal::new(format!("{} is not open to agents.", self.say(path)))
            .hint("Ask your person to add the folder under Agents on the page Files.")
            .code("not_open")
    }

    /// What an agent may do with something and everything in it.
    fn level(&self, agent: &str, path: &Path, whole: bool) -> Result<May, Refusal> {
        let here = self.may(agent, path).ok_or_else(|| self.not_open(path))?;
        if !whole {
            return Ok(here);
        }
        if self.never().iter().any(|never| never.starts_with(path)) {
            return Err(self.not_open(path));
        }
        let below: Vec<PathBuf> = {
            let state = self.state();
            let all = state.open.iter().map(|open| from_text(&open.path).into());
            all.filter(|open: &PathBuf| open.starts_with(path))
                .collect()
        };
        below.iter().try_fold(here, |least, inside| {
            let may = self.may(agent, inside).ok_or_else(|| {
                Refusal::new(format!(
                    "Something in {} is not open to you.",
                    self.say(path)
                ))
                .hint("Name what you need from it one by one.")
                .code("not_open")
            })?;
            Ok(least.min(may))
        })
    }

    /// A folder or file that an agent named, as a real path. One that is not open sounds the same
    /// whether it is there or not.
    pub fn for_agent(&self, agent: &str, text: &str) -> Result<PathBuf, Refusal> {
        self.for_agent_as(agent, text, Self::real)
    }

    /// The same for something itself, also when it is a link.
    pub fn item_for_agent(&self, agent: &str, text: &str) -> Result<PathBuf, Refusal> {
        self.for_agent_as(agent, text, Self::item)
    }

    fn for_agent_as(
        &self,
        agent: &str,
        text: &str,
        find: fn(&Self, &str) -> Result<PathBuf, Refusal>,
    ) -> Result<PathBuf, Refusal> {
        let named = crate::paths::read(&self.home, text)?;
        match find(self, text) {
            Ok(path) if self.is_open(agent, &path) => Ok(path),
            Err(refusal) if self.is_seen(agent, &named) => Err(refusal),
            _ => Err(self.not_open(&named)),
        }
    }

    /// Whether the nearest folder that is really there is open.
    fn is_seen(&self, agent: &str, path: &Path) -> bool {
        let real = path.ancestors().find_map(|p| p.canonicalize().ok());
        real.is_some_and(|real| self.is_open(agent, &real))
    }

    /// Does what an agent wants, or puts it before the person.
    pub fn want(self: &Arc<Self>, agent: &str, want: Want, why: &str) -> Answer {
        let level = self.level_of(agent, &want)?;
        self.could(&want)?;
        match level {
            May::Nothing | May::Look => Err(self.only_look(&want)),
            May::Change => self.do_want(agent, &want),
            May::Ask => {
                let ask = Ask {
                    id: new_id(),
                    agent: agent.into(),
                    why: why.chars().take(500).collect(),
                    when: now(),
                    marks: want.paths().iter().map(|path| mark(path)).collect(),
                    want,
                };
                let id = ask.id.clone();
                let added = self.change(|state| {
                    let own = state.asks.iter().filter(|ask| ask.agent == agent).count();
                    let fits = own < MOST_ASKS;
                    if fits {
                        state.asks.push(ask.clone());
                    }
                    fits
                });
                if !added {
                    return Err(Refusal::new(
                        "Too many of your questions wait for an answer already.",
                    ));
                }
                self.events.push("ask", ask.show(self, false));
                Ok(json!({ "state": "waits for your person", "id": id,
                    "hint": format!("Look what came of it with: files asked {id}") }))
            }
        }
    }

    /// What would come of it.
    pub fn would(&self, want: &Want) -> Result<&'static str, Refusal> {
        let level = self.level_of("", want)?;
        self.could(want)?;
        match level {
            May::Nothing | May::Look => Err(self.only_look(want)),
            May::Ask => Ok("would wait for your person"),
            May::Change => Ok("would be done at once"),
        }
    }

    fn only_look(&self, want: &Want) -> Refusal {
        let path = &want.paths()[0];
        let folder = path.parent().unwrap_or(path);
        Refusal::new(format!("Agents may only look in {}.", self.say(folder)))
    }

    fn level_of(&self, agent: &str, want: &Want) -> Result<May, Refusal> {
        let mut level = May::Change;
        for path in want.paths() {
            let whole = matches!(
                want,
                Want::Carry { moves: true, .. } | Want::Trash { .. } | Want::Undo { .. }
            );
            // To copy something, looking at it is enough
            level = level.min(match want {
                Want::Carry { moves: false, .. } => {
                    self.level(agent, &path, true)?;
                    May::Change
                }
                _ => self.level(agent, &path, whole)?,
            });
        }
        if let Want::Carry { to, .. } = want {
            level = level.min(self.level(agent, &PathBuf::from(from_text(to)), false)?);
        }
        Ok(level)
    }

    /// Refuses at once what would fail anyway, instead of after the person said yes.
    fn could(&self, want: &Want) -> Result<(), Refusal> {
        match want {
            // It looks at every step itself, before it takes the first
            Want::Undo { .. } => return Ok(()),
            Want::Write { text, .. } if text.len() as u64 > LONGEST_TEXT => {
                return Err(Refusal::new("This text is too long to save here."));
            }
            _ => {}
        }
        for path in want.paths() {
            let (folder, name) = self.around(&path)?;
            match want {
                Want::Write { .. } if !folder.has(&name) => {}
                _ => {
                    folder.look(&name).map_err(|e| words(e, &name))?;
                }
            }
            if !matches!(want, Want::Carry { moves: false, .. })
                && let Some(why) = self.closed(&folder)
            {
                return Err(Refusal::new(why));
            }
        }
        Ok(())
    }

    fn do_want(self: &Arc<Self>, agent: &str, want: &Want) -> Answer {
        let who = Who::Agent(agent.into());
        let done = match want {
            Want::Carry { paths, to, moves } => {
                let to = PathBuf::from(from_text(to));
                self.begin(Order::new(who, &paths_of(paths), &to, *moves, Same::Both))
            }
            Want::Trash { paths } => self.to_trash(&who, &paths_of(paths)),
            Want::Undo { id, .. } => self.undo_one(&who, id),
            Want::Write { path, text } => {
                let (folder, name) = self.around(path)?;
                match folder.has(&name) {
                    true => self.save(&who, path, text, None),
                    false => self.make(&who, &folder.path, &to_text(&name), false, text),
                }
            }
        }?;
        // What the page shows to the person is not for the agent
        Ok(match done.get("job") {
            Some(_) => json!({ "state": "goes on by itself" }),
            None => json!({ "state": "done", "words": done["words"] }),
        })
    }

    /// The person's yes or no.
    pub fn answer_ask(self: &Arc<Self>, id: &str, yes: bool) -> Answer {
        let ask = self.state().asks.iter().find(|ask| ask.id == id).cloned();
        let ask = ask.ok_or_else(|| Refusal::new("This question was answered already."))?;
        if !yes {
            let words = format!("{} was told no. Nothing changed.", ask.agent);
            self.said(&ask, "declined", "Your person said no.");
            return Ok(json!({ "words": words, "undo": false }));
        }
        // The folders may have been closed since then
        let good = self
            .level_of(&ask.agent, &ask.want)
            .and_then(|level| match level {
                May::Nothing | May::Look => Err(Refusal::new("Agents may only look there now.")),
                _ => Ok(()),
            });
        let now: Vec<_> = ask.want.paths().iter().map(|path| mark(path)).collect();
        let good = good.and_then(|()| match now == ask.marks {
            true => Ok(()),
            false => Err(Refusal::new(
                "Something changed since the agent asked, so nothing was done.",
            )
            .hint("The agent can ask again.")),
        });
        // Off the list first, so that two clicks do not do it twice
        self.said(&ask, "working", "Your person said yes.");
        let done = good.and_then(|()| self.do_want(&ask.agent, &ask.want));
        match done {
            Ok(done) => {
                let words = done["words"].as_str().unwrap_or("It goes on by itself.");
                self.said(&ask, "done", words);
                let undo = done["words"].is_string() && !matches!(ask.want, Want::Undo { .. });
                Ok(json!({ "words": done["words"], "undo": undo }))
            }
            Err(refusal) => {
                self.said(&ask, "failed", &refusal.error);
                Err(refusal)
            }
        }
    }

    fn said(&self, ask: &Ask, state: &str, words: &str) {
        let said = Said {
            id: ask.id.clone(),
            agent: ask.agent.clone(),
            state: state.into(),
            words: words.into(),
        };
        self.change(|all| {
            all.asks.retain(|other| other.id != ask.id);
            all.said.retain(|other| other.id != ask.id);
            all.said.push(said);
            let over = all.said.len().saturating_sub(MOST_ANSWERS);
            all.said.drain(..over);
        });
    }

    /// All of a question, with the texts, for the person who opens it.
    pub fn show_ask(&self, id: &str) -> Answer {
        let ask = self.state().asks.iter().find(|ask| ask.id == id).cloned();
        let ask = ask.ok_or_else(|| Refusal::new("This question was answered already."))?;
        Ok(ask.show(self, true))
    }

    /// What came of a question, for the agent that asked.
    pub fn asked(&self, agent: &str, id: &str) -> Answer {
        let state = self.state();
        if state.asks.iter().any(|a| a.id == id && a.agent == agent) {
            return Ok(json!({ "id": id, "state": "waits for your person" }));
        }
        let said = state.said.iter().find(|a| a.id == id && a.agent == agent);
        let said = said.ok_or_else(|| Refusal::new("You never asked that."))?;
        Ok(json!({ "id": id, "state": said.state, "words": said.words }))
    }

    /// The text of a file for an agent.
    pub fn read_for_agent(&self, path: &Path) -> Answer {
        let (folder, name) = self.around(path)?;
        let (file, _) = folder.read(&name).map_err(|e| words(e, &name))?;
        let bytes = read_text(file, &name)?;
        let text = text_of(&bytes, false);
        let text = text.ok_or_else(|| Refusal::new("That is not a text file."))?;
        Ok(json!({ "text": text }))
    }

    /// For the search of an agent: whether it may see something on the way.
    pub fn is_open(&self, agent: &str, path: &Path) -> bool {
        self.may(agent, path).is_some()
    }
}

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
/// Answers that an agent can still ask for.
const MOST_ANSWERS: usize = 50;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum May {
    Look,
    Ask,
    Change,
}

/// A folder that is open to agents, with all that is in it.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Open {
    /// As text.
    pub path: String,
    pub may: May,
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

    /// The nearest folder around something that is open to agents.
    pub fn open_for(&self, path: &Path) -> Option<Open> {
        if self.never().iter().any(|never| path.starts_with(never)) {
            return None;
        }
        let state = self.state();
        let around = state.open.iter().filter(|open| {
            let open = PathBuf::from(from_text(&open.path));
            path.starts_with(open)
        });
        around.max_by_key(|open| open.path.len()).cloned()
    }

    /// Opens a folder to agents, or closes it.
    pub fn set_access(&self, path: &Path, may: Option<May>) -> Answer {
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
        self.change(|state| match may {
            Some(may) => match state.open.iter_mut().find(|open| open.path == text) {
                Some(open) => open.may = may,
                None => state.open.push(Open { path: text, may }),
            },
            None => state.open.retain(|open| open.path != text),
        });
        Ok(json!({}))
    }

    fn not_open(&self, path: &Path) -> Refusal {
        Refusal::new(format!("{} is not open to agents.", self.say(path)))
            .hint("Ask your person to add the folder under Agents on the page Files.")
            .code("not_open")
    }

    /// What an agent may do with something and everything in it.
    fn level(&self, path: &Path, whole: bool) -> Result<May, Refusal> {
        let open = self.open_for(path).ok_or_else(|| self.not_open(path))?;
        if !whole {
            return Ok(open.may);
        }
        if self.never().iter().any(|never| never.starts_with(path)) {
            return Err(self.not_open(path));
        }
        let state = self.state();
        let inside = state.open.iter().filter(|open| {
            let open = PathBuf::from(from_text(&open.path));
            open.starts_with(path)
        });
        Ok(inside.map(|open| open.may).fold(open.may, May::min))
    }

    /// A folder or file that an agent named, as a real path. One that is not open sounds the same
    /// whether it is there or not.
    pub fn for_agent(&self, text: &str) -> Result<PathBuf, Refusal> {
        self.for_agent_as(text, Self::real)
    }

    /// The same for something itself, also when it is a link.
    pub fn item_for_agent(&self, text: &str) -> Result<PathBuf, Refusal> {
        self.for_agent_as(text, Self::item)
    }

    fn for_agent_as(
        &self,
        text: &str,
        find: fn(&Self, &str) -> Result<PathBuf, Refusal>,
    ) -> Result<PathBuf, Refusal> {
        let named = crate::paths::read(&self.home, text)?;
        match find(self, text) {
            Ok(path) if self.open_for(&path).is_some() => Ok(path),
            Err(refusal) if self.is_seen(&named) => Err(refusal),
            _ => Err(self.not_open(&named)),
        }
    }

    /// Whether the nearest folder that is really there is open.
    fn is_seen(&self, path: &Path) -> bool {
        let real = path.ancestors().find_map(|p| p.canonicalize().ok());
        real.is_some_and(|real| self.open_for(&real).is_some())
    }

    /// Does what an agent wants, or puts it before the person.
    pub fn want(self: &Arc<Self>, agent: &str, want: Want, why: &str) -> Answer {
        let level = self.level_of(&want)?;
        self.could(&want)?;
        match level {
            May::Look => Err(self.only_look(&want)),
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
        let level = self.level_of(want)?;
        self.could(want)?;
        match level {
            May::Look => Err(self.only_look(want)),
            May::Ask => Ok("would wait for your person"),
            May::Change => Ok("would be done at once"),
        }
    }

    fn only_look(&self, want: &Want) -> Refusal {
        let path = &want.paths()[0];
        let folder = path.parent().unwrap_or(path);
        Refusal::new(format!("Agents may only look in {}.", self.say(folder)))
    }

    fn level_of(&self, want: &Want) -> Result<May, Refusal> {
        let mut level = May::Change;
        for path in want.paths() {
            let whole = matches!(
                want,
                Want::Carry { moves: true, .. } | Want::Trash { .. } | Want::Undo { .. }
            );
            // To copy something, looking at it is enough
            level = level.min(match want {
                Want::Carry { moves: false, .. } => {
                    self.level(&path, true)?;
                    May::Change
                }
                _ => self.level(&path, whole)?,
            });
        }
        if let Want::Carry { to, .. } = want {
            level = level.min(self.level(&PathBuf::from(from_text(to)), false)?);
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
        let good = self.level_of(&ask.want).and_then(|level| match level {
            May::Look => Err(Refusal::new("Agents may only look there now.")),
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
    pub fn is_open(&self, path: &Path) -> bool {
        self.open_for(path).is_some()
    }
}

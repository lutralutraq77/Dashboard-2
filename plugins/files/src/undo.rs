//! Taking back what was done here. Each change notes the steps that lead back. All of them are checked
//! before the first is taken, so that nothing of someone else is moved or written over.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::UNIX_EPOCH,
};

use plugin_kit::{Answer, Refusal};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{
    folder::{Folder, words},
    jobs::Order,
    keeper::{Keeper, State, Who, new_id},
    paths::{as_text, name_of, shown, to_text},
    staging::{Placed, set_rights},
    store::now,
};

const KEPT: usize = 20;

/// One step that leads back.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// It is at `to` now and goes back to `from`.
    Moved {
        #[serde(with = "as_text")]
        from: PathBuf,
        #[serde(with = "as_text")]
        to: PathBuf,
        id: (u64, u64),
    },
    /// The same between two disks, so it is copied back.
    Carried {
        #[serde(with = "as_text")]
        from: PathBuf,
        #[serde(with = "as_text")]
        to: PathBuf,
        id: (u64, u64),
    },
    /// It is new, so it goes to the Trash.
    Made {
        #[serde(with = "as_text")]
        path: PathBuf,
        id: (u64, u64),
    },
    /// It lies in the Trash and goes back.
    Trashed {
        #[serde(with = "as_text")]
        at: PathBuf,
        #[serde(with = "as_text")]
        from: PathBuf,
    },
    /// It was saved, and the version from before comes back.
    Saved {
        #[serde(with = "as_text")]
        path: PathBuf,
        version: String,
        mark: String,
    },
    Rights {
        #[serde(with = "as_text")]
        path: PathBuf,
        mode: u32,
        id: (u64, u64),
    },
    /// It was moved from one server to another. Only the person can bring it back, because the other
    /// server asks them for a new pass.
    Far {
        server: String,
        #[serde(with = "as_text")]
        from: PathBuf,
        #[serde(with = "as_text")]
        to: PathBuf,
        /// It left this server, or else it came here.
        left: bool,
        /// It has its old name and took the place of nothing.
        plain: bool,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Change {
    pub id: String,
    pub who: Who,
    pub words: String,
    pub when: u64,
    pub steps: Vec<Step>,
    /// When the thing of each step was made. Linux gives the number of a deleted file to the next new
    /// one, so the number alone does not say that it is still the same.
    #[serde(default)]
    pub born: Vec<Option<u64>>,
}

impl Step {
    /// Where the thing is now, if it was not in the Trash.
    fn now(&self) -> Option<&Path> {
        match self {
            Self::Moved { to, .. } | Self::Carried { to, .. } => Some(to),
            Self::Made { path, .. } | Self::Rights { path, .. } => Some(path),
            Self::Trashed { .. } | Self::Saved { .. } | Self::Far { .. } => None,
        }
    }

    fn born(&self) -> Option<u64> {
        let data = self.now()?.symlink_metadata().ok()?;
        let born = data.created().ok()?.duration_since(UNIX_EPOCH).ok()?;
        u64::try_from(born.as_nanos()).ok()
    }
}

fn changed(path: &Path) -> Refusal {
    Refusal::new(format!(
        "{} changed since then, so this cannot be undone any more.",
        shown(name_of(path))
    ))
    .hint("Nothing was touched.")
}

/// The steps back for things that were put somewhere.
pub fn made(placed: &Placed) -> Vec<Step> {
    let mut steps: Vec<Step> = placed
        .replaced
        .iter()
        .map(|at| before(at, placed))
        .collect();
    steps.push(Step::Made {
        path: placed.path.clone(),
        id: placed.id,
    });
    steps
}

pub fn before(at: &Path, placed: &Placed) -> Step {
    Step::Trashed {
        at: at.into(),
        from: placed.path.clone(),
    }
}

impl Keeper {
    /// Remembers a change. Without steps there is nothing to take back.
    pub fn note(&self, who: &Who, words: &str, steps: Vec<Step>) -> Option<String> {
        if steps.is_empty() {
            return None;
        }
        let id = new_id();
        let change = Change {
            id: id.clone(),
            who: who.clone(),
            words: words.into(),
            when: now(),
            born: steps.iter().map(Step::born).collect(),
            steps,
        };
        self.change(|state| {
            state.undo.push(change);
            let over = state.undo.len().saturating_sub(KEPT);
            state.undo.drain(..over);
        });
        Some(id)
    }

    /// Takes back the newest change. An agent only gets its own.
    pub fn undo(self: &Arc<Self>, who: &Who) -> Answer {
        let mine = |change: &Change| who.is_person() || change.who == *who;
        let take = |state: &mut State| {
            let at = state.undo.iter().rposition(mine)?;
            Some(state.undo.remove(at))
        };
        // It is off the list even if it fails, or it would block the ones before it for ever
        let change = self.change(take).ok_or_else(|| {
            Refusal::new(match who {
                Who::Person => "There is nothing to undo.",
                Who::Agent(_) => "This agent has changed nothing that can be undone.",
            })
        })?;
        for (n, step) in change.steps.iter().enumerate() {
            self.can(step)?;
            if change.born.get(n).is_some_and(|born| *born != step.born()) {
                return Err(changed(step.now().unwrap_or(Path::new("/"))));
            }
        }
        let mut back = Vec::new();
        let mut far = Vec::new();
        for step in change.steps.iter().rev() {
            match step {
                Step::Carried { from, to, .. } => back.push((to.clone(), from.clone())),
                Step::Far {
                    server,
                    from,
                    to,
                    left,
                    ..
                } => far.push(json!({
                    "server": server,
                    "left": left,
                    "path": to_text(to.as_os_str()),
                    "to": to_text(from.parent().unwrap_or(from).as_os_str()),
                })),
                step => self.back(step)?,
            }
        }
        // What went to another disk comes back like any other copy, as long as that takes
        for (now, from) in back {
            self.begin(Order::back(who.clone(), now, &from))?;
        }
        self.tell();
        Ok(json!({ "words": change.words, "far": far }))
    }

    /// Whether a step can still be taken.
    fn can(&self, step: &Step) -> Result<(), Refusal> {
        let is = |path: &Path, id: (u64, u64)| {
            let look = || {
                let (folder, name) = Folder::around(path)?;
                folder.look(&name)
            };
            match look() {
                Ok(data) if data.is_same(id) => Ok(()),
                _ => Err(changed(path)),
            }
        };
        match step {
            Step::Moved { from, to, id } | Step::Carried { from, to, id } => {
                is(to, *id)?;
                let (folder, name) = self.around(from)?;
                match folder.has(&name) {
                    true => Err(Refusal::new(format!(
                        "Something else is called {} now, so this cannot be undone.",
                        shown(&name)
                    ))),
                    false => self.guard(
                        &Folder::around(to).map_err(|e| words(e, &name))?,
                        &folder.path,
                        &name,
                    ),
                }
            }
            Step::Made { path, id } => is(path, *id),
            Step::Trashed { at, .. } => self.trash.find(at).map(|_| ()),
            Step::Saved { path, mark, .. } => {
                let (folder, name) = self.around(path)?;
                match folder.look(&name) {
                    Ok(data) if data.mark() == *mark => Ok(()),
                    _ => Err(changed(path)),
                }
            }
            Step::Rights { path, id, .. } => is(path, *id),
            Step::Far { plain: true, .. } => Ok(()),
            Step::Far { to, .. } => Err(Refusal::new(format!(
                "{} got a new name or took the place of something, so this cannot be undone.",
                shown(name_of(to))
            ))
            .hint("Move it back by hand. What it replaced is in the Trash there.")),
        }
    }

    fn back(&self, step: &Step) -> Result<(), Refusal> {
        match step {
            Step::Moved { from, to, .. } => {
                let (now, name) = self.around(to)?;
                let (folder, old) = self.around(from)?;
                now.rename(&name, &folder, &old)
                    .map_err(|e| words(e, &old))?;
                self.follow(to, from);
            }
            Step::Made { path, .. } => {
                let (folder, name) = self.around(path)?;
                self.trash.put(&folder, &name)?;
            }
            Step::Trashed { at, .. } => {
                self.restore_one(at)?;
            }
            Step::Saved { path, version, .. } => {
                let content = self.versions.read(path, version)?;
                self.write_over(path, &content)?;
            }
            Step::Rights { path, mode, .. } => {
                let (folder, name) = self.around(path)?;
                set_rights(&folder, &name, *mode).map_err(|e| words(e, &name))?;
            }
            Step::Carried { .. } | Step::Far { .. } => {}
        }
        Ok(())
    }
}

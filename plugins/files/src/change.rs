//! Changing things: new ones, names, texts, rights, the Trash and stars. Each change notes how to take
//! it back.

use std::{
    ffi::OsStr,
    io::Write,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

use nix::{errno::Errno, unistd};
use plugin_kit::{Answer, Refusal};
use serde_json::{Value, json};

use crate::{
    folder::{Folder, Kind, words, words_io},
    keeper::{Keeper, Who, count, count_paths, new_id},
    look::{LONGEST_TEXT, read_text},
    paths::{name_of, new_name, shown, to_text},
    secrets,
    staging::{HALF, rights, set_rights},
    text::{Ends, as_text},
    undo::Step,
    versions::moved,
};

/// What the page gets when something was done.
pub fn done(words: &str, undo: Option<String>, more: Value) -> Value {
    let mut answer = json!({ "words": words, "undo": undo.is_some() });
    if let (Value::Object(all), Value::Object(more)) = (&mut answer, more) {
        all.extend(more);
    }
    answer
}

fn holds_secret(name: &OsStr) -> Refusal {
    Refusal::new(format!(
        "{} looks like it holds a password or key, so it stays out of AI Box.",
        shown(name)
    ))
    .hint("Claude could read it if a chat is running.")
    .code("secret")
}

impl Keeper {
    /// Refuses a secret or a link on its way into AI Box. `now` is where it is, `name` what it will be
    /// called in the folder `to`.
    pub fn guard(
        &self,
        now: &(Folder, std::ffi::OsString),
        to: &Path,
        name: &OsStr,
    ) -> Result<(), Refusal> {
        if !self.is_boxed(to) {
            return Ok(());
        }
        let (folder, old) = now;
        let data = folder.look(old).map_err(|e| words(e, old))?;
        let mut out = Vec::new();
        match data.kind {
            Kind::File if !secrets::is_file_as(folder, old, name) => {}
            Kind::Folder => {
                secrets::find(folder, old, 1, &mut out).map_err(|e| words(e, old))?;
            }
            _ => out.push(shown(name)),
        }
        match out.first() {
            Some(first) => Err(holds_secret(OsStr::new(first))),
            None => Ok(()),
        }
    }

    fn must_open(&self, folder: &Folder) -> Result<(), Refusal> {
        self.closed(folder)
            .map_or(Ok(()), |why| Err(Refusal::new(why)))
    }

    /// Everything that is remembered about a path moves with it.
    pub fn follow(&self, from: &Path, to: &Path) {
        self.versions.follow(from, to);
        let mut state = self.state();
        let mut any = false;
        for star in &mut state.starred {
            if let Some(new) = moved(star, from, to) {
                *star = new;
                any = true;
            }
        }
        if any {
            self.store.save("state.json", &*state);
        }
    }

    pub fn make(
        &self,
        who: &Who,
        folder: &Path,
        name: &str,
        is_folder: bool,
        text: &str,
    ) -> Answer {
        let name = new_name(name)?;
        let folder = self.open_folder(folder)?;
        self.must_open(&folder)?;
        if folder.has(&name) {
            return Err(words(Errno::EEXIST, &name).field("name"));
        }
        if self.is_boxed(&folder.path) && !is_folder && secrets::is(&name, text.as_bytes()) {
            return Err(holds_secret(&name));
        }
        if folder.path == self.space.join("projects") {
            return Err(Refusal::new("Only projects belong in here.")
                .hint("Add something to AI Box, and choose a new project for it."));
        }
        let wrong = |e| words(e, &name).field("name");
        let share = folder.shared_with();
        if is_folder {
            folder.make(&name, rights(0o755, share)).map_err(wrong)?;
        } else {
            let mut file = folder.create(&name, rights(0o644, share)).map_err(wrong)?;
            file.write_all(text.as_bytes())
                .map_err(|e| words_io(&e, &name))?;
        }
        if let Some(group) = share {
            let _ = folder.give_to(&name, group);
        }
        let path = folder.path.join(&name);
        let id = folder.look(&name).map_err(wrong)?.id();
        let words = who.before(format!("Made {}", shown(&name)));
        let undo = self.note(
            who,
            &words,
            vec![Step::Made {
                path: path.clone(),
                id,
            }],
        );
        Ok(done(
            &words,
            undo,
            json!({ "path": to_text(path.as_os_str()) }),
        ))
    }

    pub fn rename(&self, who: &Who, path: &Path, name: &str) -> Answer {
        let new = new_name(name)?;
        self.must_stay(path)?;
        let (folder, old) = self.around(path)?;
        self.must_open(&folder)?;
        let wrong = |e| words(e, &new).field("name");
        let id = folder.look(&old).map_err(|e| words(e, &old))?.id();
        let same = folder.look(&new).is_ok_and(|data| data.is_same(id));
        if folder.has(&new) && !same {
            return Err(wrong(Errno::EEXIST));
        }
        let folder_path = folder.path.clone();
        let now = (folder, old);
        self.guard(&now, &folder_path, &new)?;
        let (folder, old) = now;
        folder.rename(&old, &folder, &new).map_err(wrong)?;
        let to = folder_path.join(&new);
        self.follow(path, &to);
        let words = who.before(format!("Renamed {} to {}", shown(&old), shown(&new)));
        let step = Step::Moved {
            from: path.into(),
            to: to.clone(),
            id,
        };
        let undo = self.note(who, &words, vec![step]);
        Ok(done(
            &words,
            undo,
            json!({ "path": to_text(to.as_os_str()) }),
        ))
    }

    /// Saves a text. `mark` is from when it was loaded: if the file is different now, the page gets the
    /// text of now instead, and decides. Without a mark it is saved in any case.
    pub fn save(&self, who: &Who, path: &Path, text: &str, mark: Option<&str>) -> Answer {
        let (folder, name) = self.around(path)?;
        let wrong = |e| words(e, &name);
        let (file, data) = folder.read(&name).map_err(wrong)?;
        let before = read_text(file, &name)?;
        let ends = as_text(&before, false).map_or(Ends::Mixed, Ends::of);
        if !folder.may_write(&name) {
            return Err(Refusal::new("You may read this file, but not change it."));
        }
        if mark.is_some_and(|mark| mark != data.mark()) {
            let words = "Someone changed this file while you were editing.";
            let theirs = as_text(&before, false)
                .ok_or_else(|| Refusal::new(words).hint("It is not a text any more."))?;
            return Ok(json!({ "conflict": words, "text": theirs, "mark": data.mark() }));
        }
        let text = ends.put(text);
        if text.len() as u64 > LONGEST_TEXT {
            return Err(Refusal::new("This text is too long to save here."));
        }
        if self.is_boxed(path) && secrets::is(&name, text.as_bytes()) {
            return Err(holds_secret(&name));
        }
        let version = self.versions.keep(path, &before, data.time())?;
        let mark = self.write_over(path, text.as_bytes())?;
        let words = who.before(format!("Saved {}", shown(&name)));
        let step = Step::Saved {
            path: path.into(),
            version,
            mark: mark.clone(),
        };
        let undo = self.note(who, &words, vec![step]);
        Ok(done(&words, undo, json!({ "mark": mark })))
    }

    /// Writes a file anew and gives its mark. The new content lies on the disk before it takes the
    /// place of the old one. A file of someone else, or with a second name, is written in place, or it
    /// would become another file.
    pub fn write_over(&self, path: &Path, content: &[u8]) -> Result<String, Refusal> {
        let (folder, name) = self.around(path)?;
        let wrong = |e| words(e, &name);
        let (old, data) = folder.read(&name).map_err(wrong)?;
        let alone = old.metadata().is_ok_and(|data| data.nlink() == 1);
        let mine = data.owner == unistd::geteuid().as_raw();
        if alone && mine && folder.may_change().is_ok() {
            let new = std::ffi::OsString::from(format!("{HALF}{}", new_id()));
            let mut file = folder.create(&new, 0o600).map_err(wrong)?;
            let written = file
                .write_all(content)
                .and_then(|()| file.sync_all())
                .map_err(|e| words_io(&e, &name))
                .and_then(|()| {
                    if data.group != unistd::getegid().as_raw() {
                        let _ = folder.give_to(&new, data.group);
                    }
                    folder
                        .set_mode(&new, data.mode & 0o777)
                        .and_then(|()| folder.swap_in(&new, &name))
                        .map_err(wrong)
                });
            if let Err(refusal) = written {
                let _ = folder.remove_file(&new);
                return Err(refusal);
            }
            folder.sync();
        } else {
            let mut file = folder.append(&name).map_err(wrong)?;
            file.write_all(content)
                .and_then(|()| file.set_len(content.len() as u64))
                .and_then(|()| file.sync_all())
                .map_err(|e| words_io(&e, &name))?;
        }
        Ok(folder.look(&name).map_err(wrong)?.mark())
    }

    pub fn old_version(&self, text: &str, id: &str) -> Answer {
        let content = self.versions.read(&self.real(text)?, id)?;
        let text = as_text(&content, false);
        let text = text.ok_or_else(|| Refusal::new("This version is not a text."))?;
        Ok(json!({ "text": text }))
    }

    pub fn set_rights(&self, who: &Who, path: &Path, mode: u32) -> Answer {
        self.must_stay(path)
            .or_else(|refusal| match path == self.home {
                true => Ok(()),
                false => Err(refusal),
            })?;
        let (folder, name) = self.around(path)?;
        let data = folder.look(&name).map_err(|e| words(e, &name))?;
        if data.owner != unistd::geteuid().as_raw() {
            let owner = self.person(data.owner);
            return Err(Refusal::new(format!(
                "Only {owner} can change who may use this."
            )));
        }
        set_rights(&folder, &name, mode & 0o777).map_err(|e| match e {
            Errno::EPERM if data.mode & 0o6000 != 0 => {
                let mode = format!("{:o}", data.mode & 0o6000 | mode & 0o777);
                Refusal::new("This one has a special mark for its group, which can only be kept in a terminal.")
                    .hint(format!("There it is: chmod {mode} \"{}\"", self.say(path)))
            }
            e => words(e, &name),
        })?;
        let words = who.before(format!("Changed who may use {}", shown(&name)));
        let step = Step::Rights {
            path: path.into(),
            mode: data.mode & 0o777,
            id: data.id(),
        };
        let undo = self.note(who, &words, vec![step]);
        Ok(done(&words, undo, json!({})))
    }

    pub fn to_trash(&self, who: &Who, paths: &[PathBuf]) -> Answer {
        if paths.is_empty() {
            return Err(Refusal::new("Say what to delete.").field("paths"));
        }
        for path in paths {
            self.must_stay(path)?;
            let (folder, name) = self.around(path)?;
            self.must_open(&folder)?;
            folder.look(&name).map_err(|e| words(e, &name))?;
        }
        let mut steps = Vec::new();
        let mut trouble = None;
        for path in paths {
            let (folder, name) = self.around(path)?;
            match self.trash.put(&folder, &name) {
                Ok(at) => steps.push(Step::Trashed {
                    at,
                    from: path.clone(),
                }),
                Err(refusal) => {
                    trouble = Some(refusal);
                    break;
                }
            }
        }
        let gone: Vec<_> = steps
            .iter()
            .filter_map(|step| match step {
                Step::Trashed { from, .. } => Some(from.clone()),
                _ => None,
            })
            .collect();
        let words = who.before(format!("Moved {} to the Trash", count_paths(&gone)));
        let undo = self.note(who, &words, steps);
        match trouble {
            // What went before it can be undone
            Some(refusal) => Err(refusal),
            None => Ok(done(&words, undo, json!({}))),
        }
    }

    /// Puts one thing back from the Trash.
    pub fn restore_one(&self, at: &Path) -> Result<PathBuf, Refusal> {
        let thrown = self.trash.find(at)?;
        let parent = thrown.from.parent().unwrap_or(Path::new("/"));
        self.guard(&self.around(at)?, parent, name_of(&thrown.from))?;
        self.trash.restore(at)
    }

    pub fn restore(&self, ids: &[PathBuf]) -> Answer {
        let mut steps = Vec::new();
        let mut names = Vec::new();
        let mut trouble = None;
        for at in ids {
            match self.restore_one(at) {
                Ok(path) => {
                    let (folder, name) = self.around(&path)?;
                    let id = folder.look(&name).map_err(|e| words(e, &name))?.id();
                    names.push(name);
                    steps.push(Step::Made { path, id });
                }
                Err(refusal) => {
                    trouble = Some(refusal);
                    break;
                }
            }
        }
        // Another way back to the Trash than the changes that put it there
        self.forget_thrown(&ids[..names.len()]);
        let words = format!(
            "Put back {}",
            count(names.iter().map(|name| name.as_os_str()))
        );
        let undo = self.note(&Who::Person, &words, steps);
        match trouble {
            Some(refusal) => Err(refusal),
            None => Ok(done(&words, undo, json!({}))),
        }
    }

    /// Changes that need something from the Trash that is not there any more cannot be undone.
    fn forget_thrown(&self, gone: &[PathBuf]) {
        let needs = |step: &Step| matches!(step, Step::Trashed { at, .. } if gone.contains(at));
        self.change(|state| state.undo.retain(|change| !change.steps.iter().any(needs)));
    }

    pub fn erase(&self, ids: &[PathBuf]) -> Answer {
        let done = ids.iter().try_for_each(|at| self.trash.erase(at));
        let gone: Vec<_> = ids
            .iter()
            .filter(|at| self.trash.find(at).is_err())
            .cloned()
            .collect();
        self.forget_thrown(&gone);
        done.map(|()| json!({ "words": "Deleted for good." }))
    }

    pub fn star(&self, path: &Path, on: bool) -> Answer {
        let path = to_text(path.as_os_str());
        self.change(|state| {
            state.starred.retain(|star| *star != path);
            if on {
                state.starred.push(path);
                let over = state.starred.len().saturating_sub(50);
                state.starred.drain(..over);
            }
        });
        Ok(json!({}))
    }

    /// Deletes what was in the Trash for too long, and old versions of files that are gone.
    pub fn tidy(&self) {
        let old = self.trash.old(crate::store::now());
        if !old.is_empty() {
            for at in &old {
                if let Err(refusal) = self.trash.erase(at) {
                    eprintln!("{}: {}", at.display(), refusal.error);
                }
            }
            self.forget_thrown(&old);
        }
        self.versions.tidy();
        self.end_old_passes(crate::store::now());
        self.end_old_uploads(crate::store::now());
    }
}

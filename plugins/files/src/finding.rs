//! The search: names, and the text of files if wanted. It runs by itself and is asked for what it has
//! so far. When nobody asks any more, it ends.

use std::{
    ffi::OsStr,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex},
    thread,
    time::{Duration, Instant},
};

use plugin_kit::{Answer, Refusal};
use serde_json::{Value, json};

use crate::{
    disks::{disks, mounts},
    folder::{Folder, Kind},
    keeper::{Keeper, lock, new_id},
    look::{names_in, row},
    paths::{from_text, to_text},
    staging::is_half,
};

/// Most hits. More than that nobody looks through.
const MOST: usize = 2000;
/// Longer files are not opened to look for text.
const LONGEST: u64 = 5 * 1024 * 1024;
const FORGOTTEN: Duration = Duration::from_secs(15);
const PATIENCE: Duration = Duration::from_millis(400);

pub struct Wanted {
    pub folder: PathBuf,
    /// In small letters.
    pub words: String,
    /// Also in the folders below.
    pub deep: bool,
    /// Also in the text of files.
    pub inside: bool,
}

#[derive(Default)]
struct Have {
    hits: Vec<Value>,
    /// Folders that nobody lets this person look in.
    shut: u32,
    is_done: bool,
    asked: Option<Instant>,
}

struct Search {
    id: String,
    have: Mutex<Have>,
    news: Condvar,
}

#[derive(Default)]
pub struct Finding {
    all: Mutex<Vec<Arc<Search>>>,
}

/// One hit: where it is, what it is, and the line with the words in it.
pub struct Hit<'a> {
    pub folder: &'a Folder,
    pub name: &'a OsStr,
    pub row: Value,
    pub line: Option<String>,
}

/// Goes through folders. `hit` says whether to go on, `enter` whether to look into a folder.
pub struct Walk<'a> {
    pub wanted: &'a Wanted,
    pub others: Vec<PathBuf>,
    pub hit: &'a mut dyn FnMut(Hit) -> bool,
    pub shut: &'a mut dyn FnMut(),
    pub enter: &'a dyn Fn(&Path) -> bool,
    pub go_on: &'a dyn Fn() -> bool,
}

impl Walk<'_> {
    /// Gives false when it was told to end.
    pub fn run(&mut self, folder: &Folder) -> bool {
        let Ok(mut names) = folder.names() else {
            (self.shut)();
            return true;
        };
        let dev = folder.own().map(|own| own.dev).unwrap_or(0);
        names.sort();
        for name in names {
            if !(self.go_on)() {
                return false;
            }
            let Ok(data) = folder.look(&name) else {
                continue;
            };
            let path = folder.path.join(&name);
            if is_half(&name) || !(self.enter)(&path) {
                continue;
            }
            let named = name
                .to_string_lossy()
                .to_lowercase()
                .contains(&self.wanted.words);
            let line = match self.wanted.inside && data.kind == Kind::File && data.size <= LONGEST {
                true => folder
                    .read(&name)
                    .ok()
                    .and_then(|(file, _)| line_with(file, &self.wanted.words)),
                false => None,
            };
            if named || line.is_some() {
                let row = row(folder, &name, &data);
                let hit = Hit {
                    folder,
                    name: &name,
                    row,
                    line,
                };
                if !(self.hit)(hit) {
                    return false;
                }
            }
            if self.wanted.deep && data.is_folder() {
                // Real disks, but not what Linux makes up, such as /proc
                if data.dev != dev && !self.others.contains(&path) {
                    continue;
                }
                match folder.inside(&name) {
                    Ok(inside) => {
                        if !self.run(&inside) {
                            return false;
                        }
                    }
                    Err(_) => (self.shut)(),
                }
            }
        }
        true
    }
}

fn line_with(file: File, words: &str) -> Option<String> {
    let mut bytes = Vec::new();
    file.take(LONGEST).read_to_end(&mut bytes).ok()?;
    if bytes.contains(&0) {
        return None;
    }
    let text = String::from_utf8_lossy(&bytes);
    let found = |line: &str| line.to_lowercase().contains(words);
    let (n, line) = text.lines().enumerate().find(|(_, line)| found(line))?;
    let line: String = line.trim().chars().take(200).collect();
    Some(format!("Line {}: {line}", n + 1))
}

impl Finding {
    fn get(&self, id: &str) -> Option<Arc<Search>> {
        lock(&self.all).iter().find(|one| one.id == id).cloned()
    }
}

impl Keeper {
    /// Starts a search, and gives what it found so far.
    pub fn find(self: &Arc<Self>, wanted: Wanted) -> Answer {
        if wanted.words.trim().is_empty() {
            return Err(Refusal::new("Say what to look for.").field("words"));
        }
        let folder = self.open_folder(&wanted.folder)?;
        let search = Arc::new(Search {
            id: new_id(),
            have: Mutex::new(Have {
                asked: Some(Instant::now()),
                ..Have::default()
            }),
            news: Condvar::new(),
        });
        let mut all = lock(&self.finding.all);
        if all.len() >= 8 {
            all.remove(0);
        }
        all.push(search.clone());
        drop(all);
        let (this, id) = (self.clone(), search.id.clone());
        thread::spawn(move || {
            let wanted_by = |have: &Have| have.asked.is_some_and(|at| at.elapsed() < FORGOTTEN);
            let mut hit = |hit: Hit| {
                let folder = to_text(hit.folder.path.as_os_str());
                let mut have = lock(&search.have);
                have.hits
                    .push(json!({ "in": folder, "row": hit.row, "line": hit.line }));
                search.news.notify_all();
                have.hits.len() < MOST
            };
            let own = this.trash.own();
            let mut walk = Walk {
                wanted: &wanted,
                others: disks(&mounts()),
                hit: &mut hit,
                shut: &mut || lock(&search.have).shut += 1,
                enter: &|path| path != own,
                go_on: &|| wanted_by(&lock(&search.have)),
            };
            walk.run(&folder);
            lock(&search.have).is_done = true;
            search.news.notify_all();
            thread::sleep(FORGOTTEN);
            lock(&this.finding.all).retain(|one| one.id != search.id);
        });
        self.found(&id, 0)
    }

    /// What a search found from hit number `from` on. Waits a moment for news.
    pub fn found(&self, id: &str, from: usize) -> Answer {
        let search = self.finding.get(id);
        let search = search.ok_or_else(|| Refusal::new("This search has ended.").code("ended"))?;
        let end = Instant::now() + PATIENCE;
        let mut have = lock(&search.have);
        have.asked = Some(Instant::now());
        while !have.is_done {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let waited = search.news.wait_timeout(have, left);
            have = waited.unwrap_or_else(|broken| broken.into_inner()).0;
        }
        let hits = have.hits.get(from..).unwrap_or_default().to_vec();
        let rows: Vec<Value> = hits.iter().map(|hit| hit["row"].clone()).collect();
        let (people, groups) = names_in(self, &rows);
        Ok(
            json!({ "id": id, "hits": hits, "done": have.is_done, "shut": have.shut,
            "cut": have.hits.len() >= MOST, "people": people, "groups": groups }),
        )
    }
}

impl Wanted {
    pub fn new(folder: PathBuf, words: &str, deep: bool, inside: bool) -> Self {
        Self {
            folder,
            words: from_text(words).to_string_lossy().to_lowercase(),
            deep,
            inside,
        }
    }
}

//! Downloads. The dashboard asks for them piece by piece and passes them on to the browser. One file
//! is sent as it is, everything else as one .zip.

use std::{
    collections::HashSet,
    ffi::OsStr,
    iter,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use plugin_kit::{Answer, Refusal, base64};
use serde_json::json;

use crate::{
    crc::Crc,
    folder::Folder,
    keeper::{Keeper, lock},
    paths::{from_text, name_of, numbered, shown},
    store::secret,
    tree::{Entry, Reader, Source, What},
    zip::{self, Item},
};

const PIECE: usize = 2 * 1024 * 1024;
const FORGOTTEN: Duration = Duration::from_secs(600);
const MOST: usize = 20;

struct Zip {
    source: Source,
    items: Vec<Item>,
    crcs: Vec<u32>,
    /// The item that is sent now, and how much of it was read.
    now: usize,
    read: u64,
    reader: Option<Reader>,
    crc: Crc,
    /// What was made but not sent yet.
    rest: Vec<u8>,
    is_done: bool,
}

enum Kept {
    File { source: Source, entry: Entry },
    Zip(Box<Zip>),
}

struct Out {
    what: Kept,
    at: u64,
    size: u64,
    /// The last piece, because its answer can get lost.
    last: (u64, Vec<u8>),
}

struct One {
    id: String,
    used: Instant,
    out: Arc<Mutex<Out>>,
}

#[derive(Default)]
pub struct Sending {
    all: Mutex<Vec<One>>,
}

fn changed(name: &str) -> Refusal {
    Refusal::new(format!(
        "{name} changed while it was sent, so the download ended."
    ))
}

impl Zip {
    fn open(source: Source, entries: Vec<Entry>, tops: &[String]) -> Self {
        let name = |entry: &Entry| {
            let below = shown(&from_text(&entry.below));
            let name = match below.is_empty() {
                true => tops[entry.of].clone(),
                false => format!("{}/{below}", tops[entry.of]),
            };
            match entry.what {
                What::Folder => name + "/",
                _ => name,
            }
        };
        let item = |entry: Entry| Item {
            name: name(&entry),
            size: match &entry.what {
                What::Link(to) => from_text(to).len() as u64,
                _ => entry.size,
            },
            entry,
        };
        Self {
            source,
            items: entries.into_iter().map(item).collect(),
            crcs: Vec::new(),
            now: 0,
            read: 0,
            reader: None,
            crc: Crc::default(),
            rest: Vec::new(),
            is_done: false,
        }
    }

    /// Makes the next bytes, until there is enough for a piece.
    fn fill(&mut self) -> Result<(), Refusal> {
        while self.rest.len() < PIECE && !self.is_done {
            let Some(item) = self.items.get(self.now) else {
                self.rest.extend(zip::end(&self.items, &self.crcs));
                self.is_done = true;
                break;
            };
            if self.read == 0 {
                self.rest.extend(item.head());
                if item.entry.is_file() {
                    self.reader = Some(self.source.read(&item.entry)?);
                }
            }
            let piece = match (&item.entry.what, &self.reader) {
                (What::Link(to), _) => std::os::unix::ffi::OsStringExt::into_vec(from_text(to)),
                (What::File, Some(reader)) => {
                    let most = (item.size - self.read).min(PIECE as u64) as usize;
                    let piece = reader.piece(self.read, most)?;
                    if piece.len() < most {
                        return Err(changed(&item.name));
                    }
                    piece
                }
                _ => Vec::new(),
            };
            self.crc.add(&piece);
            self.read += piece.len() as u64;
            self.rest.extend(piece);
            if self.read >= item.size {
                if item.entry.is_file() && !self.source.is_same(&item.entry) {
                    return Err(changed(&item.name));
                }
                let crc = std::mem::take(&mut self.crc).number();
                self.rest.extend(item.tail(crc));
                self.crcs.push(crc);
                self.now += 1;
                self.read = 0;
                self.reader = None;
            }
        }
        Ok(())
    }
}

impl Out {
    fn piece(&mut self, at: u64) -> Result<Vec<u8>, Refusal> {
        if at == self.last.0 && !self.last.1.is_empty() {
            return Ok(self.last.1.clone());
        }
        if at != self.at {
            return Err(Refusal::new("This download cannot go back."));
        }
        let piece = match &mut self.what {
            Kept::File { source, entry } => {
                let piece = source.read(entry)?.piece(at, PIECE)?;
                if !source.is_same(entry) {
                    return Err(changed(&shown(&source.name(entry))));
                }
                piece
            }
            Kept::Zip(zip) => {
                zip.fill()?;
                let rest = zip.rest.split_off(zip.rest.len().min(PIECE));
                std::mem::replace(&mut zip.rest, rest)
            }
        };
        self.at += piece.len() as u64;
        self.last = (at, piece.clone());
        Ok(piece)
    }
}

/// Names for the chosen things in the .zip, each only once.
fn tops(source: &Source) -> Vec<String> {
    let mut seen = HashSet::new();
    // With that many names to try, one of them is free
    let numbers = 2..source.items().len() as u32 + 2;
    let free = |(_, name): &(Folder, std::ffi::OsString)| {
        let more = numbers.clone().map(|n| shown(&numbered(name, n)));
        let mut all = iter::once(shown(name)).chain(more);
        all.find(|new| seen.insert(new.clone())).unwrap_or_default()
    };
    source.items().iter().map(free).collect()
}

/// What the .zip is called: like the one folder in it, or like the folder that all come from.
fn zip_name(home: &Path, paths: &[PathBuf]) -> String {
    let first = &paths[0];
    let parent = first.parent().unwrap_or(first);
    let name = match paths {
        [one] => name_of(one),
        _ if paths.iter().any(|path| path.parent() != Some(parent)) => OsStr::new("files"),
        _ if parent == home || parent == Path::new("/") => OsStr::new("files"),
        _ => name_of(parent),
    };
    format!("{}.zip", shown(name))
}

impl Keeper {
    /// Gets a download ready, and says how large it will be.
    pub fn download(&self, texts: &[String]) -> Answer {
        if texts.is_empty() {
            return Err(Refusal::new("Say what to download.").field("paths"));
        }
        let mut paths = Vec::new();
        for text in texts {
            paths.push(self.item(text)?);
        }
        if let [one] = &mut paths[..]
            && one.is_symlink()
        {
            // A link by itself is of no use on another computer
            *one = self.real(&texts[0])?;
        }
        let source = Source::open(&paths)?;
        let end = Instant::now() + Duration::from_secs(15);
        let listed = source.list(&|| Instant::now() < end).map_err(|refusal| {
            match Instant::now() < end {
                true => refusal,
                false => Refusal::new("These are too many files for one download.")
                    .hint("Download them in parts."),
            }
        })?;
        let mut entries = listed.entries;
        // Better to say it now than to break off in the middle
        for entry in entries.iter().filter(|entry| entry.is_file()) {
            source.read(entry)?;
        }
        let single = source.items().len() == 1 && entries.first().is_some_and(Entry::is_file);
        let (name, size, what) = match (single, entries.len()) {
            (_, 0) => return Err(Refusal::new("This cannot be downloaded.")),
            (true, _) => {
                let entry = entries.remove(0);
                let name = shown(&source.name(&entry));
                (name, entry.size, Kept::File { source, entry })
            }
            _ => {
                let tops = tops(&source);
                let zip = Zip::open(source, entries, &tops);
                let size = zip::size(&zip.items);
                let what = Kept::Zip(Box::new(zip));
                (zip_name(&self.home, &paths), size, what)
            }
        };
        let id = secret().map_err(|e| Refusal::new(format!("No download could be made: {e}.")))?;
        let out = Out {
            what,
            at: 0,
            size,
            last: (0, Vec::new()),
        };
        let mut all = lock(&self.sending.all);
        all.retain(|one| one.used.elapsed() < FORGOTTEN);
        if all.len() >= MOST {
            return Err(Refusal::new("Too many downloads at once."));
        }
        all.push(One {
            id: id.clone(),
            used: Instant::now(),
            out: Arc::new(Mutex::new(out)),
        });
        Ok(json!({ "download": id, "name": name, "size": size }))
    }

    /// The bytes of a download from `at` on.
    pub fn download_piece(&self, id: &str, at: u64) -> Answer {
        let gone = || Refusal::new("This download has ended.");
        let mut all = lock(&self.sending.all);
        let one = all.iter_mut().find(|one| one.id == id).ok_or_else(gone)?;
        one.used = Instant::now();
        let out = one.out.clone();
        drop(all);
        let mut out = lock(&out);
        let piece = out.piece(at)?;
        let next = at + piece.len() as u64;
        if next >= out.size {
            // Kept for a moment, in case the answer gets lost
            let mut all = lock(&self.sending.all);
            if let Some(one) = all.iter_mut().find(|one| one.id == id)
                && let Some(soon) = Instant::now().checked_sub(FORGOTTEN - Duration::from_secs(30))
            {
                one.used = soon;
            }
        } else if piece.is_empty() {
            return Err(gone());
        }
        Ok(json!({ "data": base64::encode(&piece), "next": next, "end": next >= out.size }))
    }
}

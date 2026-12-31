//! Copies between two servers. The person's own server does the copying, and this plugin on the other
//! one hands over or takes in the pieces. It only does that for a pass: the person got it there
//! themselves, for these things or this folder and nothing else.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, Mutex},
};

use plugin_kit::{Answer, Caller, Refusal, base64};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    folder::words,
    keeper::{Keeper, Who, count, lock},
    paths::{as_text, from_text, name_of, to_text},
    sides::{Here, Into},
    staging::{Placed, Same},
    store::{Store, now, secret},
    tree::{Entry, Listed, Source},
    undo::made,
};

/// A pass that nobody used for this long ends.
const KEPT: u64 = 7 * 24 * 3600 * 1000;
/// One that no copy began with ends sooner: the page asked for it, and the copy was refused.
const UNUSED: u64 = 3600 * 1000;
const MOST: usize = 50;
/// Letters of a list in one answer.
const LIST: usize = 3 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum For {
    /// These things may be read, and taken away after that if they are moved.
    Out { paths: Vec<String>, moves: bool },
    /// Things may be put in this folder.
    In {
        #[serde(with = "as_text")]
        to: PathBuf,
        /// What is moved here can only be undone where the move was made.
        #[serde(default)]
        moves: bool,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Pass {
    id: String,
    /// The server it was made for.
    server: String,
    what: For,
    used: u64,
    /// Whether a copy began with it.
    #[serde(default)]
    begun: bool,
    /// What has its name already. An answer can get lost, and the question comes again.
    #[serde(default)]
    placed: HashMap<usize, Option<Placed>>,
}

/// What is open for a pass, so that not every piece has to open it again.
#[derive(Default)]
struct Opened {
    source: Option<Arc<Source>>,
    list: Option<Arc<Listed>>,
    /// Secrets that were found and thrown away.
    refused: HashSet<(usize, String)>,
}

pub struct Passes {
    store: Store,
    all: Mutex<Vec<Pass>>,
    opened: Mutex<HashMap<String, Opened>>,
}

fn unknown() -> Refusal {
    Refusal::new("The permission for this copy has ended.").hint("Start it again on the page.")
}

fn get<T: serde::de::DeserializeOwned>(request: &Value, field: &str) -> Result<T, Refusal> {
    serde_json::from_value(request[field].clone())
        .map_err(|_| Refusal::new("The request could not be read.").field(field))
}

/// As much of a list from `from` on as fits in one answer, at least one entry, and whether that is the end.
fn part_of(list: &[Entry], from: usize, letters: usize) -> (&[Entry], bool) {
    let rest = list.get(from..).unwrap_or_default();
    let mut room = letters;
    let fits = |entry: &&Entry| {
        let long = entry.below.len() + 150;
        let fits = long <= room;
        room = room.saturating_sub(long);
        fits
    };
    let many = rest.iter().take_while(fits).count().max(1).min(rest.len());
    (&rest[..many], many == rest.len())
}

impl Passes {
    pub fn open(store: &Store) -> Self {
        Self {
            all: Mutex::new(store.load("passes.json")),
            opened: Mutex::default(),
            store: store.clone(),
        }
    }

    fn add(&self, server: &str, what: For) -> Result<String, Refusal> {
        let id = secret().map_err(|e| Refusal::new(format!("No pass could be made: {e}.")))?;
        let mut all = lock(&self.all);
        all.retain(|pass| pass.begun || pass.used + UNUSED > now());
        if all.len() >= MOST
            && let Some(oldest) = all.iter().position(|pass| !pass.begun)
        {
            all.remove(oldest);
        }
        if all.len() >= MOST {
            return Err(Refusal::new("Too many copies between the servers at once."));
        }
        all.push(Pass {
            id: id.clone(),
            server: server.into(),
            what,
            used: now(),
            begun: false,
            placed: HashMap::new(),
        });
        self.store.save("passes.json", &*all);
        Ok(id)
    }

    fn find(&self, id: &str, server: &str) -> Result<Pass, Refusal> {
        let mut all = lock(&self.all);
        let pass = all.iter_mut().find(|p| p.id == id && p.server == server);
        let pass = pass.ok_or_else(unknown)?;
        pass.used = now();
        let is_first = !std::mem::replace(&mut pass.begun, true);
        let pass = pass.clone();
        if is_first {
            self.store.save("passes.json", &*all);
        }
        Ok(pass)
    }

    fn end(&self, id: &str) {
        let mut all = lock(&self.all);
        all.retain(|pass| pass.id != id);
        lock(&self.opened).remove(id);
        self.store.save("passes.json", &*all);
    }

    fn opened<T>(&self, id: &str, run: impl FnOnce(&mut Opened) -> T) -> T {
        run(lock(&self.opened).entry(id.into()).or_default())
    }
}

impl Keeper {
    /// The person on another server lets that server read these things here, or put some in a folder.
    pub fn pass(&self, caller: &Caller, request: &Value) -> Answer {
        let server = caller.via.as_ref().map(|via| via.server.as_str());
        let server = server.ok_or_else(|| Refusal::new("This is only for another server."))?;
        if request["to"].is_string() {
            let to = self.real(&get::<String>(request, "to")?)?;
            let folder = self.open_folder(&to)?;
            if let Some(why) = self.closed(&folder) {
                return Err(Refusal::new(why));
            }
            if to == self.space.join("projects") {
                return Err(Refusal::new("Only projects belong in here."));
            }
            let clean = self.is_boxed(&to);
            if clean && request["move"] == true {
                return Err(Refusal::new(
                    "Something from another server cannot be moved into AI Box.",
                )
                .hint("Copy it instead: your own stays complete."));
            }
            let say = self.say(&to);
            let moves = request["move"] == true;
            let pass = self.passes.add(server, For::In { to, moves })?;
            return Ok(json!({ "pass": pass, "clean": clean, "say": say }));
        }
        let paths: Vec<String> = get(request, "paths")?;
        let moves = request["move"] == true;
        let mut real = Vec::new();
        for path in &paths {
            let path = self.item(path)?;
            let (folder, name) = self.around(&path)?;
            folder.look(&name).map_err(|e| words(e, &name))?;
            if moves {
                self.must_stay(&path)?;
                if let Some(why) = self.closed(&folder) {
                    return Err(Refusal::new(why));
                }
            }
            real.push(to_text(path.as_os_str()));
        }
        let what = For::Out {
            paths: real.clone(),
            moves,
        };
        Ok(json!({ "pass": self.passes.add(server, what)?, "paths": real }))
    }

    /// One piece of a copy, asked for by this plugin on the other server.
    pub fn part(&self, caller: &Caller, request: &Value) -> Answer {
        let server = caller.via.as_ref().map(|via| via.server.as_str());
        let id = request["pass"].as_str().unwrap_or_default();
        let pass = self.passes.find(id, server.unwrap_or_default())?;
        match &pass.what {
            For::Out { paths, moves } => self.hand_over(&pass.id, paths, *moves, request),
            For::In { to, moves } => self.take_in(&pass, to, *moves, request),
        }
    }

    fn hand_over(&self, id: &str, paths: &[String], moves: bool, request: &Value) -> Answer {
        let op = request["op"].as_str().unwrap_or_default();
        if op == "end" {
            self.passes.end(id);
            if moves {
                self.tell();
            }
            return Ok(json!({}));
        }
        let source = match self.passes.opened(id, |opened| opened.source.clone()) {
            Some(source) => source,
            None => {
                let paths: Vec<_> = paths.iter().map(|p| from_text(p).into()).collect();
                let source = Arc::new(Source::open_what_is_left(&paths)?);
                self.passes
                    .opened(id, |opened| opened.source = Some(source.clone()));
                source
            }
        };
        match op {
            "list" => {
                let from: usize = get(request, "from")?;
                let list = match self.passes.opened(id, |opened| opened.list.clone()) {
                    Some(list) if from > 0 => list,
                    _ => {
                        let list = Arc::new(source.list(&|| true)?);
                        self.passes
                            .opened(id, |opened| opened.list = Some(list.clone()));
                        list
                    }
                };
                let (part, end) = part_of(&list.entries, from, LIST);
                Ok(json!({ "entries": part, "end": end, "left_out": list.left_out }))
            }
            "piece" => {
                let most: usize = get(request, "most")?;
                let reader = source.read(&get(request, "entry")?)?;
                let piece = reader.piece(get(request, "at")?, most.min(4 * 1024 * 1024))?;
                Ok(json!({ "data": base64::encode(&piece) }))
            }
            "look" => Ok(json!({ "now": source.look(&get(request, "entry")?) })),
            "remove" if moves => {
                let entries: Vec<Entry> = get(request, "entries")?;
                Ok(json!({ "stayed": source.remove(&entries) }))
            }
            _ => Err(Refusal::new("This copy may not do that.")),
        }
    }

    /// A copy that came from another server can be undone here, where its files are.
    fn note_what_came(&self, pass: &Pass, to: &std::path::Path) {
        let placed: Vec<&Placed> = pass.placed.values().flatten().collect();
        let what = count(placed.iter().map(|one| name_of(&one.path)));
        let steps = placed.iter().flat_map(|one| made(one)).collect();
        self.note(
            &Who::Person,
            &format!("Copied {what} to {}", self.say(to)),
            steps,
        );
    }

    fn take_in(&self, pass: &Pass, to: &std::path::Path, moves: bool, request: &Value) -> Answer {
        let op = request["op"].as_str().unwrap_or_default();
        let here = Here::open(self, to, &pass.id)?;
        let entry = || get::<Entry>(request, "entry");
        match op {
            "end" => {
                here.clear()?;
                self.passes.end(&pass.id);
                if !moves {
                    self.note_what_came(pass, to);
                }
                self.tell();
            }
            "room" => return Ok(json!({ "free": here.room()? })),
            "make" => here.make(&entry()?)?,
            "has" => return Ok(json!({ "has": here.has(&entry()?)? })),
            "write" => {
                let data = base64::decode(request["data"].as_str().unwrap_or("?"));
                let data = data.ok_or_else(|| Refusal::new("The piece could not be read."))?;
                here.write(&entry()?, get(request, "at")?, &data)?;
            }
            "finish" => {
                let entry = entry()?;
                let key = (entry.of, entry.below.clone());
                let refused = self
                    .passes
                    .opened(&pass.id, |opened| opened.refused.contains(&key));
                let name = from_text(&get::<String>(request, "name")?);
                let kept = !refused && here.finish(&entry, get(request, "size")?, &name)?;
                if !kept {
                    self.passes
                        .opened(&pass.id, |opened| opened.refused.insert(key));
                }
                return Ok(json!({ "kept": kept }));
            }
            "finish-folder" => here.finish_folder(&entry()?)?,
            "number" => return Ok(json!({ "number": here.number(&entry()?)? })),
            "holds" => {
                let of: usize = get(request, "of")?;
                return Ok(json!({ "holds": pass.placed.contains_key(&of) || here.holds(of)? }));
            }
            "put" => {
                let of: usize = get(request, "of")?;
                if let Some(placed) = pass.placed.get(&of) {
                    return Ok(json!({ "placed": placed }));
                }
                let name = from_text(&get::<String>(request, "name")?);
                let placed = here.put(of, &name, get::<Same>(request, "same")?)?;
                let mut all = lock(&self.passes.all);
                if let Some(pass) = all.iter_mut().find(|p| p.id == pass.id) {
                    pass.placed.insert(of, placed.clone());
                }
                self.store.save("passes.json", &*all);
                return Ok(json!({ "placed": placed }));
            }
            _ => return Err(Refusal::new("This copy may not do that.")),
        }
        Ok(json!({}))
    }

    /// Ends passes that nobody used for a week, with what was half there.
    pub fn end_old_passes(&self, now: u64) {
        let old = |pass: &&Pass| pass.used + KEPT < now;
        let old: Vec<Pass> = lock(&self.passes.all).iter().filter(old).cloned().collect();
        for pass in old {
            if let For::In { to, .. } = &pass.what
                && let Ok(here) = Here::open(self, to, &pass.id)
            {
                let _ = here.clear();
            }
            self.passes.end(&pass.id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::What;

    #[test]
    fn a_long_list_goes_in_parts() {
        let entry = |below: &str| Entry {
            of: 0,
            below: below.into(),
            what: What::File,
            size: 0,
            changed: 0,
            mode: 0,
        };
        let long = "x".repeat(400);
        let list = [entry("1234567890"), entry("abcde"), entry(&long), entry("")];
        let many = |from, letters| {
            let (part, end) = part_of(&list, from, letters);
            (part.len(), end)
        };
        // The first two take 160 and 155
        assert_eq!(many(0, 314), (1, false));
        assert_eq!(many(0, 315), (2, false));
        assert_eq!(many(1, 315), (1, false));
        // One that is too long goes alone, or it would never end
        assert_eq!(many(2, 315), (1, false));
        assert_eq!(many(3, 150), (1, true));
        assert_eq!(many(2, 700), (2, true));
        assert_eq!(many(4, 700), (0, true));
        assert_eq!(many(5, 700), (0, true));
        assert_eq!(part_of(&list, 1, 155).0[0].below, "abcde");
    }
}

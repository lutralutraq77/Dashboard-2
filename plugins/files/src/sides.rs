//! The two ends of a copy. Each is on this server, or on a linked one where the same plugin does the
//! work, see passes.rs.

use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
};

use plugin_kit::{Refusal, base64};
use serde_json::{Value, json};

use crate::{
    disks::room,
    keeper::Keeper,
    paths::{from_text, to_text},
    secrets,
    staging::{Placed, Same, Staging},
    tree::{Entry, Listed, Source, What},
};

/// Bytes in one request to a linked server. As text they become a third more, and a request has at most
/// a million.
pub const FAR_PIECE: usize = 600 * 1024;

pub trait From {
    fn list(&self, go_on: &dyn Fn() -> bool) -> Result<Listed, Refusal>;
    fn piece(&self, entry: &Entry, at: u64, most: usize) -> Result<Vec<u8>, Refusal>;
    /// The size and time of a file now, or nothing if it is gone.
    fn look(&self, entry: &Entry) -> Result<Option<(u64, i64)>, Refusal>;
    /// Gives what stayed, because it changed.
    fn remove(&self, entries: &[Entry]) -> Result<Vec<String>, Refusal>;
}

pub trait Into {
    fn room(&self) -> Result<Option<u64>, Refusal>;
    fn make(&self, entry: &Entry) -> Result<(), Refusal>;
    fn has(&self, entry: &Entry) -> Result<bool, Refusal>;
    fn write(&self, entry: &Entry, at: u64, bytes: &[u8]) -> Result<(), Refusal>;
    fn finish(&self, entry: &Entry, size: u64, name: &OsStr) -> Result<bool, Refusal>;
    fn finish_folder(&self, entry: &Entry) -> Result<(), Refusal>;
    fn number(&self, entry: &Entry) -> Result<u32, Refusal>;
    fn holds(&self, of: usize) -> Result<bool, Refusal>;
    fn put(&self, of: usize, name: &OsStr, same: Same) -> Result<Option<Placed>, Refusal>;
    fn clear(&self) -> Result<(), Refusal>;
    /// Whether secrets and links stay out.
    fn is_clean(&self) -> bool;
}

/// Whether something has to stay out because of its name or kind alone.
pub fn refuses(clean: bool, entry: &Entry, name: &OsStr) -> bool {
    clean
        && match entry.what {
            What::Folder => false,
            What::File => secrets::by_name(name),
            What::Link(_) => true,
        }
}

impl From for Source {
    fn list(&self, go_on: &dyn Fn() -> bool) -> Result<Listed, Refusal> {
        Source::list(self, go_on)
    }

    fn piece(&self, entry: &Entry, at: u64, most: usize) -> Result<Vec<u8>, Refusal> {
        self.read(entry)?.piece(at, most)
    }

    fn look(&self, entry: &Entry) -> Result<Option<(u64, i64)>, Refusal> {
        Ok(Source::look(self, entry))
    }

    fn remove(&self, entries: &[Entry]) -> Result<Vec<String>, Refusal> {
        Ok(Source::remove(self, entries))
    }
}

/// The end on this server.
pub struct Here<'a> {
    pub staging: Staging,
    pub keeper: &'a Keeper,
}

impl<'a> Here<'a> {
    pub fn open(keeper: &'a Keeper, target: &Path, id: &str) -> Result<Self, Refusal> {
        let aside = keeper.aside(target);
        Ok(Self {
            staging: Staging::open(target, id, aside.as_deref())?,
            keeper,
        })
    }
}

impl Into for Here<'_> {
    fn room(&self) -> Result<Option<u64>, Refusal> {
        Ok(room(&self.staging.target.path).map(|room| room.free))
    }

    fn make(&self, entry: &Entry) -> Result<(), Refusal> {
        self.staging.make(entry)
    }

    fn has(&self, entry: &Entry) -> Result<bool, Refusal> {
        Ok(self.staging.has(entry))
    }

    fn write(&self, entry: &Entry, at: u64, bytes: &[u8]) -> Result<(), Refusal> {
        self.staging.write(entry, at, bytes)
    }

    fn finish(&self, entry: &Entry, size: u64, name: &OsStr) -> Result<bool, Refusal> {
        self.staging.finish(entry, size, name)
    }

    fn finish_folder(&self, entry: &Entry) -> Result<(), Refusal> {
        self.staging.finish_folder(entry)
    }

    fn number(&self, entry: &Entry) -> Result<u32, Refusal> {
        self.staging.number(entry)
    }

    fn holds(&self, of: usize) -> Result<bool, Refusal> {
        Ok(self.staging.holds(of))
    }

    fn put(&self, of: usize, name: &OsStr, same: Same) -> Result<Option<Placed>, Refusal> {
        self.staging.put(of, name, same, &self.keeper.trash)
    }

    fn clear(&self) -> Result<(), Refusal> {
        self.staging.clear();
        Ok(())
    }

    fn is_clean(&self) -> bool {
        self.staging.is_clean()
    }
}

/// One of the ends on a linked server. `ask` sends a request there and waits as long as it takes.
pub struct There<'a> {
    pub ask: Box<dyn Fn(Value) -> Result<Value, Refusal> + 'a>,
    pub clean: bool,
}

fn odd() -> Refusal {
    Refusal::new("The other server answered something odd.")
        .hint("It may have an older version of the plugin Files.")
}

fn read<T: serde::de::DeserializeOwned>(value: &Value) -> Result<T, Refusal> {
    serde_json::from_value(value.clone()).map_err(|_| odd())
}

impl From for There<'_> {
    fn list(&self, go_on: &dyn Fn() -> bool) -> Result<Listed, Refusal> {
        let mut entries: Vec<Entry> = Vec::new();
        loop {
            if !go_on() {
                return Err(Refusal::new("It was stopped."));
            }
            let part = (self.ask)(json!({ "op": "list", "from": entries.len() }))?;
            let more: Vec<Entry> = read(&part["entries"])?;
            let end = more.is_empty();
            entries.extend(more);
            if end || part["end"] == true {
                let left_out = read(&part["left_out"])?;
                return Ok(Listed { entries, left_out });
            }
        }
    }

    fn piece(&self, entry: &Entry, at: u64, most: usize) -> Result<Vec<u8>, Refusal> {
        let request = json!({ "op": "piece", "entry": entry, "at": at, "most": most });
        let part = (self.ask)(request)?;
        base64::decode(part["data"].as_str().unwrap_or("?")).ok_or_else(odd)
    }

    fn look(&self, entry: &Entry) -> Result<Option<(u64, i64)>, Refusal> {
        read(&(self.ask)(json!({ "op": "look", "entry": entry }))?["now"])
    }

    fn remove(&self, entries: &[Entry]) -> Result<Vec<String>, Refusal> {
        let mut stayed = Vec::new();
        // From the end, because what is inside has to go first
        for part in entries.rchunks(100) {
            let answer = (self.ask)(json!({ "op": "remove", "entries": part }))?;
            stayed.extend(read::<Vec<String>>(&answer["stayed"])?);
        }
        Ok(stayed)
    }
}

impl Into for There<'_> {
    fn room(&self) -> Result<Option<u64>, Refusal> {
        read(&(self.ask)(json!({ "op": "room" }))?["free"])
    }

    fn make(&self, entry: &Entry) -> Result<(), Refusal> {
        (self.ask)(json!({ "op": "make", "entry": entry })).map(|_| ())
    }

    fn has(&self, entry: &Entry) -> Result<bool, Refusal> {
        read(&(self.ask)(json!({ "op": "has", "entry": entry }))?["has"])
    }

    fn write(&self, entry: &Entry, at: u64, bytes: &[u8]) -> Result<(), Refusal> {
        for (n, part) in bytes.chunks(FAR_PIECE).enumerate() {
            let at = at + (n * FAR_PIECE) as u64;
            (self.ask)(
                json!({ "op": "write", "entry": entry, "at": at, "data": base64::encode(part) }),
            )?;
        }
        Ok(())
    }

    fn finish(&self, entry: &Entry, size: u64, name: &OsStr) -> Result<bool, Refusal> {
        let request =
            json!({ "op": "finish", "entry": entry, "size": size, "name": to_text(name) });
        read(&(self.ask)(request)?["kept"])
    }

    fn finish_folder(&self, entry: &Entry) -> Result<(), Refusal> {
        (self.ask)(json!({ "op": "finish-folder", "entry": entry })).map(|_| ())
    }

    fn number(&self, entry: &Entry) -> Result<u32, Refusal> {
        read(&(self.ask)(json!({ "op": "number", "entry": entry }))?["number"])
    }

    fn holds(&self, of: usize) -> Result<bool, Refusal> {
        read(&(self.ask)(json!({ "op": "holds", "of": of }))?["holds"])
    }

    fn put(&self, of: usize, name: &OsStr, same: Same) -> Result<Option<Placed>, Refusal> {
        let request = json!({ "op": "put", "of": of, "name": to_text(name), "same": same });
        read(&(self.ask)(request)?["placed"])
    }

    fn clear(&self) -> Result<(), Refusal> {
        (self.ask)(json!({ "op": "end" })).map(|_| ())
    }

    fn is_clean(&self) -> bool {
        self.clean
    }
}

/// The names of some paths from a linked server.
pub fn names_of(paths: &[String]) -> Vec<OsString> {
    let name = |path: &String| {
        let path = PathBuf::from(from_text(path));
        crate::paths::name_of(&path).to_os_string()
    };
    paths.iter().map(name).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_list_comes_in_parts() {
        let file = |n: usize| json!({ "of": n, "below": "", "what": What::File, "size": 1, "changed": 1, "mode": 420 });
        // The last part says so, or it is empty
        for says_so in [true, false] {
            let there = There {
                ask: Box::new(move |request| {
                    let from = request["from"].as_u64().unwrap() as usize;
                    let part: Vec<_> = (from..5).take(2).map(file).collect();
                    let end = says_so && from + part.len() == 5;
                    Ok(json!({ "entries": part, "end": end, "left_out": ["socket"] }))
                }),
                clean: false,
            };
            let list = there.list(&|| true).unwrap();
            let all: Vec<_> = list.entries.iter().map(|entry| entry.of).collect();
            assert_eq!(all, [0, 1, 2, 3, 4]);
            assert_eq!(list.left_out, ["socket"]);
            assert!(there.list(&|| false).is_err());
        }
    }

    #[test]
    fn a_long_piece_goes_in_parts() {
        let got = std::cell::RefCell::new(Vec::new());
        let there = There {
            ask: Box::new(|request| {
                let data = base64::decode(request["data"].as_str().unwrap()).unwrap();
                let at = request["at"].as_u64().unwrap() as usize;
                got.borrow_mut().push((at, data.len()));
                Ok(json!({}))
            }),
            clean: false,
        };
        let entry = serde_json::from_value(json!({ "of": 0, "below": "", "what": What::File,
            "size": 1, "changed": 1, "mode": 420 }));
        there
            .write(&entry.unwrap(), 10, &vec![0; 2 * FAR_PIECE + 5])
            .unwrap();
        drop(there);
        let parts = [
            (10, FAR_PIECE),
            (10 + FAR_PIECE, FAR_PIECE),
            (10 + 2 * FAR_PIECE, 5),
        ];
        assert_eq!(got.into_inner(), parts);
    }
}

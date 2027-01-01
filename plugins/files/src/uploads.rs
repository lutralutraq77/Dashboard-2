//! Files from the person's computer. They come in pieces, grow out of sight, and get their name when
//! they are complete.

use std::{path::PathBuf, sync::Mutex};

use plugin_kit::{Answer, Refusal, base64};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{
    change::done,
    disks::room,
    keeper::{Keeper, Who, lock},
    paths::{as_text, name_of, new_name, shown, to_text},
    secrets,
    sides::{Here, Into},
    staging::Same,
    store::{Store, now, secret},
    tree::{Entry, What},
    undo::made,
};

/// An upload that nobody goes on with ends after a day.
const KEPT: u64 = 24 * 3600 * 1000;
const MOST: usize = 200;

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Upload {
    id: String,
    #[serde(with = "as_text")]
    to: PathBuf,
    name: String,
    size: u64,
    used: u64,
    /// Bytes that are here. They come in order.
    #[serde(skip)]
    got: u64,
}

impl Upload {
    fn entry(&self) -> Entry {
        Entry {
            of: 0,
            below: String::new(),
            what: What::File,
            size: self.size,
            changed: now() as i64 * 1_000_000,
            mode: 0o644,
        }
    }
}

pub struct Uploads {
    store: Store,
    all: Mutex<Vec<Upload>>,
}

impl Uploads {
    pub fn open(store: &Store) -> Self {
        Self {
            all: Mutex::new(store.load("uploads.json")),
            store: store.clone(),
        }
    }

    fn find(&self, id: &str) -> Result<Upload, Refusal> {
        let mut all = lock(&self.all);
        let upload = all.iter_mut().find(|upload| upload.id == id);
        let upload = upload.ok_or_else(|| Refusal::new("This upload has ended. Try it again."))?;
        upload.used = now();
        Ok(upload.clone())
    }

    fn end(&self, id: &str) {
        let mut all = lock(&self.all);
        all.retain(|upload| upload.id != id);
        self.store.save("uploads.json", &*all);
    }
}

impl Keeper {
    pub fn upload(&self, to: &str, name: &str, size: u64) -> Answer {
        let named = new_name(name)?;
        let to = self.real(to)?;
        let folder = self.open_folder(&to)?;
        if let Some(why) = self.closed(&folder) {
            return Err(Refusal::new(why));
        }
        if to == self.space.join("projects") {
            return Err(Refusal::new("Only projects belong in here."));
        }
        if self.is_boxed(&to) && secrets::by_name(&named) {
            return Err(self.stays_out_of_box(name));
        }
        if room(&to).is_some_and(|room| room.free < size) {
            return Err(Refusal::new("There is no room for that here."));
        }
        let id = secret().map_err(|e| Refusal::new(format!("Nothing can be uploaded: {e}.")))?;
        Here::open(self, &to, &id)?;
        let mut all = lock(&self.uploads.all);
        if all.len() >= MOST {
            return Err(Refusal::new("Too many uploads at once."));
        }
        all.push(Upload {
            id: id.clone(),
            to,
            name: name.into(),
            size,
            used: now(),
            got: 0,
        });
        self.store.save("uploads.json", &*all);
        Ok(json!({ "upload": id }))
    }

    fn stays_out_of_box(&self, name: &str) -> Refusal {
        Refusal::new(format!(
            "{name} looks like it holds a password or key, so it stays out of AI Box."
        ))
        .hint("Claude could read it if a chat is running.")
        .code("secret")
    }

    pub fn upload_piece(&self, id: &str, at: u64, data: &str) -> Answer {
        let upload = self.uploads.find(id)?;
        let data =
            base64::decode(data).ok_or_else(|| Refusal::new("The piece could not be read."))?;
        if at.saturating_add(data.len() as u64) > upload.size {
            return Err(Refusal::new("The file is longer than it was."));
        }
        if at > upload.got {
            return Err(Refusal::new("A part of the file is missing. Try it again."));
        }
        Here::open(self, &upload.to, id)?.write(&upload.entry(), at, &data)?;
        let mut all = lock(&self.uploads.all);
        if let Some(upload) = all.iter_mut().find(|upload| upload.id == id) {
            upload.got = upload.got.max(at + data.len() as u64);
        }
        Ok(json!({}))
    }

    pub fn uploaded(&self, who: &Who, id: &str) -> Answer {
        let upload = self.uploads.find(id)?;
        if upload.got != upload.size {
            return Err(Refusal::new("A part of the file is missing. Try it again."));
        }
        let here = Here::open(self, &upload.to, id)?;
        let name = new_name(&upload.name)?;
        let placed = here
            .finish(&upload.entry(), upload.size, &name)
            .and_then(|kept| match kept {
                true => here.put(0, &name, Same::Both),
                false => Err(self.stays_out_of_box(&upload.name)),
            });
        let _ = here.clear();
        self.uploads.end(id);
        let placed = placed?.ok_or_else(|| Refusal::new("The upload was lost. Try it again."))?;
        let name = name_of(&placed.path);
        let words = format!("Uploaded {}", shown(name));
        let undo = self.note(who, &words, made(&placed));
        Ok(done(&words, undo, json!({ "name": to_text(name) })))
    }

    /// Ends an upload before it is complete.
    pub fn stop_upload(&self, id: &str) -> Answer {
        let upload = self.uploads.find(id)?;
        if let Ok(here) = Here::open(self, &upload.to, id) {
            let _ = here.clear();
        }
        self.uploads.end(id);
        Ok(json!({}))
    }

    pub fn end_old_uploads(&self, now: u64) {
        let old = |upload: &&Upload| upload.used + KEPT < now;
        let all = lock(&self.uploads.all);
        let old: Vec<_> = all.iter().filter(old).map(|u| u.id.clone()).collect();
        drop(all);
        for id in old {
            let _ = self.stop_upload(&id);
        }
    }
}

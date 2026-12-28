//! Requests that may come twice, because the line between two servers broke before the answer
//! was there. Whoever asks gives the request a random name; the same name gets the first answer.

use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
};

use plugin_kit::Answer;
use serde_json::Value;

use crate::{
    files::{self, Files, is_id},
    office::no,
    settings::ANSWERS_KEPT,
};

/// Empty while the request is still being worked on.
type Slot = Arc<OnceLock<Answer>>;

pub struct Answered {
    file: PathBuf,
    /// The newest last.
    slots: Mutex<VecDeque<(String, Slot)>>,
}

impl Answered {
    pub fn open(files: &Files) -> Self {
        let file = files.answered();
        let kept: Vec<(String, Value)> = match file.exists() {
            true => files::read(&file).unwrap_or_default(),
            false => Vec::new(),
        };
        let slots = kept
            .into_iter()
            .map(|(name, answer)| (name, Arc::new(OnceLock::from(Ok(answer)))));
        Self {
            file,
            slots: Mutex::new(slots.collect()),
        }
    }

    /// Does something, unless a request with this name did it before. One that comes while the
    /// first is still busy waits for its answer. Without a name it is always done.
    pub fn once(&self, name: &str, act: impl FnOnce() -> Answer) -> Answer {
        if name.is_empty() {
            return act();
        }
        if !is_id(name) {
            return Err(no("The name in once has letters, digits and dashes.").field("once"));
        }
        let slot = {
            let mut slots = self.slots.lock().unwrap();
            match slots.iter().find(|(n, _)| n == name) {
                Some((_, slot)) => slot.clone(),
                None => {
                    let slot = Slot::default();
                    slots.push_back((name.into(), slot.clone()));
                    if slots.len() > ANSWERS_KEPT {
                        slots.pop_front();
                    }
                    slot
                }
            }
        };
        let mut is_new = false;
        let answer = slot.get_or_init(|| {
            is_new = true;
            act()
        });
        if is_new && answer.is_ok() {
            self.save();
        }
        answer.clone()
    }

    /// Only what was done has to outlive a restart. Something refused can be tried again.
    fn save(&self) {
        let slots = self.slots.lock().unwrap();
        let done = |(name, slot): &(String, Slot)| {
            let answer = slot.get()?.as_ref().ok()?;
            Some((name.clone(), answer.clone()))
        };
        let kept: Vec<_> = slots.iter().filter_map(done).collect();
        let text = serde_json::to_string(&kept).expect("JSON can be written");
        if let Err(error) = files::write(&self.file, &text) {
            eprintln!("could not save what was answered: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, thread, time::Duration};

    use serde_json::json;

    use super::*;
    use crate::files::tests::files;

    #[test]
    fn a_name_is_used_once_also_after_a_restart() {
        let files = files();
        let answered = Answered::open(&files);
        let count = Cell::new(0);
        let act = || {
            count.set(count.get() + 1);
            Ok(json!({ "n": count.get() }))
        };
        assert_eq!(answered.once("a", act).unwrap()["n"], 1);
        assert_eq!(answered.once("a", act).unwrap()["n"], 1);
        assert_eq!(answered.once("b", act).unwrap()["n"], 2);
        let again = Answered::open(&files);
        assert_eq!(again.once("a", act).unwrap()["n"], 1);
        assert_eq!(again.once("", act).unwrap()["n"], 3);
        assert_eq!(again.once("", act).unwrap()["n"], 4);
        assert!(again.once("../a", act).is_err());
        assert_eq!(count.get(), 4);
    }

    #[test]
    fn a_refusal_can_be_tried_again_after_a_restart() {
        let files = files();
        let answered = Answered::open(&files);
        assert!(answered.once("a", || Err(no("No."))).is_err());
        assert!(answered.once("a", || Ok(json!({}))).is_err());
        answered.once("b", || Ok(json!({}))).unwrap();
        assert!(Answered::open(&files).once("a", || Ok(json!({}))).is_ok());
    }

    #[test]
    fn the_same_request_waits_for_the_first() {
        let answered = &Answered::open(&files());
        thread::scope(|s| {
            let slow = || {
                thread::sleep(Duration::from_millis(100));
                Ok(json!({ "by": "first" }))
            };
            s.spawn(move || answered.once("a", slow));
            thread::sleep(Duration::from_millis(30));
            let second = answered.once("a", || Ok(json!({ "by": "second" })));
            assert_eq!(second.unwrap()["by"], "first");
        });
    }

    #[test]
    fn the_oldest_answers_go() {
        let answered = Answered::open(&files());
        for n in 0..=ANSWERS_KEPT {
            answered
                .once(&format!("n{n}"), || Ok(json!({ "n": n })))
                .unwrap();
        }
        let again = |name: &str| answered.once(name, || Ok(json!({ "n": "new" }))).unwrap();
        assert_eq!(again("n1")["n"], 1);
        assert_eq!(again("n0")["n"], "new");
    }
}

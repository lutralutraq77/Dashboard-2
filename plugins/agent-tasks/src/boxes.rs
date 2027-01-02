//! Agents in a closed box. The program is the one of the AI Box plugin, used here as a library, so
//! both plugins show the same projects and chats. A request with `in: "box"` goes there as it is,
//! and its `api.rs` says who may do what. Its news comes back inside an event called `box`.

use std::{
    sync::{Arc, Weak},
    thread,
    time::Duration,
};

use plugin_kit::{Answer, Caller, Event, Program};
use serde_json::{Value, json};

use crate::office::{Office, no};

pub const NEWS: &str = "box";
/// How often it is checked whether this program still needs the news.
const STILL_HERE: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 60 });

pub fn is_for(request: &Value) -> bool {
    request["in"] == "box"
}

impl Office {
    pub fn answer_for_boxes(self: &Arc<Self>, caller: &Caller, request: Value) -> Answer {
        if caller.via.is_some() {
            return Err(no("Agents in a box can only be used on their own server.")
                .hint("Open the dashboard of that server."));
        }
        let events = self.door.open()?;
        // Before the answer, so that nothing is missed after it
        self.hears_boxes.call_once(|| {
            let now = events.wait(0, Duration::ZERO);
            let last = now.last().map_or(0, |event| event.seq);
            let this = Arc::downgrade(self);
            thread::spawn(move || pass_on(&this, last));
        });
        self.door.answer(caller, request)
    }
}

/// Tells the pages what happens in the boxes.
fn pass_on(office: &Weak<Office>, mut last: u64) {
    while let Some(office) = office.upgrade() {
        let Ok(events) = office.door.open() else {
            return;
        };
        for Event { seq, kind, data } in events.wait(last, STILL_HERE) {
            last = seq;
            let news = json!({ "type": kind, "data": data });
            office.events.push(NEWS, news);
        }
    }
}

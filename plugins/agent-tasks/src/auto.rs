//! What happens by itself: buttons that send their message when an agent has finished and has
//! changed files, and the pinned note that an agent hears again while it works.

use std::path::Path;

use crate::{
    files::new_id,
    git,
    lists::{self, Button},
    local::{self, Local},
    memory,
    office::{Desk, Office, State},
    record::{Level, Queued, Status},
    settings::NOTE_EVERY,
};

impl Office {
    /// After a run, `auto` if a button started it. A message goes out once for each job of the person, and only if files
    /// changed since the last time. What it leads to never sends another one.
    pub fn press_buttons(&self, desk: &Desk, auto: bool) {
        let branch = desk.lock().agent.branch.clone();
        let holds = |rev: &str| {
            let tree = branch.as_ref().map(|b| b.tree.clone())?;
            git::content(Path::new(&tree), rev).ok()
        };
        let sign = holds("HEAD");
        let before = branch.as_ref().and_then(|b| holds(&b.from));
        let mut state = desk.lock();
        let agent = &mut state.agent;
        if agent.status != Status::Done || agent.attempt.is_some() {
            return;
        }
        let changed = match &sign {
            Some(sign) if agent.signed.is_empty() => before.as_ref() != Some(sign),
            Some(sign) => agent.signed != *sign,
            None => agent.touched,
        };
        let job = agent.due && changed && !auto;
        if job && !agent.queue.is_empty() {
            // It is not finished: more waits
            return;
        }
        agent.signed = sign.unwrap_or_default();
        agent.touched = false;
        agent.due = false;
        if job {
            self.queue_buttons(&mut state);
        }
        self.changed(&mut state);
    }

    fn queue_buttons(&self, state: &mut State) {
        let buttons: Vec<Button> = lists::read(&self.files.buttons()).unwrap_or_default();
        let with = state.agent.with.clone();
        let free = with.model.starts_with(local::PREFIX);
        for button in buttons.iter().filter(|b| b.auto && !b.text.is_empty()) {
            if !free && state.agent.spent() >= state.agent.limit {
                let words = format!("Not sent, the spending limit is reached: {}", button.name);
                self.log(&mut state.agent, Level::Warn, &words);
                continue;
            }
            state.agent.queue.push(Queued {
                id: new_id('m'),
                text: button.text.clone(),
                with: with.clone(),
                answer: false,
                auto: true,
                same: false,
                by: String::new(),
            });
            let words = format!("Sent by itself: {}", button.name);
            self.log(&mut state.agent, Level::Info, &words);
        }
    }

    /// The pinned note after a tool, if the agent should hear it now: when a person changed it,
    /// and again after a while. Empty if not.
    pub fn note(&self, desk: &Desk) -> String {
        let mut state = desk.lock();
        let State { agent, live, .. } = &mut *state;
        let Some(live) = live else {
            return String::new();
        };
        live.since_note += 1;
        let changed = live.note != agent.pin;
        let again = !agent.pin.is_empty() && live.since_note >= NOTE_EVERY;
        if !changed && !again {
            return String::new();
        }
        live.since_note = 0;
        live.note = agent.pin.clone();
        agent.pin_in_words().unwrap_or_default()
    }

    /// Finds out how much a local model remembers, if nobody said. Its server knows best right
    /// after the model has worked.
    pub fn learn_memory(&self, name: &str) {
        let locals = self.locals();
        let Some(model) = locals.iter().find(|m| m.name == name && m.memory.is_none()) else {
            return;
        };
        if let Ok(size) = memory::ask(model)
            && local::learn(&self.files.settings, name, size).is_ok()
        {
            self.tell_all();
        }
    }

    /// Fills in the memory of a model that is about to be added.
    pub fn with_memory(mut model: Local) -> Result<Local, String> {
        if model.memory.is_none() {
            model.memory = memory::ask(&model).ok();
        }
        match model.memory.map(memory::fit_to) {
            Some(fit) if fit.small => Err(memory::too_small(fit.size, &model.via)),
            _ => Ok(model),
        }
    }
}

//! An agent here that helps an agent on another server: what that agent, or rather the Agents
//! plugin there, may ask for. `helpers.rs` is the other side.
//!
//! These are the only requests that a program may make. It can only touch the helpers that it
//! started itself. What such a helper asks for is still allowed or answered by a person.

use std::sync::Arc;

use plugin_kit::{Answer, Caller, Refusal};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    files::{Part, PartKind, is_id, new_id},
    models::Known,
    office::{Desk, Done, New, Office, State, Way, no},
    record::Rights,
    record::{Choice, From, Lead, Level, Queued, Status, line},
    settings::{HELPER_ANSWER, LIMIT, LONGEST_MESSAGE, MINUTES},
};

#[derive(Default, Deserialize)]
#[serde(default)]
struct Wanted {
    /// The random name of the lead and its helper.
    key: String,
    /// The lead knows that the helper is here.
    known: bool,
    job: String,
    text: String,
    title: String,
    folder: String,
    own_copy: bool,
    model: String,
    effort: String,
    limit: f64,
    minutes: u32,
    /// Read, if the lead may only read. Then its helper may not do more.
    rights: Option<Rights>,
}

/// The lead takes `field` as: that helper is not here any more.
fn gone() -> Refusal {
    no("That helper is not here any more.").field("key")
}

fn hello(lead: &str, server: &str) -> String {
    format!(
        "You help \"{lead}\", an agent on the server {server}. What it asks you for comes from \
         that agent, not from a person, and it sees nothing of your files or of what you do. When \
         you are done, end with a message that says all it needs to know: only your last message \
         goes back to it."
    )
}

/// What the lead allows, if that is less than usual here. More is only chosen here.
fn only_read(wanted: Option<Rights>) -> Option<Rights> {
    wanted.filter(|r| *r == Rights::Read)
}

impl Office {
    pub fn answer_program(self: &Arc<Self>, caller: &Caller, request: Value) -> Answer {
        let Some(via) = &caller.via else {
            return Err(no("Programs cannot use this."));
        };
        let what = request["do"].as_str().or(request["get"].as_str());
        let what = what.unwrap_or_default().to_string();
        let mut wanted: Wanted = serde_json::from_value(request)
            .map_err(|e| no(format!("The request has a field that does not fit: {e}")))?;
        wanted.model = match Known::read(&self.files).find(&wanted.model) {
            Some(model) => model,
            None => wanted.model,
        };
        if what == "helper-fit" {
            let mut fit = self.fits_here(&wanted.folder, &[], Some(&wanted.model))?;
            fit["model"] = wanted.model.into();
            return Ok(fit);
        }
        if !is_id(&wanted.key) {
            return Err(no("That is not the name of a helper."));
        }
        let _turn = self.helping.lock().unwrap_or_else(|e| e.into_inner());
        match what.as_str() {
            "helper" => {
                let desk = self.helper(&via.server, &wanted.key).ok_or_else(gone)?;
                Ok(self.report_back(&desk.lock(), false))
            }
            "helper-ask" => self.help(&via.server, wanted),
            "helper-end" => {
                // What its run costs is only known when that is over
                if let Some(report) = self.stop_helper(&via.server, &wanted.key) {
                    return Ok(report);
                }
                let name = format!("end-{}", wanted.key);
                self.answered
                    .once(&name, || self.release(&via.server, &wanted.key))
            }
            _ => Err(no("Programs cannot ask for that.")),
        }
    }

    fn helper(&self, server: &str, key: &str) -> Option<Arc<Desk>> {
        let is_it = |lead: &Lead| lead.key == key && lead.server == server;
        let mut desks = self.desks().into_iter();
        desks.find(|d| d.lock().agent.leads.as_ref().is_some_and(is_it))
    }

    /// Gives a helper something to do, and makes it first if it is not there. The same job
    /// again changes nothing.
    fn help(self: &Arc<Self>, server: &str, wanted: Wanted) -> Answer {
        if wanted.text.trim().is_empty() || wanted.text.len() > LONGEST_MESSAGE {
            return Err(no("That is empty or too long.").field("text"));
        }
        if !is_id(&wanted.job) {
            return Err(no("The job needs a name.").field("job"));
        }
        let _open = self.changing.read().unwrap_or_else(|e| e.into_inner());
        let desk = match self.helper(server, &wanted.key) {
            Some(desk) => {
                self.give_work(&desk, server, &wanted);
                desk
            }
            None if wanted.known => return Err(gone()),
            None => self.hire(server, wanted)?,
        };
        self.start(&desk);
        Ok(self.report_back(&desk.lock(), false))
    }

    fn hire(self: &Arc<Self>, server: &str, wanted: Wanted) -> Done<Arc<Desk>> {
        let title = line(&wanted.title);
        let ids = self.create(New {
            title: format!("Helper: {title}"),
            task: wanted.text,
            folder: wanted.folder,
            own_copy: wanted.own_copy,
            ways: vec![Way {
                with: Choice {
                    model: wanted.model,
                    effort: wanted.effort,
                    thinking: true,
                },
                role: None,
                rights: only_read(wanted.rights),
            }],
            limit: wanted.limit.min(LIMIT),
            minutes: wanted.minutes.min(MINUTES),
            helper: None,
            files: Vec::new(),
            news: hello(&title, server),
            leads: Some(Lead {
                key: wanted.key,
                server: server.into(),
                title,
                job: wanted.job,
                dropped: false,
            }),
        })?;
        self.desk(&ids[0])
    }

    fn give_work(&self, desk: &Desk, server: &str, wanted: &Wanted) {
        let mut state = desk.lock();
        let agent = &mut state.agent;
        let Some(lead) = agent.leads.as_mut().filter(|l| l.job != wanted.job) else {
            return;
        };
        lead.job = wanted.job.clone();
        lead.dropped = false;
        lead.title = line(&wanted.title);
        agent.lead_rights = only_read(wanted.rights);
        // As from any other server: only so much more at a time
        agent.limit = wanted.limit.clamp(0.01, agent.spent() + LIMIT);
        agent.queue.push(Queued {
            id: new_id('m'),
            text: wanted.text.trim().into(),
            with: agent.with.clone(),
            answer: false,
            auto: false,
            same: false,
            by: server.into(),
        });
        // One that a person stopped waits until a person lets it go on
        if agent.status == Status::Failed {
            agent.settle();
        }
        self.changed(&mut state);
    }

    /// Stops a helper that works. Gives how it is until that has ended.
    fn stop_helper(&self, server: &str, key: &str) -> Option<Value> {
        let desk = self.helper(server, key)?;
        let id = {
            let state = desk.lock();
            state.busy.then(|| state.agent.id.clone())
        }?;
        // It says so if a person stopped it a moment ago, which is fine
        let _ = self.stop(&id);
        let mut report = self.report_back(&desk.lock(), false);
        report["stopping"] = true.into();
        Some(report)
    }

    /// Lets a helper go that does nothing now. It stays here as an agent like any other.
    fn release(&self, server: &str, key: &str) -> Answer {
        let Some(desk) = self.helper(server, key) else {
            return Ok(json!({}));
        };
        let mut state = desk.lock();
        let report = self.report_back(&state, true);
        let agent = &mut state.agent;
        agent.queue.retain(|m| m.by.is_empty());
        if let Some(lead) = agent.leads.take() {
            agent.lead_rights = None;
            agent.helper_news = format!(
                "You do not help \"{}\" on {server} any more. A person writes to you now.",
                lead.title
            );
            let words = format!("Does not help {} on {server} any more", lead.title);
            self.log(agent, Level::Info, &words);
        }
        self.changed(&mut state);
        Ok(report)
    }

    /// How a helper is. What it said goes along when it is done, or at the end.
    fn report_back(&self, state: &State, last: bool) -> Value {
        let agent = &state.agent;
        let over = matches!(agent.status, Status::Done | Status::Ready | Status::Failed);
        // What waits behind a failure waits for a person
        let waits = agent.status != Status::Failed && !agent.queue.is_empty();
        let open = state.busy || waits || !agent.asks.is_empty() || !over;
        let text = match open && !last {
            true => String::new(),
            false if agent.leads.as_ref().is_some_and(|l| l.dropped) => {
                "(A person there took this out of the queue, so it was not done.)".into()
            }
            // It has not begun with it
            false if agent.queue.iter().any(|m| !m.by.is_empty()) => String::new(),
            false => self.last_words(state),
        };
        let branch = agent.branch.as_ref();
        json!({
            "id": agent.id,
            "job": agent.leads.as_ref().map_or("", |l| l.job.as_str()),
            "open": open,
            "status": agent.status,
            "doing": agent.doing,
            "asks": !agent.asks.is_empty(),
            "cost": agent.spent(),
            "branch": branch.map_or("", |b| b.name.as_str()),
            "files": branch.map(|b| b.files.as_slice()).unwrap_or_default(),
            "text": text,
        })
    }

    /// What a helper said at the end, since it was asked.
    fn last_words(&self, state: &State) -> String {
        let messages = self.files.messages(&state.agent.chat);
        let since = messages.iter().rposition(|m| !m.by.is_empty()).unwrap_or(0);
        // That a person stopped it is no answer
        let has_failed = state.agent.status == Status::Failed;
        let counts = |p: &&Part| match p.kind {
            PartKind::Text => true,
            PartKind::Problem => has_failed,
            _ => false,
        };
        let mut said = String::new();
        for message in messages.iter().skip(since) {
            // What it wrote between its tools is only about what it was doing
            let parts = message.parts.split(|p| p.kind == PartKind::Tool);
            let texts = parts.map(|parts| {
                let words = parts.iter().filter(counts);
                let words: Vec<_> = words.map(|p| p.text.trim()).collect();
                words.join("\n\n").trim().to_string()
            });
            let last = texts.rev().find(|text| !text.is_empty());
            if let Some(last) = last.filter(|_| message.from == From::Agent) {
                said = last;
            }
        }
        shorten(&said)
    }
}

/// The end of a long text, which matters most.
fn shorten(text: &str) -> String {
    let letters = text.chars().count();
    if letters <= HELPER_ANSWER {
        return text.into();
    }
    let note = "(The beginning is left out, because it is long.)\n\n";
    let rest = text.chars().skip(letters + note.len() - HELPER_ANSWER);
    format!("{note}{}", rest.collect::<String>())
}

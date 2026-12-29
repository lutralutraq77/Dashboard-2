//! An agent that works on two servers: it leads, and a helper on the other server does what it
//! asks. This is the side of the lead; `helping.rs` is the side of the helper.
//!
//! 1. A person gives the agent a helper: `both`. Nothing starts yet.
//! 2. The agent calls `ask_helper`. The job is written down in its record, and it goes on.
//! 3. The courier, a thread of this program, takes the job to the other server and looks there
//!    until it is done. The answer becomes a message to the agent.
//! 4. A person takes the helper away: `both-end`. It stops and stays there as an agent like any
//!    other.
//!
//! Everything the courier has to do is in the record of the lead. So it carries on after a
//! restart, and after the other server was away.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, OnceLock},
    thread,
};

use plugin_kit::{Refusal, Server};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    files::{self, Files, new_id},
    local,
    office::{Desk, Done, Office, State, message, no},
    record::{Agent, Choice, From, Helper, Job, Level, Queued, Seen, Status, line},
    settings::{
        EFFORTS, FAREWELLS, HELPER_ANSWER, HELPER_EVERY, HELPER_REST, LIMIT, LONGEST_MESSAGE,
        MOST_ASKED, MOST_FILES,
    },
    tries::part,
};

/// Why there is no answer from another server.
#[derive(Debug)]
pub enum Missed {
    /// It did not answer, so nobody knows whether it did what was asked.
    Away,
    No(Refusal),
}

/// The way to this plugin on other servers. The tests have one without a dashboard.
pub trait Reach: Send + Sync + 'static {
    fn servers(&self) -> Vec<Server>;
    fn ask(&self, server: &str, request: Value) -> Result<Value, Missed>;
}

impl Reach for plugin_kit::Link {
    fn servers(&self) -> Vec<Server> {
        self.servers()
    }

    fn ask(&self, server: &str, request: Value) -> Result<Value, Missed> {
        self.ask(server, request).map_err(missed)
    }
}

pub fn missed(refusal: Refusal) -> Missed {
    match refusal.code.as_deref() {
        Some("server_offline" | "no_answer") => Missed::Away,
        _ => Missed::No(refusal),
    }
}

#[derive(Clone, Deserialize, PartialEq, Serialize)]
struct Farewell {
    server: String,
    key: String,
}

#[derive(Default)]
pub struct Courier {
    /// The dashboard says here how to reach other servers.
    pub dashboard: plugin_kit::Link,
    /// A test has a way of its own.
    other: OnceLock<Arc<dyn Reach>>,
    /// Helpers that were given up, and whose server has not heard it yet.
    farewells: Mutex<Vec<Farewell>>,
    file: PathBuf,
    /// Someone has work for the courier.
    rung: Mutex<bool>,
    bell: Condvar,
}

impl Courier {
    pub fn open(files: &Files) -> Self {
        let file = files.farewells();
        let kept = file.exists().then(|| files::read(&file)).flatten();
        Self {
            farewells: Mutex::new(kept.unwrap_or_default()),
            file,
            ..Self::default()
        }
    }

    fn with_farewells(&self, change: impl FnOnce(&mut Vec<Farewell>)) {
        let mut farewells = self.farewells.lock().unwrap();
        change(&mut farewells);
        let excess = farewells.len().saturating_sub(FAREWELLS);
        farewells.drain(..excess);
        let text = serde_json::to_string(&*farewells).unwrap_or_default();
        if let Err(error) = files::write(&self.file, &text) {
            eprintln!("{} cannot be written: {error}", self.file.display());
        }
    }

    /// The helper hears that it is over as soon as its server answers.
    fn bid_farewell(&self, helper: &Helper) {
        if helper.started || helper.job.is_some() {
            let (server, key) = (helper.server.clone(), helper.key.clone());
            self.with_farewells(|all| all.push(Farewell { server, key }));
            self.ring();
        }
    }

    /// Tells it to those that do not know it yet.
    fn say_farewells(&self, silent: &mut HashSet<String>) {
        let all = self.farewells.lock().unwrap().clone();
        for one in all.iter().filter(|one| self.knows(&one.server)) {
            if silent.contains(&one.server) {
                continue;
            }
            match self.ask(&one.server, farewell(&one.key)) {
                Ok(answer) if answer["stopping"] == true => {}
                Ok(_) => self.with_farewells(|all| all.retain(|other| other != one)),
                Err(_) => _ = silent.insert(one.server.clone()),
            }
        }
    }

    fn knows(&self, server: &str) -> bool {
        self.servers().iter().any(|s| s.name == server)
    }

    pub fn servers(&self) -> Vec<Server> {
        self.way().servers()
    }

    fn way(&self) -> &dyn Reach {
        match self.other.get() {
            Some(other) => &**other,
            None => &self.dashboard,
        }
    }

    #[cfg(test)]
    pub fn reach_by(&self, way: Arc<dyn Reach>) {
        assert!(self.other.set(way).is_ok());
    }

    fn ask(&self, server: &str, request: Value) -> Result<Value, Missed> {
        self.way().ask(server, request)
    }

    fn ring(&self) {
        *self.rung.lock().unwrap() = true;
        self.bell.notify_all();
    }

    /// Until someone rings, or for a while. Gives whether someone did.
    fn rest(&self) -> bool {
        let rung = self.rung.lock().unwrap();
        let waits = |rung: &mut bool| !*rung;
        let woken = self.bell.wait_timeout_while(rung, HELPER_EVERY, waits);
        std::mem::take(&mut *woken.unwrap().0)
    }
}

/// The servers that did not answer. They are asked less and less often, because each request
/// is a line in the action log there. For each, how many rounds it is left alone, and how many of
/// those are left.
#[derive(Default)]
struct Quiet(HashMap<String, (u32, u32)>);

impl Quiet {
    /// The servers to leave alone in the next round.
    fn next(&mut self) -> HashSet<String> {
        let mut skip = HashSet::new();
        for (server, (_, left)) in &mut self.0 {
            if *left > 0 {
                *left -= 1;
                skip.insert(server.clone());
            }
        }
        skip
    }

    /// What came of that round.
    fn take(&mut self, silent: HashSet<String>, skipped: &HashSet<String>) {
        self.0
            .retain(|server, _| silent.contains(server) || skipped.contains(server));
        for server in silent {
            let (wait, left) = self.0.entry(server).or_default();
            *wait = (*wait * 2).clamp(1, HELPER_REST);
            *left = *wait;
        }
    }
}

/// What a person chooses for a helper.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Setup {
    pub server: String,
    pub folder: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// Without a choice: if the folder has a Git project.
    pub own_copy: Option<bool>,
}

/// How a helper is, as its server says. That could be anything, so it is cut to a usual size.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Report {
    /// The job it had last, and whether it still works on it.
    job: String,
    open: bool,
    cost: f64,
    text: String,
    #[serde(flatten)]
    seen: Seen,
}

fn read(answer: Value) -> Report {
    let mut report: Report = serde_json::from_value(answer).unwrap_or_default();
    let seen = &mut report.seen;
    for text in [
        &mut seen.id,
        &mut seen.status,
        &mut seen.doing,
        &mut seen.branch,
    ] {
        *text = line(text);
    }
    seen.files.truncate(MOST_FILES);
    for file in &mut seen.files {
        file.path = line(&file.path);
    }
    report.text = report.text.chars().take(HELPER_ANSWER).collect();
    report.cost = report.cost.max(0.0);
    report
}

/// What it changed, for the agent that leads.
fn changes(seen: &Seen) -> String {
    if seen.files.is_empty() {
        return String::new();
    }
    let names = seen.files.iter().take(20).map(|f| f.path.as_str());
    let names = names.collect::<Vec<_>>().join(", ");
    let more = match seen.files.len() {
        0..=20 => "",
        _ => " and more",
    };
    format!(
        "\n\nOn its branch {} these files differ from the project: {names}{more}.",
        seen.branch
    )
}

fn answer_in_words(server: &str, report: &Report) -> String {
    let text = match report.text.trim() {
        "" => "(It said nothing.)",
        text => text,
    };
    let how = match report.seen.status.as_str() {
        "failed" => "could not finish. It said",
        _ => "answered",
    };
    format!(
        "Your helper on {server} {how}:\n\n{text}{}\n\n(This comes from the helper, not from the \
         person.)",
        changes(&report.seen)
    )
}

/// What an agent hears when it gets a helper.
pub fn hello(helper: &Helper) -> String {
    format!(
        "You now have a helper: an agent on the server {}, in the folder {} there. Give it the \
         work that has to happen on that server with the tool ask_helper, and do the rest \
         yourself. When you need its answer first, end your turn: the answer comes as a message.",
        helper.server, helper.folder
    )
}

/// What the courier has to do for one agent.
enum Errand {
    Ask,
    Look,
    End,
}

fn errand(helper: &Helper, all: bool) -> Option<Errand> {
    match &helper.job {
        _ if helper.ending => Some(Errand::End),
        Some(job) if !job.sent => Some(Errand::Ask),
        Some(_) => Some(Errand::Look),
        None if helper.started && (all || helper.away) => Some(Errand::Look),
        None => None,
    }
}

/// How things stand for an agent whose helper is done, or gone, if it does nothing itself.
fn settle(state: &mut State) {
    if !state.busy && state.agent.status == Status::Ready {
        state.agent.settle();
    }
}

impl Office {
    /// Starts the courier.
    pub fn look_after_helpers(self: &Arc<Self>) {
        let office = self.clone();
        thread::spawn(move || {
            let mut servers = Vec::new();
            let mut round = 0u32;
            let mut quiet = Quiet::default();
            loop {
                let now = office.courier.servers();
                if now != servers {
                    servers = now;
                    office.tell_all();
                }
                let skip = quiet.next();
                let silent = office.visit_helpers(round.is_multiple_of(HELPER_REST), &skip);
                quiet.take(silent, &skip);
                if office.courier.rest() {
                    quiet = Quiet::default();
                }
                round = round.wrapping_add(1);
            }
        });
    }

    /// One round of the courier, without the servers in `skip`. With `all` it also looks at
    /// helpers that have nothing to do. Gives the servers that did not answer.
    pub fn visit_helpers(self: &Arc<Self>, all: bool, skip: &HashSet<String>) -> HashSet<String> {
        // One that does not answer would take as long for each agent
        let mut silent = HashSet::new();
        for desk in self.desks() {
            let (agent, helper) = {
                let state = desk.lock();
                match &state.agent.helper {
                    Some(helper) if !state.gone => (state.agent.clone(), helper.clone()),
                    _ => continue,
                }
            };
            let Some(errand) = errand(&helper, all) else {
                continue;
            };
            if skip.contains(&helper.server) {
                continue;
            }
            let answer = match silent.contains(&helper.server) {
                true => Err(Missed::Away),
                false => self
                    .courier
                    .ask(&helper.server, words(&errand, &agent, &helper)),
            };
            let is_silent = match &answer {
                Ok(_) => false,
                Err(Missed::Away) => true,
                Err(Missed::No(_)) => matches!(errand, Errand::End),
            };
            if is_silent {
                silent.insert(helper.server.clone());
            }
            self.come_back(&desk, &helper, &errand, answer);
        }
        silent.extend(skip.iter().cloned());
        self.courier.say_farewells(&mut silent);
        silent.retain(|server| !skip.contains(server));
        silent
    }

    /// Takes in what the other server said to an errand.
    fn come_back(
        self: &Arc<Self>,
        desk: &Arc<Desk>,
        before: &Helper,
        errand: &Errand,
        answer: Result<Value, Missed>,
    ) {
        let mut state = desk.lock();
        let is_same = |h: &&mut Helper| h.key == before.key && h.ending == before.ending;
        let Some(helper) = state.agent.helper.as_mut().filter(is_same) else {
            // A person changed something meanwhile. The next round sees that.
            return;
        };
        let was = helper.clone();
        helper.away = false;
        match (errand, answer) {
            (_, Err(Missed::Away)) => helper.away = true,
            (Errand::End, Ok(answer)) if answer["stopping"] == true => {
                let report = read(answer);
                helper.cost = report.cost;
                helper.seen = Some(report.seen);
            }
            (Errand::End, Ok(answer)) => {
                self.let_go(&mut state, Some(read(answer)));
                drop(state);
                return self.complete(desk, false);
            }
            (Errand::End, Err(Missed::No(_))) => helper.away = true,
            (Errand::Look, Err(Missed::No(refusal))) => {
                if refusal.field.as_deref() != Some("key") {
                    // The plugin there may not be used any more
                    helper.away = true;
                } else {
                    self.is_gone(&mut state);
                }
            }
            (Errand::Ask, Err(Missed::No(refusal))) => {
                if refusal.field.as_deref() == Some("key") {
                    self.is_gone(&mut state);
                } else {
                    let why = [Some(refusal.error), refusal.hint];
                    let why = why.into_iter().flatten().collect::<Vec<_>>().join(" ");
                    let words = format!(
                        "Your helper on {} could not take this: {why}",
                        helper.server
                    );
                    self.hand_over(&mut state, &words, "did not start");
                }
            }
            (_, Ok(answer)) => {
                let report = read(answer);
                helper.started = true;
                helper.cost = report.cost;
                let is_it = helper.job.as_ref().is_some_and(|j| j.name == report.job);
                if let Some(job) = helper.job.as_mut().filter(|_| is_it) {
                    job.sent = true;
                }
                let over = (is_it && !report.open).then(|| answer_in_words(&was.server, &report));
                helper.seen = Some(report.seen);
                if let Some(words) = over {
                    self.hand_over(&mut state, &words, "answered");
                }
            }
        }
        if state.agent.helper.as_ref() != Some(&was) {
            self.changed(&mut state);
        }
        drop(state);
        self.start(desk);
    }

    /// The job is over: this message goes to the agent. One that a person stopped stays so.
    fn hand_over(&self, state: &mut State, words: &str, what: &str) {
        let Some(helper) = &mut state.agent.helper else {
            return;
        };
        helper.job = None;
        let message = Queued {
            id: new_id('m'),
            text: words.into(),
            with: state.agent.with.clone(),
            answer: false,
            auto: false,
            same: true,
            by: helper.server.clone(),
        };
        let log = format!("Its helper on {} {what}", helper.server);
        state.agent.queue.push(message);
        self.log(&mut state.agent, Level::Info, &log);
    }

    /// Someone removed the helper on its own server. The next job starts a new one.
    fn is_gone(&self, state: &mut State) {
        let agent = &mut state.agent;
        let Some(helper) = &mut agent.helper else {
            return;
        };
        agent.helped += helper.cost;
        let had_job = helper.job.is_some();
        *helper = Helper {
            key: new_id('h'),
            started: false,
            cost: 0.0,
            seen: None,
            ..helper.clone()
        };
        let when = if had_job { " before it answered" } else { "" };
        let words = format!(
            "Your helper on {} was removed there{when}. If you ask again, a new one starts that \
             knows nothing yet.",
            helper.server
        );
        match had_job {
            true => self.hand_over(state, &words, "was removed there"),
            false => agent.tell(&words),
        }
    }

    /// The agent works alone again. What the helper said goes into its chat.
    fn let_go(&self, state: &mut State, report: Option<Report>) {
        let Some(helper) = state.agent.helper.take() else {
            return;
        };
        let agent = &mut state.agent;
        let server = &helper.server;
        let report = report.unwrap_or_default();
        agent.helped += helper.cost.max(report.cost);
        let mut news = format!("The person took your helper on {server} away. Work alone now.");
        // Its report may still be about what it did before
        let its = helper.job.as_ref().map(|job| job.name == report.job);
        if its == Some(true) && !report.text.trim().is_empty() {
            let words = format!("{}{}", report.text.trim(), changes(&report.seen));
            let mut last = message(From::Person, &words);
            (last.by, last.note) = (server.clone(), true);
            self.say(agent, &last);
            news = format!("{news} It had not finished. The last it said was:\n\n{words}");
        } else if its.is_some() {
            news = format!("{news} It did nothing yet of what you asked last.");
        }
        match agent.helper_news.strip_suffix(&hello(&helper)) {
            // It never heard of the helper
            Some(before) => agent.helper_news = before.trim_end().into(),
            None => agent.tell(&news),
        }
        self.log(agent, Level::Info, &format!("Works without {server} again"));
        settle(state);
        self.changed(state);
    }

    /// Whether another server can take a helper, and with what. Asks that server, so hold
    /// nothing meanwhile.
    pub fn plan_helper(&self, setup: &Setup, lead: &Choice) -> Done<Helper> {
        let server = setup.server.trim();
        if !self.courier.servers().iter().any(|s| s.name == server) {
            let words = match server {
                "" => "Say on which server.".into(),
                _ => format!("There is no server {server} that helpers can work on."),
            };
            return Err(no(words).field("server"));
        }
        let model = setup.model.as_ref().unwrap_or(&lead.model);
        let effort = setup.effort.as_ref().unwrap_or(&lead.effort);
        if !EFFORTS.contains(&effort.as_str()) {
            return Err(no("That effort is not known here.").field("effort"));
        }
        let ask = json!({ "get": "helper-fit", "folder": setup.folder, "model": model });
        let fit = self
            .courier
            .ask(server, ask)
            .map_err(|missed| match missed {
                Missed::Away => no(format!("{server} does not answer.")).hint("Try again later."),
                Missed::No(refusal) => refusal,
            })?;
        if let Some(problem) = fit["model_problem"]["error"].as_str() {
            let hint = fit["model_problem"]["hint"].as_str().unwrap_or_default();
            return Err(no(format!("On {server}: {problem}"))
                .field("model")
                .hint(hint));
        }
        if fit["full"] == true {
            return Err(no(format!("There are too many agents on {server}."))
                .hint("Remove one there first."));
        }
        let text = |name: &str| fit[name].as_str().unwrap_or_default().to_string();
        let has_git = !text("base").is_empty();
        if setup.own_copy == Some(true) && !has_git {
            return Err(no("This folder has no Git branch with a commit.").field("folder"));
        }
        Ok(Helper {
            key: new_id('h'),
            server: server.into(),
            folder: text("folder"),
            own_copy: setup.own_copy.unwrap_or(has_git),
            with: Choice {
                model: text("model"),
                effort: effort.clone(),
                thinking: true,
            },
            started: false,
            job: None,
            asked: 0,
            limit: 0.0,
            cost: 0.0,
            ending: false,
            away: false,
            seen: None,
        })
    }

    /// Gives an agent that is there a helper. It hears that with its next message.
    pub fn give_helper(&self, id: &str, helper: Helper) -> Done {
        let desk = self.desk(id)?;
        let mut state = desk.lock();
        let agent = &mut state.agent;
        if agent.attempt.is_some() {
            return Err(no("This is one of several tries.")
                .hint("Keep one first. That one can work on both servers."));
        }
        if let Some(lead) = &agent.leads {
            let words = format!("This is the helper of {} already.", lead.title);
            return Err(no(words).hint("It cannot have one itself."));
        }
        if let Some(helper) = &agent.helper {
            return Err(no(format!("It has a helper on {} already.", helper.server))
                .hint("Take that one away first."));
        }
        agent.tell(&hello(&helper));
        let words = format!("Can now ask a helper on {}", helper.server);
        agent.helper = Some(helper);
        self.log(agent, Level::Info, &words);
        self.changed(&mut state);
        Ok(())
    }

    /// Takes the helper away. If its server does not answer, the courier tells it later; asked
    /// again meanwhile, the helper is given up.
    pub fn end_helper(&self, id: &str) -> Done {
        let desk = self.desk(id)?;
        let mut state = desk.lock();
        let helper = state.agent.helper.as_mut();
        let helper = helper.ok_or_else(|| no("This agent has no helper."))?;
        let never_asked = !helper.started && helper.job.is_none();
        if never_asked || (helper.ending && helper.away) {
            self.courier.bid_farewell(helper);
            self.let_go(&mut state, None);
            drop(state);
            self.complete(&desk, false);
            return Ok(());
        }
        helper.ending = true;
        self.changed(&mut state);
        drop(state);
        self.courier.ring();
        Ok(())
    }

    /// The helper of an agent that was removed stops, and stays there as an agent of its own.
    pub fn dismiss(&self, agent: &Agent) {
        if let Some(helper) = &agent.helper {
            self.courier.bid_farewell(helper);
        }
    }

    /// The agent gives its helper something to do. The courier brings it there.
    pub fn ask_helper(&self, desk: &Desk, text: &str, step: &str) -> Result<String, String> {
        let mut state = desk.lock();
        let State { agent, live, .. } = &mut *state;
        let held = live.as_ref().map_or(0.0, |l| l.held);
        let left = agent.limit - agent.spent() - held;
        let helper = agent.helper.as_mut().filter(|h| !h.ending);
        let helper = helper.ok_or("You have no helper any more. Work alone")?;
        let server = helper.server.clone();
        if text.is_empty() {
            return Err("say in text what it should do".into());
        }
        if text.len() > LONGEST_MESSAGE {
            return Err("that is too long".into());
        }
        if helper.job.is_some() {
            return Err(format!(
                "Your helper on {server} still works on what you asked before. Its answer comes \
                 as a message, so go on with your own part or end your turn"
            ));
        }
        if helper.asked >= MOST_ASKED {
            return Err(format!(
                "You asked your helper {MOST_ASKED} times since the person's last message. Tell \
                 the person how far you are, and end your turn"
            ));
        }
        let is_free = helper.with.model.starts_with(local::PREFIX);
        if left < 0.01 && !is_free {
            return Err(
                "The spending limit leaves nothing for your helper. Tell the person".into(),
            );
        }
        let step = Some(step).filter(|s| !s.is_empty());
        if let Some(id) = step {
            let step = agent.steps.iter_mut().find(|s| s.id == id);
            step.ok_or_else(|| format!("there is no step {id}"))?.on = server.clone();
        }
        helper.job = Some(Job {
            name: new_id('j'),
            text: text.into(),
            step: step.map(String::from),
            sent: false,
        });
        helper.asked += 1;
        helper.limit = helper.cost + left.clamp(0.01, LIMIT);
        self.log(
            agent,
            Level::Info,
            &format!("Asked its helper on {server}: {text}"),
        );
        self.changed(&mut state);
        drop(state);
        self.courier.ring();
        Ok(format!(
            "Your helper on {server} gets it. The answer comes to you as a message. Go on with \
             your own part, or end your turn if you need the answer first."
        ))
    }

    /// What the next run of an agent may spend. With a helper, a part of what is left is kept
    /// for that one, so that both together stay within the limit.
    pub fn budget_beside_helper(&self, desk: &Desk) -> f64 {
        let mut state = desk.lock();
        let State { agent, live, .. } = &mut *state;
        let (held, without) = match &agent.helper {
            None => (0.0, 0),
            Some(helper) if helper.with.model.starts_with(local::PREFIX) => (0.0, 0),
            Some(helper) if helper.job.is_some() => ((helper.limit - helper.cost).max(0.0), 0),
            Some(helper) => (0.0, usize::from(!helper.ending)),
        };
        let left = part(agent.limit, agent.spent(), held, without);
        if let Some(live) = live {
            live.held = left.max(0.0);
        }
        left
    }
}

fn farewell(key: &str) -> Value {
    json!({ "do": "helper-end", "key": key })
}

/// The request for an errand. `helping.rs` answers it.
fn words(errand: &Errand, agent: &Agent, helper: &Helper) -> Value {
    match (errand, &helper.job) {
        (Errand::Ask, Some(job)) => json!({
            "do": "helper-ask",
            "key": helper.key,
            "known": helper.started,
            "job": job.name,
            "text": job.text,
            "title": agent.title,
            "folder": helper.folder,
            "own_copy": helper.own_copy,
            "rights": agent.rights(),
            "model": helper.with.model,
            "effort": helper.with.effort,
            "limit": helper.limit,
            "minutes": agent.minutes,
        }),
        (Errand::End, _) => farewell(&helper.key),
        _ => json!({ "get": "helper", "key": helper.key }),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    #[test]
    fn a_silent_server_is_asked_less_and_less_often() {
        let mut quiet = Quiet::default();
        let nas = || HashSet::from(["nas".to_string()]);
        let mut rounds = String::new();
        for _ in 0..40 {
            let skip = quiet.next();
            rounds.push(if skip.contains("nas") { '-' } else { 'x' });
            quiet.take(&nas() - &skip, &skip);
        }
        assert_eq!(rounds, "x-x--x----x--------x----------x---------");
        // One that answers is asked in every round again
        while !quiet.next().is_empty() {}
        quiet.take(HashSet::new(), &HashSet::new());
        assert!(quiet.next().is_empty() && quiet.0.is_empty());
    }

    #[test]
    fn without_a_dashboard_no_server_can_be_reached() {
        let link = plugin_kit::Link::default();
        assert!(matches!(
            Reach::ask(&link, "nas", json!({})),
            Err(Missed::Away)
        ));
        // A real no is kept, with its words
        let no = missed(Refusal::new("Too many."));
        assert!(matches!(no, Missed::No(refusal) if refusal.error == "Too many."));
    }

    #[test]
    fn the_courier_rests_until_someone_rings() {
        let courier = Courier::default();
        courier.ring();
        let began = Instant::now();
        assert!(courier.rest());
        assert!(began.elapsed() < HELPER_EVERY / 2);
        assert!(!courier.rest());
        assert!(began.elapsed() >= HELPER_EVERY);
    }
}

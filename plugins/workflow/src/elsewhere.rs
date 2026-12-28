//! Steps on a linked server. This program asks the Workflow plugin there to do one step, and asks
//! how it is until it is over. There it is a run of its own, with that one step, which waits for a
//! person if it changes that server. So the other server decides, and goes on if the link breaks.

use std::{sync::Arc, time::Duration};

use mainlib::now;
use plugin_kit::{Answer, Link, Server};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    cards::{KEEP_RECORD, RETRY_LIMIT, TIME_LIMIT},
    engine::{Engine, Refusal},
    run::{Far, Obstacle, Run, RunState, Start, StepState},
    workflow::{Card, Workflow},
};

/// How often a step there is looked at: at first, and later.
const LOOK: (Duration, Duration) = (Duration::from_millis(500), Duration::from_secs(3));
/// How often a server that is away is tried.
const AWAY: Duration = Duration::from_secs(2);
const MINUTE: u64 = if cfg!(test) { 100 } else { 60_000 };
/// A step that waits for a yes ends once nobody asked about it for this long.
const FORGOTTEN_MS: u64 = 60 * 60 * 1000;
/// Steps of other servers that may be going on here.
const MOST_GIVEN: usize = 40;
/// How often a server is told that a step is not wanted any more.
const TELLS: usize = 60;

/// The linked servers, or a stand-in for them.
pub trait Servers: Send + Sync {
    fn list(&self) -> Vec<Server>;
    /// Whether the list can be believed. Not while the dashboard starts again.
    fn is_known(&self) -> bool {
        true
    }
    fn ask(&self, server: &str, request: Value) -> Answer;
}

impl Servers for Link {
    fn list(&self) -> Vec<Server> {
        self.servers()
    }
    fn is_known(&self) -> bool {
        self.is_connected()
    }
    fn ask(&self, server: &str, request: Value) -> Answer {
        Link::ask(self, server, request)
    }
}

/// For a program that knows no other server.
pub struct Alone;

impl Servers for Alone {
    fn list(&self) -> Vec<Server> {
        Vec::new()
    }
    fn ask(&self, server: &str, _: Value) -> Answer {
        Err(plugin_kit::Refusal::new(format!("{server} is not linked.")))
    }
}

/// How a step is that another server gave this one.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Given {
    /// Nobody knows it here.
    Missing,
    Asks,
    Running,
    Done,
    Failed,
    Declined,
    Unknown,
    Stopped,
}

/// What this server says about it.
#[derive(Debug, Deserialize, PartialEq, Serialize)]
pub struct Report {
    pub is: Given,
    /// The two names that a person needs to answer it.
    #[serde(default)]
    pub file: String,
    #[serde(default)]
    pub run: i64,
    /// Its result, or why it failed.
    #[serde(default)]
    pub text: String,
}

impl Report {
    fn of(run: &Run) -> Self {
        let step = run.steps.values().next();
        let (is, text) = match step.map(|step| (step.state, step)) {
            None => (Given::Missing, ""),
            Some((StepState::AsksFirst | StepState::NeedsYou, _)) => (Given::Asks, ""),
            Some((StepState::Waiting | StepState::Running, _)) => (Given::Running, ""),
            Some((StepState::Done, step)) => (Given::Done, step.result.as_str()),
            Some((StepState::Failed, step)) => (Given::Failed, step.problem.as_str()),
            Some((StepState::Declined, _)) => (Given::Declined, ""),
            Some((StepState::Unknown, _)) => (Given::Unknown, ""),
            Some((StepState::Stopped | StepState::NotRun, _)) => (Given::Stopped, ""),
        };
        Self {
            is,
            file: run.file.clone(),
            run: run.id,
            text: text.into(),
        }
    }

    fn missing() -> Self {
        Self {
            is: Given::Missing,
            file: String::new(),
            run: 0,
            text: String::new(),
        }
    }
}

/// The name of a try, for the server that does it. The start makes it different from a run with the
/// same number in a database that was lost.
fn key(run: &Run, card: &str, attempt: u64) -> String {
    format!("{}-{}-{card}-{attempt}", run.started, run.id)
}

/// Where a step of another server is kept. No file of a person can have this name.
fn file_of(server: &str, key: &str) -> Result<String, Refusal> {
    let good = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    match (1..=120).contains(&key.len()) && key.chars().all(good) {
        true => Ok(format!("@{server}/{key}")),
        false => Err("this step has a name that cannot be used".into()),
    }
}

/// Only what the step itself needs. Trying again and the lines are up to whoever gives it.
fn alone(card: &Card) -> Card {
    let mut card = card.clone();
    card.server.clear();
    card.edited_by.clear();
    card.to.clear();
    card.at = None;
    card.controls
        .retain(|name| ![RETRY_LIMIT, KEEP_RECORD].contains(&name.as_str()));
    card.settings.remove("tries");
    card
}

fn not_from_here(server: &str) -> String {
    format!(
        "this changes {server}, whose key does not let you allow that from here. Make a new one there with --allow-once"
    )
}

/// What stands in the way of the steps on linked servers. One that is only away does not: the
/// step waits for it.
pub fn obstacles(workflow: &Workflow, servers: &[Server]) -> Vec<Obstacle> {
    let far = workflow.cards.iter().filter(|card| !card.server.is_empty());
    let problem = |card: &Card| {
        let name = &card.server;
        let Some(server) = servers.iter().find(|server| server.name == *name) else {
            return Some(format!(
                "{name} is not linked here, or does not let you use its workflows"
            ));
        };
        // Whether it may is not known while the server was never heard
        (server.up && !server.allow && card.needs_yes()).then(|| not_from_here(name))
    };
    far.filter_map(|card| {
        Some(Obstacle {
            card: card.id.clone(),
            problem: format!("{}: {}", card.title(), problem(card)?),
        })
    })
    .collect()
}

impl Engine {
    /// Has a linked server do a step, and follows it to its end.
    pub(crate) fn step_elsewhere(self: &Arc<Self>, run: &Run, start: &Start) {
        let (id, attempt) = (start.card.id.as_str(), start.attempt);
        let server = start.card.server.as_str();
        let key = key(run, id, attempt);
        // Only a command reads it, and it may be too long to send for nothing
        let input = match start.card.kind.as_str() {
            "command" => start.input.as_str(),
            _ => "",
        };
        let give = json!({
            "do": "step", "id": run.workflow.name, "key": key, "card": alone(&start.card),
            "input": input,
        });
        let look = json!({ "step": { "key": key } });
        let limit = start.card.limit(TIME_LIMIT).map(|m| m * MINUTE);
        let mut taken = false;
        let mut away_since = None;
        let mut wait = LOOK.0;
        // Ends when nobody here waits for this try any more
        while self.is_open(run.id, id, attempt) {
            let request = if taken { &look } else { &give };
            let report = match self.servers.ask(server, request.clone()) {
                Ok(answer) => serde_json::from_value::<Report>(answer)
                    .map_err(|_| format!("{server} answered something odd")),
                Err(refusal) if refusal.code.is_some() => {
                    // It may be doing the step, so the same one is asked for again
                    let since = *away_since.get_or_insert_with(now);
                    self.is_away(run.id, id, attempt, Some(since));
                    if limit.is_some_and(|limit| now() > since + limit) {
                        let is = match start.card.needs_yes() {
                            true => Given::Unknown,
                            false => Given::Failed,
                        };
                        // When it is back, it must not go on with what is asked about here
                        self.end_elsewhere(run, id, attempt, server);
                        let why = format!("{server} did not answer within the time limit");
                        return self.over(run.id, id, attempt, is, why);
                    }
                    std::thread::sleep(AWAY);
                    continue;
                }
                Err(refusal) => {
                    let words = [Some(refusal.error), refusal.hint];
                    Err(words.into_iter().flatten().collect::<Vec<_>>().join(" "))
                }
            };
            if away_since.take().is_some() {
                self.is_away(run.id, id, attempt, None);
            }
            let report = match report {
                Ok(report) => report,
                // What it already began may have worked, so only a person can say
                Err(why) => {
                    let is = match taken && start.card.needs_yes() {
                        true => Given::Unknown,
                        false => Given::Failed,
                    };
                    return self.over(run.id, id, attempt, is, why);
                }
            };
            taken = true;
            let far = Far {
                server: server.into(),
                file: report.file,
                run: report.run,
            };
            // It was away when the run began, and its key does not let anyone here say yes
            let may = |one: &Server| one.name != server || !one.up || one.allow;
            if report.is == Given::Asks && !self.servers.list().iter().all(may) {
                self.end_elsewhere(run, id, attempt, server);
                return self.over(run.id, id, attempt, Given::Failed, not_from_here(server));
            }
            match report.is {
                Given::Asks | Given::Running => {
                    let asks = report.is == Given::Asks;
                    self.is_elsewhere(run.id, id, attempt, far, asks);
                    // Someone looks at a question, so its answer should show at once
                    let longest = if asks { 2 * LOOK.0 } else { LOOK.1 };
                    std::thread::sleep(wait.min(longest));
                    wait = (wait * 2).min(LOOK.1);
                }
                // It is known there no more, so nobody can tell what it did
                Given::Missing => {
                    return self.over(run.id, id, attempt, Given::Unknown, String::new());
                }
                over => {
                    self.is_elsewhere(run.id, id, attempt, far, false);
                    if over == Given::Unknown {
                        // From now on the question is asked here
                        self.end_elsewhere(run, id, attempt, server);
                    }
                    return self.over(run.id, id, attempt, over, report.text);
                }
            }
        }
    }

    /// Tells a linked server that a step is not wanted any more, also if it is away for a while.
    pub(crate) fn end_elsewhere(self: &Arc<Self>, run: &Run, card: &str, attempt: u64, to: &str) {
        let (servers, to) = (self.servers.clone(), to.to_string());
        let key = key(run, card, attempt);
        let request = json!({ "do": "step_stop", "id": run.workflow.name, "key": key });
        std::thread::spawn(move || {
            for _ in 0..TELLS {
                match servers.ask(&to, request.clone()) {
                    Err(refusal) if refusal.code.is_some() => std::thread::sleep(5 * AWAY),
                    _ => return,
                }
            }
        });
    }

    /// Starts a step for another server, or finds the one that it started with this key.
    pub fn take_step(
        self: &Arc<Self>,
        server: &str,
        key: &str,
        name: &str,
        card: Card,
        input: String,
    ) -> Result<Report, Refusal> {
        let file = file_of(server, key)?;
        let workflow = Workflow {
            name: name.into(),
            description: String::new(),
            cards: vec![card],
        };
        self.give(
            &file,
            workflow,
            &format!("{server}, by itself"),
            input,
            MOST_GIVEN,
        )?;
        self.given(server, key)
    }

    /// How a step is that this server started.
    pub fn given(&self, server: &str, key: &str) -> Result<Report, Refusal> {
        let file = file_of(server, key)?;
        self.heard(&file);
        let run = self.given_run(&file)?;
        Ok(run.map_or_else(Report::missing, |run| Report::of(&run)))
    }

    /// Ends a step for the server that started it.
    pub fn end_given(self: &Arc<Self>, server: &str, key: &str) -> Result<Report, Refusal> {
        let file = file_of(server, key)?;
        if let Some(run) = self.given_run(&file)?
            && !run.state.is_over()
        {
            self.stop(run.id, server)?;
        }
        self.given(server, key)
    }
}

/// Whether a step of another server still waits for a yes, although that server is long gone.
pub(crate) fn is_forgotten(run: &Run, heard: u64, now: u64) -> bool {
    run.given.is_some() && run.state == RunState::NeedsYou && now > heard + FORGOTTEN_MS
}

#[cfg(test)]
mod tests {
    use std::{
        path::PathBuf,
        sync::{
            Mutex,
            atomic::{AtomicBool, Ordering},
        },
    };

    use plugin_kit::{By, Caller, Events, Kind, Program, Via};

    use super::*;
    use crate::{
        cards::CardType,
        files::Files,
        requests::Plugin,
        run::Answer as Says,
        steps::{Call, Health, Outcome, Steps},
        store::Store,
        testing::temp_dir,
        workflow::parse,
    };

    /// What a server does with its steps: it writes them down, and waits while `held`.
    #[derive(Default)]
    struct Hands {
        done: Mutex<Vec<String>>,
        stopped: Mutex<Vec<String>>,
        held: AtomicBool,
        without_docker: bool,
    }

    impl Steps for Hands {
        fn missing(&self, card: &CardType) -> Option<String> {
            let not = self.without_docker && card.name == "update";
            not.then(|| "it needs Docker".into())
        }
        fn run(&self, call: &Call) -> Outcome {
            let what = format!("{} {}", call.card.kind, call.card.runs_on);
            self.done.lock().unwrap().push(what.clone());
            while self.held.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(2));
            }
            match call.card.kind.as_str() {
                "check" => Outcome::Failed("no answer".into()),
                _ => Outcome::Done(format!("{what} after [{}]", call.input)),
            }
        }
        fn stop(&self, key: &str) {
            self.stopped.lock().unwrap().push(key.into());
            self.held.store(false, Ordering::SeqCst);
        }
        fn health(&self, _: &str) -> Option<Health> {
            None
        }
    }

    /// The way from main to nas, without the two dashboards between them.
    struct Wire {
        nas: Mutex<Arc<Plugin>>,
        away: AtomicBool,
        /// nas does what it is asked, and its answer gets lost.
        deaf: AtomicBool,
        allow: bool,
        /// The dashboard of main has not said yet which servers there are.
        starts: AtomicBool,
        /// nas refuses everything with these words.
        refuses: Mutex<Option<&'static str>>,
        asked: Mutex<Vec<Value>>,
    }

    impl Servers for Wire {
        fn list(&self) -> Vec<Server> {
            if self.starts.load(Ordering::SeqCst) {
                return Vec::new();
            }
            vec![Server {
                name: "nas".into(),
                up: !self.away.load(Ordering::SeqCst),
                allow: self.allow,
            }]
        }
        fn is_known(&self) -> bool {
            !self.starts.load(Ordering::SeqCst)
        }
        fn ask(&self, server: &str, request: Value) -> Answer {
            assert_eq!(server, "nas");
            let offline = Err(plugin_kit::Refusal::new("Away.").code("server_offline"));
            if self.away.load(Ordering::SeqCst) {
                return offline;
            }
            if let Some(words) = *self.refuses.lock().unwrap() {
                return Err(plugin_kit::Refusal::new(words));
            }
            self.asked.lock().unwrap().push(request.clone());
            let nas = self.nas.lock().unwrap().clone();
            let answer = nas.answer(&from("main", Kind::Plugin), request);
            if self.deaf.load(Ordering::SeqCst) {
                return offline;
            }
            answer
        }
    }

    fn from(server: &str, kind: Kind) -> Caller {
        Caller {
            user: "alex".into(),
            by: By {
                kind,
                name: "x".into(),
            },
            via: Some(Via {
                server: server.into(),
                allow: kind == Kind::Person,
            }),
        }
    }

    fn plugin(home: &std::path::Path, hands: &Arc<Hands>, servers: Arc<dyn Servers>) -> Plugin {
        let events = Arc::new(Events::default());
        let store = Store::open(&home.join("a.db")).unwrap();
        let engine = Engine::linked(store, hands.clone(), servers, Box::new(|_, _| {})).unwrap();
        Plugin::new(Files::new(home), engine, events)
    }

    struct Two {
        main: Plugin,
        wire: Arc<Wire>,
        /// What each of them did.
        here: Arc<Hands>,
        there: Arc<Hands>,
        homes: [PathBuf; 2],
    }

    fn two() -> Two {
        with(true, Hands::default())
    }

    fn with(allow: bool, there: Hands) -> Two {
        let homes = [temp_dir(), temp_dir()];
        let (here, there) = (Arc::<Hands>::default(), Arc::new(there));
        let wire = Arc::new(Wire {
            nas: Mutex::new(Arc::new(plugin(&homes[1], &there, Arc::new(Alone)))),
            away: AtomicBool::new(false),
            deaf: AtomicBool::new(false),
            allow,
            starts: AtomicBool::new(false),
            refuses: Mutex::default(),
            asked: Mutex::default(),
        });
        let main = plugin(&homes[0], &here, wire.clone());
        Two {
            main,
            wire,
            here,
            there,
            homes,
        }
    }

    fn until(what: &str, test: impl Fn() -> bool) {
        for _ in 0..4000 {
            if test() {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("waited too long for {what}");
    }

    const LOOKS: &str = "{id: a, type: logs, server: nas, runs_on: web}";
    const CHANGES: &str = "{id: a, type: restart, server: nas, runs_on: web, to: b}";
    const THEN: &str = "{id: b, type: logs, runs_on: db}";

    impl Two {
        fn start(&self, cards: &[&str]) -> i64 {
            let text = format!("name: Nightly\ncards: [{}]", cards.join(", "));
            let made = parse(&text).unwrap();
            self.main.engine.start("w", made, "alex").unwrap()
        }
        fn run(&self, run: i64) -> Run {
            self.main.engine.run(run).unwrap().unwrap()
        }
        fn state(&self, run: i64, card: &str) -> StepState {
            self.run(run).steps[card].state
        }
        fn wait(&self, run: i64, state: RunState) -> Run {
            until(&format!("{state:?}"), || self.run(run).state == state);
            self.run(run)
        }
        /// What the page of main sends to nas for the person.
        fn answers(&self, run: i64, answer: &str) -> Answer {
            let far = self.run(run).steps["a"].far.clone().unwrap();
            assert_eq!(far.server, "nas");
            let request = json!({ "do": "answer", "id": far.file, "run": far.run, "card": "a",
                "answer": answer });
            let nas = self.wire.nas.lock().unwrap().clone();
            nas.answer(&from("main", Kind::Person), request)
        }
        fn asked(&self) -> i64 {
            let run = self.start(&[CHANGES, THEN]);
            self.wait(run, RunState::NeedsYou);
            assert_eq!(self.state(run, "a"), StepState::AsksFirst);
            run
        }
        fn nas(&self) -> Arc<Plugin> {
            self.wire.nas.lock().unwrap().clone()
        }
        fn log(&self, run: i64) -> String {
            let log = self.run(run).log.into_iter().map(|line| line.text);
            log.collect::<Vec<_>>().join("\n")
        }
    }

    #[test]
    fn a_step_that_only_looks_runs_there_at_once() {
        let two = two();
        let cards = ["{id: f, type: logs, runs_on: db, to: a}", LOOKS];
        let run = two.start(&cards);
        let run = two.wait(run, RunState::Done);
        assert_eq!(run.steps["a"].result, "logs web after []");
        assert_eq!(*two.here.done.lock().unwrap(), ["logs db"]);
        assert_eq!(*two.there.done.lock().unwrap(), ["logs web"]);
        assert!(two.log(run.id).contains("started on nas/web"));
        // On nas it is not a workflow of the person, so nothing there shows it as one
        assert!(two.nas().engine.going().is_empty());
    }

    #[test]
    fn a_step_that_changes_nas_waits_for_a_person_there() {
        let two = two();
        let run = two.asked();
        assert!(two.there.done.lock().unwrap().is_empty());
        assert!(two.nas().engine.going().is_empty(), "main shows it");
        let here = two.main.engine.answer(run, "a", Says::Allow, "alex");
        assert!(here.unwrap_err().contains("on nas"), "only nas can take it");
        two.answers(run, "allow").unwrap();
        let done = two.wait(run, RunState::Done);
        assert_eq!(
            done.steps["b"].result,
            "logs db after [restart web after []]"
        );
        let log = two.log(run);
        assert!(log.contains("may this run on nas?"), "{log}");
        assert!(log.contains("allowed once on nas"), "{log}");
        // Each time anew
        assert_eq!(*two.there.done.lock().unwrap(), ["restart web"]);
        let again = two.asked();
        two.answers(again, "decline").unwrap();
        let ended = two.wait(again, RunState::Stopped);
        assert_eq!(ended.steps["a"].state, StepState::Declined);
        assert_eq!(ended.steps["b"].state, StepState::NotRun);
        assert_eq!(two.there.done.lock().unwrap().len(), 1);
    }

    #[test]
    fn a_program_gets_nothing_else_from_nas() {
        let two = two();
        let run = two.asked();
        let far = two.run(run).steps["a"].far.clone().unwrap();
        let nas = two.nas();
        let step = |card: Value| json!({ "do": "step", "id": "x", "key": "k", "card": card });
        for request in [
            json!({ "do": "answer", "id": far.file, "run": far.run, "card": "a", "answer": "allow" }),
            json!({ "do": "command", "id": "run", "text": "run Nightly" }),
            json!({ "do": "create", "text": "name: A" }),
            json!({ "list": {} }),
            json!({ "status": { "run": far.run } }),
            json!({ "tile": "state", "settings": {} }),
            step(json!({ "type": "approve", "name": "A" })),
            step(json!({ "type": "code", "name": "A" })),
            step(json!({ "type": "logs", "runs_on": "web", "server": "tower" })),
        ] {
            let refusal = nas.answer(&from("main", Kind::Plugin), request.clone());
            let words = refusal.expect_err(&request.to_string()).error;
            assert!(words.contains("a single step"), "{request}: {words}");
        }
        // A person cannot send what only a program may, and one server not see what is of another
        let read = json!({ "step": { "key": far.file.split_once('/').unwrap().1 } });
        assert!(
            nas.answer(&from("main", Kind::Person), read.clone())
                .is_err()
        );
        let mine = nas
            .answer(&from("main", Kind::Plugin), read.clone())
            .unwrap();
        assert_eq!(mine["is"], "asks");
        let other = nas.answer(&from("other", Kind::Plugin), read).unwrap();
        assert_eq!(other["is"], "missing");
        for key in ["", "../x", "a b"] {
            let read = json!({ "step": { "key": key } });
            assert!(
                nas.answer(&from("main", Kind::Plugin), read).is_err(),
                "{key}"
            );
        }
    }

    #[test]
    fn a_lost_answer_does_not_repeat_a_step() {
        let two = two();
        two.wire.deaf.store(true, Ordering::SeqCst);
        let run = two.start(&[LOOKS]);
        until("two tries", || two.wire.asked.lock().unwrap().len() > 1);
        let away = two.main.engine.away(&two.run(run));
        assert!(away.contains_key("a"), "the page says that nas is away");
        two.wire.deaf.store(false, Ordering::SeqCst);
        two.wait(run, RunState::Done);
        assert_eq!(two.there.done.lock().unwrap().len(), 1);
        assert!(two.main.engine.away(&two.run(run)).is_empty());
    }

    #[test]
    fn a_step_waits_for_a_server_that_is_away_and_gives_up_in_time() {
        let two = two();
        two.wire.away.store(true, Ordering::SeqCst);
        let run = two.start(&[LOOKS]);
        until("nas to be missed", || {
            !two.main.engine.away(&two.run(run)).is_empty()
        });
        assert_eq!(two.run(run).state, RunState::Running);
        two.wire.away.store(false, Ordering::SeqCst);
        two.wait(run, RunState::Done);

        two.wire.away.store(true, Ordering::SeqCst);
        let run = two.start(&[LOOKS]);
        two.main.engine.stop(run, "alex").unwrap();
        assert_eq!(two.run(run).state, RunState::Stopped);
    }

    #[test]
    fn a_failure_there_is_one_here_and_is_tried_again_here() {
        let two = two();
        let check = "{id: a, type: check, server: nas, controls: [Retry limit, Time limit], \
                     settings: {address: 'http://x', tries: 2, minutes: 5}}";
        let run = two.start(&[check]);
        let run = two.wait(run, RunState::Failed);
        assert_eq!(run.steps["a"].problem, "no answer");
        assert_eq!(
            two.there.done.lock().unwrap().len(),
            2,
            "two tries, no more"
        );

        // What nas does not have, only nas can say
        let two = with(
            true,
            Hands {
                without_docker: true,
                ..Hands::default()
            },
        );
        let run = two.start(&["{id: a, type: update, server: nas, runs_on: web}"]);
        let run = two.wait(run, RunState::Failed);
        assert!(run.steps["a"].problem.contains("it needs Docker"));
    }

    #[test]
    fn stopping_here_ends_the_step_there() {
        let two = two();
        two.there.held.store(true, Ordering::SeqCst);
        let run = two.start(&[LOOKS]);
        until("the step", || !two.there.done.lock().unwrap().is_empty());
        until("its place", || two.run(run).steps["a"].far.is_some());
        two.main.engine.stop(run, "alex").unwrap();
        until("the end there", || {
            !two.there.stopped.lock().unwrap().is_empty()
        });
        assert_eq!(two.state(run, "a"), StepState::Stopped);
        // One that waits for a yes can be stopped too, and then nobody can allow it any more
        let run = two.asked();
        two.main.engine.stop(run, "alex").unwrap();
        let far = two.run(run).steps["a"].far.clone().unwrap();
        until("the end there", || {
            let given = two.nas().engine.given_run(&far.file);
            given.unwrap().unwrap().state == RunState::Stopped
        });
        assert!(two.answers(run, "allow").is_err());
        assert_eq!(two.there.done.lock().unwrap().len(), 1);
        // And main no longer asks how it is
        two.wire.asked.lock().unwrap().clear();
        std::thread::sleep(4 * LOOK.0);
        assert_eq!(*two.wire.asked.lock().unwrap(), Vec::<Value>::new());
    }

    #[test]
    fn a_restart_of_either_loses_nothing() {
        let mut two = two();
        let run = two.asked();
        two.main = plugin(&two.homes[0], &two.here, two.wire.clone());
        assert_eq!(two.state(run, "a"), StepState::AsksFirst);
        let nas = plugin(&two.homes[1], &two.there, Arc::new(Alone));
        *two.wire.nas.lock().unwrap() = Arc::new(nas);
        two.answers(run, "allow").unwrap();
        two.wait(run, RunState::Done);
        assert_eq!(*two.there.done.lock().unwrap(), ["restart web"]);

        // nas ended in the middle of the change, so a person has to say how it went
        two.there.held.store(true, Ordering::SeqCst);
        let run = two.asked();
        two.answers(run, "allow").unwrap();
        until("the step", || two.there.done.lock().unwrap().len() == 2);
        let nas = plugin(&two.homes[1], &Arc::default(), Arc::new(Alone));
        *two.wire.nas.lock().unwrap() = Arc::new(nas);
        until("the question", || two.state(run, "a") == StepState::Unknown);
        until("the end of the question there", || {
            let asked = two.wire.asked.lock().unwrap();
            asked.iter().any(|request| request["do"] == "step_stop")
        });
        two.there.held.store(false, Ordering::SeqCst);
        let engine = &two.main.engine;
        engine.answer(run, "a", Says::ItWorked, "alex").unwrap();
        two.wait(run, RunState::Done);
    }

    #[test]
    fn what_can_never_be_allowed_does_not_start() {
        let two = with(false, Hands::default());
        let found = |cards: &str| {
            let made = parse(&format!("name: A\ncards: [{cards}]")).unwrap();
            let found = two.main.engine.obstacles(&made);
            found.into_iter().map(|one| one.problem).collect::<String>()
        };
        assert!(found("{type: restart, server: nas, runs_on: web}").contains("--allow-once"));
        assert_eq!(found("{type: logs, server: nas, runs_on: web}"), "");
        assert!(found("{type: logs, server: tower, runs_on: web}").contains("not linked"));
        assert_eq!(found("{type: restart, runs_on: web}"), "");
    }

    #[test]
    fn what_can_never_be_allowed_ends_once_nas_is_back() {
        let two = with(false, Hands::default());
        two.wire.away.store(true, Ordering::SeqCst);
        let run = two.start(&[CHANGES, THEN]);
        two.wire.away.store(false, Ordering::SeqCst);
        let run = two.wait(run, RunState::Failed);
        assert!(run.steps["a"].problem.contains("--allow-once"));
        let far = run.steps["a"].far.as_ref();
        assert!(far.is_none(), "nobody was asked");
        assert!(two.there.done.lock().unwrap().is_empty());
    }

    #[test]
    fn a_refusal_in_the_middle_of_a_change_asks_a_person() {
        let two = two();
        two.there.held.store(true, Ordering::SeqCst);
        let run = two.asked();
        two.answers(run, "allow").unwrap();
        until("the step", || !two.there.done.lock().unwrap().is_empty());
        *two.wire.refuses.lock().unwrap() = Some("nas is not linked.");
        until("the question", || two.state(run, "a") == StepState::Unknown);
        two.there.held.store(false, Ordering::SeqCst);
        let engine = &two.main.engine;
        engine.answer(run, "a", Says::Decline, "alex").unwrap();
        // Nothing was begun yet, so it just failed
        let run = two.start(&[CHANGES, THEN]);
        let run = two.wait(run, RunState::Failed);
        assert_eq!(run.steps["a"].problem, "nas is not linked.");
    }

    #[test]
    fn a_step_that_took_too_long_away_is_called_off_when_nas_is_back() {
        let two = two();
        two.there.held.store(true, Ordering::SeqCst);
        let limited = "{id: a, type: command, server: nas, controls: [Time limit], \
                       settings: {command: 'true', minutes: 1}}";
        let run = two.start(&[limited]);
        two.wait(run, RunState::NeedsYou);
        two.wire.away.store(true, Ordering::SeqCst);
        until("nas to be missed", || {
            !two.main.engine.away(&two.run(run)).is_empty()
        });
        std::thread::sleep(Duration::from_millis(20));
        assert_ne!(two.state(run, "a"), StepState::Unknown, "not yet");
        until("the question", || two.state(run, "a") == StepState::Unknown);
        two.wire.away.store(false, Ordering::SeqCst);
        until("the end there", || {
            let asked = two.wire.asked.lock().unwrap();
            asked.iter().any(|request| request["do"] == "step_stop")
        });
        // One that only looks did no harm, so nobody is asked
        two.wire.away.store(true, Ordering::SeqCst);
        let engine = &two.main.engine;
        engine.answer(run, "a", Says::Decline, "alex").unwrap();
        let looks = "{id: a, type: logs, server: nas, runs_on: web, controls: [Time limit], \
                     settings: {minutes: 1}}";
        let run = two.start(&[looks]);
        let run = two.wait(run, RunState::Failed);
        assert!(run.steps["a"].problem.contains("within the time limit"));
    }

    #[test]
    fn only_a_command_gets_what_came_before() {
        let first = "{id: f, type: logs, runs_on: db, to: a}";
        let command = "{id: a, type: command, server: nas, settings: {command: cat}}";
        for (step, input) in [(LOOKS, ""), (command, "logs db after []")] {
            // Each with servers of its own, or the end of the first would be among the second
            let two = two();
            two.start(&[first, step]);
            until("the step", || !two.wire.asked.lock().unwrap().is_empty());
            assert_eq!(two.wire.asked.lock().unwrap()[0]["input"], input);
        }
    }

    #[test]
    fn a_link_without_a_dashboard_knows_nothing_yet() {
        let link = Link::default();
        let servers: &dyn Servers = &link;
        assert!(!servers.is_known() && Alone.is_known());
        assert!(servers.list().is_empty());
        let code = servers.ask("nas", json!({})).unwrap_err().code;
        assert_eq!(code.as_deref(), Some("server_offline"));
    }

    #[test]
    fn a_schedule_waits_until_the_dashboard_knows_the_servers() {
        let two = two();
        let text = "name: A\ncards: [{type: alert, settings: {service: x, when: stops}, to: a}, \
                    {id: a, type: logs, server: nas, runs_on: web}]";
        let one = |file: &str| crate::store::TurnedOn {
            file: file.into(),
            version: "1".into(),
            workflow: parse(text).unwrap(),
            last: String::new(),
        };
        two.wire.starts.store(true, Ordering::SeqCst);
        two.main.engine.start_alone(one("w"), "an alert");
        std::thread::sleep(Duration::from_millis(300));
        assert!(two.main.engine.going().is_empty());
        two.wire.starts.store(false, Ordering::SeqCst);
        until("the step", || !two.there.done.lock().unwrap().is_empty());
    }

    #[test]
    fn a_question_that_nobody_asks_about_ends() {
        let two = two();
        let run = two.asked();
        let far = two.run(run).steps["a"].far.clone().unwrap();
        let given = two.nas().engine.given_run(&far.file).unwrap().unwrap();
        assert!(!is_forgotten(&given, 1000, 1000 + FORGOTTEN_MS));
        assert!(is_forgotten(&given, 1000, 1001 + FORGOTTEN_MS));
        assert!(
            !is_forgotten(&two.run(run), 0, u64::MAX),
            "not one of its own"
        );
        two.nas().engine.tick().unwrap();
        assert_eq!(two.state(run, "a"), StepState::AsksFirst);

        // main is gone, and an hour goes by
        two.wire.away.store(true, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(50));
        let nas = &two.nas().engine;
        nas.heard.lock().unwrap().insert(far.file.clone(), 0);
        nas.tick().unwrap();
        let given = nas.given_run(&far.file).unwrap().unwrap();
        assert_eq!(given.state, RunState::Stopped);
    }
}

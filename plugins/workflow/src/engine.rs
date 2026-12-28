//! Runs workflows: starts steps, keeps every change in the database before the next step
//! starts, and starts the workflows whose schedule or alert is on.

use std::{
    collections::{BTreeMap, HashMap},
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use mainlib::now;
use serde_json::{Value, json};

use crate::{
    cards::DAYS,
    elsewhere::{self, Alone, Given, Servers},
    run::{Answer, Far, Obstacle, Run, RunState, Start, obstacles},
    steps::{Call, Health, Outcome, Steps},
    store::{Brief, LocalTime, Store, TurnedOn},
    workflow::{Card, Workflow},
};

/// Tells the page that something happened: a type and its data.
pub type Tell = Box<dyn Fn(&str, Value) + Send + Sync>;

/// How long a start by itself waits for the dashboard to say which servers are linked. It tries
/// a program again after 30 seconds at most.
const UNTIL_KNOWN: Duration = Duration::from_secs(60);

pub struct Engine {
    store: Store,
    steps: Arc<dyn Steps>,
    pub(crate) servers: Arc<dyn Servers>,
    /// Runs that are not over, by number.
    live: Mutex<BTreeMap<i64, Run>>,
    /// How each container or service was when an alert last looked.
    seen: Mutex<HashMap<String, Health>>,
    /// When another server last asked about a step that it gave this one.
    pub(crate) heard: Mutex<HashMap<String, u64>>,
    /// Since when a linked server is away that a step here waits for, by the key of the step.
    away: Mutex<HashMap<String, u64>>,
    tell: Tell,
}

/// Why something was not done.
#[derive(Debug, PartialEq)]
pub enum Refusal {
    Words(String),
    /// The workflow cannot run like this.
    Obstacles(Vec<Obstacle>),
}

impl From<String> for Refusal {
    fn from(text: String) -> Self {
        Self::Words(text)
    }
}

impl From<&str> for Refusal {
    fn from(text: &str) -> Self {
        Self::Words(text.into())
    }
}

type Live<'a> = MutexGuard<'a, BTreeMap<i64, Run>>;

fn key(run: i64, card: &str, attempt: u64) -> String {
    format!("{run}-{card}-{attempt}")
}

impl Engine {
    /// An engine that knows no other server, see `linked`.
    pub fn new(store: Store, steps: Arc<dyn Steps>, tell: Tell) -> Result<Arc<Self>, String> {
        Self::linked(store, steps, Arc::new(Alone), tell)
    }

    /// Carries on with every run that was not over when the program ended.
    pub fn linked(
        store: Store,
        steps: Arc<dyn Steps>,
        servers: Arc<dyn Servers>,
        tell: Tell,
    ) -> Result<Arc<Self>, String> {
        let unfinished = store.unfinished()?;
        let engine = Arc::new(Self {
            store,
            steps,
            servers,
            live: Mutex::default(),
            seen: Mutex::default(),
            heard: Mutex::default(),
            away: Mutex::default(),
            tell,
        });
        let mut live = engine.live();
        for mut run in unfinished {
            let id = run.id;
            let starts = match run.state {
                RunState::Queued => Vec::new(),
                _ => run.wake(now()),
            };
            let queued = run.state == RunState::Queued;
            live.insert(id, run);
            engine.start_all(id, starts);
            if !queued {
                engine.go_on(&mut live, id);
            }
        }
        // One may have been waiting for a run that ended just before the program did
        let queued = live.values().filter(|run| run.state == RunState::Queued);
        let files: Vec<_> = queued.map(|run| run.file.clone()).collect();
        for file in files {
            engine.start_next(&mut live, &file);
        }
        drop(live);
        Ok(engine)
    }

    fn live(&self) -> Live<'_> {
        self.live
            .lock()
            .unwrap_or_else(|broken| broken.into_inner())
    }

    pub fn missing(&self) -> impl Fn(&crate::cards::CardType) -> Option<String> {
        |card| self.steps.missing(card)
    }

    pub fn obstacles(&self, workflow: &Workflow) -> Vec<Obstacle> {
        let mut found = obstacles(workflow, &self.missing());
        found.extend(elsewhere::obstacles(workflow, &self.servers.list()));
        found
    }

    /// Starts a run, or lets it wait if the same workflow is running. Only one can wait.
    pub fn start(
        self: &Arc<Self>,
        file: &str,
        workflow: Workflow,
        by: &str,
    ) -> Result<i64, Refusal> {
        self.begin(file, workflow, by, false)
    }

    /// The same for someone on another server: each step that changes this one asks first.
    pub fn start_asking(
        self: &Arc<Self>,
        file: &str,
        workflow: Workflow,
        by: &str,
    ) -> Result<i64, Refusal> {
        self.begin(file, workflow, by, true)
    }

    fn begin(
        self: &Arc<Self>,
        file: &str,
        workflow: Workflow,
        by: &str,
        asks: bool,
    ) -> Result<i64, Refusal> {
        if !workflow.cards.iter().any(Card::is_step) {
            return Err("there is nothing to run yet; add a step first".into());
        }
        let found = self.obstacles(&workflow);
        if !found.is_empty() {
            return Err(Refusal::Obstacles(found));
        }
        let mut live = self.live();
        let same = || live.values().filter(|run| run.file == file);
        if same().any(|run| run.state == RunState::Queued) {
            return Err("it is running, and another run is already waiting".into());
        }
        let busy = same().next().is_some();
        let id = self.store.new_run(file, now())?;
        let mut run = Run::new(id, file, workflow, by, now());
        run.asks = asks;
        self.store.save(&run)?;
        live.insert(id, run);
        if busy {
            self.told(&live[&id]);
        } else {
            self.go_on(&mut live, id);
        }
        Ok(id)
    }

    /// Moves a run on after a change, saves it, and starts what can start.
    fn go_on(self: &Arc<Self>, live: &mut Live, id: i64) {
        let Some(run) = live.get_mut(&id) else {
            return;
        };
        let asked = run.waits_for().map(|card| card.id.clone());
        let mut starts = run.go_on(now());
        if let Err(problem) = self.store.save(run) {
            // A step that cannot be written down first does not start
            for start in starts.drain(..) {
                run.finish(&start.card.id, start.attempt, Err(problem.clone()), now());
            }
            run.go_on(now());
        }
        self.told(run);
        if let Some(card) = run
            .waits_for()
            // Who gave this step asks the person
            .filter(|card| run.given.is_none() && asked.as_ref() != Some(&card.id))
        {
            self.asks_for(run, card);
        }
        for card in run
            .workflow
            .cards
            .iter()
            .filter(|card| card.kind == "notify")
        {
            let step = &run.steps[&card.id];
            // It is done at once, in the same moment as it starts
            if step.ended.is_some() && !run.told.contains(&card.id) {
                run.told.push(card.id.clone());
                let first = step.result.lines().find(|line| !line.trim().is_empty());
                let text = format!("{}: {}", card.title(), first.unwrap_or(&card.description));
                (self.tell)("notify", json!({ "level": "info", "text": text }));
            }
        }
        self.start_all(id, starts);
        if run.state.is_over() {
            let file = run.file.clone();
            // It stays here if it could not be saved, so that nothing is lost
            if self.store.save(run).is_ok() {
                live.remove(&id);
            }
            self.start_next(live, &file);
        }
    }

    fn asks_for(&self, run: &Run, card: &Card) {
        let text = format!("{} needs you: {}", run.workflow.name, card.title());
        (self.tell)(
            "notify",
            json!({ "file": run.file, "level": "warning", "text": text }),
        );
    }

    fn told(&self, run: &Run) {
        (self.tell)(
            "run",
            json!({ "id": run.id, "file": run.file, "state": run.state }),
        );
    }

    /// Lets the waiting run of a workflow start, if no other one is going.
    fn start_next(self: &Arc<Self>, live: &mut Live, file: &str) {
        let same = || {
            live.values()
                .filter(|run| run.file == file && !run.state.is_over())
        };
        if same().any(|run| run.state != RunState::Queued) {
            return;
        }
        if let Some(id) = same().map(|run| run.id).next() {
            self.go_on(live, id);
        }
    }

    fn start_all(self: &Arc<Self>, run: i64, starts: Vec<Start>) {
        for start in starts {
            let engine = self.clone();
            // Each on its own thread, so one that hangs holds up nothing else
            std::thread::spawn(move || engine.step(run, start));
        }
    }

    fn step(self: &Arc<Self>, run: i64, start: Start) {
        if !start.card.server.is_empty() {
            let known = self.live().get(&run).cloned();
            if let Some(run) = known {
                self.step_elsewhere(&run, &start);
            }
            return;
        }
        let id = start.card.id.clone();
        let call = Call {
            key: key(run, &id, start.attempt),
            card: start.card,
            input: start.input,
        };
        let outcome = catch_unwind(AssertUnwindSafe(|| self.steps.run(&call)));
        let outcome = outcome.unwrap_or(Outcome::Failed("this step crashed".into()));
        let mut live = self.live();
        if let Some(run) = live.get_mut(&run) {
            match outcome {
                Outcome::Done(text) => run.finish(&id, start.attempt, Ok(text), now()),
                Outcome::Failed(why) => run.finish(&id, start.attempt, Err(why), now()),
                Outcome::Unknown => run.unknown(&id, start.attempt, now()),
            }
        }
        self.go_on(&mut live, run);
    }

    /// Whether someone still waits for this try of a step.
    pub(crate) fn is_open(&self, run: i64, card: &str, attempt: u64) -> bool {
        let live = self.live();
        let step = live.get(&run).and_then(|run| run.steps.get(card));
        step.is_some_and(|step| step.is_open(attempt))
    }

    /// Keeps where a step runs, and whether it waits there for a yes.
    pub(crate) fn is_elsewhere(
        self: &Arc<Self>,
        run: i64,
        card: &str,
        attempt: u64,
        far: Far,
        asks: bool,
    ) {
        let mut live = self.live();
        let Some(one) = live.get_mut(&run) else {
            return;
        };
        let known = |run: &Run| {
            let step = run.steps.get(card)?;
            Some((step.state, step.far.clone()))
        };
        let (old, asked) = (known(one), one.waits_for().is_some());
        if !one.is_elsewhere(card, attempt, far, asks, now()) || known(one) == old {
            return;
        }
        let waits = one.waits_for().filter(|_| asks && !asked);
        if let Some(card) = waits {
            self.asks_for(one, card);
        }
        self.go_on(&mut live, run);
    }

    /// Remembers that a linked server is away, or is back.
    pub(crate) fn is_away(&self, run: i64, card: &str, attempt: u64, since: Option<u64>) {
        let key = key(run, card, attempt);
        let mut away = self.away.lock().unwrap();
        let old = match since {
            Some(since) => away.insert(key, since),
            None => away.remove(&key),
        };
        drop(away);
        if old != since
            && let Some(run) = self.live().get(&run)
        {
            self.told(run);
        }
    }

    /// The steps of a run that wait for a linked server that is away, and since when.
    pub fn away(&self, run: &Run) -> BTreeMap<String, u64> {
        let away = self.away.lock().unwrap();
        let open = run
            .steps
            .iter()
            .filter(|(_, step)| step.is_open(step.tries));
        open.filter_map(|(id, step)| Some((id.clone(), *away.get(&key(run.id, id, step.tries))?)))
            .collect()
    }

    /// Takes how a step on a linked server ended.
    pub(crate) fn over(
        self: &Arc<Self>,
        run: i64,
        card: &str,
        attempt: u64,
        is: Given,
        text: String,
    ) {
        self.away.lock().unwrap().remove(&key(run, card, attempt));
        let mut live = self.live();
        if let Some(run) = live.get_mut(&run) {
            match is {
                Given::Done => run.finish(card, attempt, Ok(text), now()),
                Given::Declined => run.declined(card, attempt, now()),
                Given::Unknown => run.unknown(card, attempt, now()),
                Given::Stopped => {
                    run.finish(card, attempt, Err("it was stopped there".into()), now());
                }
                _ => run.finish(card, attempt, Err(text), now()),
            }
        }
        self.go_on(&mut live, run);
    }

    /// Starts a run for a step of another server, unless there is one for it already.
    pub(crate) fn give(
        self: &Arc<Self>,
        file: &str,
        workflow: Workflow,
        by: &str,
        input: String,
        most: usize,
    ) -> Result<(), Refusal> {
        let found = self.obstacles(&workflow);
        let mut live = self.live();
        if !self.store.latest(file)?.is_empty() {
            return Ok(());
        }
        if !found.is_empty() {
            return Err(Refusal::Obstacles(found));
        }
        if live.values().filter(|run| run.given.is_some()).count() >= most {
            return Err("too many steps of other servers are going on here".into());
        }
        let id = self.store.new_run(file, now())?;
        let mut run = Run::new(id, file, workflow, by, now());
        (run.asks, run.given) = (true, Some(input));
        self.store.save(&run)?;
        live.insert(id, run);
        self.go_on(&mut live, id);
        Ok(())
    }

    /// The run for a step of another server.
    pub(crate) fn given_run(&self, file: &str) -> Result<Option<Run>, String> {
        match self.store.latest(file)?.first() {
            Some(brief) => self.run(brief.id),
            None => Ok(None),
        }
    }

    pub(crate) fn heard(&self, file: &str) {
        self.heard.lock().unwrap().insert(file.into(), now());
    }

    /// Ends steps that wait for a yes that nobody will give, because whoever gave them is gone.
    fn forget(self: &Arc<Self>) {
        let mut heard = self.heard.lock().unwrap();
        let given = self.going_with(|run| run.given.is_some());
        heard.retain(|file, _| given.iter().any(|run| run.file == *file));
        let old = given.into_iter().filter(|run| {
            // After a restart the time begins anew
            let heard = heard.entry(run.file.clone()).or_insert_with(now);
            elsewhere::is_forgotten(run, *heard, now())
        });
        let old: Vec<_> = old.map(|run| run.id).collect();
        drop(heard);
        for id in old {
            let _ = self.stop(id, "this server, because nobody asked about it any more");
        }
    }

    /// One run, whether or not it is over.
    pub fn run(&self, id: i64) -> Result<Option<Run>, String> {
        let live = self.live().get(&id).cloned();
        live.map_or_else(|| self.store.run(id), |run| Ok(Some(run)))
    }

    /// The newest runs of a workflow, newest first.
    pub fn latest(&self, file: &str) -> Result<Vec<Brief>, String> {
        self.store.latest(file)
    }

    /// The runs of this person's workflows that are going on, waiting for a person first. Steps of
    /// other servers are not among them: they show up there.
    pub fn going(&self) -> Vec<Run> {
        self.going_with(|run| run.given.is_none())
    }

    fn going_with(&self, which: impl Fn(&Run) -> bool) -> Vec<Run> {
        let live = self.live();
        let mut runs: Vec<_> = live.values().filter(|run| which(run)).cloned().collect();
        runs.sort_by_key(|run| run.state != RunState::NeedsYou);
        runs
    }

    pub fn answer(
        self: &Arc<Self>,
        id: i64,
        card: &str,
        answer: Answer,
        by: &str,
    ) -> Result<(), String> {
        self.answer_as(id, card, answer, by, false)
    }

    /// The same for someone on another server. Each step that changes this one then asks first.
    pub fn answer_from_afar(
        self: &Arc<Self>,
        id: i64,
        card: &str,
        answer: Answer,
        by: &str,
    ) -> Result<(), String> {
        self.answer_as(id, card, answer, by, true)
    }

    fn answer_as(
        self: &Arc<Self>,
        id: i64,
        card: &str,
        answer: Answer,
        by: &str,
        afar: bool,
    ) -> Result<(), String> {
        let mut live = self.live();
        let run = live.get_mut(&id).ok_or("this run is over")?;
        run.answer(card, answer, by, now())?;
        // Only an answer that counted changes how the run goes on
        run.asks |= afar;
        self.go_on(&mut live, id);
        Ok(())
    }

    /// Whether a run of this workflow is not over.
    pub fn is_going(&self, file: &str) -> bool {
        let live = self.live();
        live.values()
            .any(|run| run.file == file && !run.state.is_over())
    }

    pub fn stop(self: &Arc<Self>, id: i64, by: &str) -> Result<(), String> {
        let mut live = self.live();
        let run = live.get_mut(&id).ok_or("this run is over")?;
        let running = run.stop(by, now());
        let run = run.clone();
        self.go_on(&mut live, id);
        drop(live);
        for (card, attempt) in running {
            match run.workflow.card(&card) {
                Some(one) if !one.server.is_empty() => {
                    self.end_elsewhere(&run, &card, attempt, &one.server);
                }
                _ => self.end(id, &card, attempt),
            }
        }
        Ok(())
    }

    /// Asks a step to end, without waiting for it.
    fn end(&self, run: i64, card: &str, attempt: u64) {
        let (steps, key) = (self.steps.clone(), key(run, card, attempt));
        std::thread::spawn(move || steps.stop(&key));
    }

    pub fn retry(self: &Arc<Self>, id: i64, by: &str) -> Result<(), String> {
        self.retry_as(id, by, false)
    }

    /// The same for someone on another server, see `answer_from_afar`.
    pub fn retry_from_afar(self: &Arc<Self>, id: i64, by: &str) -> Result<(), String> {
        self.retry_as(id, by, true)
    }

    fn retry_as(self: &Arc<Self>, id: i64, by: &str, afar: bool) -> Result<(), String> {
        let mut live = self.live();
        let mut run = self.store.run(id)?.ok_or("there is no such run")?;
        if live.values().any(|other| other.file == run.file) {
            return Err("this workflow is running already".into());
        }
        run.retry(by, now())?;
        run.asks |= afar;
        live.insert(id, run);
        self.go_on(&mut live, id);
        Ok(())
    }

    /// Lets a workflow start by itself, as it is now.
    pub fn turn_on(&self, file: &str, version: &str, workflow: Workflow) -> Result<(), Refusal> {
        let starts = |card: &Card| matches!(card.kind.as_str(), "sched" | "alert");
        if !workflow.cards.iter().any(starts) {
            return Err("add a schedule or an alert first".into());
        }
        let found = self.obstacles(&workflow);
        if !found.is_empty() {
            return Err(Refusal::Obstacles(found));
        }
        // Not in this minute, which would be a surprise
        let last = self.store.local_time()?.minute;
        let one = TurnedOn {
            file: file.into(),
            version: version.into(),
            workflow,
            last,
        };
        Ok(self.store.turn_on(&one)?)
    }

    pub fn turn_off(&self, file: &str) -> Result<bool, String> {
        self.store.turn_off(file)
    }

    /// The version of a workflow that starts by itself, if it does.
    pub fn turned_on(&self, file: &str) -> Result<Option<String>, String> {
        let all = self.store.turned_on()?.into_iter();
        Ok(all
            .into_iter()
            .find(|one| one.file == file)
            .map(|one| one.version))
    }

    /// Ends steps whose time is up, and starts what is scheduled. Call it every few seconds.
    pub fn tick(self: &Arc<Self>) -> Result<(), String> {
        let mut late = Vec::new();
        let mut live = self.live();
        for run in live.values_mut() {
            for (card, attempt) in run.overdue(now()) {
                run.time_is_up(&card, now());
                late.push((run.id, card, attempt));
            }
        }
        for (id, card, attempt) in late {
            self.end(id, &card, attempt);
            self.go_on(&mut live, id);
        }
        drop(live);
        self.forget();
        let time = self.store.local_time()?;
        for mut one in self.store.turned_on()? {
            if is_due(&one, &time) {
                // First, so that a crash never starts it twice
                one.last = time.minute.clone();
                self.store.turn_on(&one)?;
                self.start_alone(one, "its schedule");
            }
        }
        Ok(())
    }

    /// Looks at everything that alerts watch. Asking may take a while, so it is not in `tick`.
    pub fn watch(self: &Arc<Self>) -> Result<(), String> {
        for one in self.store.turned_on()? {
            let alerts = one
                .workflow
                .cards
                .iter()
                .filter(|card| card.kind == "alert");
            let mut fires = false;
            for card in alerts {
                let word = |name: &str| card.settings.get(name).and_then(Value::as_str);
                let (Some(service), Some(when)) = (word("service"), word("when")) else {
                    continue;
                };
                let Some(health) = self.steps.health(service) else {
                    continue;
                };
                let wanted = if when == "stops" {
                    Health::Stopped
                } else {
                    Health::Unhealthy
                };
                // The first look only finds out how it is
                let place = format!("{} {}", one.file, card.id);
                let before = self.seen.lock().unwrap().insert(place, health);
                fires |= health == wanted && before.is_some_and(|before| before != health);
            }
            if fires {
                self.start_alone(one, "an alert");
            }
        }
        Ok(())
    }

    /// Starts a workflow without a person there, who then has to be told if it cannot start.
    pub(crate) fn start_alone(self: &Arc<Self>, one: TurnedOn, by: &'static str) {
        let far = one
            .workflow
            .cards
            .iter()
            .any(|card| !card.server.is_empty());
        if !far || self.servers.is_known() {
            return self.start_now(one, by);
        }
        // The dashboard may be starting again, which is no reason to leave out a night
        let engine = self.clone();
        std::thread::spawn(move || {
            let began = Instant::now();
            while !engine.servers.is_known() && began.elapsed() < UNTIL_KNOWN {
                std::thread::sleep(Duration::from_millis(200));
            }
            engine.start_now(one, by);
        });
    }

    fn start_now(self: &Arc<Self>, one: TurnedOn, by: &str) {
        let name = one.workflow.name.clone();
        let why = match self.start(&one.file, one.workflow, by) {
            Ok(_) => return,
            Err(Refusal::Words(text)) => text,
            Err(Refusal::Obstacles(found)) => found
                .into_iter()
                .map(|one| one.problem)
                .collect::<Vec<_>>()
                .join("; "),
        };
        eprintln!("{name} was not started by {by}: {why}");
        let text = format!("{name} was not started by {by}: {why}");
        (self.tell)("notify", json!({ "level": "critical", "text": text }));
    }

    pub fn delete_old(&self) -> Result<usize, String> {
        self.store.delete_old(now())
    }
}

fn is_due(one: &TurnedOn, time: &LocalTime) -> bool {
    let clock = time.minute.split_once(' ').map_or("", |(_, clock)| clock);
    let today = |card: &Card| {
        let days = card.settings.get("days").and_then(Value::as_array);
        let sunday_first = DAYS[(time.weekday + 6) % 7];
        days.is_none_or(|days| days.is_empty() || days.iter().any(|day| day == sunday_first))
    };
    let mut schedules = one
        .workflow
        .cards
        .iter()
        .filter(|card| card.kind == "sched");
    one.last != time.minute
        && schedules
            .any(|card| card.settings.get("time").is_some_and(|time| time == clock) && today(card))
}

#[cfg(test)]
mod tests {
    use std::{sync::mpsc, time::Duration};

    use super::*;
    use crate::{
        cards::CardType,
        run::StepState,
        testing::{flow, temp_dir},
    };

    /// Stands in for the server. A step waits until the test says how it ends.
    #[derive(Default)]
    struct Hand {
        calls: Mutex<Vec<String>>,
        ends: Mutex<HashMap<String, mpsc::Sender<Outcome>>>,
        stopped: Mutex<Vec<String>>,
        health: Mutex<Option<Health>>,
    }

    fn until(what: &str, test: impl Fn() -> bool) {
        for _ in 0..1000 {
            if test() {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("waited too long for {what}");
    }

    impl Hand {
        fn end(&self, key: &str, outcome: Outcome) {
            until(key, || self.ends.lock().unwrap().contains_key(key));
            self.ends
                .lock()
                .unwrap()
                .remove(key)
                .unwrap()
                .send(outcome)
                .unwrap();
        }
        fn count(&self) -> usize {
            self.calls.lock().unwrap().len()
        }
    }

    impl Steps for Hand {
        fn missing(&self, card: &CardType) -> Option<String> {
            (card.name == "render").then(|| "needs Blender".into())
        }
        fn run(&self, call: &Call) -> Outcome {
            let (send, receive) = mpsc::channel();
            self.ends.lock().unwrap().insert(call.key.clone(), send);
            self.calls.lock().unwrap().push(call.key.clone());
            assert_ne!(call.card.name, "CRASH");
            receive.recv().unwrap_or(Outcome::Unknown)
        }
        fn stop(&self, key: &str) {
            self.stopped.lock().unwrap().push(key.into());
        }
        fn health(&self, _: &str) -> Option<Health> {
            *self.health.lock().unwrap()
        }
    }

    struct Bench {
        hand: Arc<Hand>,
        engine: Arc<Engine>,
        said: Arc<Mutex<Vec<String>>>,
        file: std::path::PathBuf,
    }

    fn open(file: &std::path::Path) -> Bench {
        let hand = Arc::new(Hand::default());
        let said: Arc<Mutex<Vec<String>>> = Arc::default();
        let hears = said.clone();
        let tell = move |kind: &str, data: Value| {
            if kind == "notify" {
                hears
                    .lock()
                    .unwrap()
                    .push(data["text"].as_str().unwrap().into());
            }
        };
        let store = Store::open(file).unwrap();
        let engine = Engine::new(store, hand.clone(), Box::new(tell)).unwrap();
        Bench {
            hand,
            engine,
            said,
            file: file.into(),
        }
    }

    fn bench() -> Bench {
        open(&temp_dir().join("a.db"))
    }

    impl Bench {
        fn start(&self, text: &str) -> i64 {
            self.engine.start("w", ready(text), "alex").unwrap()
        }
        fn state(&self, run: i64) -> RunState {
            self.engine.run(run).unwrap().unwrap().state
        }
        fn step(&self, run: i64, card: &str) -> StepState {
            self.engine.run(run).unwrap().unwrap().steps[card].state
        }
        fn wait(&self, run: i64, state: RunState) {
            until(&format!("{state:?}"), || self.state(run) == state);
        }
        /// Opens the same database again, as after a crash of the program.
        fn again(&self) -> Bench {
            open(&self.file)
        }
    }

    /// A workflow with everything filled in that a run needs.
    fn ready(text: &str) -> Workflow {
        let mut made = flow(text);
        for card in &mut made.cards {
            let mut set =
                |name: &str, value: &str| drop(card.settings.insert(name.into(), json!(value)));
            match card.kind.as_str() {
                "command" => set("command", "true"),
                "sched" => set("time", "03:00"),
                "alert" => {
                    set("service", "web");
                    set("when", "stops");
                }
                "logs" | "restart" => card.runs_on = "web".into(),
                _ => {}
            }
        }
        made
    }

    #[test]
    fn a_run_goes_from_start_to_end() {
        let b = bench();
        let run = b.start("a:logs>p p:approve>c c:command>n n:notify");
        b.hand.end("1-a-1", Outcome::Done("lines".into()));
        b.wait(run, RunState::NeedsYou);
        assert_eq!(b.engine.going().len(), 1);
        assert_eq!(*b.said.lock().unwrap(), ["Test needs you: P"]);
        assert!(b.engine.answer(run, "c", Answer::Approve, "alex").is_err());
        b.engine.answer(run, "p", Answer::Approve, "alex").unwrap();
        b.hand
            .end("1-c-1", Outcome::Done("\nall good\nmore".into()));
        b.wait(run, RunState::Done);
        assert_eq!(b.said.lock().unwrap()[1..], ["N: all good"]);
        until("the end", || b.engine.going().is_empty());
        assert_eq!(b.engine.latest("w").unwrap()[0].state, RunState::Done);
        assert!(b.engine.answer(run, "p", Answer::Approve, "alex").is_err());
        assert!(b.engine.stop(run, "alex").is_err());
        assert!(b.engine.retry(run, "alex").is_err());
        assert_eq!(b.engine.run(99), Ok(None));
    }

    #[test]
    fn one_run_at_a_time_and_one_that_waits() {
        let b = bench();
        let [one, two] = [b.start("a:logs"), b.start("a:logs")];
        assert_eq!(b.state(two), RunState::Queued);
        assert!(b.engine.start("w", ready("a:logs"), "alex").is_err());
        let other = b.engine.start("other", ready("a:logs"), "alex").unwrap();
        assert_eq!(b.state(other), RunState::Running);
        b.hand.end("1-a-1", Outcome::Failed("no".into()));
        b.wait(two, RunState::Running);
        assert_eq!(b.state(one), RunState::Failed);
        assert!(
            b.engine
                .retry(one, "alex")
                .unwrap_err()
                .contains("running already")
        );
        b.hand.end("2-a-1", Outcome::Done(String::new()));
        b.wait(two, RunState::Done);
        until("the end", || b.engine.going().len() == 1);
        b.engine.retry(one, "alex").unwrap();
        b.hand.end("1-a-2", Outcome::Done(String::new()));
        b.wait(one, RunState::Done);
    }

    #[test]
    fn a_run_that_cannot_work_never_starts() {
        let b = bench();
        let start = |text: &str| b.engine.start("w", flow(text), "alex");
        assert!(matches!(start("a:text"), Err(Refusal::Words(_))));
        let Err(Refusal::Obstacles(found)) = start("a:logs>b b:render") else {
            panic!()
        };
        assert_eq!(found.len(), 2);
        assert!(b.engine.latest("w").unwrap().is_empty() && b.hand.count() == 0);
    }

    #[test]
    fn stopping_ends_the_step_that_runs() {
        let b = bench();
        let [one, two] = [b.start("a:logs>b b:logs"), b.start("a:logs")];
        b.engine.stop(two, "alex").unwrap();
        assert_eq!(
            b.state(two),
            RunState::Stopped,
            "one that waits can be stopped too"
        );
        b.engine.stop(one, "alex").unwrap();
        until("the step to be stopped", || {
            *b.hand.stopped.lock().unwrap() == ["1-a-1"]
        });
        b.hand.end("1-a-1", Outcome::Done("late".into()));
        assert_eq!(b.state(one), RunState::Stopped);
        assert_eq!(b.step(one, "b"), StepState::NotRun);
    }

    #[test]
    fn a_crashed_step_fails_alone() {
        let b = bench();
        let run = b.start("crash:logs a:logs");
        until("the crash", || b.step(run, "crash") == StepState::Failed);
        b.hand.end("1-a-1", Outcome::Done(String::new()));
        b.wait(run, RunState::Failed);
    }

    #[test]
    fn time_is_up() {
        let b = bench();
        let mut made = ready("a:logs");
        made.cards[0].controls.push(crate::cards::TIME_LIMIT.into());
        let run = b.engine.start("w", made, "alex").unwrap();
        b.engine.tick().unwrap();
        assert_eq!(b.state(run), RunState::Running);
        for step in b.engine.live().get_mut(&run).unwrap().steps.values_mut() {
            step.until = Some(1);
        }
        b.engine.tick().unwrap();
        assert_eq!(b.state(run), RunState::Failed);
        until("the step to be stopped", || {
            *b.hand.stopped.lock().unwrap() == ["1-a-1"]
        });
    }

    #[test]
    fn a_restart_loses_nothing() {
        let b = bench();
        let run = b.start("a:logs>z c:summary r:restart>z z:logs");
        let waits = b.start("a:logs");
        until("three steps", || b.hand.count() == 3);
        let b = b.again();
        assert_eq!(
            b.step(run, "r"),
            StepState::Unknown,
            "never repeated by itself"
        );
        until("two steps", || b.hand.count() == 2);
        b.hand.end("1-c-1", Outcome::Done("the same try".into()));
        b.hand.end("1-a-2", Outcome::Done(String::new()));
        b.wait(run, RunState::NeedsYou);
        b.engine.answer(run, "r", Answer::ItWorked, "alex").unwrap();
        b.hand.end("1-z-1", Outcome::Unknown);
        until("a question", || b.step(run, "z") == StepState::Unknown);
        assert_eq!(b.state(waits), RunState::Queued);
        b.engine.answer(run, "z", Answer::Decline, "alex").unwrap();
        b.wait(waits, RunState::Running);
    }

    #[test]
    fn a_waiting_run_starts_after_a_restart_too() {
        let b = bench();
        let one = b.start("a:logs");
        let two = b.start("a:logs");
        // The first one is over, but the program ended before the second could start
        let mut run = b.engine.run(one).unwrap().unwrap();
        run.stop("alex", 1);
        b.engine.store.save(&run).unwrap();
        let b = b.again();
        b.wait(two, RunState::Running);
    }

    #[test]
    fn nothing_starts_that_cannot_be_written_down() {
        let b = bench();
        let run = b.start("p:approve>r r:restart");
        let db = rusqlite::Connection::open(&b.file).unwrap();
        db.execute_batch("DROP TABLE runs").unwrap();
        b.engine.answer(run, "p", Answer::Approve, "alex").unwrap();
        assert_eq!(b.state(run), RunState::Failed);
        assert!(
            b.engine.run(run).unwrap().unwrap().steps["r"]
                .problem
                .contains("database")
        );
        assert_eq!(b.hand.count(), 0);
    }

    #[test]
    fn schedules_start_at_their_minute() {
        let mut one = TurnedOn {
            file: "w".into(),
            version: "1".into(),
            workflow: ready("a:sched>b b:logs"),
            last: String::new(),
        };
        let at = |weekday, minute: &str| LocalTime {
            weekday,
            minute: minute.into(),
        };
        assert!(is_due(&one, &at(3, "2026-12-23 03:00")));
        assert!(!is_due(&one, &at(3, "2026-12-23 03:01")));
        one.last = "2026-12-23 03:00".into();
        assert!(!is_due(&one, &at(3, "2026-12-23 03:00")), "only once");
        assert!(is_due(&one, &at(4, "2026-12-24 03:00")));
        one.workflow.cards[0]
            .settings
            .insert("days".into(), json!(["sun", "wed"]));
        assert!(!is_due(&one, &at(4, "2026-12-24 03:00")));
        assert!(
            is_due(&one, &at(0, "2026-12-27 03:00")) && is_due(&one, &at(3, "2026-12-30 03:00"))
        );
    }

    #[test]
    fn a_schedule_runs_the_version_that_was_turned_on() {
        let b = bench();
        let turn_on = |text: &str| b.engine.turn_on("w", "1", ready(text));
        assert!(matches!(turn_on("a:logs"), Err(Refusal::Words(_))));
        assert!(matches!(
            turn_on("a:sched>r r:render"),
            Err(Refusal::Obstacles(_))
        ));
        assert_eq!(b.engine.turned_on("w"), Ok(None));
        turn_on("a:sched>b b:logs").unwrap();
        assert_eq!(b.engine.turned_on("w"), Ok(Some("1".into())));
        b.engine.tick().unwrap();
        assert!(b.engine.going().is_empty());
        // Make it due now
        let mut one = b.engine.store.turned_on().unwrap().remove(0);
        for _ in 0..3 {
            let time = b.engine.store.local_time().unwrap().minute;
            one.workflow.cards[0]
                .settings
                .insert("time".into(), json!(time[11..]));
            one.last = "before".into();
            b.engine.store.turn_on(&one).unwrap();
            b.engine.tick().unwrap();
            // Unless the minute passed just then
            if !b.engine.going().is_empty() {
                break;
            }
        }
        assert_eq!(b.engine.going()[0].by, "its schedule");
        b.engine.tick().unwrap();
        assert_eq!(b.engine.going().len(), 1);
        assert_eq!(b.engine.turn_off("w"), Ok(true));
        assert_eq!(b.engine.turned_on("w"), Ok(None));
    }

    #[test]
    fn an_alert_starts_a_run_when_something_changes() {
        let b = bench();
        b.engine
            .turn_on("w", "1", ready("a:alert>b b:logs"))
            .unwrap();
        let look = |health: Option<Health>| {
            *b.hand.health.lock().unwrap() = health;
            b.engine.watch().unwrap();
            b.engine.going().len()
        };
        assert_eq!(look(Some(Health::Stopped)), 0, "it was stopped before");
        assert_eq!(look(Some(Health::Fine)), 0);
        assert_eq!(look(None), 0);
        assert_eq!(look(Some(Health::Unhealthy)), 0, "it asks about stopping");
        assert_eq!(look(Some(Health::Stopped)), 1);
        assert_eq!(look(Some(Health::Stopped)), 1, "once");
        // One runs and one waits: the third cannot start, and says so
        look(Some(Health::Fine));
        assert_eq!(look(Some(Health::Stopped)), 2);
        look(Some(Health::Fine));
        assert_eq!(look(Some(Health::Stopped)), 2);
        assert!(b.said.lock().unwrap()[0].contains("was not started by an alert"));
    }

    #[test]
    fn old_runs_are_deleted() {
        assert_eq!(bench().engine.delete_old(), Ok(0));
    }
}

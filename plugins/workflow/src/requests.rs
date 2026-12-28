//! Everything the page, a tile or an agent can ask of this program, in one function: `answer`.
//! `commands.rs` holds the typed commands.

use std::{
    collections::{BTreeSet, HashMap, VecDeque},
    sync::{Arc, Mutex},
};

use mainlib::dashboards::yaml::Mistake;
use plugin_kit::{Caller, Events, Link, Program, Refusal};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    advice::{apply, look},
    cards::{CONTROLS, DAYS, DIRECTIONS, Kind, TYPES},
    commands::{self, Allowed},
    engine::{Engine, Refusal as NotRun},
    files::{File, Files, Problem},
    order::Order,
    place,
    rewrite::rewrite,
    run::{Answer, Run, RunState},
    workflow::{Card, Workflow, from_json, parse},
};

/// A request that only reads. The name of its one key says which.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Read {
    /// The files, and every card type and control.
    List {},
    Open {
        id: String,
    },
    /// Works on a text that is not saved. With `workflow`, the text is changed to say that.
    Draft {
        text: String,
        #[serde(default)]
        workflow: Option<Value>,
        #[serde(default)]
        tidy: bool,
        #[serde(default)]
        fix: Option<String>,
    },
    Status {
        run: i64,
    },
    /// How a step is that the same plugin on another server started here.
    Step {
        key: String,
    },
    /// One command that changes nothing. `open` is the workflow that is open on the page.
    Command {
        text: String,
        #[serde(default)]
        open: Option<String>,
    },
}

/// A request that changes something. The dashboard writes `do` and `id` to its action log.
/// Except for commands, `id` is the workflow.
#[derive(Debug, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
enum Change {
    /// With `workflow`, the text is changed to say that and then saved.
    Save {
        id: String,
        version: String,
        text: String,
        #[serde(default)]
        workflow: Option<Value>,
    },
    Create {
        text: String,
        #[serde(default)]
        workflow: Option<Value>,
        /// Any name. With the same one again, no second file is made.
        #[serde(default)]
        once: Option<String>,
    },
    Delete {
        id: String,
    },
    Run {
        id: String,
        version: String,
    },
    Answer {
        id: String,
        run: i64,
        card: String,
        answer: Answer,
    },
    Stop {
        id: String,
        run: i64,
    },
    Retry {
        id: String,
        run: i64,
    },
    /// Lets the schedule and alerts in it start runs.
    TurnOn {
        id: String,
        version: String,
    },
    TurnOff {
        id: String,
    },
    /// One step for the same plugin on another server. `id` is the name of its workflow there. With
    /// the same `key` it is done once.
    Step {
        id: String,
        key: String,
        card: Value,
        #[serde(default)]
        input: String,
    },
    StepStop {
        #[serde(rename = "id")]
        _name: String,
        key: String,
    },
    /// `id` is the name of the command.
    Command {
        id: String,
        text: String,
        #[serde(default)]
        open: Option<String>,
    },
}

/// Why something was not done.
#[derive(Clone, Debug, PartialEq)]
pub struct No(pub Refusal);

impl No {
    pub fn new(error: impl Into<String>, hint: &str) -> Self {
        let mut no = Self::from(error.into());
        no.0.hint = Some(hint.into());
        no
    }
}

impl From<String> for No {
    fn from(error: String) -> Self {
        // Messages from deeper down are parts of a sentence
        let mut letters = error.trim_end_matches('.').chars();
        let first = letters.next().map(|c| c.to_uppercase().to_string());
        let error = format!("{}{}.", first.unwrap_or_default(), letters.as_str());
        Self(Refusal::new(error))
    }
}

impl From<Mistake> for No {
    fn from(mistake: Mistake) -> Self {
        mistake.to_string().into()
    }
}

impl From<Problem> for No {
    fn from(problem: Problem) -> Self {
        match problem {
            Problem::Mistake(mistake) => mistake.into(),
            Problem::Missing => Self::new("There is no such workflow", "Load the list again."),
            Problem::Refused(text) => text.into(),
            Problem::Changed => {
                let no = Self::new(
                    "This workflow was changed elsewhere",
                    "Open it again first.",
                );
                Self(no.0.field("version"))
            }
        }
    }
}

impl From<NotRun> for No {
    fn from(refusal: NotRun) -> Self {
        match refusal {
            NotRun::Words(text) => text.into(),
            NotRun::Obstacles(obstacles) => {
                let list: Vec<_> = obstacles.into_iter().map(|one| one.problem).collect();
                Self::new("This workflow cannot run yet", &list.join(" "))
            }
        }
    }
}

/// Who did something, for the log of a run. Someone on another server is told apart.
pub fn who(caller: &Caller) -> String {
    match &caller.via {
        None => caller.by.name.clone(),
        Some(via) => format!("{} from {}", caller.by.name, via.server),
    }
}

pub type Reply = Result<Value, No>;

/// A change an agent made to a file, so that it can be undone.
pub struct AgentChange {
    pub file: String,
    pub before: String,
    /// The version it made.
    pub after: String,
}

/// A file that was added by a request with a name of its own.
pub struct Made {
    once: String,
    file: String,
    version: String,
}

/// How many of those are remembered.
const MOST_MADE: usize = 100;

pub struct Plugin {
    pub files: Files,
    pub engine: Arc<Engine>,
    pub events: Arc<Events>,
    /// The workflow each caller opened last.
    pub open: Mutex<HashMap<String, String>>,
    pub undo: Mutex<Vec<AgentChange>>,
    pub made: Mutex<VecDeque<Made>>,
    /// How the engine asks linked servers.
    pub link: Arc<Link>,
}

impl Plugin {
    pub fn new(files: Files, engine: Arc<Engine>, events: Arc<Events>) -> Self {
        Self {
            files,
            engine,
            events,
            open: Mutex::default(),
            undo: Mutex::default(),
            made: Mutex::default(),
            link: Arc::default(),
        }
    }

    /// With the link that the engine uses.
    pub fn with_link(mut self, link: Arc<Link>) -> Self {
        self.link = link;
        self
    }

    fn reply(&self, caller: &Caller, request: Value) -> Reply {
        let unknown = |error| {
            let words = format!("This request cannot be read: {error}");
            No::new(words, "Reload the page.")
        };
        if let Some(via) = caller.via.as_ref().filter(|_| caller.is_program()) {
            return self.given(&via.server, request).map_err(|no| match no {
                None => unknown_step(),
                Some(no) => no,
            });
        }
        if request.get("tile").is_some() {
            return Ok(self.tile(request["settings"]["workflow"].as_str()));
        }
        if request.get("do").is_some() {
            self.change(caller, serde_json::from_value(request).map_err(unknown)?)
        } else {
            self.read(caller, serde_json::from_value(request).map_err(unknown)?)
        }
    }

    fn read(&self, caller: &Caller, read: Read) -> Reply {
        match read {
            Read::List {} => self.list(caller),
            Read::Open { id } => self.view(&self.files.read(&id)?),
            Read::Draft {
                text,
                workflow,
                tidy,
                fix,
            } => self.draft(text, workflow, tidy, fix),
            Read::Status { run } => {
                let run = self.find_run(run)?;
                Ok(json!({ "away": self.engine.away(&run), "run": run }))
            }
            Read::Step { .. } => Err(unknown_step()),
            Read::Command { text, open } => {
                commands::run(self, caller, &text, open.as_deref(), Allowed::Reading)
            }
        }
    }

    /// Adds a file. If the answer to an earlier try got lost, that try made it already.
    fn create_once(&self, text: &str, once: Option<String>) -> Result<File, Problem> {
        let Some(once) = once else {
            return self.files.create(text);
        };
        let mut made = self.made.lock().unwrap();
        let old = made.iter().position(|one| one.once == once);
        let old = old.and_then(|at| made.remove(at));
        // What someone changed or deleted since then is left alone
        let same = old.and_then(|old| self.files.save(&old.file, &old.version, text).ok());
        let file = match same {
            Some(file) => file,
            None => self.files.create(text)?,
        };
        if made.len() == MOST_MADE {
            made.pop_front();
        }
        made.push_back(Made {
            once,
            file: file.id.clone(),
            version: file.version.clone(),
        });
        Ok(file)
    }

    fn change(&self, caller: &Caller, change: Change) -> Reply {
        // Agents use the commands, which mark what they change. The rest is for the page
        if !caller.is_person() && !matches!(change, Change::Command { .. }) {
            return Err(No::new("Agents send commands", "Send help for the list."));
        }
        let by = &*who(caller);
        let afar = caller.via.as_ref();
        match change {
            Change::Save {
                id,
                version,
                text,
                workflow,
            } => {
                let text = with(text, workflow)?;
                let file = self.files.save(&id, &version, &text)?;
                self.changed(&file);
                self.view(&file)
            }
            Change::Create {
                text,
                workflow,
                once,
            } => {
                let text = with(text, workflow)?;
                let file = self.create_once(&text, once)?;
                self.changed(&file);
                self.view(&file)
            }
            Change::Delete { id } => {
                // Nobody could answer or stop it any more
                if self.engine.is_going(&id) {
                    return Err(No::new("This workflow is running", "Stop its run first."));
                }
                let kept = self.files.delete(&id)?;
                self.engine.turn_off(&id)?;
                self.events.push("file", json!({ "id": id }));
                Ok(json!({ "kept": kept }))
            }
            Change::Run { id, version } => {
                let workflow = self.saved(&id, &version)?;
                let run = self.start(caller, &id, workflow)?;
                Ok(json!({ "run": self.find_run(run)? }))
            }
            Change::Answer {
                id,
                run,
                card,
                answer,
            } => {
                self.run_of(&id, run)?;
                if let Some(via) = afar {
                    if answer == Answer::Allow && !via.allow {
                        return Err(No::new(
                            "This can only be allowed on its own server",
                            "Open the dashboard of that server.",
                        ));
                    }
                    // What follows from this answer is not known to anyone on this server
                    self.engine.answer_from_afar(run, &card, answer, by)?;
                } else {
                    self.engine.answer(run, &card, answer, by)?;
                }
                Ok(json!({ "run": self.find_run(run)? }))
            }
            Change::Stop { id, run } => {
                self.run_of(&id, run)?;
                self.engine.stop(run, by)?;
                Ok(json!({ "run": self.find_run(run)? }))
            }
            Change::Retry { id, run } => {
                self.run_of(&id, run)?;
                if afar.is_some() {
                    self.engine.retry_from_afar(run, by)?;
                } else {
                    self.engine.retry(run, by)?;
                }
                Ok(json!({ "run": self.find_run(run)? }))
            }
            Change::TurnOn { id, version } => {
                let workflow = self.saved(&id, &version)?;
                let asks = |card: &&Card| card.needs_yes_from_afar();
                if afar.is_some()
                    && let Some(card) = workflow.cards.iter().find(asks)
                {
                    let words = format!(
                        "This has to be turned on on its own server, because \"{}\" changes something there",
                        card.title()
                    );
                    return Err(No::new(words, "Open the dashboard of that server."));
                }
                self.engine.turn_on(&id, &version, workflow)?;
                self.view(&self.files.read(&id)?)
            }
            Change::TurnOff { id } => {
                self.engine.turn_off(&id)?;
                self.view(&self.files.read(&id)?)
            }
            Change::Step { .. } | Change::StepStop { .. } => Err(unknown_step()),
            Change::Command { id, text, open } => {
                commands::run(self, caller, &text, open.as_deref(), Allowed::Only(&id))
            }
        }
    }

    /// The only requests that this plugin on another server may make by itself. Nothing in them can
    /// say yes for a person.
    fn given(&self, server: &str, request: Value) -> Result<Value, Option<No>> {
        let not_run = |refusal: NotRun| Some(No::from(refusal));
        let report = if request.get("do").is_some() {
            match serde_json::from_value(request).map_err(|_| None)? {
                Change::Step {
                    id,
                    key,
                    card,
                    input,
                } => {
                    let made = from_json(&json!({ "name": id, "cards": [card] }));
                    let mut made = made.map_err(|mistake| Some(mistake.into()))?;
                    let card = made.cards.remove(0);
                    // What asks a person, and what is somewhere else again, is up to that server
                    if !card.is(Kind::System) || !card.server.is_empty() {
                        return Err(None);
                    }
                    let engine = &self.engine;
                    engine.take_step(server, &key, &made.name, card, input)
                }
                Change::StepStop { key, .. } => self.engine.end_given(server, &key),
                _ => return Err(None),
            }
        } else {
            match serde_json::from_value(request).map_err(|_| None)? {
                Read::Step { key } => self.engine.given(server, &key),
                _ => return Err(None),
            }
        };
        report.map(|report| json!(report)).map_err(not_run)
    }

    /// Starts a run. One that is started on another server asks before each change.
    pub fn start(&self, caller: &Caller, file: &str, workflow: Workflow) -> Result<i64, No> {
        let by = who(caller);
        Ok(match caller.via {
            None => self.engine.start(file, workflow, &by)?,
            Some(_) => self.engine.start_asking(file, workflow, &by)?,
        })
    }

    /// The action log names the workflow, so the run must be one of it.
    fn run_of(&self, file: &str, run: i64) -> Result<Run, No> {
        let run = self.find_run(run)?;
        match run.file == file {
            true => Ok(run),
            false => Err(No::new(
                "This run is of another workflow",
                "Reload the page.",
            )),
        }
    }

    /// Tells every open page that a file is not what it was.
    pub fn changed(&self, file: &File) {
        let data = json!({ "id": file.id, "version": file.version });
        self.events.push("file", data);
    }

    pub fn find_run(&self, id: i64) -> Result<Run, No> {
        let run = self.engine.run(id)?;
        run.ok_or_else(|| No::from("There is no such run".to_string()))
    }

    /// The saved workflow, if it is the one the person was looking at.
    fn saved(&self, id: &str, version: &str) -> Result<Workflow, No> {
        let file = self.files.read(id)?;
        if file.version != version {
            return Err(Problem::Changed.into());
        }
        Ok(file.workflow?)
    }

    fn list(&self, caller: &Caller) -> Reply {
        let missing = self.engine.missing();
        let types: Vec<Value> = (TYPES.iter())
            .map(|card| {
                let mut value = json!(card);
                value["missing"] = json!(missing(card));
                value
            })
            .collect();
        Ok(json!({
            "user": caller.user, "files": self.names()?, "types": types, "controls": CONTROLS,
            "directions": DIRECTIONS, "days": DAYS,
        }))
    }

    /// One line for each file.
    pub fn names(&self) -> Result<Vec<Value>, No> {
        let going = self.engine.going();
        let mut names = Vec::new();
        for id in self.files.ids()? {
            // One that cannot be read must not hide the others
            let file = self.files.read(&id).ok();
            let name = file.as_ref().map_or(&*id, |file| file.name());
            let cards = file.as_ref().and_then(|file| file.workflow.as_ref().ok());
            let servers: BTreeSet<&str> = cards
                .iter()
                .flat_map(|made| &made.cards)
                .map(|card| card.server.as_str())
                .filter(|server| !server.is_empty())
                .collect();
            let run = going.iter().find(|run| run.file == id).map(|run| run.state);
            names.push(json!({ "id": id, "name": name, "run": run, "servers": servers }));
        }
        Ok(names)
    }

    fn view(&self, file: &File) -> Reply {
        let on = self.engine.turned_on(&file.id)?;
        let mut view = json!({
            "id": file.id, "name": file.name(), "text": file.text, "version": file.version,
            "runs": self.engine.latest(&file.id)?,
            "on": on.map(|version| if version == file.version { "this" } else { "older" }),
        });
        match &file.workflow {
            Ok(workflow) => self.describe(&mut view, workflow.clone()),
            Err(mistake) => view["problem"] = json!(mistake),
        }
        Ok(view)
    }

    /// Adds the workflow, with a place for every card, and what is worth knowing about it.
    fn describe(&self, view: &mut Value, mut workflow: Workflow) {
        place::fill(&mut workflow);
        view["order"] = json!(Order::new(&workflow).ids);
        view["advice"] = json!(look(&workflow));
        view["obstacles"] = json!(self.engine.obstacles(&workflow));
        view["workflow"] = json!(workflow);
    }

    fn draft(
        &self,
        text: String,
        workflow: Option<Value>,
        tidy: bool,
        fix: Option<String>,
    ) -> Reply {
        let mut made = match &workflow {
            Some(workflow) => from_json(workflow)?,
            None => match parse(&text) {
                Ok(made) => made,
                // Someone who types is in the middle of a mistake most of the time
                Err(mistake) => return Ok(json!({ "text": text, "problem": mistake })),
            },
        };
        let mut changed = Vec::new();
        if let Some(fix) = &fix {
            place::fill(&mut made);
            changed = apply_fix(&mut made, fix)?;
        }
        if tidy {
            place::tidy(&mut made);
        }
        let text = match workflow.is_some() || tidy || fix.is_some() {
            true => written(&text, &made)?,
            false => text,
        };
        let mut view = json!({ "text": text, "changed": changed });
        self.describe(&mut view, made);
        Ok(view)
    }

    /// The tile `workflow/state`: the run that needs a person first, or the newest one. With a
    /// setting `workflow`, only that one counts.
    pub fn tile(&self, only: Option<&str>) -> Value {
        let mut going = self.engine.going();
        if let Some(only) = only.filter(|only| !only.is_empty()) {
            going.retain(|run| run.file == only || run.workflow.name.eq_ignore_ascii_case(only));
        }
        let status = |run: &Run| match run.state {
            RunState::Queued => "queued",
            RunState::NeedsYou => "blocked",
            _ => "running",
        };
        let text = |run: &Run| match run.waits_for() {
            Some(card) => format!("Needs you: {}", card.title()),
            None => {
                let (done, all) = run.progress();
                format!("{done} of {all} steps done")
            }
        };
        match &going[..] {
            [] => json!({ "text": "No workflow is running" }),
            [run, ..] => {
                let (done, all) = run.progress();
                let task = |run: &Run| {
                    json!({ "title": run.workflow.name, "status": status(run), "text": text(run),
                        "open": run.file })
                };
                json!({
                    "title": run.workflow.name, "status": status(run), "text": text(run),
                    "progress": (100 * done).checked_div(all), "open": run.file,
                    "tasks": going.iter().skip(1).map(task).collect::<Vec<_>>(),
                })
            }
        }
    }
}

impl Program for Plugin {
    fn answer(&self, caller: &Caller, request: Value) -> plugin_kit::Answer {
        self.reply(caller, request).map_err(|no| no.0)
    }

    fn events(&self) -> Option<&Events> {
        Some(&self.events)
    }

    /// What someone on another server may not do is refused in `change`. Each step that changes
    /// this server waits for a yes, see `Run::asks`.
    fn is_open_to_other_servers(&self) -> bool {
        true
    }

    /// Only for steps, see `Plugin::given`.
    fn is_open_to_programs(&self) -> bool {
        true
    }

    fn link(&self) -> Option<&Link> {
        Some(&self.link)
    }
}

fn unknown_step() -> No {
    No::new(
        "Another server can only give this one a single step",
        "Its dashboard may be newer than this one.",
    )
}

/// The text, changed to say what `made` says.
fn written(text: &str, made: &Workflow) -> Result<String, No> {
    let old = (!text.trim().is_empty()).then_some(text);
    Ok(rewrite(old, made)?)
}

fn with(text: String, workflow: Option<Value>) -> Result<String, No> {
    match workflow {
        Some(workflow) => written(&text, &from_json(&workflow)?),
        None => Ok(text),
    }
}

/// Applies a suggestion by its name. Gives the ids of the cards it changed.
pub fn apply_fix(workflow: &mut Workflow, name: &str) -> Result<Vec<String>, No> {
    let advice = look(workflow);
    let found = advice
        .suggestions
        .iter()
        .find(|suggestion| suggestion.fix == name);
    let suggestion = found.ok_or_else(|| {
        No::new(
            format!("There is no suggestion called {name}"),
            "Send check to list them",
        )
    })?;
    Ok(apply(workflow, suggestion))
}

#[cfg(test)]
pub mod tests {
    use std::{
        path::{Path, PathBuf},
        time::Duration,
    };

    use plugin_kit::{By, Event, Kind, to_json};

    use super::*;
    use crate::{
        cards::CardType,
        steps::{Call, Health, Outcome, Steps},
        store::Store,
        testing::temp_dir,
    };

    /// A server on which every step works at once, and gives back its input. Only checks fail.
    struct Quick;
    impl Steps for Quick {
        fn missing(&self, card: &CardType) -> Option<String> {
            (card.name == "render").then(|| "needs Blender".into())
        }
        fn run(&self, call: &Call) -> Outcome {
            if call.card.kind == "check" {
                return Outcome::Failed("no answer".into());
            }
            Outcome::Done(call.input.clone())
        }
        fn stop(&self, _: &str) {}
        fn health(&self, _: &str) -> Option<Health> {
            None
        }
    }

    pub struct Bench {
        pub plugin: Plugin,
        /// The number of the event before the first one.
        start: u64,
        home: PathBuf,
    }

    pub fn bench() -> Bench {
        open(&temp_dir())
    }

    fn open(home: &Path) -> Bench {
        let events = Arc::new(Events::default());
        let start = events.wait(0, Duration::ZERO)[0].seq;
        let engine_events = events.clone();
        let tell = Box::new(move |kind: &str, data| engine_events.push(kind, data));
        let store = Store::open(&home.join("a.db")).unwrap();
        let engine = Engine::new(store, Arc::new(Quick), tell).unwrap();
        let plugin = Plugin::new(Files::new(home), engine, events);
        Bench {
            plugin,
            start,
            home: home.into(),
        }
    }

    pub fn caller(kind: Kind, name: &str) -> Caller {
        let by = By {
            kind,
            name: name.into(),
        };
        Caller {
            user: "alex".into(),
            by,
            via: None,
        }
    }

    impl Bench {
        pub fn ask(&self, request: Value) -> Value {
            to_json(self.plugin.answer(&caller(Kind::Person, "alex"), request))
        }
        pub fn events(&self) -> Vec<Event> {
            self.plugin.events.wait(self.start, Duration::ZERO)
        }
        fn good(&self, request: Value) -> Value {
            let answer = self.ask(request);
            assert_eq!(answer["ok"], true, "{answer}");
            answer
        }
        /// Asks for a run until it is in this state.
        pub fn wait(&self, run: &Value, state: &str) -> Value {
            for _ in 0..1000 {
                let answer = self.good(json!({ "status": { "run": run } }));
                if answer["run"]["state"] == state {
                    return answer["run"].clone();
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            panic!("the run never was {state}")
        }
    }

    /// alex, on the dashboard of the server "box".
    fn afar(allow: bool) -> Caller {
        let via = plugin_kit::Via {
            server: "box".into(),
            allow,
        };
        Caller {
            via: Some(via),
            ..caller(Kind::Person, "alex")
        }
    }

    impl Bench {
        fn ask_afar(&self, allow: bool, request: Value) -> Value {
            to_json(self.plugin.answer(&afar(allow), request))
        }
    }

    #[test]
    fn a_run_from_another_server_asks_before_each_change() {
        let b = bench();
        assert!(b.plugin.is_open_to_other_servers());
        let text = "name: Two\ncards:\n  - {id: l, type: logs, runs_on: web, to: a}\n  \
            - {id: a, type: command, settings: {command: ls}, to: b}\n  \
            - {id: b, type: restart, runs_on: web}\n";
        let made = b.ask_afar(false, json!({ "do": "create", "text": text }));
        let (id, version) = (&made["id"], &made["version"]);
        let started = b.ask_afar(false, json!({ "do": "run", "id": id, "version": version }));
        let run = &started["run"]["id"];
        let now = b.wait(run, "needs_you");
        assert_eq!(now["by"], "alex from box");
        assert_eq!(now["steps"]["l"]["state"], "done", "looking needs no yes");
        assert_eq!(now["steps"]["a"]["state"], "asks_first");
        let status = b.ask_afar(
            false,
            json!({ "command": { "text": "status", "open": id } }),
        );
        assert_eq!(status["waiting_on"]["asks_first"], true, "{status}");

        let yes = |card: &str| json!({ "do": "answer", "id": id, "run": run, "card": card, "answer": "allow" });
        let refused = b.ask_afar(false, yes("a"));
        assert_eq!(refused["ok"], false, "{refused}");
        let approve =
            json!({ "do": "answer", "id": id, "run": run, "card": "a", "answer": "approve" });
        assert_eq!(b.ask_afar(true, approve)["ok"], false);
        assert_eq!(
            b.wait(run, "needs_you")["steps"]["a"]["state"],
            "asks_first"
        );
        assert_eq!(b.ask_afar(true, yes("a"))["ok"], true);
        // One yes is for one step.
        for _ in 0..1000 {
            if b.wait(run, "needs_you")["steps"]["b"]["state"] == "asks_first" {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        // On this server, a person can always say yes.
        assert_eq!(b.good(yes("b"))["ok"], true);
        assert_eq!(b.wait(run, "done")["steps"]["b"]["state"], "done");
    }

    #[test]
    fn an_answer_from_another_server_allows_nothing_that_follows() {
        let b = bench();
        let made = b.good(json!({ "do": "create", "text": TEXT }));
        let (id, version) = (&made["id"], &made["version"]);
        let start =
            || b.good(json!({ "do": "run", "id": id, "version": version }))["run"]["id"].clone();
        let answer = |run: &Value, card: &str, what: &str| json!({ "do": "answer", "id": id, "run": run, "card": card, "answer": what });
        let run = start();
        b.wait(&run, "needs_you");
        assert_eq!(b.ask_afar(true, answer(&run, "p", "approve"))["ok"], true);
        assert_eq!(
            b.wait(&run, "needs_you")["steps"]["c"]["state"],
            "asks_first"
        );
        assert_eq!(b.ask_afar(false, answer(&run, "c", "decline"))["ok"], true);
        b.wait(&run, "stopped");

        // Nor does going on with one that ended.
        let retry = json!({ "do": "retry", "id": id, "run": run });
        assert_eq!(b.ask_afar(true, retry)["ok"], true);
        assert_eq!(
            b.wait(&run, "needs_you")["steps"]["c"]["state"],
            "asks_first"
        );
        assert_eq!(
            b.ask_afar(true, json!({ "do": "stop", "id": id, "run": run }))["ok"],
            true
        );
        assert_eq!(b.wait(&run, "stopped")["steps"]["c"]["state"], "stopped");

        // One of this server that nobody else touched does not ask.
        let run = start();
        b.wait(&run, "needs_you");
        b.good(answer(&run, "p", "approve"));
        b.wait(&run, "done");
    }

    #[test]
    fn a_refused_answer_from_another_server_changes_nothing() {
        let b = bench();
        let made = b.good(json!({ "do": "create", "text": TEXT }));
        let (id, version) = (&made["id"], &made["version"]);
        let run = b.good(json!({ "do": "run", "id": id, "version": version }))["run"]["id"].clone();
        b.wait(&run, "needs_you");
        let answer = |card: &str| json!({ "do": "answer", "id": id, "run": run, "card": card, "answer": "approve" });
        assert_eq!(b.ask_afar(true, answer("c"))["ok"], false);
        let retry = json!({ "do": "retry", "id": id, "run": run });
        assert_eq!(b.ask_afar(true, retry)["ok"], false);
        // So nothing asks again after the yes of this server
        b.good(answer("p"));
        b.wait(&run, "done");
    }

    #[test]
    fn going_on_from_another_server_asks_also_if_nobody_there_was_part_of_it() {
        let b = bench();
        let made = b.good(json!({ "do": "create", "text": TEXT }));
        let (id, version) = (&made["id"], &made["version"]);
        let run = b.good(json!({ "do": "run", "id": id, "version": version }))["run"]["id"].clone();
        b.wait(&run, "needs_you");
        let answer = |what: &str| json!({ "do": "answer", "id": id, "run": run, "card": "p", "answer": what });
        b.good(answer("decline"));
        b.wait(&run, "stopped");
        let retry = json!({ "do": "retry", "id": id, "run": run });
        assert_eq!(b.ask_afar(true, retry)["ok"], true);
        b.wait(&run, "needs_you");
        // Also after a yes to the approval on this server
        b.good(answer("approve"));
        for _ in 0..1000 {
            if b.wait(&run, "needs_you")["steps"]["c"]["state"] == "asks_first" {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("it never asked");
    }

    #[test]
    fn a_running_workflow_is_not_deleted() {
        let b = bench();
        let made = b.good(json!({ "do": "create", "text": TEXT }));
        let (id, version) = (&made["id"], &made["version"]);
        let run = b.good(json!({ "do": "run", "id": id, "version": version }))["run"]["id"].clone();
        b.wait(&run, "needs_you");
        let delete = json!({ "do": "delete", "id": id });
        assert_eq!(b.ask(delete.clone())["error"], "This workflow is running.");
        b.good(json!({ "open": { "id": id } }));
        // Another one is not held up by that
        let other = b.good(json!({ "do": "create", "text": TEXT }));
        b.good(json!({ "do": "delete", "id": other["id"] }));
        b.good(json!({ "do": "stop", "id": id, "run": run }));
        b.wait(&run, "stopped");
        b.good(delete);
    }

    #[test]
    fn a_repeated_request_makes_no_second_file() {
        let b = bench();
        let make =
            |once: &str, text: &str| b.good(json!({ "do": "create", "once": once, "text": text }));
        let one = make("x", TEXT);
        // The page may have gone on meanwhile
        let newer = TEXT.replace("Clean up", "Tidy up");
        let again = make("x", &newer);
        assert_eq!(again["id"], one["id"]);
        assert!(again["text"].as_str().unwrap().contains("Tidy up"));
        assert_ne!(make("y", TEXT)["id"], one["id"]);
        // It never writes over what someone else changed
        b.good(json!({ "do": "save", "id": one["id"], "version": again["version"], "text": TEXT }));
        assert_ne!(make("x", &newer)["id"], one["id"]);
        // The oldest are forgotten
        for n in 0..MOST_MADE {
            let made = make(&n.to_string(), TEXT);
            b.good(json!({ "do": "delete", "id": made["id"] }));
        }
        assert_eq!(b.plugin.made.lock().unwrap().len(), MOST_MADE);
    }

    #[test]
    fn a_schedule_that_changes_something_is_only_turned_on_here() {
        let b = bench();
        let made = b.good(json!({ "do": "create", "text": TEXT }));
        let on = json!({ "do": "turn_on", "id": made["id"], "version": made["version"] });
        let refused = b.ask_afar(true, on.clone());
        assert!(
            refused["error"].as_str().unwrap().contains("\"Clean up\""),
            "{refused}"
        );
        assert_eq!(b.good(on)["on"], "this");
        let off = json!({ "do": "turn_off", "id": made["id"] });
        assert_eq!(b.ask_afar(false, off)["on"], Value::Null);

        let looks = TEXT.replace(
            "command, name: Clean up, settings: {command: ls}",
            "logs, runs_on: web",
        );
        let made = b.good(json!({ "do": "create", "text": looks }));
        let on = json!({ "do": "turn_on", "id": made["id"], "version": made["version"] });
        assert_eq!(b.ask_afar(false, on)["on"], "this");
    }

    const TEXT: &str = "\
name: Nightly
cards:
  - {id: s, type: sched, name: Every night, settings: {time: \"03:00\"}, to: p}
  - {id: p, type: approve, name: Allow it, to: c}
  - {id: c, type: command, name: Clean up, settings: {command: ls}}
";

    #[test]
    fn the_tile_shows_who_waits_first() {
        let b = bench();
        let start = |name: &str| {
            let text = format!("name: {name}\ncards:\n  - {{type: approve, name: Allow it}}\n");
            let made = b.good(json!({ "do": "create", "text": text }));
            json!({ "do": "run", "id": made["id"], "version": made["version"] })
        };
        let (one, two) = (start("One"), start("Two"));
        let first = b.good(one.clone())["run"]["id"].clone();
        b.wait(&first, "needs_you");
        assert_eq!(b.good(one)["run"]["state"], "queued");
        let last = b.good(two)["run"]["id"].clone();
        b.wait(&last, "needs_you");

        let tile = |only: &str| {
            let tile = b.good(json!({ "tile": "state", "settings": { "workflow": only } }));
            let title = |one: &Value| format!("{} {}", one["title"], one["status"]);
            let more = tile["tasks"].as_array().cloned().unwrap_or_default();
            let all: Vec<_> = std::iter::once(&tile).chain(&more).map(title).collect();
            all.join(", ").replace('"', "")
        };
        assert_eq!(tile(""), "One blocked, Two blocked, One queued");
        assert_eq!(tile("ONE"), "One blocked, One queued", "by its name");
        assert_eq!(tile("two"), "Two blocked", "by its file");
        assert_eq!(tile("three"), "null null");
    }

    #[test]
    fn a_workflow_from_first_to_last() {
        let b = bench();
        let list = b.good(json!({ "list": {} }));
        assert_eq!(
            (&list["user"], &list["files"]),
            (&json!("alex"), &json!([]))
        );
        let render = list["types"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "render");
        assert_eq!(render.unwrap()["missing"], "needs Blender");
        assert_eq!(list["controls"][0]["name"], "Token budget");

        let made = b.good(json!({ "do": "create", "text": TEXT }));
        assert_eq!(
            (&made["id"], &made["on"], &made["runs"]),
            (&json!("nightly"), &json!(null), &json!([]))
        );
        assert!(
            made["workflow"]["cards"][0]["at"].is_array(),
            "every card has a place"
        );
        assert_eq!(made["advice"]["suggestions"][0]["fix"], "snap:c");
        assert_eq!(made["obstacles"], json!([]));

        let run = b.good(json!({ "do": "run", "id": "nightly", "version": made["version"] }));
        let run = &run["run"]["id"];
        b.wait(run, "needs_you");
        assert_eq!(
            b.good(json!({ "list": {} }))["files"][0]["run"],
            "needs_you"
        );
        let tile = b.good(json!({ "tile": "state", "settings": {} }));
        assert_eq!(
            (&tile["status"], &tile["progress"]),
            (&json!("blocked"), &json!(0))
        );
        assert_eq!(tile["text"], "Needs you: Allow it");
        assert_eq!(
            (&tile["title"], &tile["open"]),
            (&json!("Nightly"), &json!("nightly"))
        );
        b.good(json!({ "do": "answer", "id": "nightly", "run": run, "card": "p", "answer": "approve" }));
        let done = b.wait(run, "done");
        assert_eq!(done["steps"]["c"]["result"], "Approved by alex");
        assert_eq!(
            b.good(json!({ "tile": "state" }))["text"],
            "No workflow is running"
        );
        assert_eq!(
            b.good(json!({ "open": { "id": "nightly" } }))["runs"][0]["state"],
            "done"
        );

        let on = b.good(json!({ "do": "turn_on", "id": "nightly", "version": made["version"] }));
        assert_eq!(on["on"], "this");
        let text = TEXT.replace("Nightly", "Daily");
        let save =
            json!({ "do": "save", "id": "nightly", "version": made["version"], "text": text });
        let saved = b.good(save.clone());
        assert_eq!(
            (&saved["name"], &saved["on"]),
            (&json!("Daily"), &json!("older"))
        );
        let again = b.ask(save);
        assert_eq!(
            (&again["ok"], &again["field"]),
            (&json!(false), &json!("version"))
        );
        let old = b.ask(json!({ "do": "run", "id": "nightly", "version": made["version"] }));
        assert_eq!(
            old["field"], "version",
            "never run what the person does not see"
        );
        assert_eq!(
            b.good(json!({ "do": "turn_off", "id": "nightly" }))["on"],
            json!(null)
        );

        let kept = b.good(json!({ "do": "delete", "id": "nightly" }));
        assert!(kept["kept"].as_str().unwrap().ends_with(".yaml"));
        assert_eq!(b.ask(json!({ "open": { "id": "nightly" } }))["ok"], false);
        let files = b
            .events()
            .iter()
            .filter(|event| event.kind == "file")
            .count();
        assert_eq!(files, 3);
    }

    #[test]
    fn a_run_can_be_stopped_and_go_on() {
        let b = bench();
        let made = b.good(json!({ "do": "create", "text": TEXT }));
        let run =
            b.good(json!({ "do": "run", "id": "nightly", "version": made["version"] }))["run"]["id"].clone();
        let stopped = b.good(json!({ "do": "stop", "id": "nightly", "run": run }));
        assert_eq!(stopped["run"]["state"], "stopped");
        assert_eq!(
            b.good(json!({ "do": "retry", "id": "nightly", "run": run }))["run"]["state"],
            "needs_you"
        );
        assert_eq!(
            b.ask(json!({ "status": { "run": 99 } }))["error"],
            "There is no such run."
        );
    }

    #[test]
    fn drafts_are_checked_and_changed_without_saving() {
        let b = bench();
        let draft = b.good(json!({ "draft": { "text": TEXT } }));
        assert_eq!(draft["text"], TEXT, "only looking changes nothing");
        let mut wanted = draft["workflow"].clone();
        wanted["name"] = "Other".into();
        let text = TEXT.replace('{', "{ ") + "# The end\n";
        let changed = b.good(json!({ "draft": { "text": text, "workflow": wanted } }));
        assert!(
            changed["text"]
                .as_str()
                .unwrap()
                .starts_with("name: Other\n")
        );
        assert!(changed["text"].as_str().unwrap().ends_with("# The end\n"));
        let fixed = b.good(json!({ "draft": { "text": TEXT, "fix": "snap:c" } }));
        assert_eq!(
            fixed["changed"],
            json!(["take-a-snapshot", "restore-point"])
        );
        assert!(fixed["text"].as_str().unwrap().contains("type: snapshot"));
        assert_eq!(
            b.ask(json!({ "draft": { "text": TEXT, "fix": "x" } }))["ok"],
            false
        );
        let tidy = b.good(json!({ "draft": { "text": TEXT, "tidy": true } }));
        assert!(tidy["text"].as_str().unwrap().contains("at: ["));
        let new = b.good(json!({ "draft": { "text": "", "workflow": { "name": "A" } } }));
        assert_eq!(new["text"], "name: A\ncards: []\n");
        let wrong = b.ask(json!({ "draft": { "text": "name: A\ncards: 5\n" } }));
        assert_eq!(wrong["problem"]["line"], 2);
        assert_eq!(b.plugin.files.ids().unwrap().len(), 0);
        // The same in one step, for a page that saves
        let made = b.good(json!({ "do": "create", "text": "", "workflow": { "name": "A" } }));
        assert_eq!(made["text"], new["text"]);
        let save = json!({ "do": "save", "id": "a", "version": made["version"],
            "text": "name: A # mine\n", "workflow": { "name": "B" } });
        assert_eq!(b.good(save)["text"], "name: B # mine\n");
    }

    #[test]
    fn a_file_with_a_mistake_opens_with_its_text() {
        let b = bench();
        let made = b.good(json!({ "do": "create", "text": TEXT }));
        let folder = b.home.join(".config/mainlib/workflows");
        std::fs::write(folder.join("nightly.yaml"), "name: A\ncards: 5\n").unwrap();
        let view = b.good(json!({ "open": { "id": "nightly" } }));
        assert_eq!(
            (&view["problem"]["line"], &view["name"]),
            (&json!(2), &json!("nightly"))
        );
        assert_eq!(view["workflow"], json!(null));
        assert_ne!(view["version"], made["version"]);
        let run = b.ask(json!({ "do": "run", "id": "nightly", "version": view["version"] }));
        assert!(run["error"].as_str().unwrap().contains("ine 2"), "{run}");
    }

    #[test]
    fn odd_requests_are_refused() {
        let b = bench();
        for request in [
            json!({}),
            json!({ "do": "fly" }),
            json!({ "list": {}, "as": "root" }),
            json!(5),
        ] {
            assert_eq!(b.ask(request)["ok"], false);
        }
        let agent = caller(Kind::Agent, "Ops");
        for request in [
            json!({ "do": "answer", "id": "nightly", "run": 1, "card": "p", "answer": "approve" }),
            json!({ "do": "turn_on", "id": "a", "version": "" }),
        ] {
            assert_eq!(
                b.plugin.answer(&agent, request).unwrap_err().error,
                "Agents send commands."
            );
        }
        let obstacles =
            b.good(json!({ "do": "create", "text": "name: A\ncards: [{type: render}]\n" }));
        let run = b.ask(json!({ "do": "run", "id": "a", "version": obstacles["version"] }));
        assert_eq!(run["hint"], "Render: needs Blender");
    }
}

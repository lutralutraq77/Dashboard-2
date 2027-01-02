//! The projects, their chats, and everything that changes them. Requests come from api.rs. What
//! takes long runs in a thread and tells the page with events.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fs,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{ChildStderr, ChildStdin, ChildStdout},
    sync::{Arc, Mutex, MutexGuard, mpsc::Sender},
    thread,
    time::{Duration, Instant},
};

use plugin_kit::{Caller, Events, Refusal};
use serde_json::{Value, json};

use crate::{
    chat::{self, Heard, Question},
    desk::Desk,
    files::{Files, load, now, save},
    folders,
    found::Making,
    github::Sync,
    options::{Models, With},
    outside::{Outside, Running, Stopper, reason, writer},
    past,
    planning::{self, Permission},
    record::{Choice, Entry, Project, cut, new_id},
    settings::{
        LINE, LONG, MESSAGE, PROGRAM, RESEARCH, SHORT, TO_CLOSE, TO_END, TO_SYNC, TOOL_TEXT,
    },
    shell::Shell,
    sites,
    uploads::{self, Uploads},
};

pub type Done = Result<Value, Refusal>;

/// A chat whose box is open.
struct Chat {
    /// What is said to Claude goes through here, so that nobody waits for a box that does not read.
    input: Option<Sender<String>>,
    stopper: Stopper,
    /// Claude is busy with a message.
    working: bool,
    /// The person ended it, so whatever it says about that is no news.
    ending: bool,
    /// The person stopped this turn, so its end is no trouble.
    stopped: bool,
    /// The number of the entry that is being written.
    writing: Option<usize>,
    /// Questions that wait, by the number of their entry.
    asks: HashMap<usize, Question>,
    /// Plans and questions that wait, in the same way.
    waits: HashMap<usize, Permission>,
    /// Helpers that work on after Claude's turn.
    behind: Vec<String>,
    /// The models that were asked for and not answered yet, after the one that is in use.
    models: Vec<Wanted>,
}

/// A model that a running Claude was asked to use.
#[derive(Default)]
struct Wanted {
    model: String,
    /// The effort that was chosen before, when this model does not know it.
    lost: String,
}

impl Wanted {
    fn new(model: &str) -> Self {
        Self {
            model: model.into(),
            lost: String::new(),
        }
    }
}

impl Chat {
    fn send(&mut self, line: &str) -> bool {
        let input = self.input.as_ref();
        input.is_some_and(|input| input.send(format!("{line}\n")).is_ok())
    }

    /// Claude cannot go on before the person has answered.
    fn asks_something(&self) -> bool {
        !self.asks.is_empty() || !self.waits.is_empty()
    }
}

/// What this program is doing apart from the chats. One thing at a time.
#[derive(Default)]
struct Work {
    /// `build`, `update`, `tools`, `copy`, `move`, `login` or `uninstall`. Empty: nothing.
    kind: &'static str,
    /// The name of the project that is copied.
    name: String,
    step: u8,
    /// Where to sign in.
    link: Option<String>,
    /// Takes the code.
    input: Option<ChildStdin>,
    stopper: Option<Stopper>,
    /// The person gave up, so there is nothing to complain about.
    cancelled: bool,
}

#[derive(Default)]
pub(crate) struct State {
    projects: Vec<Project>,
    chats: HashMap<String, Chat>,
    /// Chats that are on their way.
    starting: HashSet<String>,
    shells: HashMap<String, Shell>,
    /// What is being sent or fetched, or was last.
    pub(crate) syncs: HashMap<String, Sync>,
    /// Boxes that show files and changes. They close by themselves.
    pub(crate) desks: HashMap<String, Arc<Desk>>,
    /// What ai-box said about this server. Null until it was asked.
    ability: Value,
    work: Work,
    /// What went wrong with the last work, until the next one.
    failed: Option<(&'static str, String)>,
    /// What Claude Code said it knows.
    models: Models,
}

impl State {
    pub(crate) fn project(&mut self, id: &str) -> Result<&mut Project, Refusal> {
        let found = self.projects.iter_mut().find(|project| project.id == id);
        found.ok_or_else(|| Refusal::new("There is no such project.").field("id"))
    }

    /// Says something to the Claude of a project, if one runs.
    pub(crate) fn send(&mut self, id: &str, line: &str) -> bool {
        self.chats.get_mut(id).is_some_and(|chat| chat.send(line))
    }

    pub(crate) fn has(&self, path: &Path) -> bool {
        self.projects.iter().any(|project| project.path == path)
    }

    /// The folder that holds all projects, if ai-box said so.
    pub(crate) fn space(&self) -> Option<PathBuf> {
        self.ability["projects"].as_str().map(PathBuf::from)
    }

    pub(crate) fn is_working(&self) -> bool {
        !self.work.kind.is_empty()
    }

    /// Whether a folder has to be copied before a box can use it.
    fn is_outside(&self, path: &Path) -> bool {
        self.space().is_some_and(|space| !path.starts_with(space))
    }

    /// Whether anything of this project holds a box open.
    pub(crate) fn is_open(&self, id: &str) -> bool {
        self.chats.contains_key(id) || self.starting.contains(id) || self.shells.contains_key(id)
    }
}

pub struct Boxes {
    pub files: Files,
    pub events: Events,
    outside: Outside,
    state: Mutex<State>,
    /// Two changes of one list would undo each other.
    sites: Mutex<()>,
    uploads: Mutex<Uploads>,
    pub(crate) making: Making,
}

fn not_running() -> Refusal {
    Refusal::new("No chat is running in this project.")
        .hint("Start a new chat, or go on with the last one.")
        .code("not_running")
}

/// Only people decide about the walls of a box.
pub fn only_people(caller: &Caller, what: &str) -> Result<(), Refusal> {
    match caller.is_person() {
        true => Ok(()),
        false => Err(Refusal::new(format!("Only a person can {what}."))
            .hint("Ask them to do it on the AI Box page.")
            .code("only_people")),
    }
}

impl Boxes {
    pub fn open(files: Files, outside: Outside) -> Arc<Self> {
        let saved = fs::read_dir(files.projects())
            .into_iter()
            .flatten()
            .flatten();
        let saved = saved.map(|entry| entry.path());
        let saved = saved.filter(|file| file.extension().is_some_and(|end| end == "json"));
        let mut projects: Vec<Project> = saved.filter_map(|file| load(&file)).collect();
        projects.sort_by_key(|project| project.added);
        for project in &mut projects {
            // Its box closed together with this program
            close_questions(project);
        }
        let state = State {
            projects,
            models: load(&files.models()).unwrap_or_default(),
            ..State::default()
        };
        Arc::new(Self {
            files,
            events: Events::default(),
            outside,
            state: Mutex::new(state),
            sites: Mutex::new(()),
            uploads: Mutex::default(),
            making: Making::default(),
        })
    }

    pub(crate) fn outside(&self) -> &Outside {
        &self.outside
    }

    /// The person's own git. See `Outside::git`.
    pub(crate) fn git(&self, folder: &Path, args: &[&str]) -> Result<String, String> {
        self.outside
            .git(&self.files.home, folder, "none", args, TO_SYNC)
    }

    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        // A request that crashed must not take the others along
        self.state
            .lock()
            .unwrap_or_else(|broken| broken.into_inner())
    }

    /// The files that wait for their message.
    pub fn uploads(&self) -> MutexGuard<'_, Uploads> {
        self.uploads
            .lock()
            .unwrap_or_else(|broken| broken.into_inner())
    }

    // What the page shows

    pub fn all(&self) -> Value {
        let state = self.state();
        let projects = state.projects.iter().map(|project| {
            let mut all = summary(&state, project);
            // The event `cleared` says when these change
            all["past"] = json!(project.past);
            all
        });
        let projects: Vec<_> = projects.collect();
        json!({ "projects": projects, "server": self.server(&state) })
    }

    fn server(&self, state: &State) -> Value {
        let failed = state.failed.as_ref();
        json!({
            "known": !state.ability.is_null(),
            "installed": self.outside.is_installed(),
            "ability": state.ability,
            "work": { "kind": state.work.kind, "name": state.work.name, "step": state.work.step, "link": state.work.link },
            "failed": failed.map(|(kind, text)| json!({ "kind": kind, "text": text })),
            "home": self.files.home,
            "models": state.models,
        })
    }

    pub fn chat(&self, id: &str) -> Done {
        let mut state = self.state();
        let project = state.project(id)?;
        let (from, entries) = project.newest();
        Ok(
            json!({ "from": from, "entries": entries, "skills": project.skills,
            "past": project.past }),
        )
    }

    fn tell_server(&self) {
        let server = self.server(&self.state());
        self.events.push("server", server);
    }

    pub(crate) fn tell(&self, state: &State, id: &str) {
        if let Some(project) = state.projects.iter().find(|project| project.id == id) {
            self.events.push("project", summary(state, project));
        }
    }

    pub(crate) fn save(&self, project: &Project) {
        if let Err(error) = save(&self.files.project(&project.id), project) {
            eprintln!("{}: {error}", project.id);
        }
    }

    /// Adds an entry to a chat, for the page and for later.
    fn add(&self, state: &mut State, id: &str, entry: Entry) -> usize {
        let Ok(project) = state.project(id) else {
            return 0;
        };
        let n = project.add(entry);
        project.used = now();
        self.save(project);
        self.show(state, id, n);
        n
    }

    fn show(&self, state: &mut State, id: &str, n: usize) {
        if let Some(entry) = state.project(id).ok().and_then(|project| project.entry(n)) {
            let entry = json!(entry);
            self.events
                .push("entry", json!({ "id": id, "n": n, "entry": entry }));
        }
    }

    // What ai-box says

    /// Asks ai-box how things are, and tells the page.
    pub fn check(&self) {
        let ability = self.ability();
        self.now_able(&mut self.state(), ability);
        self.tell_server();
    }

    /// Keeps the answer. Which projects are outside the space can change with it.
    fn now_able(&self, state: &mut State, ability: Value) {
        let before = state.space();
        state.ability = ability;
        if state.space() != before {
            for project in &state.projects {
                self.tell(state, &project.id);
            }
        }
    }

    fn ability(&self) -> Value {
        let trouble =
            |kind: &str, text: &str| json!({ "problems": [{ "kind": kind, "text": text }] });
        if !self.outside.is_installed() {
            return trouble("missing", "ai-box is not installed on this server.");
        }
        if self.outside.needs_manager() {
            return trouble(
                "manager",
                "Podman needs the service manager of your user, which does not run.",
            );
        }
        let said = match self.ask(&self.files.home, &["program", "state"], "") {
            Ok(said) => said,
            Err(refusal) => {
                return trouble(refusal.code.as_deref().unwrap_or("broken"), &refusal.error);
            }
        };
        let state = serde_json::from_str::<Value>(&said).unwrap_or_default();
        match state["program"].as_u64() {
            Some(PROGRAM) => state,
            _ => trouble(
                "version",
                "This ai-box and this plugin do not fit together.",
            ),
        }
    }

    /// One short question. Says what ai-box printed.
    fn ask(&self, folder: &Path, args: &[&str], input: &str) -> Result<String, Refusal> {
        let said = self
            .outside
            .ask(folder, args, input, SHORT)
            .map_err(Refusal::new)?;
        match said.good {
            true => Ok(said.out),
            // An older one prints its help for a word it does not know
            false if said.err.contains("Unknown command") => {
                Err(Refusal::new("This ai-box is too old for this plugin.")
                    .hint("Install the newest one.")
                    .code("outdated"))
            }
            false => Err(Refusal::new(said.reason())),
        }
    }

    pub(crate) fn path(&self, id: &str) -> Result<PathBuf, Refusal> {
        Ok(self.state().project(id)?.path.clone())
    }

    pub(crate) fn look_at(&self, folder: &Path) -> Done {
        let said = self.ask(folder, &["program", "look"], "")?;
        let look: Value = serde_json::from_str(&said)
            .map_err(|_| Refusal::new("The answer of ai-box could not be read."))?;
        match look["problem"].is_null() {
            true => Ok(look),
            false => {
                let words = look["problem"]["kind"].as_str().and_then(folders::in_words);
                let own = look["problem"]["text"].as_str().unwrap_or_default();
                Err(Refusal::new(words.unwrap_or(own)).field("path"))
            }
        }
    }

    /// What Claude can see and reach in a project, and what it tried.
    pub fn look(&self, id: &str) -> Done {
        let mut look = self.look_at(&self.path(id)?)?;
        self.keep_git(id, &look);
        look["reach"] = sites::sorted(&listed(&look["sites"]));
        let state = self.state();
        // Somebody typed ai-box in a terminal
        look["elsewhere"] =
            json!(look["running"] == true && !state.is_open(id) && !state.desks.contains_key(id));
        Ok(look)
    }

    fn keep_git(&self, id: &str, look: &Value) {
        let git: Vec<String> = listed(&look["git_changed"]).into_iter().collect();
        let mut state = self.state();
        let Ok(project) = state.project(id) else {
            return;
        };
        if project.git != git {
            project.git = git;
            self.save(project);
            self.tell(&state, id);
        }
    }

    // Projects

    pub fn folders(&self, path: &str) -> Done {
        let space = self.state().space();
        folders::list(&self.files.home, space.as_deref(), path)
    }

    /// Puts a folder on the list. One that is outside the space of AI Box is copied into it first,
    /// which can take a while: the page hears when it is done.
    pub fn add_project(self: &Arc<Self>, path: &str) -> Done {
        let path = folders::real(&self.files.home, path)?;
        if let Some(why) = folders::too_much(&self.files.home, &path) {
            return Err(Refusal::new(why).field("path"));
        }
        if !self.state().is_outside(&path) {
            return self.add_folder(path);
        }
        if self.state().has(&path) {
            return Err(on_the_list());
        }
        self.copy_in(path, |this, new| {
            this.add_folder(new.clone()).map_err(|refusal| {
                let place = new.display();
                Refusal::new(format!(
                    "{} The copy is in {place}, and you can add it from there.",
                    refusal.error
                ))
            })
        })
    }

    /// The empty folder of a new project, in the space of AI Box.
    pub(crate) fn new_folder(&self, name: &str) -> Result<PathBuf, Refusal> {
        let name = name.trim();
        // ai-box has the last word about names, but must not take one for an option
        if name.is_empty() || name.starts_with('-') {
            return Err(Refusal::new("Give the project a name.").field("name"));
        }
        let mut making = self.making.lock();
        let said = self.ask(&self.files.home, &["program", "new", name], "");
        let path = placed(&said.map_err(|refusal| refusal.field("name"))?)?;
        making.insert(path.clone());
        Ok(path)
    }

    /// Copies a project that was on the list before AI Box had a space. Its chats come along, and its
    /// old folder stays.
    pub fn move_in(self: &Arc<Self>, id: &str) -> Done {
        let path = {
            let mut state = self.state();
            if state.is_open(id) {
                return Err(must_be_quiet());
            }
            state.project(id)?.path.clone()
        };
        if !self.state().is_outside(&path) {
            return Err(Refusal::new(
                "This project is in the space of AI Box already.",
            ));
        }
        let id = id.to_string();
        self.copy_in(path, move |this, new| {
            let mut state = this.state();
            let project = state.project(&id)?;
            project.path = new;
            this.save(project);
            this.tell(&state, &id);
            Ok(json!({}))
        })
    }

    fn copy_in(
        self: &Arc<Self>,
        path: PathBuf,
        then: impl FnOnce(&Self, PathBuf) -> Done + Send + 'static,
    ) -> Done {
        self.begin_work("move")?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        self.state().work.name = name.into_owned();
        self.tell_server();
        let this = self.clone();
        thread::spawn(move || {
            let said = this.outside.ask(&path, &["program", "move"], "", LONG);
            let result = said.and_then(|said| match said.good {
                true => placed(&said.out)
                    .and_then(|new| then(&this, new))
                    .map(|_| ())
                    .map_err(|refusal| refusal.error),
                false => Err(said.reason()),
            });
            this.end_work(result);
        });
        Ok(json!({ "copying": true }))
    }

    pub(crate) fn add_folder(&self, path: PathBuf) -> Done {
        if self.state().has(&path) {
            return Err(on_the_list());
        }
        let look = self.look_at(&path)?;
        // From now on only what the page shows is open
        let list: String = listed(&look["sites"])
            .iter()
            .map(|site| format!("{site}\n"))
            .collect();
        self.ask(&path, &["program", "sites"], &list)?;

        let mut state = self.state();
        if state.has(&path) {
            return Err(on_the_list());
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let id = new_id(&name, |id| {
            state.projects.iter().any(|project| project.id == id)
        });
        let time = now();
        let project = Project {
            id: id.clone(),
            path,
            added: time,
            used: time,
            session: None,
            chat: Vec::new(),
            first: 0,
            title: String::new(),
            past: Vec::new(),
            next: 0,
            steps: Vec::new(),
            plan: false,
            remote: String::new(),
            git: listed(&look["git_changed"]).into_iter().collect(),
            with: With::default(),
            skills: Vec::new(),
        };
        save(&self.files.project(&id), &project)
            .map_err(|e| Refusal::new(format!("The project could not be saved: {e}.")))?;
        self.remember_off(&project.path, false);
        state.projects.push(project);
        self.tell(&state, &id);
        Ok(json!({ "id": id }))
    }

    /// Takes a project off the list, with its chats and its open sites. Its folder stays.
    pub fn take_off(&self, id: &str) -> Done {
        let path = self.path(id)?;
        let works = self.state().ability["problems"].get(0).is_none();
        // Without its folder, or without ai-box, there is nothing that could be cleaned up
        if path.is_dir() && works {
            self.forget(id)?;
            self.ask(&path, &["program", "sites"], "")?;
        }
        let mut state = self.state();
        if state.is_open(id) {
            return Err(must_be_quiet());
        }
        self.drop_past(state.project(id)?);
        state.syncs.remove(id);
        let _ = fs::remove_dir_all(self.files.git(id));
        fs::remove_file(self.files.project(id))
            .map_err(|e| Refusal::new(format!("The project could not be taken off: {e}.")))?;
        self.remember_off(&path, true);
        state.projects.retain(|project| project.id != id);
        self.events.push("gone", json!({ "id": id }));
        Ok(json!({}))
    }

    /// Deletes what Claude remembers of a project, and what the page shows of it.
    pub fn forget(&self, id: &str) -> Done {
        let path = self.path(id)?;
        if self.state().is_open(id) {
            return Err(must_be_quiet());
        }
        self.close_desk(id);
        // There is nothing to see of one that is outside. `forget` itself stops when a box is open
        let outside = self.state().is_outside(&path);
        if !outside && self.look_at(&path)?["running"] == true {
            return Err(must_be_quiet());
        }
        self.ask(&path, &["forget", "--yes"], "")?;
        let mut state = self.state();
        let project = state.project(id)?;
        project.clear();
        self.drop_past(project);
        self.save(project);
        self.tell_cleared(project, false);
        self.tell(&state, id);
        Ok(json!({}))
    }

    pub fn seen(&self, id: &str) -> Done {
        let path = self.path(id)?;
        self.ask(&path, &["program", "seen"], "")?;
        self.keep_git(id, &Value::Null);
        Ok(json!({}))
    }

    // Sites

    /// Opens and closes sites for every chat of a project, also for the one that runs.
    pub fn change_sites(&self, id: &str, open: &[String], close: &[String]) -> Done {
        let path = self.path(id)?;
        let _one = self
            .sites
            .lock()
            .unwrap_or_else(|broken| broken.into_inner());
        let look = self.look_at(&path)?;
        let new = sites::changed(&listed(&look["sites"]), open, close)?;
        let list: String = new.iter().map(|site| format!("{site}\n")).collect();
        self.ask(&path, &["program", "sites"], &list)?;
        Ok(json!({ "reach": sites::sorted(&new) }))
    }

    /// The person's answer to Claude's question about a site.
    pub fn answer(&self, id: &str, n: usize, choice: Choice) -> Done {
        let over = || Refusal::new("This question is over.").code("over");
        let (path, site, question) = {
            let mut state = self.state();
            let path = state.project(id)?.path.clone();
            // Taken out, so that a second click finds nothing
            let asks = state.chats.get_mut(id).map(|chat| &mut chat.asks);
            let question = asks.and_then(|asks| asks.remove(&n)).ok_or_else(over)?;
            match state.project(id)?.entry(n) {
                Some(Entry::Ask { site, .. }) => (path, site.clone(), question),
                _ => return Err(over()),
            }
        };
        let opened = match choice {
            Choice::No => Ok(json!({})),
            Choice::Once => {
                let once = self.ask(&path, &["program", "once", &site], "");
                once.map(|_| json!({}))
            }
            Choice::Always => self.change_sites(id, std::slice::from_ref(&site), &[]),
        };
        let mut state = self.state();
        if let Err(refusal) = opened {
            // The question goes on waiting
            if let Some(chat) = state.chats.get_mut(id) {
                chat.asks.insert(n, question);
            }
            return Err(refusal);
        }
        let words = match choice {
            Choice::No => format!("The user said no. {site} stays closed. Go on without it."),
            _ => format!("The user opened {site}. Try again."),
        };
        if let Some(chat) = state.chats.get_mut(id) {
            chat.send(&chat::answer(&question, &words));
        }
        if let Ok(project) = state.project(id) {
            if let Some(Entry::Ask { answer, .. }) = project.entry(n) {
                *answer = Some(choice);
            }
            self.save(project);
        }
        self.show(&mut state, id, n);
        self.tell(&state, id);
        Ok(json!({}))
    }

    // Chats

    /// Whether a chat can start, and what to do first if not.
    pub(crate) fn is_ready(&self, state: &State) -> Result<(), Refusal> {
        if let Some(problem) = state.ability["problems"].get(0) {
            let text = problem["text"].as_str().unwrap_or_default();
            return Err(Refusal::new(text).code("problem"));
        }
        let not_yet = |error: &str| Err(Refusal::new(error).code("not_ready"));
        if state.ability["built"] != true {
            return not_yet("The box is not built yet.");
        }
        if state.ability["signed_in"] != true {
            return not_yet("Claude is not signed in yet.");
        }
        match state.work.kind {
            "uninstall" => not_yet("AI Box is being removed."),
            _ => Ok(()),
        }
    }

    /// Opens a box with a new chat, with the last one, or with the earlier one that has the number
    /// `chat`. `over` ends a chat that runs.
    pub fn start(self: &Arc<Self>, id: &str, goes_on: bool, chat: Option<u64>, over: bool) -> Done {
        let old = {
            let mut state = self.state();
            let project = state.project(id)?;
            if chat.is_some_and(|n| project.past.iter().all(|past| past.n != n)) {
                return Err(past::no_such());
            }
            self.is_ready(&state)?;
            if state.starting.contains(id) {
                return Err(Refusal::new("The chat is starting already."));
            }
            if state.chats.contains_key(id) && !over {
                return Err(Refusal::new("A chat is running in this project.")
                    .hint("End it first, or go on in it.")
                    .code("running"));
            }
            state.starting.insert(id.into());
            self.tell(&state, id);
            state.chats.contains_key(id)
        };
        let started = self.open_box(id, goes_on, chat, old);
        let mut state = self.state();
        state.starting.remove(id);
        self.tell(&state, id);
        started.map(|()| json!({}))
    }

    fn open_box(
        self: &Arc<Self>,
        id: &str,
        goes_on: bool,
        earlier: Option<u64>,
        old: bool,
    ) -> Result<(), Refusal> {
        if old {
            self.end(id)?;
            if !self.is_over(id) {
                return Err(Refusal::new("The old chat is still closing.")
                    .hint("Try again in a moment.")
                    .code("running"));
            }
        }
        if let Some(n) = earlier {
            self.bring_back(id, n)?;
        }
        let (path, session) = {
            let mut state = self.state();
            let project = state.project(id)?;
            let session = project.session.clone().filter(|_| goes_on);
            (project.path.clone(), session)
        };
        let look = self.look_at(&path)?;
        if let Some(why) = look["password"].as_str() {
            return Err(Refusal::new(why).code("password"));
        }
        let args = chat::arguments(session.as_deref());
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let mut running = self
            .outside
            .start(&path, &args)
            .map_err(|e| Refusal::new(format!("The box could not be started: {e}.")))?;
        let (out, err) = (running.child.stdout.take(), running.child.stderr.take());
        let mut chat = Chat {
            input: running.input().map(writer),
            stopper: running.stopper(),
            working: false,
            ending: false,
            stopped: false,
            writing: None,
            asks: HashMap::new(),
            waits: HashMap::new(),
            behind: Vec::new(),
            models: vec![Wanted::default()],
        };
        chat.send(&chat::begin());

        let mut state = self.state();
        let project = state.project(id)?;
        for line in project.with.lines() {
            chat.send(&line);
        }
        if project.plan {
            chat.send(&planning::mode(true));
        }
        if !project.with.model.is_empty() {
            chat.models.push(Wanted::new(&project.with.model));
            chat.send(&project.with.model_line(""));
        }
        if !goes_on {
            if let Err(refusal) = self.put_away(project) {
                chat.stopper.stop();
                return Err(refusal);
            }
            self.tell_cleared(project, false);
        }
        project.used = now();
        self.save(project);
        state.chats.insert(id.into(), chat);
        let (this, id) = (self.clone(), id.to_string());
        thread::spawn(move || this.follow(&id, running, out, err));
        Ok(())
    }

    /// Waits a while for the box of a chat to close, and says whether it did.
    fn is_over(&self, id: &str) -> bool {
        let end = Instant::now() + TO_CLOSE;
        while Instant::now() < end {
            if !self.state().chats.contains_key(id) {
                return true;
            }
            thread::sleep(Duration::from_millis(50));
        }
        false
    }

    /// Listens to a chat until its box is closed.
    fn follow(
        &self,
        id: &str,
        mut running: Running,
        out: Option<ChildStdout>,
        err: Option<ChildStderr>,
    ) {
        let err = thread::spawn(move || end_of(err));
        let mut lines = out.map(BufReader::new);
        while let Some(line) = lines.as_mut().and_then(next_line) {
            for heard in chat::hear(&line) {
                self.take(id, heard);
            }
        }
        let code = running.child.wait().ok().and_then(|status| status.code());
        let said = err.join().unwrap_or_default();

        // What git's settings look like now, before the page hears that the chat is over
        let path = self.path(id);
        let look = path.and_then(|path| self.look_at(&path)).ok();
        let mut state = self.state();
        let ending = state.chats.remove(id).is_some_and(|chat| chat.ending);
        if let Ok(project) = state.project(id) {
            for n in close_questions(project) {
                self.show(&mut state, id, n);
            }
        }
        let trouble = match code {
            Some(0) => None,
            Some(96) => Some(
                "Claude was stopped, because a file with secrets was changed on the server and Claude could have \
                 read the new one. To go on where you were, pick Go on."
                    .to_string(),
            ),
            _ if ending => None,
            _ => Some(format!("The box closed. {}", reason(&said))),
        };
        if let Some(text) = trouble {
            self.add(&mut state, id, Entry::Trouble { text });
        }
        if let Ok(project) = state.project(id) {
            self.save(project);
        }
        self.tell(&state, id);
        drop(state);
        if let Some(look) = look {
            self.keep_git(id, &look);
        }
    }

    /// One thing that came out of the box.
    fn take(&self, id: &str, heard: Heard) {
        let mut state = self.state();
        // A message that was sent while Claude worked may get a turn of its own after that
        if matches!(
            heard,
            Heard::Session(_) | Heard::Text(_) | Heard::Tool { .. }
        ) && let Some(chat) = state.chats.get_mut(id)
            && !chat.working
        {
            chat.working = true;
            self.tell(&state, id);
        }
        match heard {
            Heard::Session(session) => {
                if let Ok(project) = state.project(id)
                    && project.session.as_ref() != Some(&session)
                {
                    project.session = Some(session);
                    self.save(project);
                    self.tell(&state, id);
                }
            }
            Heard::Text(more) => self.write(&mut state, id, more, |text| Entry::Claude { text }),
            Heard::Thought(more) => {
                let shown = state.project(id).is_ok_and(|project| project.with.thinking);
                if shown && !more.is_empty() {
                    self.write(&mut state, id, more, |text| Entry::Thought { text });
                }
            }
            Heard::Offers(models, skills) => {
                if let Some(models) = models.filter(|models| *models != state.models) {
                    if let Err(error) = save(&self.files.models(), &models) {
                        eprintln!("The list of models could not be kept: {error}");
                    }
                    state.models = models;
                    self.events.push("server", self.server(&state));
                }
                if let Ok(project) = state.project(id)
                    && project.skills != skills
                {
                    let news = json!({ "id": id, "skills": skills });
                    project.skills = skills;
                    self.save(project);
                    self.events.push("skills", news);
                }
            }
            Heard::Model(answer) => self.hear_model(&mut state, id, answer),
            Heard::Behind(helpers) => {
                if let Some(chat) = state.chats.get_mut(id) {
                    chat.behind = helpers;
                    self.tell(&state, id);
                }
            }
            Heard::BlockEnd => self.finish_writing(&mut state, id),
            Heard::Tool {
                id: tool,
                now,
                then,
            } => {
                self.finish_writing(&mut state, id);
                let entry = Entry::Tool {
                    tool,
                    text: now,
                    then,
                    done: false,
                    failed: false,
                    out: String::new(),
                };
                self.add(&mut state, id, entry);
            }
            Heard::ToolDone {
                id: tool,
                failed: bad,
                text,
            } => {
                let Ok(project) = state.project(id) else {
                    return;
                };
                let first = project.first;
                let found = project
                    .chat
                    .iter_mut()
                    .enumerate()
                    .rev()
                    .find_map(|(n, entry)| match entry {
                        Entry::Tool {
                            tool: t,
                            done,
                            failed,
                            out,
                            ..
                        } if *t == tool && !*done => {
                            (*done, *failed, *out) = (true, bad, text.clone());
                            cut(out, TOOL_TEXT);
                            Some(first + n)
                        }
                        _ => None,
                    });
                if let Some(n) = found {
                    self.show(&mut state, id, n);
                }
            }
            Heard::Reply(line) => {
                state.send(id, &line);
            }
            Heard::Steps(news) => self.hear_steps(&mut state, id, news),
            Heard::Mode(plan) => self.hear_mode(&mut state, id, plan),
            Heard::Wants(tool, wants) => self.hear_wants(&mut state, id, &tool, wants),
            Heard::Ask {
                question,
                site,
                why,
            } => self.hear_question(&mut state, id, question, &site, why),
            Heard::End(problem) => {
                self.finish_writing(&mut state, id);
                let mut stopped = false;
                if let Some(chat) = state.chats.get_mut(id) {
                    chat.working = false;
                    chat.asks.clear();
                    chat.waits.clear();
                    stopped = std::mem::take(&mut chat.stopped) || chat.ending;
                }
                let over = state.project(id).map(close_questions);
                for n in over.unwrap_or_default() {
                    self.show(&mut state, id, n);
                }
                if let Some(text) = problem.filter(|_| !stopped) {
                    self.add(&mut state, id, Entry::Trouble { text });
                }
                if let Ok(project) = state.project(id) {
                    self.save(project);
                }
                self.tell(&state, id);
            }
        }
    }

    /// More words of the entry that is being written, or the first ones of a new entry.
    fn write(&self, state: &mut State, id: &str, more: String, new: fn(String) -> Entry) {
        let writing = state.chats.get(id).and_then(|chat| chat.writing);
        let Some(n) = writing else {
            let n = self.add(state, id, new(more));
            if let Some(chat) = state.chats.get_mut(id) {
                chat.writing = Some(n);
            }
            return;
        };
        let entry = state.project(id).ok().and_then(|project| project.entry(n));
        if let Some(Entry::Claude { text } | Entry::Thought { text }) = entry
            && text.len() < crate::settings::TEXT
        {
            text.push_str(&more);
            let news = json!({ "id": id, "n": n, "more": more });
            self.events.push("more", news);
        }
    }

    /// The answer to a change of the model. After a no, Claude goes on with the one before.
    fn hear_model(&self, state: &mut State, id: &str, answer: Result<(), String>) {
        let Some(chat) = state.chats.get_mut(id) else {
            return;
        };
        // Answers come in the order of the questions
        if chat.models.len() < 2 {
            return;
        }
        let Err(why) = answer else {
            chat.models.remove(0);
            return;
        };
        let Wanted { model, lost } = chat.models.remove(1);
        let before = chat.models[0].model.clone();
        let last = chat.models.len() == 1;
        if let Some(next) = chat.models.get_mut(1)
            && next.lost.is_empty()
        {
            next.lost.clone_from(&lost);
        }
        let Ok(project) = state.project(id) else {
            return;
        };
        if last && project.with.model == model {
            project.with.model = before;
            if !lost.is_empty() {
                project.with.effort = lost;
                let lines = project.with.lines();
                if let Some(chat) = state.chats.get_mut(id) {
                    for line in lines {
                        chat.send(&line);
                    }
                }
            }
        }
        let text = format!("Claude could not change to {model}. {why}");
        self.add(state, id, Entry::Trouble { text });
        self.tell(state, id);
    }

    /// Changes the model, the effort and the other choices for the next messages, also in a chat
    /// that runs.
    pub fn choose(&self, id: &str, request: &Value) -> Done {
        let mut state = self.state();
        let models = state.models.clone();
        let project = state.project(id)?;
        let old = project.with.clone();
        let mut with = old.clone();
        with.change(request, &models).map_err(|field| {
            Refusal::new(format!("That {field} can't be chosen here.")).field(field)
        })?;
        if with == old {
            return Ok(json!({}));
        }
        project.with = with.clone();
        self.save(project);
        if let Some(chat) = state.chats.get_mut(id) {
            let chosen = !request["effort"].is_null();
            if chosen {
                chat.models.iter_mut().for_each(|one| one.lost.clear());
            }
            if with.model != old.model {
                let mut wanted = Wanted::new(&with.model);
                if !chosen && with.effort != old.effort {
                    wanted.lost = old.effort;
                }
                chat.models.push(wanted);
                chat.send(&with.model_line(&models.usual));
            }
            for line in with.lines() {
                chat.send(&line);
            }
        }
        self.tell(&state, id);
        Ok(json!({}))
    }

    fn finish_writing(&self, state: &mut State, id: &str) {
        let written = state.chats.get_mut(id).and_then(|chat| chat.writing.take());
        if written.is_some()
            && let Ok(project) = state.project(id)
        {
            self.save(project);
        }
    }

    /// Claude wants a site. What it writes is not trusted, so only a clean name gets this far.
    fn hear_question(
        &self,
        state: &mut State,
        id: &str,
        question: Question,
        site: &str,
        why: String,
    ) {
        let site = match sites::name(site) {
            Ok(site) if !site.starts_with('*') => site,
            _ => {
                if let Some(chat) = state.chats.get_mut(id) {
                    let no = "Only the name of one site can be opened, such as example.com. Addresses made of \
                        numbers and the home network always stay closed.";
                    chat.send(&chat::answer(&question, no));
                }
                return;
            }
        };
        let entry = Entry::Ask {
            site,
            why,
            answer: None,
            over: false,
        };
        self.finish_writing(state, id);
        let n = self.add(state, id, entry);
        if let Some(chat) = state.chats.get_mut(id) {
            chat.asks.insert(n, question);
        }
        self.tell(state, id);
    }

    /// Shows something that Claude waits with, until the person has answered.
    pub(crate) fn wait_for_person(
        &self,
        state: &mut State,
        id: &str,
        entry: Entry,
        permission: Permission,
    ) {
        self.finish_writing(state, id);
        let n = self.add(state, id, entry);
        if let Some(chat) = state.chats.get_mut(id) {
            chat.waits.insert(n, permission);
        }
        self.tell(state, id);
    }

    /// Answers something that Claude waits with. `answer` writes it down and says the line for it.
    pub(crate) fn settle(
        &self,
        id: &str,
        n: usize,
        answer: impl FnOnce(&mut Entry, &Permission) -> Result<String, Refusal>,
    ) -> Done {
        let over = || Refusal::new("This question is over.").code("over");
        let mut state = self.state();
        state.project(id)?;
        let waits = state.chats.get(id).and_then(|chat| chat.waits.get(&n));
        let permission = waits.cloned().ok_or_else(over)?;
        let project = state.project(id)?;
        let line = answer(project.entry(n).ok_or_else(over)?, &permission)?;
        self.save(project);
        if let Some(chat) = state.chats.get_mut(id) {
            chat.waits.remove(&n);
            chat.send(&line);
        }
        self.show(&mut state, id, n);
        self.tell(&state, id);
        Ok(json!({}))
    }

    /// Sends a message to Claude. `files` are the ids of its files. With `research`, helpers of
    /// Claude look for sources first and write a report.
    pub fn say(
        &self,
        caller: &Caller,
        id: &str,
        text: &str,
        files: &[String],
        research: bool,
    ) -> Done {
        let text = match (text.trim().is_empty(), files.len()) {
            (true, 1) if !research => "Look at the attached file.",
            (true, 2..) if !research => "Look at the attached files.",
            _ => text,
        };
        if text.trim().is_empty() {
            return Err(Refusal::new("The message is empty.").field("text"));
        }
        if text.len() > MESSAGE {
            return Err(Refusal::new("The message is too long.")
                .field("text")
                .hint("Put it in a file in the project, and tell Claude its name."));
        }
        let mut state = self.state();
        state.project(id)?;
        let chat = state.chats.get_mut(id).filter(|chat| !chat.ending);
        let chat = chat.ok_or_else(not_running)?;
        let files = self.uploads().take(files)?;
        let said = match research {
            true => format!("{RESEARCH} {text}"),
            false => text.into(),
        };
        if !chat.send(&chat::message(&said, uploads::blocks(&files))) {
            return Err(not_running());
        }
        chat.working = true;
        chat.stopped = false;
        chat.writing = None;
        let by = (!caller.is_person()).then(|| caller.by.name.clone());
        let entry = Entry::You {
            text: text.into(),
            by,
            files: uploads::names(&files),
            research,
        };
        let n = self.add(&mut state, id, entry);
        self.tell(&state, id);
        Ok(json!({ "n": n }))
    }

    /// Ends what Claude is doing now. The chat goes on.
    pub fn stop(&self, id: &str) -> Done {
        let mut state = self.state();
        state.project(id)?;
        let chat = state.chats.get_mut(id).ok_or_else(not_running)?;
        if chat.working && !std::mem::replace(&mut chat.stopped, true) {
            chat.send(&chat::interrupt());
        }
        for helper in chat.behind.clone() {
            chat.send(&chat::stop_helper(&helper));
        }
        Ok(json!({}))
    }

    /// Closes the box of a chat. It can go on later.
    pub fn end(self: &Arc<Self>, id: &str) -> Done {
        let mut state = self.state();
        state.project(id)?;
        let chat = state.chats.get_mut(id).ok_or_else(not_running)?;
        if chat.ending {
            return Ok(json!({}));
        }
        chat.ending = true;
        if chat.working {
            chat.send(&chat::interrupt());
        }
        // Claude ends when nobody can say anything more
        chat.input = None;
        let stopper = chat.stopper.clone();
        self.tell(&state, id);
        let (this, id) = (self.clone(), id.to_string());
        thread::spawn(move || {
            thread::sleep(TO_END);
            if this.state().chats.get(&id).is_some_and(|chat| chat.ending) {
                stopper.stop();
            }
        });
        Ok(json!({}))
    }

    /// Waits until Claude has answered or asks something. For agents and scripts.
    pub fn wait(&self, id: &str) -> Done {
        for _ in 0..150 {
            let mut state = self.state();
            state.project(id)?;
            let busy = state
                .chats
                .get(id)
                .is_some_and(|c| (c.working || !c.behind.is_empty()) && !c.asks_something());
            if !busy && !state.starting.contains(id) {
                break;
            }
            drop(state);
            thread::sleep(Duration::from_millis(100));
        }
        let state = self.state();
        let project = state.projects.iter().find(|project| project.id == id);
        Ok(project
            .map(|project| summary(&state, project))
            .unwrap_or_default())
    }

    // Looking inside

    /// Runs one command of the person in a box of this project.
    pub fn shell(self: &Arc<Self>, id: &str, text: &str) -> Done {
        if text.trim().is_empty() {
            return Err(Refusal::new("Type a command.").field("text"));
        }
        let path = self.path(id)?;
        let mut state = self.state();
        self.is_ready(&state)?;
        if !state.shells.contains_key(id) {
            let (this, name) = (Arc::downgrade(self), id.to_string());
            let shell = Shell::open(&self.outside, &path, move |news| {
                if let Some(this) = this.upgrade() {
                    this.hear_shell(&name, news);
                }
            })?;
            state.shells.insert(id.into(), shell);
            self.tell(&state, id);
        }
        let shell = state.shells.get_mut(id).expect("it was just opened");
        shell.run(text)?;
        Ok(json!({}))
    }

    fn hear_shell(&self, id: &str, mut news: Value) {
        news["id"] = json!(id);
        if news["closed"] == true {
            let mut state = self.state();
            state.shells.remove(id);
            self.tell(&state, id);
        }
        self.events.push("shell", news);
    }

    pub fn close_shell(&self, id: &str) -> Done {
        if let Some(shell) = self.state().shells.get(id) {
            shell.close();
        }
        Ok(json!({}))
    }

    // AI Box itself

    /// Takes the one place for work, if nothing else has it.
    pub(crate) fn begin_work(&self, kind: &'static str) -> Result<(), Refusal> {
        let mut state = self.state();
        if !state.work.kind.is_empty() {
            return Err(
                Refusal::new("AI Box is busy with something else.").hint("Wait until it is done.")
            );
        }
        state.failed = None;
        state.work = Work {
            kind,
            ..Work::default()
        };
        drop(state);
        self.tell_server();
        Ok(())
    }

    pub(crate) fn end_work(&self, result: Result<(), String>) {
        // Before the work ends, so that the page never shows the old state as the new one
        let ability = self.ability();
        let mut state = self.state();
        let work = std::mem::take(&mut state.work);
        state.failed = result
            .err()
            .filter(|_| !work.cancelled)
            .map(|text| (work.kind, text));
        self.now_able(&mut state, ability);
        drop(state);
        self.tell_server();
    }

    /// Builds the box, or builds it again with the newest Claude Code. Chats that run keep the old one.
    pub fn build(self: &Arc<Self>, newest: bool) -> Done {
        self.begin_work(if newest { "update" } else { "build" })?;
        let this = self.clone();
        thread::spawn(move || {
            let args: &[&str] = if newest {
                &["update"]
            } else {
                &["program", "build"]
            };
            let result = this.build_now(args);
            this.end_work(result);
        });
        Ok(json!({}))
    }

    /// The extra tools that a box can have, and the ones that were picked.
    pub fn tools(&self) -> Done {
        let said = self.ask(&self.files.home, &["program", "tools"], "")?;
        // An older one prints its help for a word it does not know
        serde_json::from_str(&said).map_err(|_| {
            Refusal::new("This ai-box is too old for extra tools.")
                .hint("Install the newest one.")
                .code("outdated")
        })
    }

    /// Builds the box again with exactly these tools. Chats that run keep the old one.
    pub fn set_tools(self: &Arc<Self>, words: &[String]) -> Done {
        let good = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "+.-".contains(c);
        let bad = |word: &&String| {
            word.is_empty() || word.len() > 80 || word.starts_with('-') || !word.chars().all(good)
        };
        if let Some(word) = words.iter().find(bad) {
            let word = chat::line(word, 60);
            return Err(
                Refusal::new(format!("{word:?} can't be the name of a package."))
                    .field("tools")
                    .hint(
                        "Names are in small letters, such as imagemagick. See packages.debian.org.",
                    ),
            );
        }
        // It would show the list instead of building
        self.tools()?;
        self.begin_work("tools")?;
        let (this, words) = (self.clone(), words.to_vec());
        thread::spawn(move || {
            let mut args = vec!["tools"];
            args.extend(words.iter().map(String::as_str));
            if words.is_empty() {
                args.push("none");
            }
            let result = this.build_now(&args);
            this.end_work(result);
        });
        Ok(json!({}))
    }

    fn build_now(&self, args: &[&str]) -> Result<(), String> {
        let home = &self.files.home;
        let mut running = self
            .outside
            .start(home, args)
            .map_err(|e| format!("ai-box could not be started: {e}."))?;
        drop(running.input());
        let stopper = running.stopper();
        let (over, is_over) = std::sync::mpsc::channel::<()>();
        thread::spawn(move || {
            if is_over.recv_timeout(LONG) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                stopper.stop();
            }
        });
        // Docker and Podman do not agree on where they write
        let (out, err) = (running.child.stdout.take(), running.child.stderr.take());
        let mut last = Vec::new();
        thread::scope(|scope| {
            scope.spawn(|| self.follow_build(out));
            last = self.follow_build(err);
        });
        let status = running.child.wait().map_err(|e| e.to_string())?;
        drop(over);
        match status.success() {
            true => Ok(()),
            false => Err(last.join("\n")),
        }
    }

    /// Tells the page which step it is. Returns the lines that say why it failed, or else the last ones.
    fn follow_build(&self, pipe: Option<impl Read>) -> Vec<String> {
        let mut lines = pipe.map(BufReader::new);
        let mut last: Vec<String> = Vec::new();
        let mut reasons = Vec::new();
        while let Some(line) = lines.as_mut().and_then(next_line) {
            if let Some(step) = step_of(&line) {
                let mut state = self.state();
                let changed = step > state.work.step;
                state.work.step = state.work.step.max(step);
                drop(state);
                if changed {
                    self.tell_server();
                }
            }
            let line = chat::line(&line, 500);
            if let Some(reason) = trouble_in(&line).filter(|one| !reasons.contains(one)) {
                reasons.push(reason);
                reasons.truncate(6);
            }
            if !line.is_empty() {
                last.push(line);
            }
            if last.len() > 12 {
                last.remove(0);
            }
        }
        match reasons.is_empty() {
            true => last,
            false => reasons,
        }
    }

    /// Starts signing in. The page then shows the address, and sends the code with `code`.
    pub fn login(self: &Arc<Self>) -> Done {
        if self.state().ability["built"] != true {
            return Err(Refusal::new("The box is not built yet.").code("not_ready"));
        }
        self.begin_work("login")?;
        let this = self.clone();
        thread::spawn(move || {
            let result = this.login_now();
            this.end_work(result);
        });
        Ok(json!({}))
    }

    fn login_now(&self) -> Result<(), String> {
        let home = &self.files.home;
        let words = |e: std::io::Error| format!("ai-box could not be started: {e}.");
        let mut running = self
            .outside
            .start(home, &["program", "login"])
            .map_err(words)?;
        let (out, err) = (running.child.stdout.take(), running.child.stderr.take());
        {
            let mut state = self.state();
            state.work.stopper = Some(running.stopper());
            state.work.input = running.input();
            if state.work.cancelled {
                running.stopper().stop();
            }
        }
        let err = thread::spawn(move || end_of(err));
        let mut lines = out.map(BufReader::new);
        while let Some(line) = lines.as_mut().and_then(next_line) {
            let said = serde_json::from_str::<Value>(&line).unwrap_or_default();
            // It becomes a link on the page
            let link = said["link"]
                .as_str()
                .filter(|link| link.starts_with("https://claude."));
            if let Some(link) = link.or(said["link"]
                .as_str()
                .filter(|l| l.starts_with("https://platform.claude.")))
            {
                self.state().work.link = Some(link.into());
                self.tell_server();
            }
        }
        let status = running.child.wait().map_err(|e| e.to_string())?;
        let said = err.join().unwrap_or_default();
        match status.success() {
            true => Ok(()),
            false => Err(reason(&said)),
        }
    }

    pub fn code(&self, code: &str) -> Done {
        let code = code.trim();
        let good = |b: u8| b.is_ascii_graphic();
        if !(6..=1000).contains(&code.len()) || !code.bytes().all(good) {
            return Err(Refusal::new("That is not the code.")
                .field("code")
                .hint("Copy all of it from Claude's page."));
        }
        let input = self.state().work.input.take();
        let mut input = input.ok_or_else(|| {
            Refusal::new("Nobody waits for a code.").hint("Open Claude's page again.")
        })?;
        let sent = input.write_all(format!("{code}\n").as_bytes());
        sent.map_err(|_| Refusal::new("The sign-in is over.").hint("Open Claude's page again."))?;
        Ok(json!({}))
    }

    pub fn cancel_login(&self) -> Done {
        let mut state = self.state();
        if state.work.kind == "login" {
            state.work.cancelled = true;
            if let Some(stopper) = &state.work.stopper {
                stopper.stop();
            }
        }
        Ok(json!({}))
    }

    /// Removes ai-box from the server. The folders of the projects stay.
    pub fn uninstall(self: &Arc<Self>) -> Done {
        let busy = |state: &State| {
            !state.chats.is_empty() || !state.starting.is_empty() || !state.shells.is_empty()
        };
        if busy(&self.state()) {
            return Err(Refusal::new("A box is still open.")
                .hint("End every chat first.")
                .code("running"));
        }
        self.begin_work("uninstall")?;
        let desks: Vec<String> = self.state().desks.keys().cloned().collect();
        for id in desks {
            self.close_desk(&id);
        }
        let this = self.clone();
        thread::spawn(move || {
            let home = &this.files.home;
            let said = this.outside.ask(home, &["uninstall", "--yes"], "", LONG);
            let result = said.and_then(|said| match said.good {
                true => Ok(()),
                false => Err(said.reason()),
            });
            if result.is_ok() {
                let mut state = this.state();
                for mut project in std::mem::take(&mut state.projects) {
                    let _ = fs::remove_file(this.files.project(&project.id));
                    this.drop_past(&mut project);
                    let _ = fs::remove_dir_all(this.files.git(&project.id));
                    this.events.push("gone", json!({ "id": project.id }));
                }
            }
            this.end_work(result);
        });
        Ok(json!({}))
    }
}

/// Where ai-box says that a project is now.
fn placed(said: &str) -> Result<PathBuf, Refusal> {
    let said = serde_json::from_str::<Value>(said).unwrap_or_default();
    let path = said["path"].as_str().map(PathBuf::from);
    path.filter(|path| path.is_dir())
        .ok_or_else(|| Refusal::new("The answer of ai-box could not be read."))
}

fn on_the_list() -> Refusal {
    Refusal::new("This folder is on the list already.").field("path")
}

fn must_be_quiet() -> Refusal {
    Refusal::new("Claude is still running in this project.")
        .hint("End the chat first.")
        .code("running")
}

/// Marks the questions that nobody can answer any more. Says their numbers.
fn close_questions(project: &mut Project) -> Vec<usize> {
    let first = project.first;
    let mut closed = Vec::new();
    for (n, entry) in project.chat.iter_mut().enumerate() {
        match entry {
            Entry::Ask {
                answer: None, over, ..
            } if !*over => {
                *over = true;
                closed.push(first + n);
            }
            Entry::Plan {
                answer: None, over, ..
            }
            | Entry::Questions {
                answers: None,
                over,
                ..
            } if !*over => {
                *over = true;
                closed.push(first + n);
            }
            Entry::Tool { done, .. } if !*done => *done = true,
            _ => {}
        }
    }
    closed
}

fn summary(state: &State, project: &Project) -> Value {
    let chat = state.chats.get(&project.id);
    let status = match chat {
        _ if state.starting.contains(&project.id) => "starting",
        None => "quiet",
        Some(chat) if chat.ending => "ending",
        Some(chat) if chat.asks_something() => "asks",
        Some(chat) if chat.working => "working",
        Some(chat) if !chat.behind.is_empty() => "behind",
        Some(_) => "open",
    };
    json!({
        "id": project.id,
        "name": project.name(),
        "path": project.path,
        "state": status,
        "title": project.title(),
        "asks": project.asks(),
        "last": project.last_words(),
        "used": project.used,
        "goes_on": project.session.is_some(),
        "git": project.git,
        "outside": state.is_outside(&project.path),
        "with": project.with,
        "plan": project.plan,
        "remote": project.remote,
        "sync": state.syncs.get(&project.id),
        "steps": project.steps,
        "shell": state.shells.contains_key(&project.id),
        "shell_busy": state.shells.get(&project.id).is_some_and(Shell::is_busy),
    })
}

fn listed(value: &Value) -> BTreeSet<String> {
    let all = value.as_array().into_iter().flatten();
    all.filter_map(|one| one.as_str().map(String::from))
        .collect()
}

/// The words of a line in which apt-get or npm says what went wrong. Docker puts numbers before it.
fn trouble_in(line: &str) -> Option<String> {
    let at = |mark: &str| {
        let at = line.find(mark)?;
        let before = &line[..at];
        let is_docker = before.starts_with('#') && !before.contains(char::is_alphabetic);
        (before.is_empty() || is_docker).then(|| line[at..].to_string())
    };
    at("E: ").or_else(|| at("npm error "))
}

/// Which of the three steps of building a line belongs to.
fn step_of(line: &str) -> Option<u8> {
    // Only the lines that name a step, or what a step prints would count too
    let names_it = line.contains("STEP ") || line.starts_with('#') && line.contains('[');
    match line {
        _ if !names_it => None,
        line if line.contains("apt-get") => Some(1),
        line if line.contains("npm install") => Some(2),
        line if line.contains("userdel") || line.contains("COPY") => Some(3),
        _ => None,
    }
}

/// The next line, without what is too long to be one.
pub fn next_line(from: &mut BufReader<impl Read>) -> Option<String> {
    let mut bytes = Vec::new();
    let size = from
        .by_ref()
        .take(LINE)
        .read_until(b'\n', &mut bytes)
        .ok()?;
    if size as u64 == LINE && bytes.last() != Some(&b'\n') {
        // The rest of it means nothing without its start
        from.skip_until(b'\n').ok()?;
        return Some(String::new());
    }
    (size > 0).then(|| String::from_utf8_lossy(&bytes).trim_end().to_string())
}

/// The last lines that a program wrote.
fn end_of(pipe: Option<impl Read>) -> String {
    let mut lines = pipe.map(BufReader::new);
    let mut last: Vec<String> = Vec::new();
    while let Some(line) = lines.as_mut().and_then(next_line) {
        last.push(line);
        if last.len() > 20 {
            last.remove(0);
        }
    }
    last.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reason_is_found_in_what_a_build_says() {
        for (line, words) in [
            (
                "E: Unable to locate package x",
                Some("E: Unable to locate package x"),
            ),
            ("#8 7.689 E: No space left", Some("E: No space left")),
            ("npm error code E404", Some("npm error code E404")),
            ("#8 1.2 Get:1 NOTE: E: x", None),
            ("CACHE: yes", None),
            ("", None),
        ] {
            assert_eq!(trouble_in(line).as_deref(), words, "{line}");
        }
    }

    #[test]
    fn docker_and_podman_name_the_same_three_steps() {
        for (line, step) in [
            ("#6 [2/8] RUN apt-get update && apt-get install -y", Some(1)),
            ("STEP 5/12: RUN apt-get update", Some(1)),
            (
                "#7 [3/8] RUN npm install -g @anthropic-ai/claude-code@latest",
                Some(2),
            ),
            ("STEP 6/12: RUN npm install -g x", Some(2)),
            ("#8 [4/8] RUN (userdel -r node", Some(3)),
            ("STEP 8/12: COPY ai-box /usr/local", Some(3)),
            ("#6 1.23 npm install would be next", None),
            ("Get:1 http://deb.debian.org apt-get", None),
            ("STEP 1/12: FROM docker.io/library/node", None),
        ] {
            assert_eq!(step_of(line), step, "{line}");
        }
    }

    #[test]
    fn lines_that_are_too_long_are_left_out() {
        let mut text = vec![b'x'; LINE as usize + 10];
        text.extend(b"\nnext\n\nlast");
        let mut from = BufReader::new(&text[..]);
        let mut next = || next_line(&mut from);
        assert_eq!(next().as_deref(), Some(""));
        assert_eq!(next().as_deref(), Some("next"));
        assert_eq!(next().as_deref(), Some(""));
        assert_eq!(next().as_deref(), Some("last"));
        assert_eq!(next(), None);
    }
}

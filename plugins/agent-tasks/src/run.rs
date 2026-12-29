//! One run: Claude's program works on one message. This starts it, follows what it prints,
//! answers its tools, and stops it when a person or a limit says so.

use std::{
    collections::HashMap,
    env,
    ffi::OsStr,
    io::{self, BufRead, BufReader, Read, Write},
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
        process::CommandExt,
    },
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    sync::{Arc, atomic::Ordering, mpsc},
    thread,
    time::{Duration, Instant},
};

use nix::{
    sys::signal::{Signal, kill, killpg},
    unistd::Pid,
};
use serde_json::{Value, json};

use crate::{
    attach,
    claude::{self, Run},
    files::{Message, Part, PartKind, new_id, new_session, now},
    git,
    local::{self, Local},
    memory::{self, Fit},
    office::{Desk, Doing, Done, Live, Office, Why, interrupt, message, no, text_of},
    record::{
        Agent, Ask, Choice, From, Level, Need, Queued, Rights, Status, StepStatus, Tokens,
        answers_in_words, line, questions, title_of,
    },
    settings::{LEAST_MEMORY, LOOK_EVERY, NOTE_EVERY, PATIENCE, READING_TOOLS, STOPPING, TRY_FOR},
    stream::{Heard, Problem, changes_files, edits_files, hear, in_words, wish},
    tools::{self, Call},
    update,
};

/// Sends a signal to a program that this one started.
pub fn signal(pid: u32, signal: Signal) {
    let _ = kill(Pid::from_raw(pid as i32), signal);
}

/// Whether a run has used up its time.
fn is_over(seconds: u64, minutes: u32) -> bool {
    seconds >= u64::from(minutes) * 60
}

/// What to send a program that was asked to stop this long ago and is still there.
fn harder(asked: Duration) -> Option<Signal> {
    if asked > STOPPING * 2 {
        Some(Signal::SIGKILL)
    } else if asked > STOPPING {
        Some(Signal::SIGTERM)
    } else {
        None
    }
}

/// Why a run with the plan ends at once when it finds an API key.
const ANOTHER_KEY: &str = "It was stopped before it began: the settings of this project or of \
Claude Code bring an API key, but you chose your plan. Take that key out, or choose an API key under More";

/// Whether a run uses the person's Claude plan. The command says it, because the person may have
/// chosen another account since it was made.
pub fn uses_plan(with: &Choice, command: &Command) -> bool {
    let has_key = |arg: &OsStr| arg.to_string_lossy().contains("apiKeyHelper");
    !with.model.starts_with(local::PREFIX) && !command.get_args().any(has_key)
}

/// How a run ended, before it is known who wanted that.
struct Ending {
    problem: Option<Problem>,
    cost: Option<f64>,
    tokens: Tokens,
}

impl Ending {
    fn of(problem: String) -> Self {
        Self {
            problem: Some(Problem::Other(problem)),
            cost: None,
            tokens: Tokens::default(),
        }
    }
}

impl Office {
    /// Works on one message from start to end. Every way out goes through `wrap_up`.
    pub fn run(self: &Arc<Self>, desk: &Arc<Desk>, next: Queued) {
        let began = Instant::now();
        let started = self.prepare(desk, &next);
        let ending = match started {
            Ok(None) => return,
            Ok(Some(child)) => self.follow(desk, child),
            Err(problem) => Ending::of(problem),
        };
        self.look(desk);
        self.wrap_up(desk, &next, ending, began);
    }

    /// Puts everything in place and starts the program. None if a person stopped the agent
    /// a moment ago.
    fn prepare(self: &Arc<Self>, desk: &Arc<Desk>, next: &Queued) -> Result<Option<Child>, String> {
        let token = new_id('t');
        let mut state = desk.lock();
        if state.agent.status != Status::Running {
            state.agent.queue.insert(0, next.clone());
            self.changed(&mut state);
            return Ok(None);
        }
        let is_new = !next.auto && !next.same && next.by.is_empty();
        state.agent.due |= is_new;
        if let Some(helper) = state.agent.helper.as_mut().filter(|_| is_new) {
            helper.asked = 0;
        }
        let mut sent = message(From::Person, &next.text);
        let files = self.files_for(&state.agent, &next.id);
        sent.parts.extend(files.iter().map(|(_, name)| Part {
            kind: PartKind::File,
            text: name.clone(),
        }));
        for file in state.agent.files.iter_mut().filter(|f| f.to == next.id) {
            file.to = sent.id.clone();
        }
        sent.auto = next.auto;
        sent.by = next.by.clone();
        self.say(&state.agent, &sent);
        let mut answer = message(From::Agent, "");
        answer.parts.clear();
        answer.with = Some(next.with.clone());
        state.live = Some(Live {
            pid: None,
            token: token.clone(),
            why: None,
            stopping: None,
            message: answer,
            tools: HashMap::new(),
            answers: HashMap::new(),
            held: 0.0,
            note: String::new(),
            since_note: 0,
            plan: false,
        });
        let mut agent = state.agent.clone();
        drop(state);

        // Git can take a while, so this part does not hold the desk
        let place = self.workplace(&mut agent)?;
        let is_local = next.with.model.starts_with(local::PREFIX);
        let fit = self.fits(&next.with.model)?;
        let left = match is_local {
            true => 0.0,
            false => self.budget(desk, &agent),
        };
        if left <= 0.0 && !is_local {
            return Err(limit_words(&agent));
        }
        let mut prompt = agent.prompt(&match files.is_empty() {
            true => next.text.clone(),
            false => format!("{}\n\n{}", next.text, attach::in_words(&files)),
        });
        let gone = agent.begun && self.files.conversation(&agent.session).is_none();
        if let Some(why) = starts_again(&agent, &fit, gone) {
            let before = std::mem::replace(&mut agent.session, new_session());
            agent.session_cost = 0.0;
            agent.begun = false;
            agent.used = 0;
            prompt = format!("{}\n\n{prompt}", self.so_far(&agent, &before, fit.retold()));
            self.log(&mut agent, Level::Warn, why);
        }
        if !agent.begun {
            agent.light = fit.light;
        }
        let config = self.files.folder_of(&agent.id).join("tools.json");
        let text = tools::config(
            &self.own_program.to_string_lossy(),
            &self.files.socket().to_string_lossy(),
            &agent.id,
            &token,
            agent
                .helper
                .as_ref()
                .filter(|h| !h.ending)
                .map(|h| h.server.as_str()),
        );
        crate::files::write(&config, &text.to_string()).map_err(|e| e.to_string())?;
        let mut command = self.claude(&next.with, &config)?;
        let plan = uses_plan(&next.with, &command);
        let trusted = self.trusts(&agent);
        if let Some(name) = claude::brings_account(&place).filter(|_| plan && trusted) {
            return Err(format!(
                "The settings of this project bring an account of their own ({name}), but you chose your \
                 plan. Take that out of its .claude folder, or stop trusting the folder"
            ));
        }
        let rights = agent.rights();
        let mut args = claude::args(&Run {
            with: &next.with,
            session: &agent.session,
            resume: agent.begun,
            trusted,
            own_copy: rights == Rights::Edit,
            left,
            tools: &config,
            light: agent.light,
            role: agent.role.as_ref(),
        });
        if rights == Rights::Read {
            claude::only_read(&mut args, agent.light);
        }
        command.args(args);

        let mut state = desk.lock();
        state.agent.branch = agent.branch;
        state.agent.session = agent.session;
        state.agent.session_cost = agent.session_cost;
        state.agent.plan_changed = agent.plan_changed;
        state.agent.pin_told = agent.pin_told;
        state.agent.used = agent.used;
        state.agent.light = agent.light;
        state.agent.log = agent.log;
        if state.live.as_ref().is_some_and(|l| l.why.is_some()) {
            return Err(String::new());
        }
        let child = spawn(&mut command, &place, prompt)?;
        if let Some(live) = &mut state.live {
            live.pid = Some(child.id());
            live.plan = plan;
            live.note = agent.pin;
        }
        state.agent.begun = true;
        state.agent.moved.clear();
        // What came while it was being started is for the next message
        if state.agent.helper_news == agent.helper_news {
            state.agent.helper_news.clear();
        }
        self.changed(&mut state);
        Ok(Some(child))
    }

    /// What follows from the memory of a model, if an agent fits in it.
    fn fits(&self, model: &str) -> Result<Fit, String> {
        let locals = self.locals();
        let fit = memory::of(model, &locals);
        if !fit.small {
            return Ok(fit);
        }
        let name = model.strip_prefix(local::PREFIX);
        let via = locals.iter().find(|m| Some(m.name.as_str()) == name);
        Err(memory::too_small(fit.size, via.map_or("", |m| &m.via)))
    }

    /// The last part of a conversation, for an agent that has to start without its memory. A
    /// conversation can hold several chats.
    fn so_far(&self, agent: &Agent, session: &str, most: usize) -> String {
        let chat = agent.chat.as_str();
        let mut chats = self.files.chats();
        chats.retain(|c| c.session == session && c.id != chat);
        chats.sort_by_key(|c| c.created);
        let ids = chats.iter().map(|c| c.id.as_str()).chain([chat]);
        let mut messages: Vec<_> = ids.flat_map(|id| self.files.messages(id)).collect();
        // The newest is the one that is being sent
        messages.pop();
        retell(&self.with_files_named(agent, messages), most)
    }

    fn follow(self: &Arc<Self>, desk: &Arc<Desk>, mut child: Child) -> Ending {
        let errors = child.stderr.take().map(last_words);
        let (over, watch) = mpsc::channel::<()>();
        let watcher = {
            let (office, desk, pid) = (self.clone(), desk.clone(), child.id());
            thread::spawn(move || office.watch(&desk, pid, &watch))
        };
        let mut ending = Ending {
            problem: None,
            cost: None,
            tokens: Tokens::default(),
        };
        let mut heard_end = false;
        let mut looked = Instant::now();
        for text in BufReader::new(child.stdout.take().expect("it is a pipe")).lines() {
            let Ok(text) = text else { break };
            for heard in hear(&text) {
                match heard {
                    Heard::End {
                        problem,
                        cost,
                        tokens,
                    } => {
                        heard_end = true;
                        ending = Ending {
                            problem,
                            cost: Some(cost),
                            tokens,
                        };
                    }
                    heard => {
                        if self.take_in(desk, heard, &mut looked) {
                            self.look(desk);
                            self.changed(&mut desk.lock());
                        }
                    }
                }
            }
            desk.lock().agent.heard = now();
        }
        let status = child.wait();
        drop(over);
        let _ = watcher.join();
        // Commands that the agent left running go with it
        let _ = killpg(Pid::from_raw(child.id() as i32), Signal::SIGKILL);
        if !heard_end {
            let words = errors.and_then(|e| e.join().ok()).unwrap_or_default();
            let words = match (words.trim(), status) {
                ("", Ok(status)) => format!("Claude's program ended without an answer ({status})"),
                ("", Err(error)) => error.to_string(),
                (words, _) => words.to_string(),
            };
            ending.problem = Some(Problem::Other(words));
        }
        ending
    }

    /// Once a second: counts the time it works, and makes a run end that has to.
    fn watch(&self, desk: &Desk, pid: u32, over: &mpsc::Receiver<()>) {
        let mut seconds = 0;
        while let Err(mpsc::RecvTimeoutError::Timeout) = over.recv_timeout(Duration::from_secs(1)) {
            let mut state = desk.lock();
            let waits = state.agent.asks.iter().any(|a| !a.parked);
            if !waits {
                seconds += 1;
                state.agent.worked += 1000;
            }
            if is_over(seconds, state.agent.minutes) {
                interrupt(&mut state, Why::Time);
                desk.news.notify_all();
            }
            let stopping = state.live.as_ref().and_then(|l| l.stopping);
            match stopping.and_then(|since| harder(since.elapsed())) {
                Some(Signal::SIGKILL) => {
                    let _ = killpg(Pid::from_raw(pid as i32), Signal::SIGKILL);
                }
                Some(how) => signal(pid, how),
                None => {}
            }
        }
    }

    /// Takes in one thing that happened in a run. True if files may have changed since the
    /// last look at them.
    fn take_in(&self, desk: &Desk, heard: Heard, looked: &mut Instant) -> bool {
        let mut state = desk.lock();
        let state = &mut *state;
        let Some(live) = &mut state.live else {
            return false;
        };
        let agent = &mut state.agent;
        let (id, message) = (agent.id.clone(), &mut live.message);
        match heard {
            Heard::Text(text) | Heard::Thinking(text) if text.is_empty() => {}
            Heard::Text(text) => self.write(&id, message, PartKind::Text, &text),
            Heard::Thinking(text) => self.write(&id, message, PartKind::Thinking, &text),
            Heard::BlockEnd => {
                // An empty part at the end means: the next text starts a new one
                if message
                    .parts
                    .last()
                    .is_some_and(|p| p.kind != PartKind::Tool)
                {
                    message.parts.push(Part {
                        kind: PartKind::Tool,
                        text: String::new(),
                    });
                }
            }
            Heard::Tool { name, .. } if name.starts_with(claude::TOOLS) => {}
            Heard::Tool {
                id: tool,
                name,
                input,
                helper,
            } => {
                let place = agent.branch.as_ref().map_or(&agent.folder, |b| &b.tree);
                let (doing, done) = in_words(&name, &input, place);
                let part = (!helper).then(|| {
                    message.parts.retain(|p| !p.text.is_empty());
                    message.parts.push(Part {
                        kind: PartKind::Tool,
                        text: doing.clone(),
                    });
                    message.parts.len() - 1
                });
                live.tools.insert(tool, Doing { part, done, name });
                agent.now_doing(now(), &doing);
                self.show(&id, &live.message);
                self.changed(state);
            }
            Heard::Memory(used) => agent.used = used,
            Heard::Key => {
                if live.plan && live.why.is_none() {
                    live.why = Some(Why::Key);
                    // At once, before the first message goes out. There is nothing to put away
                    if let Some(pid) = live.pid {
                        let _ = killpg(Pid::from_raw(pid as i32), Signal::SIGKILL);
                    }
                }
            }
            Heard::Shortened(left) => {
                agent.used = left;
                // The pinned note may be gone with the older part, so the next tool brings it
                live.since_note = NOTE_EVERY;
                let words = "Memory was nearly full, so the older part of the chat was shortened";
                self.log(agent, Level::Info, words);
                self.changed(state);
            }
            Heard::ToolDone {
                id: tool,
                failed,
                text,
            } => {
                let Some(Doing { part, done, name }) = live.tools.remove(&tool) else {
                    return false;
                };
                agent.touched |= !failed && edits_files(&name);
                let words = match failed {
                    true => format!("{done}, which failed: {}", line(&text)),
                    false => done,
                };
                if let Some(part) = part.and_then(|at| message.parts.get_mut(at)) {
                    part.text = words.clone();
                    if failed {
                        part.kind = PartKind::Problem;
                    }
                }
                if live.tools.is_empty() {
                    agent.now_doing(now(), "Thinking");
                }
                self.show(&id, &live.message);
                self.log(
                    agent,
                    if failed { Level::Warn } else { Level::Info },
                    &words,
                );
                self.changed(state);
                if changes_files(&name) && looked.elapsed() >= LOOK_EVERY {
                    *looked = Instant::now();
                    return true;
                }
            }
            Heard::End { .. } => {}
        }
        false
    }

    /// Adds to the answer, and sends only what is new to the pages.
    fn write(&self, agent: &str, message: &mut crate::files::Message, kind: PartKind, text: &str) {
        match message.parts.last_mut() {
            Some(part) if part.kind == kind => part.text.push_str(text),
            _ => {
                message.parts.retain(|p| !p.text.is_empty());
                message.parts.push(Part {
                    kind,
                    text: text.to_string(),
                });
            }
        }
        let at = message.parts.len() - 1;
        self.events.push(
            "text",
            json!({ "agent": agent, "message": message.id, "at": at, "kind": kind, "add": text }),
        );
    }

    fn show(&self, agent: &str, message: &crate::files::Message) {
        self.events
            .push("live", json!({ "agent": agent, "message": message }));
    }

    fn wrap_up(self: &Arc<Self>, desk: &Desk, next: &Queued, ending: Ending, began: Instant) {
        let mut state = desk.lock();
        let Some(mut live) = state.live.take() else {
            return;
        };
        let agent = &mut state.agent;
        let is_local = next.with.model.starts_with(local::PREFIX);
        if let Some(cost) = ending.cost {
            // The program gives the total of the whole conversation
            let new = (cost - agent.session_cost).max(0.0);
            agent.session_cost = cost;
            if !is_local {
                agent.cost += new;
            }
        }
        if live.plan {
            self.used_plan.store(true, Ordering::SeqCst);
        }
        agent.tokens.input += ending.tokens.input;
        agent.tokens.output += ending.tokens.output;

        let parked = live.why == Some(Why::Parked);
        if !parked {
            agent.asks.retain(|a| a.parked);
        }
        for ask in &mut agent.asks {
            ask.parked = true;
        }
        let problem = match (live.why, ending.problem) {
            (Some(Why::Parked), _) => None,
            (Some(Why::Person), _) => {
                agent.status = Status::Paused;
                Some("You stopped it here.".to_string())
            }
            (Some(Why::Time), _) => {
                agent.status = Status::Paused;
                Some(format!(
                    "Stopped after {} minutes, its time limit. Continue lets it go on.",
                    agent.minutes
                ))
            }
            (Some(Why::Key), _) => {
                agent.status = Status::Failed;
                Some(format!("{ANOTHER_KEY}."))
            }
            (None, Some(problem)) => {
                agent.status = Status::Failed;
                Some(match problem {
                    Problem::Limit => limit_words(agent),
                    Problem::Other(words) => words,
                })
            }
            (None, None) => None,
        };
        let message = &mut live.message;
        message.parts.retain(|p| !p.text.is_empty());
        if let Some(words) = &problem {
            message.parts.push(Part {
                kind: PartKind::Problem,
                text: words.clone(),
            });
            let level = if agent.status == Status::Failed {
                Level::Error
            } else {
                Level::Warn
            };
            self.log(agent, level, words);
        } else {
            agent.settle();
        }
        agent.doing.clear();
        message.took = began.elapsed().as_millis() as u64;
        // An agent that did not report a summary still ends with one
        if agent.status == Status::Done && agent.summary.is_empty() {
            let last = message.parts.iter().rfind(|p| p.kind == PartKind::Text);
            let first = last.and_then(|p| p.text.split("\n\n").next());
            agent.summary = first.map(line).unwrap_or_default();
        }
        agent.news = true;
        if !message.parts.is_empty() {
            self.say(agent, message);
        }
        self.changed(&mut state);
        drop(state);
        if let Some(name) = next.with.model.strip_prefix(local::PREFIX) {
            let (office, name) = (self.clone(), name.to_string());
            thread::spawn(move || office.learn_memory(&name));
        }
        self.complete(desk, next.auto);
        desk.news.notify_all();
    }

    /// What is left to do when an agent has come to its end.
    pub fn complete(&self, desk: &Desk, auto: bool) {
        let (branch, title) = {
            let agent = &desk.lock().agent;
            let is_done = agent.status == Status::Done;
            (
                agent.branch.clone().filter(|_| is_done),
                agent.title.clone(),
            )
        };
        if let Some(branch) = branch {
            // What was changed outside a step belongs to the branch too
            if let Err(error) = git::commit(Path::new(&branch.tree), &title, "") {
                eprintln!("could not commit: {error}");
            }
            self.look(desk);
            self.changed(&mut desk.lock());
        }
        self.press_buttons(desk, auto);
    }

    /// Answers the tools of the runs, on a socket that only this person can open.
    pub fn answer_tools(self: &Arc<Self>) -> Result<(), String> {
        let place = self.files.socket();
        crate::files::write(&place, "").map_err(|e| format!("{}: {e}", place.display()))?;
        let _ = std::fs::remove_file(&place);
        let listener =
            UnixListener::bind(&place).map_err(|e| format!("{}: {e}", place.display()))?;
        let only_me = std::fs::Permissions::from_mode(0o600);
        std::fs::set_permissions(&place, only_me).map_err(|e| e.to_string())?;
        let office = self.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let office = office.clone();
                thread::spawn(move || {
                    let _ = office.answer_tool(stream);
                });
            }
        });
        Ok(())
    }

    fn answer_tool(self: &Arc<Self>, mut stream: UnixStream) -> std::io::Result<()> {
        let mut text = String::new();
        BufReader::new((&stream).take(8 * 1024 * 1024)).read_line(&mut text)?;
        let call = serde_json::from_str::<Call>(&text).map_err(|e| e.to_string());
        let answer = call.and_then(|call| self.tool(&call));
        writeln!(stream, "{}", serde_json::to_string(&answer)?)
    }

    pub fn tool(self: &Arc<Self>, call: &Call) -> Result<String, String> {
        let desk = self.desk(&call.agent).map_err(|r| r.error)?;
        let current = |state: &crate::office::State| {
            state.live.as_ref().is_some_and(|l| l.token == call.token)
        };
        if !current(&desk.lock()) {
            return Err("This run is over".into());
        }
        match call.tool.as_str() {
            "note" => Ok(self.note(&desk)),
            "approve" => {
                let name = call.input["tool_name"].as_str().unwrap_or_default();
                Ok(self.permit(&desk, name, &call.input["input"]).to_string())
            }
            tool => self.report(&desk, tool, &call.input),
        }
    }

    /// The agent says how it goes.
    fn report(self: &Arc<Self>, desk: &Desk, tool: &str, input: &Value) -> Result<String, String> {
        let text = |name: &str| input[name].as_str().unwrap_or_default().trim().to_string();
        let tree = desk.lock().agent.branch.as_ref().map(|b| b.tree.clone());
        let head = || tree.as_ref().and_then(|t| git::head(Path::new(t)).ok());
        let answer = match tool {
            "plan" => {
                let steps = input["steps"].as_array().cloned().unwrap_or_default();
                let field =
                    |s: &Value, name: &str| s[name].as_str().unwrap_or_default().to_string();
                // A step can also be given as plain text
                let title = |s: &Value| s.as_str().map_or_else(|| field(s, "title"), String::from);
                let steps: Vec<_> = steps.iter().map(|s| (title(s), field(s, "goal"))).collect();
                let mut state = desk.lock();
                state.agent.set_plan(&steps)?;
                // The tries of one task keep one title, so that they can be told apart
                if !text("title").is_empty() && state.agent.attempt.is_none() {
                    state.agent.title = title_of(&text("title"));
                }
                let list = state
                    .agent
                    .steps
                    .iter()
                    .map(|s| format!("{} {}", s.id, s.title));
                let list = list.collect::<Vec<_>>().join("\n");
                self.changed(&mut state);
                return Ok(format!("The steps are now:\n{list}"));
            }
            "progress" => {
                let commit = head();
                let mut state = desk.lock();
                let agent = &mut state.agent;
                agent.begin_step(&text("step"), commit)?;
                let step = agent.steps.iter_mut().find(|s| s.id == text("step"));
                let step = step.ok_or("there is no such step")?;
                if !text("about").is_empty() {
                    step.about = text("about");
                }
                step.progress = input["percent"]
                    .as_u64()
                    .map(|p| p.min(100) as u8)
                    .or(step.progress);
                let words = format!("Works on: {}", step.title);
                if agent.log.last().is_none_or(|l| l.text != words) {
                    self.log(agent, Level::Info, &words);
                }
                self.changed(&mut state);
                "Shown.".to_string()
            }
            "step_done" => {
                let (id, note) = (text("step"), text("note"));
                let title = {
                    let commit = head();
                    let mut state = desk.lock();
                    let step = state.agent.steps.iter().find(|s| s.id == id);
                    let step = step.ok_or_else(|| format!("there is no step {id}"))?;
                    let title = step.title.clone();
                    if step.status == StepStatus::Queued {
                        state.agent.begin_step(&id, commit)?;
                    }
                    title
                };
                let commit = match &tree {
                    Some(tree) => Some(git::commit(Path::new(tree), &title, &note)?),
                    None => None,
                };
                {
                    let mut state = desk.lock();
                    state.agent.finish_step(&id, &note, commit)?;
                    self.log(&mut state.agent, Level::Info, &format!("Done: {title}"));
                }
                self.look(desk);
                let mut state = desk.lock();
                self.changed(&mut state);
                let next = state
                    .agent
                    .steps
                    .iter()
                    .find(|s| s.status == StepStatus::Queued);
                match next {
                    Some(step) => format!("Saved. The next step is {}: {}", step.id, step.title),
                    None => "Saved. That was the last step.".to_string(),
                }
            }
            "finish" => {
                let mut state = desk.lock();
                let open: Vec<_> = state
                    .agent
                    .steps
                    .iter()
                    .filter(|s| matches!(s.status, StepStatus::Queued | StepStatus::Running))
                    .map(|s| s.id.clone())
                    .collect();
                if !open.is_empty() {
                    return Err(format!(
                        "These steps are still open: {}. Finish them, or change the plan",
                        open.join(", ")
                    ));
                }
                state.agent.summary = text("summary");
                state.agent.tests = line(&text("tests"));
                self.changed(&mut state);
                "Shown.".to_string()
            }
            "ask_helper" => self.ask_helper(desk, &text("text"), &text("step"))?,
            _ => return Err(format!("there is no tool {tool}")),
        };
        Ok(answer)
    }

    /// Asks the person, and waits. If the answer takes too long, the run ends and what was
    /// asked stays on the page.
    fn permit(&self, desk: &Desk, name: &str, input: &Value) -> Value {
        let mut state = desk.lock();
        let asks = name == "AskUserQuestion";
        if self.reads_attached(&state.agent, name, input) {
            return allow(input);
        }
        let reads = READING_TOOLS.split(',').any(|tool| tool == name);
        if state.agent.rights() == Rights::Read && !reads {
            return refuse("This agent may only read. Only the person can change that");
        }
        if !asks && state.agent.may(name, input) {
            self.changed(&mut state);
            return allow(input);
        }
        let place = state
            .agent
            .branch
            .as_ref()
            .map_or(&state.agent.folder, |b| &b.tree);
        let need = match asks {
            true => Need::Questions(questions(input)),
            false => {
                let (title, detail, always) = wish(name, input, place);
                Need::Permission {
                    title,
                    detail,
                    always,
                }
            }
        };
        if matches!(&need, Need::Questions(list) if list.is_empty()) {
            return refuse("Give at least one question");
        }
        let id = new_id('q');
        state.agent.asks.push(Ask {
            id: id.clone(),
            t: now(),
            need,
            tool: name.to_string(),
            input: input.clone(),
            parked: false,
        });
        state.agent.status = Status::Blocked;
        state.agent.news = true;
        self.log(
            &mut state.agent,
            Level::Info,
            if asks {
                "Asked you a question"
            } else {
                "Asked for permission"
            },
        );
        self.changed(&mut state);
        let until = Instant::now() + PATIENCE;
        loop {
            let Some(live) = &mut state.live else {
                return refuse("This run is over");
            };
            if let Some(answer) = live.answers.remove(&id) {
                return answer;
            }
            if live.why.is_some() {
                return refuse("The person stopped this run");
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                if let Some(ask) = state.agent.asks.iter_mut().find(|a| a.id == id) {
                    ask.parked = true;
                }
                interrupt(&mut state, Why::Parked);
                self.changed(&mut state);
                return refuse(
                    "The person has not answered yet. Stop here; the answer comes later",
                );
            }
            let (next, _) = desk
                .news
                .wait_timeout(state, left)
                .unwrap_or_else(|e| e.into_inner());
            state = next;
        }
    }

    /// The person answers one question. The agent gets all answers together, after the last
    /// one or when `now` is set.
    pub fn answer(
        self: &Arc<Self>,
        id: &str,
        ask: &str,
        question: usize,
        text: &str,
        all: bool,
    ) -> Done {
        self.decide(id, ask, |ask, _| {
            let Need::Questions(questions) = &mut ask.need else {
                return Err(no("That is not a question."));
            };
            if !text.trim().is_empty() {
                let question = questions.get_mut(question);
                let question =
                    question.ok_or_else(|| no("There is no such question.").field("question"))?;
                question.answer = Some(text.trim().to_string());
            } else if !all {
                return Err(no("The answer is empty.").field("text"));
            }
            if !all && questions.iter().any(|q| q.answer.is_none()) {
                return Ok(None);
            }
            let answers: serde_json::Map<_, _> = questions
                .iter()
                .map(|q| {
                    (
                        q.text.clone(),
                        q.answer.clone().unwrap_or("(no answer)".into()).into(),
                    )
                })
                .collect();
            let mut input = ask.input.clone();
            input["answers"] = answers.into();
            let Need::Questions(questions) = &ask.need else {
                unreachable!()
            };
            Ok(Some((allow(&input), answers_in_words(questions))))
        })
    }

    /// The person allows something or refuses it.
    pub fn allow(self: &Arc<Self>, id: &str, ask: &str, how: How) -> Done {
        self.decide(id, ask, |ask, agent| {
            let Need::Permission { title, detail, .. } = &ask.need else {
                return Err(no("That is a question. Answer it."));
            };
            let what = format!("{title}\n{detail}");
            Ok(Some(match how {
                How::No(reason) => {
                    let reason = match reason.trim() {
                        "" => "The person refused this".to_string(),
                        reason => format!("The person refused this: {reason}"),
                    };
                    let words = format!("{reason}\n\nIt was about: {what}");
                    (refuse(&reason), words)
                }
                How::Once | How::Always => {
                    let once = matches!(how, How::Once);
                    // Its run is over, or it allows more than this one time: remember it
                    if ask.parked || !once {
                        agent.grant(&ask.tool, &ask.input, once);
                    }
                    let words = format!("The person allowed what you asked for. Do it now, exactly as you asked:\n{what}");
                    (allow(&ask.input), words)
                }
            }))
        })
    }

    /// Changes what was asked. With an answer, it goes to the run that waits, or starts one.
    fn decide(
        self: &Arc<Self>,
        id: &str,
        ask: &str,
        change: impl FnOnce(&mut Ask, &mut crate::record::Agent) -> Done<Option<(Value, String)>>,
    ) -> Done {
        let desk = self.desk(id)?;
        let mut state = desk.lock();
        let at = state.agent.asks.iter().position(|a| a.id == ask);
        let at = at.ok_or_else(|| no("That was answered already.").field("ask"))?;
        let mut asked = state.agent.asks[at].clone();
        let answer = change(&mut asked, &mut state.agent)?;
        let Some((answer, words)) = answer else {
            state.agent.asks[at] = asked;
            self.changed(&mut state);
            return Ok(());
        };
        state.agent.asks.remove(at);
        // A run that is about to end takes no more answers
        let live = state
            .live
            .as_mut()
            .filter(|l| l.why.is_none() && !asked.parked);
        if let Some(live) = live {
            live.answers.insert(asked.id, answer);
            if state.agent.asks.iter().all(|a| a.parked) {
                state.agent.status = Status::Running;
            }
        } else {
            let with = state.agent.with.clone();
            let next = Queued {
                id: new_id('m'),
                text: words,
                with,
                answer: true,
                auto: false,
                same: true,
                by: String::new(),
            };
            state.agent.queue.insert(0, next);
            if state.live.is_none() {
                state.agent.settle();
            }
        }
        self.changed(&mut state);
        drop(state);
        desk.news.notify_all();
        self.start(&desk);
        Ok(())
    }
}

/// What a person decided about a permission.
pub enum How {
    Once,
    Always,
    No(String),
}

fn allow(input: &Value) -> Value {
    json!({ "behavior": "allow", "updatedInput": input })
}

fn refuse(why: &str) -> Value {
    json!({ "behavior": "deny", "message": why })
}

/// The last part of what was said, in at most about this many bytes.
fn retell(messages: &[Message], most: usize) -> String {
    let mut words = Vec::new();
    let mut left = most;
    for message in messages.iter().rev() {
        let text = text_of(message);
        // Of a message that does not fit, its end is worth the most
        let start = text.len().saturating_sub(left);
        let cut = (start..text.len()).find(|at| text.is_char_boundary(*at));
        // One that only used tools has no text
        let Some(cut) = cut else { continue };
        let who = match message.from {
            From::Person if !message.by.is_empty() => "The other agent",
            From::Person => "Person",
            From::Agent => "You",
        };
        let more = if cut > 0 { "… " } else { "" };
        left -= text.len() - cut;
        words.push(format!("{who}: {more}{}", &text[cut..]));
        if cut > 0 || left == 0 {
            break;
        }
    }
    words.reverse();
    format!(
        "Your memory of this conversation is gone. This is how it went:\n\n{}",
        words.join("\n\n")
    )
}

/// Why an agent cannot go on with its conversation and gets a new one, if so. The new one
/// begins with the last part of the chat.
fn starts_again(agent: &Agent, fit: &Fit, gone: bool) -> Option<&'static str> {
    if !agent.begun {
        None
    } else if gone && !agent.moved.is_empty() {
        Some("It came from another server, so it starts again with a summary")
    } else if gone {
        Some("Claude's copy of this chat was gone, so it starts again with a summary")
    } else if agent.light != fit.light {
        // Instructions and tools stay as they were at the start of a conversation
        Some("This model's memory needs another setup, so it starts again with a summary")
    } else if agent.used + fit.answer > fit.size {
        Some("This chat is too long for this model's memory, so it starts again with a summary")
    } else {
        None
    }
}

fn limit_words(agent: &Agent) -> String {
    let limit = agent.limit;
    if agent.helper.is_some() {
        return format!(
            "It has used its part of the ${limit:.2} that it may spend together with its helper. Continue gives it a part of what is left, or raise the limit under More."
        );
    }
    if agent.attempt.is_some() {
        return format!(
            "It has used its part of the ${limit:.2} that the tries may spend together. Continue gives it a part of what is left, or raise the limit under More."
        );
    }
    format!(
        "It has reached its spending limit of ${limit:.2}. Raise the limit under More, then continue."
    )
}

/// Starts a program in its own group, so that everything it starts can be ended with it.
fn begin(command: &mut Command, place: &Path) -> Result<Child, String> {
    let child = command
        .current_dir(place)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn();
    child.map_err(|e| format!("Claude's program could not start: {e}"))
}

/// The same, for a program that gets all it should hear at once.
fn spawn(command: &mut Command, place: &Path, prompt: String) -> Result<Child, String> {
    let mut child = begin(command, place)?;
    if let Some(mut input) = child.stdin.take() {
        thread::spawn(move || {
            let _ = input.write_all(prompt.as_bytes());
        });
    }
    Ok(child)
}

/// Asks Claude's program one thing about itself. It gives up when nobody seems to listen, so
/// its input stays open until the answer is there.
pub fn question(
    mut command: Command,
    place: &Path,
    request: Value,
    longest: Duration,
) -> Result<Value, String> {
    let mut child = begin(&mut command, place)?;
    let group = Pid::from_raw(child.id() as i32);
    let _errors = child.stderr.take().map(last_words);
    let mut input = child.stdin.take();
    let line = json!({ "type": "control_request", "request_id": "q", "request": request });
    if let Some(input) = &mut input {
        let _ = writeln!(input, "{line}");
    }
    let (send, receive) = mpsc::channel();
    let said = child.stdout.take().expect("it is a pipe");
    thread::spawn(move || {
        for line in BufReader::new(said).lines().map_while(Result::ok) {
            let value: Value = serde_json::from_str(&line).unwrap_or_default();
            if value["type"] == "control_response" {
                let _ = send.send(value["response"].clone());
            }
        }
    });
    let answer = receive.recv_timeout(longest);
    drop(input);
    // It may be writing a renewed sign-in, so it gets the time to end by itself
    let ended = wait_for(&mut child, STOPPING);
    let _ = killpg(group, Signal::SIGKILL);
    if matches!(ended, Ok(None)) {
        let _ = child.wait();
    }
    let mut answer = answer.map_err(|_| "Claude Code gave no answer")?;
    match answer["subtype"] == "success" {
        true => Ok(answer["response"].take()),
        false => Err(match answer["error"].as_str() {
            Some(error) => crate::record::line(error),
            None => "Claude Code gave no answer".into(),
        }),
    }
}

/// Runs a program to its end: whether it worked, and all it printed.
pub fn output(
    mut command: Command,
    place: &Path,
    input: String,
    longest: Duration,
) -> Result<(bool, String), String> {
    let mut child = spawn(&mut command, place, input)?;
    let group = Pid::from_raw(child.id() as i32);
    let words = child.stdout.take().map(all_words);
    let errors = child.stderr.take().map(all_words);
    let mut ended = wait_for(&mut child, longest);
    let late = matches!(ended, Ok(None));
    if late {
        // An installer puts back what it had moved, if it is given the time
        let _ = killpg(group, Signal::SIGTERM);
        ended = wait_for(&mut child, STOPPING);
    }
    // What it left running goes with it, and would keep its output open
    let _ = killpg(group, Signal::SIGKILL);
    if late {
        let _ = child.wait();
        return Err(format!("It took longer than {} seconds", longest.as_secs()));
    }
    let worked = ended
        .map_err(|e| e.to_string())?
        .is_some_and(|status| status.success());
    let said = [words, errors].map(|part| {
        let part = part.and_then(|part| part.join().ok()).unwrap_or_default();
        String::from_utf8_lossy(&part).into_owned()
    });
    Ok((worked, said.join("\n")))
}

/// Waits for a program itself, whatever it left running. None if it takes longer.
fn wait_for(child: &mut Child, longest: Duration) -> io::Result<Option<ExitStatus>> {
    let began = Instant::now();
    loop {
        let ended = child.try_wait()?;
        if ended.is_some() || began.elapsed() >= longest {
            return Ok(ended);
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn all_words(mut from: impl Read + Send + 'static) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut all = Vec::new();
        let _ = from.read_to_end(&mut all);
        all
    })
}

/// Collects the end of what a program says about its problems.
fn last_words(mut errors: impl Read + Send + 'static) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut kept = Vec::new();
        let mut part = [0; 4096];
        while let Ok(n @ 1..) = errors.read(&mut part) {
            kept.extend_from_slice(&part[..n]);
            let over = kept.len().saturating_sub(2000);
            kept.drain(..over);
        }
        String::from_utf8_lossy(&kept).into_owned()
    })
}

/// A run without a page: no questions, no tools of ours. It gives the answer and what it used.
pub struct Plain {
    pub text: String,
    pub cost: f64,
    pub tokens: Tokens,
    pub problem: Option<String>,
}

pub fn plain(
    command: Command,
    place: &Path,
    prompt: String,
    longest: Duration,
    most_tokens: Option<u64>,
) -> Result<Plain, String> {
    plain_with(command, place, prompt, longest, most_tokens, false)
}

/// The same. With `plan`, it ends at once if an API key would be used.
pub fn plain_with(
    mut command: Command,
    place: &Path,
    prompt: String,
    longest: Duration,
    most_tokens: Option<u64>,
    plan: bool,
) -> Result<Plain, String> {
    let mut child = spawn(&mut command, place, prompt)?;
    let errors = child.stderr.take().map(last_words);
    let (over, watch) = mpsc::channel::<()>();
    let pid = child.id();
    let watcher = thread::spawn(move || {
        let late = watch
            .recv_timeout(longest)
            .is_err_and(|e| e == mpsc::RecvTimeoutError::Timeout);
        if late {
            signal(pid, Signal::SIGINT);
            if watch
                .recv_timeout(STOPPING)
                .is_err_and(|e| e == mpsc::RecvTimeoutError::Timeout)
            {
                let _ = killpg(Pid::from_raw(pid as i32), Signal::SIGKILL);
            }
        }
        late
    });
    let mut out = Plain {
        text: String::new(),
        cost: 0.0,
        tokens: Tokens::default(),
        problem: None,
    };
    let mut heard_end = false;
    let mut asked = false;
    let mut another_key = false;
    for line in BufReader::new(child.stdout.take().expect("it is a pipe"))
        .lines()
        .map_while(Result::ok)
    {
        for heard in hear(&line) {
            match heard {
                Heard::Text(text) => out.text.push_str(&text),
                Heard::BlockEnd if !out.text.is_empty() => out.text.push_str("\n\n"),
                Heard::End {
                    problem,
                    cost,
                    tokens,
                } => {
                    heard_end = true;
                    (out.cost, out.tokens) = (cost, tokens);
                    out.problem = problem.map(|p| match p {
                        Problem::Limit => "It reached its spending limit".into(),
                        Problem::Other(words) => words,
                    });
                }
                Heard::Key if plan => {
                    another_key = true;
                    let _ = killpg(Pid::from_raw(pid as i32), Signal::SIGKILL);
                }
                _ => {}
            }
        }
        // Four letters are about one token. The exact number comes only at the end.
        // Asked twice, the program would leave without saying what it cost.
        if !asked && most_tokens.is_some_and(|most| out.text.len() as u64 / 4 > most) {
            asked = true;
            signal(pid, Signal::SIGINT);
        }
    }
    let _ = child.wait();
    drop(over);
    let late = watcher.join().unwrap_or(false);
    let _ = killpg(Pid::from_raw(pid as i32), Signal::SIGKILL);
    if another_key {
        out.problem = Some(ANOTHER_KEY.into());
    } else if late {
        out.problem = Some(format!("It took longer than {} seconds", longest.as_secs()));
    } else if !heard_end {
        let words = errors.and_then(|e| e.join().ok()).unwrap_or_default();
        out.problem = Some(match words.trim() {
            "" => "Claude's program ended without an answer".into(),
            words => words.to_string(),
        });
    }
    out.text = out.text.trim().to_string();
    Ok(out)
}

/// A local model is good for agents only if it can use a tool: here, read a file.
pub fn try_model(office: &Office, program: &Path, model: &Local) -> Result<(), String> {
    let with = Choice {
        model: format!("{}{}", local::PREFIX, model.name),
        effort: "medium".into(),
        thinking: false,
    };
    // Its server may not know the size before the model has worked once
    let model = &Local {
        memory: model.memory.or(Some(LEAST_MEMORY)),
        ..model.clone()
    };
    let word = new_id('w');
    let _in_use = update::in_use(&office.files);
    let place = office.files.state.join("try");
    crate::files::write(&place.join("word.txt"), &word).map_err(|e| e.to_string())?;
    let mut command = claude::command(
        program,
        &office.path,
        &office.files,
        &with,
        std::slice::from_ref(model),
    )?;
    command.args(claude::output_args()).args([
        "--model",
        &model.name,
        "--tools",
        "Read",
        "--allowedTools",
        "Read",
        "--setting-sources",
        "",
        "--strict-mcp-config",
        "--no-session-persistence",
    ]);
    let prompt = "Read the file word.txt in this folder with the Read tool. Answer with only the word in it.";
    let out = plain(command, &place, prompt.into(), TRY_FOR, None);
    let _ = std::fs::remove_dir_all(&place);
    let out = out?;
    match out.problem {
        Some(problem) => Err(format!("{} did not work: {}", model.name, line(&problem))),
        None if out.text.contains(&word) => Ok(()),
        None => Err(format!(
            "{} answered, but could not use a tool, so it cannot work as an agent",
            model.name
        )),
    }
}

/// This program, for the small process that Claude starts.
pub fn own_program() -> Result<std::path::PathBuf, String> {
    env::current_exe().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_that_does_not_stop_is_made_to() {
        let bit = Duration::from_millis(1);
        assert_eq!(harder(STOPPING), None);
        assert_eq!(harder(STOPPING + bit), Some(Signal::SIGTERM));
        assert_eq!(harder(STOPPING * 2), Some(Signal::SIGTERM));
        assert_eq!(harder(STOPPING * 2 + bit), Some(Signal::SIGKILL));
    }

    fn say(script: &str, seconds: u64, most: Option<u64>) -> Plain {
        let mut command = Command::new("bash");
        let text = r#"text() { echo '{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"'"$1"'"}}}'; }
            stop() { echo '{"type":"stream_event","event":{"type":"content_block_stop"}}'; }
            end() { echo '{"type":"result","subtype":"success","is_error":false,"total_cost_usd":0.5,"usage":{}}'; }"#;
        command.args(["-c", &format!("{text}\n{script}")]);
        let place = crate::testing::temp_dir();
        plain(
            command,
            &place,
            String::new(),
            Duration::from_secs(seconds),
            most,
        )
        .unwrap()
    }

    #[test]
    fn a_program_is_heard_to_its_end_but_not_for_ever() {
        let place = crate::testing::temp_dir();
        let say = |script: &str, seconds| {
            let mut command = Command::new("bash");
            command.args(["-c", script]);
            let longest = Duration::from_secs(seconds);
            output(command, &place, "in\n".into(), longest)
        };
        let (worked, said) = say("cat; echo out; echo bad >&2", 20).unwrap();
        assert!(worked);
        assert_eq!(said, "in\nout\n\nbad\n");
        assert!(!say("exit 3", 20).unwrap().0);
        let began = Instant::now();
        let late = say("sleep 15 & wait", 1).unwrap_err();
        assert!(late.contains("longer than 1 seconds"), "{late}");
        // Something that it left running does not keep it
        assert_eq!(
            say("echo out; sleep 15 &", 20).unwrap(),
            (true, "out\n\n".into())
        );
        // It is asked first, so that it can put things back
        let kept = place.join("kept");
        let tidy = format!(
            "trap 'echo x >{}; exit' TERM; while :; do sleep 0.1; done",
            kept.display()
        );
        say(&tidy, 1).unwrap_err();
        assert!(kept.exists());
        assert!(began.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_plain_answer_is_put_together_and_kept_short() {
        let out = say("stop; text One; stop; text Two; stop; end", 20, None);
        assert_eq!((out.text.as_str(), out.cost), ("One\n\nTwo", 0.5));
        assert_eq!(out.problem, None);
        let out = say("echo broken >&2; exit 1", 20, None);
        assert_eq!(out.problem.as_deref(), Some("broken"));
        let out = say("exec sleep 15", 1, None);
        assert!(out.problem.unwrap().contains("longer than 1 seconds"));
        // Eight letters are two tokens
        let wait = "trap 'text no; end; exit' INT; text 12345678; for i in {1..20}; do sleep 0.1; done; text yes; end";
        assert_eq!(say(wait, 20, Some(2)).text, "12345678yes");
        assert_eq!(say(wait, 20, Some(1)).text, "12345678no");
    }

    #[test]
    fn the_end_of_a_conversation_is_told_again() {
        let person = message(From::Person, "Fix the café");
        let you = message(From::Agent, "Done é");
        let mut quiet = message(From::Agent, "");
        quiet.parts.clear();
        let all = [person, you, quiet];
        let told = |most| retell(&all, most).split_once("\n\n").unwrap().1.to_string();
        assert_eq!(told(1000), "Person: Fix the café\n\nYou: Done é");
        assert_eq!(told(7 + 13), "Person: Fix the café\n\nYou: Done é");
        assert_eq!(told(7 + 3), "Person: … fé\n\nYou: Done é");
        // Half a letter is left out
        assert_eq!(told(7 + 1), "You: Done é");
        assert_eq!(told(7), "You: Done é");
        assert_eq!(told(4), "You: … e é");
        assert_eq!(told(0), "");
        // Once something is cut, nothing older follows, even with a byte to spare
        let two = [message(From::Person, "abc"), message(From::Agent, "éé")];
        assert!(retell(&two, 3).ends_with("\n\nYou: … é"));
        assert!(!retell(&two, 3).contains("Person"));
    }

    #[test]
    fn a_conversation_starts_again_only_if_it_has_to() {
        let mut agent = crate::record::tests::agent();
        let (small, big) = (memory::fit_to(16_384), memory::fit_to(65_536));
        assert_eq!(starts_again(&agent, &small, true), None);
        agent.begun = true;
        assert_eq!(starts_again(&agent, &big, false), None);
        assert!(
            starts_again(&agent, &big, true)
                .unwrap()
                .contains("was gone")
        );
        assert!(
            starts_again(&agent, &small, false)
                .unwrap()
                .contains("another setup")
        );
        agent.used = big.size - big.answer;
        assert_eq!(starts_again(&agent, &big, false), None);
        agent.used += 1;
        assert!(
            starts_again(&agent, &big, false)
                .unwrap()
                .contains("too long")
        );
    }

    #[test]
    fn the_time_limit_is_in_minutes() {
        assert!(!is_over(119, 2));
        assert!(is_over(120, 2));
    }
}

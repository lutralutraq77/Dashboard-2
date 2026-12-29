//! Moving an agent to another server. The two servers never talk to each other here: the
//! dashboard, or whoever asks for the move, carries it from one to the other.
//!
//! 1. `get moving` where the agent is, then `get move-fit` for a folder on the other server.
//! 2. `move-pack` where it is: the agent rests, and all it takes along is put in one file.
//! 3. `get move-part` here and `do move-part` there, until the whole file is there.
//! 4. `move-in` there: the agent has its chat, folder and branch, but does nothing yet.
//! 5. `move-done` where it was: it leaves the list. Its chat and branch stay as they are.
//! 6. `move-go` there: it may work.
//!
//! If the line breaks before 5, `move-cancel` on both sides puts everything back.

use std::{
    fs,
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

use plugin_kit::{Answer, Refusal};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    attach::Attached,
    files::{Chat, Message, is_id, new_id, now},
    git,
    office::{Done, Office, State, blank, message, no, sentence},
    record::{
        Agent, Branch, Choice, From, Level, LogLine, Moving, Queued, Rights, RoleCopy, Status,
        Step, line,
    },
    settings::{
        HIGHEST_LIMIT, LIMIT, LOG_LINES, LONGEST_MESSAGE, LONGEST_NOTE, LONGEST_ROLE, MINUTES,
        MOST_AGENTS, MOST_ARRIVING, MOST_ATTACHED, MOST_FILES, MOST_MINUTES, MOST_MOVED,
        MOST_STEPS, MOST_WAITING, MOVE_KEPT, MOVE_PART,
    },
};

/// The first line of the file. Files that a person attached stay behind. The rest of it is a Git bundle, if there is one.
#[derive(Deserialize, Serialize)]
struct Pack {
    agent: Agent,
    /// The chats of its conversation, with the one on screen.
    chats: Vec<(Chat, Vec<Message>)>,
    work: Option<Work>,
}

/// The agent's branch, for a server that has the same project.
#[derive(Deserialize, Serialize)]
struct Work {
    head: String,
    /// False if the other server has every commit already.
    bundled: bool,
}

/// What `move-in` needs to know.
pub struct Arrival<'a> {
    pub journey: &'a str,
    pub size: u64,
    pub folder: &'a str,
    /// Where the agent comes from.
    pub server: &'a str,
    /// It is the other server that asks, so the limits of `link.rs` count.
    pub linked: bool,
    pub model: Option<String>,
    pub effort: Option<String>,
}

fn failed(error: io::Error) -> Refusal {
    sentence(error.to_string())
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn from_hex(text: &str) -> Option<Vec<u8>> {
    let digit = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    let pairs = text.as_bytes().chunks(2);
    pairs
        .map(|p| Some(digit(p[0])? << 4 | digit(*p.get(1)?)?))
        .collect()
}

fn is_server(name: &str) -> bool {
    !name.trim().is_empty() && name.len() <= 60 && !name.chars().any(char::is_control)
}

/// Why an agent cannot leave now, if so.
fn stops(state: &State) -> Option<Refusal> {
    if state.agent.attempt.is_some() {
        Some(no("This is one of several tries.").hint("Keep one first. That one can move."))
    } else if state.agent.moving.as_ref().is_some_and(|m| m.arrived) {
        Some(no("This agent is still arriving."))
    } else if let Some(helper) = &state.agent.helper {
        let words = format!("It has a helper on {}.", helper.server);
        Some(no(words).hint("Let it work on one server first."))
    } else if let Some(lead) = &state.agent.leads {
        let words = format!("It is the helper of {} on {}.", lead.title, lead.server);
        Some(no(words).hint("Take it away from that agent first."))
    } else if state.busy {
        Some(no("The agent is working.").hint("Stop it first."))
    } else if !state.agent.asks.is_empty() {
        Some(no("The agent waits for an answer.").hint("Answer it first."))
    } else {
        None
    }
}

/// The agent as it is here, from what the other server sent. That could be anything, so only
/// what is known to be harmless comes in: no permissions, no open questions, no paths.
fn welcome(sent: Agent, new: &Arrival, folder: &Path, with: Choice) -> Agent {
    let (cost, helped) = (sent.cost.max(0.0), sent.helped.max(0.0));
    let (limit, minutes) = match new.linked {
        true => (
            sent.limit.min(cost + helped + LIMIT),
            sent.minutes.min(MINUTES),
        ),
        false => (sent.limit, sent.minutes),
    };
    let mut agent = Agent {
        title: line(&sent.title),
        task: clip(&sent.task, LONGEST_MESSAGE),
        folder: folder.display().to_string(),
        limit: limit.clamp(0.01, HIGHEST_LIMIT),
        minutes: minutes.clamp(1, MOST_MINUTES),
        status: match sent.status {
            Status::Running | Status::Blocked => Status::Paused,
            status => status,
        },
        worked: sent.worked,
        summary: clip(&sent.summary, LONGEST_MESSAGE),
        steps: sent.steps.into_iter().take(MOST_STEPS).map(plain).collect(),
        next_step: sent.next_step,
        log: sent
            .log
            .into_iter()
            .take(LOG_LINES)
            .map(|l| LogLine {
                text: line(&l.text),
                ..l
            })
            .collect(),
        tokens: sent.tokens,
        cost,
        helped,
        // Its conversation is on the other server, so it gets a new one with the last part
        begun: sent.begun,
        plan_changed: sent.plan_changed,
        role: sent.role.map(|role| RoleCopy {
            name: line(&role.name),
            text: clip(&role.text, LONGEST_ROLE),
        }),
        pin: clip(&sent.pin, LONGEST_NOTE),
        // Less than usual comes along, more does not
        rights: sent.rights.filter(|r| *r != Rights::Edit),
        due: sent.due,
        tests: line(&sent.tests),
        moving: Some(Moving {
            id: new.journey.into(),
            server: new.server.into(),
            arrived: true,
        }),
        ..blank(new_id('a'), with.clone(), now())
    };
    agent.queue = sent
        .queue
        .into_iter()
        .take(MOST_WAITING)
        .map(|message| Queued {
            id: new_id('m'),
            text: with_lost_files(&message, &sent.files),
            with: with.clone(),
            // So that a person here can take it back
            answer: false,
            by: line(&message.by),
            ..message
        })
        .collect();
    agent
}

/// A waiting message, with a word about its files. Those stay on the other server.
fn with_lost_files(message: &Queued, files: &[Attached]) -> String {
    let its = files.iter().filter(|f| f.to == message.id);
    let names: Vec<_> = its.take(MOST_ATTACHED).map(|f| line(&f.name)).collect();
    let text = clip(&message.text, LONGEST_MESSAGE);
    match names.is_empty() {
        true => text,
        false => format!(
            "{text}\n\n(Files that did not come along from the other server: {})",
            names.join(", ")
        ),
    }
}

fn clip(text: &str, most: usize) -> String {
    text.chars().take(most).collect()
}

/// A step with texts of a usual length.
fn plain(step: Step) -> Step {
    Step {
        id: line(&step.id),
        title: line(&step.title),
        goal: line(&step.goal),
        on: line(&step.on),
        about: clip(&step.about, LONGEST_ROLE),
        note: clip(&step.note, LONGEST_ROLE),
        files: step.files.into_iter().take(MOST_FILES).collect(),
        ..step
    }
}

/// Leaves out the commits of steps that are not in the project here.
fn forget_commits(agent: &mut Agent, is_here: impl Fn(&str) -> bool) {
    for step in &mut agent.steps {
        let is_here = |c: &Option<String>| c.as_deref().is_none_or(&is_here);
        if !(is_here(&step.start) && is_here(&step.end)) {
            (step.start, step.end) = (None, None);
            step.files.clear();
        }
    }
}

impl Office {
    /// Refuses to touch an agent that is on its way.
    pub fn stays(&self, id: &str) -> Done {
        match &self.desk(id)?.lock().agent.moving {
            None => Ok(()),
            Some(moving) => {
                let way = if moving.arrived { "from" } else { "to" };
                let words = format!("This agent is being moved {way} {}.", moving.server);
                Err(no(words).hint("Wait until that is over, or cancel the move."))
            }
        }
    }

    /// What the other server has to know to say whether an agent fits there.
    pub fn about_move(&self, id: &str) -> Answer {
        let desk = self.desk(id)?;
        let (agent, stops) = {
            let state = desk.lock();
            (state.agent.clone(), stops(&state))
        };
        let branch = agent.branch.as_ref();
        let roots = branch.map(|b| git::roots(Path::new(&b.repo)));
        Ok(json!({
            "folder": agent.folder,
            "branch": branch.map(|b| &b.name),
            "roots": roots.unwrap_or_default(),
            "model": agent.with.model,
            "moving": agent.moving,
            "stops": stops,
        }))
    }

    /// Whether a folder here is good for an agent of the other server.
    pub fn fits_here(&self, folder: &str, roots: &[String], model: Option<&str>) -> Answer {
        let folder = self.folder(folder)?;
        let found = git::repository(&folder);
        let same = found.as_ref().is_some_and(|(repo, _)| {
            let here = git::roots(repo);
            here.iter().any(|root| roots.contains(root))
        });
        let have = match &found {
            Some((repo, _)) if same => git::newest(repo),
            _ => Vec::new(),
        };
        let problem = model.and_then(|model| {
            let with = Choice {
                model: model.into(),
                effort: "medium".into(),
                thinking: false,
            };
            self.check_choice(&with).err()
        });
        Ok(json!({
            "folder": folder,
            "base": found.map(|(_, base)| base),
            "same": same,
            "have": have,
            "model_problem": problem,
            "full": self.desks().len() >= MOST_AGENTS,
        }))
    }

    fn leaving(&self, journey: &str) -> PathBuf {
        self.files.leaving().join(format!("{journey}.pack"))
    }

    fn arriving(&self, journey: &str) -> Done<PathBuf> {
        match is_id(journey) {
            true => Ok(self.files.arriving().join(format!("{journey}.pack"))),
            false => Err(no("That is not the name of a move.").field("move")),
        }
    }

    /// Puts an agent to rest and packs what it takes along. Its branch goes along if `have`
    /// names commits of the same project on the other server.
    pub fn pack(&self, id: &str, server: &str, have: &[String]) -> Answer {
        if !is_server(server) {
            return Err(no("Say which server it goes to.").field("server"));
        }
        let desk = self.desk(id)?;
        let journey = new_id('v');
        let agent = {
            let _alone = self.changing.write().unwrap_or_else(|e| e.into_inner());
            let mut state = desk.lock();
            if let Some(refusal) = stops(&state) {
                return Err(refusal);
            }
            self.no_command(id)?;
            let moving = Moving {
                id: journey.clone(),
                server: server.into(),
                arrived: false,
            };
            if let Some(before) = state.agent.moving.replace(moving) {
                let _ = fs::remove_file(self.leaving(&before.id));
            }
            self.changed(&mut state);
            state.agent.clone()
        };
        // Git can take a while, so this part does not hold the desk
        let file = self.leaving(&journey);
        let packed = self.write_pack(&agent, have, &file);
        let mut state = desk.lock();
        let is_on = |m: &Moving| m.id == journey;
        let goes_on = state.agent.moving.as_ref().is_some_and(is_on);
        let refusal = match packed {
            Ok(answer) if goes_on => return Ok(with_name(answer, &journey)),
            Ok(_) => no("The move was cancelled."),
            Err(problem) => sentence(problem),
        };
        let _ = fs::remove_file(file);
        if goes_on {
            state.agent.moving = None;
            self.changed(&mut state);
        }
        Err(refusal)
    }

    fn write_pack(&self, agent: &Agent, have: &[String], file: &Path) -> Result<Value, String> {
        let words = |e: io::Error| e.to_string();
        fs::create_dir_all(self.files.leaving()).map_err(words)?;
        let bundle = file.with_extension("bundle");
        let work = match &agent.branch {
            Some(branch) if !have.is_empty() => Some(bundle_up(branch, have, &bundle)?),
            _ => None,
        };
        let mut chats = self.files.chats();
        chats.retain(|c| c.session == agent.session || c.id == agent.chat);
        let chats = chats.into_iter().map(|chat| {
            let messages = self.files.messages(&chat.id);
            (chat, messages)
        });
        let pack = Pack {
            agent: agent.clone(),
            chats: chats.collect(),
            work,
        };
        let first = serde_json::to_string(&pack).map_err(|e| e.to_string())?;
        crate::files::write(file, &format!("{first}\n")).map_err(words)?;
        if pack.work.as_ref().is_some_and(|w| w.bundled) {
            let copied = fs::OpenOptions::new()
                .append(true)
                .open(file)
                .and_then(|mut out| io::copy(&mut fs::File::open(&bundle)?, &mut out));
            let _ = fs::remove_file(&bundle);
            copied.map_err(words)?;
        }
        let size = fs::metadata(file).map_err(words)?.len();
        if size > MOST_MOVED {
            return Err(format!(
                "What it takes along is {} MB, and {} MB is the most",
                size / 1024 / 1024,
                MOST_MOVED / 1024 / 1024
            ));
        }
        Ok(json!({ "size": size, "branch": pack.work.is_some() }))
    }

    /// The record of the move that an agent is in, if it is this one.
    fn moving(&self, id: &str, journey: &str, arrived: bool) -> Done<Agent> {
        let agent = self.desk(id)?.lock().agent.clone();
        let is_it = |m: &Moving| m.id == journey && m.arrived == arrived;
        match agent.moving.as_ref().is_some_and(is_it) {
            true => Ok(agent),
            false => Err(no("This agent is not in that move.").field("move")),
        }
    }

    /// One part of what leaves, from byte `at`.
    pub fn part(&self, id: &str, journey: &str, at: u64) -> Answer {
        self.moving(id, journey, false)?;
        let mut open = fs::File::options();
        let file = open.read(true).write(true).open(self.leaving(journey));
        let mut file = file.map_err(failed)?;
        // Still in use, see `tidy_moves`
        let _ = file.set_modified(SystemTime::now());
        let size = file.metadata().map_err(failed)?.len();
        file.seek(SeekFrom::Start(at)).map_err(failed)?;
        let mut data = Vec::new();
        let mut part = file.take(MOVE_PART as u64);
        part.read_to_end(&mut data).map_err(failed)?;
        Ok(json!({ "data": to_hex(&data), "size": size }))
    }

    /// Adds a part to what arrives, and says how much is there. A part that came before, or
    /// too early, changes nothing.
    pub fn take_part(&self, journey: &str, at: u64, data: &str) -> Answer {
        let path = self.arriving(journey)?;
        let data = from_hex(data)
            .filter(|d| d.len() <= MOVE_PART)
            .ok_or_else(|| no("This part cannot be read.").field("data"))?;
        let _turn = self.arriving.lock().unwrap_or_else(|e| e.into_inner());
        self.tidy_moves();
        let size = fs::metadata(&path).map_or(0, |m| m.len());
        if at != size {
            return Ok(json!({ "have": size }));
        }
        let size = size + data.len() as u64;
        if size > MOST_MOVED {
            return Err(no("That is too much for one agent."));
        }
        if !path.exists() {
            let others = fs::read_dir(self.files.arriving()).map_or(0, Iterator::count);
            if others >= MOST_ARRIVING {
                return Err(no("Other agents are arriving here.").hint("Try again later."));
            }
            crate::files::write(&path, "").map_err(failed)?;
        }
        let mut file = fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .map_err(failed)?;
        file.write_all(&data).map_err(failed)?;
        Ok(json!({ "have": size }))
    }

    /// Gives an agent that arrived its folder, branch and chat. It does nothing before
    /// `move_go`.
    pub fn move_in(self: &Arc<Self>, new: Arrival) -> Answer {
        let path = self.arriving(new.journey)?;
        if !is_server(new.server) {
            return Err(no("Say which server it comes from.").field("server"));
        }
        let _turn = self.arriving.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(agent) = self.landed(new.journey) {
            return Ok(arrived(&agent));
        }
        if fs::metadata(&path).map_or(0, |m| m.len()) != new.size {
            return Err(no("Not all of it is here yet.").hint("Send the parts that are missing."));
        }
        if self.desks().len() >= MOST_AGENTS {
            return Err(no(format!("There can be {MOST_AGENTS} agents at most."))
                .hint("Remove one that is done."));
        }
        let folder = self.folder(new.folder)?;
        let bundle = path.with_extension("bundle");
        let pack = open_pack(&path, &bundle)?;
        let settled = self.unpack(&new, pack, &folder, &bundle);
        let _ = fs::remove_file(&bundle);
        let agent = settled?;
        let _ = fs::remove_file(&path);
        Ok(arrived(&agent))
    }

    fn unpack(
        self: &Arc<Self>,
        new: &Arrival,
        pack: Pack,
        folder: &Path,
        bundle: &Path,
    ) -> Done<Agent> {
        let Pack { agent, chats, work } = pack;
        let mut with = agent.with.clone();
        if let Some(model) = &new.model {
            with.model = model.clone();
        }
        if let Some(effort) = &new.effort {
            with.effort = effort.clone();
        }
        self.check_choice(&with)?;
        let old_chat = agent.chat.clone();
        let (had_branch, signed) = (agent.branch.is_some(), agent.signed.clone());
        let mut agent = welcome(agent, new, folder, with);
        let mut came_along = "You have no branch of your own here.";
        if had_branch {
            let found = git::repository(folder);
            agent.branch = match (&work, found) {
                (Some(work), Some((repo, base))) => {
                    came_along = "Your branch came along with your changes.";
                    // The buttons have seen what is in it
                    agent.signed = line(&signed);
                    agent.foreign = true;
                    let bundle = work.bundled.then_some(bundle);
                    Some(self.bring(&agent, &repo, &base, &work.head, bundle)?)
                }
                (Some(_), None) => {
                    return Err(no("This folder has no Git project for the agent's branch.")
                        .field("folder"));
                }
                (None, Some((repo, base))) => {
                    came_along = "You have a new branch. Your changes from before did not come \
                                  along.";
                    let head = git::head(&repo).map_err(sentence)?;
                    let made = self.own_branch(&agent, &repo, &base, &head);
                    Some(made.map_err(sentence)?)
                }
                (None, None) => {
                    came_along = "This folder has no Git project, so you have no branch here. \
                                  Your changes from before did not come along.";
                    None
                }
            };
        }
        let tree = agent.branch.as_ref().map(|b| PathBuf::from(&b.tree));
        forget_commits(&mut agent, |commit| {
            tree.as_ref().is_some_and(|t| git::holds(t, commit))
        });
        agent.moved = format!(
            "You were moved here from the server {}. {came_along} The project is in another \
             folder now, and files that Git ignores did not come along. Look at what is there \
             before you go on.",
            new.server
        );
        for (chat, messages) in chats {
            let id = match chat.id == old_chat {
                true => agent.chat.clone(),
                false => new_id('c'),
            };
            let here = Chat {
                id: id.clone(),
                agent: agent.id.clone(),
                title: agent.title.clone(),
                folder: agent.folder.clone(),
                with: agent.with.clone(),
                session: agent.session.clone(),
                spent: 0.0,
                used: 0,
                role: agent.role.clone(),
                ..chat
            };
            let saved = self.files.save_chat(&here).and_then(|()| {
                let mut all = messages.iter();
                all.try_for_each(|m| self.files.say(&id, m))
            });
            if let Err(error) = saved {
                crate::tries::undo(&agent);
                self.forget_chats(&agent);
                return Err(failed(error));
            }
        }
        self.settle_in(vec![agent.clone()]);
        let desk = self.desk(&agent.id)?;
        for line in &agent.log {
            let _ = self.files.log(&agent.id, line);
        }
        self.look(&desk);
        let mut state = desk.lock();
        let words = format!("Arrived from {}", new.server);
        self.log(&mut state.agent, Level::Info, &words);
        self.changed(&mut state);
        Ok(state.agent.clone())
    }

    /// Makes the branch that came along, and the agent's own copy of it.
    fn bring(
        &self,
        agent: &Agent,
        repo: &Path,
        base: &str,
        head: &str,
        bundle: Option<&Path>,
    ) -> Done<Branch> {
        let name = git::free_branch(repo, &agent.title);
        git::take(repo, &name, head, bundle).map_err(|e| {
            sentence(e).hint("Is it the same project? The agent can also go there without it.")
        })?;
        let from = git::shared(repo, &name, base);
        let made =
            from.and_then(|from| self.own_branch_named(agent, repo, base, &from, name.clone()));
        made.map_err(|problem| {
            let _ = git::delete_branch(repo, &name);
            sentence(problem)
        })
    }

    /// The agent that arrived with a move, if it is still held.
    fn landed(&self, journey: &str) -> Option<Agent> {
        let is_it = |m: &Moving| m.arrived && m.id == journey;
        let agents = self.desks().into_iter().map(|d| d.lock().agent.clone());
        let mut held = agents.filter(|a| a.moving.as_ref().is_some_and(is_it));
        held.next()
    }

    /// Deletes an agent that arrived and is still held. The first one is where it was.
    fn send_back(&self, agent: &Agent) -> Done {
        self.take_off(&agent.id, true)?;
        self.forget_chats(agent);
        Ok(())
    }

    /// A person here trusts a folder, and with it the branches that came from elsewhere.
    pub fn trust_arrived(&self, folder: &Path) {
        for desk in self.desks() {
            let mut state = desk.lock();
            if state.agent.foreign && Path::new(&state.agent.folder) == folder {
                state.agent.foreign = false;
                self.changed(&mut state);
            }
        }
    }

    fn forget_chats(&self, agent: &Agent) {
        for chat in self.files.chats() {
            if chat.agent == agent.id
                && let Err(error) = self.files.delete_chat(&chat)
            {
                eprintln!("could not delete a chat: {error}");
            }
        }
    }

    /// The agent is on the other server now, so it leaves the list here.
    pub fn move_done(&self, id: &str, journey: &str) -> Done {
        let agent = self.moving(id, journey, false)?;
        self.take_off(id, false)?;
        let _ = fs::remove_file(self.leaving(journey));
        let server = agent.moving.map_or(String::new(), |m| m.server);
        let words = message(
            From::Agent,
            &format!("Moved to {server}. It goes on there."),
        );
        // The move is over, so this must not look as if it failed
        if let Err(error) = self.files.say(&agent.chat, &words) {
            eprintln!("could not write to a chat: {error}");
        }
        Ok(())
    }

    /// Lets an agent that arrived work here. With `on` it goes on at once.
    pub fn move_go(self: &Arc<Self>, id: &str, journey: &str, on: bool) -> Done {
        let agent = self.moving(id, journey, true)?;
        if on {
            self.check_choice(&agent.with)?;
        }
        let desk = self.desk(id)?;
        let mut state = desk.lock();
        state.agent.moving = None;
        self.changed(&mut state);
        drop(state);
        match on {
            true => self.go_on(id),
            false => {
                self.start(&desk);
                Ok(())
            }
        }
    }

    /// Puts everything back as it was before the move: what arrived is deleted, and the agent
    /// that was leaving stays.
    pub fn move_cancel(self: &Arc<Self>, id: &str, journey: &str) -> Done {
        let arriving = self.arriving(journey)?;
        if id.is_empty() {
            let _turn = self.arriving.lock().unwrap_or_else(|e| e.into_inner());
            let _ = fs::remove_file(arriving);
            // The answer to move-in may have been lost, and with it the agent's name
            let landed = self.landed(journey);
            return landed.map_or(Ok(()), |agent| self.send_back(&agent));
        }
        if let Ok(agent) = self.moving(id, journey, true) {
            return self.send_back(&agent);
        }
        self.moving(id, journey, false)?;
        let desk = self.desk(id)?;
        let mut state = desk.lock();
        state.agent.moving = None;
        self.changed(&mut state);
        drop(state);
        let _ = fs::remove_file(self.leaving(journey));
        self.start(&desk);
        Ok(())
    }

    /// Deletes what moves left behind that nobody finished.
    pub fn tidy_moves(&self) {
        for folder in [self.files.leaving(), self.files.arriving()] {
            for file in fs::read_dir(folder).into_iter().flatten().flatten() {
                let changed = file.metadata().and_then(|m| m.modified());
                let age = changed.ok().and_then(|t| t.elapsed().ok());
                if age.is_some_and(|age| age > MOVE_KEPT) {
                    let _ = fs::remove_file(file.path());
                }
            }
        }
    }
}

fn with_name(mut answer: Value, journey: &str) -> Value {
    answer["move"] = journey.into();
    answer
}

fn arrived(agent: &Agent) -> Value {
    json!({
        "id": agent.id,
        "branch": agent.branch.as_ref().map(|b| &b.name),
        "limit": agent.limit,
        "minutes": agent.minutes,
    })
}

/// Commits what is open in the agent's own copy, and packs what the other server lacks.
fn bundle_up(branch: &Branch, have: &[String], file: &Path) -> Result<Work, String> {
    let (repo, tree) = (Path::new(&branch.repo), Path::new(&branch.tree));
    let was_merged = !tree.exists();
    if was_merged {
        git::add_tree(repo, tree, &branch.name, &branch.from)?;
    }
    let head = git::commit(tree, "Work that was not finished", "");
    let work = head.and_then(|head| {
        let bundled = git::bundle(tree, file, have)?;
        Ok(Work { head, bundled })
    });
    if was_merged {
        // `workplace` makes it again if the agent stays
        git::remove_tree(repo, tree)?;
    }
    work
}

/// Reads the first line of what arrived, and puts the rest in a file of its own.
fn open_pack(path: &Path, bundle: &Path) -> Done<Pack> {
    let mut file = BufReader::new(fs::File::open(path).map_err(failed)?);
    let mut first = Vec::new();
    file.read_until(b'\n', &mut first).map_err(failed)?;
    let pack: Pack = serde_json::from_slice(&first).map_err(|e| {
        eprintln!("an agent that arrived cannot be read: {e}");
        no("What arrived cannot be read.").hint("Is this plugin the same version on both servers?")
    })?;
    if pack.work.as_ref().is_some_and(|w| w.bundled) {
        crate::files::write(bundle, "").map_err(failed)?;
        let out = fs::OpenOptions::new().append(true).open(bundle);
        out.and_then(|mut out| io::copy(&mut file, &mut out))
            .map_err(failed)?;
    }
    Ok(pack)
}

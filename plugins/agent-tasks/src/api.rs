//! The requests of the page. A request with `do` changes something; one with `get` only reads.
//! Text commands become the same requests in `commands.rs`, so both go through these checks.

use std::{fs, path::Path, sync::Arc, thread};

use plugin_kit::{Answer, Caller, Event, Events, Link, Program};
use serde::{Deserialize, Deserializer, de::Error};
use serde_json::{Value, json};

use crate::{
    boxes, commands, git,
    helpers::{Setup, hello},
    lists::{self, Button, Item, Role},
    local::Local,
    memory,
    models::Known,
    moves::Arrival,
    office::{Done, New, Office, Way, no, sentence, text_of},
    plan::Plan,
    record::{Choice, From, Helper, Level, Need, Rights, RoleCopy, Status, StepStatus},
    run::How,
    settings::{CHATS_SHOWN, LIMIT, LONGEST_MESSAGE, LONGEST_NOTE, MINUTES, usual_effort},
};

pub struct Api(pub Arc<Office>);

impl Program for Api {
    fn answer(&self, caller: &Caller, request: Value) -> Answer {
        self.0.answer_request(caller, request)
    }

    fn events(&self) -> Option<&Events> {
        Some(&self.0.events)
    }

    /// What happens in a box stays on its server.
    fn hears(&self, caller: &Caller, event: &Event) -> bool {
        caller.via.is_none() || event.kind != boxes::NEWS
    }

    fn link(&self) -> Option<&Link> {
        Some(&self.0.courier.dashboard)
    }

    /// `helping.rs` says what they may do.
    fn is_open_to_programs(&self) -> bool {
        true
    }

    /// `link.rs` says what they may do.
    fn is_open_to_other_servers(&self) -> bool {
        true
    }
}

/// What a request can carry. Each request uses some of these.
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Fields {
    /// The agent it is about.
    pub id: String,
    text: String,
    title: String,
    folder: String,
    model: Option<String>,
    effort: Option<String>,
    thinking: Option<bool>,
    pub limit: Option<f64>,
    pub minutes: Option<u32>,
    pub own_copy: Option<bool>,
    ask: String,
    question: usize,
    all: bool,
    pub how: String,
    step: Option<String>,
    path: String,
    item: String,
    chat: String,
    find: String,
    key: String,
    /// What agents use from now on: plan or key.
    uses: String,
    on: bool,
    branch_too: bool,
    name: String,
    via: String,
    url: String,
    think: bool,
    role: String,
    /// How often one task is tried, and with what. See `ways`.
    tries: Value,
    /// A size, as a person writes it.
    memory: String,
    /// The name that a role or button had before.
    was: Option<String>,
    /// A random name for a request that may come twice. It is done once.
    once: String,
    /// The other server of a move, the name of the move, and its parts: see `moves.rs`.
    server: String,
    #[serde(rename = "move")]
    journey: String,
    at: u64,
    size: u64,
    data: String,
    roots: Vec<String>,
    /// For a new agent: a helper on another server.
    help: Option<Setup>,
    have: Vec<String>,
    /// What an agent may do without asking.
    pub rights: Option<Rights>,
    /// Uploaded files for a message. As text: their names with commas.
    #[serde(deserialize_with = "names")]
    files: Vec<String>,
}

/// What only a person may do. An agent that answers its own questions has no use for them.
const ONLY_PEOPLE: [&str; 39] = [
    "rights",
    "run",
    "run-stop",
    "queue-edit",
    "queue-move",
    "both",
    "both-end",
    "answer",
    "allow",
    "merge",
    "step-move",
    "step-skip",
    "stop",
    "continue",
    "trust",
    "key",
    "account",
    "limits",
    "remove",
    "chat-delete",
    "model-add",
    "model-remove",
    "clear",
    "unqueue",
    "pin",
    "keep",
    "role-save",
    "role-remove",
    "button-save",
    "button-remove",
    "model-memory",
    "model-ask",
    "update",
    "move-pack",
    "move-part",
    "move-in",
    "move-done",
    "move-go",
    "move-cancel",
];

impl Office {
    pub fn answer_request(self: &Arc<Self>, caller: &Caller, request: Value) -> Answer {
        if caller.is_program() {
            return self.answer_program(caller, request);
        }
        if boxes::is_for(&request) {
            return self.answer_for_boxes(caller, request);
        }
        if let Some(command) = request["command"].as_str() {
            let request = commands::read(command)?;
            return match request["get"] == "help" {
                true => Ok(json!({ "commands": commands::help() })),
                false => self.answer_request(caller, request),
            };
        }
        if let Some(tile) = request["tile"].as_str() {
            return self.tile(tile, &request["settings"]);
        }
        let mut fields: Fields = serde_json::from_value(request.clone())
            .map_err(|e| no(format!("The request has a field that does not fit: {e}")))?;
        if fields.text.len() > LONGEST_MESSAGE {
            return Err(no("That is too long.").field("text"));
        }
        fields.model = fields.model.map(|m| self.model(&m));
        match (request["get"].as_str(), request["do"].as_str()) {
            (Some(what), None) => self.get(what, &fields),
            (None, Some(what)) => {
                if !caller.is_person() && ONLY_PEOPLE.contains(&what) {
                    return Err(no("Only a person can do that.").hint("Ask them."));
                }
                if let Some(via) = &caller.via {
                    self.may(via, what, &fields)?;
                }
                let once = fields.once.clone();
                self.answered.once(&once, || match what {
                    "role-save" => {
                        self.with_roles(|file| self.save_role(file, &fields, request.clone()))
                    }
                    "button-save" => {
                        let _turn = crate::local::turn();
                        self.save_item::<Button>(&self.files.buttons(), &fields, &request)
                    }
                    _ => self.act(caller, what, fields),
                })
            }
            _ => Err(no("That request is not known here.").hint("The command help lists all.")),
        }
    }

    fn get(&self, what: &str, f: &Fields) -> Answer {
        let live = |id: &str| -> Done<Value> {
            let desk = self.desk(id)?;
            let state = desk.lock();
            Ok(json!(state.live.as_ref().map(|l| &l.message)))
        };
        Ok(match what {
            "everything" => self.everything(),
            "agent" => json!({ "agent": self.view(&self.desk(&f.id)?.lock()) }),
            "chat" => {
                let chat = self.desk(&f.id)?.lock().agent.chat.clone();
                json!({ "chat": chat, "messages": self.files.messages(&chat), "live": live(&f.id)? })
            }
            "chats" => json!({ "chats": self.find_chats(&f.find) }),
            "past-chat" => {
                let chat = self
                    .files
                    .chat(&f.chat)
                    .ok_or_else(|| no("There is no such chat."))?;
                json!({ "chat": chat, "messages": self.files.messages(&chat.id) })
            }
            "run" => {
                self.desk(&f.id)?;
                json!({ "run": self.last_command(&f.id) })
            }
            "diff" => json!({ "diff": self.diff(&f.id, f.step.as_deref(), &f.path)? }),
            "log" => {
                self.desk(&f.id)?;
                json!({ "log": self.files.whole_log(&f.id) })
            }
            "folder" => self.about_folder(&f.folder)?,
            "fit" => json!({ "fit": memory::fit_to(size(&f.memory)?) }),
            "moving" => self.about_move(&f.id)?,
            "move-part" => self.part(&f.id, &f.journey, f.at)?,
            "move-fit" => self.fits_here(&f.folder, &f.roots, f.model.as_deref())?,
            "folders" => json!({ "folders": self.folders(&f.folder) }),
            _ => return Err(no(format!("There is nothing called {what} to get."))),
        })
    }

    fn act(self: &Arc<Self>, caller: &Caller, what: &str, f: Fields) -> Answer {
        let id = f.id.as_str();
        let moves = what.starts_with("move-");
        let helper = self.asked_for_helper(caller, what, &f)?;
        // Nothing changes while an agent is packed, or that change would be lost
        let _open = (!moves).then(|| self.changing.read().unwrap_or_else(|e| e.into_inner()));
        if !(id.is_empty() || moves || what == "seen") {
            self.stays(id)?;
        }
        let step = f.step.clone().unwrap_or_default();
        match what {
            "start" => {
                let (mut ways, role) = self.ways(&f)?;
                let own_copy = f.own_copy == Some(true) || ways.len() > 1;
                let limit = role.as_ref().map_or(LIMIT, |r| r.limit);
                let minutes = role.as_ref().map_or(MINUTES, |r| r.minutes);
                let (mut limit, mut minutes) =
                    (f.limit.unwrap_or(limit), f.minutes.unwrap_or(minutes));
                if caller.via.is_some() {
                    // A role can bring more than another server may give
                    (limit, minutes) = (limit.min(LIMIT), minutes.min(MINUTES));
                }
                if caller.via.is_some() || !caller.is_person() {
                    let most = Rights::usual(own_copy);
                    for way in &mut ways {
                        way.rights = way.rights.filter(|r| *r <= most);
                    }
                }
                let ids = self.create(New {
                    task: f.text,
                    title: f.title,
                    folder: f.folder,
                    own_copy,
                    files: f.files,
                    ways,
                    limit,
                    minutes,
                    news: helper.as_ref().map(hello).unwrap_or_default(),
                    helper,
                    leads: None,
                })?;
                return Ok(json!({ "id": ids[0], "ids": ids }));
            }
            "send" => {
                let now = self.desk(id)?.lock().agent.with.clone();
                let model = f.model.clone().unwrap_or(now.model.clone());
                self.send(id, &f.text, choice(Some(&now), &f, model), &f.files)?;
            }
            "choose" => {
                let now = self.desk(id)?.lock().agent.with.clone();
                let model = f.model.clone().unwrap_or(now.model.clone());
                self.choose(id, choice(Some(&now), &f, model))?;
            }
            "stop" => self.stop(id)?,
            "continue" => self.go_on(id)?,
            "again" => self.again(id)?,
            "answer" => self.answer(id, &f.ask, f.question, &f.text, f.all)?,
            "allow" => {
                let how = match f.how.as_str() {
                    "once" => How::Once,
                    "always" => How::Always,
                    "no" => How::No(f.text),
                    _ => return Err(no("Say how: once, always or no.").field("how")),
                };
                self.allow(id, &f.ask, how)?;
            }
            "unqueue" => self.set(id, |agent| {
                match agent.unqueue(|m| m.id == f.item && !m.answer) {
                    0 => return Err("that message is not waiting any more".into()),
                    _ => self.drop_files(agent, std::slice::from_ref(&f.item)),
                }
                Ok(())
            })?,
            "clear" => self.set(id, |agent| {
                let waiting = agent.queue.iter().filter(|m| !m.answer);
                let waiting: Vec<_> = waiting.map(|m| m.id.clone()).collect();
                agent.unqueue(|m| !m.answer);
                self.drop_files(agent, &waiting);
                Ok(())
            })?,
            "queue-edit" => self.set(id, |agent| agent.edit_waiting(&f.item, &f.text))?,
            "queue-move" => self.set(id, |agent| match f.how.as_str() {
                "up" | "down" => agent.move_waiting(&f.item, f.how == "up"),
                _ => Err("say how: up or down".into()),
            })?,
            "attach" => return self.attach(&f.item, &f.name, f.at, &f.data),
            "detach" => self.detach(&f.item)?,
            "rights" => {
                let wanted = f.rights;
                let wanted = wanted
                    .ok_or_else(|| no("Say what it may do: read, ask or edit.").field("rights"))?;
                let desk = self.desk(id)?;
                let mut state = desk.lock();
                if state.agent.rights() != wanted {
                    let words = match wanted {
                        Rights::Read => "From its next message on it may only read",
                        Rights::Ask => "From its next message on it asks before each change",
                        Rights::Edit => "From its next message on it changes files without asking",
                    };
                    if wanted < state.agent.rights() {
                        // An "always allow" from before would still let it do more
                        state.agent.grants.clear();
                    }
                    state.agent.rights = Some(wanted);
                    state.agent.lead_rights = None;
                    self.log(&mut state.agent, Level::Info, words);
                    self.changed(&mut state);
                }
            }
            "run" => return self.run_by_hand(id, &f.text),
            "run-stop" => self.stop_command(id)?,
            "step-add" => self.set(id, |agent| {
                agent.add_step(&f.text, "", From::Person, None).map(drop)
            })?,
            "step-move" => self.set(id, |agent| agent.move_step(&step, f.how == "up"))?,
            "step-skip" => self.set(id, |agent| agent.skip_step(&step, f.on))?,
            "title" => self.set(id, |agent| {
                match crate::record::title_of(&f.text).as_str() {
                    "" => return Err("give it a name".into()),
                    title => agent.title = title.to_string(),
                }
                Ok(())
            })?,
            "limits" => {
                let (limit, minutes) = {
                    let desk = self.desk(id)?;
                    let state = desk.lock();
                    (state.agent.limit, state.agent.minutes)
                };
                self.limits(id, f.limit.unwrap_or(limit), f.minutes.unwrap_or(minutes))?;
            }
            "seen" => self.set(id, |agent| {
                agent.news = false;
                Ok(())
            })?,
            "merge" => return self.merge(id),
            "keep" => return self.keep(id),
            "pin" => {
                let text = f.text.trim();
                if text.chars().count() > LONGEST_NOTE {
                    let words = format!("A note has at most {LONGEST_NOTE} letters.");
                    return Err(no(words).field("text"));
                }
                let words = match text {
                    "" => "You removed the pinned note",
                    _ => "You pinned a note",
                };
                let desk = self.desk(id)?;
                let mut state = desk.lock();
                if state.agent.pin != text {
                    state.agent.pin = text.into();
                    self.log(&mut state.agent, Level::Info, words);
                    self.changed(&mut state);
                }
            }
            "role-remove" => {
                self.with_roles(|file| lists::remove::<Role>(file, &f.name).map_err(sentence))?;
                self.tell_all();
            }
            "button-remove" => {
                let _turn = crate::local::turn();
                lists::remove::<Button>(&self.files.buttons(), &f.name).map_err(sentence)?;
                self.tell_all();
            }
            "remove" => {
                let agent = self.desk(id)?.lock().agent.clone();
                self.remove(id, f.branch_too)?;
                self.dismiss(&agent);
            }
            "both" => {
                let helper = helper.ok_or_else(|| no("Say on which server."))?;
                self.give_helper(id, helper)?;
            }
            "both-end" => self.end_helper(id)?,
            "new-chat" => self.new_chat(id)?,
            "chat-open" => return Ok(json!({ "id": self.open_chat(&f.chat)? })),
            "chat-delete" => self.delete_chat(&f.chat)?,
            "key" => self.set_key(f.key.trim())?,
            "account" => self.choose_account(&f.uses)?,
            "plan-look" => {
                // This can take longer than a page waits. The answer comes as news
                let office = self.clone();
                thread::spawn(move || office.read_plan());
            }
            "trust" => {
                let folder = self.folder(&f.folder)?;
                let saved = self.files.trust(&folder.to_string_lossy(), f.on);
                saved.map_err(|e| sentence(e.to_string()))?;
                if f.on {
                    self.trust_arrived(&folder);
                }
                self.tell_all();
            }
            "model-add" => self.try_local(Local {
                name: f.name.trim().into(),
                via: f.via.trim().into(),
                url: f.url.trim().into(),
                think: f.think,
                memory: match f.memory.trim() {
                    "" => None,
                    _ => Some(size(&f.memory)?),
                },
            })?,
            "model-memory" => {
                let size = size(&f.memory)?;
                let saved = crate::local::set_memory(&self.files.settings, &f.name, size);
                saved.map_err(sentence)?;
                self.tell_all();
                return Ok(json!({ "fit": memory::fit_to(size) }));
            }
            "model-ask" => {
                let asked = memory::ask(&Local {
                    name: f.name.trim().into(),
                    via: f.via.trim().into(),
                    url: f.url.trim().into(),
                    think: false,
                    memory: None,
                });
                let size = asked.map_err(|e| sentence(e).field("memory"))?;
                return Ok(json!({ "memory": size, "fit": memory::fit_to(size) }));
            }
            "update" => self.update_program()?,
            "move-pack" => return self.pack(id, &f.server, &f.have),
            "move-part" => return self.take_part(&f.journey, f.at, &f.data),
            "move-in" => {
                let server = caller.via.as_ref().map_or(&f.server, |v| &v.server);
                return self.move_in(Arrival {
                    journey: &f.journey,
                    size: f.size,
                    folder: &f.folder,
                    server,
                    linked: caller.via.is_some(),
                    model: f.model.clone(),
                    effort: f.effort.clone(),
                });
            }
            "move-done" => self.move_done(id, &f.journey)?,
            "move-go" => self.move_go(id, &f.journey, f.on)?,
            "move-cancel" => self.move_cancel(id, &f.journey)?,
            "model-remove" => {
                crate::local::remove(&self.files.settings, &f.name).map_err(sentence)?;
                self.tell_all();
            }
            _ => return Err(no(format!("There is nothing called {what} to do."))),
        }
        Ok(json!({}))
    }

    /// The helper that a request is about. This asks the other server, which can take a while.
    fn asked_for_helper(&self, caller: &Caller, what: &str, f: &Fields) -> Done<Option<Helper>> {
        let (setup, lead) = match (what, &f.help) {
            ("both", _) => {
                let setup = Setup {
                    server: f.server.clone(),
                    folder: f.folder.clone(),
                    model: f.model.clone(),
                    effort: f.effort.clone(),
                    own_copy: f.own_copy,
                };
                (setup, self.desk(&f.id)?.lock().agent.with.clone())
            }
            ("start", Some(setup)) => {
                if !caller.is_person() || caller.via.is_some() {
                    return Err(no("Only a person on this server can do that.").field("help"));
                }
                if !f.tries.is_null() {
                    return Err(no("Several tries cannot have a helper.").field("help"));
                }
                let model = f.model.clone();
                let model = model.unwrap_or_else(|| Known::read(&self.files).first().into());
                (setup.clone(), choice(None, f, model))
            }
            _ => return Ok(None),
        };
        self.plan_helper(&setup, &lead).map(Some)
    }

    /// The id of a model that is asked for by its id, name or kind. `check_choice` refuses others.
    fn model(&self, wanted: &str) -> String {
        let found = Known::read(&self.files).find(wanted);
        found.unwrap_or_else(|| wanted.into())
    }

    /// Changes the roles. The first change writes down those that the page shows. One that is
    /// refused does not, so that they still get the newest models.
    fn with_roles<A>(&self, change: impl FnOnce(&Path) -> Done<A>) -> Done<A> {
        let _turn = crate::local::turn();
        let file = self.files.roles();
        let roles = self.roles(&Known::read(&self.files)).map_err(sentence)?;
        let is_new = lists::begin(&file, &roles).map_err(sentence)?;
        change(&file).inspect_err(|_| {
            if is_new {
                let _ = fs::remove_file(&file);
            }
        })
    }

    /// A new role gets the model that a new agent gets.
    fn save_role(&self, file: &Path, fields: &Fields, mut request: Value) -> Answer {
        let roles = lists::read::<Role>(file).map_err(sentence)?;
        let is_new = roles.iter().all(|r| r.name != fields.name.trim()) && fields.was.is_none();
        let model = match &fields.model {
            None if is_new => Some(Known::read(&self.files).first().to_string()),
            asked => asked.clone(),
        };
        if let Some(model) = model {
            if is_new && fields.effort.is_none() {
                request["effort"] = usual_effort(&model).into();
            }
            request["model"] = model.into();
        }
        self.save_item::<Role>(file, fields, &request)
    }

    /// Adds a role or a button, or changes the one with that name. What the request leaves out
    /// stays as it was. Hold `local::turn()`.
    fn save_item<T: Item>(&self, file: &Path, f: &Fields, request: &Value) -> Answer {
        let all: Vec<T> = lists::read(file).map_err(sentence)?;
        let was = f.was.as_deref().unwrap_or(f.name.trim());
        let old = all.iter().find(|item| item.name() == was);
        if old.is_none() && f.was.is_some() {
            return Err(no(format!("There is no {} {was}.", T::ONE)).field("was"));
        }
        let mut value = old.map_or(json!({}), |old| json!(old));
        for field in T::FIELDS {
            if let Some(new) = request.get(field) {
                value[field] = match new.as_str() {
                    Some(text) => text.trim().into(),
                    None => new.clone(),
                };
            }
        }
        let item: T = serde_json::from_value(value).map_err(|e| sentence(e.to_string()))?;
        let saved = lists::save(file, old.map(|_| was), &item).map_err(|problem| {
            let field = problem.split(':').next().unwrap_or_default().to_string();
            let refusal = sentence(problem);
            match T::FIELDS.contains(&field.as_str()) {
                true => refusal.field(&field),
                false => refusal,
            }
        });
        saved?;
        self.tell_all();
        Ok(json!({ "name": item.name() }))
    }

    /// With what a new task is tried: once, or in each way of `tries`. That is a list of
    /// objects with role, model, effort and thinking, or the names of models with commas. The
    /// role that gives the limits comes along.
    fn ways(&self, f: &Fields) -> Done<(Vec<Way>, Option<Role>)> {
        let known = Known::read(&self.files);
        let roles: Vec<Role> = match f.role.is_empty() && f.tries.is_null() {
            true => Vec::new(),
            false => self.roles(&known).map_err(sentence)?,
        };
        let find = |name: &str| match name {
            "" => Ok(None),
            name => {
                let role = roles.iter().find(|r| r.name == name);
                let refusal = || no(format!("There is no role {name}.")).field("role");
                role.cloned().map(Some).ok_or_else(refusal)
            }
        };
        let way = |f: &Fields| -> Done<Way> {
            let role = find(&f.role)?;
            // A role brings its model and effort, unless others are asked for
            let of_role = role.as_ref().map(|r| Choice {
                model: r.model.clone(),
                effort: r.effort.clone(),
                thinking: true,
            });
            let model = f
                .model
                .clone()
                .or(of_role.as_ref().map(|c| c.model.clone()));
            let with = choice(of_role.as_ref(), f, model.unwrap_or(known.first().into()));
            let rights = f.rights.or(role.as_ref().and_then(|r| r.rights));
            let role = role.map(|r| RoleCopy {
                name: r.name,
                text: r.text,
            });
            Ok(Way { with, role, rights })
        };
        let list: Vec<Fields> = match &f.tries {
            Value::Null => return Ok((vec![way(f)?], find(&f.role)?)),
            Value::String(models) => {
                let one = |model: &str| Fields {
                    model: Some(self.model(model.trim())),
                    role: f.role.clone(),
                    effort: f.effort.clone(),
                    rights: f.rights,
                    ..Fields::default()
                };
                models.split(',').map(one).collect()
            }
            other => serde_json::from_value(other.clone())
                .map_err(|_| no("tries is a list of ways to try the task.").field("tries"))?,
        };
        let ways = list.iter().map(way).collect::<Done<Vec<_>>>()?;
        Ok((ways, find(&f.role)?))
    }

    fn set_key(&self, key: &str) -> Done {
        let plain = key.chars().all(|c| c.is_ascii_graphic());
        if !key.is_empty() && !(key.starts_with("sk-ant-") && plain && key.len() < 300) {
            return Err(no("That is not an Anthropic API key.")
                .field("key")
                .hint("It starts with sk-ant-."));
        }
        // Whoever works with the plan does not begin to pay for a key by saving one, and whoever
        // is not signed in wants to use it
        if self.files.key().is_none() {
            let chosen = self.files.choose_plan(Plan::read(&self.files).signed_in);
            chosen.map_err(|e| sentence(e.to_string()))?;
        }
        self.files
            .set_key(key)
            .map_err(|e| sentence(e.to_string()))?;
        self.tell_all();
        Ok(())
    }

    /// Past chats whose title or text has these words, the newest first.
    fn find_chats(&self, words: &str) -> Vec<Value> {
        let words = words.to_lowercase();
        let open: Vec<_> = self
            .desks()
            .iter()
            .map(|d| d.lock().agent.chat.clone())
            .collect();
        let chats = self.files.chats().into_iter().filter_map(|chat| {
            let messages = self.files.messages(&chat.id);
            let last = messages
                .last()
                .map(text_of)
                .filter(|_| !messages.is_empty())?;
            let has = |text: &str| text.to_lowercase().contains(&words);
            if !(has(&chat.title) || messages.iter().any(|m| has(&text_of(m)))) {
                return None;
            }
            let mut view = json!(chat);
            view["count"] = messages.len().into();
            view["last"] = crate::record::line(&last).into();
            view["open"] = open.contains(&chat.id).into();
            Some(view)
        });
        chats.take(CHATS_SHOWN).collect()
    }

    /// What someone should know before an agent works in a folder.
    fn about_folder(&self, typed: &str) -> Done<Value> {
        let folder = self.folder(typed)?;
        let git = git::repository(&folder);
        let mut rules = git::own_rules(&folder);
        if let Some((top, _)) = &git
            && *top != folder
        {
            rules.extend(git::own_rules(top));
        }
        let path = folder.display().to_string();
        Ok(json!({
            "branch": git.map(|(_, branch)| branch),
            "rules": rules,
            "trusted": self.files.trusted().contains(&path),
            "folder": path,
        }))
    }

    /// Folders to offer while someone types: those used before, or those inside what is typed.
    fn folders(&self, typed: &str) -> Vec<String> {
        let mut found: Vec<String> = Vec::new();
        if typed.trim().is_empty() {
            found.extend(self.files.chats().into_iter().map(|c| c.folder));
        }
        let typed = if typed.trim().is_empty() {
            "~/"
        } else {
            typed.trim()
        };
        let (start, part) = typed.rsplit_once('/').unwrap_or(("~", typed));
        let start = if start.is_empty() { "/" } else { start };
        if let Ok(folder) = self.folder(start) {
            let mut inside: Vec<_> = fs::read_dir(&folder)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| e.path().is_dir())
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|name| {
                    name.starts_with(part) && (!name.starts_with('.') || part.starts_with('.'))
                })
                .map(|name| folder.join(name).display().to_string())
                .collect();
            inside.sort();
            found.extend(inside);
        }
        let mut seen = std::collections::HashSet::new();
        found.retain(|f| Path::new(f).is_dir() && seen.insert(f.clone()));
        found.truncate(30);
        found
    }

    /// What the two tiles show.
    fn tile(&self, tile: &str, settings: &Value) -> Answer {
        let word = |agent: &crate::record::Agent| match agent.status {
            Status::Running => "running",
            Status::Blocked => "blocked",
            Status::Ready if agent.waits_for_helper() => match agent.helper_needs_you() {
                true => "blocked",
                false => "running",
            },
            Status::Paused | Status::Ready => "queued",
            Status::Done => "done",
            Status::Failed => "failed",
        };
        let desks = self.desks();
        if tile == "state" {
            let tasks: Vec<_> = desks.iter().map(|desk| {
                let agent = &desk.lock().agent;
                json!({ "title": agent.title, "status": word(agent), "text": says(agent), "open": agent.id })
            }).collect();
            return Ok(match tasks.is_empty() {
                true => json!({ "text": "No agents yet. Start one on the Agents tab." }),
                false => json!({ "tasks": tasks }),
            });
        }
        // An agent is named by its title or its id. Without a name it is the newest one.
        let name = settings["agent"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_lowercase();
        let fits = |desk: &&Arc<crate::office::Desk>| {
            let agent = &desk.lock().agent;
            name.is_empty() || agent.id == name || agent.title.to_lowercase().contains(&name)
        };
        let Some(desk) = desks.iter().find(fits) else {
            let words = if name.is_empty() {
                "No agents yet.".into()
            } else {
                format!("There is no agent called {name}.")
            };
            return Ok(json!({ "text": words }));
        };
        let agent = &desk.lock().agent;
        let steps: Vec<_> = agent
            .steps
            .iter()
            .filter(|s| s.status != StepStatus::Skipped)
            .collect();
        let done = steps
            .iter()
            .filter(|s| s.status == StepStatus::Done)
            .count();
        Ok(json!({
            "title": agent.title,
            "status": word(agent),
            "text": says(agent),
            "progress": (!steps.is_empty()).then(|| done * 100 / steps.len().max(1)),
            "open": agent.id,
            "tasks": steps.iter().map(|s| json!({
                "title": s.title,
                "status": match s.status {
                    StepStatus::Running if agent.status == Status::Blocked => "blocked",
                    StepStatus::Running => "running",
                    StepStatus::Done => "done",
                    _ => "queued",
                },
            })).collect::<Vec<_>>(),
        }))
    }
}

/// One line on how an agent is doing.
fn says(agent: &crate::record::Agent) -> String {
    if let Some(ask) = agent.asks.first() {
        return match &ask.need {
            Need::Questions(list) => {
                let open = list.iter().find(|q| q.answer.is_none()).or(list.first());
                open.map(|q| q.text.clone()).unwrap_or_default()
            }
            Need::Permission { title, .. } => format!("Asks to: {title}"),
        };
    }
    match agent.status {
        Status::Running => match agent.current_step() {
            Some(step) => format!("{}. {}", step.title, agent.doing),
            None => agent.doing.clone(),
        },
        Status::Done => agent.summary.clone(),
        Status::Paused => "Paused".into(),
        Status::Failed => {
            let why = agent.log.iter().rfind(|l| l.level == Level::Error);
            why.map(|l| l.text.clone()).unwrap_or_default()
        }
        Status::Ready if agent.waits_for_helper() => {
            let helper = agent.helper.as_ref().unwrap();
            let how = match agent.helper_needs_you() {
                _ if helper.away => "does not answer",
                true => "needs you",
                false => "works",
            };
            format!("Its helper on {} {how}", helper.server)
        }
        _ => "Ready for your next message".into(),
    }
}

/// A list, or the same as text with commas, which is how a command says it.
fn names<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<String>, D::Error> {
    match Value::deserialize(from)? {
        Value::String(text) => {
            let names = text.split(',').map(str::trim).filter(|n| !n.is_empty());
            Ok(names.map(String::from).collect())
        }
        other => serde_json::from_value(other).map_err(D::Error::custom),
    }
}

fn size(text: &str) -> Done<u64> {
    memory::parse(text).ok_or_else(|| {
        no("Write the memory size as a number, such as 32768 or 32k.").field("memory")
    })
}

/// The model and effort for a message. Another model starts with its own usual effort.
fn choice(now: Option<&Choice>, f: &Fields, model: String) -> Choice {
    let same = now.filter(|now| now.model == model);
    let effort = f.effort.clone().or(same.map(|now| now.effort.clone()));
    Choice {
        effort: effort.unwrap_or_else(|| usual_effort(&model).into()),
        thinking: f.thinking.or(now.map(|now| now.thinking)).unwrap_or(true),
        model,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::{Agent, Ask, Level, Question, tests::agent};

    #[test]
    fn one_line_says_how_an_agent_is_doing() {
        let is = |change: &dyn Fn(&mut Agent)| {
            let mut agent = agent();
            agent.doing = "Reading a.rs".into();
            agent.summary = "All good".into();
            agent.log(1, Level::Error, "It broke");
            change(&mut agent);
            says(&agent)
        };
        assert_eq!(is(&|a| a.status = Status::Running), "Reading a.rs");
        let in_step = is(&|a| {
            a.status = Status::Running;
            a.add_step("Look around", "", From::Agent, None).unwrap();
            a.steps[0].status = StepStatus::Running;
        });
        assert_eq!(in_step, "Look around. Reading a.rs");
        assert_eq!(is(&|a| a.status = Status::Done), "All good");
        assert_eq!(is(&|a| a.status = Status::Paused), "Paused");
        assert_eq!(is(&|a| a.status = Status::Failed), "It broke");
        assert!(is(&|a| a.status = Status::Ready).starts_with("Ready"));

        let asks = |need: Need| {
            is(&|a| {
                a.asks.push(Ask {
                    id: "q1".into(),
                    t: 1,
                    need: need.clone(),
                    tool: "Bash".into(),
                    input: json!({}),
                    parked: false,
                })
            })
        };
        let question = |text: &str, answer: Option<&str>| Question {
            text: text.into(),
            header: String::new(),
            options: Vec::new(),
            several: false,
            answer: answer.map(String::from),
        };
        let two = vec![question("First?", Some("yes")), question("Second?", None)];
        assert_eq!(asks(Need::Questions(two)), "Second?");
        let permission = Need::Permission {
            title: "Run the tests".into(),
            detail: String::new(),
            always: String::new(),
        };
        assert_eq!(asks(permission), "Asks to: Run the tests");
    }

    #[test]
    fn another_model_starts_with_its_own_effort() {
        let now = Choice {
            model: "claude-opus-5-6".into(),
            effort: "max".into(),
            thinking: false,
        };
        let same = choice(Some(&now), &Fields::default(), now.model.clone());
        assert_eq!(same, now);
        let other = choice(Some(&now), &Fields::default(), "claude-fable-5-2".into());
        assert_eq!((other.effort.as_str(), other.thinking), ("high", false));
        let wanted = Fields {
            effort: Some("low".into()),
            thinking: Some(true),
            ..Fields::default()
        };
        let chosen = choice(Some(&now), &wanted, now.model.clone());
        assert_eq!((chosen.effort.as_str(), chosen.thinking), ("low", true));
    }
}

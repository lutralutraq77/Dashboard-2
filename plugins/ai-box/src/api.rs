//! What the page and agents can ask. Every request comes through here, with who is asking.
//!
//! Agents may look, and use a chat. Only people decide about the walls: which folders, which sites,
//! the answers to Claude, and AI Box itself.

use std::{sync::Arc, thread};

use plugin_kit::{Answer, By, Caller, Events, Kind, Program, Refusal};
use serde_json::{Value, json};

use crate::{
    boxes::{Boxes, only_people},
    commands,
    record::Choice,
};

pub struct Api(pub Arc<Boxes>);

/// The same for agents on this server. They reach it through a socket that only programs of the
/// person can open, and they are never taken for the person.
pub struct ForAgents(pub Arc<Boxes>);

impl Program for Api {
    fn answer(&self, caller: &Caller, request: Value) -> Answer {
        answer(&self.0, caller, &request)
    }

    fn events(&self) -> Option<&Events> {
        Some(&self.0.events)
    }
}

impl Program for ForAgents {
    fn answer(&self, caller: &Caller, request: Value) -> Answer {
        let name = crate::chat::line(&caller.by.name, 40);
        let by = By {
            kind: Kind::Agent,
            name: if name.is_empty() {
                "An agent".into()
            } else {
                name
            },
        };
        let caller = Caller {
            by,
            ..caller.clone()
        };
        answer(&self.0, &caller, &request)
    }
}

pub fn text<'a>(request: &'a Value, field: &str) -> &'a str {
    request[field].as_str().unwrap_or_default()
}

pub fn answer(boxes: &Arc<Boxes>, caller: &Caller, request: &Value) -> Answer {
    match (request["get"].as_str(), request["do"].as_str()) {
        (Some(what), _) => get(boxes, caller, what, request),
        (_, Some(action)) => act(boxes, caller, action, request),
        _ => Err(Refusal::new("Say what to get or to do.")),
    }
}

fn get(boxes: &Arc<Boxes>, caller: &Caller, what: &str, request: &Value) -> Answer {
    let id = text(request, "id");
    match what {
        "all" => {
            // The page hears of what is found
            let this = boxes.clone();
            thread::spawn(move || this.find_new());
            Ok(boxes.all())
        }
        "chat" => boxes.chat(id),
        "past" => boxes.past(id, number(request, "chat")?),
        "look" => boxes.look(id),
        "tools" => boxes.tools(),
        "wait" => boxes.wait(id),
        "files" | "file" | "piece" | "changes" | "diff" => boxes.read_desk(id, what, request),
        "folders" => {
            only_people(caller, "choose a folder")?;
            boxes.folders(text(request, "path"))
        }
        "remote" => {
            only_people(caller, "send commits")?;
            boxes.remote_in_project(id)
        }
        "help" => Ok(commands::help()),
        _ => Err(Refusal::new(format!("There is no {what:?} to get."))),
    }
}

fn number(request: &Value, field: &str) -> Result<u64, Refusal> {
    let missing = || Refusal::new(format!("Say which {field}, with its number.")).field(field);
    request[field].as_u64().ok_or_else(missing)
}

/// The number of the question that is answered.
fn entry(request: &Value) -> Result<usize, Refusal> {
    let n = request["n"].as_u64().and_then(|n| usize::try_from(n).ok());
    n.ok_or_else(|| Refusal::new("Say which question.").field("n"))
}

fn words(value: &Value) -> Vec<String> {
    let all = value.as_array().into_iter().flatten();
    all.filter_map(|one| one.as_str().map(String::from))
        .collect()
}

pub fn act(boxes: &Arc<Boxes>, caller: &Caller, action: &str, request: &Value) -> Answer {
    let id = text(request, "id");
    // The ones that agents may do too
    match action {
        "start" | "goon" => {
            let over = caller.is_person() && request["over"] == true;
            let chat = match request["chat"].is_null() || action == "start" {
                true => None,
                false => {
                    only_people(caller, "go on with an earlier chat")?;
                    Some(number(request, "chat")?)
                }
            };
            boxes.start(id, action == "goon", chat, over)?;
            let first = text(request, "text");
            let files = words(&request["files"]);
            return match first.trim().is_empty() && files.is_empty() {
                true => Ok(json!({})),
                false => boxes.say(caller, id, first, &files, request["research"] == true),
            };
        }
        "say" => {
            let files = words(&request["files"]);
            let research = request["research"] == true;
            return boxes.say(caller, id, text(request, "text"), &files, research);
        }
        "choose" => {
            // These two are about what Claude learns and keeps, so they are the person's
            if !request["search"].is_null() || !request["memory"].is_null() {
                only_people(caller, "change that")?;
            }
            if let Some(on) = request["plan"].as_bool() {
                // Saying yes to a plan is for people, and so is going without one
                if !on {
                    only_people(caller, "switch off Plan first")?;
                }
                boxes.plan_first(id, on)?;
            }
            return boxes.choose(id, request);
        }
        "attach" => {
            let at = request["at"].as_u64().unwrap_or_default();
            let [item, name, data] = ["item", "name", "data"].map(|field| text(request, field));
            return boxes.uploads().add(item, name, at, data);
        }
        "detach" => {
            boxes.uploads().forget(text(request, "item"));
            return Ok(json!({}));
        }
        "stop" => return boxes.stop(id),
        "end" => return boxes.end(id),
        "command" => return commands::run(boxes, caller, text(request, "text")),
        _ => {}
    }
    only_people(caller, "do that")?;
    match action {
        "add" => boxes.add_project(text(request, "path")),
        "move" => boxes.move_in(id),
        "off" => boxes.take_off(id),
        "forget" => boxes.forget(id),
        "seen" => boxes.seen(id),
        "sites" => boxes.change_sites(id, &words(&request["open"]), &words(&request["close"])),
        "answer" => {
            let choice = serde_json::from_value::<Choice>(request["choice"].clone())
                .map_err(|_| Refusal::new("Say no, once or always.").field("choice"))?;
            boxes.answer(id, entry(request)?, choice)
        }
        "plan" => {
            let yes = request["yes"].as_bool();
            let yes = yes.ok_or_else(|| Refusal::new("Say yes or no.").field("yes"))?;
            boxes.answer_plan(id, entry(request)?, yes, text(request, "text"))
        }
        "reply" => boxes.answer_questions(id, entry(request)?, &words(&request["answers"])),
        "write" | "part" | "put" | "folder" | "remove" | "back" => {
            boxes.use_desk(id, action, request)
        }
        "commit" => boxes.commit(id, &words(&request["paths"]), text(request, "text")),
        "remote" => boxes.set_remote(id, text(request, "address")),
        "compare" => boxes.compare(id),
        "send" => boxes.send(id, text(request, "head"), text(request, "to")),
        "fetch" => boxes.fetch(id),
        "new" => boxes.new_project(text(request, "name"), text(request, "address")),
        "versions" => boxes.keep_versions(id),
        "shell" => boxes.shell(id, text(request, "text")),
        "close-shell" => boxes.close_shell(id),
        "check" => {
            boxes.check();
            boxes.find_new();
            Ok(json!({}))
        }
        "build" => boxes.build(false),
        "update" => boxes.build(true),
        "tools" => boxes.set_tools(&words(&request["tools"])),
        "login" => boxes.login(),
        "code" => boxes.code(text(request, "code")),
        "cancel-login" => boxes.cancel_login(),
        "uninstall" => boxes.uninstall(),
        _ => Err(Refusal::new(format!("There is no {action:?} to do."))),
    }
}

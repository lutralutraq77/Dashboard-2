//! Requests of the page, of agents, of tiles and of this plugin on another server.

use std::{path::PathBuf, sync::Arc};

use plugin_kit::{Answer, Caller, Events, Kind, Link, Program, Refusal};
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::{
    agents::May,
    commands::Command,
    finding::Wanted,
    jobs::{Far, Order},
    keeper::{Keeper, Who},
    staging::Same,
    tile::tile,
};

pub struct Api(pub Arc<Keeper>);

impl Program for Api {
    fn answer(&self, caller: &Caller, request: Value) -> Answer {
        answer(&self.0, caller, &request)
    }

    fn events(&self) -> Option<&Events> {
        Some(&self.0.events)
    }

    fn link(&self) -> Option<&Link> {
        Some(&self.0.link)
    }

    fn is_open_to_other_servers(&self) -> bool {
        true
    }

    fn is_open_to_programs(&self) -> bool {
        true
    }
}

/// The words of the request. A missing one is empty.
fn text<'a>(request: &'a Value, field: &str) -> &'a str {
    request[field].as_str().unwrap_or("")
}

fn get<T: DeserializeOwned>(request: &Value, field: &str) -> Result<T, Refusal> {
    serde_json::from_value(request[field].clone())
        .map_err(|_| Refusal::new(format!("{field} is missing or makes no sense.")).field(field))
}

/// One that can be left out.
fn may_get<T: DeserializeOwned + Default>(request: &Value, field: &str) -> Result<T, Refusal> {
    match request[field].is_null() {
        true => Ok(T::default()),
        false => get(request, field),
    }
}

pub fn answer(keeper: &Arc<Keeper>, caller: &Caller, request: &Value) -> Answer {
    match caller.by.kind {
        // The other server only copies, with a pass that a person got here
        Kind::Plugin => return keeper.part(caller, request),
        Kind::Agent => {
            let command: Command = get(request, "command").map_err(|_| {
                Refusal::new("An agent uses the commands.").hint("Start with: files help")
            })?;
            keeper.meet(&caller.by.name);
            return keeper.command(&caller.by.name, &command);
        }
        Kind::Person => {}
    }
    // Files are more than what a key for another server was made for, unless it says so
    if caller.via.as_ref().is_some_and(|via| !via.allow) {
        return Err(
            Refusal::new("The key of this server does not let you use files here.")
                .hint("An administrator can link it again there with --allow-once.")
                .code("not_allowed"),
        );
    }
    if let Some(which) = request["tile"].as_str() {
        return Ok(tile(keeper, which, &request["settings"]));
    }
    match (request["get"].as_str(), request["do"].as_str()) {
        (Some(what), _) => show(keeper, what, request),
        (_, Some(what)) => act(keeper, caller, what, request),
        _ => Err(Refusal::new("Say what to get or to do.")),
    }
}

fn show(keeper: &Arc<Keeper>, what: &str, request: &Value) -> Answer {
    let path = text(request, "path");
    match what {
        "start" => keeper.start(),
        "list" => keeper.list(path, text(request, "after")),
        "stamp" => keeper.stamp(path),
        "taken" => keeper.taken(path, &get::<Vec<String>>(request, "names")?),
        "one" => keeper.one(path),
        "text" => keeper.text(path),
        "picture" => keeper.picture(path, may_get(request, "from")?),
        "count" => match request["paths"].is_array() {
            true => keeper.count_all(&get::<Vec<String>>(request, "paths")?),
            false => keeper.count(path),
        },
        "find" => match request["id"].as_str() {
            Some(id) => keeper.found(id, may_get(request, "from")?),
            None => keeper.find(Wanted::new(
                keeper.real(path)?,
                text(request, "words"),
                request["deep"] == true,
                request["inside"] == true,
            )),
        },
        "version" => keeper.old_version(path, text(request, "id")),
        "trash" => keeper.show_trash(),
        "ask" => keeper.show_ask(text(request, "id")),
        "projects" => keeper.show_projects(),
        "stays-out" => keeper.stays_out(&get::<Vec<String>>(request, "paths")?),
        "download" => keeper.download_piece(text(request, "id"), get(request, "at")?),
        "try" => keeper.try_command(&get(request, "command")?),
        _ => Err(Refusal::new("There is nothing like that here.")),
    }
}

fn act(keeper: &Arc<Keeper>, caller: &Caller, what: &str, request: &Value) -> Answer {
    let me = &Who::Person;
    let id = text(request, "id");
    let item = || keeper.item(text(request, "path"));
    let texts = || get::<Vec<String>>(request, "paths");
    let trashed = || -> Result<Vec<PathBuf>, Refusal> {
        let ids: Vec<String> = get(request, "ids")?;
        Ok(ids
            .iter()
            .map(|id| crate::paths::from_text(id).into())
            .collect())
    };
    match what {
        "make" => {
            let folder = keeper.real(text(request, "folder"))?;
            let is_folder = request["kind"] == "folder";
            keeper.make(me, &folder, text(request, "name"), is_folder, "")
        }
        "rename" => keeper.rename(me, &item()?, text(request, "name")),
        "save" => {
            let path = keeper.real(text(request, "path"))?;
            let new: String = get(request, "text")?;
            keeper.save(me, &path, &new, request["mark"].as_str())
        }
        "rights" => keeper.set_rights(me, &item()?, get(request, "mode")?),
        "trash" => keeper.to_trash(me, &paths_of(keeper, request, false)?),
        "restore" => keeper.restore(&trashed()?),
        "erase" => keeper.erase(&trashed()?),
        "undo" => keeper.undo(),
        "carry" => carry(keeper, request),
        "box" => {
            let from = may_get::<Option<Far>>(request, "from")?;
            keeper.add_to_box(
                &paths_of(keeper, request, from.is_some())?,
                text(request, "project"),
                request["new"] == true,
                may_get(request, "same")?,
                from,
            )
        }
        "job" => keeper.steer(id, text(request, "how")),
        "upload" => {
            let (to, name) = (text(request, "to"), text(request, "name"));
            keeper.upload(to, name, get(request, "size")?)
        }
        "move-part" => keeper.upload_piece(
            id,
            get(request, "at")?,
            request["data"].as_str().unwrap_or("?"),
        ),
        "uploaded" => keeper.uploaded(me, id),
        "stop-upload" => keeper.stop_upload(id),
        "star" => keeper.star(&item()?, request["on"] == true),
        "access" => {
            let may = may_get::<Option<May>>(request, "may")?;
            let path = match may {
                Some(_) => keeper.real(text(request, "path"))?,
                // Also one that is not there any more
                None => crate::paths::read(&keeper.home, text(request, "path"))?,
            };
            let agent = text(request, "agent");
            match may {
                Some(may) if request["new"] == true => keeper.new_access(&path, agent, may),
                may => keeper.set_access(&path, agent, may),
            }
        }
        "answer" => keeper.answer_ask(id, request["yes"] == true),
        "pass" => keeper.pass(caller, request),
        "download" => keeper.download(&texts()?),
        _ => Err(Refusal::new("This plugin cannot do that.")),
    }
}

/// The paths in a request. Those on another server are not looked at here.
fn paths_of(keeper: &Keeper, request: &Value, far: bool) -> Result<Vec<PathBuf>, Refusal> {
    let texts = get::<Vec<String>>(request, "paths")?;
    let texts = texts.iter();
    match far {
        true => Ok(texts.map(|t| crate::paths::from_text(t).into()).collect()),
        false => texts.map(|path| keeper.item(path)).collect(),
    }
}

/// Copies or moves. One end can be on another server, and then comes with a pass from there.
fn carry(keeper: &Arc<Keeper>, request: &Value) -> Answer {
    let far = |field: &str| may_get::<Option<Far>>(request, field);
    let (from_far, to_far) = (far("from")?, far("into")?);
    if from_far.is_some() && to_far.is_some() {
        return Err(Refusal::new("One end of a copy has to be on this server."));
    }
    let paths = paths_of(keeper, request, from_far.is_some())?;
    let to = match to_far {
        Some(_) => crate::paths::from_text(text(request, "to")).into(),
        None => keeper.real(text(request, "to"))?,
    };
    let same: Same = may_get(request, "same")?;
    let moves = request["move"] == true;
    if to_far.is_some() && moves {
        for path in &paths {
            keeper.must_stay(path)?;
            if let Some(why) = keeper.closed(&keeper.around(path)?.0) {
                return Err(Refusal::new(why));
            }
        }
    }
    keeper.begin(Order {
        from_far,
        to_far,
        is_back: request["back"] == true,
        ..Order::new(Who::Person, &paths, &to, moves, same)
    })
}

/// For the tests and nothing else.
#[cfg(test)]
pub fn ask(keeper: &Arc<Keeper>, request: Value) -> Answer {
    answer(keeper, &Caller::person(&keeper.user), &request)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;

    #[test]
    fn agents_and_the_other_server_may_ask() {
        let home = temp_dir();
        let api = Api(Keeper::open_with(&home, "alex", &home.join("space")).unwrap());
        assert!(api.is_open_to_programs() && api.is_open_to_other_servers());
        assert!(api.link().is_some());
        assert!(std::ptr::eq(api.events().unwrap(), &api.0.events));
    }
}

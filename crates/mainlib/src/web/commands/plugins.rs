//! Commands that plugins add for agents, such as `files list FOLDER`. The dashboard knows from
//! plugin.yaml what they look like and whether they change something. The rest is up to the program,
//! which gets to know which agent asks.

use plugin_kit::{By, Kind};

use super::{super::plugins as pages, *};
use crate::plugins::manifest::Command as Theirs;

/// One of them, with its plugin.
pub struct Found {
    id: String,
    name: String,
    command: Theirs,
}

fn all(app: &App, caller: &Caller) -> Vec<Found> {
    // A person has the page
    if caller.agent.is_none() {
        return Vec::new();
    }
    let commands = app.plugins.commands_for(&caller.asker.user).into_iter();
    commands
        .map(|(good, n)| Found {
            id: good.0.id.clone(),
            name: good.0.name.clone(),
            command: good.0.commands[n].clone(),
        })
        .collect()
}

pub fn find(app: &App, caller: &Caller, line: &Line) -> Result<Option<Found>, ApiError> {
    let mut mine = all(app, caller);
    mine.retain(|found| found.id == line.name);
    if mine.is_empty() {
        return Ok(None);
    }
    let found = mine.into_iter().find(|f| f.command.name() == line.word(0));
    found.map(Some).ok_or_else(|| {
        ApiError::new(StatusCode::NOT_FOUND, "There is no such command.")
            .hint(&format!("Send help {} to see them all.", line.name))
    })
}

pub fn help(app: &App, caller: &Caller, id: Option<&str>) -> Vec<Value> {
    let mut mine = all(app, caller);
    mine.retain(|found| id.is_none_or(|id| found.id == id));
    mine.iter()
        .map(|found| {
            json!({ "use": format!("{} {}", found.id, found.command.usage),
                "about": found.command.about,
                "changes": found.command.changes.then_some(&found.name) })
        })
        .collect()
}

pub async fn answer(
    app: &Arc<App>,
    caller: &Caller,
    line: &Line,
    Found { id, name, command }: &Found,
    look: bool,
) -> Answer {
    line.check(&format!("{id} {}", command.usage))?;
    if look && command.changes {
        return Err(
            ApiError::new(StatusCode::FORBIDDEN, "This command changes something.")
                .hint("Send it with the tool that makes changes."),
        );
    }
    let level = caller.agent.as_ref().map(|agent| agent.rights.level());
    if command.changes && level == Some(Level::Look) {
        return Err(
            ApiError::new(StatusCode::FORBIDDEN, "This key may only look.")
                .hint("A person can change its rights in /etc/mainlib/agents.yaml."),
        );
    }
    let by = By {
        kind: Kind::Agent,
        name: caller.name().unwrap_or("agent").into(),
    };
    let settings: serde_json::Map<_, _> = line
        .settings
        .iter()
        .map(|(name, value)| (name.clone(), json!(value)))
        .collect();
    let request = json!({ "command": { "words": line.words, "settings": settings,
        "body": line.body } });
    let entry = match command.changes {
        true => {
            let action = format!("{name}: {}", command.name());
            let (asker, target) = (&caller.asker, log_words(line));
            let logged = app
                .store
                .log_start(&asker.user, &asker.via(), &asker.address, &action, &target)
                .await;
            Some(logged.map_err(|error| pages::not_logged(&error))?)
        }
        false => None,
    };
    let answer = pages::ask_as_agent(app, id, &caller.asker, by, request).await;
    if let Some(entry) = entry {
        let _ = app
            .store
            .log_finish(entry, &pages::result_of(&answer))
            .await;
    }
    answer.map(|answer| answer.0)
}

/// What it was about, short and on one line.
fn log_words(line: &Line) -> String {
    let word = line.word(1).chars().filter(|c| !c.is_control());
    word.take(60).collect()
}

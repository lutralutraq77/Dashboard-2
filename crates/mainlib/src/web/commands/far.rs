//! The commands that look at a linked server.

use super::*;
use crate::{links::Copy, sources::METRICS};

/// This server and the linked ones.
pub fn servers(app: &App) -> Value {
    let here = json!({ "name": app.system.hostname, "this_server": true, "answers": true,
        "access": "look and change" });
    let linked = app.links.all().into_iter().map(|far| {
        let view = far.view();
        json!({ "name": view["name"], "this_server": false, "answers": view["state"] == "up",
            "access": "look only", "address": view["address"], "last_heard": view["heard"],
            "problem": view["problem"], "dashboard": format!("https://{}", far.server.address) })
    });
    let all: Vec<_> = std::iter::once(here).chain(linked).collect();
    json!({ "servers": all })
}

/// All things of a kind there, or why they are not known.
fn things(copy: &Copy, kind: &str) -> Result<Vec<Value>, ApiError> {
    let (source, part) = look::place_of(kind)?;
    let state = copy.sources.get(source).unwrap_or(&Value::Null);
    match state["state"].as_str() {
        Some("ok") => {
            let list = if part.is_empty() {
                &state["details"]
            } else {
                &state["details"][part]
            };
            Ok(list.as_array().cloned().unwrap_or_default())
        }
        Some("absent") => Ok(Vec::new()),
        _ => {
            let words = "They are not known right now.";
            let error = ApiError::new(StatusCode::SERVICE_UNAVAILABLE, words);
            Err(error.hint(state["error"].as_str().unwrap_or("Try again in a moment.")))
        }
    }
}

pub async fn answer(app: &App, line: &Line) -> Answer {
    let name = line.setting("server").unwrap_or_default();
    let far = super::super::servers::find(app, name)?;
    super::super::servers::is_there(&far)?;
    let mut answer = match &*line.name {
        "list" => {
            let things = far.look(|copy| things(copy, line.word(0)))?;
            json!({ "count": things.len(), "list": things })
        }
        "get" => {
            let (kind, name) = look::kind_and_name(line);
            let things = far.look(|copy| things(copy, kind))?;
            let same = |one: &Value| one["name"] == name || one["path"] == name;
            let Some(thing) = things.into_iter().find(same) else {
                let words = format!("There is no {kind} called {name:?} there.");
                return Err(ApiError::new(StatusCode::NOT_FOUND, &words).field("name"));
            };
            // Nothing can be done to it from here.
            json!({ "thing": thing, "actions": [] })
        }
        "history" => {
            let (from, to) = look::span(line)?;
            let metric = METRICS[metric_of(line.word(0))?];
            let path = format!("metrics?name={metric}&from={from}&to={to}");
            let mut answer = super::super::servers::ask(app, far, path).await?;
            let points = serde_json::from_value(answer["points"].take()).unwrap_or_default();
            let points: Vec<(u64, Option<f64>)> = points;
            look::fewer(metric, &points)
        }
        _ => far.look(|copy| {
            let line = copy.newest();
            let readings: serde_json::Map<_, _> = METRICS
                .iter()
                .enumerate()
                .map(|(i, name)| (name.to_string(), json!(line.and_then(|l| l.values[i]))))
                .collect();
            let problems: Vec<_> = copy
                .sources
                .iter()
                .filter(|(_, state)| state["state"] == "error")
                .map(|(name, state)| json!({ "source": name, "error": state["error"] }))
                .collect();
            json!({ "system": copy.about["system"], "time": line.map(|line| line.at),
                "readings": readings, "problems": problems, "access": "look only" })
        }),
    };
    answer["server"] = name.into();
    Ok(answer)
}

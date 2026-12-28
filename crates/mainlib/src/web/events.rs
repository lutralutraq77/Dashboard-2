//! The live event stream. Each open page has one connection. It gets every reading, and the
//! state of the sources and notices whenever that changes.

use std::{collections::HashMap, sync::Arc, time::Duration};

use axum::{
    extract::{
        Query, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::HeaderMap,
    response::Response,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::sync::broadcast::error::RecvError;

use super::{ApiError, App};
use crate::{
    defaults, hub::Line, links::Far, links::State as LinkState, now, sessions::Session,
    sources::METRICS,
};

#[derive(Deserialize)]
pub struct Wanted {
    /// Time of the last reading the page has, after a dropped connection.
    #[serde(default)]
    since: u64,
    /// The same for each linked server, as `nas:1700000000000,tower:0`.
    #[serde(default)]
    linked: String,
}

impl Wanted {
    fn since_of(&self) -> HashMap<String, u64> {
        let pairs = self.linked.split(',').take(defaults::MOST_SERVERS);
        let pairs = pairs.filter_map(|pair| pair.split_once(':'));
        pairs
            .filter_map(|(name, at)| Some((name.to_string(), at.parse().ok()?)))
            .collect()
    }
}

pub async fn connect(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Query(wanted): Query<Wanted>,
    upgrade: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    let (token, session) = app.session(&headers, false)?;
    Ok(upgrade
        .max_message_size(1024)
        .on_upgrade(move |socket| async move {
            // An error means that the page went away.
            let _ = serve(&app, &token, &session, wanted, socket).await;
        }))
}

/// The same for a linked server, with only what it may see.
pub async fn connect_server(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Query(wanted): Query<Wanted>,
    upgrade: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    app.guest(&headers)?;
    Ok(upgrade
        .max_message_size(1024)
        .on_upgrade(move |socket| async move {
            let _ = serve_server(&app, &headers, wanted.since, socket).await;
        }))
}

fn event(topic: &str, kind: &str, seq: u64, data: Value) -> Message {
    let text = json!({ "topic": topic, "type": kind, "seq": seq, "data": data });
    Message::text(text.to_string())
}

fn rounded(value: Option<f64>) -> Value {
    value.map_or(Value::Null, |v| json!((v * 100.0).round() / 100.0))
}

fn reading(line: &Line) -> Message {
    let values: Map<_, _> = METRICS
        .iter()
        .zip(line.values)
        .map(|(name, value)| (name.to_string(), rounded(value)))
        .collect();
    event("metrics", "reading", line.at, json!({ "values": values }))
}

/// Many readings at once, as one list for each metric. `again` tells the page to forget the
/// readings it has.
fn readings(lines: &[Line], again: bool) -> Message {
    let columns: HashMap<_, Vec<_>> = METRICS
        .iter()
        .enumerate()
        .map(|(i, name)| (*name, lines.iter().map(|l| rounded(l.values[i])).collect()))
        .collect();
    let at: Vec<_> = lines.iter().map(|l| l.at).collect();
    let last = at.last().copied().unwrap_or(0);
    event(
        "metrics",
        "readings",
        last,
        json!({ "at": at, "values": columns, "again": again }),
    )
}

async fn send(socket: &mut WebSocket, message: Message) -> Result<(), ()> {
    match tokio::time::timeout(defaults::SEND_TIMEOUT, socket.send(message)).await {
        Ok(Ok(())) => Ok(()),
        _ => Err(()),
    }
}

/// The notices, and the sources that differ from what this page has. Nothing if all is the same.
fn changes(sent: &mut Map<String, Value>, mut new: Value) -> Option<Value> {
    let first = sent.is_empty();
    let mut differs = first || sent.get("") != Some(&new["notices"]);
    sent.insert(String::new(), new["notices"].clone());
    if let Some(sources) = new["sources"].as_object_mut() {
        sources.retain(|name, source| {
            let old = sent.insert(name.clone(), source.clone());
            old.as_ref() != Some(source)
        });
        differs |= !sources.is_empty();
    }
    differs.then_some(new)
}

/// Marks an event as one of a linked server.
fn from_server(name: &str, message: &Message) -> Message {
    let text = message.to_text().unwrap_or("{}");
    let mut event: Value = serde_json::from_str(text).unwrap_or_default();
    event["server"] = name.into();
    Message::text(event.to_string())
}

/// What a page has of one linked server.
#[derive(Default)]
struct Sent {
    /// The one it came from. Another server may get the same name later.
    of: Option<Arc<Far>>,
    last: u64,
    version: Option<u64>,
    state: Map<String, Value>,
}

/// The events that bring a page up to date with one linked server. While it is offline there are
/// none, because its last readings say nothing about now.
fn far_events(far: &Arc<Far>, sent: &mut Sent, time: u64) -> Vec<Message> {
    if sent.of.as_ref().is_some_and(|of| !Arc::ptr_eq(of, far)) {
        *sent = Sent::default();
    }
    sent.of.get_or_insert_with(|| far.clone());
    let (missed, news) = far.look(|copy| {
        if copy.state != LinkState::Up {
            return ((Vec::new(), false), None);
        }
        let new = (sent.version != Some(copy.version)).then(|| {
            sent.version = Some(copy.version);
            json!({ "sources": copy.sources, "notices": [] })
        });
        (copy.catch_up(sent.last), new)
    });
    let (missed, again) = missed;
    let again = again || sent.last == 0;
    let mut events = Vec::new();
    if let Some(newest) = missed.last() {
        sent.last = newest.at;
        events.push(match missed[..] {
            [one] if !again => reading(&one),
            _ => readings(&missed, again),
        });
    }
    if let Some(news) = news.and_then(|new| changes(&mut sent.state, new)) {
        events.push(event("metrics", "state", time, news));
    }
    let name = &far.server.name;
    events.iter().map(|one| from_server(name, one)).collect()
}

/// Sends a linked server the readings, the sources and who this is.
async fn serve_server(
    app: &App,
    headers: &HeaderMap,
    since: u64,
    mut socket: WebSocket,
) -> Result<(), ()> {
    let mut updates = app.hub.subscribe();
    let mut news = app.hub.news();
    let (missed, again) = app.hub.catch_up(since);
    let mut last = missed.last().map_or(since, |line| line.at);
    let mut state = Map::new();
    let mut about = Value::Null;
    send(&mut socket, readings(&missed, again)).await?;
    loop {
        // A key that was taken back ends the connection too.
        let guest = app.guest(headers).map_err(|_| ())?;
        let time = now();
        let new = app.about(&guest);
        if new != about {
            send(&mut socket, event("link", "about", time, new.clone())).await?;
            about = new;
        }
        let new = json!({ "sources": app.hub.states(time), "notices": [] });
        if let Some(news) = changes(&mut state, new) {
            send(&mut socket, event("metrics", "state", time, news)).await?;
        }
        tokio::select! {
            update = updates.recv() => {
                if matches!(update, Err(RecvError::Closed)) {
                    return Err(());
                }
                let (missed, again) = app.hub.catch_up(last);
                if let Some(newest) = missed.last() {
                    last = newest.at;
                    send(&mut socket, readings(&missed, again)).await?;
                }
            }
            _ = news.changed() => {}
            message = socket.recv() => match message {
                Some(Ok(Message::Close(_)) | Err(_)) | None => return Err(()),
                Some(Ok(_)) => tokio::time::sleep(Duration::from_millis(100)).await,
            },
        }
    }
}

async fn serve(
    app: &App,
    token: &str,
    session: &Session,
    wanted: Wanted,
    mut socket: WebSocket,
) -> Result<(), ()> {
    let since = wanted.since;
    let known = wanted.since_of();
    let mut link_news = app.links.news();
    let mut servers = Value::Null;
    let mut sent: HashMap<String, Sent> = HashMap::new();
    // Subscribe first, so nothing falls between the catch-up and the first live reading.
    let mut updates = app.hub.subscribe();
    let mut news = app.hub.news();
    let mut desk_news = app.desk.news();
    let mut desk = Value::Null;
    let mut alert_news = app.alerts.news();
    let mut alerts = Value::Null;
    let mut live_news = app.lives.news();
    let mut lives = super::live::Known::new();
    let (missed, again) = app.hub.catch_up(since);
    let mut last = missed.last().map_or(since, |line| line.at);
    let mut state = Map::new();
    send(&mut socket, readings(&missed, again)).await?;
    loop {
        let time = now();
        if app
            .sessions
            .check(token, time, &app.config.current(), false)
            .is_none()
        {
            send(&mut socket, event("session", "ended", time, Value::Null)).await?;
            return Err(());
        }
        let new = json!({ "sources": app.hub.states(time), "notices": app.notices() });
        if let Some(news) = changes(&mut state, new) {
            send(&mut socket, event("metrics", "state", time, news)).await?;
        }
        let new = app.desk.view(session.uid);
        if new != desk {
            send(&mut socket, event("desk", "all", time, new.clone())).await?;
            desk = new;
        }
        let new = app.alerts.view(&session.user);
        if new != alerts {
            send(&mut socket, event("alerts", "all", time, new.clone())).await?;
            alerts = new;
        }
        if let Some(changed) = app.lives.changes(&session.user, &mut lives) {
            send(&mut socket, event("live", "some", time, changed)).await?;
        }
        let far = app.links.all();
        let new = json!({ "servers": far.iter().map(|far| far.view()).collect::<Vec<_>>() });
        if new != servers {
            send(&mut socket, event("servers", "all", time, new.clone())).await?;
            servers = new;
        }
        sent.retain(|name, _| far.iter().any(|far| far.server.name == *name));
        for far in &far {
            let name = &far.server.name;
            let sent = sent.entry(name.clone()).or_insert_with(|| Sent {
                last: known.get(name).copied().unwrap_or(0),
                ..Sent::default()
            });
            for event in far_events(far, sent, time) {
                send(&mut socket, event).await?;
            }
        }
        tokio::select! {
            update = updates.recv() => match update {
                Ok(line) if line.at > last => {
                    last = line.at;
                    send(&mut socket, reading(&line)).await?;
                }
                // Already sent, or the clock was set back, or this page missed some.
                Ok(_) | Err(RecvError::Lagged(_)) => {
                    let (missed, again) = app.hub.catch_up(last);
                    if let Some(newest) = missed.last() {
                        last = newest.at;
                        send(&mut socket, readings(&missed, again)).await?;
                    }
                }
                Err(RecvError::Closed) => return Err(()),
            },
            // The next round sends it. The hub lives as long as this program.
            _ = news.changed() => {}
            _ = desk_news.changed() => {}
            _ = alert_news.changed() => {}
            _ = live_news.changed() => {}
            _ = link_news.changed() => {}
            // The page only sends closing and keep-alive messages.
            message = socket.recv() => match message {
                Some(Ok(Message::Close(_)) | Err(_)) | None => return Err(()),
                Some(Ok(_)) => tokio::time::sleep(Duration::from_millis(100)).await,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::Values;

    fn text(message: Message) -> Value {
        serde_json::from_str(message.to_text().unwrap()).unwrap()
    }

    #[test]
    fn only_sources_that_changed_are_sent() {
        let state = |a: u64, b: u64, notices: Value| json!({ "sources": { "a": a, "b": b }, "notices": notices });
        let mut sent = Map::new();
        let first = state(1, 1, json!([]));
        assert_eq!(changes(&mut sent, first.clone()), Some(first.clone()));
        assert_eq!(changes(&mut sent, first), None);
        let news = changes(&mut sent, state(1, 2, json!([])));
        assert_eq!(news, Some(json!({ "sources": { "b": 2 }, "notices": [] })));
        let news = changes(&mut sent, state(1, 2, json!(["x"])));
        assert_eq!(news, Some(json!({ "sources": {}, "notices": ["x"] })));
    }

    #[test]
    fn events_have_a_topic_type_and_number() {
        let mut values = Values::default();
        values[0] = Some(12.3456);
        let line = Line { at: 7, values };
        let one = text(reading(&line));
        assert_eq!(one["topic"], "metrics");
        assert_eq!(one["type"], "reading");
        assert_eq!(one["seq"], 7);
        assert_eq!(one["data"]["values"]["cpu"], 12.35);
        assert_eq!(one["data"]["values"]["temp"], Value::Null);

        let many = text(readings(&[line, Line { at: 9, values }], true));
        assert_eq!(many["seq"], 9);
        assert_eq!(many["data"]["at"], json!([7, 9]));
        assert_eq!(many["data"]["values"]["cpu"], json!([12.35, 12.35]));
        assert_eq!(text(readings(&[], false))["seq"], 0);
        assert_eq!(many["data"]["again"], true);
    }
}

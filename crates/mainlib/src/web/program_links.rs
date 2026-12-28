//! Lets the program of a plugin ask itself on a linked server, also when no page is open. This
//! program holds the key and passes on; the other server decides. See `plugin_kit::link`.

use std::collections::HashSet;

use plugin_kit::link::{News, Server, What, Wish};
use tokio::{
    sync::mpsc,
    task::{AbortHandle, JoinSet},
};

use super::*;
use crate::{
    links::{Far, State as LinkState},
    plugins::{
        client::{self, Heard, Tells},
        manifest::Permission,
    },
};

/// The program of one plugin of one person.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct Who {
    id: String,
    user: String,
}

/// The linked servers where this person may use this plugin. One that was never heard is among
/// them, because it did not say no.
fn servers_of(app: &App, who: &Who) -> Vec<Server> {
    let all = app.links.all().into_iter();
    all.filter_map(|far| {
        let (up, about) = far.look(|copy| (copy.state == LinkState::Up, copy.about.clone()));
        let person = about["agents"]["user"].as_str();
        let has = |plugins: &Vec<Value>| plugins.iter().any(|id| *id == who.id.as_str());
        let theirs = person.is_some_and(|p| rules::servers::may_use_linked_agents(&who.user, p))
            && about["agents"]["plugins"].as_array().is_some_and(has);
        (theirs || about.is_null()).then(|| Server {
            name: far.server.name.clone(),
            up,
            allow: about["agents"]["allow"] == true,
        })
    })
    .collect()
}

impl App {
    fn may_link(&self, who: &Who) -> bool {
        let good = self.plugins.for_person(&who.id, &who.user);
        let allowed = &self.config.current().allowed_users;
        rules::may_sign_in(allowed, &who.user)
            && good.is_some_and(|good| {
                good.0.program.is_some() && good.1.allowed.contains(&Permission::Link)
            })
    }

    /// The programs that get a connection now. Without a linked server nobody does.
    fn linking(&self) -> HashSet<Who> {
        let all = self.plugins.everyone().into_iter();
        all.map(|(id, user)| Who { id, user })
            .filter(|who| self.may_link(who) && !servers_of(self, who).is_empty())
            .collect()
    }
}

/// Keeps a connection to every program that may use one.
pub async fn keep(app: Arc<App>) {
    let mut open: HashMap<Who, tokio::task::JoinHandle<()>> = HashMap::new();
    loop {
        open.retain(|_, task| !task.is_finished());
        for who in app.linking() {
            open.entry(who.clone())
                .or_insert_with(|| tokio::spawn(stay(app.clone(), who)));
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

/// Connects again and again, until this program may not be linked any more.
async fn stay(app: Arc<App>, who: Who) {
    let mut wait = defaults::PROGRAM_RETRY.0;
    while app.linking().contains(&who) {
        let began = tokio::time::Instant::now();
        attend(&app, &who).await;
        if began.elapsed() > defaults::PROGRAM_RETRY.1 {
            wait = defaults::PROGRAM_RETRY.0;
        }
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(defaults::PROGRAM_RETRY.1);
    }
}

/// One connection, until either side ends it.
async fn attend(app: &Arc<App>, who: &Who) {
    let (uid_of, name) = (app.ways.uid_of, who.user.clone());
    let uid = tokio::task::spawn_blocking(move || uid_of(&name)).await;
    let Some(uid) = uid.ok().flatten() else {
        return;
    };
    let socket = app.plugins.places.socket_of(&who.id, uid);
    let servers = servers_of(app, who);
    let Ok((heard, tells)) = client::link(&socket, &who.user, servers.clone()).await else {
        return;
    };
    let (say, says) = mpsc::channel(32);
    // Whichever ends first ends the others, and with them everything that was asked.
    tokio::select! {
        () = hear(app, who, uid, heard, say.clone()) => {}
        () = tell(tells, says) => {}
        () = watch(app, who, servers, say) => {}
    }
}

/// Says what changes with the servers, and that this program is still there.
async fn watch(app: &App, who: &Who, mut last: Vec<Server>, say: mpsc::Sender<Option<News>>) {
    let mut news = app.links.news();
    let mut check = tokio::time::interval(defaults::READ_EVERY);
    loop {
        let mut still = None;
        tokio::select! {
            _ = check.tick() => {
                if !app.may_link(who) {
                    return;
                }
                still = Some(None);
            }
            changed = news.changed() => if changed.is_err() { return },
        }
        let servers = servers_of(app, who);
        if servers != last {
            last.clone_from(&servers);
            still = Some(Some(News::Servers(servers)));
        }
        if let Some(words) = still
            && say.send(words).await.is_err()
        {
            return;
        }
    }
}

async fn tell(mut tells: Tells, mut says: mpsc::Receiver<Option<News>>) {
    while let Some(news) = says.recv().await {
        let sent = tells.send(news.as_ref());
        if !matches!(
            tokio::time::timeout(defaults::SEND_TIMEOUT, sent).await,
            Ok(Ok(()))
        ) {
            return;
        }
    }
}

/// Does what the program asks for.
async fn hear(
    app: &Arc<App>,
    who: &Who,
    uid: u32,
    mut heard: Heard,
    say: mpsc::Sender<Option<News>>,
) {
    let mut tasks = JoinSet::new();
    let mut following: HashMap<u64, AbortHandle> = HashMap::new();
    // The others wait their turn, so that pages can still ask too.
    let turns = Arc::new(Semaphore::new(defaults::PROGRAM_REQUESTS));
    while let Some(Wish { id, what }) = heard.next().await {
        while tasks.try_join_next().is_some() {}
        following.retain(|_, task| !task.is_finished());
        let (app, who, say, turns) = (app.clone(), who.clone(), say.clone(), turns.clone());
        let room = tasks.len() < defaults::PROGRAM_WAITING;
        match what {
            What::End => {
                if let Some(task) = following.remove(&id) {
                    task.abort();
                }
            }
            What::Ask { server, request } => {
                tasks.spawn(async move {
                    let answer = if room {
                        let _turn = turns.acquire().await;
                        ask(&app, &who, &server, request).await
                    } else {
                        Err(too_much())
                    };
                    let answer = answer.map_or_else(|error| error.body, |Json(answer)| answer);
                    let _ = say.send(Some(News::Answer { id, answer })).await;
                });
            }
            What::Events { server, since } => {
                let task = tasks.spawn(async move {
                    let why = if room {
                        follow(&app, &who, uid, &server, since, id, &say).await
                    } else {
                        too_much()
                    };
                    let why = why.body;
                    let _ = say.send(Some(News::Ended { id, why })).await;
                });
                following.insert(id, task);
            }
        }
    }
}

fn too_much() -> ApiError {
    let words = "This plugin asks too much of linked servers at the same time.";
    for_now(ApiError::new(StatusCode::TOO_MANY_REQUESTS, words))
}

/// Marks what may be over in a moment, such as a program there that starts again. So whoever asks
/// can tell it from a no.
fn for_now(mut error: ApiError) -> ApiError {
    let busy = [
        StatusCode::SERVICE_UNAVAILABLE,
        StatusCode::TOO_MANY_REQUESTS,
    ];
    if busy.contains(&error.status) && error.body["code"].is_null() {
        error.body["code"] = "no_answer".into();
    }
    error
}

fn far_of(app: &App, who: &Who, server: &str) -> Result<Arc<Far>, ApiError> {
    if !app.may_link(who) {
        let words = "This plugin may not ask linked servers.";
        return Err(ApiError::new(StatusCode::FORBIDDEN, words));
    }
    // Until it was heard once, nobody knows what it shares
    let far = servers::find(app, server)?;
    if far.look(|copy| copy.about.is_null()) {
        return Err(servers::offline(server, "It was not heard yet."));
    }
    servers::with_agents(app, server, &who.user)
}

async fn ask(app: &App, who: &Who, server: &str, request: Value) -> Result<Json<Value>, ApiError> {
    let far = far_of(app, who, server)?;
    let path = format!("/api/link/plugins/{}/ask", who.id);
    let body = json!({ "request": request, "program": true });
    let answer = servers::ask_plugin(app, far, path, body).await;
    answer.map_err(for_now)
}

/// Passes events on. Gives why they ended.
async fn follow(
    app: &App,
    who: &Who,
    uid: u32,
    server: &str,
    since: u64,
    id: u64,
    say: &mpsc::Sender<Option<News>>,
) -> ApiError {
    let opened = async {
        let far = far_of(app, who, server)?;
        let place = plugins::place_for(app, format!("{} by itself", who.id), uid)?;
        let events = plugins::events_there(&far, &who.id, since, true).await?;
        Ok::<_, ApiError>((far, place, events))
    };
    let (far, _place, mut events) = match opened.await {
        Ok(opened) => opened,
        Err(error) => return error,
    };
    let mut check = tokio::time::interval(defaults::READ_EVERY);
    loop {
        tokio::select! {
            line = events.recv() => {
                let Some(line) = line else {
                    return servers::offline(server, "The connection ended.");
                };
                let event = serde_json::from_str(&line).unwrap_or_default();
                let _ = say.send(Some(News::Event { id, event })).await;
            }
            // The link can be taken away or made anew while the events go on.
            _ = check.tick() => match far_of(app, who, server) {
                Ok(now) if Arc::ptr_eq(&now, &far) => {}
                Ok(_) => return servers::offline(server, "It was linked again."),
                Err(error) => return error,
            }
        }
    }
}

//! Plugins: their pages, and passing requests on to their programs. The dashboard says who is
//! asking; a page cannot. A plugin that fails gives an error here and nothing else notices.

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use plugin_kit::{By, Caller, Kind, Via};
use tokio::sync::{OwnedSemaphorePermit, mpsc};

mod download;

pub use download::Tickets;

use super::*;
use crate::{
    act, link,
    links::Far,
    plugins::{
        client,
        manifest::{Manifest, Permission, Settings, is_file_name},
    },
};

/// A page of a plugin gets no cookies, no network, and no way to reach the page around it
/// except through messages, also when someone opens its address by itself.
const PAGE_POLICY: &str = "sandbox allow-scripts allow-forms; default-src 'none'; \
     script-src 'self'; style-src 'self'; img-src 'self' data: blob:; font-src 'self'; \
     form-action 'none'; base-uri 'none'; frame-ancestors 'self'";

pub fn router() -> Router<Arc<App>> {
    Router::new()
        .route("/api/plugins", get(list))
        .route("/api/plugins/review", post(review))
        .route("/api/plugins/agree", post(agree))
        .route("/api/plugins/{id}/ask", post(ask))
        .route("/api/plugins/{id}/tile", post(tile))
        .route("/api/plugins/{id}/download", post(download::start))
        .route("/api/plugins/{id}/download/{ticket}", get(download::send))
        .route("/api/plugins/{id}/events", any(events))
        .route("/plugins/{id}/{*file}", get(file))
        .layer(DefaultBodyLimit::max(defaults::MAX_FILE_REQUEST))
}

/// What linked servers may ask, with their key.
pub fn for_servers() -> Router<Arc<App>> {
    Router::new()
        .route("/api/link/plugins/{id}/ask", post(far_ask))
        .route("/api/link/plugins/{id}/tile", post(far_tile))
        .route("/api/link/plugins/{id}/events", any(far_events))
        .layer(DefaultBodyLimit::max(defaults::MAX_FILE_REQUEST))
}

type Answer = Result<Json<Value>, ApiError>;

async fn list(State(app): State<Arc<App>>, headers: HeaderMap) -> Answer {
    let (_, session) = app.session(&headers, false)?;
    let plugins = app.plugins.list_for(&session.user);
    Ok(Json(json!({ "ok": true, "plugins": plugins })))
}

/// What people agreed to, by their number and the folder: the permissions and the mark of what
/// they read. A plugin is only added with it.
#[derive(Default)]
pub struct Agreed(Mutex<HashMap<(u32, String), (u64, String)>>);

impl Agreed {
    fn put(&self, uid: u32, folder: &str, what: String) {
        let mut all = self.0.lock().unwrap();
        all.retain(|_, (at, _)| now() < *at + defaults::ACTIONS_KEPT_MS);
        all.insert((uid, folder.into()), (now(), what));
    }

    /// It stays for a while, because sudo may still ask for a password.
    pub fn take(&self, uid: u32, folder: &str) -> Option<String> {
        let all = self.0.lock().unwrap();
        let (at, what) = all.get(&(uid, folder.to_string()))?;
        (now() < at + defaults::ACTIONS_KEPT_MS).then(|| what.clone())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Review {
    folder: String,
}

async fn look_at(
    app: &App,
    uid: u32,
    folder: String,
) -> Result<(String, Manifest, String), ApiError> {
    let cannot = |error: &str| {
        ApiError::new(StatusCode::BAD_REQUEST, "This folder cannot be added.")
            .field("folder")
            .hint(error)
    };
    match app.act.ask(uid, &act::Request::Plugin { folder }).await {
        Ok(act::Answer::Plugin {
            folder,
            manifest,
            mark,
        }) => Ok((folder, *manifest, mark)),
        Ok(act::Answer::Failed { error }) => Err(cannot(&error)),
        Ok(_) => Err(cannot("your own process answered something else")),
        Err(error) => Err(cannot(&error)),
    }
}

/// What a plugin says about itself, for a person to read. Changes nothing.
async fn review(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Json(wanted): Json<Review>,
) -> Answer {
    let (_, session) = app.session(&headers, true)?;
    let (folder, manifest, mark) = look_at(&app, session.uid, wanted.folder).await?;
    let here = app.plugins.has(&manifest.id);
    let suggested = app.plugins.suggested(&manifest);
    Ok(Json(
        json!({ "ok": true, "folder": folder, "plugin": manifest, "mark": mark, "here": here,
            "suggested": suggested }),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Agree {
    folder: String,
    mark: String,
    allowed: Vec<Permission>,
}

/// Remembers what a person allows. The action plugin.add then needs their sudo.
async fn agree(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Json(wanted): Json<Agree>,
) -> Answer {
    let (_, session) = app.session(&headers, true)?;
    let (folder, _, mark) = look_at(&app, session.uid, wanted.folder).await?;
    if mark != wanted.mark {
        let words = "Its plugin.yaml changed after you read it.";
        return Err(ApiError::new(StatusCode::CONFLICT, words).hint("Look at it again."));
    }
    let names: Vec<_> = wanted.allowed.iter().map(|p| p.name()).collect();
    let names = if names.is_empty() {
        "none".into()
    } else {
        names.join(",")
    };
    app.agreed
        .put(session.uid, &folder, format!("{names} {mark}"));
    Ok(Json(json!({ "ok": true })))
}

fn not_yours() -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, "You cannot use this plugin.")
        .hint("It is off, not on this server, or not for you. See: sudo mainlib plugin list")
}

/// Who asks a plugin here: a person who is signed in, or one who uses a linked server.
struct Asker {
    user: String,
    uid: u32,
    via: Option<Via>,
    /// The plugin there asks by itself, not a person.
    program: bool,
}

impl Asker {
    fn here(session: Session) -> Self {
        Self {
            user: session.user,
            uid: session.uid,
            via: None,
            program: false,
        }
    }

    /// The person whose plugins the linked server with this key may use. Who that is and what they
    /// may do comes from the key, never from the request.
    async fn from_server(app: &App, headers: &HeaderMap, program: bool) -> Result<Self, ApiError> {
        let guest = app.guest(headers)?;
        let refused = |words: &str| ApiError::new(StatusCode::FORBIDDEN, words);
        let user = app.agents_for(&guest).ok_or_else(|| {
            refused("This server does not share its agents.")
                .hint("Make a new key there with: sudo mainlib server share NAME --agents PERSON")
        })?;
        let (uid_of, name) = (app.ways.uid_of, user.to_string());
        let uid = tokio::task::spawn_blocking(move || uid_of(&name)).await;
        let uid = uid.ok().flatten();
        Ok(Self {
            uid: uid.ok_or_else(|| refused("This person is no longer on this server."))?,
            user: user.to_string(),
            via: Some(Via {
                server: guest.name,
                // A program never says yes for its person.
                allow: guest.allow_once && !program,
            }),
            program,
        })
    }

    /// How the program of plugin `id` gets to know who asks.
    fn caller(&self, id: &str) -> Caller {
        let mut caller = Caller::person(&self.user);
        if self.program {
            caller.by = By {
                kind: Kind::Plugin,
                name: id.into(),
            };
        }
        caller.via = self.via.clone();
        caller
    }

    /// For the action log.
    fn via(&self) -> String {
        match &self.via {
            None => "person".into(),
            Some(via) if self.program => format!("plugin on {}", via.server),
            Some(via) => format!("server {}", via.server),
        }
    }
}

fn usable(app: &App, id: &str, user: &str) -> Result<Arc<(Manifest, Settings)>, ApiError> {
    app.plugins.for_person(id, user).ok_or_else(not_yours)
}

fn program_of(app: &App, id: &str, asker: &Asker) -> Result<(Manifest, PathBuf), ApiError> {
    let good = usable(app, id, &asker.user)?;
    if good.0.program.is_none() {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "This plugin has no program.",
        ));
    }
    let socket = app.plugins.places.socket_of(id, asker.uid);
    Ok((good.0.clone(), socket))
}

fn unreachable(name: &str, error: &str) -> ApiError {
    let words = format!("{name} could not be reached.");
    ApiError::new(StatusCode::SERVICE_UNAVAILABLE, &words).hint(&format!(
        "{error}. If it stays, look at: journalctl -u 'mainlib-plugin-*'"
    ))
}

/// What the page gets when there was no answer. With `no_answer`, the program may still do it.
pub fn failed(name: &str, why: &client::Failed) -> ApiError {
    let mut error = unreachable(name, &why.to_string());
    if *why == client::Failed::TooLong {
        error.body["code"] = "no_answer".into();
    }
    error
}

/// Gives the program's own answer. Its refusals look like those of the dashboard.
async fn pass_on(
    plugin: &Manifest,
    socket: &std::path::Path,
    asker: &Asker,
    request: Value,
) -> Answer {
    let asked = client::ask(
        socket,
        asker.caller(&plugin.id),
        request,
        defaults::PLUGIN_ANSWER_TIME,
    );
    said(asked.await.map_err(|why| failed(&plugin.name, &why))?)
}

fn said(answer: Value) -> Answer {
    if answer["ok"] == true {
        return Ok(Json(answer));
    }
    Err(ApiError {
        status: StatusCode::BAD_REQUEST,
        body: answer,
    })
}

/// A command of an agent, for the program of this plugin.
pub async fn ask_as_agent(
    app: &App,
    id: &str,
    asker: &super::actions::Asker,
    by: By,
    request: Value,
) -> Answer {
    let person = Asker {
        user: asker.user.clone(),
        uid: asker.uid,
        via: None,
        program: false,
    };
    let (manifest, socket) = program_of(app, id, &person)?;
    let mut caller = person.caller(id);
    caller.by = by;
    let asked = client::ask(&socket, caller, request, defaults::PLUGIN_ANSWER_TIME);
    said(asked.await.map_err(|why| failed(&manifest.name, &why))?)
}

pub fn not_logged(error: &str) -> ApiError {
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "This cannot be written to the action log, so it was not done.",
    )
    .hint(error)
}

/// How something ended, for the action log.
pub fn result_of(answer: &Answer) -> String {
    match answer {
        Ok(_) => "ok".to_string(),
        Err(error) => {
            let words = error.body["error"].as_str().unwrap_or("failed");
            words.chars().take(200).collect()
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ask {
    request: Value,
    /// The linked server whose program is asked.
    server: Option<String>,
}

/// A request from the plugin's page, for its program here or on a linked server.
async fn ask(
    State(app): State<Arc<App>>,
    who: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(Ask { request, server }): Json<Ask>,
) -> Answer {
    // Pages also ask by themselves, so this does not count as the person being active.
    let (_, session) = app.session(&headers, false)?;
    ask_there(&app, session, who, &id, server.as_deref(), request).await
}

/// Asks for a person who is signed in here. Without a `server`, the program here.
async fn ask_there(
    app: &App,
    session: Session,
    who: ConnectInfo<SocketAddr>,
    id: &str,
    server: Option<&str>,
    request: Value,
) -> Answer {
    if let Some(server) = server {
        // Its own action log says what was done there.
        usable(app, id, &session.user)?;
        let far = servers::with_agents(app, server, &session.user)?;
        let path = format!("/api/link/plugins/{id}/ask");
        return servers::ask_plugin(app, far, path, json!({ "request": request })).await;
    }
    ask_here(app, &Asker::here(session), who, id, request).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FarAsk {
    request: Value,
    /// The plugin there asks by itself. The other server says so, its plugin cannot.
    #[serde(default)]
    program: bool,
}

/// The same from a linked server.
async fn far_ask(
    State(app): State<Arc<App>>,
    who: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(FarAsk { request, program }): Json<FarAsk>,
) -> Answer {
    let asker = Asker::from_server(&app, &headers, program).await?;
    ask_here(&app, &asker, who, &id, request).await
}

/// A request with `do` changes something, so it is written to the action log before it is passed
/// on.
async fn ask_here(
    app: &App,
    asker: &Asker,
    who: ConnectInfo<SocketAddr>,
    id: &str,
    request: Value,
) -> Answer {
    let (manifest, socket) = program_of(app, id, asker)?;
    let action = request["do"].as_str();
    let Some(action) = action.filter(|action| rules::servers::is_logged(action)) else {
        return pass_on(&manifest, &socket, asker, request).await;
    };
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.');
    let action: String = action.chars().filter(|c| plain(*c)).take(40).collect();
    let target = request["id"].as_str().unwrap_or_default();
    let target: String = target.chars().filter(|c| plain(*c)).take(60).collect();
    let from = address_of(who).to_string();
    let entry = app
        .store
        .log_start(
            &asker.user,
            &asker.via(),
            &from,
            &format!("{}: {action}", manifest.name),
            &target,
        )
        .await
        .map_err(|error| not_logged(&error))?;
    let answer = pass_on(&manifest, &socket, asker, request).await;
    let _ = app.store.log_finish(entry, &result_of(&answer)).await;
    answer
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TileQuery {
    tile: String,
    /// The tile's settings, as they are in the dashboard file.
    settings: Value,
    /// The linked server whose program fills it.
    server: Option<String>,
}

fn fills(good: &(Manifest, Settings), tile: &str) -> Result<(), ApiError> {
    if good.1.allowed.contains(&Permission::Tiles) && good.0.tiles.iter().any(|t| t.kind == tile) {
        return Ok(());
    }
    let words = "This plugin does not fill a tile with this name.";
    Err(ApiError::new(StatusCode::NOT_FOUND, words).field("tile"))
}

/// What a tile shows now.
async fn tile(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(query): Json<TileQuery>,
) -> Answer {
    let (_, session) = app.session(&headers, false)?;
    fills(&*usable(&app, &id, &session.user)?, &query.tile)?;
    if let Some(server) = &query.server {
        let far = servers::with_agents(&app, server, &session.user)?;
        let path = format!("/api/link/plugins/{id}/tile");
        let body = json!({ "tile": query.tile, "settings": query.settings });
        return servers::ask_plugin(&app, far, path, body).await;
    }
    tile_here(&app, &Asker::here(session), &id, query).await
}

/// The same for a linked server.
async fn far_tile(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(query): Json<TileQuery>,
) -> Answer {
    let asker = Asker::from_server(&app, &headers, false).await?;
    tile_here(&app, &asker, &id, query).await
}

async fn tile_here(app: &App, asker: &Asker, id: &str, query: TileQuery) -> Answer {
    fills(&*usable(app, id, &asker.user)?, &query.tile)?;
    let (manifest, socket) = program_of(app, id, asker)?;
    let request = json!({ "tile": query.tile, "settings": query.settings });
    pass_on(&manifest, &socket, asker, request).await
}

#[derive(Deserialize)]
struct Since {
    #[serde(default)]
    since: u64,
    server: Option<String>,
    /// See `FarAsk`.
    #[serde(default)]
    program: bool,
}

/// Who follows the events of a plugin.
enum Follower {
    /// A page, by its session. The second is the linked server whose events these are.
    Page(String, Option<Arc<Far>>),
    /// A linked server, by its key. The second is the person whose program this is.
    Server(HeaderMap, String),
}

impl Follower {
    /// Rights can end while the events go on.
    fn may_go_on(&self, app: &App, id: &str) -> Option<()> {
        match self {
            Self::Page(token, far) => {
                let config = app.config.current();
                let session = app.sessions.check(token, now(), &config, false)?;
                app.plugins.for_person(id, &session.user)?;
                let Some(far) = far else { return Some(()) };
                let same = app.links.find(&far.server.name)?;
                Arc::ptr_eq(&same, far).then_some(())
            }
            Self::Server(headers, user) => {
                let guest = app.guest(headers).ok()?;
                // The key may be someone else's by now
                let now = app.agents_for(&guest).filter(|now| now == user)?;
                app.plugins.for_person(id, now)?;
                Some(())
            }
        }
    }
}

/// Room for one more follower of a plugin.
pub fn place_for(app: &App, who: String, uid: u32) -> Result<OwnedSemaphorePermit, ApiError> {
    let mut open = app.plugin_pages.lock().unwrap();
    let places = open
        .entry((who, uid))
        .or_insert_with(|| Arc::new(Semaphore::new(defaults::PLUGIN_PAGES)));
    places.clone().try_acquire_owned().map_err(|_| {
        let words = "This plugin is open in too many places.";
        ApiError::new(StatusCode::TOO_MANY_REQUESTS, words).hint("Close some of its tabs.")
    })
}

/// The events of the program here, line by line, until nobody takes them.
async fn events_here(
    app: &App,
    id: &str,
    asker: &Asker,
    since: u64,
) -> Result<mpsc::Receiver<String>, ApiError> {
    let (manifest, socket) = program_of(app, id, asker)?;
    let lines = client::events(&socket, asker.caller(id), since).await;
    let mut lines = lines.map_err(|error| unreachable(&manifest.name, &error))?;
    let (send, events) = mpsc::channel(32);
    // Reading a line must not be cut short, so it has a task of its own.
    tokio::spawn(async move {
        loop {
            tokio::select! {
                biased;
                () = send.closed() => return,
                line = lines.next() => {
                    let Some(line) = line else { return };
                    if send.send(line).await.is_err() {
                        return;
                    }
                }
            }
        }
    });
    Ok(events)
}

/// The same from a linked server. `program` is whether the plugin here asks by itself.
pub async fn events_there(
    far: &Arc<Far>,
    id: &str,
    since: u64,
    program: bool,
) -> Result<mpsc::Receiver<String>, ApiError> {
    let name = far.server.name.clone();
    let path = format!("/api/link/plugins/{id}/events?since={since}&program={program}");
    let (send, events) = mpsc::channel(32);
    let mine = far.clone();
    let opened = tokio::task::spawn_blocking(move || {
        let mut lines = link::Events::of(&mine.server, &path)?;
        let follow = move || {
            // It says every moment that it is still there, so this also ends in time.
            while let Ok(event) = lines.read() {
                if send.is_closed() {
                    return;
                }
                if event["seq"].is_u64() && send.blocking_send(event.to_string()).is_err() {
                    return;
                }
            }
        };
        let started = std::thread::Builder::new()
            .name(format!("events {}", mine.server.name))
            .stack_size(512 * 1024)
            .spawn(follow);
        started.map(|_| ()).map_err(link::Problem::from)
    });
    match opened.await {
        Ok(Ok(())) => Ok(events),
        Ok(Err(problem)) => Err(servers::offline(&name, &problem.to_string())),
        Err(error) => Err(servers::offline(&name, &error.to_string())),
    }
}

/// What happens in a plugin, as it happens, here or on a linked server.
async fn events(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(Since { since, server, .. }): Query<Since>,
    upgrade: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    let (token, session) = app.session(&headers, false)?;
    let uid = session.uid;
    let (who, events, far) = match server {
        None => {
            let place = place_for(&app, id.clone(), uid)?;
            let events = events_here(&app, &id, &Asker::here(session), since).await?;
            (place, events, None)
        }
        Some(server) => {
            usable(&app, &id, &session.user)?;
            let far = servers::with_agents(&app, &server, &session.user)?;
            let place = place_for(&app, format!("{id} of {server}"), uid)?;
            let events = events_there(&far, &id, since, false).await?;
            (place, events, Some(far))
        }
    };
    let follower = Follower::Page(token, far);
    Ok(follow(app, upgrade, id, follower, who, events))
}

/// The same for a linked server.
async fn far_events(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(Since { since, program, .. }): Query<Since>,
    upgrade: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    let asker = Asker::from_server(&app, &headers, program).await?;
    let place = place_for(&app, format!("{id} for {}", asker.via()), asker.uid)?;
    let events = events_here(&app, &id, &asker, since).await?;
    let follower = Follower::Server(headers, asker.user.clone());
    Ok(follow(app, upgrade, id, follower, place, events))
}

fn follow(
    app: Arc<App>,
    upgrade: WebSocketUpgrade,
    id: String,
    follower: Follower,
    place: OwnedSemaphorePermit,
    mut events: mpsc::Receiver<String>,
) -> Response {
    upgrade
        .max_message_size(1024)
        .on_upgrade(move |socket| async move {
            let _place = place;
            // An error means that the other side went away.
            let _ = forward(&app, &follower, &id, &mut events, socket).await;
        })
}

async fn forward(
    app: &App,
    follower: &Follower,
    id: &str,
    events: &mut mpsc::Receiver<String>,
    mut socket: WebSocket,
) -> Result<(), ()> {
    let mut check = tokio::time::interval(defaults::READ_EVERY);
    loop {
        let text = tokio::select! {
            line = events.recv() => line.ok_or(())?,
            _ = check.tick() => {
                follower.may_go_on(app, id).ok_or(())?;
                match follower {
                    Follower::Page(..) => continue,
                    // A server takes silence for a lost connection.
                    Follower::Server(..) => "{}".into(),
                }
            }
            message = socket.recv() => match message {
                Some(Ok(Message::Close(_)) | Err(_)) | None => return Err(()),
                Some(Ok(_)) => {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                }
            },
        };
        let sent = socket.send(Message::text(text));
        match tokio::time::timeout(defaults::SEND_TIMEOUT, sent).await {
            Ok(Ok(())) => {}
            _ => return Err(()),
        }
    }
}

fn type_of(name: &str) -> Option<&'static str> {
    Some(match name.rsplit_once('.')?.1 {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" => "image/jpeg",
        "webp" => "image/webp",
        "woff2" => "font/woff2",
        _ => return None,
    })
}

/// A web file of a plugin. The sandbox keeps cookies away from its requests, so these files
/// are open to anyone who can reach the dashboard, like the dashboard's own.
async fn file(State(app): State<Arc<App>>, Path((id, file)): Path<(String, String)>) -> Response {
    let missing = || {
        ApiError::new(StatusCode::NOT_FOUND, "There is nothing at this address.").into_response()
    };
    let safe = file.split('/').all(is_file_name);
    let (Some(_), Some(kind), true) = (app.plugins.switched_on(&id), type_of(&file), safe) else {
        return missing();
    };
    let path = app.plugins.places.files.join(&id).join("web").join(&file);
    let content = tokio::task::spawn_blocking(move || std::fs::read(path)).await;
    let Ok(Ok(content)) = content else {
        return missing();
    };
    (
        [
            (header::CONTENT_TYPE, kind),
            (header::CACHE_CONTROL, "no-cache"),
            (header::CONTENT_SECURITY_POLICY, PAGE_POLICY),
            (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
        ],
        content,
    )
        .into_response()
}

//! Linked servers, from both sides. This server answers the ones that may look here, and passes
//! on what a page asks of the ones that it shows. Both only look.

use super::*;
use crate::{
    link::{self, Problem},
    links::{Far, State as LinkState},
    servers::Shared,
};

/// Who looks: a person who is signed in here, or another server with its key.
pub enum Viewer {
    Person(Session),
    Server(Shared),
}

impl Viewer {
    /// Whose view it is.
    pub fn user(&self) -> &str {
        match self {
            Self::Person(session) => &session.user,
            Self::Server(server) => &server.user,
        }
    }
}

impl App {
    /// The other server that sends this key, if its person may still sign in here.
    pub fn guest(&self, headers: &HeaderMap) -> Result<Shared, ApiError> {
        let guest = keys::key_of(headers).and_then(|key| self.links.guest(key));
        let allowed = &self.config.current().allowed_users;
        guest
            .filter(|guest| rules::may_sign_in(allowed, &guest.user))
            .ok_or_else(|| {
                ApiError::new(StatusCode::UNAUTHORIZED, "This key does not work.")
                    .hint("Make a new one here with: sudo mainlib server share NAME")
            })
    }

    /// For what other servers may see too. A key counts by itself, whatever else is sent along.
    pub fn viewer(&self, headers: &HeaderMap, active: bool) -> Result<Viewer, ApiError> {
        if keys::key_of(headers).is_some() {
            return Ok(Viewer::Server(self.guest(headers)?));
        }
        let (_, session) = self.session(headers, active)?;
        Ok(Viewer::Person(session))
    }

    /// What a linked server is told about this one.
    pub fn about(&self, guest: &Shared) -> Value {
        json!({
            "user": guest.user,
            "system": self.system,
            "version": env!("CARGO_PKG_VERSION"),
        })
    }
}

/// Says to a linked server who this is, and so whether its key works.
pub async fn about(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let mut about = app.about(&app.guest(&headers)?);
    about["ok"] = true.into();
    Ok(Json(about))
}

fn offline(name: &str, why: &str) -> ApiError {
    let words = format!("{name} does not answer.");
    let mut error = ApiError::new(StatusCode::SERVICE_UNAVAILABLE, &words).hint(why);
    error.body["code"] = "server_offline".into();
    error.body["server"] = name.into();
    error
}

/// Says so at once if a linked server is offline, in place of waiting for it.
pub fn is_there(far: &Far) -> Result<(), ApiError> {
    far.look(|copy| {
        if copy.state != LinkState::Down {
            return Ok(());
        }
        let why = copy.problem.as_ref().map(Problem::to_string);
        Err(offline(&far.server.name, &why.unwrap_or_default()))
    })
}

/// Asks a linked server for `path`, which begins after `/api/` and may have a query.
pub async fn ask(app: &App, far: Arc<Far>, path: String) -> Result<Value, ApiError> {
    let name = far.server.name.clone();
    is_there(&far)?;
    let room = app.link_requests.clone().try_acquire_owned();
    let room = room.map_err(|_| {
        let words = "Too much is asked of linked servers at the same time.";
        ApiError::new(StatusCode::SERVICE_UNAVAILABLE, words).hint("Try again in a moment.")
    })?;
    // The notes of an update come from its makers first.
    let limit = if path.starts_with("updates/notes") {
        defaults::LINK_NOTES_TIME
    } else {
        defaults::LINK_ANSWER_TIME
    };
    let asked = tokio::task::spawn_blocking(move || {
        let _room = room;
        link::get(&far.server, &format!("/api/{path}"), limit)
    });
    let answer = asked
        .await
        .map_err(|error| offline(&name, &error.to_string()))?;
    match answer {
        Ok((200, answer)) => Ok(answer),
        // Its key ended. Passed on as it is, the page would think that the person is signed out.
        Ok((401, _)) => Err(offline(&name, "Its key no longer works.")),
        Ok((status, answer)) => {
            let words = answer["error"].as_str().unwrap_or("It could not do this.");
            let status = StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY);
            let error = ApiError::new(status, &format!("{name}: {words}"));
            Err(error.hint(answer["hint"].as_str().unwrap_or_default()))
        }
        Err(problem @ (Problem::Away(_) | Problem::Stranger | Problem::Refused(_))) => {
            Err(offline(&name, &problem.to_string()))
        }
    }
}

/// The linked server with this name.
pub fn find(app: &App, name: &str) -> Result<Arc<Far>, ApiError> {
    app.links.find(name).ok_or_else(|| {
        let words = "There is no linked server with this name.";
        ApiError::new(StatusCode::NOT_FOUND, words)
            .field("server")
            .hint("See which there are with the command: servers")
    })
}

/// The action log there is only for the same person here.
pub fn log_is_for(far: &Far, viewer: &str) -> Result<(), ApiError> {
    let person = far.look(|copy| copy.about["user"].as_str().map(str::to_string));
    if person.is_some_and(|person| rules::servers::may_see_linked_log(viewer, &person)) {
        return Ok(());
    }
    let words = format!(
        "The action log of {} belongs to someone else.",
        far.server.name
    );
    Err(ApiError::new(StatusCode::FORBIDDEN, &words)
        .hint("Its key was made for another person there."))
}

/// Passes on what a page asks of a linked server.
pub async fn pass_on(
    State(app): State<Arc<App>>,
    Path((name, path)): Path<(String, String)>,
    headers: HeaderMap,
    uri: Uri,
) -> Result<Json<Value>, ApiError> {
    let (_, session) = app.session(&headers, false)?;
    let far = find(&app, &name)?;
    if !rules::servers::may_pass_on(&path) {
        let words = "This cannot be asked of a linked server.";
        return Err(ApiError::new(StatusCode::FORBIDDEN, words)
            .hint(&format!("Open the dashboard of {name} itself for this.")));
    }
    if path == "log" {
        log_is_for(&far, &session.user)?;
    }
    let query = uri.query().map(|query| format!("?{query}"));
    let path = format!("{path}{}", query.unwrap_or_default());
    ask(&app, far, path).await.map(Json)
}

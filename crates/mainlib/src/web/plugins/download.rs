//! Downloads from the program of a plugin, of any size. The page asks for one, and gets an address
//! that works once, for the same session. The browser then takes the file from there, piece by
//! piece from the program, straight to the disk of the person.

use std::{
    io,
    pin::Pin,
    task::{Context, Poll},
    time::Instant,
};

use axum::body::Body;
use futures_core::Stream;
use plugin_kit::base64;

use super::*;
use crate::sessions::random_hex;

/// A file that the browser may fetch.
struct Ticket {
    address: String,
    /// The session that asked for it.
    session: String,
    plugin: String,
    server: Option<String>,
    /// What the program calls it.
    file: String,
    name: String,
    size: u64,
    made: Instant,
}

#[derive(Default)]
pub struct Tickets(Mutex<Vec<Ticket>>);

impl Tickets {
    fn put(&self, ticket: Ticket) {
        let mut all = self.0.lock().unwrap();
        all.retain(|one| one.made.elapsed() < defaults::DOWNLOAD_BEGINS);
        if all.len() >= defaults::DOWNLOADS_WAITING {
            all.remove(0);
        }
        all.push(ticket);
    }

    /// Each one works once.
    fn take(&self, address: &str, session: &str, plugin: &str) -> Option<Ticket> {
        let mut all = self.0.lock().unwrap();
        all.retain(|one| one.made.elapsed() < defaults::DOWNLOAD_BEGINS);
        let at = all.iter().position(|one| {
            one.address == address && one.session == session && one.plugin == plugin
        })?;
        Some(all.remove(at))
    }
}

/// Passes the request on. The program answers with `download`, `name` and `size`.
pub async fn start(
    State(app): State<Arc<App>>,
    who: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(Ask { request, server }): Json<Ask>,
) -> Answer {
    let (token, session) = app.session(&headers, false)?;
    let asked = ask_there(&app, session, who, &id, server.as_deref(), request);
    let Json(mut answer) = asked.await?;
    let (Some(file), Some(name), Some(size)) = (
        answer["download"].as_str(),
        answer["name"].as_str(),
        answer["size"].as_u64(),
    ) else {
        let words = "The plugin answered without a file.";
        return Err(ApiError::new(StatusCode::BAD_GATEWAY, words));
    };
    let address = random_hex(24);
    app.downloads.put(Ticket {
        address: address.clone(),
        session: token,
        plugin: id,
        server,
        file: file.into(),
        name: name.into(),
        size,
        made: Instant::now(),
    });
    answer["download"] = address.into();
    Ok(Json(answer))
}

/// The file itself.
pub async fn send(
    State(app): State<Arc<App>>,
    who: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path((id, address)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let (token, _) = app.session(&headers, false)?;
    let ticket = app.downloads.take(&address, &token, &id).ok_or_else(|| {
        ApiError::new(StatusCode::NOT_FOUND, "This download is over.")
            .hint("Go back to the page and start it again.")
    })?;
    let (name, size) = (named(&ticket.name), ticket.size);
    let (give, pieces) = mpsc::channel(1);
    tokio::spawn(async move {
        let failed = pass_pieces(&app, who, &ticket, &give).await.err();
        if let Some(why) = failed {
            // Breaks the download off, so that nobody takes half a file for the whole one
            let _ = give.send(Err(io::Error::other(why))).await;
        }
    });
    let headers = [
        (header::CONTENT_TYPE, "application/octet-stream".to_string()),
        (header::CONTENT_DISPOSITION, name),
        (header::CONTENT_LENGTH, size.to_string()),
    ];
    Ok((headers, Body::from_stream(Pieces(pieces))).into_response())
}

/// Asks the program for one piece after the other, as fast as the browser takes them.
async fn pass_pieces(
    app: &App,
    who: ConnectInfo<SocketAddr>,
    ticket: &Ticket,
    give: &mpsc::Sender<io::Result<Vec<u8>>>,
) -> Result<(), String> {
    let mut at = 0;
    while at < ticket.size {
        // Rights can end while it goes on. Someone who takes a large file is there for as long as that
        // takes, or it would end with the time after which a quiet page signs out
        let config = app.config.current();
        let session = app.sessions.check(&ticket.session, now(), &config, true);
        let session = session.ok_or("the session ended")?;
        let request = json!({ "get": "download", "id": ticket.file, "at": at });
        let server = ticket.server.as_deref();
        let Json(answer) = ask_there(app, session, who, &ticket.plugin, server, request)
            .await
            .map_err(|error| error.body["error"].to_string())?;
        let piece = answer["data"].as_str().and_then(base64::decode);
        let piece = piece.filter(|piece| !piece.is_empty()).ok_or("no piece")?;
        at += piece.len() as u64;
        if at > ticket.size {
            return Err("there is more than was said".into());
        }
        if give.send(Ok(piece)).await.is_err() {
            // The person stopped it
            return Ok(());
        }
    }
    Ok(())
}

/// How the browser learns the name of a file: all of it for new ones, plain letters for old ones.
fn named(name: &str) -> String {
    let is_plain = |b: u8| b.is_ascii_alphanumeric() || b"._-".contains(&b);
    let plain: String = name
        .chars()
        .map(|c| match c.is_ascii() && (is_plain(c as u8) || c == ' ') {
            true => c,
            false => '_',
        })
        .collect();
    let full: String = name
        .bytes()
        .map(|b| match is_plain(b) {
            true => char::from(b).to_string(),
            false => format!("%{b:02X}"),
        })
        .collect();
    format!("attachment; filename=\"{plain}\"; filename*=UTF-8''{full}")
}

struct Pieces(mpsc::Receiver<io::Result<Vec<u8>>>);

impl Stream for Pieces {
    type Item = io::Result<Vec<u8>>;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context) -> Poll<Option<Self::Item>> {
        self.0.poll_recv(context)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_arrives_whole_and_cannot_add_a_header() {
        assert_eq!(
            named("a b.txt"),
            "attachment; filename=\"a b.txt\"; filename*=UTF-8''a%20b.txt"
        );
        assert_eq!(
            named("Ü\"\r\n;x"),
            "attachment; filename=\"_____x\"; filename*=UTF-8''%C3%9C%22%0D%0A%3Bx"
        );
    }

    #[test]
    fn only_so_many_wait() {
        let tickets = Tickets::default();
        let ticket = |n: usize| Ticket {
            address: n.to_string(),
            session: "s".into(),
            plugin: "p".into(),
            server: None,
            file: String::new(),
            name: String::new(),
            size: 0,
            made: Instant::now(),
        };
        (0..=defaults::DOWNLOADS_WAITING).for_each(|n| tickets.put(ticket(n)));
        assert!(tickets.take("0", "s", "p").is_none());
        assert!(tickets.take("1", "t", "p").is_none());
        assert!(tickets.take("1", "s", "q").is_none());
        assert!(tickets.take("1", "s", "p").is_some());
        assert!(tickets.take("1", "s", "p").is_none());
        let mut old = ticket(500);
        old.made = Instant::now() - defaults::DOWNLOAD_BEGINS;
        tickets.0.lock().unwrap().push(old);
        assert!(tickets.take("500", "s", "p").is_none());
    }
}

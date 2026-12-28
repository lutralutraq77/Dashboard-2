//! The connection to another server: HTTPS to exactly the server whose key this is, one answer at
//! a time or a stream of events. It only blocks the thread that uses it.

use std::{
    fmt,
    io::{self, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    sync::Arc,
    time::{Duration, Instant},
};

use rustls::{
    ClientConfig, ClientConnection, DigitallySignedStruct, Error, SignatureScheme, StreamOwned,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{CryptoProvider, aws_lc_rs, verify_tls12_signature, verify_tls13_signature},
    pki_types::{CertificateDer, ServerName, UnixTime},
};
use serde_json::Value;

use crate::{
    defaults,
    servers::{Key, Linked, split_address},
};

/// Why another server could not be asked.
#[derive(Clone, Debug, PartialEq)]
pub enum Problem {
    /// It cannot be reached, which may pass.
    Away(String),
    /// Something else answers at its address.
    Stranger,
    /// It answers, and says no.
    Refused(String),
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Away(why) => write!(f, "it cannot be reached: {why}"),
            Self::Stranger => write!(
                f,
                "the server at this address has another certificate than the key says. If it is new there, make a new key with: sudo mainlib server share"
            ),
            Self::Refused(why) => write!(f, "it refused: {why}"),
        }
    }
}

impl From<io::Error> for Problem {
    fn from(error: io::Error) -> Self {
        let stranger = error
            .get_ref()
            .and_then(|inner| inner.downcast_ref::<Error>())
            .is_some_and(|error| *error == STRANGER);
        if stranger {
            return Self::Stranger;
        }
        // What Linux says for this is "resource temporarily unavailable".
        let late = matches!(
            error.kind(),
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
        );
        Self::Away(match error.kind() {
            _ if late => "it did not answer in time".into(),
            io::ErrorKind::ConnectionRefused => "no dashboard is open at this address".into(),
            _ => error.to_string(),
        })
    }
}

const STRANGER: Error =
    Error::InvalidCertificate(rustls::CertificateError::ApplicationVerificationFailure);

/// Accepts one certificate and no other. Its names and dates do not matter, because the key came
/// from that server itself.
#[derive(Debug)]
struct Pinned {
    certificate: String,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        certificate: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        if crate::cert::print_of(certificate) != self.certificate {
            return Err(STRANGER);
        }
        Ok(ServerCertVerified::assertion())
    }

    // Anyone can show the certificate. Only its server can sign with it.
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        let known = &self.provider.signature_verification_algorithms;
        verify_tls12_signature(message, certificate, signed, known)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        let known = &self.provider.signature_verification_algorithms;
        verify_tls13_signature(message, certificate, signed, known)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

fn invalid(words: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, words)
}

/// An open connection, and what was read from it but not used yet.
struct Line {
    stream: StreamOwned<ClientConnection, TcpStream>,
    waiting: Vec<u8>,
    /// Everything has to be there by then.
    until: Option<Instant>,
}

impl Line {
    /// `silence` is how long one read may take.
    fn open(server: &Linked, silence: Duration) -> Result<Self, Problem> {
        let (host, port) =
            split_address(&server.address).ok_or(invalid("its address is not right"))?;
        let key = Key::read(&server.key).ok_or(invalid("its key is not right"))?;
        let mut last = io::Error::other("this name has no address");
        let mut open = None;
        for address in (host, port).to_socket_addrs()?.take(4) {
            match TcpStream::connect_timeout(&address, defaults::LINK_CONNECT_TIME) {
                Ok(stream) => {
                    open = Some(stream);
                    break;
                }
                Err(error) => last = error,
            }
        }
        let stream = open.ok_or(last)?;
        stream.set_read_timeout(Some(silence))?;
        stream.set_write_timeout(Some(defaults::LINK_CONNECT_TIME))?;
        stream.set_nodelay(true)?;
        let provider = Arc::new(aws_lc_rs::default_provider());
        let config = ClientConfig::builder_with_provider(provider.clone())
            .with_safe_default_protocol_versions()
            .map_err(io::Error::other)?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Pinned {
                certificate: key.certificate.into(),
                provider,
            }))
            .with_no_client_auth();
        let name = ServerName::try_from(host.to_string()).map_err(io::Error::other)?;
        let tls = ClientConnection::new(Arc::new(config), name).map_err(io::Error::other)?;
        Ok(Self {
            stream: StreamOwned::new(tls, stream),
            waiting: Vec::new(),
            until: None,
        })
    }

    /// Reads some more. False at the end.
    fn more(&mut self) -> io::Result<bool> {
        if self.until.is_some_and(|until| Instant::now() > until) {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let mut piece = [0; 16 * 1024];
        match self.stream.read(&mut piece) {
            Ok(read) => {
                self.waiting.extend_from_slice(&piece[..read]);
                Ok(read > 0)
            }
            // Some close without the proper goodbye.
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// Exactly this many bytes.
    fn take(&mut self, count: usize) -> io::Result<Vec<u8>> {
        while self.waiting.len() < count {
            if !self.more()? {
                return Err(io::Error::other("the connection ended"));
            }
        }
        let rest = self.waiting.split_off(count);
        Ok(std::mem::replace(&mut self.waiting, rest))
    }

    /// Asks, and gives the status of the answer and how long it is. The key goes along only now:
    /// writing starts with the check of the certificate.
    fn ask(
        &mut self,
        server: &Linked,
        what: &str,
        more: &str,
        body: &[u8],
    ) -> io::Result<(u16, usize)> {
        let key = Key::read(&server.key).ok_or(invalid("its key is not right"))?;
        let request = format!(
            "{what} HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {}\r\n{more}\r\n",
            server.address, key.secret
        );
        self.stream.write_all(request.as_bytes())?;
        self.stream.write_all(body)?;
        self.stream.flush()?;
        let end = loop {
            if let Some(at) = self.waiting.windows(4).position(|end| end == b"\r\n\r\n") {
                break at + 4;
            }
            if self.waiting.len() > 32 * 1024 || !self.more()? {
                return Err(invalid("it does not speak HTTP"));
            }
        };
        read_head(&self.take(end)?).ok_or(invalid("it does not speak HTTP"))
    }
}

/// The status, and the length of what follows.
fn read_head(head: &[u8]) -> Option<(u16, usize)> {
    let head = std::str::from_utf8(head).ok()?;
    let mut lines = head.lines();
    let first = lines.next()?.strip_prefix("HTTP/1.1 ")?;
    let status = first.split(' ').next()?.parse().ok()?;
    let length = lines.find_map(|line| {
        let (name, value) = line.split_once(':')?;
        let is = name.eq_ignore_ascii_case("content-length");
        is.then(|| value.trim().parse().ok()).flatten()
    });
    Some((status, length.unwrap_or(0)))
}

/// What the server says in an answer that is not good.
fn refused(status: u16, answer: &Value) -> Problem {
    let part = |name: &str| answer[name].as_str().unwrap_or_default();
    let words = format!("{} {}", part("error"), part("hint"));
    let words = words.trim();
    Problem::Refused(if words.is_empty() {
        format!("it answered with {status}, so it may have an older dashboard")
    } else {
        words.into()
    })
}

/// Asks for one thing. `path` starts with a slash. Gives the status and the answer.
pub fn get(server: &Linked, path: &str, limit: Duration) -> Result<(u16, Value), Problem> {
    let more = "Connection: close\r\n";
    answer(server, &format!("GET {path}"), more, &[], limit)
}

/// The same with something to read for the other server.
pub fn post(
    server: &Linked,
    path: &str,
    body: &Value,
    limit: Duration,
) -> Result<(u16, Value), Problem> {
    let body = body.to_string();
    let more = format!(
        "Connection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n",
        body.len()
    );
    let what = format!("POST {path}");
    answer(server, &what, &more, body.as_bytes(), limit)
}

fn answer(
    server: &Linked,
    what: &str,
    more: &str,
    body: &[u8],
    limit: Duration,
) -> Result<(u16, Value), Problem> {
    let mut line = Line::open(server, limit)?;
    line.until = Some(Instant::now() + limit);
    let (status, length) = line.ask(server, what, more, body)?;
    if length > defaults::MAX_LINK_ANSWER {
        return Err(invalid("its answer is too long").into());
    }
    let body = line.take(length)?;
    let answer = serde_json::from_slice(&body).map_err(|_| invalid("its answer makes no sense"));
    // Whatever stands before it may answer with a page.
    Ok((
        status,
        if status == 200 {
            answer?
        } else {
            answer.unwrap_or_default()
        },
    ))
}

/// Who the other server is, which also says whether the key works.
pub fn about(server: &Linked) -> Result<Value, Problem> {
    match get(server, "/api/link", defaults::LINK_ANSWER_TIME)? {
        (200, answer) => Ok(answer),
        (status, answer) => Err(refused(status, &answer)),
    }
}

/// "mainlib link 1.0". It only shows that the other side knows what a WebSocket is.
const SOCKET_KEY: &str = "bWFpbmxpYiBsaW5rIDEuMA==";

/// The events of another server, for as long as the connection lasts.
pub struct Events {
    line: Line,
    /// The parts of a message that has not ended.
    parts: Vec<u8>,
}

impl Events {
    /// `since` is the time of the last reading that is here already.
    pub fn open(server: &Linked, since: u64) -> Result<Self, Problem> {
        Self::of(server, &format!("/api/link/events?since={since}"))
    }

    /// The events at this path.
    pub fn of(server: &Linked, path: &str) -> Result<Self, Problem> {
        let mut line = Line::open(server, defaults::LINK_SILENCE)?;
        let more = format!(
            "Connection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: {SOCKET_KEY}\r\n"
        );
        let (status, length) = line.ask(server, &format!("GET {path}"), &more, &[])?;
        if status != 101 {
            let body = line.take(length.min(64 * 1024))?;
            return Err(refused(
                status,
                &serde_json::from_slice(&body).unwrap_or_default(),
            ));
        }
        Ok(Self {
            line,
            parts: Vec::new(),
        })
    }

    /// Waits for the next event. An error means that the connection is of no more use.
    pub fn read(&mut self) -> Result<Value, Problem> {
        loop {
            let head = self.line.take(2)?;
            let (last, kind) = (head[0] & 0x80 != 0, head[0] & 0x0f);
            let mut length = u64::from(head[1] & 0x7f);
            if head[1] & 0x80 != 0 {
                return Err(invalid("it does not speak the way a server does").into());
            }
            let longer = match length {
                126 => 2,
                127 => 8,
                _ => 0,
            };
            if longer > 0 {
                let digits = self.line.take(longer)?;
                length = digits.iter().fold(0, |n, d| n << 8 | u64::from(*d));
            }
            let whole = length.saturating_add(self.parts.len() as u64);
            if whole > defaults::MAX_LINK_EVENT as u64 {
                return Err(invalid("it sends too much at once").into());
            }
            let inside = self.line.take(length as usize)?;
            match kind {
                0 | 1 => {
                    self.parts.extend(inside);
                    if last {
                        let whole = std::mem::take(&mut self.parts);
                        return serde_json::from_slice(&whole)
                            .map_err(|_| invalid("its event makes no sense").into());
                    }
                }
                8 => return Err(io::Error::other("it ended the connection").into()),
                9 => self.pong(&inside)?,
                _ => {}
            }
        }
    }

    /// Answers a ping. What a client sends is mixed with four random bytes.
    fn pong(&mut self, inside: &[u8]) -> io::Result<()> {
        let mut mask = [0; 4];
        ::aws_lc_rs::rand::fill(&mut mask).map_err(|_| io::Error::other("no random numbers"))?;
        let inside = &inside[..inside.len().min(125)];
        let mut frame = vec![0x8a, 0x80 | inside.len() as u8];
        frame.extend(mask);
        frame.extend(inside.iter().zip(mask.iter().cycle()).map(|(a, b)| a ^ b));
        self.line.stream.write_all(&frame)?;
        self.line.stream.flush()
    }
}

#[cfg(test)]
mod tests {
    use std::{net::TcpListener, thread};

    use serde_json::json;

    use super::*;
    use crate::{cert, testing::temp_dir};

    /// A server that reads one request and gives these bytes. The second value is what it reads,
    /// with everything that comes within a moment after its answer.
    fn answers_with(bytes: Vec<u8>) -> (Linked, thread::JoinHandle<Vec<u8>>) {
        answers_slowly(vec![bytes])
    }

    /// The same with a tenth of a second after each piece.
    fn answers_slowly(pieces: Vec<Vec<u8>>) -> (Linked, thread::JoinHandle<Vec<u8>>) {
        let dir = temp_dir();
        cert::make(&dir, vec!["nas".into()]).unwrap();
        let key = format!("mlv_{}{}", cert::print(&dir).unwrap(), "5".repeat(32));
        let config = cert::server_config(&dir).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let server = Linked {
            name: "nas".into(),
            address: listener.local_addr().unwrap().to_string(),
            key,
        };
        let reads = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_millis(500)))
                .unwrap();
            let tls = rustls::ServerConnection::new(config).unwrap();
            let mut stream = StreamOwned::new(tls, stream);
            let mut heard = Vec::new();
            let mut piece = [0; 4096];
            while !heard.windows(4).any(|end| end == b"\r\n\r\n") {
                match stream.read(&mut piece) {
                    Ok(read) if read > 0 => heard.extend_from_slice(&piece[..read]),
                    _ => return heard,
                }
            }
            for (i, piece) in pieces.iter().enumerate() {
                if i > 0 {
                    thread::sleep(Duration::from_millis(100));
                }
                let _ = stream.write_all(piece);
                let _ = stream.flush();
            }
            while let Ok(read @ 1..) = stream.read(&mut piece) {
                heard.extend_from_slice(&piece[..read]);
            }
            heard
        });
        (server, reads)
    }

    fn answer(status: &str, body: &str) -> Vec<u8> {
        let length = body.len();
        format!("HTTP/1.1 {status}\r\nContent-Length: {length}\r\n\r\n{body}").into_bytes()
    }

    const SOON: Duration = Duration::from_secs(5);

    #[test]
    fn asks_with_the_key_and_reads_the_answer() {
        let (server, reads) = answers_with(answer("200 OK", r#"{"ok":true}"#));
        let got = get(&server, "/api/metrics?name=cpu", SOON).unwrap();
        assert_eq!(got, (200, json!({ "ok": true })));
        let heard = String::from_utf8(reads.join().unwrap()).unwrap();
        assert!(
            heard.starts_with("GET /api/metrics?name=cpu HTTP/1.1\r\n"),
            "{heard}"
        );
        let secret = "5".repeat(32);
        assert!(heard.contains(&format!("Authorization: Bearer {secret}\r\n")));
        assert!(heard.contains(&format!("Host: {}\r\n", server.address)));
    }

    #[test]
    fn sends_something_to_read_after_the_key() {
        let (server, reads) = answers_with(answer("400 Bad Request", r#"{"ok":false}"#));
        let body = json!({ "request": { "do": "add", "text": "é" } });
        let got = post(&server, "/api/link/plugins/notes/ask", &body, SOON).unwrap();
        assert_eq!(got, (400, json!({ "ok": false })));
        let heard = String::from_utf8(reads.join().unwrap()).unwrap();
        let (head, sent) = heard.split_once("\r\n\r\n").unwrap();
        assert!(head.starts_with("POST /api/link/plugins/notes/ask HTTP/1.1\r\n"));
        assert!(head.contains(&format!("Content-Length: {}", sent.len())));
        assert_eq!(sent, body.to_string());
    }

    #[test]
    fn a_stranger_never_sees_the_key() {
        let (mut server, reads) = answers_with(answer("200 OK", "{}"));
        server.key = format!("mlv_{}{}", "0".repeat(64), "5".repeat(32));
        assert_eq!(get(&server, "/api/link", SOON), Err(Problem::Stranger));
        let heard = reads.join().unwrap();
        assert!(heard.is_empty(), "{heard:?}");
        assert!(
            Problem::Stranger
                .to_string()
                .contains("mainlib server share")
        );
    }

    #[test]
    fn answers_that_make_no_sense_are_said_to() {
        for (bytes, words) in [
            (answer("200 OK", "<html>"), "makes no sense"),
            (b"SSH-2.0-OpenSSH\r\n\r\n".to_vec(), "does not speak HTTP"),
            (vec![b'x'; 40 * 1024], "does not speak HTTP"),
            (
                b"HTTP/1.1 200 OK\r\ncontent-length: 9000000\r\n\r\n".to_vec(),
                "too long",
            ),
        ] {
            let (server, _) = answers_with(bytes);
            let problem = get(&server, "/api/link", SOON).unwrap_err();
            assert!(problem.to_string().contains(words), "{problem}");
        }
        // An error may be a page of whatever stands before it.
        let (server, _) = answers_with(answer("502 Bad Gateway", "<html>"));
        assert_eq!(get(&server, "/api/link", SOON), Ok((502, Value::default())));
    }

    #[test]
    fn nobody_waits_longer_than_asked() {
        let cut = b"HTTP/1.1 200 OK\r\ncontent-length: 10\r\n\r\n{".to_vec();
        let (server, _) = answers_with(cut);
        let began = Instant::now();
        let problem = get(&server, "/api/link", Duration::from_millis(200)).unwrap_err();
        assert!(began.elapsed() < Duration::from_secs(2));
        assert_eq!(problem, Problem::Away("it did not answer in time".into()));

        // Neither does one that always sends a little more.
        let mut pieces = vec![b"HTTP/1.1 200 OK\r\ncontent-length: 90\r\n\r\n".to_vec()];
        pieces.extend(vec![b" ".to_vec(); 30]);
        let (server, _) = answers_slowly(pieces);
        let began = Instant::now();
        let problem = get(&server, "/api/link", Duration::from_millis(400)).unwrap_err();
        assert!(began.elapsed() < Duration::from_secs(2));
        assert_eq!(problem, Problem::Away("it did not answer in time".into()));
    }

    #[test]
    fn an_answer_can_come_in_pieces_and_end_too_early() {
        let pieces = ["HTTP/1.1 200 OK\r\nconte", "nt-length: 2\r\n\r\n[", "]"];
        let (server, _) = answers_slowly(pieces.map(|piece| piece.into()).into());
        assert_eq!(get(&server, "/api/link", SOON), Ok((200, json!([]))));
        let (server, _) = answers_with(b"HTTP/1.1 200 OK\r\ncontent-length: 9\r\n\r\n{".into());
        let problem = get(&server, "/api/link", SOON).unwrap_err();
        assert_eq!(problem, Problem::Away("the connection ended".into()));
    }

    #[test]
    fn a_closed_port_is_said_in_plain_words() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let server = Linked {
            name: "nas".into(),
            address: listener.local_addr().unwrap().to_string(),
            key: format!("mlv_{}{}", "a".repeat(64), "b".repeat(32)),
        };
        drop(listener);
        let words = "no dashboard is open at this address".to_string();
        assert_eq!(about(&server), Err(Problem::Away(words)));
    }

    #[test]
    fn a_refusal_says_what_to_do() {
        let body = r#"{"error":"This key does not work.","hint":"Make a new one."}"#;
        let (server, _) = answers_with(answer("401 Unauthorized", body));
        assert_eq!(
            about(&server),
            Err(Problem::Refused(
                "This key does not work. Make a new one.".into()
            ))
        );
        // One from before servers could be linked
        let (server, _) = answers_with(answer("404 Not Found", "{}"));
        let problem = Events::open(&server, 0).err().unwrap();
        assert!(problem.to_string().contains("older dashboard"), "{problem}");
    }

    /// A message as a server sends it.
    fn frame(first: u8, inside: &[u8]) -> Vec<u8> {
        let mut frame = vec![first];
        match inside.len() {
            short @ ..126 => frame.push(short as u8),
            long @ ..65536 => {
                frame.push(126);
                frame.extend((long as u16).to_be_bytes());
            }
            longest => {
                frame.push(127);
                frame.extend((longest as u64).to_be_bytes());
            }
        }
        frame.extend(inside);
        frame
    }

    fn events(frames: &[Vec<u8>]) -> (Events, thread::JoinHandle<Vec<u8>>) {
        let mut bytes = b"HTTP/1.1 101 Switching Protocols\r\n\r\n".to_vec();
        bytes.extend(frames.concat());
        let (server, reads) = answers_with(bytes);
        (Events::open(&server, 77).unwrap(), reads)
    }

    #[test]
    fn events_of_every_length_arrive() {
        let long = |length: usize| json!("x".repeat(length));
        let whole = |value: &Value| frame(0x81, value.to_string().as_bytes());
        let (mut events, reads) = events(&[
            whole(&json!({ "a": 1 })),
            whole(&long(200)),
            whole(&long(70_000)),
            // One in three parts, with a ping between them
            frame(0x01, b"[1,"),
            frame(0x89, b"still there?"),
            frame(0x00, b"2,"),
            frame(0x80, b"3]"),
            frame(0x88, b""),
        ]);
        assert_eq!(events.read(), Ok(json!({ "a": 1 })));
        assert_eq!(events.read(), Ok(long(200)));
        assert_eq!(events.read(), Ok(long(70_000)));
        assert_eq!(events.read(), Ok(json!([1, 2, 3])));
        let end = events.read().unwrap_err();
        assert!(end.to_string().contains("ended"), "{end}");
        drop(events);

        let heard = reads.join().unwrap();
        let head = heard.windows(4).position(|end| end == b"\r\n\r\n").unwrap() + 4;
        let (head, pong) = heard.split_at(head);
        let head = String::from_utf8_lossy(head);
        assert!(head.starts_with("GET /api/link/events?since=77 "), "{head}");
        assert_eq!(pong[..2], [0x8a, 0x80 | 12]);
        let (mask, inside) = pong[2..18].split_at(4);
        let inside: Vec<u8> = inside
            .iter()
            .zip(mask.iter().cycle())
            .map(|(a, b)| a ^ b)
            .collect();
        assert_eq!(inside, b"still there?");
    }

    #[test]
    fn events_that_are_wrong_end_the_link() {
        let mut huge = vec![0x81, 127];
        huge.extend((defaults::MAX_LINK_EVENT as u64 + 1).to_be_bytes());
        let endless = [vec![0x80, 127], vec![0xff; 8]].concat();
        for (bytes, words) in [
            (huge, "too much"),
            ([frame(0x01, b"["), endless].concat(), "too much"),
            (vec![0x81, 0x80 | 2, 0, 0, 0, 0, 1, 1], "the way a server"),
            (frame(0x81, b"not json"), "makes no sense"),
        ] {
            let (mut events, _) = events(&[bytes]);
            let problem = events.read().unwrap_err();
            assert!(problem.to_string().contains(words), "{problem}");
        }
    }
}

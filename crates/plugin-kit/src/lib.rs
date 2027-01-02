//! What the program of a plugin needs to answer the dashboard. See docs/PLUGINS.md.
//!
//! Each request is one connection: one line of JSON in, one line out. A request for events
//! keeps its connection open and gets one line for each event.

pub mod base64;
mod events;
pub mod link;

use std::{
    io::{self, BufRead, BufReader, Read, Write},
    os::{
        fd::AsFd,
        unix::net::{UnixListener, UnixStream},
    },
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub use events::{Event, Events};
pub use link::{Following, Link, Server};

/// Longest request, in bytes.
pub const LONGEST_REQUEST: u64 = 1024 * 1024;
const MOST_CONNECTIONS: usize = 64;
const TIMEOUT: Duration = Duration::from_secs(10);
/// An empty line this often shows whether the other side is still there.
const STILL_HERE: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Person,
    Agent,
    /// The same plugin on the server in `via`, by itself. Its name is the id of the plugin.
    Plugin,
}

/// Who pressed the button or sent the command.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct By {
    pub kind: Kind,
    pub name: String,
}

/// The other server that a request came from.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Via {
    pub server: String,
    /// A person of this server lets the other one allow what agents ask here.
    #[serde(default)]
    pub allow: bool,
}

/// Who is asking. The dashboard fills this in, never the page.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Caller {
    /// The Linux user who is signed in.
    pub user: String,
    pub by: By,
    /// None for a request that was made on this server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<Via>,
}

impl Caller {
    pub fn person(user: &str) -> Self {
        let by = By {
            kind: Kind::Person,
            name: user.to_string(),
        };
        Self {
            user: user.to_string(),
            by,
            via: None,
        }
    }

    pub fn is_person(&self) -> bool {
        self.by.kind == Kind::Person
    }

    /// Whether this plugin asks itself, from another server.
    pub fn is_program(&self) -> bool {
        self.by.kind == Kind::Plugin
    }
}

/// One line from the dashboard.
#[derive(Debug, Deserialize, Serialize)]
pub struct Message {
    #[serde(flatten)]
    pub caller: Caller,
    #[serde(default)]
    pub request: Value,
    /// Instead of a request: from now on this connection is for the `Link` of the program. A
    /// page cannot send this, because all of its words are in `request`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<Vec<Server>>,
}

/// Why something was not done, and what to try next.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Refusal {
    pub error: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// One word for programs, such as `server_offline`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

impl Refusal {
    pub fn new(error: impl Into<String>) -> Self {
        Self {
            error: error.into(),
            ..Self::default()
        }
    }

    pub fn field(mut self, field: &str) -> Self {
        self.field = Some(field.to_string());
        self
    }

    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn code(mut self, code: &str) -> Self {
        self.code = Some(code.to_string());
        self
    }
}

pub type Answer = Result<Value, Refusal>;

/// The part that each plugin writes itself.
pub trait Program: Send + Sync + 'static {
    /// Answers one request with a JSON object. Several can run at the same time.
    fn answer(&self, caller: &Caller, request: Value) -> Answer;

    /// Where this program announces what happened, if it does.
    fn events(&self) -> Option<&Events> {
        None
    }

    /// Whether the one who listens gets this event. Without a word about it, they all do.
    fn hears(&self, _caller: &Caller, _event: &Event) -> bool {
        true
    }

    /// Whether people may use this program from the dashboard of another server. A program that
    /// says so decides in `answer` what they may do, see `Via`.
    fn is_open_to_other_servers(&self) -> bool {
        false
    }

    /// Whether this program answers itself on another server, see `Caller::is_program`. It never
    /// speaks for the person, so nothing may count as allowed because of it.
    fn is_open_to_programs(&self) -> bool {
        false
    }

    /// Where the dashboard says how to reach this plugin on linked servers, if it uses that.
    fn link(&self) -> Option<&Link> {
        None
    }
}

/// Refuses who comes from another server, unless the program is made for that. An agent of
/// another server never gets in.
fn let_in(caller: &Caller, program: &impl Program) -> Result<(), Refusal> {
    let is_itself = caller.is_program() && program.is_open_to_programs();
    if caller.via.is_none() || is_itself {
        Ok(())
    } else if !program.is_open_to_other_servers() {
        Err(
            Refusal::new("This plugin cannot be used from another server.")
                .hint("Open the dashboard of that server."),
        )
    } else if !caller.is_person() {
        Err(Refusal::new(
            "Only a person can use this from another server.",
        ))
    } else {
        Ok(())
    }
}

/// Runs a program that systemd started, with the listening socket as its input.
pub fn run(program: Arc<impl Program>) -> Result<(), String> {
    let socket = io::stdin()
        .as_fd()
        .try_clone_to_owned()
        .map_err(|e| e.to_string())?;
    serve(&UnixListener::from(socket), program).map_err(|e| e.to_string())
}

/// Answers requests until the listener fails.
pub fn serve(listener: &UnixListener, program: Arc<impl Program>) -> io::Result<()> {
    let open = Arc::new(AtomicUsize::new(0));
    loop {
        let (stream, _) = listener.accept()?;
        if open.load(Ordering::SeqCst) >= MOST_CONNECTIONS {
            continue;
        }
        open.fetch_add(1, Ordering::SeqCst);
        let (program, open) = (program.clone(), open.clone());
        thread::spawn(move || {
            // An error means that the dashboard went away.
            let _ = talk(&stream, &*program);
            open.fetch_sub(1, Ordering::SeqCst);
        });
    }
}

fn talk(stream: &UnixStream, program: &impl Program) -> io::Result<()> {
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let mut line = String::new();
    // The news of a link may come right behind the first line, so the same reader goes on
    let mut reader = BufReader::new(stream);
    (&mut reader).take(LONGEST_REQUEST).read_line(&mut line)?;
    let message = serde_json::from_str::<Message>(&line)
        .map_err(|_| Refusal::new("The request could not be read."))
        .and_then(|message| let_in(&message.caller, program).map(|()| message));
    if let Ok(message) = &message
        && let Some(servers) = &message.link
    {
        return match program.link().filter(|_| message.caller.via.is_none()) {
            Some(link) => link.attend(reader, servers.clone()),
            None => Ok(()),
        };
    }
    if let Ok(message) = &message
        && let Some(since) = message.request.pointer("/events/since")
    {
        // Without an event, closing says: nothing now, try again. A page takes every line for one
        let Some(events) = program.events() else {
            return Ok(());
        };
        let hears = |event: &Event| program.hears(&message.caller, event);
        return stream_events(stream, events, since.as_u64().unwrap_or(0), hears);
    }
    let answer = message.and_then(|message| {
        // A crash becomes an error, so the next request still works.
        catch_unwind(AssertUnwindSafe(|| {
            program.answer(&message.caller, message.request)
        }))
        .unwrap_or_else(|_| {
            Err(Refusal::new("This request crashed.").hint("Look at the plugin's journal."))
        })
    });
    write_line(stream, &to_json(answer))
}

/// The answer as the dashboard and the page get it, with `ok`.
pub fn to_json(answer: Answer) -> Value {
    let (ok, mut value) = match answer {
        Ok(value @ Value::Object(_)) => (true, value),
        Ok(value) => (true, json!({ "answer": value })),
        Err(refusal) => (false, json!(refusal)),
    };
    value["ok"] = ok.into();
    value
}

fn write_line(mut stream: &UnixStream, value: &impl Serialize) -> io::Result<()> {
    stream.write_all(&link::to_line(value)?)
}

fn stream_events(
    mut stream: &UnixStream,
    events: &Events,
    since: u64,
    hears: impl Fn(&Event) -> bool,
) -> io::Result<()> {
    let mut last = since;
    loop {
        let new = events.wait(last, STILL_HERE);
        if new.is_empty() {
            stream.write_all(b"\n")?;
        }
        for event in new {
            last = event.seq;
            match hears(&event) {
                true => write_line(stream, &event)?,
                // It only shows that this program is still there
                false => stream.write_all(b"\n")?,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Echo(Events, bool);

    impl Program for Echo {
        fn answer(&self, caller: &Caller, request: Value) -> Answer {
            match request["do"].as_str() {
                Some("crash") => panic!("on purpose"),
                Some("refuse") => Err(Refusal::new("No.").field("do").hint("Ask again.")),
                Some("list") => Ok(json!([1, 2])),
                _ => Ok(json!({ "user": caller.user, "person": caller.is_person() })),
            }
        }

        fn events(&self) -> Option<&Events> {
            Some(&self.0)
        }

        fn hears(&self, caller: &Caller, event: &Event) -> bool {
            caller.via.is_none() || event.kind != "private"
        }

        fn is_open_to_other_servers(&self) -> bool {
            self.1
        }
    }

    fn start(name: &str) -> (std::path::PathBuf, Arc<Echo>) {
        start_for(name, false)
    }

    fn start_for(name: &str, others: bool) -> (std::path::PathBuf, Arc<Echo>) {
        let name = format!("plugin-kit-{name}-{}.sock", std::process::id());
        let path = std::env::temp_dir().join(name);
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        let program = Arc::new(Echo(Events::default(), others));
        let mine = program.clone();
        thread::spawn(move || serve(&listener, mine));
        (path, program)
    }

    fn send(path: &std::path::Path, line: &str) -> BufReader<UnixStream> {
        let mut stream = UnixStream::connect(path).unwrap();
        writeln!(stream, "{line}").unwrap();
        BufReader::new(stream)
    }

    fn ask(path: &std::path::Path, line: &str) -> Value {
        let mut answer = String::new();
        send(path, line).read_to_string(&mut answer).unwrap();
        serde_json::from_str(&answer).unwrap()
    }

    fn from_alex(request: Value) -> String {
        json!({ "user": "alex", "by": { "kind": "person", "name": "alex" }, "request": request })
            .to_string()
    }

    #[test]
    fn requests_are_answered_and_a_crash_stays_in_its_own_request() {
        let (path, _) = start("answers");
        let answer = ask(&path, &from_alex(json!({ "do": "say" })));
        assert_eq!(
            answer,
            json!({ "ok": true, "user": "alex", "person": true })
        );
        let agent = r#"{"user":"alex","by":{"kind":"agent","name":"x"},"request":{}}"#;
        assert_eq!(ask(&path, agent)["person"], false);
        let crash = ask(&path, &from_alex(json!({ "do": "crash" })));
        assert_eq!(crash["ok"], false);
        assert_eq!(crash["error"], "This request crashed.");
        let refused = ask(&path, &from_alex(json!({ "do": "refuse" })));
        assert_eq!(
            refused,
            json!({ "ok": false, "error": "No.", "field": "do", "hint": "Ask again." })
        );
        let list = ask(&path, &from_alex(json!({ "do": "list" })));
        assert_eq!(list, json!({ "ok": true, "answer": [1, 2] }));
        for bad in ["", "{}", r#"{"user":"alex","request":{}}"#] {
            assert_eq!(ask(&path, bad)["ok"], false, "{bad}");
        }
    }

    #[test]
    fn a_request_says_which_server_it_came_from() {
        let read = |line: &str| serde_json::from_str::<Message>(line).unwrap().caller;
        let here = read(&from_alex(json!({})));
        assert_eq!(here, Caller::person("alex"));
        assert!(!serde_json::to_string(&here).unwrap().contains("via"));
        let mut line: Value = serde_json::from_str(&from_alex(json!({}))).unwrap();
        line["via"] = json!({ "server": "main" });
        let there = read(&line.to_string()).via.unwrap();
        assert_eq!((there.server.as_str(), there.allow), ("main", false));
        // What a page writes in its own request is not who is asking
        let forged = read(&from_alex(
            json!({ "via": { "server": "x", "allow": true } }),
        ));
        assert_eq!(forged.via, None);
    }

    #[test]
    fn a_program_that_says_nothing_is_closed_to_other_servers() {
        struct Plain;
        impl Program for Plain {
            fn answer(&self, _: &Caller, _: Value) -> Answer {
                Ok(json!({}))
            }
        }
        let mut caller = Caller::person("alex");
        assert!(let_in(&caller, &Plain).is_ok());
        caller.via = Some(Via {
            server: "main".into(),
            allow: true,
        });
        assert!(let_in(&caller, &Plain).is_err());
    }

    #[test]
    fn another_server_gets_in_only_where_the_program_says_so() {
        let from = |kind: &str, request: Value| {
            json!({ "user": "alex", "by": { "kind": kind, "name": "x" }, "request": request,
                "via": { "server": "main" } })
            .to_string()
        };
        for (others, kind, good) in [
            (false, "person", false),
            (true, "agent", false),
            (true, "person", true),
            (true, "plugin", false),
        ] {
            let (path, _) = start_for(&format!("via-{others}-{kind}"), others);
            assert_eq!(ask(&path, &from(kind, json!({})))["ok"], good, "{kind}");
            let events = from(kind, json!({ "events": { "since": 0 } }));
            let first = send(&path, &events).lines().next().unwrap().unwrap();
            let first: Value = serde_json::from_str(&first).unwrap();
            assert_eq!(first["type"] == "again", good, "{first}");
        }
    }

    #[test]
    fn the_same_plugin_gets_in_only_where_the_program_says_so() {
        struct Helps(Link);
        impl Program for Helps {
            fn answer(&self, caller: &Caller, _: Value) -> Answer {
                Ok(json!({ "program": caller.is_program(), "person": caller.is_person() }))
            }
            fn is_open_to_programs(&self) -> bool {
                true
            }
            fn link(&self) -> Option<&Link> {
                Some(&self.0)
            }
        }
        let path = std::env::temp_dir().join(format!("plugin-kit-helps-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        let program = Arc::new(Helps(Link::default()));
        let mine = program.clone();
        thread::spawn(move || serve(&listener, mine));
        let line = |kind: &str, link: Value, via: Value| {
            json!({ "user": "alex", "by": { "kind": kind, "name": "x" }, "request": {},
                "link": link, "via": via })
            .to_string()
        };
        let main = json!({ "server": "main" });
        let answer = ask(&path, &line("plugin", Value::Null, main.clone()));
        assert_eq!(
            answer,
            json!({ "ok": true, "program": true, "person": false })
        );
        assert_eq!(
            ask(&path, &line("person", Value::Null, main.clone()))["ok"],
            false
        );

        // Only the dashboard of this server tells it about others
        let nas = json!([{ "name": "nas", "up": true }]);
        let mut said = String::new();
        send(&path, &line("plugin", nas.clone(), main))
            .read_to_string(&mut said)
            .unwrap();
        assert!(said.is_empty() && program.0.servers().is_empty());
        let _open = send(&path, &line("person", nas, Value::Null));
        for _ in 0..1000 {
            if !program.0.servers().is_empty() {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(program.0.servers()[0].name, "nas");
    }

    #[test]
    fn events_arrive_while_the_connection_is_open() {
        let (path, program) = start("events");
        let mut lines = send(&path, &from_alex(json!({ "events": { "since": 0 } }))).lines();
        let mut next = || serde_json::from_str::<Value>(&lines.next().unwrap().unwrap()).unwrap();
        // Whoever starts from nothing is told to load everything
        assert_eq!(next()["type"], "again");
        program.0.push("agent", json!({ "id": "a" }));
        let event = next();
        assert_eq!(event["type"], "agent");
        assert_eq!(event["data"]["id"], "a");
    }

    #[test]
    fn who_listens_gets_only_what_is_meant_for_them() {
        let (path, program) = start_for("hears", true);
        let mut there: Value =
            serde_json::from_str(&from_alex(json!({ "events": { "since": 0 } }))).unwrap();
        let here = there.to_string();
        there["via"] = json!({ "server": "main" });
        let listen = |line: &str| {
            let mut lines = send(&path, line).lines().map(Result::unwrap);
            assert!(lines.next().unwrap().contains("again"));
            lines
        };
        let (mut here, mut there) = (listen(&here), listen(&there.to_string()));
        for kind in ["private", "agent"] {
            program.0.push(kind, Value::Null);
        }
        assert!(here.next().unwrap().contains("private"));
        assert!(here.next().unwrap().contains("agent"));
        assert_eq!(there.next().unwrap(), "");
        assert!(there.next().unwrap().contains("agent"));
        // A program that says nothing about it tells everyone
        let event = Event {
            seq: 1,
            kind: "private".into(),
            data: Value::Null,
        };
        assert!(Linked::default().hears(&Caller::person("alex"), &event));
    }

    #[test]
    fn a_program_without_events_says_nothing_to_who_listens() {
        let (mut here, there) = UnixStream::pair().unwrap();
        writeln!(here, "{}", from_alex(json!({ "events": { "since": 0 } }))).unwrap();
        talk(&there, &Linked::default()).unwrap();
        drop(there);
        let mut said = String::new();
        here.read_to_string(&mut said).unwrap();
        assert_eq!(said, "");
    }

    #[derive(Default)]
    struct Linked(Link);

    impl Program for Linked {
        fn answer(&self, _: &Caller, _: Value) -> Answer {
            Ok(json!({}))
        }
        fn link(&self) -> Option<&Link> {
            Some(&self.0)
        }
    }

    #[test]
    fn news_right_behind_the_first_line_of_a_link_is_heard() {
        let (mut here, there) = UnixStream::pair().unwrap();
        let program = Arc::new(Linked::default());
        let mine = program.clone();
        thread::spawn(move || talk(&there, &*mine));
        let server = |up: bool| json!({ "name": "nas", "up": up });
        let first = json!({ "user": "alex", "by": { "kind": "plugin", "name": "x" },
            "request": {}, "link": [server(false)] });
        let news = json!({ "servers": [server(true)] });
        // Both at once, so that they are read at once
        let lines = format!("{first}\n{news}\n");
        here.write_all(lines.as_bytes()).unwrap();
        for _ in 0..1000 {
            if program.0.servers().first().is_some_and(|nas| nas.up) {
                return;
            }
            thread::sleep(Duration::from_millis(2));
        }
        panic!("the news was lost: {:?}", program.0.servers());
    }
}

//! How a program asks itself on a linked server. The dashboard opens one connection for this and
//! passes on what the program sends, so the program never sees a key or an address.

use std::{
    collections::HashMap,
    io::{self, BufRead, BufReader, Read, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    sync::{
        Arc, Mutex, MutexGuard,
        mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, channel, sync_channel},
    },
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Answer, Event, LONGEST_REQUEST, Refusal};

/// The dashboard says at least this often that it is still there.
pub const SILENCE: Duration = Duration::from_secs(30);
/// Longer than the dashboard waits, so its own words arrive.
const ANSWER_TIME: Duration = Duration::from_secs(40);
/// Longest line from the dashboard: an answer and what is around it.
const LONGEST_LINE: u64 = 9 * 1024 * 1024;
/// Events that wait for a program that takes them slowly.
const WAITING: usize = 4000;

/// A linked server.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Server {
    pub name: String,
    /// Whether it answers now.
    pub up: bool,
    /// Whether the person may allow changes there from here, one at a time.
    #[serde(default)]
    pub allow: bool,
}

/// What a program wants from the dashboard. `id` is a number that it never used before.
#[derive(Debug, Deserialize, PartialEq, Serialize)]
pub struct Wish {
    pub id: u64,
    #[serde(flatten)]
    pub what: What,
}

#[derive(Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    Ask {
        server: String,
        request: Value,
    },
    Events {
        server: String,
        since: u64,
    },
    /// No more of these events.
    End,
}

/// What the dashboard says to a program over the same connection.
#[derive(Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum News {
    Servers(Vec<Server>),
    /// With `ok`, as a page gets it.
    Answer {
        id: u64,
        answer: Value,
    },
    Event {
        id: u64,
        event: Value,
    },
    /// These events ended. `why` is a refusal.
    Ended {
        id: u64,
        why: Value,
    },
}

/// Who waits for something with this number.
enum Waits {
    Answer(Sender<Value>),
    Events(SyncSender<Result<Event, Refusal>>),
}

#[derive(Default)]
struct State {
    line: Option<Arc<UnixStream>>,
    servers: Vec<Server>,
    last: u64,
    waits: HashMap<u64, Waits>,
}

/// The linked servers of this person, for a plugin with the permission `link`. Without it, and
/// while no dashboard is connected, the list is empty and every request is refused.
#[derive(Default)]
pub struct Link {
    state: Mutex<State>,
    /// Two lines must not mix.
    writes: Mutex<()>,
}

fn offline(server: &str) -> Refusal {
    Refusal::new(format!("{server} does not answer.")).code("server_offline")
}

fn refusal(why: &Value) -> Refusal {
    let part = |name: &str| why[name].as_str().map(str::to_string);
    Refusal {
        error: part("error").unwrap_or_else(|| "It was refused.".into()),
        field: part("field"),
        hint: part("hint"),
        code: part("code"),
    }
}

impl Link {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|broken| broken.into_inner())
    }

    /// Whether a dashboard is connected. Without one nobody knows which servers are linked.
    pub fn is_connected(&self) -> bool {
        self.state().line.is_some()
    }

    /// The linked servers where this person may use this plugin.
    pub fn servers(&self) -> Vec<Server> {
        self.state().servers.clone()
    }

    /// Asks this plugin on a linked server, and waits for its answer. With the code
    /// `server_offline` or `no_answer` it may still have been done there.
    pub fn ask(&self, server: &str, request: Value) -> Answer {
        let (send, answer) = channel();
        let what = What::Ask {
            server: server.into(),
            request,
        };
        let id = self.wish(server, what, Waits::Answer(send))?;
        let answer = answer.recv_timeout(ANSWER_TIME);
        self.state().waits.remove(&id);
        match answer {
            Ok(answer) if answer["ok"] == true => Ok(answer),
            Ok(answer) => Err(refusal(&answer)),
            Err(RecvTimeoutError::Disconnected) => Err(offline(server)),
            Err(RecvTimeoutError::Timeout) => {
                Err(Refusal::new(format!("{server} took too long.")).code("no_answer"))
            }
        }
    }

    /// The events of this plugin on a linked server after `since`. The first is `again` if that
    /// is too old.
    pub fn events(&self, server: &str, since: u64) -> Result<Following<'_>, Refusal> {
        let (send, events) = sync_channel(WAITING);
        let what = What::Events {
            server: server.into(),
            since,
        };
        let id = self.wish(server, what, Waits::Events(send))?;
        Ok(Following {
            link: self,
            server: server.into(),
            id,
            events,
        })
    }

    fn wish(&self, server: &str, what: What, waits: Waits) -> Result<u64, Refusal> {
        let mut state = self.state();
        let line = state.line.clone().ok_or_else(|| offline(server))?;
        state.last += 1;
        let id = state.last;
        let text = to_line(&Wish { id, what }).map_err(|e| Refusal::new(e.to_string()))?;
        if text.len() as u64 > LONGEST_REQUEST {
            return Err(Refusal::new("This is too much for one request."));
        }
        state.waits.insert(id, waits);
        drop(state);
        if self.write(&line, &text).is_err() {
            self.state().waits.remove(&id);
            // Part of it may have gone out, so nothing can follow it.
            let _ = line.shutdown(Shutdown::Both);
            return Err(offline(server));
        }
        Ok(id)
    }

    fn write(&self, mut line: &UnixStream, text: &[u8]) -> io::Result<()> {
        let _alone = self.writes.lock();
        line.write_all(text)
    }

    /// Tells the dashboard that nobody wants these events any more.
    fn end(&self, line: &UnixStream, id: u64) -> io::Result<()> {
        let what = What::End;
        self.write(line, &to_line(&Wish { id, what })?)
    }

    /// Listens to the dashboard until it goes away. A new connection takes the place of the old.
    pub(crate) fn attend(
        &self,
        reader: BufReader<&UnixStream>,
        servers: Vec<Server>,
    ) -> io::Result<()> {
        let stream = *reader.get_ref();
        stream.set_read_timeout(Some(SILENCE))?;
        let line = Arc::new(stream.try_clone()?);
        {
            let mut state = self.state();
            if let Some(old) = state.line.replace(line.clone()) {
                let _ = old.shutdown(Shutdown::Both);
            }
            state.waits.clear();
            state.servers = servers;
        }
        let ended = self.listen(reader, &line);
        let mut state = self.state();
        if is(&state, &line) {
            let last = state.last;
            *state = State {
                last,
                ..State::default()
            };
        }
        ended
    }

    fn listen(&self, mut reader: BufReader<&UnixStream>, line: &Arc<UnixStream>) -> io::Result<()> {
        loop {
            let mut text = String::new();
            (&mut reader).take(LONGEST_LINE).read_line(&mut text)?;
            if !text.ends_with('\n') {
                return Ok(());
            }
            // Something newer than this program knows is left out.
            let Ok(news) = serde_json::from_str::<News>(&text) else {
                continue;
            };
            let mut state = self.state();
            if !is(&state, line) {
                return Ok(());
            }
            let unwanted = take(&mut state, news);
            drop(state);
            if let Some(id) = unwanted {
                self.end(line, id)?;
            }
        }
    }
}

fn is(state: &State, line: &Arc<UnixStream>) -> bool {
    state
        .line
        .as_ref()
        .is_some_and(|now| Arc::ptr_eq(now, line))
}

/// Gives the number of events that the dashboard should no longer send.
fn take(state: &mut State, news: News) -> Option<u64> {
    match news {
        News::Servers(servers) => state.servers = servers,
        News::Answer { id, answer } => {
            if let Some(Waits::Answer(send)) = state.waits.remove(&id) {
                let _ = send.send(answer);
            }
        }
        News::Event { id, event } => {
            let Ok(event) = serde_json::from_value(event) else {
                return None;
            };
            let full = match state.waits.get(&id) {
                Some(Waits::Events(send)) => send.try_send(Ok(event)).is_err(),
                _ => false,
            };
            // Leaving one out would be worse than ending: whoever follows opens them again.
            if full {
                state.waits.remove(&id);
                return Some(id);
            }
        }
        News::Ended { id, why } => {
            if let Some(Waits::Events(send)) = state.waits.remove(&id) {
                let _ = send.try_send(Err(refusal(&why)));
            }
        }
    }
    None
}

pub(crate) fn to_line(value: &impl Serialize) -> io::Result<Vec<u8>> {
    let mut line = serde_json::to_vec(value)?;
    line.push(b'\n');
    Ok(line)
}

/// The events of a linked server, until they end or this is dropped.
pub struct Following<'a> {
    link: &'a Link,
    server: String,
    id: u64,
    events: Receiver<Result<Event, Refusal>>,
}

impl Following<'_> {
    /// The next event, or none within this time. A refusal means that they ended. Open them
    /// again with the number of the last one.
    pub fn next(&self, longest: Duration) -> Result<Option<Event>, Refusal> {
        match self.events.recv_timeout(longest) {
            Ok(event) => event.map(Some),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Err(offline(&self.server)),
        }
    }
}

impl Drop for Following<'_> {
    fn drop(&mut self) {
        let mut state = self.link.state();
        let open = state.waits.remove(&self.id).is_some();
        let line = state.line.clone().filter(|_| open);
        drop(state);
        if let Some(line) = line {
            let _ = self.link.end(&line, self.id);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{thread, time::Instant};

    use serde_json::json;

    use super::*;

    const SOON: Duration = Duration::from_secs(5);

    /// A link, and the dashboard's end of its connection.
    struct Desk {
        link: Arc<Link>,
        lines: BufReader<UnixStream>,
    }

    fn until(what: &str, test: impl Fn() -> bool) {
        let start = Instant::now();
        while !test() {
            assert!(start.elapsed() < SOON, "waited too long for {what}");
            thread::sleep(Duration::from_millis(2));
        }
    }

    fn nas(up: bool) -> Vec<Server> {
        let name = "nas".into();
        vec![Server {
            name,
            up,
            allow: false,
        }]
    }

    fn connect(link: &Arc<Link>, up: bool) -> BufReader<UnixStream> {
        let (here, there) = UnixStream::pair().unwrap();
        there.set_read_timeout(Some(SOON)).unwrap();
        let mine = link.clone();
        thread::spawn(move || mine.attend(BufReader::new(&here), nas(up)));
        until("the connection", || link.servers() == nas(up));
        BufReader::new(there)
    }

    impl Desk {
        fn new() -> Self {
            let link = Arc::<Link>::default();
            let lines = connect(&link, true);
            Self { link, lines }
        }

        fn hears(&mut self) -> Wish {
            let mut line = String::new();
            self.lines.read_line(&mut line).unwrap();
            serde_json::from_str(&line).unwrap()
        }

        fn says(&self, news: &News) {
            self.lines
                .get_ref()
                .write_all(&to_line(news).unwrap())
                .unwrap();
        }

        fn asks(&self, request: Value) -> thread::JoinHandle<Answer> {
            let link = self.link.clone();
            thread::spawn(move || link.ask("nas", request))
        }
    }

    #[test]
    fn without_a_dashboard_everything_is_refused_at_once() {
        let link = Link::default();
        assert!(link.servers().is_empty() && !link.is_connected());
        let code = |refusal: Refusal| refusal.code.unwrap();
        assert_eq!(
            code(link.ask("nas", json!({})).unwrap_err()),
            "server_offline"
        );
        assert_eq!(code(link.events("nas", 0).err().unwrap()), "server_offline");
    }

    #[test]
    fn each_answer_reaches_who_asked() {
        let mut desk = Desk::new();
        let (a, b) = (desk.asks(json!("a")), desk.asks(json!("b")));
        let mut wishes = [desk.hears(), desk.hears()];
        wishes.sort_by_key(|wish| format!("{:?}", wish.what));
        // The second first
        for (wish, answer) in wishes
            .iter()
            .zip([
                json!({ "ok": true, "is": "a" }),
                json!({ "ok": false, "error": "No.", "code": "no_answer", "hint": "Ask." }),
            ])
            .rev()
        {
            let id = wish.id;
            desk.says(&News::Answer { id, answer });
        }
        assert_eq!(a.join().unwrap().unwrap()["is"], "a");
        let no = Refusal::new("No.").hint("Ask.").code("no_answer");
        assert_eq!(b.join().unwrap().unwrap_err(), no);
        assert!(desk.link.state().waits.is_empty());
    }

    #[test]
    fn events_come_until_nobody_wants_them() {
        let mut desk = Desk::new();
        let link = desk.link.clone();
        let events = link.events("nas", 7).unwrap();
        let Wish { id, what } = desk.hears();
        let server = "nas".to_string();
        assert_eq!(what, What::Events { server, since: 7 });
        assert_eq!(events.next(Duration::from_millis(5)), Ok(None));
        let event = json!({ "seq": 8, "type": "agent", "data": 1 });
        desk.says(&News::Event { id, event });
        assert_eq!(events.next(SOON).unwrap().unwrap().seq, 8);
        let why = json!({ "error": "nas does not answer.", "code": "server_offline" });
        desk.says(&News::Ended { id, why });
        assert_eq!(events.next(SOON), Err(offline("nas")));
        drop(events);
        drop(link.events("nas", 8).unwrap());
        desk.hears();
        // Only the ones that had not ended
        let wish = desk.hears();
        assert_eq!((wish.id, wish.what), (id + 1, What::End));
    }

    #[test]
    fn events_that_nobody_takes_end() {
        let mut desk = Desk::new();
        let link = desk.link.clone();
        let events = link.events("nas", 0).unwrap();
        for seq in 0..=WAITING {
            let event = json!({ "seq": seq, "type": "a", "data": 1 });
            let id = events.id;
            desk.says(&News::Event { id, event });
        }
        until("the end", || desk.link.state().waits.is_empty());
        for seq in 0..WAITING {
            assert_eq!(events.next(SOON).unwrap().unwrap().seq, seq as u64);
        }
        assert!(events.next(SOON).is_err());
        drop(events);
        // The dashboard hears it once, and stops sending them
        desk.hears();
        assert_eq!((desk.hears().id, desk.link.state().last), (1, 1));
        drop(desk.link.events("nas", 0).unwrap());
        assert_eq!(desk.hears().id, 2);
    }

    #[test]
    fn a_dashboard_that_goes_ends_what_was_asked() {
        let mut desk = Desk::new();
        let asked = desk.asks(json!({}));
        desk.hears();
        let link = desk.link.clone();
        drop(desk);
        let refusal = asked.join().unwrap().unwrap_err();
        assert_eq!(refusal, offline("nas"));
        until("the empty list", || link.servers().is_empty());
        assert!(!link.is_connected());
        // The next connection works like the first
        let lines = connect(&link, true);
        let mut desk = Desk { link, lines };
        let asked = desk.asks(json!({}));
        assert!(desk.link.is_connected());
        let id = desk.hears().id;
        assert_eq!(id, 2, "a number is never used again");
        let answer = json!({ "ok": true });
        desk.says(&News::Answer { id, answer });
        assert!(asked.join().unwrap().is_ok());
    }

    #[test]
    fn a_new_connection_takes_the_place_of_the_old() {
        let mut desk = Desk::new();
        let asked = desk.asks(json!({}));
        desk.hears();
        let lines = connect(&desk.link, false);
        assert!(asked.join().unwrap().is_err());
        let mut old = std::mem::replace(&mut desk.lines, lines);
        assert_eq!(old.read_line(&mut String::new()).unwrap(), 0);
        // The end of the old one takes nothing from the new one
        thread::sleep(Duration::from_millis(20));
        assert_eq!(desk.link.servers(), nas(false));
        desk.says(&News::Servers(nas(true)));
        until("the news", || desk.link.servers() == nas(true));
    }

    #[test]
    fn too_much_is_not_sent() {
        let desk = Desk::new();
        let long = "a".repeat(LONGEST_REQUEST as usize);
        let refusal = desk.link.ask("nas", json!(long)).unwrap_err();
        assert!(refusal.error.contains("too much"));
        assert!(desk.link.state().waits.is_empty());
    }
}

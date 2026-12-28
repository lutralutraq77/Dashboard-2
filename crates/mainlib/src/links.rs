//! What is known of the linked servers. Each has a thread that follows its events and keeps the
//! newest readings here, so every page gets them from this program. A server that is silent, slow
//! or gone holds up nothing else.

use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{
        Arc, Mutex, OnceLock, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use serde_json::{Map, Value, json};
use tokio::sync::watch;

use crate::{
    config::{Stamp, stamp},
    defaults,
    hub::{Line, Values},
    link::{Events, Problem},
    now,
    servers::{self, Linked, Shared},
    sources::METRICS,
};

/// How a linked server is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum State {
    /// Nothing was heard yet, and nothing went wrong yet.
    #[default]
    Starting,
    Up,
    Down,
}

impl State {
    pub fn word(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Up => "up",
            Self::Down => "down",
        }
    }
}

/// What the other server said.
#[derive(Default)]
pub struct Copy {
    pub state: State,
    /// When it last said something, by the clock of this server.
    pub heard: u64,
    pub problem: Option<Problem>,
    /// Its name for itself, its system, and whose view this is.
    pub about: Value,
    pub sources: Map<String, Value>,
    /// Grows with every change of the sources.
    pub version: u64,
    lines: VecDeque<Line>,
}

impl Copy {
    /// Its readings after `since`, oldest first, by its own clock. The second value is true if a
    /// page must forget what it has, because that clock was set back.
    pub fn catch_up(&self, since: u64) -> (Vec<Line>, bool) {
        let again = self.lines.back().is_some_and(|line| line.at < since);
        let since = if again { 0 } else { since };
        let after = self.lines.iter().filter(|line| line.at > since);
        (after.copied().collect(), again)
    }

    /// Its last reading.
    pub fn newest(&self) -> Option<Line> {
        self.lines.back().copied()
    }

    fn last(&self) -> u64 {
        self.newest().map_or(0, |line| line.at)
    }

    fn add(&mut self, line: Line) {
        if line.at <= self.last() {
            return;
        }
        if self.lines.len() >= defaults::READINGS_KEPT {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
    }

    /// Takes one event in. `first` is whether no list of sources came over this connection yet.
    fn take(&mut self, mut event: Value, first: &mut bool) {
        let mut data = event["data"].take();
        let seq = event["seq"].as_u64().unwrap_or(0);
        match (event["topic"].as_str(), event["type"].as_str()) {
            (Some("link"), Some("about")) => self.about = data,
            (Some("metrics"), Some("reading")) => {
                let values: Values = std::array::from_fn(|i| data["values"][METRICS[i]].as_f64());
                self.add(Line { at: seq, values });
            }
            (Some("metrics"), Some("readings")) => {
                if data["again"] == true {
                    self.lines.clear();
                }
                let times = data["at"].as_array().map_or(&[][..], Vec::as_slice);
                for (row, at) in times.iter().enumerate() {
                    let values: Values =
                        std::array::from_fn(|i| data["values"][METRICS[i]][row].as_f64());
                    let at = at.as_u64().unwrap_or(0);
                    self.add(Line { at, values });
                }
            }
            (Some("metrics"), Some("state")) => {
                if let Value::Object(sources) = data["sources"].take() {
                    // A source that it no longer has must not stay.
                    if std::mem::take(first) {
                        self.sources.clear();
                    }
                    self.sources.extend(sources);
                    self.version += 1;
                }
            }
            // Something newer than this program knows.
            _ => {}
        }
    }
}

/// One linked server.
pub struct Far {
    pub server: Linked,
    copy: RwLock<Copy>,
    /// It was taken out of the file.
    over: AtomicBool,
}

impl Far {
    pub fn look<T>(&self, at: impl FnOnce(&Copy) -> T) -> T {
        at(&self.copy.read().unwrap())
    }

    /// For the page. `heard` is only there when it is offline: otherwise it would change all the
    /// time.
    pub fn view(&self) -> Value {
        self.look(|copy| {
            let down = copy.state == State::Down;
            json!({
                "name": self.server.name,
                "address": self.server.address,
                "state": copy.state.word(),
                "heard": (down && copy.heard > 0).then_some(copy.heard),
                "problem": copy.problem.as_ref().filter(|_| down).map(Problem::to_string),
                "user": copy.about["user"],
                "system": copy.about["system"],
                "terminal": false,
            })
        })
    }

    /// Remembers what went wrong. It counts as offline once it was silent for a while: a restart
    /// of its dashboard takes only a moment. True if that is news.
    fn failed(&self, problem: Problem) -> bool {
        let mut copy = self.copy.write().unwrap();
        let silent = now().saturating_sub(copy.heard) >= defaults::LINK_SILENCE.as_millis() as u64;
        let was = copy.state;
        if silent || !matches!(problem, Problem::Away(_)) {
            copy.state = State::Down;
        }
        let new = copy.problem.as_ref() != Some(&problem);
        copy.problem = Some(problem);
        new || copy.state != was
    }

    /// Follows its events until something goes wrong.
    fn follow(&self, news: &watch::Sender<()>) -> Result<(), Problem> {
        let mut events = Events::open(&self.server, self.look(Copy::last))?;
        let mut first = true;
        while !self.over.load(Ordering::Relaxed) {
            let event = events.next()?;
            {
                let mut copy = self.copy.write().unwrap();
                copy.take(event, &mut first);
                copy.heard = now();
                // Its lists come right after the start. Before that there is nothing to show.
                if !first {
                    copy.state = State::Up;
                    copy.problem = None;
                }
            }
            news.send_replace(());
        }
        Ok(())
    }

    fn run(&self, news: &watch::Sender<()>) {
        let mut wait = Duration::from_secs(1);
        while !self.over.load(Ordering::Relaxed) {
            let heard = self.look(|copy| copy.heard);
            if let Err(problem) = self.follow(news) {
                let words = format!("{}: {problem}", self.server.name);
                if self.failed(problem) {
                    eprintln!("linked server {words}");
                    news.send_replace(());
                }
            }
            // Until it counts as offline it may be back at once, so it is asked often.
            let (now_heard, state) = self.look(|copy| (copy.heard, copy.state));
            if now_heard != heard || state != State::Down {
                wait = Duration::from_secs(1);
            }
            thread::sleep(wait);
            wait = (wait * 2).min(defaults::LINK_RETRY);
        }
    }
}

/// The last good list in one of the files.
struct Known<T> {
    list: Arc<Vec<T>>,
    problem: Option<String>,
    seen: Stamp,
}

impl<T> Default for Known<T> {
    fn default() -> Self {
        Self {
            list: Arc::default(),
            problem: None,
            seen: None,
        }
    }
}

impl<T> Known<T> {
    /// Reads the file again if it changed. A file with a mistake changes nothing. True if there is
    /// a new list.
    fn refresh(&mut self, file: &PathBuf, parse: fn(&str) -> Result<Vec<T>, String>) -> bool {
        let seen = stamp(file);
        if seen == self.seen {
            return false;
        }
        self.seen = seen;
        let list = match seen {
            None => Ok(Vec::new()),
            Some(_) => std::fs::read_to_string(file)
                .map_err(|error| error.to_string())
                .and_then(|text| parse(&text)),
        };
        match list {
            Ok(list) => {
                self.list = Arc::new(list);
                self.problem = None;
                true
            }
            Err(error) => {
                let problem = format!("{}: {error}", file.display());
                eprintln!("{problem}");
                self.problem = Some(problem);
                false
            }
        }
    }
}

/// Every linked server, and every server that may look here. It follows the two files.
#[derive(Default)]
pub struct Links {
    files: OnceLock<(PathBuf, PathBuf)>,
    linked: Mutex<Known<Linked>>,
    shared: Mutex<Known<Shared>>,
    far: RwLock<Vec<Arc<Far>>>,
    news: Arc<watch::Sender<()>>,
}

impl Links {
    /// Says where the two files are: the servers shown here, and the servers that may look here.
    pub fn follow(&self, linked: PathBuf, shared: PathBuf) {
        let _ = self.files.set((linked, shared));
        self.refresh();
    }

    pub fn refresh(&self) {
        let Some((linked, shared)) = self.files.get() else {
            return;
        };
        let mut known = self.shared.lock().unwrap();
        known.refresh(shared, servers::parse_shared);
        drop(known);
        let mut known = self.linked.lock().unwrap();
        if !known.refresh(linked, servers::parse_linked) {
            return;
        }
        let mut all = self.far.write().unwrap();
        let old = std::mem::take(&mut *all);
        for server in known.list.iter() {
            let same = old.iter().find(|far| far.server == *server);
            all.push(same.cloned().unwrap_or_else(|| self.start(server)));
        }
        for far in &old {
            if !all.iter().any(|one| Arc::ptr_eq(one, far)) {
                far.over.store(true, Ordering::Relaxed);
            }
        }
        drop(all);
        self.news.send_replace(());
    }

    fn start(&self, server: &Linked) -> Arc<Far> {
        let far = Arc::new(Far {
            server: server.clone(),
            copy: RwLock::default(),
            over: AtomicBool::new(false),
        });
        let (mine, news) = (far.clone(), self.news.clone());
        let started = thread::Builder::new()
            .name(format!("link {}", server.name))
            .stack_size(512 * 1024)
            .spawn(move || mine.run(&news));
        if let Err(error) = started {
            far.failed(Problem::Refused(format!("no thread for it: {error}")));
        }
        far
    }

    pub fn all(&self) -> Vec<Arc<Far>> {
        self.far.read().unwrap().clone()
    }

    pub fn find(&self, name: &str) -> Option<Arc<Far>> {
        let all = self.far.read().unwrap();
        all.iter().find(|far| far.server.name == name).cloned()
    }

    /// Told when anything about a linked server changed.
    pub fn news(&self) -> watch::Receiver<()> {
        self.news.subscribe()
    }

    /// The server that may look here with this key.
    pub fn guest(&self, secret: &str) -> Option<Shared> {
        let hash = crate::agents::hash(secret);
        let known = self.shared.lock().unwrap();
        known.list.iter().find(|one| one.hash == hash).cloned()
    }

    /// What is wrong with the files, if the last good lists are in use instead.
    pub fn problems(&self) -> Vec<String> {
        let linked = self.linked.lock().unwrap().problem.clone();
        let shared = self.shared.lock().unwrap().problem.clone();
        linked.into_iter().chain(shared).collect()
    }
}

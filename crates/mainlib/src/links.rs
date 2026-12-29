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
    time::{Duration, Instant},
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
    /// The same by a clock that nobody can set back.
    alive: Option<Instant>,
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
    /// As it is when this program has just started.
    #[cfg(test)]
    pub fn forget(&self) {
        let mut copy = self.copy.write().unwrap();
        (copy.state, copy.about) = (State::Starting, Value::Null);
    }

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
                "agents": copy.about["agents"],
                "terminal": false,
            })
        })
    }

    /// Remembers what went wrong. It counts as offline once it was silent for a while: a restart
    /// of its dashboard takes only a moment. True if that is news.
    fn failed(&self, problem: Problem) -> bool {
        let mut copy = self.copy.write().unwrap();
        let silent = copy
            .alive
            .is_none_or(|at| at.elapsed() >= defaults::LINK_SILENCE);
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
            let event = events.read()?;
            {
                let mut copy = self.copy.write().unwrap();
                copy.take(event, &mut first);
                copy.heard = now();
                copy.alive = Some(Instant::now());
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;

    fn far() -> Far {
        Far {
            server: Linked {
                name: "nas".into(),
                address: "100.64.0.7:8443".into(),
                key: String::new(),
            },
            copy: RwLock::default(),
            over: AtomicBool::new(false),
        }
    }

    fn reading(at: u64, cpu: f64) -> Value {
        json!({ "topic": "metrics", "type": "reading", "seq": at, "data": { "values": { "cpu": cpu } } })
    }

    fn state(sources: Value) -> Value {
        json!({ "topic": "metrics", "type": "state", "data": { "sources": sources } })
    }

    fn times(copy: &Copy, since: u64) -> Vec<u64> {
        copy.catch_up(since).0.iter().map(|line| line.at).collect()
    }

    #[test]
    fn keeps_readings_in_order_and_only_so_many() {
        let mut copy = Copy::default();
        let mut first = true;
        assert!(copy.newest().is_none());
        for at in [2_000, 4_000, 4_000, 3_000] {
            copy.take(reading(at, 5.0), &mut first);
        }
        assert_eq!(times(&copy, 0), [2_000, 4_000]);
        assert_eq!(times(&copy, 2_000), [4_000]);
        assert!(!copy.catch_up(4_000).1);
        let newest = copy.newest().unwrap();
        let cpu = METRICS.iter().position(|name| *name == "cpu").unwrap();
        assert_eq!((newest.at, newest.values[cpu]), (4_000, Some(5.0)));
        assert_eq!(newest.values.iter().flatten().count(), 1);

        // Many at once, after a while without a connection. Its clock was set back.
        let many = json!({ "topic": "metrics", "type": "readings", "data": {
            "again": true, "at": [1_000, 1_500], "values": { "cpu": [1.0, null] } } });
        copy.take(many, &mut first);
        assert_eq!(times(&copy, 0), [1_000, 1_500]);
        assert_eq!(copy.lines[0].values[cpu], Some(1.0));
        assert_eq!(copy.lines[1].values[cpu], None);
        // A page that has later ones starts again.
        let (all, again) = copy.catch_up(4_000);
        assert_eq!((all.len(), again), (2, true));

        for at in 0..defaults::READINGS_KEPT as u64 {
            copy.take(reading(10_000 + at, 1.0), &mut first);
        }
        assert_eq!(copy.lines.len(), defaults::READINGS_KEPT);
        assert_eq!(copy.lines[0].at, 10_000);
    }

    #[test]
    fn sources_that_are_gone_after_a_new_start_do_not_stay() {
        let mut copy = Copy::default();
        let mut first = true;
        copy.take(state(json!({ "ups": 1, "vms": 1 })), &mut first);
        copy.take(state(json!({ "vms": 2 })), &mut first);
        assert_eq!(json!(copy.sources), json!({ "ups": 1, "vms": 2 }));
        assert_eq!(copy.version, 2);
        copy.take(state(json!({ "vms": 3 })), &mut true);
        assert_eq!(json!(copy.sources), json!({ "vms": 3 }));
        let about = json!({ "topic": "link", "type": "about", "data": { "user": "alex" } });
        copy.take(about, &mut first);
        assert_eq!(copy.about["user"], "alex");
        copy.take(json!({ "topic": "newer", "type": "thing" }), &mut first);
        assert_eq!(copy.version, 3);
    }

    #[test]
    fn a_server_is_offline_after_a_silence_or_a_refusal() {
        let far = far();
        far.copy.write().unwrap().state = State::Up;
        far.copy.write().unwrap().alive = Some(Instant::now());
        // Its dashboard may only be starting again.
        assert!(far.failed(Problem::Away("gone".into())));
        assert_eq!(far.look(|copy| copy.state), State::Up);
        assert_eq!(far.view()["problem"], Value::Null);
        assert_eq!(far.view()["heard"], Value::Null);
        assert!(!far.failed(Problem::Away("gone".into())));

        // It was last heard at a time that is still to come, because the clock was set back.
        let long_ago = now() + 60_000;
        far.copy.write().unwrap().heard = long_ago;
        far.copy.write().unwrap().alive = Instant::now().checked_sub(defaults::LINK_SILENCE);
        assert!(far.failed(Problem::Away("gone".into())));
        let view = far.view();
        assert_eq!(
            (&view["name"], &view["state"]),
            (&json!("nas"), &json!("down"))
        );
        assert_eq!(view["heard"], long_ago);
        assert_eq!(view["problem"], "it cannot be reached: gone");
        assert!(!far.failed(Problem::Away("gone".into())));

        far.copy.write().unwrap().state = State::Up;
        far.copy.write().unwrap().alive = Some(Instant::now());
        assert!(far.failed(Problem::Refused("no".into())));
        assert_eq!(far.look(|copy| copy.state), State::Down);
    }

    #[test]
    fn follows_its_two_files() {
        let dir = temp_dir();
        let (linked, shared) = (dir.join("servers.yaml"), dir.join("shared.yaml"));
        let links = Links::default();
        links.refresh();
        links.follow(linked.clone(), shared.clone());
        assert!(links.all().is_empty() && links.problems().is_empty());

        let key = format!("mlv_{}{}", "a".repeat(64), "b".repeat(32));
        let entry = |name: &str, port: u16| {
            format!("  - {{name: {name}, address: '127.0.0.1:{port}', key: {key}}}\n")
        };
        let write = |entries: &str| {
            std::fs::write(&linked, format!("version: 1\nservers:\n{entries}")).unwrap();
        };
        let mut news = links.news();
        write(&(entry("nas", 1) + &entry("tower", 1)));
        links.refresh();
        assert!(news.has_changed().unwrap());
        let nas = links.find("nas").unwrap();
        let tower = links.find("tower").unwrap();
        assert!(links.find("box").is_none());

        // One that stays keeps its connection.
        write(&(entry("nas", 1) + &entry("tower", 2) + "  \n"));
        links.refresh();
        assert!(Arc::ptr_eq(&nas, &links.find("nas").unwrap()));
        assert!(!Arc::ptr_eq(&tower, &links.find("tower").unwrap()));
        assert!(tower.over.load(Ordering::Relaxed));
        assert!(!nas.over.load(Ordering::Relaxed));

        // Nobody answers at these addresses. Each says so once, whenever it finds out.
        let tower = links.find("tower").unwrap();
        while [&nas, &tower]
            .iter()
            .any(|far| far.look(|copy| copy.problem.is_none()))
        {
            thread::sleep(Duration::from_millis(5));
        }
        thread::sleep(Duration::from_millis(100));

        // A mistake changes nothing.
        std::fs::write(&linked, "version: 1\nservers: [{name: nas}]\n").unwrap();
        news.mark_unchanged();
        links.refresh();
        assert_eq!(links.all().len(), 2);
        assert!(!news.has_changed().unwrap());
        assert!(links.problems()[0].contains("servers.yaml"));
        std::fs::remove_file(&linked).unwrap();
        links.refresh();
        assert!(links.all().is_empty() && links.problems().is_empty());
        assert!(nas.over.load(Ordering::Relaxed));

        let hash = crate::agents::hash("secret");
        let text = format!("version: 1\nshared: [{{name: box, user: alex, hash: {hash}}}]\n");
        std::fs::write(&shared, text).unwrap();
        links.refresh();
        assert_eq!(links.guest("secret").unwrap().name, "box");
        assert!(links.guest("Secret").is_none() && links.guest(&hash).is_none());
    }
}

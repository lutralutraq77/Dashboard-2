//! Copying and moving. On one disk a move is only a new name. Everything else is copied out of sight,
//! gets its name when it is complete, and only then the original goes. A copy goes on without a page,
//! and after a restart of the server.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex},
    thread,
    time::{Duration, Instant},
};

use plugin_kit::{Answer, Refusal};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    change::done,
    crc::Crc,
    folder::{OTHER_DISK, words},
    keeper::{Keeper, Who, count, lock, new_id},
    paths::{from_text, name_of, shown, to_text},
    secrets,
    sides::{From, Here, Into, There, names_of, refuses},
    staging::{Placed, Same, put},
    store::Store,
    tree::{Entry, PIECE, Source, What},
    undo::{Step, before, made},
};

/// Larger copies wait for each other, so that they do not slow each other down.
const LARGE: u64 = 200 * 1000 * 1000;
/// The page waits this long for a copy before it shows it at the bottom. The tests wait longer, because
/// they want to see what came of it, also on a busy computer.
const PATIENCE: Duration = Duration::from_millis(if cfg!(test) { 20_000 } else { 2500 });
const TELL_EVERY: Duration = Duration::from_millis(400);
const MOST: usize = 50;

/// One end of a copy on a linked server, and the pass that the person got there for it.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Far {
    pub server: String,
    pub pass: String,
    /// It ends in AI Box there.
    #[serde(default)]
    pub clean: bool,
    /// What the folder there is called, such as `~/Films`.
    #[serde(default)]
    pub say: Option<String>,
}

/// What is wanted.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Order {
    pub who: Who,
    /// As text, because they may belong to another server.
    pub paths: Vec<String>,
    pub to: String,
    #[serde(rename = "move")]
    pub moves: bool,
    pub same: Same,
    pub from_far: Option<Far>,
    pub to_far: Option<Far>,
    /// Other names than they have now.
    pub names: Option<Vec<String>>,
    /// Takes back a move, so it is not noted again.
    pub is_back: bool,
    /// What lies in the Trash and comes back after that, because it had this place before.
    #[serde(default)]
    pub then: Vec<String>,
}

impl Order {
    pub fn new(who: Who, paths: &[PathBuf], to: &Path, moves: bool, same: Same) -> Self {
        Self {
            who,
            paths: paths.iter().map(|p| to_text(p.as_os_str())).collect(),
            to: to_text(to.as_os_str()),
            moves,
            same,
            from_far: None,
            to_far: None,
            names: None,
            is_back: false,
            then: Vec::new(),
        }
    }

    /// Moves something back to where it was.
    pub fn back(who: Who, now: PathBuf, from: &Path, then: Vec<String>) -> Self {
        let folder = from.parent().unwrap_or(Path::new("/"));
        Self {
            names: Some(vec![to_text(name_of(from))]),
            is_back: true,
            then,
            ..Self::new(who, &[now], folder, true, Same::Both)
        }
    }

    /// The other server, if one end is there.
    fn far(&self) -> Option<&Far> {
        self.from_far.as_ref().or(self.to_far.as_ref())
    }

    fn names(&self) -> Vec<OsString> {
        match &self.names {
            Some(names) => names.iter().map(|name| from_text(name)).collect(),
            None => names_of(&self.paths),
        }
    }

    fn here(&self) -> Vec<PathBuf> {
        self.paths.iter().map(|p| from_text(p).into()).collect()
    }

    fn target(&self) -> PathBuf {
        from_text(&self.to).into()
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Queued,
    Running,
    Paused,
    /// All is copied, and things get their names. From here on it cannot be stopped.
    Placing,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Job {
    pub id: String,
    pub order: Order,
    pub stage: Stage,
    pub size: u64,
    #[serde(skip)]
    pub done: u64,
    #[serde(skip)]
    stop: bool,
    /// What it waits for, in words.
    #[serde(skip)]
    waits: Option<String>,
    /// Which of the things have their name already, and where.
    #[serde(default)]
    placed: Vec<Option<Placed>>,
}

type Ended = Result<Value, Refusal>;

/// How the files of one copy are read and written.
struct How<'a> {
    from: &'a dyn From,
    into: &'a dyn Into,
    /// Bytes at once.
    most: usize,
    /// Whether the copy is read again and compared: between two servers, and before something is
    /// deleted.
    compare: bool,
    /// What a thing will be called.
    name: &'a dyn Fn(&Entry) -> OsString,
}

#[derive(Default)]
struct Inside {
    jobs: Vec<Job>,
    /// What came of those that somebody waits for.
    ended: Vec<(String, Ended)>,
    waiting: Vec<String>,
    told: Option<Instant>,
}

pub struct Jobs {
    store: Store,
    inside: Mutex<Inside>,
    news: Condvar,
}

fn stopped() -> Refusal {
    Refusal::new("Stopped.").code("stopped")
}

impl Jobs {
    pub fn open(store: &Store) -> Self {
        let mut jobs: Vec<Job> = store.load("jobs.json");
        for job in &mut jobs {
            if job.stage == Stage::Running {
                job.stage = Stage::Queued;
            }
        }
        let inside = Inside {
            jobs,
            ..Inside::default()
        };
        Self {
            store: store.clone(),
            inside: Mutex::new(inside),
            news: Condvar::new(),
        }
    }

    fn save(&self, inside: &Inside) {
        self.store.save("jobs.json", &inside.jobs);
        self.news.notify_all();
    }

    pub fn show(&self) -> Value {
        let show = |job: &Job| {
            let names = job.order.names();
            json!({ "id": job.id, "move": job.order.moves, "size": job.size, "done": job.done,
                "stage": job.stage, "waits": job.waits,
                "what": count(names.iter().map(|name| name.as_os_str())),
                "to": job.order.to_far.as_ref().map(|far| &far.server) })
        };
        json!(lock(&self.inside).jobs.iter().map(show).collect::<Vec<_>>())
    }

    pub fn ids(&self) -> Vec<String> {
        lock(&self.inside)
            .jobs
            .iter()
            .map(|j| j.id.clone())
            .collect()
    }

    fn with<T>(&self, id: &str, run: impl FnOnce(&mut Job) -> T) -> Result<T, Refusal> {
        let mut inside = lock(&self.inside);
        let job = inside.jobs.iter_mut().find(|job| job.id == id);
        job.map(run).ok_or_else(stopped)
    }

    fn set<T>(&self, id: &str, run: impl FnOnce(&mut Job) -> T) -> Result<T, Refusal> {
        let answer = self.with(id, run)?;
        self.save(&lock(&self.inside));
        Ok(answer)
    }

    pub fn is_stopped(&self, id: &str) -> bool {
        self.with(id, |job| job.stop).unwrap_or(true)
    }
}

impl Keeper {
    /// Goes on with what was running when this program ended.
    pub fn resume(self: &Arc<Self>) {
        for id in self.jobs.ids() {
            self.start_job(id);
        }
    }

    /// Pauses a copy, lets it go on, or stops it.
    pub fn steer(&self, id: &str, how: &str) -> Answer {
        let gone = |_| Refusal::new("This copy has ended already.");
        let change = |job: &mut Job| match (how, job.stage) {
            ("pause", Stage::Queued | Stage::Running) => job.stage = Stage::Paused,
            ("go", Stage::Paused) => job.stage = Stage::Queued,
            ("stop", stage) if stage != Stage::Placing => job.stop = true,
            _ => {}
        };
        if !["pause", "go", "stop"].contains(&how) {
            return Err(Refusal::new("Say pause, go or stop.").field("how"));
        }
        self.jobs.set(id, change).map_err(gone)?;
        self.tell_work(true);
        Ok(json!({}))
    }

    fn tell_work(&self, now: bool) {
        let mut inside = lock(&self.jobs.inside);
        let due = inside.told.is_none_or(|told| told.elapsed() > TELL_EVERY);
        if !now && !due {
            return;
        }
        inside.told = Some(Instant::now());
        drop(inside);
        self.events
            .push("work", json!({ "jobs": self.jobs.show() }));
    }

    /// Checks an order, then does it. Gives what came of it, or the number of a copy that goes on.
    pub fn begin(self: &Arc<Self>, mut order: Order) -> Answer {
        if order.paths.is_empty() {
            return Err(Refusal::new("Say what to copy.").field("paths"));
        }
        if order.to_far.is_none() {
            self.check_target(&mut order)?;
        }
        if order.paths.is_empty() {
            return Ok(done("Everything was there already.", None, json!({})));
        }
        if order.from_far.is_none() && order.to_far.is_none() && order.moves {
            for path in order.here() {
                self.must_stay(&path)?;
                let (folder, _) = self.around(&path)?;
                if let Some(why) = self.closed(&folder) {
                    return Err(Refusal::new(why));
                }
            }
            if self.is_one_disk(&order)?
                && let Some(answer) = self.rename_all(&order)
            {
                return answer;
            }
        }
        let id = new_id();
        let mut inside = lock(&self.jobs.inside);
        if inside.jobs.len() >= MOST {
            return Err(Refusal::new("Too many copies are waiting already."));
        }
        inside.jobs.push(Job {
            id: id.clone(),
            order,
            stage: Stage::Queued,
            size: 0,
            done: 0,
            stop: false,
            waits: None,
            placed: Vec::new(),
        });
        inside.waiting.push(id.clone());
        self.jobs.save(&inside);
        drop(inside);
        self.start_job(id.clone());
        self.wait_for(&id)
    }

    fn wait_for(&self, id: &str) -> Answer {
        let end = Instant::now() + PATIENCE;
        let mut inside = lock(&self.jobs.inside);
        loop {
            if let Some(at) = inside.ended.iter().position(|(ended, _)| ended == id) {
                return inside.ended.remove(at).1;
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                inside.waiting.retain(|waiting| waiting != id);
                drop(inside);
                self.tell_work(true);
                return Ok(json!({ "job": id }));
            }
            let waited = self.jobs.news.wait_timeout(inside, left);
            inside = waited.unwrap_or_else(|broken| broken.into_inner()).0;
        }
    }

    /// Makes the target real, and leaves out what is there already.
    fn check_target(&self, order: &mut Order) -> Result<(), Refusal> {
        let target = self.open_folder(&order.target())?;
        if let Some(why) = self.closed(&target) {
            return Err(Refusal::new(why));
        }
        let by_hand = !order.is_back || order.far().is_some();
        if target.path == self.space.join("projects") && by_hand {
            return Err(Refusal::new("Only projects belong in here.")
                .hint("Open one of them, or use Add to AI Box."));
        }
        let own = [self.trash.own(), self.store.folder.clone()];
        if own.iter().any(|own| target.path.starts_with(own)) {
            return Err(Refusal::new("Nothing can be put in here by hand."));
        }
        if order.from_far.is_some() {
            if self.is_boxed(&target.path) && order.moves {
                return Err(Refusal::new(
                    "Something from another server cannot be moved into AI Box.",
                )
                .hint("Copy it instead: your own stays complete."));
            }
            return Ok(());
        }
        let mut out = Vec::new();
        for path in order.here() {
            let (folder, name) = self.around(&path)?;
            folder.look(&name).map_err(|e| words(e, &name))?;
            if target.path.starts_with(&path) {
                return Err(Refusal::new(format!(
                    "{} cannot go into itself.",
                    shown(&name)
                )));
            }
            if self.is_boxed(&target.path) && order.moves {
                secrets::find(&folder, &name, 50, &mut out).map_err(|e| words(e, &name))?;
            }
        }
        if !out.is_empty() {
            return Err(Refusal::new(format!(
                "{} would have to stay behind, so this cannot be moved into AI Box.",
                out.join(", ")
            ))
            .hint("Copy it instead: your own stays complete."));
        }
        let stays = |path: &String| {
            let path = PathBuf::from(from_text(path));
            order.moves && path.parent() == Some(&target.path)
        };
        if order.names.is_none() {
            order.paths.retain(|path| !stays(path));
        }
        Ok(())
    }

    fn is_one_disk(&self, order: &Order) -> Result<bool, Refusal> {
        let target = self.open_folder(&order.target())?;
        let (disk, mount) = target.disk().map_err(|e| words(e, name_of(&target.path)))?;
        for path in order.here() {
            let (folder, name) = self.around(&path)?;
            let data = folder.look(&name).map_err(|e| words(e, &name))?;
            let around = folder.disk().map_err(|e| words(e, &name))?;
            if data.dev != disk || around.1 != mount {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Where things went, for the words.
    fn to_words(&self, order: &Order) -> String {
        let target = order.target();
        if let Some(far) = &order.to_far {
            let there = shown(target.as_os_str());
            return format!("{}: {}", far.server, far.say.as_ref().unwrap_or(&there));
        }
        match self.project_of(&target) {
            Some(project) => format!("{project} in AI Box"),
            None => self.say(&target),
        }
    }

    /// A move on one disk. Gives nothing if it turns out that this needs a copy.
    fn rename_all(&self, order: &Order) -> Option<Answer> {
        match self.rename_each(order) {
            // Some disks have parts between which nothing can move, and do not say so
            Err(refusal) if refusal.code.as_deref() == Some(OTHER_DISK) => None,
            answer => Some(answer),
        }
    }

    fn rename_each(&self, order: &Order) -> Answer {
        let target = self.open_folder(&order.target())?;
        let mut steps = Vec::new();
        let mut names = Vec::new();
        let mut trouble = None;
        for (path, name) in order.here().iter().zip(order.names()) {
            let (folder, old) = self.around(path)?;
            let new = put(&folder, &old, &target, &name, order.same, &self.trash);
            match new {
                Ok(Some(placed)) => {
                    self.follow(path, &placed.path);
                    steps.extend(placed.replaced.iter().map(|at| before(at, &placed)));
                    steps.push(Step::Moved {
                        from: path.clone(),
                        to: placed.path,
                        id: placed.id,
                    });
                    names.push(name);
                }
                Ok(None) => {}
                Err(mut refusal) => {
                    // Only a move that did nothing yet can start again as a copy
                    if !names.is_empty() {
                        refusal.code = None;
                    }
                    trouble = Some(refusal);
                    break;
                }
            }
        }
        let what = count(names.iter().map(|name| name.as_os_str()));
        let words = order
            .who
            .before(format!("Moved {what} to {}", self.to_words(order)));
        let undo = match order.is_back {
            true => {
                if trouble.is_none() {
                    self.put_back(order);
                }
                None
            }
            false => self.note(&order.who, &words, steps),
        };
        self.tell();
        match trouble {
            Some(refusal) => Err(refusal),
            None if names.is_empty() => Ok(done("Everything was there already.", None, json!({}))),
            None => Ok(done(&words, undo, json!({}))),
        }
    }

    /// After a move was taken back: what it had replaced gets its place again.
    fn put_back(&self, order: &Order) {
        for at in &order.then {
            if let Err(refusal) = self.restore_one(&PathBuf::from(from_text(at))) {
                // It is still in the Trash, where the person can see it
                eprintln!("{at}: {}", refusal.error);
            }
        }
    }

    fn start_job(self: &Arc<Self>, id: String) {
        let this = self.clone();
        thread::spawn(move || {
            let work = std::panic::AssertUnwindSafe(|| this.run(&id));
            let ended = std::panic::catch_unwind(work)
                .unwrap_or_else(|_| Err(Refusal::new("The copy crashed.").hint("Try it again.")));
            this.end(&id, ended);
        });
    }

    fn end(&self, id: &str, ended: Ended) {
        let mut inside = lock(&self.jobs.inside);
        inside.jobs.retain(|job| job.id != id);
        let waits = inside.waiting.iter().position(|waiting| waiting == id);
        let was_stopped =
            matches!(&ended, Err(refusal) if refusal.code.as_deref() == Some("stopped"));
        let event = match &ended {
            Ok(answer) => json!({ "ok": true, "words": answer["words"], "undo": answer["undo"] }),
            Err(refusal) => {
                json!({ "ok": false, "words": refusal.error, "hint": refusal.hint })
            }
        };
        match waits {
            Some(at) => {
                inside.waiting.remove(at);
                inside.ended.push((id.into(), ended));
            }
            None if was_stopped => {}
            None => self.events.push("done", event),
        }
        self.jobs.save(&inside);
        drop(inside);
        self.tell_work(true);
        self.tell();
    }

    /// Stops here while a copy is paused, and for good when it was stopped.
    fn check(&self, id: &str) -> Result<(), Refusal> {
        let mut inside = lock(&self.jobs.inside);
        loop {
            let job = inside.jobs.iter().find(|job| job.id == id);
            match job {
                None => return Err(stopped()),
                Some(job) if job.stop => return Err(stopped()),
                Some(job) if job.stage == Stage::Paused => {}
                Some(_) => return Ok(()),
            }
            let waited = self.jobs.news.wait(inside);
            inside = waited.unwrap_or_else(|broken| broken.into_inner());
        }
    }

    /// Between two pieces. After a pause a copy waits for its turn again.
    fn go_on(&self, id: &str) -> Result<(), Refusal> {
        self.check(id)?;
        match self.jobs.with(id, |job| job.stage)? {
            Stage::Queued => self.take_turn(id),
            _ => Ok(()),
        }
    }

    /// Waits until no other large copy runs.
    fn take_turn(&self, id: &str) -> Result<(), Refusal> {
        loop {
            self.check(id)?;
            let mut inside = lock(&self.jobs.inside);
            let mine = inside.jobs.iter().position(|job| job.id == id);
            let before = inside.jobs.iter().enumerate().any(|(at, job)| {
                let runs = [Stage::Running, Stage::Placing].contains(&job.stage);
                let waits = job.stage == Stage::Queued && Some(at) < mine;
                job.id != id && job.size >= LARGE && (runs || waits)
            });
            let Some(mine) = mine else {
                return Err(stopped());
            };
            if inside.jobs[mine].size < LARGE || !before {
                if inside.jobs[mine].stage == Stage::Queued {
                    inside.jobs[mine].stage = Stage::Running;
                    self.jobs.save(&inside);
                }
                drop(inside);
                self.tell_work(true);
                return Ok(());
            }
            let _ = self
                .jobs
                .news
                .wait_timeout(inside, Duration::from_millis(500));
        }
    }

    /// Asks the plugin on a linked server. A lost connection is waited for, because each request can be
    /// sent twice without harm.
    fn ask_far(&self, id: &str, far: &Far, mut request: Value) -> Result<Value, Refusal> {
        request["do"] = "move-part".into();
        request["pass"] = far.pass.as_str().into();
        let mut pause = Duration::from_secs(1);
        loop {
            let answer = self.link.ask(&far.server, request.clone());
            let lost = |refusal: &Refusal| {
                let code = refusal.code.as_deref();
                code == Some("server_offline") || code == Some("no_answer")
            };
            match answer {
                Err(refusal) if lost(&refusal) => {
                    self.wait_words(id, Some(format!("Waits for {}", far.server)));
                    self.check(id)?;
                    thread::sleep(pause);
                    pause = (pause * 2).min(Duration::from_secs(20));
                }
                answer => {
                    self.wait_words(id, None);
                    return answer;
                }
            }
        }
    }

    fn wait_words(&self, id: &str, words: Option<String>) {
        let changed = self.jobs.with(id, |job| {
            let changed = job.waits != words;
            job.waits = words;
            changed
        });
        if changed.unwrap_or(false) {
            self.tell_work(true);
        }
    }

    fn there<'a>(&'a self, id: &'a str, far: &'a Far) -> There<'a> {
        There {
            ask: Box::new(move |request| self.ask_far(id, far, request)),
            clean: far.clean,
        }
    }

    fn run(&self, id: &str) -> Ended {
        let job = self.jobs.with(id, |job| job.clone())?;
        let order = &job.order;
        let into: Box<dyn Into + '_> = match &order.to_far {
            Some(far) => Box::new(self.there(id, far)),
            None => Box::new(Here::open(self, &order.target(), id)?),
        };
        let from = || -> Result<Box<dyn From + '_>, Refusal> {
            Ok(match &order.from_far {
                Some(far) => Box::new(self.there(id, far)),
                None if job.stage == Stage::Placing => {
                    Box::new(Source::open_what_is_left(&order.here())?)
                }
                None => Box::new(Source::open(&order.here())?),
            })
        };
        let ended = from().and_then(|from| self.carry(&job, &*from, &*into));
        let _ = into.clear();
        if let Some(far) = &order.from_far {
            let _ = self.ask_far(id, far, json!({ "op": "end" }));
        }
        self.store.remove(&list_file(id));
        ended
    }

    fn carry(&self, job: &Job, from: &dyn From, into: &dyn Into) -> Ended {
        let (id, order) = (job.id.as_str(), &job.order);
        let names = order.names();
        let clean = into.is_clean();
        let mut left_out = Vec::new();
        // What was copied before a restart, as it was then. A new list could name a file that has
        // changed since, and it would be deleted without a copy.
        let mut entries: Vec<Entry> = self.store.load(&list_file(id));
        if job.stage != Stage::Placing {
            let name = |entry: &Entry| match entry.below.is_empty() {
                true => names.get(entry.of).cloned().unwrap_or_default(),
                false => entry.name(),
            };
            let go_on = || !self.jobs.is_stopped(id);
            let listed = from.list(&go_on)?;
            (entries, left_out) = (listed.entries, listed.left_out);
            entries.retain(|entry| {
                let out = refuses(clean, entry, &name(entry));
                if out {
                    left_out.push(shown(&name(entry)));
                }
                !out
            });
            let size = entries.iter().map(|entry| entry.size).sum();
            let is_new = self
                .jobs
                .set(id, |job| std::mem::replace(&mut job.size, size) == 0)?;
            if is_new && into.room()?.is_some_and(|free| size > free) {
                let words = format!("There is no room for that in {}.", self.to_words(order));
                return Err(Refusal::new(words).hint("Nothing was copied."));
            }
            self.take_turn(id)?;
            let far = order.from_far.is_some() || order.to_far.is_some();
            let how = How {
                from,
                into,
                most: if far { crate::sides::FAR_PIECE } else { PIECE },
                compare: order.moves || far,
                name: &name,
            };
            self.copy(id, &how, &mut entries, &mut left_out)?;
            if entries.is_empty() && !left_out.is_empty() {
                return Err(Refusal::new("Nothing was added.").hint(match clean {
                    true => format!("{} stays out of AI Box.", some(&left_out)),
                    false => format!("{} cannot be copied.", some(&left_out)),
                }));
            }
            self.store.save(&list_file(id), &entries);
        }
        let placed = self.place(job, into, &names)?;
        let mut stayed = Vec::new();
        if order.moves {
            let moved = |entry: &Entry| placed.get(entry.of).is_some_and(Option::is_some);
            entries.retain(moved);
            stayed = from.remove(&entries)?;
        }
        Ok(self.finish(order, &placed, &left_out, &stayed))
    }

    fn copy(
        &self,
        id: &str,
        how: &How,
        entries: &mut Vec<Entry>,
        left_out: &mut Vec<String>,
    ) -> Result<(), Refusal> {
        let mut kept = Vec::with_capacity(entries.len());
        for mut entry in entries.drain(..) {
            self.go_on(id)?;
            if !entry.is_file() {
                how.into.make(&entry)?;
            } else if how.into.has(&entry)? {
                self.jobs.with(id, |job| job.done += entry.size)?;
            } else if !self.copy_file(id, &mut entry, how)? {
                left_out.push(shown(&(how.name)(&entry)));
                continue;
            }
            kept.push(entry);
        }
        for entry in kept.iter().rev().filter(|e| e.what == What::Folder) {
            how.into.finish_folder(entry)?;
        }
        *entries = kept;
        Ok(())
    }

    /// Copies one file. Gives false if it turned out to be a secret. One that changed while it was
    /// read may be half of each, so it is read again.
    fn copy_file(&self, id: &str, entry: &mut Entry, how: &How) -> Result<bool, Refusal> {
        let name = (how.name)(entry);
        for _ in 0..3 {
            let mut crc = Crc::default();
            let mut at = 0;
            loop {
                self.go_on(id)?;
                let piece = how.from.piece(entry, at, how.most)?;
                if !piece.is_empty() {
                    how.into.write(entry, at, &piece)?;
                }
                crc.add(&piece);
                let more = piece.len() as u64;
                at += more;
                self.jobs
                    .with(id, |job| job.done = (job.done + more).min(job.size))?;
                self.tell_work(false);
                if piece.len() < how.most {
                    break;
                }
            }
            if !how.into.finish(entry, at, &name)? {
                return Ok(false);
            }
            let now = how.from.look(entry)?;
            let steady = now == Some((entry.size, entry.changed)) && at == entry.size;
            if steady && (!how.compare || how.into.number(entry)? == crc.number()) {
                return Ok(true);
            }
            let Some((size, changed)) = now else {
                return Err(Refusal::new(format!("{} is gone.", shown(&name))));
            };
            (entry.size, entry.changed) = (size, changed);
        }
        match how.compare {
            // A log that grows all the time: the copy is how it was a moment ago
            false => Ok(true),
            true => Err(Refusal::new(format!(
                "{} changes all the time, or its copy was not the same.",
                shown(&name)
            ))
            .hint("The original is as it was. Try again later.")),
        }
    }

    /// Gives everything its name.
    fn place(
        &self,
        job: &Job,
        into: &dyn Into,
        names: &[OsString],
    ) -> Result<Vec<Option<Placed>>, Refusal> {
        let id = job.id.as_str();
        let mut placed = job.placed.clone();
        placed.resize(names.len(), None);
        self.check(id)?;
        self.jobs.set(id, |job| job.stage = Stage::Placing)?;
        for (of, name) in names.iter().enumerate() {
            if placed[of].is_none() && into.holds(of)? {
                placed[of] = into.put(of, name, job.order.same)?;
                self.jobs.set(id, |job| job.placed = placed.clone())?;
            }
        }
        Ok(placed)
    }

    fn finish(
        &self,
        order: &Order,
        placed: &[Option<Placed>],
        left_out: &[String],
        stayed: &[String],
    ) -> Value {
        let far = order.from_far.is_some() || order.to_far.is_some();
        let mut steps = Vec::new();
        let mut names = Vec::new();
        for (of, name) in order.names().into_iter().enumerate() {
            let Some(Some(one)) = placed.get(of) else {
                continue;
            };
            names.push(name);
            if order.moves && !far {
                let from = PathBuf::from(from_text(&order.paths[of]));
                self.follow(&from, &one.path);
                steps.extend(one.replaced.iter().map(|at| before(at, one)));
                steps.push(Step::Carried {
                    from,
                    to: one.path.clone(),
                    id: one.id,
                });
            } else if let Some(other) = order.far().filter(|_| order.moves) {
                let from = PathBuf::from(from_text(&order.paths[of]));
                steps.push(Step::Far {
                    server: other.server.clone(),
                    left: order.to_far.is_some(),
                    plain: name_of(&from) == name_of(&one.path) && one.replaced.is_none(),
                    to: one.path.clone(),
                    from,
                });
            } else if order.to_far.is_none() {
                steps.extend(made(one));
            }
        }
        if names.is_empty() {
            return done("Everything was there already.", None, json!({}));
        }
        let verb = if order.moves { "Moved" } else { "Copied" };
        let what = count(names.iter().map(|name| name.as_os_str()));
        let mut words = format!("{verb} {what} to {}", self.to_words(order));
        if !left_out.is_empty() {
            words += &format!(". Left out: {}", some(left_out));
        }
        if !stayed.is_empty() {
            words += &format!(
                ". These changed meanwhile, so they also stayed: {}",
                some(stayed)
            );
        }
        let words = order.who.before(words);
        if order.is_back && stayed.is_empty() {
            self.put_back(order);
        }
        let undo = match order.is_back || !stayed.is_empty() {
            true => None,
            false => self.note(&order.who, &words, steps),
        };
        done(&words, undo, json!({}))
    }
}

/// Where the list of a copy is kept while things get their names.
fn list_file(id: &str) -> String {
    format!("list-{id}.json")
}

/// A few names, and how many more there are.
fn some(names: &[String]) -> String {
    const SHOWN: usize = 8;
    let first = names[..names.len().min(SHOWN)].join(", ");
    match names.len().checked_sub(SHOWN) {
        Some(more) if more > 0 => format!("{first} and {more} more"),
        _ => first,
    }
}

#[cfg(test)]
mod tests;

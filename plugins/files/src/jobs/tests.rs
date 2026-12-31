//! A copy whose two ends are made up, for what cannot be done with real files: a full disk, and files
//! that change at the right moment.

use std::{cell::RefCell, collections::HashMap, ffi::OsStr, fs};

use super::*;
use crate::{
    testing::{make_dir, temp_dir},
    tree::Listed,
};

const FILE: &str = "/a/log.txt";

fn entry(size: u64, changed: i64) -> Entry {
    Entry {
        of: 0,
        below: String::new(),
        what: What::File,
        size,
        changed,
        mode: 0o644,
    }
}

/// The original: what it holds each time that somebody starts to read it. The last one stays.
struct Original {
    texts: Vec<&'static str>,
    reads: RefCell<usize>,
}

impl Original {
    fn now(&self) -> (&'static str, i64) {
        let at = (*self.reads.borrow()).clamp(1, self.texts.len()) - 1;
        (self.texts[at], at as i64)
    }

    /// Once a read has begun, the next text is already there.
    fn after(&self) -> (&'static str, i64) {
        let at = (*self.reads.borrow()).min(self.texts.len() - 1);
        (self.texts[at], at as i64)
    }
}

impl From for Original {
    fn list(&self, _: &dyn Fn() -> bool) -> Result<Listed, Refusal> {
        Ok(Listed {
            entries: vec![entry(self.texts[0].len() as u64, 0)],
            left_out: Vec::new(),
        })
    }

    fn piece(&self, _: &Entry, at: u64, most: usize) -> Result<Vec<u8>, Refusal> {
        if at == 0 {
            *self.reads.borrow_mut() += 1;
        }
        let rest = &self.now().0.as_bytes()[at as usize..];
        Ok(rest[..rest.len().min(most)].to_vec())
    }

    fn look(&self, _: &Entry) -> Result<Option<(u64, i64)>, Refusal> {
        let (text, changed) = self.after();
        Ok(Some((text.len() as u64, changed)))
    }

    fn remove(&self, _: &[Entry]) -> Result<Vec<String>, Refusal> {
        self.reads.replace(100);
        Ok(Vec::new())
    }
}

/// The copy, with this much room for it.
struct Copy {
    room: Option<u64>,
    /// What was written is not what comes back.
    is_broken: bool,
    bytes: RefCell<HashMap<u64, u8>>,
    size: RefCell<u64>,
}

impl Copy {
    fn text(&self) -> String {
        let bytes = self.bytes.borrow();
        let text = (0..*self.size.borrow()).map(|at| bytes[&at]).collect();
        String::from_utf8(text).unwrap()
    }
}

impl Into for Copy {
    fn room(&self) -> Result<Option<u64>, Refusal> {
        Ok(self.room)
    }

    fn make(&self, _: &Entry) -> Result<(), Refusal> {
        Ok(())
    }

    fn has(&self, _: &Entry) -> Result<bool, Refusal> {
        Ok(false)
    }

    fn write(&self, _: &Entry, at: u64, bytes: &[u8]) -> Result<(), Refusal> {
        let new = (at..).zip(bytes.iter().copied());
        self.bytes.borrow_mut().extend(new);
        Ok(())
    }

    fn finish(&self, _: &Entry, size: u64, _: &OsStr) -> Result<bool, Refusal> {
        self.size.replace(size);
        Ok(true)
    }

    fn finish_folder(&self, _: &Entry) -> Result<(), Refusal> {
        Ok(())
    }

    fn number(&self, _: &Entry) -> Result<u32, Refusal> {
        let mut crc = Crc::default();
        crc.add(self.text().as_bytes());
        Ok(crc.number() ^ u32::from(self.is_broken))
    }

    fn holds(&self, _: usize) -> Result<bool, Refusal> {
        Ok(true)
    }

    fn put(&self, _: usize, name: &OsStr, _: Same) -> Result<Option<Placed>, Refusal> {
        let placed = json!({ "path": Path::new("/b").join(name), "id": [1, 1], "replaced": null });
        Ok(serde_json::from_value(placed).unwrap())
    }

    fn clear(&self) -> Result<(), Refusal> {
        Ok(())
    }

    fn is_clean(&self) -> bool {
        false
    }
}

struct Test {
    keeper: Arc<Keeper>,
    top: PathBuf,
}

impl Drop for Test {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.top);
    }
}

fn job(id: &str, stage: Stage, size: u64, moves: bool) -> Job {
    Job {
        id: id.into(),
        order: Order::new(
            Who::Person,
            &[FILE.into()],
            Path::new("/b"),
            moves,
            Same::Both,
        ),
        stage,
        size,
        done: 0,
        stop: false,
        waits: None,
        placed: Vec::new(),
    }
}

/// A program that has these copies.
fn with(jobs: Vec<Job>) -> Test {
    let top = temp_dir();
    make_dir(&top.join("home"));
    let keeper = Keeper::open_with(&top.join("home"), "alex", &top.join("space")).unwrap();
    lock(&keeper.jobs.inside).jobs = jobs;
    Test { keeper, top }
}

/// Copies or moves the file whose texts these are. Gives what came of it, and the copy.
fn copy(texts: &[&'static str], room: Option<u64>, moves: bool) -> (Ended, Copy, bool) {
    let into = Copy {
        room,
        is_broken: false,
        bytes: RefCell::default(),
        size: RefCell::new(0),
    };
    copy_to(into, texts, moves)
}

fn copy_to(into: Copy, texts: &[&'static str], moves: bool) -> (Ended, Copy, bool) {
    let test = with(vec![job("1", Stage::Queued, 0, moves)]);
    let from = Original {
        texts: texts.to_vec(),
        reads: RefCell::new(0),
    };
    let ended = test
        .keeper
        .carry(&job("1", Stage::Queued, 0, moves), &from, &into);
    if ended.is_ok() && texts.len() == 1 {
        let done = test
            .keeper
            .jobs
            .with("1", |job| (job.done, job.size))
            .unwrap();
        assert_eq!(done, (texts[0].len() as u64, texts[0].len() as u64));
    }
    let is_gone = *from.reads.borrow() == 100;
    (ended, into, is_gone)
}

#[test]
fn a_full_disk_is_said_before_anything_is_copied() {
    let (ended, into, _) = copy(&["12345"], Some(4), false);
    let refusal = ended.unwrap_err();
    assert_eq!(refusal.error, "There is no room for that in /b.");
    assert!(into.bytes.borrow().is_empty());
    for room in [Some(5), None] {
        let (ended, into, _) = copy(&["12345"], room, false);
        assert_eq!(ended.unwrap()["words"], "Copied log.txt to /b");
        assert_eq!(into.text(), "12345");
    }
}

#[test]
fn a_file_that_changes_while_it_is_read_is_read_again() {
    for moves in [false, true] {
        let (ended, into, is_gone) = copy(&["the first one", "second"], None, moves);
        ended.unwrap();
        assert_eq!((into.text().as_str(), is_gone), ("second", moves));
    }
}

#[test]
fn a_file_that_never_stops_changing_is_copied_but_not_moved() {
    let always = ["1", "22", "333", "4444", "55555"];
    let (ended, into, _) = copy(&always, None, false);
    ended.unwrap();
    assert_eq!(into.text(), "333");
    let (ended, _, is_gone) = copy(&always, None, true);
    let refusal = ended.unwrap_err();
    assert!(
        refusal.error.contains("changes all the time"),
        "{refusal:?}"
    );
    assert!(!is_gone);
}

#[test]
fn an_original_only_goes_if_its_copy_is_the_same() {
    let broken = || Copy {
        room: None,
        is_broken: true,
        bytes: RefCell::default(),
        size: RefCell::new(0),
    };
    let (ended, _, is_gone) = copy_to(broken(), &["12345"], true);
    assert!(ended.is_err() && !is_gone);
    // Nothing gets lost with a copy, so it is not read twice
    assert!(copy_to(broken(), &["12345"], false).0.is_ok());
}

#[test]
fn what_a_copy_waits_for_is_shown() {
    let test = with(vec![job("1", Stage::Running, 9, false)]);
    let waits = || test.keeper.jobs.show()[0]["waits"].clone();
    test.keeper.wait_words("1", Some("Waits for nas".into()));
    assert_eq!(waits(), "Waits for nas");
    let tile = crate::tile::tile(&test.keeper, "copies", &Value::Null);
    assert_eq!(tile["text"], "Waits for nas");
    test.keeper.wait_words("1", None);
    assert_eq!(waits(), Value::Null);
}

#[test]
fn large_copies_wait_for_each_other_and_small_ones_do_not() {
    let turn = |other: Job, size: u64, waits: bool| {
        let test = with(vec![other, job("2", Stage::Queued, size, false)]);
        let keeper = test.keeper.clone();
        let runs = thread::spawn(move || keeper.take_turn("2").is_ok());
        if waits {
            thread::sleep(Duration::from_millis(60));
            assert!(!runs.is_finished());
            // The other one ends, and then it goes on
            test.keeper.end("1", Err(stopped()));
        }
        assert!(runs.join().unwrap());
        let stage = test.keeper.jobs.with("2", |job| job.stage).unwrap();
        assert_eq!(stage, Stage::Running);
    };
    for stage in [Stage::Queued, Stage::Running, Stage::Placing] {
        turn(job("1", stage, LARGE, false), LARGE, true);
        turn(job("1", stage, LARGE, false), LARGE - 1, false);
        turn(job("1", stage, LARGE - 1, false), LARGE, false);
    }
    // One that is paused lets the others go first
    turn(job("1", Stage::Paused, LARGE, false), LARGE, false);
}

#[test]
fn the_page_hears_of_a_copy_now_and_then() {
    let test = with(vec![job("1", Stage::Running, 9, false)]);
    let keeper = &test.keeper;
    let start = newest_event(keeper);
    let count = |kind: &str| {
        let all = keeper.events.wait(start, Duration::ZERO);
        all.iter().filter(|event| event.kind == kind).count()
    };
    keeper.tell_work(false);
    assert_eq!(count("work"), 1);
    let told = |at: Instant| lock(&keeper.jobs.inside).told = Some(at);
    told(Instant::now() + Duration::from_secs(60));
    keeper.tell_work(false);
    assert_eq!(count("work"), 1, "too soon");
    keeper.tell_work(true);
    assert_eq!(count("work"), 2);
    told(Instant::now().checked_sub(2 * TELL_EVERY).unwrap());
    keeper.tell_work(false);
    assert_eq!(count("work"), 3);

    // The person stopped it, so the page need not be told what came of it
    keeper.end("1", Err(stopped()));
    assert_eq!(count("done"), 0);
    keeper.end("1", Err(Refusal::new("The disk is broken.")));
    assert_eq!(count("done"), 1);
}

/// The number of the newest event.
fn newest_event(keeper: &Keeper) -> u64 {
    // A number from the future is answered with the newest one
    keeper.events.wait(u64::MAX, Duration::ZERO)[0].seq
}

#[test]
fn long_lists_of_names_are_cut() {
    let names: Vec<_> = (1..=10).map(|n| n.to_string()).collect();
    assert_eq!(some(&names[..2]), "1, 2");
    assert_eq!(some(&names[..8]), "1, 2, 3, 4, 5, 6, 7, 8");
    assert_eq!(some(&names[..9]), "1, 2, 3, 4, 5, 6, 7, 8 and 1 more");
    assert_eq!(some(&names), "1, 2, 3, 4, 5, 6, 7, 8 and 2 more");
}

#[test]
fn a_copy_can_be_paused_and_stopped_until_things_get_their_names() {
    let test = with(vec![job("1", Stage::Running, 9, false)]);
    let keeper = &test.keeper;
    let stage = || keeper.jobs.with("1", |job| job.stage).unwrap();
    keeper.steer("1", "go").unwrap();
    assert_eq!(stage(), Stage::Running, "it was not paused");
    for from in [Stage::Running, Stage::Queued] {
        keeper.jobs.set("1", |job| job.stage = from).unwrap();
        keeper.steer("1", "pause").unwrap();
        assert_eq!(stage(), Stage::Paused);
        // Between two pieces it waits here, and then for its turn
        let waits = keeper.clone();
        let waits = thread::spawn(move || waits.go_on("1").is_ok());
        thread::sleep(Duration::from_millis(60));
        assert!(!waits.is_finished());
        keeper.steer("1", "go").unwrap();
        assert!(waits.join().unwrap());
        assert_eq!(stage(), Stage::Running);
    }
    keeper
        .jobs
        .set("1", |job| job.stage = Stage::Placing)
        .unwrap();
    for how in ["pause", "stop"] {
        keeper.steer("1", how).unwrap();
        assert!(stage() == Stage::Placing && !keeper.jobs.is_stopped("1"));
    }
    keeper.steer("1", "jump").unwrap_err();
    keeper
        .jobs
        .set("1", |job| job.stage = Stage::Running)
        .unwrap();
    keeper.steer("1", "stop").unwrap();
    assert!(keeper.go_on("1").is_err());
}

//! Running in a container, as `compose.yaml` starts it. There is no systemd in there, so
//! `mainlib container` starts the parts itself, each with the rights that its unit would give it.
//! The server outside is mounted at `/host`, for its accounts and the space on its drives.
//!
//! What cannot be seen or done from in here says so, and never shows the container in place of
//! the server.

use std::{
    collections::HashMap,
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    os::{
        fd::{AsFd, OwnedFd},
        unix::{
            fs::{MetadataExt, OpenOptionsExt, PermissionsExt, chown},
            net::{UnixListener, UnixStream},
        },
    },
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use nix::{
    poll::{PollFd, PollFlags, poll},
    sys::{
        signal::{Signal, kill},
        stat::{Mode, umask},
    },
    unistd::{Pid, Uid, User},
};

use crate::{
    defaults,
    runs::processes,
    sources::{Reading, Source},
};

/// What `compose.yaml` calls the container.
pub const NAME: &str = "mainlib-dashboard";
/// The image has this file, and nothing else does.
const MARK: &str = "/usr/local/lib/mainlib/container";
/// Where the server outside is mounted.
const OUTSIDE: &str = "/host";
/// Homes of people whose own home is not mounted.
const HOMES: &str = "/var/lib/mainlib-people";
const PROGRAM: &str = "/usr/local/bin/mainlib";

pub const NO_SHELL: &str = "The dashboard runs in a container, so a terminal or script here would not be on the server. Connect over SSH, or install the dashboard without a container. Consoles of containers do work.";
const UNSEEN: &str = "the dashboard runs in a container and cannot see these";
pub const NO_PLUGINS: &str = "plugins do not work while the dashboard runs in a container; install the dashboard without a container to use them";

/// Whether this program runs in the container.
pub fn inside() -> bool {
    Path::new(MARK).exists()
}

/// Where the files of the server are: `/` unless this is the container.
pub fn outside() -> &'static Path {
    Path::new(if inside() { OUTSIDE } else { "/" })
}

/// What the server calls a path, or nothing if it only belongs to the container.
pub fn path_outside(path: &str, outside: &Path) -> Option<String> {
    let rest = Path::new(path).strip_prefix(outside).ok()?;
    Some(Path::new("/").join(rest).to_string_lossy().into_owned())
}

/// The other way round.
pub fn path_inside(path: &str, outside: &Path) -> PathBuf {
    outside.join(path.trim_start_matches('/'))
}

/* ----- What cannot be seen from here ----- */

/// A source for something the server may have and the container cannot look at.
pub struct Unseen {
    name: &'static str,
    metrics: &'static [&'static str],
    /// Files that say that the server has it.
    signs: Vec<PathBuf>,
}

/// Everything that cannot be seen from the container.
fn unseen(outside: &Path) -> Vec<Unseen> {
    let one = |name, metrics, signs: &[&str]| Unseen {
        name,
        metrics,
        signs: signs.iter().map(|sign| outside.join(sign)).collect(),
    };
    vec![
        one(
            "updates",
            &[],
            &[
                "var/lib/dpkg/status",
                "var/lib/rpm",
                "usr/lib/sysimage/rpm",
                "var/lib/pacman/local",
            ],
        ),
        one("shares", &[], &["etc/samba/smb.conf", "etc/exports"]),
        one("vms", &[], &["etc/libvirt"]),
        one(
            "ups",
            &["upsb", "upsl"],
            &["etc/nut/upsmon.conf", "etc/ups/upsmon.conf", "etc/apcupsd"],
        ),
    ]
}

/// Puts them in the place of the sources that would look at the container.
pub fn replace_unseen(sources: &mut Vec<Box<dyn Source>>, outside: &Path) {
    for one in unseen(outside) {
        sources.retain(|source| source.name() != one.name);
        sources.push(Box::new(one));
    }
}

impl Source for Unseen {
    fn name(&self) -> &'static str {
        self.name
    }

    fn metrics(&self) -> &'static [&'static str] {
        self.metrics
    }

    fn every(&self) -> Duration {
        defaults::UPDATES_EVERY
    }

    fn read(&mut self) -> Result<Reading, String> {
        if !self.signs.iter().any(|sign| sign.exists()) {
            return Ok(Reading::Absent);
        }
        Err(UNSEEN.into())
    }
}

/* ----- Accounts ----- */

fn named<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.lines()
        .find(|line| line.split(':').next() == Some(name))
}

/// The lines of the server, and one for the user of the web service if it has none.
fn with_service(outside: &str, own: &str) -> String {
    let real = outside.lines().filter(|line| {
        // These ask another server, which the container does not know.
        !line.is_empty() && !line.starts_with(['+', '-'])
    });
    let mut text: String = real.map(|line| format!("{line}\n")).collect();
    if named(&text, defaults::SERVICE_NAME).is_none() {
        text.push_str(own);
        text.push('\n');
    }
    text
}

/// The people of the server, with a home and a shell that are really here.
fn people(
    outside: &str,
    own: &str,
    has_home: impl Fn(&str) -> bool,
    has_shell: impl Fn(&str) -> bool,
) -> String {
    let fit = |line: &str| {
        let mut parts: Vec<_> = line.split(':').map(str::to_string).collect();
        if let [name, _, uid, _, _, home, shell] = &mut parts[..] {
            if !has_home(home) {
                *home = format!("{HOMES}/{name}-{uid}");
            }
            if !shell.is_empty() && !has_shell(shell) && !shell.ends_with("/nologin") {
                *shell = "/bin/bash".into();
            }
        }
        parts.join(":") + "\n"
    };
    with_service(outside, own).lines().map(fit).collect()
}

/// Whether this is a folder of the server, and not one that goes away with the container.
fn is_mounted(folder: &str) -> bool {
    let device = |path: &str| fs::metadata(path).map(|about| about.dev()).ok();
    device(folder).is_some_and(|it| Some(it) != device("/"))
}

/// Puts the accounts of the server into `etc`. They are copied because programs here must find
/// the user of the web service among them.
pub fn copy_accounts(outside: &Path, etc: &Path) -> Result<(), String> {
    let (name, id) = (defaults::SERVICE_NAME, defaults::SERVICE_ID);
    let own = [
        (
            "passwd",
            format!("{name}:x:{id}:{id}::/nonexistent:/usr/sbin/nologin"),
            0o644,
        ),
        ("group", format!("{name}:x:{id}:"), 0o644),
        ("shadow", format!("{name}:!:::::::"), 0o600),
    ];
    for (file, own, mode) in own {
        let from = outside.join("etc").join(file);
        // An old name can have letters that are not UTF-8, and nobody needs those to sign in.
        let text = fs::read(&from).map_err(|e| format!("{}: {e}", from.display()))?;
        let text = String::from_utf8_lossy(&text);
        let text = match file {
            "passwd" => people(&text, &own, is_mounted, |shell| Path::new(shell).exists()),
            _ => with_service(&text, &own),
        };
        let to = etc.join(file);
        if fs::read_to_string(&to).is_ok_and(|now| now == text) {
            continue;
        }
        put(&to, &text, mode).map_err(|e| format!("{}: {e}", to.display()))?;
    }
    Ok(())
}

/// Writes beside the file and renames, so that nobody ever finds half of it, or a file that is
/// closed or open to the wrong people.
fn put(file: &Path, text: &str, mode: u32) -> io::Result<()> {
    let new = file.with_extension("new");
    let _ = fs::remove_file(&new);
    let options = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .clone();
    options.open(&new)?.write_all(text.as_bytes())?;
    fs::set_permissions(&new, fs::Permissions::from_mode(mode))?;
    fs::rename(new, file)
}

/* ----- The parts ----- */

/// What systemd starts where there is no container.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    Web,
    Helper,
    Watch,
    Session(u32),
    Act(u32),
}

/// The command for a part, with the rights that its unit in `install/` gives it.
fn words(part: Part, gid_of: impl Fn(u32) -> Option<u32>) -> Option<Vec<String>> {
    let role = match part {
        Part::Web => "web",
        Part::Helper => "helper",
        Part::Watch => "watch",
        Part::Session(_) => "session",
        Part::Act(_) => "act",
    };
    let uid = match part {
        Part::Session(uid) | Part::Act(uid) => Some(uid),
        _ => None,
    };
    let mut words: Vec<String> = Vec::new();
    let mut add = |more: &[&str]| words.extend(more.iter().map(|word| word.to_string()));
    // Files are closed to others, as `UMask=` in the units does. Only what people do themselves
    // is as open as in a terminal.
    if matches!(part, Part::Act(_)) {
        add(&["sh", "-c", "umask 022; exec \"$@\"", "sh"]);
    }
    match uid {
        Some(uid) => {
            let (uid, gid) = (uid.to_string(), gid_of(uid)?.to_string());
            add(&["setpriv", "--reuid", &uid, "--regid", &gid, "--init-groups"]);
        }
        None if part == Part::Web => {
            let name = defaults::SERVICE_NAME;
            add(&[
                "setpriv",
                "--reuid",
                name,
                "--regid",
                name,
                "--clear-groups",
            ]);
        }
        None => {}
    }
    // Only their own actions may ask sudo for more.
    if matches!(part, Part::Web | Part::Session(_)) {
        add(&["--no-new-privs", "--inh-caps=-all", "--bounding-set=-all"]);
    }
    if part == Part::Watch {
        add(&["setpriv", "--no-new-privs"]);
    }
    add(&[PROGRAM, role]);
    Some(words)
}

fn command(part: Part) -> io::Result<Command> {
    let gid_of = |uid| Some(User::from_uid(Uid::from_raw(uid)).ok()??.gid.as_raw());
    let words = words(part, gid_of).ok_or(io::Error::other("this user has no account"))?;
    let args: Vec<_> = words[1..].iter().map(String::as_str).collect();
    let mut command = crate::command::command(&words[0], &args);
    command.env_remove("LC_ALL").env_remove("TZ");
    Ok(command)
}

type Start = Arc<dyn Fn(Part) -> io::Result<Command> + Send + Sync>;

fn ended(child: &mut Child) -> bool {
    !matches!(child.try_wait(), Ok(None))
}

/// Every program that `from` started, and what those started, with the moment they began.
/// Looked up by parent, without comparing: one wrong sign there would end the whole server.
fn started_by(from: u32) -> Vec<(u32, u64)> {
    let mut children: HashMap<u32, Vec<(u32, u64)>> = HashMap::new();
    let numbers = fs::read_dir("/proc").into_iter().flatten().flatten();
    for number in numbers.filter_map(|one| one.file_name().to_str()?.parse::<u32>().ok()) {
        if let Some(stat) = processes::stat(&folder_of(number)) {
            let known = children.entry(stat.parent).or_default();
            known.push((number, stat.started));
        }
    }
    let mut found = Vec::new();
    let mut next = vec![from];
    while let Some(parent) = next.pop() {
        let own = children.remove(&parent).unwrap_or_default();
        next.extend(own.iter().map(|one| one.0));
        found.extend(own);
    }
    found
}

fn folder_of(number: u32) -> PathBuf {
    Path::new("/proc").join(number.to_string())
}

/// Asks a program and all that it started to end, and makes them after a while.
fn end(child: &mut Child, patience: Duration) {
    let asked = Instant::now();
    let others = started_by(child.id());
    let runs = |(number, started): &(u32, u64)| {
        processes::stat(&folder_of(*number))
            .is_some_and(|now| now.started == *started && !now.is_over())
    };
    let tell = |signal| {
        for one in others.iter().filter(|one| runs(one)) {
            let _ = kill(Pid::from_raw(one.0 as i32), signal);
        }
    };
    if !ended(child) {
        let _ = kill(Pid::from_raw(child.id() as i32), Signal::SIGTERM);
    }
    tell(Signal::SIGTERM);
    while (!ended(child) || others.iter().any(runs)) && asked.elapsed() < patience {
        thread::sleep(LOOK_EVERY);
    }
    let _ = child.kill();
    let _ = child.wait();
    tell(Signal::SIGKILL);
}

const LOOK_EVERY: Duration = Duration::from_millis(50);

/// Opens a socket that only `owner` can connect to.
fn listen(file: &Path, owner: Option<u32>) -> io::Result<UnixListener> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
        fs::set_permissions(folder, fs::Permissions::from_mode(0o755))?;
    }
    let _ = fs::remove_file(file);
    let listener = UnixListener::bind(file)?;
    fs::set_permissions(file, fs::Permissions::from_mode(0o600))?;
    if let Some(owner) = owner {
        chown(file, Some(owner), None)?;
    }
    Ok(listener)
}

/// Starts a part for each connection, like a socket of systemd with `Accept=yes`. More than
/// `most` at a time are turned away, and none runs for longer than `limit`.
fn one_for_each(
    listener: &UnixListener,
    part: Part,
    most: usize,
    limit: Option<Duration>,
    start: &Start,
) {
    let running = Arc::new(AtomicUsize::new(0));
    for stream in listener.incoming() {
        let stream = match stream {
            Ok(stream) => stream,
            Err(error) => {
                // Such as too many open files, which passes.
                eprintln!("mainlib: {part:?} could not be reached: {error}");
                thread::sleep(Duration::from_millis(500));
                continue;
            }
        };
        if running.load(Ordering::SeqCst) >= most {
            continue;
        }
        let started = stream.try_clone().and_then(|copy| {
            let mut command = start(part)?;
            command.stdin(OwnedFd::from(stream));
            command.stdout(OwnedFd::from(copy)).spawn()
        });
        let mut child = match started {
            Ok(child) => child,
            Err(error) => {
                eprintln!("mainlib: {part:?} did not start: {error}");
                continue;
            }
        };
        running.fetch_add(1, Ordering::SeqCst);
        let running = running.clone();
        thread::spawn(move || {
            let began = Instant::now();
            match limit {
                Some(limit) => {
                    while !ended(&mut child) && began.elapsed() < limit {
                        thread::sleep(LOOK_EVERY);
                    }
                    end(&mut child, Duration::ZERO);
                }
                None => _ = child.wait(),
            }
            running.fetch_sub(1, Ordering::SeqCst);
        });
    }
}

/// Starts a part when someone connects, and again after it ended, until `stop`.
fn when_asked(listener: &UnixListener, part: Part, stop: &AtomicBool, start: &Start) {
    while !stop.load(Ordering::SeqCst) {
        let mut asks = [PollFd::new(listener.as_fd(), PollFlags::POLLIN)];
        if !matches!(poll(&mut asks, 100u16), Ok(1)) {
            continue;
        }
        let began = Instant::now();
        let started = listener
            .try_clone()
            .and_then(|copy| start(part)?.stdin(OwnedFd::from(copy)).spawn());
        match started {
            Ok(mut child) => {
                while !ended(&mut child) && !stop.load(Ordering::SeqCst) {
                    thread::sleep(LOOK_EVERY);
                }
                end(&mut child, defaults::PART_ENDS_TIME);
            }
            Err(error) => eprintln!("mainlib: {part:?} did not start: {error}"),
        }
        // One that fails at once must not keep the processor busy.
        if began.elapsed() < Duration::from_secs(1) && !stop.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(500));
        }
    }
}

struct Running {
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
    files: Vec<PathBuf>,
}

/// The processes of the people who are signed in.
struct People {
    folder: PathBuf,
    owner: Option<u32>,
    start: Start,
    all: Mutex<HashMap<u32, Running>>,
}

impl People {
    fn start(&self, uid: u32) -> io::Result<()> {
        let mut all = self.all.lock().unwrap();
        if all.contains_key(&uid) {
            return Ok(());
        }
        let mut one = Running {
            stop: Arc::default(),
            threads: Vec::new(),
            files: Vec::new(),
        };
        let parts = [
            (Part::Session(uid), format!("{uid}.sock")),
            (Part::Act(uid), format!("{uid}-act.sock")),
        ];
        for (part, name) in parts {
            let file = self.folder.join(name);
            let listener = listen(&file, self.owner)?;
            let (stop, start) = (one.stop.clone(), self.start.clone());
            let run = move || when_asked(&listener, part, &stop, &start);
            one.threads.push(thread::spawn(run));
            one.files.push(file);
        }
        all.insert(uid, one);
        Ok(())
    }

    /// Ends the processes of one person, or of everyone.
    fn stop(&self, uid: Option<u32>) {
        let mut all = self.all.lock().unwrap();
        let gone: Vec<_> = match uid {
            Some(uid) => all.remove(&uid).into_iter().collect(),
            None => all.drain().map(|(_, one)| one).collect(),
        };
        for one in &gone {
            one.stop.store(true, Ordering::SeqCst);
        }
        for one in gone {
            for thread in one.threads {
                let _ = thread.join();
            }
            for file in one.files {
                let _ = fs::remove_file(file);
            }
        }
    }

    /// What the root helper asks: `start 1000`, `stop 1000` or `stop *`.
    fn carry_out(&self, line: &str) -> Result<(), String> {
        let wrong = || "could not read the request".to_string();
        let (action, who) = line.trim().split_once(' ').ok_or_else(wrong)?;
        match (action, who, who.parse()) {
            ("start", _, Ok(uid)) => self.start(uid).map_err(|e| e.to_string())?,
            ("stop", _, Ok(uid)) => self.stop(Some(uid)),
            ("stop", "*", _) => self.stop(None),
            _ => return Err(wrong()),
        }
        Ok(())
    }

    fn listen_to_helper(&self, listener: &UnixListener) {
        for mut stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(defaults::SESSION_ANSWER_TIME));
            let mut line = String::new();
            let read = BufReader::new((&stream).take(100)).read_line(&mut line);
            let answer = match read.map_err(|e| e.to_string()) {
                Ok(_) => self.carry_out(&line),
                Err(error) => Err(error),
            };
            let _ = stream.write_all(answer.err().unwrap_or_default().as_bytes());
        }
    }
}

/// The helper's side: starts or stops the processes of a person. An empty answer is good.
pub fn ask(socket: &Path, action: &str, uid: Option<u32>) -> Result<(), String> {
    let who = uid.map_or("*".to_string(), |uid| uid.to_string());
    let talk = || {
        let mut stream = UnixStream::connect(socket)?;
        writeln!(stream, "{action} {who}")?;
        io::read_to_string(stream)
    };
    match talk() {
        Ok(answer) if answer.is_empty() => Ok(()),
        Ok(answer) => Err(answer),
        Err(error) => Err(format!("the container did not answer: {error}")),
    }
}

/// Keeps the web service running, until `stop` or until it ended five times within a minute.
/// `gone` is called each time that it ended.
fn keep_web(
    start: &Start,
    stop: &AtomicBool,
    rest: Duration,
    gone: impl Fn(),
) -> Result<(), String> {
    let mut ends: Vec<Instant> = Vec::new();
    loop {
        let mut child = start(Part::Web)
            .and_then(|mut command| command.spawn())
            .map_err(|e| format!("the web service did not start: {e}"))?;
        while !ended(&mut child) {
            if stop.load(Ordering::SeqCst) {
                end(&mut child, defaults::PART_ENDS_TIME);
                return Ok(());
            }
            thread::sleep(LOOK_EVERY);
        }
        gone();
        ends.retain(|at| at.elapsed() < Duration::from_secs(60));
        ends.push(Instant::now());
        if ends.len() == 5 {
            return Err(
                "the web service keeps ending; the reason should be in the lines above".into(),
            );
        }
        thread::sleep(rest);
    }
}

/// `mainlib container` runs everything. `mainlib container accounts` only copies the accounts.
pub fn run(args: &[String]) -> Result<(), String> {
    if !inside() {
        return Err("this is for the container, which docker compose starts".into());
    }
    umask(Mode::from_bits_truncate(0o077));
    let etc = Path::new("/etc");
    copy_accounts(outside(), etc)?;
    if args == ["accounts"] {
        return Ok(());
    }
    let service = User::from_name(defaults::SERVICE_NAME).ok().flatten();
    let owner = Some(service.ok_or("the web service has no user")?.uid.as_raw());
    let words = |e: io::Error| e.to_string();
    let people = Arc::new(People {
        folder: defaults::SESSION_FOLDER.into(),
        owner,
        start: Arc::new(|part| {
            if let Part::Session(uid) | Part::Act(uid) = part {
                make_home(uid)?;
            }
            command(part)
        }),
        all: Mutex::default(),
    });
    let helper = listen(Path::new(defaults::HELPER_SOCKET), owner).map_err(words)?;
    let watcher = listen(Path::new(defaults::WATCH_SOCKET), owner).map_err(words)?;
    let parts = listen(Path::new(defaults::PARTS_SOCKET), None).map_err(words)?;
    let limit = Some(defaults::HELPER_TIME);
    let start: Start = Arc::new(command);
    let (one, two) = (start.clone(), start.clone());
    thread::spawn(move || one_for_each(&helper, Part::Helper, 16, limit, &one));
    thread::spawn(move || one_for_each(&watcher, Part::Watch, 64, None, &two));
    let all = people.clone();
    thread::spawn(move || all.listen_to_helper(&parts));
    // A new password or person on the server works here within seconds.
    thread::spawn(move || {
        loop {
            thread::sleep(defaults::ACCOUNTS_EVERY);
            if let Err(error) = copy_accounts(outside(), etc) {
                eprintln!("mainlib: the accounts of the server are not up to date: {error}");
            }
        }
    });
    let stop = Arc::new(AtomicBool::new(false));
    stop_on_signal(stop.clone())?;
    let all = people.clone();
    let result = keep_web(&start, &stop, Duration::from_secs(2), || all.stop(None));
    people.stop(None);
    result
}

fn stop_on_signal(stop: Arc<AtomicBool>) -> Result<(), String> {
    use tokio::signal::unix::{SignalKind, signal};
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let mut asked = {
        let _in = runtime.enter();
        signal(SignalKind::terminate()).map_err(|e| e.to_string())?
    };
    thread::spawn(move || {
        runtime.block_on(asked.recv());
        stop.store(true, Ordering::SeqCst);
    });
    Ok(())
}

/// Makes the home of someone whose own is not mounted. Its name has their number, so nobody gets
/// the folder of someone who had the same name before.
fn make_home(uid: u32) -> io::Result<()> {
    let person = User::from_uid(Uid::from_raw(uid))?;
    match person.filter(|person| person.dir.starts_with(HOMES)) {
        Some(person) => own_folder(&person.dir, uid, person.gid.as_raw()),
        None => Ok(()),
    }
}

/// Also finishes one that was only half made.
fn own_folder(folder: &Path, uid: u32, gid: u32) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    if fs::metadata(folder)?.uid() != uid || uid == 0 {
        fs::set_permissions(folder, fs::Permissions::from_mode(0o700))?;
        chown(folder, Some(uid), Some(gid))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;
    use crate::testing::temp_dir;

    const OWN: &str = "mainlib:x:60900:60900::/nonexistent:/usr/sbin/nologin";

    fn sh(script: String) -> Start {
        Arc::new(move |_| {
            let mut command = Command::new("sh");
            command.args(["-c", &script]);
            Ok(command)
        })
    }

    fn lines(file: &Path) -> usize {
        fs::read_to_string(file).unwrap_or_default().lines().count()
    }

    fn wait_for(what: impl Fn() -> bool) {
        let began = Instant::now();
        while !what() {
            assert!(began.elapsed() < Duration::from_secs(10), "it never came");
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn paths_have_the_names_that_the_server_gives_them() {
        let host = Path::new("/host");
        assert_eq!(path_outside("/host", host).as_deref(), Some("/"));
        assert_eq!(path_outside("/host/srv", host).as_deref(), Some("/srv"));
        assert_eq!(path_outside("/hostile", host), None);
        assert_eq!(
            path_outside("/srv", Path::new("/")).as_deref(),
            Some("/srv")
        );
        assert_eq!(path_inside("/srv", host), Path::new("/host/srv"));
        assert_eq!(path_inside("/", Path::new("/")), Path::new("/"));
        // The tests do not run in the image
        assert!(!inside());
        assert_eq!(outside(), Path::new("/"));
        assert!(run(&[]).unwrap_err().contains("docker compose"));
    }

    #[test]
    fn what_cannot_be_seen_says_so_only_where_the_server_has_it() {
        let server = temp_dir();
        fs::create_dir_all(server.join("var/lib/dpkg")).unwrap();
        fs::write(server.join("var/lib/dpkg/status"), "").unwrap();
        let mut all = crate::sources::all(Path::new("/"));
        all.extend(crate::runs::all(&server, &server, &server, || false));
        let count = all.len();
        replace_unseen(&mut all, &server);
        assert_eq!(all.len(), count, "each takes the place of one");
        let mut last = all.split_off(count - 4);
        let names: Vec<_> = last.iter().map(|one| one.name()).collect();
        assert_eq!(names, ["updates", "shares", "vms", "ups"]);
        assert!(!all.iter().any(|one| names.contains(&one.name())));
        assert_eq!(last[0].read(), Err(UNSEEN.into()));
        for one in &mut last[1..] {
            assert_eq!(one.read(), Ok(Reading::Absent));
        }
        assert!(last[0].metrics().is_empty());
        assert_eq!(last[3].metrics(), ["upsb", "upsl"]);
        assert_eq!(last[0].every(), defaults::UPDATES_EVERY);
    }

    #[test]
    fn people_get_a_home_and_a_shell_that_are_here() {
        let server = "root:x:0:0:root:/root:/bin/bash\n+nis::::::\n\n\
            alex:x:1000:1000:A:/home/alex:/usr/bin/fish\n\
            kim:x:1001:1001::/srv/kim:/bin/sh\n\
            www:x:33:33::/var/www:/usr/bin/nologin\n";
        let found = people(
            server,
            OWN,
            |home| home == "/home/alex",
            |shell| shell == "/bin/sh",
        );
        let expected = "root:x:0:0:root:/var/lib/mainlib-people/root-0:/bin/bash\n\
            alex:x:1000:1000:A:/home/alex:/bin/bash\n\
            kim:x:1001:1001::/var/lib/mainlib-people/kim-1001:/bin/sh\n\
            www:x:33:33::/var/lib/mainlib-people/www-33:/usr/bin/nologin\n\
            mainlib:x:60900:60900::/var/lib/mainlib-people/mainlib-60900:/usr/sbin/nologin\n";
        assert_eq!(found, expected);
        // The server's own user of that name counts, if the dashboard was installed there before
        let groups = "mainlib:x:990:\ndocker:x:999:alex\n";
        assert_eq!(with_service(groups, "mainlib:x:60900:"), groups);
        assert!(!is_mounted("/"));
        assert!(!is_mounted("/no/such/folder"));
        assert!(is_mounted("/proc"));
    }

    #[test]
    fn accounts_are_copied_and_passwords_stay_closed() {
        let (server, etc) = (temp_dir(), temp_dir());
        fs::create_dir(server.join("etc")).unwrap();
        let give = |file: &str, text: &str| fs::write(server.join("etc").join(file), text).unwrap();
        assert!(
            copy_accounts(&server, &etc)
                .unwrap_err()
                .contains("etc/passwd")
        );
        give("passwd", "alex:x:1000:1000::/proc:/bin/sh\n");
        give("group", "alex:x:1000:\n");
        give("shadow", "alex:first:::::::\n");
        copy_accounts(&server, &etc).unwrap();
        let has = |file: &str, text: &str| {
            assert_eq!(fs::read_to_string(etc.join(file)).unwrap(), text);
        };
        has(
            "passwd",
            "alex:x:1000:1000::/proc:/bin/sh\nmainlib:x:60900:60900::/var/lib/mainlib-people/mainlib-60900:/usr/sbin/nologin\n",
        );
        has("group", "alex:x:1000:\nmainlib:x:60900:\n");
        has("shadow", "alex:first:::::::\nmainlib:!:::::::\n");
        let mode = |file: &str| fs::metadata(etc.join(file)).unwrap().mode() & 0o777;
        assert_eq!((mode("passwd"), mode("shadow")), (0o644, 0o600));
        fs::write(
            server.join("etc/passwd"),
            b"alex:x:1000:1000:M\xfcller:/proc:/bin/sh\n",
        )
        .unwrap();
        copy_accounts(&server, &etc).unwrap();
        let odd = fs::read_to_string(etc.join("passwd")).unwrap();
        assert!(odd.starts_with("alex:x:1000:1000:M\u{fffd}ller:/proc:/bin/sh\n"));
        // The same again leaves the files alone, and a new password arrives
        let number = |file: &str| fs::metadata(etc.join(file)).unwrap().ino();
        let before = (number("passwd"), number("shadow"));
        give("shadow", "alex:second:::::::\n");
        copy_accounts(&server, &etc).unwrap();
        has("shadow", "alex:second:::::::\nmainlib:!:::::::\n");
        assert_eq!(number("passwd"), before.0);
        assert_ne!(number("shadow"), before.1);
    }

    #[test]
    fn each_part_gets_no_more_rights_than_its_unit() {
        let gid = |uid| (uid == 1000).then_some(100);
        let of = |part| words(part, gid).map(|words| words.join(" "));
        let none = "--no-new-privs --inh-caps=-all --bounding-set=-all /usr/local/bin/mainlib";
        let web = format!("setpriv --reuid mainlib --regid mainlib --clear-groups {none} web");
        assert_eq!(of(Part::Web), Some(web));
        let person = "setpriv --reuid 1000 --regid 100 --init-groups";
        assert_eq!(
            of(Part::Session(1000)),
            Some(format!("{person} {none} session"))
        );
        assert_eq!(
            of(Part::Act(1000)),
            Some(format!(
                "sh -c umask 022; exec \"$@\" sh {person} /usr/local/bin/mainlib act"
            ))
        );
        assert_eq!(of(Part::Helper).unwrap(), "/usr/local/bin/mainlib helper");
        assert_eq!(
            of(Part::Watch).unwrap(),
            "setpriv --no-new-privs /usr/local/bin/mainlib watch"
        );
        assert_eq!(of(Part::Act(7)), None, "nobody has this number");
        assert!(command(Part::Session(4_000_000_000)).is_err());
        assert_eq!(command(Part::Helper).unwrap().get_program(), PROGRAM);
    }

    #[test]
    fn each_connection_gets_a_program_of_its_own() {
        let file = temp_dir().join("run/helper.sock");
        let listener = listen(&file, None).unwrap();
        assert_eq!(fs::metadata(&file).unwrap().mode() & 0o777, 0o600);
        assert_eq!(
            fs::metadata(file.parent().unwrap()).unwrap().mode() & 0o777,
            0o755
        );
        let start = sh("read line; echo \"got $line\"; [ $line = stay ] && exec sleep 30".into());
        thread::spawn(move || {
            one_for_each(
                &listener,
                Part::Helper,
                1,
                Some(Duration::from_secs(1)),
                &start,
            )
        });
        let ask = |line: &str| {
            let mut stream = UnixStream::connect(&file).unwrap();
            let _ = writeln!(stream, "{line}");
            let mut answer = String::new();
            let _ = stream.read_to_string(&mut answer);
            answer
        };
        assert_eq!(ask("a"), "got a\n");
        wait_for(|| ask("b") == "got b\n");
        thread::sleep(Duration::from_millis(200));
        // One that does not end is made to, and nobody else gets in before that
        let began = Instant::now();
        thread::scope(|scope| {
            let long = scope.spawn(|| ask("stay"));
            thread::sleep(Duration::from_millis(300));
            assert_eq!(ask("c"), "");
            assert_eq!(long.join().unwrap(), "got stay\n");
        });
        let took = began.elapsed();
        assert!(
            took >= Duration::from_secs(1) && took < Duration::from_secs(10),
            "{took:?}"
        );
        wait_for(|| ask("d") == "got d\n");
    }

    #[test]
    fn a_person_has_processes_from_sign_in_to_sign_out() {
        let dir = temp_dir();
        let log = dir.join("log");
        let people = Arc::new(People {
            folder: dir.join("people"),
            owner: None,
            start: sh(format!("echo x >>{}; exec sleep 30", log.display())),
            all: Mutex::default(),
        });
        let parts = dir.join("parts.sock");
        let listener = listen(&parts, None).unwrap();
        let all = people.clone();
        thread::spawn(move || all.listen_to_helper(&listener));

        ask(&parts, "start", Some(7)).unwrap();
        ask(&parts, "start", Some(7)).unwrap();
        ask(&parts, "start", Some(8)).unwrap();
        let session = dir.join("people/7.sock");
        let act = dir.join("people/7-act.sock");
        assert!(act.exists());
        thread::sleep(Duration::from_millis(300));
        assert_eq!(lines(&log), 0, "nothing runs before someone asks");
        let _open = UnixStream::connect(&session).unwrap();
        wait_for(|| lines(&log) == 1);
        let _open = UnixStream::connect(&session).unwrap();
        thread::sleep(Duration::from_millis(300));
        assert_eq!(lines(&log), 1, "one process answers all");
        let began = Instant::now();
        ask(&parts, "stop", Some(7)).unwrap();
        assert!(
            began.elapsed() < Duration::from_secs(3),
            "it did not wait for the program"
        );
        assert!(!session.exists() && !act.exists());
        assert!(dir.join("people/8.sock").exists(), "others stay signed in");
        ask(&parts, "stop", None).unwrap();
        assert!(!dir.join("people/8.sock").exists());

        for wrong in ["", "start", "start *", "dance 7"] {
            assert_eq!(
                people.carry_out(wrong).unwrap_err(),
                "could not read the request"
            );
        }
        assert!(
            ask(&parts, "dance", Some(7))
                .unwrap_err()
                .contains("could not read")
        );
        assert!(
            ask(&dir.join("none"), "stop", None)
                .unwrap_err()
                .contains("did not answer")
        );
    }

    #[test]
    fn a_process_that_ended_starts_again_when_asked() {
        let dir = temp_dir();
        let log = dir.join("log");
        let file = dir.join("one.sock");
        let listener = listen(&file, None).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let start = sh(format!("echo x >>{}", log.display()));
        let stopping = stop.clone();
        let thread =
            thread::spawn(move || when_asked(&listener, Part::Session(7), &stopping, &start));
        let _open = UnixStream::connect(&file).unwrap();
        thread::sleep(Duration::from_millis(1200));
        let times = lines(&log);
        assert!(
            (2..=4).contains(&times),
            "it failed {times} times within a second"
        );
        stop.store(true, Ordering::SeqCst);
        thread.join().unwrap();
    }

    #[test]
    fn a_process_that_runs_is_left_alone_until_the_person_leaves() {
        let dir = temp_dir();
        let log = dir.join("log");
        let file = dir.join("one.sock");
        let listener = listen(&file, None).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let start = sh(format!("echo x >>{}; exec sleep 33", log.display()));
        let stopping = stop.clone();
        let thread =
            thread::spawn(move || when_asked(&listener, Part::Session(7), &stopping, &start));
        let _open = UnixStream::connect(&file).unwrap();
        wait_for(|| log.exists());
        // Long enough for a second one, if the first did not stay
        thread::sleep(Duration::from_millis(1500));
        assert_eq!(lines(&log), 1);
        let asked = Instant::now();
        stop.store(true, Ordering::SeqCst);
        thread.join().unwrap();
        assert!(asked.elapsed() < Duration::from_secs(2), "it ends at once");
        assert_eq!(lines(&log), 1);
    }

    #[test]
    fn the_web_service_starts_again_but_not_for_ever() {
        let log = temp_dir().join("log");
        let count = AtomicUsize::new(0);
        let gone = || _ = count.fetch_add(1, Ordering::SeqCst);
        let start = sh(format!("echo x >>{}", log.display()));
        let stop = AtomicBool::new(false);
        let error = keep_web(&start, &stop, Duration::ZERO, gone).unwrap_err();
        assert!(error.contains("keeps ending"));
        assert_eq!((lines(&log), count.load(Ordering::SeqCst)), (5, 5));

        let (send, done) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        thread::spawn(move || {
            let start = sh("exec sleep 30".into());
            let result = keep_web(&start, &stopping, Duration::ZERO, || {});
            send.send(result).unwrap();
        });
        assert!(
            done.recv_timeout(Duration::from_millis(300)).is_err(),
            "it runs"
        );
        stop.store(true, Ordering::SeqCst);
        assert_eq!(done.recv_timeout(Duration::from_secs(5)).unwrap(), Ok(()));
    }

    #[test]
    fn a_program_that_will_not_end_is_made_to() {
        let mut child = Command::new("sh")
            .args([
                "-c",
                "trap '' TERM; echo ready; while :; do sleep 0.1; done",
            ])
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut ready = [0; 5];
        child.stdout.take().unwrap().read_exact(&mut ready).unwrap();
        assert!(!ended(&mut child));
        let began = Instant::now();
        end(&mut child, Duration::from_millis(300));
        assert!(began.elapsed() >= Duration::from_millis(300));
        assert!(ended(&mut child));
    }

    #[test]
    fn what_a_program_started_ends_with_it() {
        let file = temp_dir().join("numbers");
        let script = format!(
            "(trap '' TERM; sh -c 'echo $PPID $$ >{0}.new; mv {0}.new {0}; sleep 31'; sleep 32) & wait",
            file.display()
        );
        let mut child = Command::new("sh").args(["-c", &script]).spawn().unwrap();
        wait_for(|| file.exists());
        let numbers = fs::read_to_string(&file).unwrap();
        let numbers: Vec<u32> = numbers
            .split_whitespace()
            .map(|n| n.parse().unwrap())
            .collect();
        let runs =
            |number: &u32| processes::stat(&folder_of(*number)).is_some_and(|stat| !stat.is_over());
        assert!(numbers.len() == 2 && numbers.iter().all(runs));
        let own = started_by(child.id());
        assert!(
            numbers
                .iter()
                .all(|number| own.iter().any(|one| one.0 == *number))
        );
        let others = [child.id(), std::process::id(), 1];
        assert!(own.iter().all(|one| !others.contains(&one.0)));
        end(&mut child, Duration::from_millis(300));
        wait_for(|| !numbers.iter().any(runs));
    }

    #[test]
    fn a_home_is_closed_to_others() {
        let folder = temp_dir().join("people/kim-1001");
        let (uid, gid) = (
            nix::unistd::geteuid().as_raw(),
            nix::unistd::getegid().as_raw(),
        );
        own_folder(&folder, uid, gid).unwrap();
        assert!(folder.is_dir());
        if uid == 0 {
            assert_eq!(fs::metadata(&folder).unwrap().mode() & 0o777, 0o700);
            // One that was left half made gets its owner
            own_folder(&folder, 1001, 1002).unwrap();
            let about = fs::metadata(&folder).unwrap();
            assert_eq!((about.uid(), about.gid()), (1001, 1002));
        }
        assert!(make_home(uid).is_ok(), "whose home is here keeps it");
    }
}

//! Sending commits to GitHub, or to another place that speaks git, and fetching them from there.
//!
//! The person's key stays outside the box, and the project's own git folder is never used outside:
//! its settings could start programs. So commits travel as one file (a git bundle) between the box
//! and a bare repository that only this program writes. From there the person's own git sends them,
//! after they saw what will be sent. Claude and agents can't do any of this.

use std::{
    fs,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    thread,
};

use plugin_kit::Refusal;
use serde::Serialize;
use serde_json::{Value, json};

use crate::{
    boxes::{Boxes, Done},
    chat::line,
    settings::{LARGEST_PACK, SHORT, TO_SYNC},
    uploads::base64,
};

/// The ways that lead outside. The tests have no network, only folders.
const PROTOCOLS: &str = if cfg!(test) { "file" } else { "https:ssh" };
/// Ends a connection that went silent, and never waits for someone to type.
const SSH: &str = "core.sshCommand=ssh -o BatchMode=yes -o ConnectTimeout=30 -o ServerAliveInterval=15 -o ServerAliveCountMax=4";
/// Most commits and files that are listed.
const MOST: usize = 200;
/// How much of a pack goes into the box at once, before it becomes letters.
const PIECE: usize = 3_000_000;

/// What the page shows about sending and fetching.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Sync {
    /// `compare`, `send` or `fetch` while it runs.
    pub busy: &'static str,
    pub failed: Option<String>,
    /// What there is to send and to get, until something changes.
    pub ready: Option<Ready>,
    /// How the last one ended: `sent`, `new`, `same` or `both`.
    pub done: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Ready {
    pub address: String,
    pub branch: String,
    /// The newest commit in the box. Exactly this one is sent.
    pub head: String,
    pub send: Vec<Commit>,
    pub get: Vec<Commit>,
    /// The files that the commits to send change.
    pub files: Vec<String>,
    /// The other side does not have this branch yet.
    pub is_new: bool,
    /// Files that start programs on GitHub are among them.
    pub workflows: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Commit {
    pub id: String,
    pub by: String,
    pub text: String,
}

/// A clean address, or why it is none. It becomes a word on git's command line.
pub fn address(text: &str) -> Result<String, Refusal> {
    let wrong = || {
        Refusal::new("That is not the address of a repository.")
            .field("address")
            .hint(
                "It looks like https://github.com/NAME/PROJECT or git@github.com:NAME/PROJECT.git",
            )
    };
    let text = text.trim();
    let (user, host, path) = if let Some(rest) = text.strip_prefix("https://") {
        let (host, path) = rest.split_once('/').ok_or_else(wrong)?;
        if host.contains('@') {
            return Err(
                Refusal::new("There is a name or a password in this address.")
                    .field("address")
                    .hint("Leave out everything up to the @. Your server signs in by itself."),
            );
        }
        ("", host, path)
    } else if let Some(rest) = text.strip_prefix("ssh://") {
        let (host, path) = rest.split_once('/').ok_or_else(wrong)?;
        let (user, host) = host.split_once('@').unwrap_or(("git", host));
        (user, host, path)
    } else {
        let (host, path) = text.split_once(':').ok_or_else(wrong)?;
        let (user, host) = host.split_once('@').ok_or_else(wrong)?;
        (user, host, path)
    };
    let (name, port) = host.split_once(':').unwrap_or((host, "1"));
    let all = |text: &str, others: &str| {
        text.chars()
            .all(|c| c.is_ascii_alphanumeric() || others.contains(c))
    };
    let good = all(user, "-_.")
        && !user.starts_with('-')
        && !name.is_empty()
        && all(name, "-.")
        && !name.starts_with(['-', '.'])
        && port.parse::<u16>().is_ok()
        && all(path, "-_.~/")
        && path.chars().any(|c| c.is_ascii_alphanumeric())
        && !path.starts_with('-')
        && !path.split('/').any(|part| part == "..")
        && text.len() <= 300;
    match good {
        true => Ok(text.trim_end_matches('/').into()),
        false => Err(wrong()),
    }
}

/// Whether it can be the name of a branch on a command line.
fn is_branch(name: &str) -> bool {
    let good = |c: char| c.is_ascii_alphanumeric() || "-_./+#".contains(c);
    let part = |part: &str| {
        !part.is_empty()
            && !part.starts_with(['.', '-'])
            && !part.ends_with('.')
            && !part.ends_with(".lock")
    };
    (1..=200).contains(&name.len())
        && name.chars().all(good)
        && !name.contains("..")
        && name.split('/').all(part)
}

/// git's own words are for people who know git.
fn in_words(why: &str) -> String {
    let has = |words: &[&str]| words.iter().any(|word| why.contains(word));
    if has(&[
        "could not read Username",
        "Authentication failed",
        "Permission denied",
        "terminal prompts disabled",
    ]) {
        return "This server is not signed in there. For GitHub, type in a terminal on the server: gh auth login \
                Then: gh auth setup-git"
            .into();
    }
    if has(&["Host key verification failed"]) {
        return "This server has never reached that address with ssh. Type once in a terminal on the server: ssh -T \
                followed by the part of the address before the colon, and say yes."
            .into();
    }
    if has(&[
        "not found",
        "does not appear to be a git repository",
        "does not exist",
    ]) {
        return "There is no such repository, or this server may not see it.".into();
    }
    if has(&["non-fast-forward", "fetch first"]) {
        return "The other side has new commits. Get them first.".into();
    }
    if has(&["refusing to allow", "protected branch", "GH006", "GH013"]) {
        return format!("The other side does not allow this. It says: {why}");
    }
    why.to_string()
}

/// A repository between the box and the other side.
struct Between<'a> {
    boxes: &'a Boxes,
    folder: std::path::PathBuf,
}

impl Between<'_> {
    fn run(&self, protocols: &str, args: &[&str]) -> Result<String, String> {
        let boxes = self.boxes;
        // Slow is fine, but not when nothing comes any more
        let slow = ["-c", "http.lowSpeedLimit=100", "-c", "http.lowSpeedTime=60"];
        let mut all = slow.to_vec();
        // The same for ssh, unless the person has a command of their own for it
        if protocols == PROTOCOLS
            && boxes
                .git(&self.folder, &["config", "core.sshCommand"])
                .is_err()
        {
            all.extend(["-c", SSH]);
        }
        all.extend(args);
        boxes.outside().git(
            &boxes.files.home,
            &self.folder,
            protocols,
            &all,
            TO_SYNC * 3,
        )
    }

    fn git(&self, args: &[&str]) -> Result<String, String> {
        self.run("none", args)
    }

    /// Talks to the other side.
    fn far(&self, args: &[&str]) -> Result<String, String> {
        self.run(PROTOCOLS, args).map_err(|why| in_words(&why))
    }

    fn commit(&self, name: &str) -> Option<String> {
        let name = format!("{name}^{{commit}}");
        let found = self
            .git(&["rev-parse", "--verify", "--quiet", &name])
            .ok()?;
        Some(found.trim().to_string())
    }

    /// Fetches a branch, or says that there is none. Then the usual branch is what it is compared with.
    fn look(&self, address: &str, branch: &str) -> Result<bool, String> {
        let full = format!("refs/heads/{branch}");
        let there = self.far(&["ls-remote", "--quiet", address, "HEAD", &full])?;
        let has = |name: &str| {
            there
                .lines()
                .any(|line| line.split_once('\t').is_some_and(|(_, one)| one == name))
        };
        for (name, to) in [
            (full.as_str(), "refs/far/branch"),
            ("HEAD", "refs/far/usual"),
        ] {
            if has(name) {
                let map = format!("+{name}:{to}");
                self.far(&[
                    "fetch",
                    "--quiet",
                    "--no-tags",
                    "--no-write-fetch-head",
                    address,
                    &map,
                ])?;
            } else {
                let _ = self.git(&["update-ref", "-d", to]);
            }
        }
        Ok(has(&full))
    }

    fn commits(&self, from: &str, without: &[&str]) -> Result<Vec<Commit>, String> {
        let most = MOST.to_string();
        let mut args = vec![
            "log",
            "-n",
            &most,
            "--format=%h%x1f%an%x1f%s",
            from,
            "--not",
        ];
        args.extend(without);
        let said = self.git(&args)?;
        let all = said.lines().filter_map(|one| {
            let mut parts = one.splitn(3, '\x1f');
            Some(Commit {
                id: parts.next()?.into(),
                by: line(parts.next()?, 100),
                text: line(parts.next()?, 300),
            })
        });
        Ok(all.collect())
    }
}

/// Bytes that came as letters (base64).
fn decode(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(text.len() / 4 * 3);
    for four in text.trim_end_matches('=').as_bytes().chunks(4) {
        let mut all = 0;
        for n in 0..4 {
            let value = match four.get(n) {
                None => 0,
                Some(b @ b'A'..=b'Z') => b - b'A',
                Some(b @ b'a'..=b'z') => b - b'a' + 26,
                Some(b @ b'0'..=b'9') => b - b'0' + 52,
                Some(b'+') => 62,
                Some(b'/') => 63,
                _ => return None,
            };
            all = all << 6 | u32::from(value);
        }
        // The first of its bytes would be nothing
        bytes.extend(&all.to_be_bytes()[1..four.len()]);
    }
    Some(bytes)
}

type Outcome = Result<Sync, String>;

fn said(refusal: Refusal) -> String {
    refusal.error
}

impl Boxes {
    /// Where the commits of a project go to and come from.
    pub fn set_remote(&self, id: &str, text: &str) -> Done {
        let clean = match text.trim().is_empty() {
            true => String::new(),
            false => address(text)?,
        };
        let mut state = self.state();
        if state
            .syncs
            .get(id)
            .is_some_and(|sync| !sync.busy.is_empty())
        {
            return Err(busy());
        }
        let project = state.project(id)?;
        project.remote.clone_from(&clean);
        self.save(project);
        state.syncs.remove(id);
        self.tell(&state, id);
        Ok(json!({ "address": clean }))
    }

    /// What the project itself says about where it came from. The person has to agree to it.
    pub fn remote_in_project(self: &Arc<Self>, id: &str) -> Done {
        let mut place = self.desk(id, &json!({ "do": "where" }), SHORT)?;
        let found = address(place["origin"].as_str().unwrap_or_default()).unwrap_or_default();
        place["origin"] = json!(found);
        Ok(place)
    }

    fn between(&self, id: &str) -> Result<Between<'_>, String> {
        let folder = self.files.git(id);
        if !folder.join("HEAD").exists() {
            fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
            self.git(&folder, &["init", "--quiet", "--bare"])?;
        }
        Ok(Between {
            boxes: self,
            folder,
        })
    }

    /// Runs one of the three in a thread, and tells the page before and after.
    fn sync(
        self: &Arc<Self>,
        id: &str,
        kind: &'static str,
        work: impl FnOnce(&Arc<Self>, &str, Option<Ready>, &str) -> Outcome + Send + 'static,
    ) -> Done {
        let (ready, address) = {
            let mut state = self.state();
            self.is_ready(&state)?;
            let address = state.project(id)?.remote.clone();
            if address.is_empty() {
                return Err(Refusal::new("Say first where the commits go to.").field("address"));
            }
            let sync = state.syncs.entry(id.into()).or_default();
            if !sync.busy.is_empty() {
                return Err(busy());
            }
            let ready = sync.ready.clone();
            (sync.busy, sync.failed, sync.done) = (kind, None, None);
            self.tell(&state, id);
            (ready, address)
        };
        let (this, id) = (self.clone(), id.to_string());
        thread::spawn(move || {
            let done = work(&this, &id, ready, &address).unwrap_or_else(|why| Sync {
                failed: Some(line(&why, 1000)),
                ..Sync::default()
            });
            let mut state = this.state();
            if let Some(sync) = state.syncs.get_mut(&id) {
                *sync = done;
            }
            this.tell(&state, &id);
        });
        Ok(json!({}))
    }

    /// Looks what there is to send and to get.
    pub fn compare(self: &Arc<Self>, id: &str) -> Done {
        self.sync(id, "compare", |this, id, _, address| {
            Ok(Sync {
                ready: Some(this.compare_now(id, address)?),
                ..Sync::default()
            })
        })
    }

    fn compare_now(self: &Arc<Self>, id: &str, address: &str) -> Result<Ready, String> {
        let ask = |request: Value| self.desk(id, &request, TO_SYNC).map_err(said);
        let place = ask(json!({ "do": "where" }))?;
        let branch = place["branch"].as_str().unwrap_or_default().to_string();
        if !is_branch(&branch) {
            return Err("The project is on no branch that can be sent. Ask Claude to go to one, such as main.".into());
        }
        let between = self.between(id)?;
        let is_new = !between.look(address, &branch)?;
        let far = [
            between.commit("refs/far/branch"),
            between.commit("refs/far/usual"),
        ];
        let known: Vec<&str> = far.iter().flatten().map(String::as_str).collect();

        let packed = ask(json!({ "do": "pack", "known": known }))?;
        let size = packed["size"].as_u64().unwrap_or_default();
        let head = packed["head"].as_str().unwrap_or_default();
        if !(40..=64).contains(&head.len()) || !head.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("The answer from the box could not be read.".into());
        }
        if size > LARGEST_PACK {
            return Err("These commits are too large to be sent from here.".into());
        }
        if size > 0 {
            let file = between.folder.join("out.bundle");
            self.unpack(id, size, &file)?;
            let path = file.to_string_lossy();
            // Everything in it is checked, because it comes from the box
            let check = [
                "-c",
                "fetch.fsckObjects=true",
                "fetch",
                "--quiet",
                "--no-tags",
                "--no-write-fetch-head",
            ];
            let args: Vec<&str> = check
                .into_iter()
                .chain([path.as_ref(), "+HEAD:refs/box/out"])
                .collect();
            let taken = between.run("file", &args);
            let _ = fs::remove_file(&file);
            taken?;
        } else {
            between.git(&["update-ref", "refs/box/out", head])?;
        }
        // What arrived counts, not what the box says
        let head = between
            .commit("refs/box/out")
            .ok_or("The commits did not arrive.")?;
        let send = between.commits(&head, &known)?;
        let get = match far[0].as_deref() {
            Some(far) => between.commits(far, &[&head])?,
            None => Vec::new(),
        };
        let base = far.iter().flatten().next();
        let since = base.and_then(|base| between.git(&["merge-base", base, &head]).ok());
        let since = since.map_or(
            "4b825dc642cb6eb9a060e54bf8d69288fbee4904".to_string(),
            |one| one.trim().into(),
        );
        // The empty tree is known to git, but not always there
        let _ = between.git(&["hash-object", "-t", "tree", "-w", "/dev/null"]);
        let names = between.git(&["diff", "--name-only", "-z", "--no-renames", &since, &head])?;
        let names = || names.split('\0').filter(|name| !name.is_empty());
        Ok(Ready {
            address: address.into(),
            branch,
            workflows: names().any(|name| name.starts_with(".github/")),
            files: names().take(MOST).map(|name| line(name, 300)).collect(),
            head,
            send,
            get,
            is_new,
        })
    }

    /// Brings a pack out of the box, part by part.
    fn unpack(self: &Arc<Self>, id: &str, size: u64, file: &Path) -> Result<(), String> {
        let mut out = fs::File::create(file).map_err(|e| e.to_string())?;
        let mut at = 0;
        while at < size {
            let part = self
                .desk(id, &json!({ "do": "packed", "at": at }), TO_SYNC)
                .map_err(said)?;
            let part = decode(part["data"].as_str().unwrap_or_default());
            let part = part
                .filter(|part| !part.is_empty())
                .ok_or("The commits did not arrive.")?;
            at += part.len() as u64;
            std::io::Write::write_all(&mut out, &part).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Sends exactly what the person saw. `to` is another name for the branch, if they gave one.
    pub fn send(self: &Arc<Self>, id: &str, head: &str, to: &str) -> Done {
        let seen = self
            .state()
            .syncs
            .get(id)
            .and_then(|sync| sync.ready.clone());
        let seen = seen.filter(|ready| ready.head == head && !head.is_empty());
        let seen = seen.ok_or_else(|| Refusal::new("Look first what will be sent.").code("old"))?;
        let to = if to.is_empty() {
            seen.branch.clone()
        } else {
            to.to_string()
        };
        if !is_branch(&to) {
            return Err(Refusal::new("A branch can't have this name.").field("to"));
        }
        if to == seen.branch && !seen.get.is_empty() {
            return Err(Refusal::new("The other side has new commits.").hint("Get them first."));
        }
        self.sync(id, "send", move |this, id, _, address| {
            if address != seen.address {
                return Err("The address has changed. Look again what will be sent.".into());
            }
            let between = this.between(id)?;
            // Never with force: git refuses when something would be lost there
            let map = format!("{}:refs/heads/{to}", seen.head);
            between.far(&["push", "--quiet", address, &map])?;
            let news = json!({ "do": "sent", "branch": to, "head": seen.head });
            let _ = this.desk(id, &news, SHORT);
            Ok(Sync {
                done: Some("sent".into()),
                ..Sync::default()
            })
        })
    }

    /// Takes in the new commits of the other side, if Claude has made none of its own meanwhile.
    pub fn fetch(self: &Arc<Self>, id: &str) -> Done {
        self.sync(id, "fetch", |this, id, ready, address| {
            let ready = match ready.filter(|ready| ready.address == address) {
                Some(ready) => ready,
                None => this.compare_now(id, address)?,
            };
            if ready.is_new {
                return Err("The other side does not have this branch yet.".into());
            }
            let state = this.bring_in(id, &ready.branch, Some(&ready.head), false)?;
            Ok(Sync {
                done: Some(state),
                ..Sync::default()
            })
        })
    }

    /// Puts the branch that was fetched into the box. `head` is a commit that it has already.
    fn bring_in(
        self: &Arc<Self>,
        id: &str,
        branch: &str,
        head: Option<&str>,
        first: bool,
    ) -> Result<String, String> {
        let between = self.between(id)?;
        between.git(&["update-ref", "refs/box/in", "refs/far/branch"])?;
        let file = between.folder.join("in.bundle");
        let path = file.to_string_lossy().into_owned();
        let without = head.map(|head| format!("^{head}"));
        let mut args = vec!["bundle", "create", "--quiet", &path, "refs/box/in"];
        args.extend(without.as_deref());
        let new = between.commits("refs/box/in", &head.into_iter().collect::<Vec<_>>())?;
        // A name of its own, so that what is left of one that failed is not in the way
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let item = format!("in{}", NEXT.fetch_add(1, Ordering::Relaxed));
        if !new.is_empty() {
            between.git(&args)?;
            let sent = self.pack_in(id, &item, &file);
            let _ = fs::remove_file(&file);
            sent?;
        }
        let request = json!({ "do": "take", "item": item, "branch": branch, "first": first });
        let mut taken = self.desk(id, &request, TO_SYNC).map_err(said)?;
        Ok(taken["state"].take().as_str().unwrap_or("same").to_string())
    }

    fn pack_in(self: &Arc<Self>, id: &str, item: &str, file: &Path) -> Result<(), String> {
        let mut from = fs::File::open(file).map_err(|e| e.to_string())?;
        if from.metadata().map_err(|e| e.to_string())?.len() > LARGEST_PACK {
            return Err("The other side holds more than can be brought into a box.".into());
        }
        let mut at = 0;
        loop {
            let mut part = Vec::new();
            let mut some = std::io::Read::take(&mut from, PIECE as u64);
            std::io::Read::read_to_end(&mut some, &mut part).map_err(|e| e.to_string())?;
            if part.is_empty() {
                return Ok(());
            }
            let request = json!({ "do": "part", "item": item, "at": at, "data": base64(&part) });
            self.desk(id, &request, TO_SYNC).map_err(said)?;
            at += part.len();
        }
    }

    /// Makes a new project: an empty folder that keeps versions, or a copy of what is at an address.
    pub fn new_project(self: &Arc<Self>, name: &str, from: &str) -> Done {
        let from = match from.trim().is_empty() {
            true => String::new(),
            false => address(from)?,
        };
        if from.is_empty() {
            let path = self.new_folder(name)?;
            let made = self.make_project(&path, "main", "");
            self.making.lock().remove(&path);
            return made;
        }
        self.is_ready(&self.state())?;
        self.begin_work("copy")?;
        // First, so that a wrong name is heard of right away
        let path = match self.new_folder(name) {
            Ok(path) => path,
            Err(refusal) => {
                self.end_work(Ok(()));
                return Err(refusal);
            }
        };
        let this = self.clone();
        thread::spawn(move || {
            let result = this.copy_project(&path, &from);
            // Goes only when it is still empty
            let _ = fs::remove_dir(&path);
            this.making.lock().remove(&path);
            this.end_work(result);
        });
        Ok(json!({}))
    }

    /// Makes the empty folder of a new project one that git knows, and puts it on the list.
    fn make_project(&self, path: &Path, branch: &str, from: &str) -> Done {
        let words = |why: String| Refusal::new(format!("The project could not be made: {why}"));
        let start = format!("--initial-branch={branch}");
        let mut made = self.git(path, &["init", "--quiet", &start]);
        if made.is_ok() && !from.is_empty() {
            made = self.git(path, &["remote", "add", "origin", from]);
        }
        let added = made
            .map_err(words)
            .and_then(|_| self.add_folder(path.to_path_buf()));
        if added.is_err() {
            // Nobody has seen it yet, and there is nothing in it but what was just made
            let _ = fs::remove_dir_all(path);
        }
        added
    }

    fn copy_project(self: &Arc<Self>, path: &Path, from: &str) -> Result<(), String> {
        // First everything that can go wrong with the address, while the folder is empty
        let waiting = Between {
            boxes: self,
            folder: self.files.git(".new"),
        };
        let _ = fs::remove_dir_all(&waiting.folder);
        fs::create_dir_all(&waiting.folder).map_err(|e| e.to_string())?;
        waiting.git(&["init", "--quiet", "--bare"])?;
        let usual = waiting.far(&["ls-remote", "--quiet", "--symref", from, "HEAD"])?;
        let usual = usual
            .lines()
            .find_map(|one| one.strip_prefix("ref: refs/heads/")?.split('\t').next());
        let branch = usual
            .filter(|name| is_branch(name))
            .unwrap_or("main")
            .to_string();
        let is_full = waiting.look(from, &branch)?;

        let made = self.make_project(path, &branch, from).map_err(said)?;
        let id = made["id"].as_str().unwrap_or_default().to_string();
        let fill = || {
            self.set_remote(&id, from).map_err(said)?;
            let _ = fs::remove_dir_all(self.files.git(&id));
            fs::rename(&waiting.folder, self.files.git(&id)).map_err(|e| e.to_string())?;
            if is_full {
                self.bring_in(&id, &branch, None, true)?;
            }
            Ok(())
        };
        let filled = fill();
        // Half a project helps nobody. It stays only if someone works in it already
        if filled.is_err() && self.take_off(&id).is_ok() {
            let _ = fs::remove_dir_all(path);
        }
        filled
    }
}

fn busy() -> Refusal {
    Refusal::new("Commits are on their way already.")
        .hint("Wait until that is done.")
        .code("busy")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_clean_addresses_are_used() {
        for good in [
            "https://github.com/me/site",
            "https://git.example.com:8443/a/b.git",
            "git@github.com:me/site.git",
            "ssh://git@example.com:22/me/site",
        ] {
            assert_eq!(address(good).unwrap(), good);
        }
        assert_eq!(
            address(" https://github.com/me/site/ ").unwrap(),
            "https://github.com/me/site"
        );
        for bad in [
            "",
            "github.com/me/site",
            "http://github.com/me/site",
            "https://github.com",
            "https://github.com/",
            "https://name:key@github.com/me/site",
            "https://-x/me",
            "https://github.com/me/../you",
            "https://github.com/me/site --upload-pack=x",
            "https://github.com:99999/me/site",
            "-oProxyCommand=x@host:path",
            "git@-oProxyCommand=x:path",
            "git@host:-path",
            "file:///etc",
            "/home/alex/site",
            "ext::sh -c x",
            "git@host:a\nb",
        ] {
            assert!(address(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn only_plain_names_are_branches() {
        for good in ["main", "claude/fix-1", "v1.2", "a_b+c"] {
            assert!(is_branch(good), "{good}");
        }
        for bad in [
            "",
            "-f",
            "a b",
            "a..b",
            "a/",
            "/a",
            "a//b",
            ".a",
            "a/.b",
            "x.lock",
            "a:b",
            "a^",
            "ü",
            &"a".repeat(201),
        ] {
            assert!(!is_branch(bad), "{bad}");
        }
    }

    #[test]
    fn letters_become_the_same_bytes_again() {
        let bytes: Vec<u8> = (0..=255).collect();
        for size in [0, 1, 2, 3, 255, 256] {
            assert_eq!(decode(&base64(&bytes[..size])).unwrap(), &bytes[..size]);
        }
        assert_eq!(decode("AA-A"), None);
    }

    #[test]
    fn what_git_says_becomes_plain_words() {
        let no_key =
            in_words("could not read Username for 'https://github.com': terminal prompts disabled");
        assert!(no_key.contains("gh auth login"));
        assert!(in_words("ERROR: Repository not found.").contains("no such repository"));
        assert!(in_words("! [rejected] a -> a (fetch first)").contains("Get them first"));
        assert_eq!(in_words("something else"), "something else");
    }
}

//! What the page shows: folders, one thing, its text or picture, disks and the Trash.

use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use nix::errno::Errno;
use plugin_kit::{Answer, Refusal, base64};
use serde_json::{Value, json};

use crate::{
    disks::{disks, mounts, room, top_of},
    folder::{Data, Folder, Kind, words, words_io},
    keeper::Keeper,
    paths::{from_text, name_of, to_text},
    secrets,
    staging::is_half,
    text::{Ends, as_text},
};

/// Most things in one answer. The page asks again for the rest.
const ROWS: usize = 10_000;
/// Longest text that can be edited, in bytes. It has to fit in one request.
pub const LONGEST_TEXT: u64 = 400 * 1024;
/// Of a longer text the page shows this much.
const START: u64 = 64 * 1024;
const LARGEST_PICTURE: u64 = 40 * 1024 * 1024;
/// Bytes of a picture in one answer.
const PIECE: u64 = 3 * 1024 * 1024;
const PICTURES: [&str; 9] = [
    "jpg", "jpeg", "png", "gif", "webp", "avif", "bmp", "svg", "ico",
];

/// One letter for the kind of a row: a folder, a file, a link to one of these, a link that leads
/// nowhere, or something else.
fn letter(folder: &Folder, name: &OsStr, data: &Data) -> (&'static str, u64) {
    match data.kind {
        Kind::Folder => ("d", 0),
        Kind::File => ("f", data.size),
        Kind::Other => ("o", 0),
        Kind::Link => match folder.look_through(name) {
            Ok(to) if to.is_folder() => ("D", 0),
            Ok(to) if to.kind == Kind::File => ("F", to.size),
            _ => ("x", 0),
        },
    }
}

/// `[name, kind, size, time, rights, owner, group]`, short because there can be very many.
pub fn row(folder: &Folder, name: &OsStr, data: &Data) -> Value {
    let (kind, size) = letter(folder, name, data);
    json!([
        to_text(name),
        kind,
        size,
        data.time(),
        data.mode & 0o777,
        data.owner,
        data.group
    ])
}

/// The names behind the numbers in some rows.
pub fn names_in(keeper: &Keeper, rows: &[Value]) -> (Value, Value) {
    let mut people = BTreeMap::new();
    let mut groups = BTreeMap::new();
    for row in rows {
        let number = |at: usize| row[at].as_u64().unwrap_or(0) as u32;
        let (owner, group) = (number(5), number(6));
        people.entry(owner).or_insert_with(|| keeper.person(owner));
        groups.entry(group).or_insert_with(|| keeper.group(group));
    }
    (json!(people), json!(groups))
}

impl Keeper {
    pub fn open_folder(&self, path: &Path) -> Result<Folder, Refusal> {
        let folder = Folder::open(path).map_err(|e| match e {
            Errno::EACCES => self.shut(path),
            Errno::ENOTDIR => Refusal::new("That is a file, not a folder.").code("file"),
            e => words(e, name_of(path)),
        })?;
        match folder.may_list() {
            true => Ok(folder),
            false => Err(self.shut(path)),
        }
    }

    pub fn disk(&self, path: &Path) -> Value {
        let room = room(path);
        json!({ "at": to_text(top_of(path).as_os_str()), "size": room.map(|r| r.size),
            "free": room.map(|r| r.free) })
    }

    /// What is in a folder, by name, from behind `after`.
    pub fn list(&self, text: &str, after: &str) -> Answer {
        let path = self.real(text)?;
        let folder = self.open_folder(&path)?;
        let wrong = |e| words(e, name_of(&path));
        let mut names = folder.names().map_err(wrong)?;
        names.retain(|name| !is_half(name));
        names.sort();
        let start = match after.is_empty() {
            true => 0,
            false => names.partition_point(|name| *name <= from_text(after)),
        };
        let part = &names[start..names.len().min(start + ROWS)];
        // One that is gone already is simply not there
        let look = |name: &OsString| folder.look(name).ok().map(|data| row(&folder, name, &data));
        let rows: Vec<Value> = part.iter().filter_map(look).collect();
        let (people, groups) = names_in(self, &rows);
        let more = start + part.len() < names.len();
        let next = part.last().filter(|_| more).map(|name| to_text(name));
        let own = folder.own().map_err(wrong)?;
        Ok(json!({
            "path": to_text(path.as_os_str()),
            "rows": rows,
            "next": next,
            "people": people,
            "groups": groups,
            "closed": self.closed(&folder),
            "note": note(&path),
            "disk": self.disk(&path),
            "stamp": own.mark(),
        }))
    }

    /// Changes when something came into a folder or went away.
    pub fn stamp(&self, text: &str) -> Answer {
        let folder = Folder::open(&self.real(text)?);
        let own = folder.and_then(|folder| folder.own());
        Ok(json!({ "stamp": own.map(|own| own.mark()).unwrap_or_default() }))
    }

    /// Which of these names are taken in a folder.
    pub fn taken(&self, text: &str, names: &[String]) -> Answer {
        let folder = self.open_folder(&self.real(text)?)?;
        let taken = names.iter().filter(|name| folder.has(&from_text(name)));
        Ok(json!({ "taken": taken.collect::<Vec<_>>() }))
    }

    /// Everything about one thing, with the start of its text.
    pub fn one(&self, text: &str) -> Answer {
        let path = self.item(text)?;
        if path.parent().is_none() {
            return self.whole_server();
        }
        let (folder, name) = self.around(&path)?;
        let data = folder.look(&name).map_err(|e| words(e, &name))?;
        let row = row(&folder, &name, &data);
        let real = path.canonicalize().unwrap_or(path.clone());
        // Rights are those of what a link leads to, like everywhere in Linux
        let to = Folder::around(&real).ok();
        let to = to.as_ref().map(|(folder, name)| (folder, name.as_os_str()));
        let read = to.is_some_and(|(folder, name)| folder.may_read(name));
        let write = to.is_some_and(|(folder, name)| folder.may_write(name));
        let (people, groups) = names_in(self, std::slice::from_ref(&row));
        let mut answer = json!({
            "path": to_text(path.as_os_str()),
            "real": to_text(real.as_os_str()),
            "row": row,
            "people": people,
            "groups": groups,
            "read": read,
            "write": write,
            "mine": data.owner == nix::unistd::geteuid().as_raw(),
            "closed": self.closed(&folder),
            "disk": self.disk(real.parent().filter(|_| !real.is_dir()).unwrap_or(&real)),
            "agents": self.may("", &real),
            "some": self.differ_here(&real),
            "versions": self.versions.list(&real),
        });
        if data.kind == Kind::Link {
            let to = folder.leads_to(&name).unwrap_or_default();
            answer["leads"] = to_text(&to).into();
        }
        if let Some(project) = self.project_of(&path) {
            let hidden = !data.is_folder() && secrets::stays_out(&folder, &name);
            answer["box"] = json!({ "project": project, "hidden": hidden });
        }
        if let Some((folder, name)) = to.filter(|_| read)
            && let Ok((mut file, data)) = folder.read(name)
        {
            self.content(&mut answer, &mut file, &data, name);
        }
        Ok(answer)
    }

    fn whole_server(&self) -> Answer {
        let top = Folder::open(Path::new("/")).map_err(|e| words(e, OsStr::new("/")))?;
        let data = top.own().map_err(|e| words(e, OsStr::new("/")))?;
        let row = json!([
            "/",
            "d",
            0,
            data.time(),
            data.mode & 0o777,
            data.owner,
            data.group
        ]);
        let (people, groups) = names_in(self, std::slice::from_ref(&row));
        Ok(
            json!({ "path": "/", "real": "/", "row": row, "people": people, "groups": groups,
            "read": true, "write": top.may_change().is_ok(), "mine": false,
            "closed": self.closed(&top), "disk": self.disk(Path::new("/")),
            "agents": self.may("", Path::new("/")),
            "some": self.differ_here(Path::new("/")), "versions": [] }),
        )
    }

    /// Says what a preview can be, and gives the start of a text.
    fn content(&self, answer: &mut Value, file: &mut std::fs::File, data: &Data, name: &OsStr) {
        let end = name.to_string_lossy().to_lowercase();
        let end = end.rsplit_once('.').map_or("", |(_, end)| end);
        if PICTURES.contains(&end) && (1..=LARGEST_PICTURE).contains(&data.size) {
            answer["show"] = "picture".into();
            answer["mark"] = data.mark().into();
        }
        let mut bytes = Vec::new();
        let short = data.size <= LONGEST_TEXT;
        let most = if short { LONGEST_TEXT + 1 } else { START };
        if file.take(most).read_to_end(&mut bytes).is_err() {
            return;
        }
        let Some(text) = as_text(&bytes, !short) else {
            return;
        };
        if answer["show"].is_null() {
            answer["show"] = "text".into();
        }
        answer["text"] = text.into();
        answer["cut"] = (!short).into();
        // A text field knows only one kind of line end, and would change the others
        let ends = Ends::of(text);
        answer["edit"] = (short && ends != Ends::Mixed && end != "svg").into();
        answer["ends"] = json!(ends);
    }

    /// A text for editing, all of it, with a mark that shows later whether someone changed it.
    pub fn text(&self, text: &str) -> Answer {
        let path = self.real(text)?;
        let (folder, name) = self.around(&path)?;
        let (file, data) = folder.read(&name).map_err(|e| words(e, &name))?;
        let bytes = read_text(file, &name)?;
        let text = as_text(&bytes, false)
            .ok_or_else(|| Refusal::new("That is not a text file.").code("not_text"))?;
        Ok(
            json!({ "path": to_text(path.as_os_str()), "text": text, "mark": data.mark(),
            "ends": Ends::of(text), "write": folder.may_write(&name) }),
        )
    }

    /// A piece of a picture. The page puts the pieces together.
    pub fn picture(&self, text: &str, from: u64) -> Answer {
        let path = self.real(text)?;
        let (folder, name) = self.around(&path)?;
        let (mut file, data) = folder.read(&name).map_err(|e| words(e, &name))?;
        if data.size > LARGEST_PICTURE {
            return Err(Refusal::new("This picture is too large to show here."));
        }
        let mut bytes = Vec::new();
        file.seek(SeekFrom::Start(from))
            .and_then(|_| file.take(PIECE).read_to_end(&mut bytes))
            .map_err(|e| words_io(&e, &name))?;
        let next = from + bytes.len() as u64;
        Ok(
            json!({ "data": base64::encode(&bytes), "next": next, "size": data.size, "mark": data.mark() }),
        )
    }

    /// How large a folder is, and how many files it has. Stops after a while, and says so.
    pub fn count(&self, text: &str) -> Answer {
        let path = self.real(text)?;
        let end = Instant::now() + Duration::from_secs(12);
        let mut sum = Sum::default();
        match self.around(&path) {
            Ok((folder, name)) => sum.add(&folder, &name, end),
            Err(_) => {
                let top = self.open_folder(&path)?;
                for name in top.names().unwrap_or_default() {
                    sum.add(&top, &name, end);
                }
            }
        }
        Ok(sum.answer())
    }

    /// Several things together.
    pub fn count_all(&self, paths: &[String]) -> Answer {
        let end = Instant::now() + Duration::from_secs(12);
        let mut sum = Sum::default();
        for path in paths {
            let (folder, name) = self.around(&self.item(path)?)?;
            sum.add(&folder, &name, end);
        }
        Ok(sum.answer())
    }

    pub fn show_trash(&self) -> Answer {
        let end = Instant::now() + Duration::from_secs(3);
        let mut sum = Sum::default();
        let mut rows = Vec::new();
        for thrown in self.trash.list() {
            let Ok((files, lies)) = Folder::around(&thrown.at) else {
                continue;
            };
            sum.add(&files, &lies, end);
            let mut row = row(&files, &lies, &thrown.data);
            row[0] = to_text(name_of(&thrown.from)).into();
            row[3] = thrown.when.into();
            let parent = thrown.from.parent().unwrap_or(Path::new("/"));
            rows.push(json!({ "id": to_text(thrown.at.as_os_str()), "row": row,
                "from": self.say(parent) }));
        }
        let mut answer = sum.answer();
        answer["rows"] = rows.into();
        Ok(answer)
    }

    /// What the page needs before it shows anything: the places at the side, and what waits.
    pub fn start(&self) -> Answer {
        let path = |path: &Path| to_text(path.as_os_str());
        let place = |path: &Path| {
            let room = room(path);
            json!({ "path": to_text(path.as_os_str()), "size": room.map(|r| r.size), "free": room.map(|r| r.free) })
        };
        let folders = ["Documents", "Downloads"].map(|name| self.home.join(name));
        let folders: Vec<_> = folders
            .iter()
            .filter(|f| f.is_dir())
            .map(|f| path(f))
            .collect();
        let top = Path::new("/");
        let others = disks(&mounts()).into_iter();
        let others = others.filter(|disk| disk != top && !disk.starts_with(&self.space));
        let mut all = vec![place(top)];
        all.extend(others.map(|disk| place(&disk)));
        let state = self.state();
        let starred = state.starred.iter().filter(|star| {
            let star = PathBuf::from(from_text(star));
            star.symlink_metadata().is_ok()
        });
        let undo = state.undo.last();
        Ok(json!({
            "user": self.user,
            "home": path(&self.home),
            "folders": folders,
            "disks": all,
            "box": self.projects().map(|projects| place(&projects)),
            "starred": starred.collect::<Vec<_>>(),
            "trash": self.trash.list().len(),
            "undo": undo.map(|last| json!({ "words": last.words, "when": last.when })),
            "open": state.open,
            "known": state.known,
            "asks": state.asks.iter().map(|ask| ask.show(self, false)).collect::<Vec<_>>(),
            "jobs": self.jobs.show(),
            "days": crate::trash::KEPT_DAYS,
        }))
    }

    /// The newest files in a folder, for a tile.
    pub fn newest(
        &self,
        text: &str,
        most: usize,
    ) -> Result<(PathBuf, Vec<(OsString, Data)>), Refusal> {
        let path = self.real(text)?;
        let folder = self.open_folder(&path)?;
        let names = folder.names().map_err(|e| words(e, name_of(&path)))?;
        let look = |name: OsString| {
            let data = folder.look(&name).ok()?;
            let hidden = name.to_string_lossy().starts_with('.');
            (data.kind == Kind::File && !hidden).then_some((name, data))
        };
        let mut files: Vec<_> = names.into_iter().filter_map(look).collect();
        files.sort_by(|a, b| b.1.changed.cmp(&a.1.changed).then_with(|| a.0.cmp(&b.0)));
        files.truncate(most);
        Ok((path, files))
    }

    /// Which project may see something, for the window that adds files to AI Box.
    pub fn show_projects(&self) -> Answer {
        let projects = self
            .projects()
            .ok_or_else(|| Refusal::new("AI Box is not on this server.").code("no_box"))?;
        let folder = self.open_folder(&projects)?;
        let mut names = folder.names().map_err(|e| words(e, name_of(&projects)))?;
        names.retain(|name| folder.look(name).is_ok_and(|data| data.is_folder()));
        names.sort();
        let names: Vec<_> = names.iter().map(|name| to_text(name)).collect();
        Ok(json!({ "path": to_text(projects.as_os_str()), "projects": names }))
    }

    /// What would stay out of AI Box.
    pub fn stays_out(&self, paths: &[String]) -> Answer {
        let mut out = Vec::new();
        for path in paths {
            let (folder, name) = self.around(&self.item(path)?)?;
            secrets::find(&folder, &name, 50, &mut out).map_err(|e| words(e, &name))?;
        }
        Ok(json!({ "out": out }))
    }
}

/// All of a text that is not too long.
pub fn read_text(file: std::fs::File, name: &OsStr) -> Result<Vec<u8>, Refusal> {
    let mut bytes = Vec::new();
    file.take(LONGEST_TEXT + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| words_io(&e, name))?;
    match bytes.len() as u64 > LONGEST_TEXT {
        true => Err(Refusal::new("This text is too long to edit here.").code("too_long")),
        false => Ok(bytes),
    }
}

/// Where this program sees something else than the person does in a terminal.
fn note(path: &Path) -> Option<&'static str> {
    let private = ["/tmp", "/var/tmp"].iter().any(|tmp| path.starts_with(tmp));
    let own = cfg!(not(test)) && private;
    own.then_some("This page has its own empty folder here. A terminal shows the real one.")
}

#[derive(Default)]
struct Sum {
    size: u64,
    files: u64,
    cut: bool,
}

impl Sum {
    fn add(&mut self, folder: &Folder, name: &OsStr, end: Instant) {
        self.cut |= Instant::now() > end;
        let Ok(data) = folder.look(name) else { return };
        if self.cut {
            return;
        }
        if !data.is_folder() {
            self.files += 1;
            self.size += if data.kind == Kind::File {
                data.size
            } else {
                0
            };
            return;
        }
        // Another disk below this folder is not part of it
        let Ok(inside) = folder.inside(name) else {
            return;
        };
        let other = |name: &OsString| inside.look(name).is_ok_and(|one| one.dev != data.dev);
        for name in inside.names().unwrap_or_default() {
            if !other(&name) {
                self.add(&inside, &name, end);
            }
        }
    }

    fn answer(&self) -> Value {
        json!({ "size": self.size, "files": self.files, "cut": self.cut })
    }
}

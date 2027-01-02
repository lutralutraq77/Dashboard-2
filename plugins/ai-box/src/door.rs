//! Two plugins show these boxes: AI Box, and Agents. Each has a program of its own, and two
//! programs that write the same chats would undo each other. So the first one that needs the boxes
//! has them until it ends, and the other one says where they are.

use std::{
    fs,
    io::{self, Read, Seek, Write},
    os::unix::{
        fs::{OpenOptionsExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    thread,
};

use plugin_kit::{Answer, Caller, Events, Program, Refusal};
use serde_json::Value;

use crate::{
    AGENTS, AI_BOX,
    api::{Api, ForAgents},
    boxes::Boxes,
    files::{Files, make_folder},
    outside::Outside,
};

pub struct Door {
    home: PathBuf,
    /// The plugin of this program.
    plugin: &'static str,
    held: OnceLock<Held>,
    opening: Mutex<()>,
}

struct Held {
    boxes: Api,
    /// Open for as long as this program has the boxes.
    _file: fs::File,
}

impl Door {
    /// The boxes of the person with this home folder. Nothing is opened yet.
    pub fn new(home: PathBuf, plugin: &'static str) -> Self {
        Self {
            home,
            plugin,
            held: OnceLock::new(),
            opening: Mutex::default(),
        }
    }

    /// The boxes. The first call opens them, if no other program has them.
    fn boxes(&self) -> Result<&Api, Refusal> {
        let _turn = self.opening.lock().unwrap_or_else(|e| e.into_inner());
        if self.held.get().is_none() {
            let files = Files::of(&self.home)
                .map_err(|e| Refusal::new(format!("{}: {e}", self.home.display())))?;
            let held = Held {
                _file: self.hold(&files)?,
                boxes: Api(start(files).map_err(Refusal::new)?),
            };
            let _ = self.held.set(held);
        }
        let held = self.held.get().map(|held| &held.boxes);
        held.ok_or_else(|| Refusal::new("The boxes did not open."))
    }

    /// Opens them, and gives the place where they say what happens.
    pub fn open(&self) -> Result<&Events, Refusal> {
        Ok(&self.boxes()?.0.events)
    }

    /// Takes the boxes for this program, or says who has them.
    fn hold(&self, files: &Files) -> Result<fs::File, Refusal> {
        let path = files.held();
        let words = |e: io::Error| Refusal::new(format!("{}: {e}", path.display()));
        make_folder(&files.state).map_err(words)?;
        let mut file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(&path)
            .map_err(words)?;
        match file.try_lock() {
            Ok(()) => {}
            Err(fs::TryLockError::WouldBlock) => {
                let mut who = String::new();
                let _ = file.read_to_string(&mut who);
                return Err(elsewhere(&who));
            }
            Err(fs::TryLockError::Error(error)) => return Err(words(error)),
        }
        // A program from before there was a door takes no lock, but it answers agents
        if UnixStream::connect(files.socket()).is_ok() {
            return Err(elsewhere(AI_BOX));
        }
        let written = file.set_len(0).and_then(|()| file.rewind());
        written
            .and_then(|()| file.write_all(self.plugin.as_bytes()))
            .map_err(words)?;
        Ok(file)
    }
}

fn start(files: Files) -> Result<Arc<Boxes>, String> {
    let socket = files.socket();
    let outside = Outside::of_this_person(&files.home);
    let boxes = Boxes::open(files, outside);
    for_agents(&boxes, &socket)?;
    let first = boxes.clone();
    thread::spawn(move || {
        first.check();
        first.find_new();
    });
    Ok(boxes)
}

/// Says where the boxes are, and how to get them here.
fn elsewhere(plugin: &str) -> Refusal {
    let (page, free) = match plugin {
        AGENTS => (
            "Agents",
            format!(
                "start the program of Agents again: sudo systemctl restart mainlib-plugin-{AGENTS}@{}",
                nix::unistd::getuid()
            ),
        ),
        _ => (
            "AI Box",
            format!("switch that plugin off: sudo mainlib plugin off {AI_BOX}"),
        ),
    };
    Refusal::new(format!("Your boxes are open on the page {page}."))
        .hint(format!("Use them there, or {free}"))
        .code("elsewhere")
}

/// Answers agents and scripts of this person. No box holds this socket, so Claude in a box cannot
/// reach it.
fn for_agents(boxes: &Arc<Boxes>, socket: &Path) -> Result<(), String> {
    let words = |e: io::Error| format!("{}: {e}", socket.display());
    let _ = fs::remove_file(socket);
    let listener = UnixListener::bind(socket).map_err(words)?;
    fs::set_permissions(socket, fs::Permissions::from_mode(0o600)).map_err(words)?;
    let program = Arc::new(ForAgents(boxes.clone()));
    thread::spawn(move || {
        if let Err(error) = plugin_kit::serve(&listener, program) {
            eprintln!("agents can no longer connect: {error}");
        }
    });
    Ok(())
}

impl Program for Door {
    fn answer(&self, caller: &Caller, request: Value) -> Answer {
        self.boxes()?.answer(caller, request)
    }

    fn events(&self) -> Option<&Events> {
        self.open().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;
    use plugin_kit::{By, Kind};
    use serde_json::json;
    use std::time::Duration;

    fn ask(door: &Door, request: Value) -> Answer {
        door.answer(&Caller::person("alex"), request)
    }

    #[test]
    fn only_one_program_has_the_boxes_until_it_ends() {
        let home = temp_dir();
        let agents = Door::new(home.clone(), AGENTS);
        let page = Door::new(home.clone(), AI_BOX);
        assert!(!home.join(".local").exists());
        let all = json!({ "get": "all" });
        assert_eq!(ask(&agents, all.clone()).unwrap()["projects"], json!([]));
        assert!(ask(&agents, all.clone()).is_ok(), "it still has them");
        let news = agents.events().unwrap();
        assert_eq!(news.wait(1, Duration::ZERO)[0].kind, "again");

        let refused = ask(&page, all.clone()).unwrap_err();
        assert_eq!(refused.code.as_deref(), Some("elsewhere"));
        assert!(refused.error.contains("page Agents"), "{refused:?}");
        let free = format!(
            "restart mainlib-plugin-agent-tasks@{}",
            nix::unistd::getuid()
        );
        assert!(refused.hint.unwrap().ends_with(&free));
        assert!(page.events().is_none());
        // As when the program ends. Its socket stays behind in this test, so it goes too
        drop(agents);
        fs::remove_file(Files::of(&home).unwrap().socket()).unwrap();
        // A program that another test starts can hold the file a moment longer
        let freed = (0..500).any(|_| {
            thread::sleep(Duration::from_millis(10));
            ask(&page, all.clone()).is_ok()
        });
        assert!(freed);

        let refused = ask(&Door::new(home, AGENTS), all).unwrap_err();
        assert!(refused.error.contains("page AI Box"), "{refused:?}");
        assert!(refused.hint.unwrap().contains("plugin off ai-box"));
    }

    #[test]
    fn a_program_from_before_the_door_keeps_its_boxes() {
        let home = temp_dir();
        let door = Door::new(home.clone(), AGENTS);
        let files = Files::of(&home).unwrap();
        make_folder(&files.state).unwrap();
        let old = UnixListener::bind(files.socket()).unwrap();
        let refused = ask(&door, json!({ "get": "all" })).unwrap_err();
        assert!(refused.error.contains("page AI Box"), "{refused:?}");
        // It was killed, and its socket stayed behind
        drop(old);
        assert!(ask(&door, json!({ "get": "all" })).is_ok());
    }

    #[test]
    fn agents_reach_the_boxes_but_never_as_a_person() {
        let home = temp_dir();
        let door = Door::new(home.clone(), AGENTS);
        door.open().unwrap();
        let files = Files::of(&home).unwrap();
        let socket = files.socket();
        let mode = fs::metadata(&socket).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        let asks = |request: Value| {
            let message = plugin_kit::Message {
                caller: Caller {
                    user: "alex".into(),
                    by: By {
                        kind: Kind::Person,
                        name: "alex".into(),
                    },
                    via: None,
                },
                request,
                link: None,
            };
            crate::ask(&socket, &message).unwrap()
        };
        assert_eq!(asks(json!({ "get": "all" }))["ok"], true);
        let walls = asks(json!({ "do": "sites", "id": "a", "open": ["example.com"] }));
        assert_eq!(walls["code"], "only_people", "{walls}");
    }

    #[test]
    fn keys_stay_out_of_a_box_also_when_a_link_leads_to_the_home_folder() {
        let (real, place) = (temp_dir(), temp_dir());
        fs::create_dir(real.join(".ssh")).unwrap();
        let home = place.join("home");
        std::os::unix::fs::symlink(&real, &home).unwrap();
        let door = Door::new(home.clone(), AGENTS);
        for path in [home.join(".ssh"), home] {
            let refused = ask(&door, json!({ "do": "add", "path": path })).unwrap_err();
            assert_eq!(refused.field.as_deref(), Some("path"), "{refused:?}");
        }
    }
}

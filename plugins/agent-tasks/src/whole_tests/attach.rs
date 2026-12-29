//! Files in messages, and messages that wait.

use super::{moves::linked, *};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl Place {
    /// Uploads a file in two parts.
    fn upload(&self, name: &str, bytes: &[u8]) -> String {
        let (one, two) = bytes.split_at(bytes.len() / 2);
        let first = self.ok(json!({ "do": "attach", "name": name, "data": hex(one) }));
        let id = first["file"].as_str().unwrap().to_string();
        let next = json!({ "do": "attach", "item": id, "at": one.len(), "data": hex(two) });
        assert_eq!(self.ok(next)["size"], bytes.len());
        id
    }

    fn uploads(&self) -> usize {
        fs::read_dir(self.office.files.state.join("uploads")).map_or(0, |found| found.count())
    }

    fn last_prompt_file(&self) -> PathBuf {
        let prompts = self.file("prompts");
        let line = prompts.lines().rfind(|l| l.starts_with("- /"));
        PathBuf::from(line.expect("a path").trim_start_matches("- "))
    }
}

#[test]
fn a_file_goes_with_its_message_and_can_be_read_without_asking() {
    let place = Arc::new(Place::new());
    let file = place.upload("shot 1.png", b"\x89PNG\r\n\0\xff");
    let folder = place.project.display().to_string();
    let new = json!({ "do": "start", "text": "wait and see", "folder": folder, "files": [file] });
    let id = place.ok(new)["id"].as_str().unwrap().to_string();
    place.works(&id);
    assert_eq!(place.uploads(), 0);
    let path = place.last_prompt_file();
    assert!(path.ends_with("shot 1.png"), "{path:?}");
    assert_eq!(fs::read(&path).unwrap(), b"\x89PNG\r\n\0\xff");
    let mode = fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o077, 0, "only for the person");
    assert!(
        !path.starts_with(&place.project),
        "it is not in the project"
    );
    assert_eq!(place.texts(&id)[0], "wait and see|shot 1.png");

    let read = json!({ "file_path": path });
    let answer = place.wish(&id, "Read", read.clone()).join().unwrap();
    assert_eq!(answer["behavior"], "allow");
    // Nothing else beside it, and nothing but reading
    let secret = path.join("../../../agent.json");
    for (tool, input) in [
        ("Read", json!({ "file_path": secret })),
        ("Edit", read.clone()),
    ] {
        let waiting = place.wish(&id, tool, input);
        let agent = place.until(&id, "asking", |a| a["asks"][0].is_object());
        let ask = agent["asks"][0]["id"].clone();
        place.ok(json!({ "do": "allow", "id": id, "ask": ask, "how": "no" }));
        assert_eq!(waiting.join().unwrap()["behavior"], "deny", "{tool}");
    }
    place.go();
    place.is(&id, "done");

    // Sending it again takes the file along
    fs::write(place.bin.join("prompts"), "").unwrap();
    place.ok(json!({ "do": "again", "id": id }));
    place.works(&id);
    let copy = place.last_prompt_file();
    assert_ne!(copy, path);
    assert_eq!(fs::read(&copy).unwrap(), fs::read(&path).unwrap());
    // Taking a repeat back leaves the first message with its file
    place.ok(json!({ "do": "again", "id": id }));
    let item = place.agent(&id)["queue"][0]["id"].clone();
    let count = |place: &Place| place.agent(&id)["files"].as_array().unwrap().len();
    assert_eq!(count(&place), 3);
    place.ok(json!({ "do": "unqueue", "id": id, "item": item }));
    assert_eq!(count(&place), 2);
    assert!(path.exists() && copy.exists());
    place.go();
    place.is(&id, "done");

    // An agent that starts again without its memory still finds it
    let conversations = place.office.files.home.join(".claude/projects/-x");
    fs::remove_dir_all(conversations).unwrap();
    place.ok(json!({ "do": "send", "id": id, "text": "Hello" }));
    // Its summary has the word that makes the stand-in wait
    place.works(&id);
    place.go();
    place.is(&id, "done");
    let told = place.file("prompts");
    assert!(
        told.contains(&format!("(Attached file: {})", copy.display())),
        "{told}"
    );
    place.ok(json!({ "do": "remove", "id": id }));
    assert!(!path.exists());
}

#[test]
fn each_try_gets_its_own_copy_of_a_file() {
    let place = Place::new();
    let file = place.upload("a.log", b"it broke");
    let folder = place.project.display().to_string();
    let new = json!({ "do": "start", "text": "Look", "folder": folder, "files": file, "tries": "opus,sonnet" });
    let ids = place.ok(new)["ids"].clone();
    let paths: Vec<_> = (0..2)
        .map(|i| {
            let id = ids[i].as_str().unwrap();
            place.is(id, "done");
            let agent = place.office.desk(id).unwrap().lock().agent.clone();
            let chat = place.ok(json!({ "get": "chat", "id": id }));
            let message = chat["messages"][0]["id"].as_str().unwrap();
            place.office.files_for(&agent, message)[0].0.clone()
        })
        .collect();
    assert_ne!(paths[0], paths[1]);
    assert!(paths.iter().all(|p| fs::read(p).unwrap() == b"it broke"));
}

#[test]
fn an_upload_that_does_not_fit_is_refused() {
    let place = Place::new();
    let attach = |more: Value| {
        let mut request = json!({ "do": "attach", "name": "a", "data": "00" });
        for (key, value) in more.as_object().unwrap() {
            request[key] = value.clone();
        }
        request
    };
    place.refused(attach(json!({ "data": "0" })));
    place.refused(attach(json!({ "item": "../agents" })));
    let id = place.upload("a", b"abcd");
    place.refused(attach(json!({ "item": id, "at": 3 })));
    // The largest file, and one byte more
    let file = place.office.files.state.join("uploads").join(&id).join("a");
    let largest = crate::settings::LARGEST_FILE;
    let grow = |size: u64| {
        let file = fs::OpenOptions::new().write(true).open(&file).unwrap();
        file.set_len(size).unwrap();
    };
    grow(largest - 1);
    place.ok(attach(json!({ "item": id, "at": largest - 1 })));
    let refused = place.refused(attach(json!({ "item": id, "at": largest })));
    assert!(refused.contains("10 MB"), "{refused}");
    assert_eq!(place.uploads(), 0, "nothing of it stays");

    let agent = place.start("Hello", false);
    place.is(&agent, "done");
    let send = |files: Value| json!({ "do": "send", "id": agent, "text": "Look", "files": files });
    assert!(
        place
            .refused(send(json!([id])))
            .contains("not here any more")
    );
    let one = place.upload("b", b"bb");
    let many = vec![one.clone(); crate::settings::MOST_ATTACHED + 1];
    assert!(place.refused(send(json!(many))).contains("at most"));
    assert!(
        place.office.check_files(&many[1..]).is_ok(),
        "as many as it may have"
    );
    // A message that is refused keeps its file for the next try
    place.refused(
        json!({ "do": "send", "id": agent, "text": "Look", "files": [one], "effort": "odd" }),
    );
    assert_eq!(place.uploads(), 1);
    place.ok(json!({ "do": "detach", "item": one }));
    place.refused(json!({ "do": "detach", "item": one }));
    assert_eq!(place.uploads(), 0);
}

#[test]
fn an_upload_that_is_never_sent_goes_after_a_day() {
    let place = Place::new();
    let (old, new) = (place.upload("old", b"xx"), place.upload("new", b"xx"));
    let folder = place.office.files.state.join("uploads");
    let day = crate::settings::UPLOAD_KEPT + Duration::from_secs(60);
    let before = std::time::SystemTime::now() - day;
    let opened = fs::File::open(folder.join(&old)).unwrap();
    opened.set_modified(before).unwrap();
    place.office.tidy_uploads();
    assert!(!folder.join(&old).exists() && folder.join(&new).exists());
}

#[test]
fn waiting_messages_are_edited_moved_and_removed() {
    let place = Place::new();
    let id = place.start("wait", false);
    place.works(&id);
    let file = place.upload("notes.txt", b"note");
    place.ok(json!({ "do": "send", "id": id, "text": "One" }));
    place.ok(json!({ "do": "send", "id": id, "text": "Two", "files": [file] }));
    place.ok(json!({ "do": "send", "id": id, "text": "Three" }));
    let queue = place.agent(&id)["queue"].clone();
    let item = |n: usize| queue[n]["id"].clone();
    let agent = place.agent(&id);
    assert_eq!(agent["files"][0]["to"], item(1));
    assert_eq!(agent["files"][0]["name"], "notes.txt");
    let moves =
        |n: usize, how: &str| json!({ "do": "queue-move", "id": id, "item": item(n), "how": how });
    place.refused(moves(0, "up"));
    place.refused(moves(2, "down"));
    place.refused(moves(1, "left"));
    place.ok(moves(2, "up"));
    place.ok(moves(0, "down"));
    let edit = |n: usize, text: &str| json!({ "do": "queue-edit", "id": id, "item": item(n), "text": text });
    place.ok(edit(0, " First of all "));
    place.refused(edit(0, "  "));
    let texts: Vec<_> = place.agent(&id)["queue"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["text"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(texts, ["Three", "First of all", "Two"]);

    let desk = place.office.desk(&id).unwrap();
    let agent = desk.lock().agent.clone();
    let path = place.office.files_for(&agent, item(1).as_str().unwrap())[0]
        .0
        .clone();
    assert!(path.exists());
    place.ok(json!({ "do": "unqueue", "id": id, "item": item(1) }));
    assert!(!path.exists());
    assert_eq!(place.agent(&id)["files"], json!([]));
    place.go();
    place.is(&id, "done");
    assert_eq!(
        place.texts(&id)[2..],
        ["Three", "Hello there", "First of all", "Hello there"]
    );
    assert!(
        place
            .refused(edit(0, "Late"))
            .contains("not waiting any more")
    );

    // Clearing takes the files too
    place.ok(json!({ "do": "send", "id": id, "text": "wait" }));
    place.works(&id);
    let file = place.upload("b.txt", b"bb");
    place.ok(json!({ "do": "send", "id": id, "text": "Later", "files": [file] }));
    place.ok(json!({ "do": "clear", "id": id }));
    assert_eq!(place.agent(&id)["files"].as_array().unwrap().len(), 0);
    place.go();
    place.is(&id, "done");
}

#[test]
fn files_come_from_another_server_too() {
    let place = Place::new();
    let request = json!({ "do": "attach", "name": "a", "data": "6162" });
    let answer = place
        .office
        .answer_request(&linked(false), request)
        .unwrap();
    assert_eq!(answer["size"], 2);
}

#[test]
fn an_agent_that_moved_is_told_which_files_it_lost() {
    let place = Place::new();
    let file = place.upload("a.log", b"it broke");
    let folder = place.project.display().to_string();
    let new = json!({ "do": "start", "text": "Look", "folder": folder, "files": [file] });
    let id = place.ok(new)["id"].as_str().unwrap().to_string();
    place.is(&id, "done");
    let mut agent = place.office.desk(&id).unwrap().lock().agent.clone();
    agent.files.clear();
    let messages = place.office.files.messages(&agent.chat);
    let named = place.office.with_files_named(&agent, messages);
    let last = &named[0].parts.last().unwrap().text;
    assert_eq!(last, "(Attached file a.log, which is not on this server)");
}

#[test]
fn a_full_or_broken_disk_is_told_in_words() {
    let place = Place::new();
    // A file where the folder should be
    fs::write(place.office.files.state.join("uploads"), "").unwrap();
    let said = place.refused(json!({ "do": "attach", "name": "a.txt", "data": "61" }));
    assert!(
        said.contains("director") || said.contains("exists"),
        "{said:?}"
    );
}

#[test]
fn an_upload_never_names_another_folder() {
    let place = Place::new();
    place.upload("a.txt", b"ab");
    let kept = place.office.files.state.join("kept");
    fs::create_dir(&kept).unwrap();
    for item in ["..", "../kept", kept.to_str().unwrap()] {
        place.refused(json!({ "do": "detach", "item": item }));
        assert!(kept.is_dir(), "{item}");
    }
    assert_eq!(place.uploads(), 1);
}

#[test]
fn an_agent_that_cannot_begin_leaves_nothing_behind() {
    let place = Place::new();
    let state = &place.office.files.state;
    let file = place.upload("a.txt", b"ab");
    // No room for its branch: a file is where the folder should be
    let _ = fs::remove_dir_all(state.join("trees"));
    fs::write(state.join("trees"), "").unwrap();
    let new = |own_copy: bool| {
        json!({ "do": "start", "text": "Hello", "folder": place.project,
            "files": [file], "own_copy": own_copy })
    };
    place.refused(new(true));
    let agents = || fs::read_dir(state.join("agents")).map_or(0, Iterator::count);
    assert_eq!(agents(), 0, "not even the copy of the file");
    assert_eq!(place.uploads(), 1, "which is still there for the next try");
    let id = place.ok(new(false))["id"].as_str().unwrap().to_string();
    place.is(&id, "done");
    assert_eq!(agents(), 1);
}

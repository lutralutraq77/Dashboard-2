//! Agents that move between two servers: two whole programs, with a test in between that does
//! what the dashboards do.

use plugin_kit::Via;

use super::*;
use crate::{
    record::{Attempt, Grant},
    settings::{MOST_AGENTS, MOST_ARRIVING, MOST_MOVED, MOVE_PART},
};

/// A person who asks from the dashboard of the other server.
pub fn linked(allow: bool) -> Caller {
    let via = Via {
        server: "main".into(),
        allow,
    };
    Caller {
        via: Some(via),
        ..alex()
    }
}

/// Two servers. The second one has a copy of the project of the first, with a commit of its own.
pub fn two() -> (Place, Place) {
    let (main, mut nas) = (Place::new(), Place::new());
    let copy = nas.project.with_file_name("copy");
    let (from, to) = (main.project.to_str().unwrap(), copy.to_str().unwrap());
    git(&nas.project, &["clone", "--quiet", from, to]);
    fs::write(copy.join("b.txt"), "only here\n").unwrap();
    crate::git::commit(&copy, "On nas", "").unwrap();
    nas.project = copy;
    (main, nas)
}

impl Place {
    fn as_main(&self, request: Value) -> Value {
        plugin_kit::to_json(self.office.answer_request(&linked(false), request))
    }

    /// Packs an agent for a folder on another server. Gives the name and size of the move.
    fn pack_for(&self, id: &str, there: &Place) -> (String, u64) {
        let about = self.ok(json!({ "get": "moving", "id": id }));
        assert_eq!(about["stops"], json!(null), "{about}");
        let fit = there.ok(json!({
            "get": "move-fit", "folder": there.project, "roots": about["roots"], "model": about["model"],
        }));
        assert_eq!(fit["model_problem"], json!(null));
        let packed =
            self.ok(json!({ "do": "move-pack", "id": id, "server": "nas", "have": fit["have"] }));
        assert_eq!(packed["branch"], fit["same"]);
        let name = packed["move"].as_str().unwrap().to_string();
        (name, packed["size"].as_u64().unwrap())
    }

    fn carry_to(&self, id: &str, there: &Place, journey: &str) {
        let mut at = 0;
        loop {
            let part = self.ok(json!({ "get": "move-part", "id": id, "move": journey, "at": at }));
            let data = part["data"].clone();
            let put = json!({ "do": "move-part", "move": journey, "at": at, "data": data });
            let got = there.as_main(put.clone());
            // The same part again changes nothing
            assert_eq!(there.as_main(put)["have"], got["have"]);
            at = got["have"].as_u64().unwrap();
            if at >= part["size"].as_u64().unwrap() {
                break;
            }
        }
    }

    fn land(&self, journey: &str, size: u64) -> Value {
        self.as_main(json!({
            "do": "move-in", "move": journey, "size": size, "folder": self.project,
        }))
    }

    /// The whole move. Gives the agent's name there.
    pub fn move_to(&self, id: &str, there: &Place) -> String {
        let (journey, size) = self.pack_for(id, there);
        self.carry_to(id, there, &journey);
        let landed = there.land(&journey, size);
        assert_eq!(landed["ok"], true, "{landed}");
        self.ok(json!({ "do": "move-done", "id": id, "move": journey }));
        let new = landed["id"].as_str().unwrap().to_string();
        let go = there.as_main(json!({ "do": "move-go", "id": new, "move": journey }));
        assert_eq!(go["ok"], true, "{go}");
        new
    }

    /// Sends a record that was changed on the way.
    fn land_changed(&self, id: &str, there: &Place, change: impl Fn(&mut Value)) -> Value {
        let (journey, _) = self.pack_for(id, there);
        let file = self.office.files.leaving().join(format!("{journey}.pack"));
        let bytes = fs::read(&file).unwrap();
        let end = bytes.iter().position(|b| *b == b'\n').unwrap();
        let mut first: Value = serde_json::from_slice(&bytes[..end]).unwrap();
        change(&mut first);
        let mut changed = first.to_string().into_bytes();
        changed.extend(&bytes[end..]);
        fs::write(&file, &changed).unwrap();
        self.carry_to(id, there, &journey);
        let landed = there.land(&journey, changed.len() as u64);
        self.ok(json!({ "do": "move-cancel", "id": id, "move": journey }));
        if landed["ok"] == false {
            // What was refused stays for another try, until someone cancels the move
            assert_eq!(there.left(), 1);
            there.ok(json!({ "do": "move-cancel", "move": journey }));
        }
        landed
    }

    fn branches(&self) -> String {
        git(&self.project, &["branch", "--format=%(refname:short)"])
    }

    fn left(&self) -> usize {
        let files = &self.office.files;
        let count = |folder: PathBuf| fs::read_dir(folder).map_or(0, Iterator::count);
        count(files.leaving()) + count(files.arriving())
    }
}

#[test]
fn an_agent_takes_its_chat_plan_and_branch_to_the_same_project() {
    let (main, nas) = two();
    let id = main.start("wait, then change it", true);
    main.works(&id);
    let plan = json!({ "steps": [{ "title": "Change a" }, { "title": "Add b" }] });
    main.call(&id, "plan", plan).unwrap();
    main.call(&id, "progress", json!({ "step": "s1" })).unwrap();
    let tree = PathBuf::from(main.agent(&id)["branch"]["tree"].as_str().unwrap());
    fs::write(tree.join("src/a.txt"), "changed\n").unwrap();
    main.call(&id, "step_done", json!({ "step": "s1" }))
        .unwrap();
    main.go();
    main.is(&id, "ready");
    main.ok(json!({ "do": "pin", "id": id, "text": "Keep it short" }));
    // Not committed yet
    fs::write(tree.join("open.txt"), "not saved\n").unwrap();
    let before = main.agent(&id);

    let new = main.move_to(&id, &nas);
    let agent = nas.agent(&new);
    for same in [
        "title",
        "task",
        "cost",
        "limit",
        "pin",
        "status",
        "tokens",
        "worked",
        "next_step",
    ] {
        assert_eq!(agent[same], before[same], "{same}");
    }
    assert_eq!(agent["steps"], before["steps"]);
    assert_eq!(agent["moving"], json!(null));
    assert_eq!(nas.texts(&new)[0], "wait, then change it");
    let branch = &agent["branch"];
    let there = PathBuf::from(branch["tree"].as_str().unwrap());
    assert_eq!(
        fs::read_to_string(there.join("open.txt")).unwrap(),
        "not saved\n"
    );
    assert!(!there.join("b.txt").exists());
    let changed: Vec<_> = branch["files"].as_array().unwrap().iter().collect();
    assert_eq!(changed.len(), 2, "{changed:?}");
    let diff = json!({ "get": "diff", "id": new, "step": "s1", "path": "src/a.txt" });
    assert!(nas.ok(diff)["diff"].as_str().unwrap().contains("+changed"));

    // Where it was, only the chat and the branch are left
    main.refused(json!({ "get": "agent", "id": id }));
    assert!(
        main.branches()
            .contains(before["branch"]["name"].as_str().unwrap())
    );
    let chat = before["chat"].as_str().unwrap();
    let messages = main.office.files.messages(chat);
    let last = messages.last().unwrap();
    assert_eq!(last.parts[0].text, "Moved to nas. It goes on there.");
    assert_eq!((main.left(), nas.left()), (0, 0));

    // It goes on with a summary, because Claude's own copy of the chat stayed behind
    nas.ok(json!({ "do": "send", "id": new, "text": "Hello" }));
    let words = "moved here from the server main";
    nas.until(&new, "answering", |_| nas.file("prompts").contains(words));
    let prompt = nas.file("prompts");
    assert!(prompt.contains("Your branch came along"), "{prompt}");
    assert!(prompt.contains("wait, then change it"), "{prompt}");
    assert!(prompt.contains("Keep it short"), "{prompt}");
    nas.go();
    nas.is(&new, "ready");
    nas.ok(json!({ "do": "new-chat", "id": new }));
    nas.ok(json!({ "do": "send", "id": new, "text": "Hello" }));
    nas.until(&new, "answering again", |a| a["tokens"]["input"] == 300);
    // It hears about the move once
    assert_eq!(nas.file("prompts").matches(words).count(), 1);
    let log = nas.ok(json!({ "get": "log", "id": new })).to_string();
    assert!(log.contains("Arrived from main") && log.contains("came from another server"));

    nas.ok(json!({ "do": "step-skip", "id": new, "step": "s2", "on": true }));
    nas.ok(json!({ "do": "send", "id": new, "text": "Hello" }));
    nas.is(&new, "done");
    assert_eq!(
        nas.ok(json!({ "do": "merge", "id": new }))["conflicts"],
        json!([])
    );
    let file = nas.project.join("src/a.txt");
    assert_eq!(fs::read_to_string(file).unwrap(), "changed\n");
}

#[test]
fn a_branch_the_other_server_has_already_needs_no_commits() {
    let (main, nas) = two();
    let id = main.start("Hello", true);
    main.is(&id, "done");
    let new = main.move_to(&id, &nas);
    assert_eq!(nas.agent(&new)["branch"]["base"], "main");
    assert_eq!(nas.agent(&new)["branch"]["files"], json!([]));
    // And back again: two branches cannot have the same name
    let back = nas.move_to(&new, &main);
    assert_eq!(main.agent(&back)["branch"]["name"], "hello-2");
}

#[test]
fn another_project_gives_a_new_branch_without_the_changes() {
    let (main, nas) = (Place::new(), Place::new());
    let who = ["-c", "user.name=a", "-c", "user.email=a@b"];
    let amend = ["commit", "--amend", "--quiet", "-m", "Other"];
    git(&nas.project, &[&who[..], &amend].concat());
    let id = main.start("write it", true);
    main.is(&id, "done");
    {
        let desk = main.office.desk(&id).unwrap();
        let mut state = desk.lock();
        let tree = state.agent.branch.as_ref().unwrap().tree.clone();
        let head = crate::git::commit(Path::new(&tree), "One", "").unwrap();
        let from = crate::record::From::Agent;
        state.agent.add_step("One", "", from, None).unwrap();
        state.agent.finish_step("s1", "", Some(head)).unwrap();
        state.agent.steps[0].files = vec![crate::record::FileChange {
            path: "new.txt".into(),
            plus: 1,
            minus: 0,
        }];
    }
    let new = main.move_to(&id, &nas);
    let agent = nas.agent(&new);
    assert_eq!(agent["branch"]["name"], "write-it");
    assert_eq!(agent["steps"][0]["title"], "One");
    assert_eq!(agent["steps"][0]["end"], json!(null));
    assert_eq!(agent["steps"][0]["files"], json!([]));
    let tree = PathBuf::from(agent["branch"]["tree"].as_str().unwrap());
    assert!(tree.join("src/a.txt").exists() && !tree.join("new.txt").exists());
    assert!(main.branches().contains("write-it"));
    nas.ok(json!({ "do": "send", "id": new, "text": "Hello" }));
    nas.until(&new, "told", |_| {
        nas.file("prompts").contains("did not come along")
    });
}

#[test]
fn a_folder_without_git_takes_the_agent_without_a_branch() {
    let (main, mut nas) = (Place::new(), Place::new());
    nas.project = nas.bin.clone();
    for own_copy in [true, false] {
        let id = main.start("Hello", own_copy);
        main.is(&id, "done");
        let new = main.move_to(&id, &nas);
        assert_eq!(nas.agent(&new)["branch"], json!(null));
        assert_eq!(nas.texts(&new), ["Hello", "Hello there"]);
        nas.ok(json!({ "do": "send", "id": new, "text": "Hi" }));
        nas.until(&new, "done", |_| nas.texts(&new).len() == 4);
    }
    let prompts = nas.file("prompts");
    assert!(prompts.contains("This folder has no Git project"));
    assert!(prompts.contains("You have no branch of your own here"));
}

#[test]
fn a_move_that_stops_halfway_leaves_the_agent_where_it_was() {
    let (main, nas) = two();
    let id = main.start("write it", true);
    let before = main.is(&id, "done");
    let (journey, size) = main.pack_for(&id, &nas);
    main.carry_to(&id, &nas, &journey);
    let there = nas.land(&journey, size)["id"].clone();
    // Asked again, because the answer got lost
    assert_eq!(nas.land(&journey, size)["id"], there);

    // Until the end it works on neither
    let there = there.as_str().unwrap();
    for (place, id, words) in [(&main, id.as_str(), "to nas"), (&nas, there, "from main")] {
        for what in [
            "send", "continue", "again", "merge", "remove", "new-chat", "title",
        ] {
            let refusal = place.refused(json!({ "do": what, "id": id, "text": "Hi" }));
            assert!(refusal.contains(words), "{what}: {refusal}");
        }
        let chat = place.agent(id)["chat"].clone();
        place.refused(json!({ "do": "chat-open", "chat": chat }));
        place.ok(json!({ "do": "seen", "id": id }));
    }
    // Neither does it after a restart
    let again = open(&nas.office.files, &nas.bin);
    again.revive();
    assert!(again.stays(there).is_err());

    nas.refused(json!({ "do": "move-done", "id": there, "move": journey }));
    main.refused(json!({ "do": "move-go", "id": id, "move": journey }));
    main.refused(json!({ "do": "move-done", "id": id, "move": "v0" }));
    main.refused(json!({ "do": "move-cancel", "id": id, "move": "v0" }));
    let name = nas.agent(there)["branch"]["name"].clone();
    assert!(nas.branches().contains(name.as_str().unwrap()));
    nas.ok(json!({ "do": "move-cancel", "id": there, "move": journey }));
    nas.refused(json!({ "get": "agent", "id": there }));
    assert!(!nas.branches().contains(name.as_str().unwrap()));
    assert_eq!(nas.ok(json!({ "get": "chats" }))["chats"], json!([]));

    main.ok(json!({ "do": "move-cancel", "id": id, "move": journey }));
    assert_eq!((main.left(), nas.left()), (0, 0));
    assert_eq!(main.agent(&id)["chat"], before["chat"]);
    main.ok(json!({ "do": "send", "id": id, "text": "Hi" }));
    main.until(&id, "done", |_| main.texts(&id).len() == 4);
}

#[test]
fn what_waits_in_the_queue_goes_along_and_is_done_once() {
    let (main, nas) = two();
    let id = main.start("wait", false);
    main.works(&id);
    main.ok(json!({ "do": "send", "id": id, "text": "Next" }));
    let about = main.ok(json!({ "get": "moving", "id": id }));
    assert_eq!(about["stops"]["error"], "The agent is working.");
    let pack = json!({ "do": "move-pack", "id": id, "server": "nas" });
    main.refused(pack.clone());
    main.ok(json!({ "do": "stop", "id": id }));
    main.is(&id, "paused");
    main.refused(json!({ "do": "move-pack", "id": id }));
    let (journey, size) = main.pack_for(&id, &nas);
    main.carry_to(&id, &nas, &journey);
    let new = nas.land(&journey, size)["id"].as_str().unwrap().to_string();
    main.ok(json!({ "do": "move-done", "id": id, "move": journey }));
    assert_eq!(nas.agent(&new)["queue"][0]["text"], "Next");
    let go = json!({ "do": "move-go", "id": new, "move": journey, "on": true, "once": "go1" });
    nas.go();
    nas.ok(go.clone());
    nas.ok(go);
    nas.is(&new, "done");
    assert_eq!(nas.texts(&new)[2..], ["Next", "Waiting and done"]);
    // Without its name the move is over
    nas.refused(json!({ "do": "move-go", "id": new, "move": journey }));
}

#[test]
fn an_agent_that_needs_a_person_or_is_a_try_stays() {
    let place = Place::new();
    let id = place.start("Hello", false);
    place.is(&id, "done");
    let stops = |place: &Place| {
        place.refused(json!({ "do": "move-pack", "id": id, "server": "nas" }));
        place.ok(json!({ "get": "moving", "id": id }))["stops"]["error"].clone()
    };
    let desk = place.office.desk(&id).unwrap();
    desk.lock().agent.attempt = Some(Attempt {
        group: "g".into(),
        title: "Hello".into(),
        letter: 'A',
        gone: 0.0,
    });
    assert_eq!(stops(&place), "This is one of several tries.");
    desk.lock().agent.attempt = None;
    desk.lock().agent.asks.push(crate::record::Ask {
        id: "q".into(),
        t: 1,
        need: crate::record::Need::Questions(Vec::new()),
        tool: "AskUserQuestion".into(),
        input: json!({}),
        parked: true,
    });
    assert_eq!(stops(&place), "The agent waits for an answer.");
}

#[test]
fn what_arrives_is_not_trusted() {
    let (main, nas) = two();
    let id = main.start("write it", true);
    main.is(&id, "done");
    let desk = main.office.desk(&id).unwrap();
    desk.lock().agent.grants.push(Grant {
        tool: "Bash".into(),
        input: None,
        once: false,
    });
    let had = nas.branches();
    for (what, head) in [("no commit", "--force"), ("not complete", &"0".repeat(40))] {
        let landed = main.land_changed(&id, &nas, |pack| pack["work"]["head"] = head.into());
        assert!(landed["error"].as_str().unwrap().contains(what), "{landed}");
    }
    let landed = main.land_changed(&id, &nas, |pack| pack["agent"] = json!({}));
    assert!(landed["error"].as_str().unwrap().contains("cannot be read"));
    assert_eq!(nas.branches(), had);
    assert_eq!(nas.office.desks().len(), 0);

    let landed = main.land_changed(&id, &nas, |pack| {
        let agent = &mut pack["agent"];
        agent["limit"] = 900.0.into();
        agent["cost"] = (-50.0).into();
        agent["minutes"] = 1000.into();
        agent["status"] = "running".into();
        agent["folder"] = "/etc".into();
        agent["pin"] = "x".repeat(9000).into();
        agent["branch"]["tree"] = "/etc".into();
        agent["branch"]["from"] = "--output=/tmp/x".into();
        agent["steps"] = json!([{ "id": "s1", "title": "One", "goal": "", "status": "done",
            "by": "agent", "progress": null, "about": "", "note": "", "files": [],
            "start": "--output=/tmp/x", "end": null }]);
        agent["asks"] = json!([{ "id": "q", "t": 1, "need": { "questions": [] }, "tool": "x",
            "input": {}, "parked": true }]);
    });
    assert_eq!(landed["ok"], true, "{landed}");
    // From another server an agent can spend 5 dollars at most before a person here says more
    assert_eq!(
        (&landed["limit"], &landed["minutes"]),
        (&json!(5.0), &json!(60))
    );
    let agent = nas.agent(landed["id"].as_str().unwrap());
    assert_eq!(agent["cost"], 0.0);
    assert_eq!(agent["status"], "paused");
    assert_eq!(agent["grants"], json!([]));
    assert_eq!(agent["asks"], json!([]));
    assert_eq!(agent["pin"].as_str().unwrap().len(), 500);
    assert_eq!(agent["folder"], json!(nas.project));
    assert_eq!(agent["steps"][0]["start"], json!(null));
    let trees = nas.office.files.state.join("trees");
    assert!(
        agent["branch"]["tree"]
            .as_str()
            .unwrap()
            .starts_with(trees.to_str().unwrap())
    );
    assert_eq!(agent["branch"]["from"].as_str().unwrap().len(), 40);
}

#[test]
fn an_agent_that_had_a_helper_takes_along_what_that_did() {
    let (main, nas) = two();
    let id = main.start("Hello", false);
    main.is(&id, "done");
    let landed = main.land_changed(&id, &nas, |pack| {
        let agent = &mut pack["agent"];
        agent["limit"] = 900.0.into();
        agent["cost"] = 1.0.into();
        agent["helped"] = 2.0.into();
        let with = agent["with"].clone();
        agent["queue"] = json!([{ "id": "m1", "text": "Found it", "with": with, "by": "main\n" }]);
        agent["steps"] = json!([{ "id": "s1", "title": "One", "goal": "", "status": "done",
            "by": "agent", "progress": null, "about": "", "note": "", "files": [],
            "start": null, "end": null, "on": "main\n" }]);
    });
    let agent = nas.agent(landed["id"].as_str().unwrap());
    // What both spent counts, and the usual limit comes on top of that
    assert_eq!(
        (&agent["spent"], &agent["limit"]),
        (&json!(3.0), &json!(8.0))
    );
    assert_eq!(agent["queue"][0]["by"], "main");
    assert_eq!(agent["steps"][0]["on"], "main");
}

#[test]
fn an_agent_moved_by_a_person_here_keeps_its_limits() {
    let (main, nas) = two();
    let id = main.start("Hello", false);
    main.is(&id, "done");
    main.ok(json!({ "do": "limits", "id": id, "limit": 50.0, "minutes": 90 }));
    let (journey, size) = main.pack_for(&id, &nas);
    main.carry_to(&id, &nas, &journey);
    let land = json!({ "do": "move-in", "move": journey, "size": size, "folder": nas.project,
        "server": "main", "model": "claude-haiku-5-5", "effort": "low" });
    let landed = nas.ok(land);
    assert_eq!(
        (&landed["limit"], &landed["minutes"]),
        (&json!(50.0), &json!(90))
    );
    let agent = nas.agent(landed["id"].as_str().unwrap());
    assert_eq!(agent["with"]["model"], "claude-haiku-5-5");
    assert_eq!(agent["with"]["effort"], "low");
}

#[test]
fn parts_arrive_in_order_and_only_so_many() {
    let nas = Place::new();
    let part = |name: &str, at: usize, data: &str| {
        nas.ask(json!({ "do": "move-part", "move": name, "at": at, "data": data }))
    };
    assert_eq!(part("v1", 2, "ff")["have"], 0);
    assert_eq!(part("v1", 0, "00ff")["have"], 2);
    assert_eq!(part("v1", 2, "Ab")["have"], 3);
    let file = nas.office.files.arriving().join("v1.pack");
    assert_eq!(fs::read(&file).unwrap(), [0, 255, 0xab]);
    // A disk that gives an error says so
    fs::create_dir(nas.office.files.arriving().join("v0.pack")).unwrap();
    let size = fs::metadata(nas.office.files.arriving().join("v0.pack"))
        .unwrap()
        .len();
    let error = part("v0", size as usize, "00")["error"].clone();
    assert!(error.as_str().unwrap().contains("directory"), "{error}");
    fs::remove_dir(nas.office.files.arriving().join("v0.pack")).unwrap();
    let long = "00".repeat(MOVE_PART + 1);
    for (name, data) in [("v1", "f"), ("v1", "zz"), ("../v", "00"), ("v1", &long)] {
        assert_eq!(part(name, 3, data)["ok"], false, "{name}");
    }
    for n in 2..=MOST_ARRIVING {
        assert_eq!(part(&format!("v{n}"), 0, "00")["ok"], true);
    }
    assert_eq!(part("v9", 0, "00")["ok"], false);
    nas.ok(json!({ "do": "move-cancel", "move": "v2" }));
    assert_eq!(part("v9", 0, "00")["ok"], true);
    let land = json!({ "do": "move-in", "move": "v1", "size": 4, "folder": nas.project, "server": "main" });
    assert!(nas.refused(land).contains("Not all of it"));

    // One byte below the most. The file has a hole, so it takes no space
    let full = MOST_MOVED as usize;
    let grown = fs::File::options().write(true).open(&file).unwrap();
    grown.set_len(MOST_MOVED - 1).unwrap();
    assert_eq!(part("v1", full - 1, "00")["have"], full);
    let error = part("v1", full, "00")["error"].clone();
    assert_eq!(error, "That is too much for one agent.");

    // What nobody finished goes after an hour
    let old = std::time::SystemTime::now() - Duration::from_secs(61 * 60);
    let opened = fs::File::options().write(true).open(&file).unwrap();
    opened.set_modified(old).unwrap();
    nas.office.tidy_moves();
    assert!(!file.exists());
    assert_eq!(nas.left(), MOST_ARRIVING - 1);
}

#[test]
fn a_folder_says_whether_an_agent_fits_there() {
    let (main, nas) = two();
    let roots = crate::git::roots(&main.project);
    let asked = |place: &Place, folder: &Path, model: &str| {
        place.ok(json!({ "get": "move-fit", "folder": folder, "roots": roots, "model": model }))
    };
    let good = asked(&nas, &nas.project, "claude-opus-5-6");
    assert_eq!(
        (&good["same"], &good["base"]),
        (&json!(true), &json!("main"))
    );
    assert_eq!(good["have"].as_array().unwrap().len(), 2);
    assert_eq!(
        (&good["model_problem"], &good["full"]),
        (&json!(null), &json!(false))
    );
    let bad = asked(&nas, &nas.bin, "local:qwen");
    assert_eq!((&bad["same"], &bad["base"]), (&json!(false), &json!(null)));
    assert_eq!(bad["have"], json!([]));
    assert_eq!(
        bad["model_problem"]["error"],
        "That local model is not in the list."
    );

    let id = main.start("Hello", false);
    main.is(&id, "done");
    let (journey, size) = main.pack_for(&id, &nas);
    main.carry_to(&id, &nas, &journey);
    let one = crate::record::tests::agent();
    let many = (0..MOST_AGENTS).map(|n| crate::record::Agent {
        id: format!("b{n}"),
        ..one.clone()
    });
    nas.office.settle_in(many.collect());
    assert_eq!(asked(&nas, &nas.project, "")["full"], true);
    assert!(
        nas.land(&journey, size)["error"]
            .as_str()
            .unwrap()
            .contains("agents at most")
    );
}

#[test]
fn another_server_may_only_do_what_is_on_the_list() {
    let place = Arc::new(Place::new());
    let id = place.start("wait", false);
    place.works(&id);
    let by = |caller: &Caller, request: Value| {
        plugin_kit::to_json(place.office.answer_request(caller, request))
    };
    let here = |request: Value| by(&linked(false), request);
    assert_eq!(here(json!({ "get": "everything" }))["ok"], true);
    use plugin_kit::Program;
    assert!(crate::api::Api(place.office.clone()).is_open_to_other_servers());
    for what in [
        "trust",
        "key",
        "update",
        "chat-delete",
        "model-add",
        "model-remove",
        "model-memory",
        "model-ask",
        "role-save",
        "role-remove",
        "button-save",
        "button-remove",
        "something",
    ] {
        let answer = here(json!({ "do": what, "id": id, "on": true, "folder": place.project }));
        let words = "That can only be done on that server itself.";
        assert_eq!(answer["error"], words, "{what}");
    }
    let command = json!({ "command": "key key=x" });
    assert_eq!(here(command)["ok"], false);

    // Limits only go down
    for (field, more, less) in [("limit", 6.0, 4.0), ("minutes", 61.0, 30.0)] {
        let set = |to: f64| {
            let to = if field == "limit" {
                json!(to)
            } else {
                json!(to as u32)
            };
            here(json!({ "do": "limits", "id": id, field: to }))
        };
        assert_eq!(set(more)["field"], field);
        assert_eq!(set(less)["ok"], true);
        assert_eq!(set(less)["ok"], true);
        assert_eq!(set(more)["ok"], false);
        let new =
            json!({ "do": "start", "text": "Hi", "folder": place.project, field: more as u32 });
        assert_eq!(here(new)["field"], field);
    }
    let new = here(json!({ "do": "start", "text": "Hi", "folder": place.project, "limit": 5.0 }));
    assert_eq!(new["ok"], true, "{new}");

    // A command is allowed once, and only if this server lets the other one
    let ask = || place.agent(&id)["asks"][0]["id"].clone();
    let wish = || {
        let waiting = place.wish(&id, "Bash", json!({ "command": "make" }));
        place.until(&id, "asking", |a| a["asks"][0].is_object());
        waiting
    };
    let waiting = wish();
    let allow = |allow: bool, how: &str| {
        by(
            &linked(allow),
            json!({ "do": "allow", "id": id, "ask": ask(), "how": how }),
        )
    };
    let answer = json!({ "do": "answer", "id": id, "ask": ask(), "text": "yes" });
    assert_eq!(here(answer)["ok"], false);
    assert_eq!(allow(false, "once")["ok"], false);
    assert_eq!(allow(true, "always")["ok"], false);
    assert_eq!(allow(true, "once")["ok"], true);
    assert_eq!(waiting.join().unwrap()["behavior"], "allow");
    let waiting = wish();
    assert_eq!(allow(true, "no")["ok"], true);
    assert_eq!(waiting.join().unwrap()["behavior"], "deny");
    place.go();
}

#[test]
fn a_request_that_comes_twice_starts_one_agent() {
    let place = Place::new();
    let new = json!({ "do": "start", "text": "Hi", "folder": place.project, "once": "n-1" });
    let first = place.ok(new.clone());
    assert_eq!(place.ok(new)["id"], first["id"]);
    assert_eq!(place.office.desks().len(), 1);
}

#[test]
fn a_branch_from_elsewhere_brings_no_rules_until_a_person_trusts_it() {
    let (main, nas) = two();
    let folder = nas.project.display().to_string();
    let trust = json!({ "do": "trust", "folder": folder, "on": true });
    nas.ok(trust.clone());
    let id = main.start("Hello", true);
    main.is(&id, "done");
    let new = main.move_to(&id, &nas);
    let hello = |times: usize| {
        nas.ok(json!({ "do": "send", "id": new, "text": "Hello" }));
        nas.until(&new, "done", |_| nas.texts(&new).len() == 2 + 2 * times);
        nas.is(&new, "done");
        nas.file("args")
    };
    assert_eq!(nas.agent(&new)["trusted"], false);
    assert!(!hello(1).contains("project,local"));
    nas.ok(json!({ "do": "trust", "folder": nas.bin, "on": true }));
    assert_eq!(nas.agent(&new)["trusted"], false);
    nas.ok(trust);
    assert_eq!(nas.agent(&new)["trusted"], true);
    assert!(hello(2).contains("project,local"));
}

#[test]
fn a_role_gives_another_server_no_more_than_the_usual_limits() {
    let place = Place::new();
    place.ok(json!({ "do": "role-save", "name": "Big", "text": "Think", "limit": 100.0, "minutes": 600 }));
    let new = json!({ "do": "start", "text": "Hi", "folder": place.project, "role": "Big" });
    let there = place.as_main(new.clone())["id"].clone();
    let agent = place.agent(there.as_str().unwrap());
    assert_eq!(
        (&agent["limit"], &agent["minutes"]),
        (&json!(5.0), &json!(60))
    );
    let here = place.ok(new)["id"].clone();
    let agent = place.agent(here.as_str().unwrap());
    assert_eq!(
        (&agent["limit"], &agent["minutes"]),
        (&json!(100.0), &json!(600))
    );
}

#[test]
fn everything_that_a_merge_brings_is_shown() {
    let (main, nas) = two();
    // Only the first server has this commit
    fs::write(main.project.join("own.txt"), "x\n").unwrap();
    crate::git::commit(&main.project, "Not sent", "").unwrap();
    let id = main.start("write it", true);
    main.is(&id, "done");
    let new = main.move_to(&id, &nas);
    let files = nas.agent(&new)["branch"]["files"].clone();
    let paths: Vec<_> = files
        .as_array()
        .unwrap()
        .iter()
        .map(|f| &f["path"])
        .collect();
    assert_eq!(paths, ["new.txt", "own.txt"]);
}

#[test]
fn a_merged_agent_can_work_and_merge_again_after_a_cancelled_move() {
    let (main, nas) = two();
    let id = main.start("write it", true);
    main.is(&id, "done");
    main.ok(json!({ "do": "merge", "id": id }));
    let (journey, _) = main.pack_for(&id, &nas);
    main.ok(json!({ "do": "move-cancel", "id": id, "move": journey }));
    main.ok(json!({ "do": "send", "id": id, "text": "Hi" }));
    main.until(&id, "done", |_| main.texts(&id).len() == 4);
    let agent = main.is(&id, "done");
    assert_eq!(agent["branch"]["merged"], json!(null));
    main.ok(json!({ "do": "merge", "id": id }));
}

#[test]
fn a_move_can_be_cancelled_without_the_name_of_the_agent() {
    let (main, nas) = two();
    let id = main.start("Hello", true);
    main.is(&id, "done");
    let (journey, size) = main.pack_for(&id, &nas);
    main.carry_to(&id, &nas, &journey);
    assert_eq!(nas.land(&journey, size)["ok"], true);
    nas.ok(json!({ "do": "move-cancel", "move": "v0" }));
    assert_eq!(nas.office.desks().len(), 1);
    nas.ok(json!({ "do": "move-cancel", "move": journey }));
    assert_eq!(nas.office.desks().len(), 0);
    assert!(!nas.branches().contains("hello"));
}

#[test]
fn a_large_record_is_cut_and_what_waits_can_be_taken_back() {
    let (main, nas) = two();
    let id = main.start("Hello", false);
    main.is(&id, "done");
    let long = "x".repeat(100_001);
    let wide = "x".repeat(5_000);
    let landed = main.land_changed(&id, &nas, |pack| {
        let agent = &mut pack["agent"];
        agent["task"] = long.clone().into();
        agent["summary"] = long.clone().into();
        let file = json!({ "path": "a", "plus": 1, "minus": 0 });
        let step = json!({ "id": wide, "title": wide, "goal": wide, "status": "queued",
            "by": "agent", "progress": null, "about": wide, "note": wide, "files": vec![file; 1001],
            "start": null, "end": null });
        agent["steps"] = vec![step; 100].into();
        agent["log"] = vec![json!({ "t": 1, "level": "info", "text": wide }); 300].into();
        let waits = json!({ "id": "m1", "text": long, "with": agent["with"], "answer": true });
        agent["queue"] = vec![waits; 101].into();
        agent["status"] = "paused".into();
    });
    let new = landed["id"].as_str().unwrap();
    let agent = nas.agent(new);
    assert_eq!(agent["task"].as_str().unwrap().len(), 100_000);
    assert_eq!(agent["summary"].as_str().unwrap().len(), 100_000);
    assert_eq!(agent["steps"].as_array().unwrap().len(), 60);
    let step = &agent["steps"][0];
    for (field, most) in [
        ("id", 210),
        ("title", 210),
        ("goal", 210),
        ("about", 4000),
        ("note", 4000),
    ] {
        let long = step[field].as_str().unwrap().len();
        assert!((200..=most).contains(&long), "{field}: {long}");
    }
    assert_eq!(agent["log"].as_array().unwrap().len(), 200);
    assert!(agent["log"].to_string().len() < 100_000);
    assert_eq!(agent["queue"].as_array().unwrap().len(), 100);
    assert_eq!(agent["queue"][0]["text"].as_str().unwrap().len(), 100_000);

    let journey = agent["moving"]["id"].clone();
    nas.ok(json!({ "do": "move-go", "id": new, "move": journey }));
    nas.ok(json!({ "do": "clear", "id": new }));
    assert_eq!(nas.agent(new)["queue"], json!([]));
}

#[test]
fn a_move_that_cannot_end_can_be_tried_again() {
    let (main, nas) = two();
    let id = main.start("Hello", false);
    let chat = main.is(&id, "done")["chat"].as_str().unwrap().to_string();
    let (journey, size) = main.pack_for(&id, &nas);
    main.carry_to(&id, &nas, &journey);
    let new = nas.land(&journey, size)["id"].clone();
    // The chat cannot be written to, and the agent leaves all the same
    let file = main.office.files.state.join(format!("chats/{chat}.jsonl"));
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    main.ok(json!({ "do": "move-done", "id": id, "move": journey }));

    let go = json!({ "do": "move-go", "id": new, "move": journey, "on": true });
    nas.office.files.set_key("").unwrap();
    assert!(nas.refused(go.clone()).contains("API key"));
    nas.office.files.set_key("a-key-for-tests").unwrap();
    nas.ok(go);
    nas.is(new.as_str().unwrap(), "done");
}

#[test]
fn an_agent_is_packed_when_nothing_else_changes_it() {
    let (main, _) = two();
    let id = main.start("Hello", false);
    main.is(&id, "done");
    thread::scope(|s| {
        let change = main.office.changing.read().unwrap();
        let pack = json!({ "do": "move-pack", "id": id, "server": "nas" });
        let packed = s.spawn(|| main.ok(pack));
        thread::sleep(Duration::from_millis(100));
        assert_eq!(main.agent(&id)["moving"], json!(null));
        drop(change);
        packed.join().unwrap();
    });
    assert_eq!(main.agent(&id)["moving"]["server"], "nas");
}

#[test]
fn an_agent_hears_about_its_move_also_if_the_first_run_fails() {
    let (main, nas) = two();
    let id = main.start("Hello", false);
    main.is(&id, "done");
    let new = main.move_to(&id, &nas);
    let program = nas.bin.join("claude");
    fs::set_permissions(&program, fs::Permissions::from_mode(0o644)).unwrap();
    nas.ok(json!({ "do": "send", "id": new, "text": "Hi" }));
    nas.is(&new, "failed");
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    nas.ok(json!({ "do": "send", "id": new, "text": "Hi" }));
    nas.is(&new, "done");
    assert!(nas.file("prompts").contains("You were moved here"));
}

#[test]
fn a_move_presses_no_buttons_for_work_that_was_done_before() {
    let (main, nas) = two();
    let button = json!({ "do": "button-save", "name": "Look", "text": "Look at it", "auto": true });
    main.ok(button.clone());
    nas.ok(button);
    let id = main.start("write it", true);
    main.until(&id, "done with the button", |_| main.texts(&id).len() == 4);
    main.is(&id, "done");
    let new = main.move_to(&id, &nas);
    fs::write(nas.bin.join("claude"), CLAUDE.replace("*write*", "*never*")).unwrap();
    nas.ok(json!({ "do": "send", "id": new, "text": "Hi" }));
    nas.until(&new, "done", |_| nas.texts(&new).len() >= 6);
    nas.is(&new, "done");
    assert_eq!(nas.texts(&new)[4..], ["Hi", "Hello there"]);
}

#[test]
fn what_is_being_sent_is_not_old() {
    let (main, nas) = two();
    let id = main.start("Hello", false);
    main.is(&id, "done");
    let (journey, _) = main.pack_for(&id, &nas);
    let file = main.office.files.leaving().join(format!("{journey}.pack"));
    let old = std::time::SystemTime::now() - Duration::from_secs(61 * 60);
    let opened = fs::File::options().write(true).open(&file).unwrap();
    opened.set_modified(old).unwrap();
    main.carry_to(&id, &nas, &journey);
    main.office.tidy_moves();
    assert!(file.exists());
}

#[test]
fn the_whole_record_goes_along() {
    let (main, nas) = two();
    let id = main.start("Hello", false);
    main.is(&id, "done");
    let landed = main.land_changed(&id, &nas, |pack| {
        let agent = &mut pack["agent"];
        agent["role"] = json!({ "name": "Tester", "text": "Test it" });
        agent["tests"] = "All passed".into();
        agent["plan_changed"] = true.into();
        agent["due"] = true.into();
        let with = json!({ "model": "local:gone", "effort": "low", "thinking": false });
        agent["queue"] = json!([{ "id": "m1", "text": "Next", "with": with, "auto": true }]);
        let step = json!({ "id": "s1", "title": "One", "goal": "", "status": "queued",
            "by": "agent", "progress": null, "about": "", "note": "", "start": null, "end": null,
            "files": [{ "path": "a", "plus": 1, "minus": 0 }] });
        agent["steps"] = vec![step; 1].into();
    });
    let agent = nas.agent(landed["id"].as_str().unwrap());
    assert_eq!(
        agent["role"],
        json!({ "name": "Tester", "text": "Test it" })
    );
    assert_eq!(agent["tests"], "All passed");
    assert_eq!(
        (&agent["plan_changed"], &agent["due"]),
        (&json!(true), &json!(true))
    );
    let waits = &agent["queue"][0];
    assert_eq!(
        (&waits["text"], &waits["auto"]),
        (&json!("Next"), &json!(true))
    );
    assert_ne!(waits["id"], "m1");
    assert_eq!(waits["with"], agent["with"]);
    assert_eq!(agent["steps"][0]["files"][0]["path"], "a");
}

#[test]
fn every_chat_of_the_conversation_goes_along_and_no_other() {
    let (main, nas) = two();
    let other = main.start("Not this one", false);
    main.is(&other, "done");
    let id = main.start("The first chat", false);
    main.is(&id, "done");
    main.ok(json!({ "do": "new-chat", "id": id }));
    main.ok(json!({ "do": "send", "id": id, "text": "The second chat" }));
    main.until(&id, "done", |_| main.texts(&id).len() == 2);
    main.is(&id, "done");
    let new = main.move_to(&id, &nas);
    assert_eq!(nas.texts(&new), ["The second chat", "Hello there"]);
    let chats = nas.ok(json!({ "get": "chats" }))["chats"].clone();
    assert_eq!(chats.as_array().unwrap().len(), 2, "{chats}");
    let agent = nas.agent(&new);
    let from = main.office.files.chats();
    for chat in chats.as_array().unwrap() {
        assert!(
            from.iter()
                .all(|c| chat["id"] != c.id && chat["session"] != c.session)
        );
        assert_eq!(chat["agent"], new);
        for same in ["folder", "session", "with", "role", "title"] {
            assert_eq!(chat[same], agent[same], "{same}");
        }
        // This conversation has not begun here
        assert_eq!((&chat["spent"], &chat["used"]), (&json!(0.0), &json!(0)));
    }
    nas.ok(json!({ "do": "send", "id": new, "text": "Hi" }));
    nas.is(&new, "done");
    let prompt = nas.file("prompts");
    assert!(prompt.contains("The first chat") && !prompt.contains("Not this one"));
}

#[test]
fn a_move_cancelled_while_it_is_packed_leaves_nothing() {
    let (main, _) = two();
    let id = main.start("Hello", true);
    main.is(&id, "done");
    // Git runs this for each file that it adds, which gives time to cancel
    let tree = PathBuf::from(main.agent(&id)["branch"]["tree"].as_str().unwrap());
    git(
        &main.project,
        &["config", "filter.slow.clean", "sleep 0.5; cat"],
    );
    fs::write(tree.join(".gitattributes"), "slow.txt filter=slow\n").unwrap();
    fs::write(tree.join("slow.txt"), "x\n").unwrap();
    let have = crate::git::newest(&main.project);
    thread::scope(|s| {
        let pack = json!({ "do": "move-pack", "id": id, "server": "nas", "have": have });
        let packed = s.spawn(|| main.refused(pack));
        let agent = main.until(&id, "being packed", |a| a["moving"].is_object());
        let journey = agent["moving"]["id"].clone();
        main.ok(json!({ "do": "move-cancel", "id": id, "move": journey }));
        assert_eq!(packed.join().unwrap(), "The move was cancelled.");
    });
    assert_eq!(main.left(), 0);
    assert_eq!(main.agent(&id)["moving"], json!(null));
}

//! Commands that the person runs from an answer.

use super::{moves::linked, *};

impl Place {
    fn run(&self, id: &str, text: &str) -> Value {
        self.ok(json!({ "do": "run", "id": id, "text": text }))["run"].clone()
    }

    fn output(&self, id: &str, looks: impl Fn(&Value) -> bool) -> Value {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            let run = self.ok(json!({ "get": "run", "id": id }))["run"].clone();
            if looks(&run) {
                return run;
            }
            assert!(Instant::now() < until, "{run}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// The run when all of it is over. It may have taken less than a millisecond.
    fn ended(&self, id: &str) -> Value {
        let over = || self.office.last_command(id).is_some_and(|s| s.over);
        self.output(id, |_| over());
        self.output(id, |_| true)
    }
}

#[test]
fn a_command_runs_in_the_folder_of_the_agent() {
    let place = Place::new();
    let id = place.start("Hello", true);
    place.is(&id, "done");
    assert_eq!(
        place.ok(json!({ "get": "run", "id": id }))["run"],
        Value::Null
    );
    let text = "pwd; echo oops >&2; echo \"$HOME\"; read x; exit 3";
    let run = place.run(&id, text);
    assert_eq!(
        (&run["state"], &run["command"]),
        (&json!("running"), &json!(text))
    );
    let run = place.ended(&id);
    let tree = place.agent(&id)["branch"]["tree"].clone();
    assert_eq!(run["folder"], tree);
    let home = place.office.files.home.display().to_string();
    assert_eq!(
        run["output"],
        format!("{}\noops\n{home}\n", tree.as_str().unwrap())
    );
    assert_eq!((&run["state"], &run["code"]), (&json!("ended"), &json!(3)));
    let agent = place.agent(&id);
    assert!(agent["log"].to_string().contains("You ran a command: pwd"));
    assert_eq!(place.texts(&id).len(), 2, "the agent hears nothing of it");
}

#[test]
fn a_command_is_stopped_with_all_that_it_started() {
    let place = Place::new();
    let id = place.start("Hello", false);
    place.is(&id, "done");
    place.refused(json!({ "do": "run-stop", "id": id }));
    place.run(&id, "trap '' TERM INT; echo begun; sleep 60 & sleep 60");
    place.output(&id, |run| run["output"] == "begun\n");
    let refused = place.refused(json!({ "do": "run", "id": id, "text": "ls" }));
    assert!(refused.contains("still runs"));
    place.ok(json!({ "do": "run-stop", "id": id }));
    let run = place.ended(&id);
    assert_eq!(
        (&run["state"], &run["output"]),
        (&json!("stopped"), &json!("begun\n"))
    );
    assert!(run["took"].as_u64().unwrap() < 10_000);

    // What it leaves in the background ends too, and holds nothing up
    place.run(&id, "sleep 60 & echo $!");
    let run = place.ended(&id);
    assert_eq!(run["state"], "ended");
    let pid = run["output"].as_str().unwrap().trim();
    let until = Instant::now() + Duration::from_secs(5);
    let lives = || {
        let stat = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        !stat.is_empty() && !stat.contains(") Z")
    };
    while lives() {
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn only_a_person_who_may_allow_commands_runs_one() {
    let place = Place::new();
    let id = place.start("Hello", false);
    place.is(&id, "done");
    let run = json!({ "do": "run", "id": id, "text": "echo hi" });
    let program = Caller {
        by: By {
            kind: Kind::Agent,
            name: "x".into(),
        },
        ..alex()
    };
    assert!(place.office.answer_request(&program, run.clone()).is_err());
    assert!(
        place
            .office
            .answer_request(&linked(false), run.clone())
            .is_err()
    );
    assert!(place.ok(json!({ "get": "run", "id": id }))["run"].is_null());
    place.office.answer_request(&linked(true), run).unwrap();
    assert_eq!(place.ended(&id)["output"], "hi\n");
    place.refused(json!({ "do": "run", "id": id, "text": "ls \u{202e}x" }));
}

#[test]
fn a_command_does_not_undo_a_merge() {
    let place = Place::new();
    let id = place.start("write", true);
    place.is(&id, "done");
    place.run(&id, "sleep 60");
    let refused = place.refused(json!({ "do": "merge", "id": id }));
    assert!(refused.contains("still runs"), "{refused}");
    place.ok(json!({ "do": "run-stop", "id": id }));
    place.ended(&id);
    place.ok(json!({ "do": "merge", "id": id }));
    let before = place.agent(&id)["branch"].clone();
    place.run(&id, "cat new.txt");
    let run = place.ended(&id);
    assert_eq!(run["output"], "hello\n");
    assert_eq!(run["folder"], place.project.display().to_string());
    assert_eq!(place.agent(&id)["branch"], before);
}

#[test]
fn a_command_ends_before_its_agent_is_removed() {
    let place = Place::new();
    let id = place.start("Hello", true);
    place.is(&id, "done");
    place.run(&id, "while true; do date >>busy.txt; mkdir -p a/b; done");
    let tree = place.agent(&id)["branch"]["tree"]
        .as_str()
        .unwrap()
        .to_string();
    place.ok(json!({ "do": "remove", "id": id }));
    assert!(!Path::new(&tree).exists());

    // Also one that works in the project itself, whose folder stays
    let id = place.start("Hello", false);
    place.is(&id, "done");
    place.run(&id, "echo $$; sleep 60; echo");
    let run = place.output(&id, |run| run["output"] != "");
    let process = Path::new("/proc").join(run["output"].as_str().unwrap().trim());
    assert!(process.exists());
    place.ok(json!({ "do": "remove", "id": id }));
    assert!(!process.exists(), "it has ended by then");
}

#[test]
fn what_gets_away_does_not_keep_a_command_open() {
    let place = Place::new();
    let id = place.start("Hello", false);
    place.is(&id, "done");
    // It prints for ever, in a group of its own
    let loud = "setsid bash -c 'while echo x; do sleep 0.05; done' &\nsleep 0.2";
    place.run(&id, loud);
    assert_eq!(place.ended(&id)["state"], "ended");
    // The end of a command that was stopped does not count for the next one
    place.run(&id, "sleep 60");
    place.ok(json!({ "do": "run-stop", "id": id }));
    let until = Instant::now() + Duration::from_secs(5);
    let next = json!({ "do": "run", "id": id, "text": "sleep 0.5; echo next" });
    while place.ask(next.clone())["ok"] == false {
        assert!(Instant::now() < until);
    }
    assert_eq!(place.ended(&id)["output"], "next\n");
}

#[test]
fn a_command_that_takes_too_long_is_ended() {
    let place = Place::new();
    let id = place.start("Hello", false);
    place.is(&id, "done");
    let run = |text: &str| {
        let longest = Duration::from_millis(700);
        place.office.run_at_most(longest, &id, text).unwrap();
        place.ended(&id)
    };
    assert_eq!(run("sleep 0.1; echo fine")["state"], "ended");
    let slow = run("echo begun; sleep 30");
    assert_eq!(slow["state"], "too_long");
    assert_eq!(slow["output"], "begun\n");
    let took = slow["took"].as_u64().unwrap();
    assert!((700..10_000).contains(&took), "{took}");
}

#[test]
fn the_page_hears_what_comes_out_and_nothing_when_all_is_quiet() {
    let place = Place::new();
    let id = place.start("Hello", false);
    place.is(&id, "done");
    // Long after the last news, and long before the end
    place.run(&id, "sleep 0.8; echo late; sleep 60");
    let run = place.output(&id, |run| run["output"] == "late\n");
    assert_eq!(run["state"], "running");
    let events = &place.office.events;
    let last = events.wait(0, Duration::ZERO)[0].seq;
    thread::sleep(Duration::from_millis(900));
    let news = events.wait(last, Duration::ZERO);
    let news = news.iter().filter(|e| e.kind == "run").count();
    assert_eq!(news, 0, "nothing came out");
    place.ok(json!({ "do": "run-stop", "id": id }));
    place.ended(&id);
}

#[test]
fn only_the_end_of_a_long_output_is_kept_and_that_is_said() {
    let place = Place::new();
    let id = place.start("Hello", false);
    place.is(&id, "done");
    // What comes after the cut is short, and does not hide that something is missing
    place.run(
        &id,
        "head -c 70000 /dev/zero | tr '\\0' a; sleep 0.3; echo end",
    );
    let run = place.ended(&id);
    assert_eq!(run["cut"], true);
    let output = run["output"].as_str().unwrap();
    assert_eq!(output.len(), crate::settings::RUN_SHOWN);
    assert!(output.ends_with("aend\n"));
    place.run(&id, "echo short");
    assert_eq!(place.ended(&id)["cut"], false);
}

#[test]
fn what_a_command_prints_just_before_it_ends_is_not_lost() {
    let place = Place::new();
    let id = place.start("Hello", false);
    place.is(&id, "done");
    // It ends long before all of this has been read
    place.run(&id, "seq 1 8000");
    let run = place.ended(&id);
    let lines: Vec<_> = run["output"].as_str().unwrap().lines().collect();
    assert_eq!((lines.len(), lines.last()), (8000, Some(&"8000")));
    assert_eq!(run["cut"], false);
}

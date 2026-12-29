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
}

const ENDED: fn(&Value) -> bool = |run| run["state"] != "running" && run["took"] != 0;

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
    let run = place.output(&id, ENDED);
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
    let run = place.output(&id, ENDED);
    assert_eq!(
        (&run["state"], &run["output"]),
        (&json!("stopped"), &json!("begun\n"))
    );
    assert!(run["took"].as_u64().unwrap() < 10_000);

    // What it leaves in the background ends too, and holds nothing up
    place.run(&id, "sleep 60 & echo $!");
    let run = place.output(&id, ENDED);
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
    assert_eq!(place.output(&id, ENDED)["output"], "hi\n");
    place.refused(json!({ "do": "run", "id": id, "text": "ls \u{202e}x" }));
}

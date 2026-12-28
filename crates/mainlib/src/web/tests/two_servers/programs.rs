//! The program of a plugin that asks itself on the other server, without a page.

use std::os::unix::net::UnixListener;

use plugin_kit::{Answer, Caller, Events, Link, Program, Refusal, Server};

use super::*;
use crate::{plugins::live::tests::put, web::program_links};

#[derive(Default)]
struct Helper {
    events: Events,
    link: Link,
    closed: bool,
}

impl Program for Helper {
    fn answer(&self, caller: &Caller, request: Value) -> Answer {
        match request["do"].as_str() {
            Some("refuse") => Err(Refusal::new("No.").hint("Ask again.")),
            _ => Ok(json!({ "from": caller, "got": request })),
        }
    }
    fn events(&self) -> Option<&Events> {
        Some(&self.events)
    }
    fn is_open_to_programs(&self) -> bool {
        !self.closed
    }
    fn link(&self) -> Option<&Link> {
        Some(&self.link)
    }
}

/// The plugin "notes" of alex on this site, with this permission besides tiles.
fn add(site: &Site, allowed: &str, closed: bool) -> Arc<Helper> {
    let places = &site.app.plugins.places;
    put(places);
    for file in [places.manifest_of("notes"), places.settings_of("notes")] {
        let text = fs::read_to_string(&file).unwrap();
        fs::write(&file, text.replace("[tiles]", allowed)).unwrap();
    }
    site.app.plugins.refresh();
    let socket = places.socket_of("notes", 7);
    fs::create_dir_all(socket.parent().unwrap()).unwrap();
    let listener = UnixListener::bind(socket).unwrap();
    let program = Arc::new(Helper {
        closed,
        ..Helper::default()
    });
    let mine = program.clone();
    std::thread::spawn(move || plugin_kit::serve(&listener, mine));
    tokio::spawn(program_links::keep(site.app.clone()));
    program
}

async fn until(what: &str, test: impl Fn() -> bool) {
    for _ in 0..1500 {
        if test() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("waited too long for {what}");
}

fn nas(up: bool) -> Vec<Server> {
    let name = "nas".into();
    vec![Server {
        name,
        up,
        allow: false,
    }]
}

/// Both have it. The first is the one on main.
async fn both(more: &str, closed: bool) -> (Two, Arc<Helper>, Arc<Helper>) {
    let two = Two::sharing(more).await;
    let there = add(&two.nas, "[tiles, link]", closed);
    let here = add(&two.main, "[tiles, link]", false);
    (two, here, there)
}

/// A program waits in its own thread for an answer.
async fn ask(here: &Arc<Helper>, request: Value) -> Answer {
    let here = here.clone();
    let asked = tokio::task::spawn_blocking(move || here.link.ask("nas", request));
    asked.await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_asks_itself_on_the_other_server() {
    let (two, here, there) = both(" --agents --allow-once", false).await;
    until("the link", || {
        here.link.servers().first().is_some_and(|nas| nas.up)
    })
    .await;
    // The person may, on the page.
    assert!(here.link.servers()[0].allow);
    let forged = json!({ "do": "add", "id": "n1", "via": { "allow": true }, "program": false });
    let answer = ask(&here, forged.clone()).await.unwrap();
    // It is never taken for the person, and cannot allow anything, whatever the key says.
    assert_eq!(
        answer["from"],
        json!({ "user": "alex", "by": { "kind": "plugin", "name": "notes" },
            "via": { "server": "box", "allow": false } })
    );
    assert_eq!(answer["got"], forged);
    let no = ask(&here, json!({ "do": "refuse" })).await.unwrap_err();
    assert_eq!(no, Refusal::new("No.").hint("Ask again."));
    // nas is linked to nobody
    assert!(there.link.servers().is_empty());

    let cookie = two.nas.cookie("alex").await;
    let (_, log) = two.nas.send(request("GET", "/api/log", &cookie, "")).await;
    let lines = log["lines"].as_array().unwrap();
    let line = lines.iter().find(|one| one["action"] == "Notes: add");
    assert_eq!(line.expect("in the log")["via"], "plugin on box");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_follows_itself_until_nas_is_gone() {
    let (mut two, here, there) = both(" --agents", false).await;
    until("the link", || here.link.servers() == nas(true)).await;
    let mine = here.clone();
    let (send, mut heard) = tokio::sync::mpsc::unbounded_channel();
    std::thread::spawn(move || {
        let events = mine.link.events("nas", 0).unwrap();
        loop {
            match events.next(Duration::from_secs(20)) {
                Ok(Some(event)) => drop(send.send(event.kind)),
                Ok(None) => panic!("nothing came"),
                Err(refusal) => {
                    let _ = send.send(refusal.code.unwrap());
                    return;
                }
            }
        }
    });
    assert_eq!(heard.recv().await.unwrap(), "again");
    there.events.push("note", json!({ "id": "n1" }));
    assert_eq!(heard.recv().await.unwrap(), "note");
    two.switch_off();
    assert_eq!(heard.recv().await.unwrap(), "server_offline");
    until("nas to be offline", || here.link.servers() == nas(false)).await;
    let refusal = ask(&here, json!({})).await.unwrap_err();
    assert_eq!(refusal.code.unwrap(), "server_offline");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_was_never_heard_is_offline() {
    let (mut two, here, _) = both(" --agents", false).await;
    until("the link", || here.link.servers() == nas(true)).await;
    let far = two.main.app.links.find("nas").unwrap();
    two.switch_off();
    far.forget();
    let refusal = ask(&here, json!({})).await.unwrap_err();
    assert_eq!(refusal.code.as_deref(), Some("server_offline"));
}

#[tokio::test(flavor = "multi_thread")]
async fn programs_get_only_what_was_allowed() {
    // The program there is not made for it
    let (two, here, _) = both(" --agents", true).await;
    until("the link", || here.link.servers() == nas(true)).await;
    let refusal = ask(&here, json!({})).await.unwrap_err();
    assert_eq!(
        refusal.error,
        "This plugin cannot be used from another server."
    );

    // It stops there, which may be over in a moment
    let socket = two.nas.app.plugins.places.socket_of("notes", 7);
    fs::remove_file(socket).unwrap();
    let refusal = ask(&here, json!({})).await.unwrap_err();
    assert_eq!(refusal.code.as_deref(), Some("no_answer"));

    // It is turned off there
    let settings = two.nas.app.plugins.places.settings_of("notes");
    let text = fs::read_to_string(&settings).unwrap();
    fs::write(&settings, text.replace("on: true", "on: false")).unwrap();
    two.nas.app.plugins.refresh();
    until("nas to be left out", || here.link.servers().is_empty()).await;
    fs::write(&settings, text).unwrap();
    two.nas.app.plugins.refresh();
    until("nas again", || here.link.servers() == nas(true)).await;

    // The permission is taken away while it is connected
    let settings = two.main.app.plugins.places.settings_of("notes");
    let text = fs::read_to_string(&settings).unwrap();
    fs::write(&settings, text.replace("[tiles, link]", "[tiles]")).unwrap();
    two.main.app.plugins.refresh();
    until("the end", || here.link.servers().is_empty()).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(here.link.servers().is_empty(), "it was linked again");

    // The key does not share agents, or the plugin was never allowed to
    let two = Two::new().await;
    let without = add(&two.main, "[tiles, link]", false);
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(without.link.servers().is_empty());
    let two = Two::sharing(" --agents").await;
    let without = add(&two.main, "[tiles]", false);
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(without.link.servers().is_empty());
}

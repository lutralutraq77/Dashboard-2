//! The program of the AI Box plugin. The dashboard starts one for each person who may use it, as
//! that person. AGENTS.md in this folder says where things are.
//!
//! It is a library, because the program of the Agents plugin has the same boxes: see `Door`.

mod api;
mod boxes;
mod chat;
mod commands;
mod desk;
mod door;
mod files;
mod folders;
mod found;
mod github;
mod options;
mod outside;
mod past;
mod planning;
mod record;
mod settings;
mod shell;
mod sites;
#[cfg(test)]
mod testing;
mod uploads;
#[cfg(test)]
mod whole_tests;

use std::{
    env,
    io::{self, Read, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    path::Path,
    process::ExitCode,
    sync::Arc,
};

pub use door::Door;
use files::Files;
use plugin_kit::{By, Caller, Kind, Message};
use serde_json::{Value, json};

/// The ids of the plugins that have a door to the boxes.
pub const AI_BOX: &str = "ai-box";
pub const AGENTS: &str = "agent-tasks";

const HELP: &str = "The program of the dashboard's AI Box plugin.

  mainlib-ai-box do \"COMMAND\" [--as NAME]   one command, answered with JSON; start with: help

  mainlib-ai-box        answers the dashboard (systemd starts this)";

const NOT_THERE: &str = "The AI Box plugin does not run for this person. Open its page once, or an \
     administrator can look at: sudo mainlib plugin list";

pub fn main() -> ExitCode {
    let words: Vec<String> = env::args().skip(1).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let result = match words[..] {
        [] => serve().map(|()| true),
        ["do", text] => command(text, "An agent"),
        ["do", text, "--as", name] => command(text, name),
        _ => {
            println!("{HELP}");
            Ok(true)
        }
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn serve() -> Result<(), String> {
    let door = Door::new(Files::of_this_person()?.home, AI_BOX);
    // Without them it goes on, and each request tries again
    let _ = door.open();
    plugin_kit::run(Arc::new(door))
}

/// `mainlib-ai-box do "COMMAND"`: asks the program that already runs, as an agent.
fn command(text: &str, name: &str) -> Result<bool, String> {
    let files = Files::of_this_person()?;
    let by = By {
        kind: Kind::Agent,
        name: name.into(),
    };
    let message = Message {
        caller: Caller {
            user: String::new(),
            by,
            via: None,
        },
        request: json!({ "do": "command", "text": text }),
        link: None,
    };
    let answer = ask(&files.socket(), &message).map_err(|_| NOT_THERE)?;
    println!("{answer:#}");
    Ok(answer["ok"] == true)
}

fn ask(socket: &Path, message: &Message) -> io::Result<Value> {
    let mut stream = UnixStream::connect(socket)?;
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    stream.write_all(&line)?;
    stream.shutdown(Shutdown::Write)?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer)?;
    Ok(serde_json::from_str(&answer)?)
}

//! The program of the Files plugin. The dashboard starts one for each person who may use it, as that
//! person. AGENTS.md in this folder says where things are.

mod agents;
mod api;
mod change;
mod commands;
mod crc;
mod disks;
mod finding;
mod folder;
mod jobs;
mod keeper;
mod look;
mod passes;
mod paths;
mod project;
mod secrets;
mod sending;
mod sides;
mod staging;
mod store;
#[cfg(test)]
mod testing;
mod text;
mod tile;
mod trash;
mod tree;
mod undo;
mod uploads;
mod versions;
#[cfg(test)]
mod whole_tests;
mod zip;

use std::{env, path::PathBuf, process::ExitCode, sync::Arc, thread, time::Duration};

use nix::sys::stat::{Mode, umask};

const HELP: &str = "The program of the dashboard's Files plugin.

  mainlib-files        answers the dashboard (systemd starts this)

Agents use it with the commands of the dashboard: mainlib do \"files help\"";

const HOUR: Duration = Duration::from_secs(3600);

fn main() -> ExitCode {
    if env::args().len() > 1 {
        println!("{HELP}");
        return ExitCode::SUCCESS;
    }
    match serve() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn serve() -> Result<(), String> {
    // Every file here is made with the rights that it is to have
    umask(Mode::empty());
    let home = env::var_os("HOME").map(PathBuf::from);
    let home = home.ok_or("HOME says no home folder.")?;
    let keeper = keeper::Keeper::open(&home)?;
    keeper.resume();
    let tidy = keeper.clone();
    thread::spawn(move || {
        loop {
            tidy.tidy();
            thread::sleep(HOUR);
        }
    });
    plugin_kit::run(Arc::new(api::Api(keeper)))
}

//! The program of the Agents plugin. The dashboard starts one for each person who may use it,
//! as that person. AGENTS.md in this folder says where things are.

mod api;
mod attach;
mod auto;
mod boxes;
mod claude;
mod commands;
mod files;
mod git;
mod helpers;
mod helping;
mod link;
mod lists;
mod local;
mod memory;
mod models;
mod moves;
mod office;
mod once;
mod plan;
mod record;
mod run;
mod settings;
mod shell;
mod step;
mod stream;
#[cfg(test)]
mod testing;
mod tools;
mod tries;
mod update;
#[cfg(test)]
mod whole_tests;

use std::{env, process::ExitCode, sync::Arc};

const HELP: &str = "The program of the dashboard's Agents plugin.

  mainlib-agents        answers the dashboard (systemd starts this)
  mainlib-agents step   runs one AI step: JSON in on standard input, one line of JSON out
  mainlib-agents mcp    the tools an agent reports with (Claude's program starts this)
  mainlib-agents note   tells an agent its pinned note while it works (the same)";

fn main() -> ExitCode {
    let result = match env::args().nth(1).as_deref() {
        None => serve(),
        Some("mcp") => {
            tools::serve();
            Ok(())
        }
        Some("note") => {
            tools::note(env::args().nth(2).as_deref().unwrap_or_default());
            Ok(())
        }
        Some("step") => step::command(),
        Some(_) => {
            println!("{HELP}");
            Ok(())
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn serve() -> Result<(), String> {
    let files = files::Files::of_this_person()?;
    let path = claude::persons_path(&files.home);
    let office = office::Office::open(files, path, run::own_program()?);
    office.answer_tools()?;
    office.look_after_program();
    office.look_after_plan();
    office.revive();
    office.look_after_helpers();
    plugin_kit::run(Arc::new(api::Api(office)))
}

//! The earlier chats of a project. The newest chat is in the project's own file; the others are
//! each in a file of their own, and are read when someone looks at them.

use std::fs;

use plugin_kit::Refusal;
use serde_json::json;

use crate::{
    boxes::{Boxes, Done},
    files::{load, save},
    record::{Kept, Past, Project, newest},
    settings::CHATS,
};

pub fn no_such() -> Refusal {
    Refusal::new("There is no such chat.")
        .field("chat")
        .hint("It may have been deleted.")
}

impl Boxes {
    fn kept(&self, id: &str, n: u64) -> Result<Kept, Refusal> {
        load(&self.files.chat(id, n)).ok_or_else(no_such)
    }

    /// What was said in an earlier chat.
    pub fn past(&self, id: &str, n: u64) -> Done {
        // Its number names a file, so it has to be one of the project's own
        let past = self
            .state()
            .project(id)?
            .past
            .iter()
            .find(|p| p.n == n)
            .cloned();
        let past = past.ok_or_else(no_such)?;
        let kept = self.kept(id, n)?;
        let (from, entries) = newest(&kept.chat);
        Ok(json!({ "from": from, "entries": entries, "title": past.title, "used": past.used }))
    }

    /// Makes room for a new chat: the one that is there becomes an earlier one.
    pub(crate) fn put_away(&self, project: &mut Project) -> Result<(), Refusal> {
        if !project.chat.is_empty() {
            let n = project.next;
            let kept = Kept {
                session: project.session.clone(),
                chat: project.chat.clone(),
                steps: project.steps.clone(),
            };
            save(&self.files.chat(&project.id, n), &kept)
                .map_err(|e| Refusal::new(format!("The last chat could not be kept: {e}.")))?;
            project.next += 1;
            project.past.push(Past {
                n,
                title: project.title(),
                used: project.used,
            });
            if project.past.len() > CHATS {
                let oldest = (0..project.past.len()).min_by_key(|at| project.past[*at].used);
                let gone = project.past.remove(oldest.unwrap_or_default());
                let _ = fs::remove_file(self.files.chat(&project.id, gone.n));
            }
        }
        project.clear();
        Ok(())
    }

    /// Makes an earlier chat the one that goes on.
    pub(crate) fn bring_back(&self, id: &str, n: u64) -> Result<(), Refusal> {
        let mut state = self.state();
        let kept = self.kept(id, n)?;
        let project = state.project(id)?;
        let at = project.past.iter().position(|past| past.n == n);
        // Out of the list first, or making room could delete it
        let past = project.past.remove(at.ok_or_else(no_such)?);
        if let Err(refusal) = self.put_away(project) {
            project.past.push(past);
            return Err(refusal);
        }
        project.title = past.title;
        project.session = kept.session;
        project.chat = kept.chat;
        project.steps = kept.steps;
        // First here, and only then not there
        if save(&self.files.project(id), project).is_ok() {
            let _ = fs::remove_file(self.files.chat(id, n));
        }
        self.tell_cleared(project, true);
        self.tell(&state, id);
        Ok(())
    }

    /// Deletes all of them.
    pub(crate) fn drop_past(&self, project: &mut Project) {
        project.past.clear();
        let _ = fs::remove_dir_all(self.files.chats(&project.id));
    }

    /// Another chat is there now. `again`: it has entries, which the page has to ask for.
    pub(crate) fn tell_cleared(&self, project: &Project, again: bool) {
        let news = json!({ "id": project.id, "again": again, "past": project.past });
        self.events.push("cleared", news);
    }
}

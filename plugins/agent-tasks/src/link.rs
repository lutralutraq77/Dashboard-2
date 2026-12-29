//! What a person may do here from the dashboard of another server. That server is somebody
//! else's computer as far as this one knows, so anything that is not named here is refused.

use plugin_kit::Via;

use crate::{
    api::Fields,
    office::{Done, Office, no},
    record::Rights,
    settings::{LIMIT, MINUTES},
};

const MAY: [&str; 34] = [
    "start",
    "send",
    "choose",
    "stop",
    "continue",
    "again",
    "answer",
    "allow",
    "unqueue",
    "queue-edit",
    "queue-move",
    "attach",
    "detach",
    "rights",
    "run-stop",
    "clear",
    "step-add",
    "step-move",
    "step-skip",
    "title",
    "limits",
    "seen",
    "merge",
    "keep",
    "pin",
    "remove",
    "new-chat",
    "chat-open",
    "move-pack",
    "move-part",
    "move-in",
    "move-done",
    "move-go",
    "move-cancel",
];

impl Office {
    /// Refuses what another server may not ask for.
    pub fn may(&self, via: &Via, what: &str, f: &Fields) -> Done {
        let refuse = |words: &str| {
            Err(no(words).hint("Open the dashboard of the server that the agent is on."))
        };
        let (limit, minutes) = match what {
            "allow" if !via.allow => {
                return refuse("This server lets nobody allow commands from another one.");
            }
            "allow" if !matches!(f.how.as_str(), "once" | "no") => {
                return refuse("From another server you can only allow a command once.");
            }
            "run" if !via.allow => {
                return refuse("This server lets nobody run commands from another one.");
            }
            "run" => return Ok(()),
            // Less can be done from anywhere, more only there
            "rights" if f.rights > Some(self.desk(&f.id)?.lock().agent.rights()) => {
                return refuse("From another server you can only allow an agent less.");
            }
            "start" if f.rights == Some(Rights::Edit) && f.own_copy != Some(true) => {
                return refuse(
                    "From another server an agent only changes files without asking on a branch of its own.",
                );
            }
            "start" => (LIMIT, MINUTES),
            "limits" => {
                let desk = self.desk(&f.id)?;
                let state = desk.lock();
                (state.agent.limit, state.agent.minutes)
            }
            what if MAY.contains(&what) => return Ok(()),
            _ => return refuse("That can only be done on that server itself."),
        };
        if f.limit.is_some_and(|l| l > limit) {
            return refuse(&format!(
                "From another server the spending limit can be ${limit:.2} at most."
            ))
            .map_err(|e| e.field("limit"));
        }
        if f.minutes.is_some_and(|m| m > minutes) {
            return refuse(&format!(
                "From another server the time limit can be {minutes} minutes at most."
            ))
            .map_err(|e| e.field("minutes"));
        }
        Ok(())
    }
}

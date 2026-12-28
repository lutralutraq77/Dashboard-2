//! What a person may do here from the dashboard of another server. That server is somebody
//! else's computer as far as this one knows, so anything that is not named here is refused.

use plugin_kit::Via;

use crate::{
    api::Fields,
    office::{Done, Office, no},
    settings::{LIMIT, MINUTES},
};

const MAY: [&str; 28] = [
    "start",
    "send",
    "choose",
    "stop",
    "continue",
    "again",
    "answer",
    "allow",
    "unqueue",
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

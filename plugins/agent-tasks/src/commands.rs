//! Text commands, for agents and scripts: `send id=a1 text="Hello"`. Each becomes a request
//! of `api.rs`. To add one, add a line to COMMANDS; `help` lists it by itself.

use serde_json::{Map, Value, json};

use crate::office::{Done, no};

struct Command {
    name: &'static str,
    /// The request it becomes, as `get …` or `do …`.
    request: &'static str,
    /// The fields it takes. Those with a star must be there.
    fields: &'static str,
    about: &'static str,
}

const fn c(
    name: &'static str,
    request: &'static str,
    fields: &'static str,
    about: &'static str,
) -> Command {
    Command {
        name,
        request,
        fields,
        about,
    }
}

const COMMANDS: [Command; 54] = [
    c("help", "get help", "", "List every command"),
    c(
        "state",
        "get everything",
        "",
        "Every agent: status, plan, questions, queue, cost. Also the models",
    ),
    c("agent", "get agent", "id*", "One agent"),
    c("chat", "get chat", "id*", "The messages on screen"),
    c("log", "get log", "id*", "Everything an agent did"),
    c(
        "diff",
        "get diff",
        "id* path* step",
        "The changes in one file, in the branch or in one step",
    ),
    c(
        "folder",
        "get folder",
        "folder*",
        "Whether a folder has Git, and rules of its own",
    ),
    c(
        "start",
        "do start",
        "text* folder* title role model effort limit minutes own_copy tries rights files",
        "Start an agent. model=opus is the newest Opus. own_copy=true gives it its own Git branch. tries=\"model,model\" starts one with each model, to compare. rights is read, ask or edit",
    ),
    c(
        "send",
        "do send",
        "id* text* model effort thinking files",
        "Send a message. It waits its turn if the agent is busy. files are names from attach, with commas",
    ),
    c(
        "stop",
        "do stop",
        "id*",
        "Stop the agent and hold its queue",
    ),
    c(
        "continue",
        "do continue",
        "id*",
        "Let a stopped agent go on",
    ),
    c("again", "do again", "id*", "Send the last message again"),
    c(
        "answer",
        "do answer",
        "id* ask* text question all",
        "Answer a question. question counts from 0; all=true sends what is there",
    ),
    c(
        "allow",
        "do allow",
        "id* ask* how* text",
        "Decide a permission: how is once, always or no; text is a reason",
    ),
    c(
        "unqueue",
        "do unqueue",
        "id* item*",
        "Take a message out of the queue",
    ),
    c(
        "queue-edit",
        "do queue-edit",
        "id* item* text*",
        "Another text for a message that waits",
    ),
    c(
        "queue-move",
        "do queue-move",
        "id* item* how*",
        "Move a message that waits: how is up or down",
    ),
    c(
        "attach",
        "do attach",
        "name item at data*",
        "Upload a file for a message, as hex in parts of at most 400000 bytes. The answer has its name for files=. The next parts need item= and at=",
    ),
    c(
        "detach",
        "do detach",
        "item*",
        "Delete an uploaded file that is not sent",
    ),
    c(
        "rights",
        "do rights",
        "id* rights*",
        "What an agent may do: read (change nothing), ask (before each change) or edit (files, and ask before commands)",
    ),
    c(
        "run",
        "do run",
        "id* text*",
        "Run a command as yourself in the folder of an agent",
    ),
    c("output", "get run", "id*", "What the last command printed"),
    c(
        "run-stop",
        "do run-stop",
        "id*",
        "Stop the command that runs",
    ),
    c("clear", "do clear", "id*", "Empty the queue"),
    c(
        "step-add",
        "do step-add",
        "id* text*",
        "Add a step to the plan",
    ),
    c(
        "step-move",
        "do step-move",
        "id* step* how*",
        "Move a step: how is up or down",
    ),
    c(
        "step-skip",
        "do step-skip",
        "id* step* on*",
        "Skip a step, or put it back with on=false",
    ),
    c("title", "do title", "id* text*", "Rename an agent"),
    c(
        "choose",
        "do choose",
        "id* model effort thinking",
        "Set the model and effort for the next messages",
    ),
    c(
        "limits",
        "do limits",
        "id* limit minutes",
        "Set the spending limit in dollars, and the time for one message",
    ),
    c(
        "merge",
        "do merge",
        "id*",
        "Merge the branch of an agent that is done",
    ),
    c(
        "keep",
        "do keep",
        "id*",
        "Merge one of several tries, and remove the others with their branches",
    ),
    c(
        "pin",
        "do pin",
        "id* text*",
        "Pin a note that the agent keeps hearing. An empty text removes it",
    ),
    c(
        "both",
        "do both",
        "id* server* folder* model effort own_copy",
        "Give an agent a helper on another server, in a folder there. own_copy=false lets it work in the folder itself",
    ),
    c(
        "both-end",
        "do both-end",
        "id*",
        "Take the helper away. It stops, and what it did stays on its server",
    ),
    c(
        "remove",
        "do remove",
        "id* branch_too",
        "Take an agent off the list. Its chats stay",
    ),
    c(
        "new-chat",
        "do new-chat",
        "id*",
        "Clear the view. The agent keeps its memory",
    ),
    c("chats", "get chats", "find", "Past chats, newest first"),
    c("past-chat", "get past-chat", "chat*", "Read a past chat"),
    c(
        "chat-open",
        "do chat-open",
        "chat*",
        "Go on with a past chat",
    ),
    c(
        "chat-delete",
        "do chat-delete",
        "chat*",
        "Delete a past chat for good",
    ),
    c(
        "trust",
        "do trust",
        "folder* on*",
        "Let agents load a project's own rules and tools",
    ),
    c(
        "model-add",
        "do model-add",
        "name* url* via think memory",
        "Try a local model, and add it if it works. memory is its size in tokens, such as 32k",
    ),
    c(
        "model-memory",
        "do model-memory",
        "name* memory*",
        "Set how much a local model remembers",
    ),
    c(
        "model-ask",
        "do model-ask",
        "name* url* via",
        "Ask the server of a local model how much it remembers",
    ),
    c(
        "fit",
        "get fit",
        "memory*",
        "What an agent gets with a memory of this size",
    ),
    c(
        "role-save",
        "do role-save",
        "name* was text model effort limit minutes",
        "Add a role, or change one. was is its old name. state lists the roles",
    ),
    c(
        "role-remove",
        "do role-remove",
        "name*",
        "Delete a role. Agents that have it keep it",
    ),
    c(
        "button-save",
        "do button-save",
        "name* was text auto",
        "Add a button, or change one. auto=true also sends it by itself",
    ),
    c(
        "button-remove",
        "do button-remove",
        "name*",
        "Delete a button",
    ),
    c(
        "model-remove",
        "do model-remove",
        "name*",
        "Take a local model off the list",
    ),
    c(
        "account",
        "do account",
        "uses*",
        "Choose what Claude's models are used with: uses is plan or key. state says what there is",
    ),
    c(
        "plan-look",
        "do plan-look",
        "",
        "Ask Claude's program again how much of the Claude plan is used. The answer is in everything, a moment later",
    ),
    c(
        "update",
        "do update",
        "",
        "Look for a newer version of Claude's program and install it. New models come with it",
    ),
];

pub fn help() -> Vec<Value> {
    let one = |c: &Command| {
        let fields: Vec<_> = c.fields.split_whitespace().collect();
        json!({ "name": c.name, "fields": fields, "about": c.about, "changes": c.request.starts_with("do") })
    };
    COMMANDS.iter().map(one).collect()
}

/// Turns the text of a command into a request.
pub fn read(text: &str) -> Done<Value> {
    let mut words = split(text)?;
    if words.is_empty() {
        return Err(no("The command is empty.").hint("Try help."));
    }
    let name = words.remove(0);
    let command = COMMANDS.iter().find(|c| c.name == name).ok_or_else(|| {
        no(format!("There is no command {name}.")).hint("help lists every command.")
    })?;
    let fields: Vec<_> = command.fields.split_whitespace().collect();
    let mut request = Map::new();
    for word in words {
        let (field, value) = word.split_once('=').ok_or_else(|| {
            no(format!("{word:?} has no name."))
                .hint("Write it as name=value, with quotes around spaces.")
        })?;
        if !fields.iter().any(|f| f.trim_end_matches('*') == field) {
            let words = format!("{name} takes: {}", command.fields);
            return Err(no(format!("{name} has no {field}."))
                .field(field)
                .hint(words));
        }
        let value = match field {
            "limit" | "minutes" | "question" | "at" => serde_json::from_str(value)
                .map_err(|_| no(format!("{field} is a number.")).field(field))?,
            "own_copy" | "all" | "on" | "thinking" | "think" | "auto" | "branch_too" => match value
            {
                "true" | "yes" => true.into(),
                "false" | "no" => false.into(),
                _ => return Err(no(format!("{field} is true or false.")).field(field)),
            },
            _ => value.into(),
        };
        request.insert(field.into(), value);
    }
    let missing = fields.iter().filter_map(|f| f.strip_suffix('*'));
    if let Some(field) = missing.into_iter().find(|f| !request.contains_key(*f)) {
        return Err(no(format!("{name} needs {field}.")).field(field));
    }
    let (kind, what) = command.request.split_once(' ').unwrap_or_default();
    request.insert(kind.into(), what.into());
    Ok(request.into())
}

/// Words with spaces between them. Quotes keep spaces, and \" is a quote inside them.
fn split(text: &str) -> Done<Vec<String>> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quoted = false;
    let mut letters = text.chars();
    while let Some(c) = letters.next() {
        match c {
            '"' => {
                quoted = !quoted;
                word.get_or_insert_default();
            }
            '\\' if quoted => match letters.next() {
                Some('n') => word.get_or_insert_default().push('\n'),
                Some(c) => word.get_or_insert_default().push(c),
                None => {}
            },
            c if c.is_whitespace() && !quoted => words.extend(word.take()),
            c => word.get_or_insert_default().push(c),
        }
    }
    if quoted {
        return Err(no("A quote is not closed."));
    }
    words.extend(word);
    Ok(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_becomes_a_request() {
        let is = |text: &str, want: Value| assert_eq!(read(text).unwrap(), want, "{text}");
        is("state", json!({ "get": "everything" }));
        is(
            r#"send id=a1 text="Say \"hi\"\nnow, a=b" "#,
            json!({ "do": "send", "id": "a1", "text": "Say \"hi\"\nnow, a=b" }),
        );
        is(
            "limits id=a1 limit=2.5",
            json!({ "do": "limits", "id": "a1", "limit": 2.5 }),
        );
        is(
            "step-skip id=a1 step=s2 on=false",
            json!({ "do": "step-skip", "id": "a1", "step": "s2", "on": false }),
        );
        is(
            "trust folder=C:\\a on=yes",
            json!({ "do": "trust", "folder": "C:\\a", "on": true }),
        );
        is(
            "attach item=f1 at=400000 data=00",
            json!({ "do": "attach", "item": "f1", "at": 400000, "data": "00" }),
        );
        is("chats find=\"\"", json!({ "get": "chats", "find": "" }));
    }

    #[test]
    fn a_wrong_command_says_what_is_wrong() {
        for (text, words) in [
            ("", "empty"),
            ("dance", "no command dance"),
            ("send id=a1", "needs text"),
            ("send a1", "no name"),
            ("stop id=a1 x=1", "no x"),
            ("limits id=a1 limit=much", "number"),
            ("trust folder=/a on=maybe", "true or false"),
            ("send id=\"a1", "not closed"),
        ] {
            let error = read(text).unwrap_err().error;
            assert!(error.contains(words), "{text}: {error}");
        }
    }

    #[test]
    fn help_lists_each_command_once() {
        let help = help();
        assert_eq!(help.len(), COMMANDS.len());
        assert!(
            help.iter()
                .any(|c| c["name"] == "merge" && c["changes"] == true)
        );
        assert!(
            help.iter()
                .any(|c| c["name"] == "state" && c["changes"] == false)
        );
        let mut names: Vec<_> = COMMANDS.iter().map(|c| c.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), COMMANDS.len());
    }
}

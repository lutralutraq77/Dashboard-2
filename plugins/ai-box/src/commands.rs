//! Short text commands for agents and scripts. Each becomes one of the requests in api.rs, so they
//! can do what an agent may and nothing else.

use std::sync::Arc;

use plugin_kit::{Answer, Caller, Refusal};
use serde_json::{Value, json};

use crate::{
    api::{act, answer},
    boxes::Boxes,
};

/// Each command: how to write it, and what it does.
const COMMANDS: [(&str, &str); 19] = [
    ("help", "List every command"),
    ("state", "The projects, and whether AI Box works"),
    (
        "look PROJECT",
        "What Claude can see and reach there, and what was blocked",
    ),
    (
        "read PROJECT",
        "The chat, with Claude's questions about sites",
    ),
    ("chats PROJECT", "The earlier chats, with their numbers"),
    (
        "old PROJECT NUMBER",
        "Read an earlier chat. Only a person can go on with one",
    ),
    (
        "start PROJECT [TEXT]",
        "Start a new chat, with a first message if you like",
    ),
    ("goon PROJECT [TEXT]", "Go on with the last chat"),
    (
        "say PROJECT TEXT",
        "Send a message. It may have several lines",
    ),
    (
        "wait PROJECT",
        "Wait up to 15 seconds until Claude has answered or asks something",
    ),
    (
        "choose PROJECT NAME VALUE",
        "Set model, effort, thinking or plan (on or off) for the next messages. state lists the models",
    ),
    ("stop PROJECT", "Stop what Claude is doing now"),
    ("end PROJECT", "End the chat and close its box"),
    (
        "files PROJECT [PATH]",
        "What is in the project, or in one of its folders.",
    ),
    ("file PROJECT PATH", "One file"),
    (
        "tools",
        "The extra tools a box can have. Only a person can add some",
    ),
    (
        "changes PROJECT",
        "The files that changed since the last commit, and the last commits",
    ),
    ("diff PROJECT PATH", "What changed in one file"),
    (
        "sites PROJECT",
        "The sites that are open. Only a person can change them",
    ),
];

pub fn help() -> Value {
    let list: Vec<_> = COMMANDS
        .iter()
        .map(|(usage, does)| json!({ "use": usage, "does": does }))
        .collect();
    json!({
        "commands": list,
        "notes": "PROJECT is the id from state. Only a person can add folders, open sites and answer \
            when Claude asks for one: tell them that a question waits.",
    })
}

/// The first word, and everything behind it.
fn first(text: &str) -> (&str, &str) {
    let text = text.trim_start();
    text.split_once(char::is_whitespace).unwrap_or((text, ""))
}

pub fn run(boxes: &Arc<Boxes>, caller: &Caller, text: &str) -> Answer {
    let (word, rest) = first(text);
    let (id, rest) = first(rest);
    let rest = rest.trim();
    let get = |what: &str| answer(boxes, caller, &json!({ "get": what, "id": id }));
    let unknown =
        || Refusal::new(format!("There is no command {word:?}.")).hint("help lists every command.");
    let usage = COMMANDS.iter().map(|(usage, _)| *usage);
    let usage = usage
        .clone()
        .find(|usage| first(usage).0 == word)
        .ok_or_else(unknown)?;
    let wants = usage.contains("PROJECT");
    let takes_text = usage.contains("TEXT")
        || usage.contains("VALUE")
        || usage.contains("NUMBER")
        || usage.contains("PATH");
    if wants == id.is_empty() || !takes_text && !rest.is_empty() {
        return Err(Refusal::new("The command was not understood.").hint(format!("Write: {usage}")));
    }
    match word {
        "help" => Ok(help()),
        "state" => get("all"),
        "look" | "wait" | "tools" => get(word),
        "read" => get("chat"),
        "chats" => Ok(json!({ "chats": get("chat")?["past"] })),
        "old" => {
            let n = rest.parse::<u64>().ok();
            let request = json!({ "get": "past", "id": id, "chat": n });
            answer(boxes, caller, &request)
        }
        "changes" => get(word),
        "files" | "file" | "diff" => answer(
            boxes,
            caller,
            &json!({ "get": word, "id": id, "path": rest }),
        ),
        "choose" => {
            let (name, value) = first(rest);
            let value = match (name, value.trim()) {
                ("model" | "effort", value) => json!(value),
                ("thinking" | "plan", "on") => json!(true),
                ("thinking" | "plan", "off") => json!(false),
                _ => {
                    return Err(Refusal::new("The command was not understood.")
                        .hint(format!("Write: {usage}")));
                }
            };
            act(boxes, caller, word, &json!({ "id": id, name: value }))
        }
        "sites" => Ok(json!({ "sites": get("look")?["sites"] })),
        _ => act(boxes, caller, word, &json!({ "id": id, "text": rest })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_a_word_and_the_rest() {
        assert_eq!(first(" say  a b"), ("say", " a b"));
        assert_eq!(first("help"), ("help", ""));
        assert_eq!(first("say\na"), ("say", "a"));
    }
}

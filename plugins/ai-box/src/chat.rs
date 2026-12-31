//! What Claude Code and this program say to each other: one line of JSON for each thing. What comes
//! out of the box is not trusted. It is only shown, or becomes a question to the person.

use serde_json::{Value, json};

use crate::{
    options::{Models, Skill, offered},
    planning::{self, Steps, Wants},
    settings::{ABOUT, WHY},
};

/// The tool that Claude uses to ask for a site. It lives in this program, outside the box.
const ASK: &str = "ask_for_site";
const SERVER: &str = "box";

#[derive(Debug, PartialEq)]
pub enum Heard {
    /// The name of the conversation, to go on with it later.
    Session(String),
    /// More of the answer, as it is written.
    Text(String),
    /// More of what it thinks.
    Thought(String),
    /// What there is to choose from, when a chat starts.
    Offers(Option<Models>, Vec<Skill>),
    /// It switched to another model, or says why not.
    Model(Result<(), String>),
    /// The helpers that work on while Claude's own turn is over, such as those of a research.
    Behind(Vec<String>),
    /// A block of the answer is complete.
    BlockEnd,
    Tool {
        id: String,
        /// What it does, in words: while it runs, and afterwards.
        now: String,
        then: String,
    },
    ToolDone {
        id: String,
        failed: bool,
        text: String,
    },
    /// Claude wants a site. It waits until `answer` is sent.
    Ask {
        question: Question,
        site: String,
        why: String,
    },
    /// Its list of steps changed.
    Steps(Steps),
    /// Whether it plans first.
    Mode(bool),
    /// It wants a yes before it goes on: the name of the tool, and what for.
    Wants(String, Wants),
    /// A line to send back at once.
    Reply(String),
    /// Claude's turn is over, with what went wrong if something did.
    End(Option<String>),
}

/// Where the answer to a question belongs.
#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    request: String,
    call: Value,
}

/// How Claude Code is started in the box. `session` is the conversation to go on with.
pub fn arguments(session: Option<&str>) -> Vec<String> {
    let servers = json!({ "mcpServers": { SERVER: { "type": "sdk", "name": SERVER } } });
    // The person may answer tomorrow, so the question must not time out
    let settings = json!({ "env": { "MCP_TOOL_TIMEOUT": "86400000",
        "CLAUDE_CODE_MCP_AUTO_BACKGROUND_MS": "0", "CLAUDE_CODE_ENABLE_TODO_TOOLS": "1" } });
    let mut all: Vec<String> = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        // The walls are around the box, so there is nothing to ask about inside
        "--permission-mode",
        "bypassPermissions",
        // Its plans and its questions come to the page
        "--permission-prompt-tool",
        "stdio",
        "--append-system-prompt",
        ABOUT,
    ]
    .map(String::from)
    .into();
    all.extend(["--mcp-config".into(), servers.to_string()]);
    all.extend(["--settings".into(), settings.to_string()]);
    if let Some(session) = session {
        all.extend(["--resume".into(), session.into()]);
    }
    all
}

/// The first line of every chat.
pub fn begin() -> String {
    let request = json!({ "subtype": "initialize", "hooks": null, "sdkMcpServers": [SERVER] });
    json!({ "type": "control_request", "request_id": "begin", "request": request }).to_string()
}

/// A message of the person. `files` are the parts that hold its files.
pub fn message(text: &str, mut files: Vec<Value>) -> String {
    let content = match files.is_empty() {
        true => json!(text),
        false => {
            files.push(json!({ "type": "text", "text": text }));
            json!(files)
        }
    };
    json!({ "type": "user", "message": { "role": "user", "content": content } }).to_string()
}

/// Ends the work of one helper.
pub fn stop_helper(id: &str) -> String {
    let request = json!({ "subtype": "stop_task", "task_id": id });
    json!({ "type": "control_request", "request_id": "stop-helper", "request": request })
        .to_string()
}

/// Ends Claude's turn. The chat goes on.
pub fn interrupt() -> String {
    let request = json!({ "subtype": "interrupt" });
    json!({ "type": "control_request", "request_id": "stop", "request": request }).to_string()
}

pub fn answer(question: &Question, text: &str) -> String {
    let result = json!({ "content": [{ "type": "text", "text": text }] });
    reply(&question.request, &question.call, result)
}

fn reply(request: &str, call: &Value, result: Value) -> String {
    let answer = json!({ "jsonrpc": "2.0", "id": call, "result": result });
    json!({ "type": "control_response", "response": { "subtype": "success", "request_id": request,
        "response": { "mcp_response": answer } } })
    .to_string()
}

/// What one line says. A line that is not understood says nothing.
pub fn hear(text: &str) -> Vec<Heard> {
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    // Helpers of Claude work beside the chat, and only its own words are shown
    let own = value["parent_tool_use_id"].is_null();
    let one = |heard: Option<Heard>| heard.into_iter().collect();
    match value["type"].as_str() {
        Some("system") if value["subtype"] == "init" => one(value["session_id"]
            .as_str()
            .filter(|id| is_session(id))
            .map(|id| Heard::Session(id.into()))),
        Some("system") if value["subtype"] == "background_tasks_changed" => {
            vec![Heard::Behind(helpers(&value["tasks"]))]
        }
        Some("system") if value["subtype"] == "status" => {
            let mode = value["permissionMode"].as_str();
            one(mode.map(|mode| Heard::Mode(mode == "plan")))
        }
        Some("control_response") => one(answered(&value["response"])),
        Some("stream_event") if own => one(partial(&value["event"])),
        Some("assistant") if own => blocks(&value, "tool_use")
            .flat_map(|block| [tool(block), planning::steps(block).map(Heard::Steps)])
            .flatten()
            .collect(),
        Some("user") if own => blocks(&value, "tool_result")
            .map(|b| Heard::ToolDone {
                id: string(&b["tool_use_id"]),
                failed: b["is_error"] == true,
                text: plain(&b["content"]),
            })
            .chain(planning::new_step(&value).map(Heard::Steps))
            .collect(),
        Some("control_request") => one(asked(&value)),
        Some("result") => vec![Heard::End(problem(&value))],
        _ => Vec::new(),
    }
}

/// The names of helpers, but not of programs that run on, such as a server that Claude started.
fn helpers(tasks: &Value) -> Vec<String> {
    let all = tasks.as_array().into_iter().flatten();
    let kinds = ["local_workflow", "local_agent"];
    let helpers = all.filter(|task| kinds.iter().any(|kind| task["task_type"] == *kind));
    helpers.map(|task| string(&task["task_id"])).collect()
}

/// The answer to something that this program asked.
fn answered(response: &Value) -> Option<Heard> {
    let good = response["subtype"] == "success";
    match response["request_id"].as_str()? {
        "begin" if good => {
            let (models, skills) = offered(&response["response"]);
            Some(Heard::Offers(models, skills))
        }
        "model" if good => Some(Heard::Model(Ok(()))),
        "model" => {
            let why = response["error"].as_str().unwrap_or_default();
            Some(Heard::Model(Err(line(why, 300))))
        }
        _ => None,
    }
}

/// It becomes a word on a command line, so it may only look like one of Claude's.
fn is_session(id: &str) -> bool {
    let good = |b: u8| b.is_ascii_alphanumeric() || b == b'-';
    (8..=64).contains(&id.len()) && id.bytes().all(good) && !id.starts_with('-')
}

fn string(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

fn blocks<'a>(value: &'a Value, kind: &'a str) -> impl Iterator<Item = &'a Value> {
    let all = value["message"]["content"].as_array().into_iter().flatten();
    all.filter(move |block| block["type"] == kind)
}

fn partial(event: &Value) -> Option<Heard> {
    match event["type"].as_str()? {
        "content_block_delta" if event["delta"]["type"] == "text_delta" => {
            Some(Heard::Text(string(&event["delta"]["text"])))
        }
        "content_block_delta" if event["delta"]["type"] == "thinking_delta" => {
            Some(Heard::Thought(string(&event["delta"]["thinking"])))
        }
        "content_block_stop" => Some(Heard::BlockEnd),
        _ => None,
    }
}

/// The text of a tool's result, which is a string or a list of blocks.
fn plain(content: &Value) -> String {
    if let Some(text) = content.as_str() {
        return text.to_string();
    }
    let parts = content.as_array().into_iter().flatten();
    let texts: Vec<_> = parts.filter_map(|p| p["text"].as_str()).collect();
    texts.join("\n")
}

/// One line without anything that could look like more than text.
pub fn line(text: &str, most: usize) -> String {
    let words: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .collect();
    let text: Vec<&str> = words.into_iter().filter(|word| !word.is_empty()).collect();
    let text = text.join(" ");
    match text.char_indices().nth(most) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}

fn tool(block: &Value) -> Option<Heard> {
    let name = block["name"].as_str()?;
    // These are entries of their own
    if name.ends_with(ASK) || ["ExitPlanMode", "AskUserQuestion"].contains(&name) {
        return None;
    }
    let field = |key: &str| block["input"][key].as_str().unwrap_or_default();
    let (now, then, what) = match name {
        "Read" => ("Reading", "Read", field("file_path")),
        "Edit" | "MultiEdit" => ("Editing", "Edited", field("file_path")),
        "Write" => ("Writing", "Wrote", field("file_path")),
        "NotebookEdit" => ("Editing", "Edited", field("notebook_path")),
        "Bash" => ("Running", "Ran", field("command")),
        "Glob" => ("Looking for", "Looked for", field("pattern")),
        "Grep" => ("Searching for", "Searched for", field("pattern")),
        "WebSearch" => (
            "Searching the web for",
            "Searched the web for",
            field("query"),
        ),
        "WebFetch" => ("Reading", "Read", field("url")),
        "Task" | "Agent" => (
            "A helper works on",
            "A helper worked on",
            field("description"),
        ),
        "TodoWrite" | "TaskCreate" | "TaskUpdate" => ("Updating its plan", "Updated its plan", ""),
        "EnterPlanMode" => ("Making a plan", "Began to plan", ""),
        "Skill" => ("Using the skill", "Used the skill", field("skill")),
        "Workflow" => ("Sending helpers for", "Sent helpers for", field("name")),
        _ => ("Using", "Used", name),
    };
    Some(Heard::Tool {
        id: string(&block["id"]),
        now: line(&format!("{now} {what}"), 300),
        then: line(&format!("{then} {what}"), 300),
    })
}

fn problem(value: &Value) -> Option<String> {
    if value["subtype"] == "success" && value["is_error"] != true {
        return None;
    }
    let errors = value["errors"].as_array().into_iter().flatten();
    let mut words: Vec<&str> = errors.filter_map(Value::as_str).collect();
    words.extend(value["result"].as_str());
    Some(match words.is_empty() {
        true => "Claude stopped with an error.".into(),
        false => line(&words.join(". "), 1000),
    })
}

/// What Claude's program wants from the tool, in the language of such tools (MCP).
fn asked(value: &Value) -> Option<Heard> {
    let request = value["request_id"].as_str()?;
    if value["request"]["subtype"] == "can_use_tool"
        && let Some(wants) = planning::wants(value)
    {
        let tool = string(&value["request"]["tool_name"]);
        return Some(Heard::Wants(tool, wants));
    }
    if value["request"]["subtype"] != "mcp_message" {
        let error = json!({ "type": "control_response", "response": { "subtype": "error",
            "request_id": request, "error": "This program does not do that." } });
        return Some(Heard::Reply(error.to_string()));
    }
    let message = &value["request"]["message"];
    // A message without a number wants no answer, but the line it came in does
    let call = match &message["id"] {
        Value::Null => json!(0),
        id => id.clone(),
    };
    let result = match message["method"].as_str() {
        Some("initialize") => json!({
            "protocolVersion": message["params"]["protocolVersion"],
            "capabilities": { "tools": {} },
            "serverInfo": { "name": SERVER, "version": "1" },
        }),
        Some("tools/list") => json!({ "tools": [{
            "name": ASK,
            "description": "Ask the user to open a site that is closed. It waits for their answer.",
            // Without this, Claude would have to search for the tool first
            "_meta": { "anthropic/alwaysLoad": true },
            "inputSchema": { "type": "object", "required": ["site", "why"], "properties": {
                "site": { "type": "string", "description": "Only the name, such as example.com" },
                "why": { "type": "string", "description": "What you need it for, in one short sentence" },
            } },
        }] }),
        Some("tools/call") => {
            let given = &message["params"]["arguments"];
            return Some(Heard::Ask {
                question: Question {
                    request: request.into(),
                    call,
                },
                site: line(given["site"].as_str().unwrap_or_default(), 300),
                why: line(given["why"].as_str().unwrap_or_default(), WHY),
            });
        }
        _ => json!({}),
    };
    Some(Heard::Reply(reply(request, &call, result)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(value: Value) -> Heard {
        let mut heard = hear(&value.to_string());
        assert_eq!(heard.len(), 1, "{value}");
        heard.remove(0)
    }

    fn mcp(message: Value) -> Value {
        json!({ "type": "control_request", "request_id": "r7",
            "request": { "subtype": "mcp_message", "server_name": "box", "message": message } })
    }

    fn sent(heard: Heard) -> Value {
        let Heard::Reply(line) = heard else {
            panic!("{heard:?}")
        };
        assert!(!line.contains('\n'));
        serde_json::from_str(&line).unwrap()
    }

    #[test]
    fn a_chat_starts_new_or_goes_on() {
        let new = arguments(None);
        assert!(new.starts_with(&["-p".into()]) && !new.contains(&"--resume".to_string()));
        let old = arguments(Some("abc-def-1"));
        assert_eq!(old[old.len() - 2..], ["--resume", "abc-def-1"]);
        for (n, name) in [(1, "--mcp-config"), (3, "--settings")] {
            assert_eq!(new[new.len() - 5 + n], name);
            assert!(
                serde_json::from_str::<Value>(&new[new.len() - 4 + n])
                    .unwrap()
                    .is_object()
            );
        }
    }

    #[test]
    fn the_session_must_look_like_one() {
        let init = |id: &str| json!({ "type": "system", "subtype": "init", "session_id": id });
        let good = "0b0c5a7e-1111-4222-8333-444455556666";
        assert_eq!(one(init(good)), Heard::Session(good.into()));
        for bad in ["", "--help-me", "short", "a/../../../../x", &"a".repeat(65)] {
            assert!(hear(&init(bad).to_string()).is_empty(), "{bad}");
        }
    }

    #[test]
    fn what_helpers_do_is_not_shown() {
        let call = json!({ "type": "tool_use", "id": "t1", "name": "Bash", "input": {} });
        let done = json!({ "type": "tool_result", "tool_use_id": "t1", "content": "x" });
        for (kind, block) in [("assistant", call), ("user", done)] {
            let mut line = json!({ "type": kind, "message": { "content": [block] } });
            assert_eq!(hear(&line.to_string()).len(), 1, "{kind}");
            line["parent_tool_use_id"] = json!("t0");
            assert!(hear(&line.to_string()).is_empty(), "{kind}");
        }
        let other = json!({ "type": "system", "subtype": "status", "session_id": "0b0c5a7e-1111" });
        assert!(hear(&other.to_string()).is_empty());
    }

    #[test]
    fn words_and_tools_are_heard_but_not_those_of_helpers() {
        let delta = json!({ "type": "content_block_delta", "delta": { "type": "text_delta", "text": "Hel" } });
        let mut event =
            json!({ "type": "stream_event", "parent_tool_use_id": null, "event": delta });
        assert_eq!(one(event.clone()), Heard::Text("Hel".into()));
        event["parent_tool_use_id"] = "t0".into();
        assert!(hear(&event.to_string()).is_empty());
        let stop = json!({ "type": "stream_event", "event": { "type": "content_block_stop" } });
        assert_eq!(one(stop), Heard::BlockEnd);

        let call = |name: &str, input: Value| {
            json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": "x" },
                { "type": "tool_use", "id": "t1", "name": name, "input": input }] } })
        };
        let tool = |now: &str, then: &str| Heard::Tool {
            id: "t1".into(),
            now: now.into(),
            then: then.into(),
        };
        assert_eq!(
            one(call("Bash", json!({ "command": "ls\n\u{1b}[31m -l" }))),
            tool("Running ls [31m -l", "Ran ls [31m -l")
        );
        assert_eq!(
            one(call("TodoWrite", json!({}))),
            tool("Updating its plan", "Updated its plan")
        );
        assert_eq!(one(call("New", json!({}))), tool("Using New", "Used New"));
        assert!(hear(&call("mcp__box__ask_for_site", json!({})).to_string()).is_empty());

        let done = |content: Value| {
            json!({ "type": "user", "message": { "content": [
                { "type": "tool_result", "tool_use_id": "t1", "content": content, "is_error": true }] } })
        };
        let is = |text: &str| Heard::ToolDone {
            id: "t1".into(),
            failed: true,
            text: text.into(),
        };
        assert_eq!(one(done("No".into())), is("No"));
        assert_eq!(
            one(done(json!([{ "text": "a" }, { "text": "b" }]))),
            is("a\nb")
        );
        for other in ["", "not json", "{}", r#"{"type":"system","subtype":"x"}"#] {
            assert!(hear(other).is_empty());
        }
    }

    #[test]
    fn a_turn_ends_well_or_with_a_reason() {
        let end = |rest: Value| {
            let mut value =
                json!({ "type": "result", "subtype": "success", "is_error": false, "result": "x" });
            value
                .as_object_mut()
                .unwrap()
                .extend(rest.as_object().unwrap().clone());
            one(value)
        };
        assert_eq!(end(json!({})), Heard::End(None));
        assert_eq!(
            end(json!({ "is_error": true })),
            Heard::End(Some("x".into()))
        );
        let other =
            json!({ "subtype": "error_during_execution", "result": null, "errors": ["a", "b"] });
        assert_eq!(end(other), Heard::End(Some("a. b".into())));
        let silent = json!({ "subtype": "error", "result": null });
        assert_eq!(
            end(silent),
            Heard::End(Some("Claude stopped with an error.".into()))
        );
    }

    #[test]
    fn the_tool_is_offered_and_its_question_waits() {
        let hello = one(mcp(
            json!({ "id": 0, "method": "initialize", "params": { "protocolVersion": "v" } }),
        ));
        let hello = sent(hello);
        assert_eq!(hello["response"]["request_id"], "r7");
        let answer = &hello["response"]["response"]["mcp_response"];
        assert_eq!(
            (&answer["id"], &answer["result"]["protocolVersion"]),
            (&json!(0), &json!("v"))
        );
        let ready = sent(one(mcp(json!({ "method": "notifications/initialized" }))));
        assert_eq!(
            ready["response"]["response"]["mcp_response"]["result"],
            json!({})
        );
        let list = sent(one(mcp(json!({ "id": 1, "method": "tools/list" }))));
        let tool = &list["response"]["response"]["mcp_response"]["result"]["tools"][0];
        assert_eq!(tool["name"], "ask_for_site");

        let why = format!("to get\nit {}", "x".repeat(300));
        let given = json!({ "site": "pypi.org", "why": why });
        let call = json!({ "id": 5, "method": "tools/call", "params": { "name": "ask_for_site", "arguments": given } });
        let Heard::Ask {
            question,
            site,
            why,
        } = one(mcp(call))
        else {
            panic!("no question")
        };
        assert_eq!(site, "pypi.org");
        assert!(
            why.starts_with("to get it xxx")
                && why.ends_with("x…")
                && why.chars().count() == WHY + 1
        );
        let said: Value = serde_json::from_str(&super::answer(&question, "Yes")).unwrap();
        let said = &said["response"]["response"]["mcp_response"];
        assert_eq!(
            (&said["id"], &said["result"]["content"][0]["text"]),
            (&json!(5), &json!("Yes"))
        );

        let other = json!({ "type": "control_request", "request_id": "r8", "request": { "subtype": "can_use_tool" } });
        assert_eq!(sent(one(other))["response"]["subtype"], "error");
    }

    #[test]
    fn claude_answers_what_it_was_asked() {
        let answer = |id: &str, rest: Value| {
            let mut response = json!({ "request_id": id, "subtype": "success" });
            let more = rest.as_object().unwrap().clone();
            response.as_object_mut().unwrap().extend(more);
            json!({ "type": "control_response", "response": response })
        };
        let skill = json!({ "commands": [{ "name": "tidy", "description": "Tidy" }] });
        let Heard::Offers(None, skills) = one(answer("begin", json!({ "response": skill }))) else {
            panic!()
        };
        assert_eq!(skills[0].name, "tidy");
        assert_eq!(one(answer("model", json!({}))), Heard::Model(Ok(())));
        let no = json!({ "subtype": "error", "error": "Not\nyours" });
        assert_eq!(
            one(answer("model", no.clone())),
            Heard::Model(Err("Not yours".into()))
        );
        for silent in [answer("begin", no), answer("settings", json!({}))] {
            assert!(hear(&silent.to_string()).is_empty());
        }
    }

    #[test]
    fn helpers_are_not_the_programs_that_claude_left_running() {
        let tasks = json!([{ "task_id": "a", "task_type": "local_bash" },
            { "task_id": "b", "task_type": "local_agent" }, { "task_id": "c", "task_type": "local_workflow" }]);
        let line =
            json!({ "type": "system", "subtype": "background_tasks_changed", "tasks": tasks });
        assert_eq!(one(line), Heard::Behind(vec!["b".into(), "c".into()]));
        let stop: Value = serde_json::from_str(&stop_helper("b")).unwrap();
        assert_eq!(
            stop["request"],
            json!({ "subtype": "stop_task", "task_id": "b" })
        );
    }

    #[test]
    fn files_go_before_the_words() {
        let said: Value =
            serde_json::from_str(&message("Look", vec![json!({ "type": "image" })])).unwrap();
        assert_eq!(
            said["message"]["content"],
            json!([{ "type": "image" }, { "type": "text", "text": "Look" }])
        );
    }

    #[test]
    fn what_is_sent_is_one_line_each() {
        assert_eq!(message("a\nb", vec![]).lines().count(), 1);
        let text: Value = serde_json::from_str(&message("a\nb", vec![])).unwrap();
        assert_eq!(text["message"]["content"], "a\nb");
        let first: Value = serde_json::from_str(&begin()).unwrap();
        assert_eq!(first["request"]["sdkMcpServers"], json!(["box"]));
        assert!(interrupt().contains(r#""subtype":"interrupt""#));
    }
}

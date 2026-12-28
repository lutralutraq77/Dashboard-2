//! The tools that Claude's program gets from us, over MCP: to report on its work, and to ask a
//! person for permission. `mainlib-agents mcp` is a small process that Claude starts. It only
//! passes each call on to the main program and brings the answer back.

use std::{
    env, fs,
    io::{self, BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    sync::Arc,
    thread,
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// One call, as the main program gets it.
#[derive(Debug, Deserialize, Serialize)]
pub struct Call {
    pub agent: String,
    /// Proves that the call comes from the run that is going on now.
    pub token: String,
    pub tool: String,
    pub input: Value,
}

/// The settings that tell Claude's program how to start the small process.
/// `helper` is the server of its helper, if it has one.
pub fn config(
    program: &str,
    socket: &str,
    agent: &str,
    token: &str,
    helper: Option<&str>,
) -> Value {
    json!({ "mcpServers": { "dashboard": {
        "command": program,
        "args": ["mcp"],
        "env": {
            "MAINLIB_AGENTS_SOCKET": socket,
            "MAINLIB_AGENT": agent,
            "MAINLIB_AGENT_TOKEN": token,
            "MAINLIB_AGENT_HELPER": helper.unwrap_or_default(),
        },
    }}})
}

fn list(helper: &str) -> Value {
    let text = |about: &str| json!({ "type": "string", "description": about });
    let tool = |name: &str, about: &str, fields: Value, needed: &[&str]| {
        json!({ "name": name, "description": about, "inputSchema": {
            "type": "object", "properties": fields, "required": needed } })
    };
    let mut all = vec![
        tool(
            "plan",
            "Set or change your plan. The answer lists the steps with their ids. Steps that are \
             done, and steps the person added or skipped, stay.",
            json!({
                "title": text("A short title for the whole task"),
                "steps": { "type": "array", "items": { "type": "object", "properties": {
                    "title": text("A few words"),
                    "goal": text("When it counts as done"),
                }, "required": ["title"] } },
            }),
            &["steps"],
        ),
        tool(
            "progress",
            "Say what you do now. The first report on a step begins it.",
            json!({
                "step": text("The id of the step, such as s2"),
                "about": text("One or two plain sentences on what you do and why"),
                "percent": { "type": "integer", "description": "How far this step is, 0 to 100" },
            }),
            &["step"],
        ),
        tool(
            "step_done",
            "Mark a step as done. Changed files are committed for you.",
            json!({ "step": text("The id of the step"), "note": text("What came of it") }),
            &["step", "note"],
        ),
        tool(
            "finish",
            "The whole task is done.",
            json!({
                "summary": text("What was done, in one to three sentences"),
                "tests": text("If you ran tests: how they went, such as 24 of 24 pass"),
            }),
            &["summary"],
        ),
        tool(
            "approve",
            "Used by the program itself to ask the person for permission. Do not call it.",
            json!({ "tool_name": text("The tool"), "input": { "type": "object" } }),
            &["tool_name", "input"],
        ),
    ];
    if !helper.is_empty() {
        all.push(tool(
            "ask_helper",
            &format!(
                "Give work to your helper, an agent on the server {helper}. It works there, in a \
                 folder of its own, and sees nothing of your files, your plan or this chat, so say \
                 all that it needs to know. It remembers what you asked before. This returns at \
                 once; the answer comes as a message. It does one thing at a time."
            ),
            json!({
                "text": text("What it should do and what you want to hear back"),
                "step": text("The step of your plan that this is for, if any, such as s2"),
            }),
            &["text"],
        ));
    }
    all.into()
}

/// Answers one message of the protocol. None if it wants no answer.
fn answer(
    message: &Value,
    helper: &str,
    pass_on: &dyn Fn(&str, Value) -> Result<String, String>,
) -> Option<Value> {
    let id = message.get("id")?;
    let params = &message["params"];
    let result = match message["method"].as_str() {
        Some("initialize") => json!({
            "protocolVersion": params["protocolVersion"],
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "dashboard", "version": env!("CARGO_PKG_VERSION") },
        }),
        Some("ping") => json!({}),
        Some("tools/list") => json!({ "tools": list(helper) }),
        Some("tools/call") => {
            let name = params["name"].as_str().unwrap_or_default();
            let (text, failed) = match pass_on(name, params["arguments"].clone()) {
                Ok(text) => (text, false),
                Err(text) => (text, true),
            };
            json!({ "content": [{ "type": "text", "text": text }], "isError": failed })
        }
        _ => {
            let error = json!({ "code": -32601, "message": "not known here" });
            return Some(json!({ "jsonrpc": "2.0", "id": id, "error": error }));
        }
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

fn pass_on(tool: &str, input: Value) -> Result<String, String> {
    let set = |name: &str| env::var(name).map_err(|_| format!("{name} is not set"));
    let call = Call {
        agent: set("MAINLIB_AGENT")?,
        token: set("MAINLIB_AGENT_TOKEN")?,
        tool: tool.to_string(),
        input,
    };
    send(&set("MAINLIB_AGENTS_SOCKET")?, &call)
}

/// Claude's program starts this after each tool. It prints the pinned note, when the agent
/// should hear it. `config` is the file that `config` above makes. Any problem prints nothing:
/// a reminder is never worth disturbing the work.
pub fn note(config: &str) {
    // A helper of the agent would keep the note to itself
    let hook: Value = serde_json::from_reader(io::stdin().lock()).unwrap_or_default();
    if !hook["agent_id"].is_null() {
        return;
    }
    let text = fs::read_to_string(config).unwrap_or_default();
    let config: Value = serde_json::from_str(&text).unwrap_or_default();
    let env = &config["mcpServers"]["dashboard"]["env"];
    let set = |name: &str| env[name].as_str().unwrap_or_default().to_string();
    let call = Call {
        agent: set("MAINLIB_AGENT"),
        token: set("MAINLIB_AGENT_TOKEN"),
        tool: "note".into(),
        input: Value::Null,
    };
    if let Ok(words) = send(&set("MAINLIB_AGENTS_SOCKET"), &call)
        && !words.is_empty()
    {
        let output = json!({ "hookEventName": "PostToolUse", "additionalContext": words });
        println!("{}", json!({ "hookSpecificOutput": output }));
    }
}

fn send(socket: &str, call: &Call) -> Result<String, String> {
    let talk = || -> io::Result<String> {
        let mut stream = UnixStream::connect(socket)?;
        writeln!(stream, "{}", serde_json::to_string(call)?)?;
        let mut line = String::new();
        BufReader::new(stream).read_line(&mut line)?;
        Ok(line)
    };
    let line = talk().map_err(|e| format!("The dashboard did not answer: {e}"))?;
    serde_json::from_str::<Result<String, String>>(&line)
        .unwrap_or_else(|_| Err("The dashboard did not answer".into()))
}

/// Runs until Claude's program closes its side. Calls run beside each other, because one that
/// waits for a person can take long.
pub fn serve() {
    let helper: Arc<str> = env::var("MAINLIB_AGENT_HELPER").unwrap_or_default().into();
    let out = Arc::new(std::sync::Mutex::new(io::stdout()));
    for line in io::stdin().lock().lines() {
        let Ok(line) = line else { return };
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let (out, helper) = (out.clone(), helper.clone());
        thread::spawn(move || {
            if let Some(answer) = answer(&message, &helper, &pass_on) {
                let mut out = out.lock().unwrap();
                let _ = writeln!(out, "{answer}").and_then(|()| out.flush());
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_agent_with_a_helper_can_ask_one() {
        let ask = json!({ "id": 1, "method": "tools/list" });
        let last = |helper: &str| {
            let tools = answer(&ask, helper, &|_, _| Err(String::new())).unwrap();
            let tools = tools["result"]["tools"].as_array().unwrap().clone();
            tools.last().unwrap().clone()
        };
        assert_eq!(last("")["name"], "approve");
        assert_eq!(last("nas")["name"], "ask_helper");
        assert!(
            last("nas")["description"]
                .to_string()
                .contains("the server nas.")
        );
    }

    #[test]
    fn the_protocol_is_answered() {
        let ask = |message: Value| {
            answer(&message, "", &|tool, input| match tool {
                "plan" => Ok(format!("got {}", input["steps"])),
                _ => Err("no".into()),
            })
        };
        let hello = json!({ "id": 0, "method": "initialize",
            "params": { "protocolVersion": "2025-11-25" } });
        assert_eq!(
            ask(hello).unwrap()["result"]["protocolVersion"],
            "2025-11-25"
        );
        assert!(ask(json!({ "method": "notifications/initialized" })).is_none());
        let tools = ask(json!({ "id": 1, "method": "tools/list" })).unwrap();
        let names: Vec<_> = tools["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(
            names,
            ["plan", "progress", "step_done", "finish", "approve"]
        );
        let call = |name: &str| {
            ask(json!({ "id": "x", "method": "tools/call",
                "params": { "name": name, "arguments": { "steps": [1] } } }))
            .unwrap()
        };
        assert_eq!(call("plan")["result"]["content"][0]["text"], "got [1]");
        assert_eq!(call("plan")["result"]["isError"], false);
        assert_eq!(call("other")["result"]["isError"], true);
        assert_eq!(
            ask(json!({ "id": 2, "method": "server/discover" })).unwrap()["error"]["code"],
            -32601
        );
        assert_eq!(ask(json!({ "id": 3, "method": "ping" })).unwrap()["id"], 3);
    }
}

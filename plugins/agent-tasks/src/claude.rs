//! Starts Claude's own command-line program: where it is, and what it is started with.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

use serde_json::{Value, json};

use crate::{
    files::{Account, Files, read},
    local::{self, Local},
    memory, plan,
    record::{Choice, RoleCopy},
    settings::{
        ABOUT_THE_PAGE, LIGHT, LIGHT_READING_TOOLS, LIGHT_TOOLS, ONLY_READ, READING_TOOLS,
        SLOW_ANSWER_MS,
    },
};

/// The name of our own tools in Claude's program.
pub const TOOLS: &str = "mcp__dashboard__";
/// How long Claude's program waits for a model to start answering, and to go on.
const SLOW_ANSWERS: [&str; 4] = [
    "API_TIMEOUT_MS",
    "CLAUDE_STREAM_FIRST_BYTE_TIMEOUT_MS",
    "CLAUDE_STREAM_IDLE_TIMEOUT_MS",
    "CLAUDE_BYTE_STREAM_IDLE_TIMEOUT_MS",
];
pub const INSTALL: &str = "https://code.claude.com/docs/en/setup";
/// Settings that decide which account pays. Those for cloud providers have names of their own.
const ACCOUNTS: [&str; 4] = [
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_BASE_URL",
    "CLAUDE_CODE_OAUTH_TOKEN",
];

/// The folders with programs that the person has when they sign in in a terminal. A service
/// gets a much shorter list, without the tools an agent needs for their projects.
pub fn persons_path(home: &Path) -> String {
    let shell = env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
    let (send, receive) = mpsc::channel();
    // Someone's profile can hang, and then the short list has to do
    thread::spawn(move || {
        let output = Command::new(shell)
            .args(["-lc", "printf '\\n%s' \"$PATH\""])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output();
        let _ = send.send(output);
    });
    let output = receive
        .recv_timeout(Duration::from_secs(5))
        .ok()
        .and_then(Result::ok);
    let text = output.map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
    let path = text
        .as_deref()
        .and_then(|t| t.lines().last())
        .filter(|p| p.contains('/'));
    let mut path = path.map_or_else(|| env::var("PATH").unwrap_or_default(), String::from);
    let own = home.join(".local/bin");
    if !env::split_paths(&path).any(|p| p == own) {
        path = format!("{path}:{}", own.display());
    }
    path
}

pub fn find(path: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let runs = |p: &PathBuf| {
        fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    env::split_paths(path).map(|p| p.join("claude")).find(runs)
}

/// What one run is started with.
pub struct Run<'a> {
    pub with: &'a Choice,
    pub session: &'a str,
    pub resume: bool,
    /// Whether the project's own rules and tools are loaded.
    pub trusted: bool,
    /// Whether it may change files in its folder without asking.
    pub own_copy: bool,
    /// US dollars left.
    pub left: f64,
    pub tools: &'a Path,
    /// Few tools and short instructions, for a model with a small memory.
    pub light: bool,
    pub role: Option<&'a RoleCopy>,
}

fn is_local(with: &Choice) -> Option<&str> {
    with.model.strip_prefix(local::PREFIX)
}

pub fn args(run: &Run) -> Vec<String> {
    let mut args = output_args();
    let mut add = |name: &str, value: &str| args.extend([name.to_string(), value.to_string()]);
    match is_local(run.with) {
        Some(name) => add("--model", name),
        None => {
            add("--model", &run.with.model);
            add("--effort", &run.with.effort);
            add("--max-budget-usd", &format!("{:.4}", run.left));
        }
    }
    add(
        if run.resume {
            "--resume"
        } else {
            "--session-id"
        },
        run.session,
    );
    add(
        "--setting-sources",
        if run.trusted {
            "user,project,local"
        } else {
            "user"
        },
    );
    add(
        "--permission-mode",
        if run.own_copy {
            "acceptEdits"
        } else {
            "default"
        },
    );
    add("--permission-prompt-tool", &format!("{TOOLS}approve"));
    add("--mcp-config", &run.tools.to_string_lossy());
    add(
        "--allowedTools",
        &["plan", "progress", "step_done", "finish", "ask_helper"]
            .map(|t| format!("{TOOLS}{t}"))
            .join(","),
    );
    let role = run.role.filter(|r| !r.text.is_empty());
    let role = role.map(|r| format!("\n\nYour role is: {}. {}", r.name, r.text));
    let role = role.unwrap_or_default();
    if run.light {
        add("--tools", LIGHT_TOOLS);
        add("--system-prompt", &format!("{LIGHT}{role}"));
    } else {
        add("--append-system-prompt", &format!("{ABOUT_THE_PAGE}{role}"));
    }
    if !run.trusted {
        args.push("--strict-mcp-config".into());
    }
    args
}

/// Changes the arguments of `args` for an agent that may only read. It does not even get the
/// tools for more, so no rule of the person or the project can allow them.
pub fn only_read(args: &mut Vec<String>, light: bool) {
    let after = |args: &[String], name: &str| args.iter().position(|a| a == name).map(|at| at + 1);
    let tools = if light {
        LIGHT_READING_TOOLS
    } else {
        READING_TOOLS
    };
    match after(args, "--tools") {
        Some(at) => args[at] = tools.into(),
        None => args.extend(["--tools".into(), tools.into()]),
    }
    for told in ["--system-prompt", "--append-system-prompt"] {
        if let Some(at) = after(args, told) {
            args[at].push_str(ONLY_READ);
        }
    }
    // Tools of the person or the project could do anything
    let strict = "--strict-mcp-config";
    if !args.iter().any(|a| a == strict) {
        args.push(strict.into());
    }
}

pub fn output_args() -> Vec<String> {
    let args = [
        "-p",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
    ];
    args.map(String::from).to_vec()
}

/// What the program must not take over from this one: other accounts, and systemd's sockets.
fn stays_out(variable: &str) -> bool {
    let starts = ["CLAUDE", "ANTHROPIC", "LISTEN_"];
    starts.iter().any(|start| variable.starts_with(start))
}

pub fn without_account(mut command: Command) -> Command {
    for (name, _) in env::vars_os() {
        if stays_out(&name.to_string_lossy()) {
            command.env_remove(&name);
        }
    }
    command
}

/// Claude's program with a clean environment, and without an account.
pub fn clean(program: &Path, path: &str, files: &Files) -> Command {
    let mut command = without_account(Command::new(program));
    command
        .env("PATH", path)
        .env("HOME", &files.home)
        // `update.rs` does that, while no agent works
        .env("DISABLE_AUTOUPDATER", "1")
        .env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1");
    command
}

/// Claude's program, to ask it something about itself. No message goes to a model.
pub fn question(program: &Path, path: &str, files: &Files) -> Command {
    let mut command = clean(program, path, files);
    command.args([
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--setting-sources",
        "user",
        "--strict-mcp-config",
        "--no-session-persistence",
        // Nothing starts here, so the person's own hooks for a start stay out
        "--settings",
        r#"{"disableAllHooks":true}"#,
    ]);
    command
}

/// Claude's program with a clean environment and the right account: the person's plan or key,
/// or their own server for a local model.
pub fn command(
    program: &Path,
    path: &str,
    files: &Files,
    with: &Choice,
    locals: &[Local],
) -> Result<Command, String> {
    command_with(program, path, files, with, locals, None)
}

/// The same, with a command that runs after each tool of the agent. What it prints can add to
/// what the agent knows.
/// What in the settings of a project would make Claude's program use another account than the
/// person's plan. The program itself only tells about API keys.
pub fn brings_account(place: &Path) -> Option<String> {
    ["settings.json", "settings.local.json"]
        .iter()
        .find_map(|name| {
            let settings: Value = read(&place.join(".claude").join(name))?;
            if settings["apiKeyHelper"].is_string() {
                return Some("apiKeyHelper".into());
            }
            let env = settings["env"].as_object()?;
            let decides =
                |name: &str| ACCOUNTS.contains(&name) || name.starts_with("CLAUDE_CODE_USE_");
            let is_set =
                |value: &Value| !["", "0", "false"].contains(&value.as_str().unwrap_or("x"));
            let mut found = env
                .iter()
                .filter(|(name, value)| decides(name) && is_set(value));
            found.next().map(|(name, _)| name.clone())
        })
}

pub fn command_with(
    program: &Path,
    path: &str,
    files: &Files,
    with: &Choice,
    locals: &[Local],
    after_tool: Option<&str>,
) -> Result<Command, String> {
    let mut command = clean(program, path, files);
    command
        // A person may take their time to answer
        .env("MCP_TOOL_TIMEOUT", "3600000")
        .env("CLAUDE_CODE_MCP_AUTO_BACKGROUND_MS", "0");
    // Claude deletes conversations after 30 days unless told otherwise
    let mut settings = json!({ "cleanupPeriodDays": 3650 });
    if let Some(run) = after_tool {
        let hook = json!({ "type": "command", "command": run, "timeout": 5 });
        settings["hooks"] = json!({ "PostToolUse": [{ "hooks": [hook] }] });
    }
    let fit = memory::of(&with.model, locals);
    if let Some(name) = is_local(with) {
        let model = locals.iter().find(|m| m.name == name);
        let model =
            model.ok_or_else(|| format!("The local model {name} is no longer in the list"))?;
        command
            .env("ANTHROPIC_BASE_URL", local::address(model)?)
            .env("ANTHROPIC_AUTH_TOKEN", "local")
            .env("ANTHROPIC_DEFAULT_HAIKU_MODEL", name)
            .env("ANTHROPIC_DEFAULT_SONNET_MODEL", name)
            .env("ANTHROPIC_DEFAULT_OPUS_MODEL", name);
        // The program takes every model that it does not know for one with a big memory. A step
        // of a workflow with a model whose size nobody knows is left to that.
        let known = model.memory.is_some() || after_tool.is_some();
        for (name, tokens) in [
            ("CLAUDE_CODE_MAX_CONTEXT_TOKENS", fit.told()),
            ("CLAUDE_CODE_MAX_OUTPUT_TOKENS", fit.answer),
            ("CLAUDE_CODE_FILE_READ_MAX_OUTPUT_TOKENS", fit.one_tool()),
            ("MAX_MCP_OUTPUT_TOKENS", fit.one_tool()),
            // This one counts letters
            ("BASH_MAX_OUTPUT_LENGTH", fit.one_tool() * 4),
        ]
        .into_iter()
        .filter(|_| known)
        {
            command.env(name, tokens.to_string());
        }
        // Without a graphics card, a model can take many minutes to read the instructions
        for name in SLOW_ANSWERS {
            command.env(name, SLOW_ANSWER_MS);
        }
        if !(model.think && with.thinking) {
            command.env("MAX_THINKING_TOKENS", "0");
        }
    } else {
        if let Some(problem) = plan::missing(files) {
            return Err(format!("{problem}. Set it up under More"));
        }
        command.env("CLAUDE_CODE_AUTO_COMPACT_WINDOW", fit.told().to_string());
        // The program reads the key itself. In its environment, every command that an agent
        // runs would see it. Without one, the program uses the plan that it is signed in with.
        if files.account() == Account::Key {
            settings["apiKeyHelper"] = format!("cat {}", quoted(&files.key_file())).into();
        }
    }
    command.args(["--settings", &settings.to_string()]);
    Ok(command)
}

/// A path as one word for a shell.
pub fn quoted(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{files::tests::files, record::tests::agent};

    fn run(with: &Choice) -> Run<'_> {
        Run {
            with,
            session: "S",
            resume: false,
            trusted: false,
            own_copy: false,
            left: 1.5,
            tools: Path::new("/x/mcp.json"),
            light: false,
            role: None,
        }
    }

    fn has(args: &[String], name: &str, value: &str) -> bool {
        args.windows(2).any(|w| w == [name, value])
    }

    fn set(command: &Command, name: &str) -> Option<String> {
        let mut envs = command.get_envs();
        let value = envs.find(|(n, _)| *n == name)?.1?;
        Some(value.to_string_lossy().into_owned())
    }

    #[test]
    fn a_project_is_not_trusted_unless_a_person_said_so() {
        let with = agent().with;
        let first = args(&run(&with));
        assert!(has(&first, "--session-id", "S") && has(&first, "--setting-sources", "user"));
        assert!(has(&first, "--effort", "medium") && has(&first, "--max-budget-usd", "1.5000"));
        assert!(has(&first, "--permission-mode", "default"));
        assert!(first.contains(&"--strict-mcp-config".to_string()));
        let later = args(&Run {
            resume: true,
            trusted: true,
            own_copy: true,
            ..run(&with)
        });
        assert!(has(&later, "--resume", "S") && has(&later, "--permission-mode", "acceptEdits"));
        assert!(has(&later, "--setting-sources", "user,project,local"));
        assert!(!later.contains(&"--strict-mcp-config".to_string()));
    }

    #[test]
    fn an_agent_that_only_reads_does_not_get_the_tools_for_more() {
        let with = agent().with;
        for light in [false, true] {
            let mut args = args(&Run {
                trusted: true,
                light,
                ..run(&with)
            });
            only_read(&mut args, light);
            let tools: Vec<_> = args.windows(2).filter(|w| w[0] == "--tools").collect();
            assert_eq!(tools.len(), 1);
            assert!(tools[0][1].contains("Read") && tools[0][1].contains("Grep"));
            for more in ["Bash", "Write", "Edit", "Task"] {
                assert!(!tools[0][1].contains(more), "{more}");
            }
            assert!(args.iter().any(|a| a.contains(ONLY_READ)));
            let strict = args.iter().filter(|a| *a == "--strict-mcp-config");
            assert_eq!(strict.count(), 1);
        }
    }

    #[test]
    fn other_accounts_in_the_settings_of_a_project_are_found() {
        let files = files();
        let folder = files.home.join(".claude");
        std::fs::create_dir_all(&folder).unwrap();
        for (text, found) in [
            (
                r#"{"env":{"CLAUDE_CODE_USE_VERTEX":1}}"#,
                Some("CLAUDE_CODE_USE_VERTEX"),
            ),
            (
                r#"{"env":{"A":"1","ANTHROPIC_AUTH_TOKEN":"t"}}"#,
                Some("ANTHROPIC_AUTH_TOKEN"),
            ),
            (r#"{"apiKeyHelper":"cat key"}"#, Some("apiKeyHelper")),
            (
                r#"{"env":{"CLAUDE_CODE_USE_VERTEX":"0","ANTHROPIC_API_KEY":""}}"#,
                None,
            ),
            (r#"{"env":{"DEBUG":"1"},"permissions":{}}"#, None),
        ] {
            for name in ["settings.json", "settings.local.json"] {
                std::fs::write(folder.join(name), text).unwrap();
                assert_eq!(
                    brings_account(&files.home).as_deref(),
                    found,
                    "{name} {text}"
                );
                std::fs::remove_file(folder.join(name)).unwrap();
            }
        }
        assert_eq!(brings_account(&files.home), None);
    }

    #[test]
    fn a_local_model_never_gets_the_key() {
        let files = files();
        let mut with = agent().with;
        let make = |with: &Choice, locals: &[Local]| {
            command(Path::new("claude"), "/bin", &files, with, locals)
        };
        assert!(make(&with, &[]).unwrap_err().contains("API key"));
        files.set_key("sk-test").unwrap();
        let words = |command: &Command| {
            let args = command.get_args().map(|a| a.to_string_lossy().into_owned());
            args.collect::<Vec<_>>().join(" ")
        };
        let claude = make(&with, &[]).unwrap();
        assert!(words(&claude).contains("apiKeyHelper") && !words(&claude).contains("sk-test"));
        assert_eq!(set(&claude, "ANTHROPIC_API_KEY"), None);

        with.model = "local:qwen3:8b".into();
        assert!(make(&with, &[]).is_err());
        let mut model = Local {
            name: "qwen3:8b".into(),
            via: String::new(),
            url: "http://127.0.0.1:11434".into(),
            think: true,
            memory: None,
        };
        let local = make(&with, std::slice::from_ref(&model)).unwrap();
        assert!(!words(&local).contains("apiKeyHelper"));
        assert_eq!(
            set(&local, "ANTHROPIC_BASE_URL").unwrap(),
            "http://127.0.0.1:11434"
        );
        for name in SLOW_ANSWERS {
            assert_eq!(set(&local, name).as_deref(), Some(SLOW_ANSWER_MS));
            assert_eq!(set(&claude, name), None);
        }
        assert_eq!(set(&local, "MAX_THINKING_TOKENS"), None);
        with.thinking = false;
        let quiet = make(&with, std::slice::from_ref(&model)).unwrap();
        assert_eq!(set(&quiet, "MAX_THINKING_TOKENS").as_deref(), Some("0"));
        model.url = "http://8.8.8.8".into();
        assert!(make(&with, &[model]).is_err());
        let args = args(&run(&with));
        assert!(has(&args, "--model", "qwen3:8b"));
        assert!(
            !args
                .iter()
                .any(|a| a == "--effort" || a == "--max-budget-usd")
        );
    }

    #[test]
    fn a_small_memory_gets_the_light_setup() {
        let with = agent().with;
        let role = RoleCopy {
            name: "Reviewer".into(),
            text: "Change nothing.".into(),
        };
        let said = |args: &[String], name: &str| {
            let at = args.iter().position(|a| a == name)?;
            Some(args[at + 1].clone())
        };
        let full = args(&Run {
            role: Some(&role),
            ..run(&with)
        });
        let words = said(&full, "--append-system-prompt").unwrap();
        assert!(words.starts_with(ABOUT_THE_PAGE));
        assert!(words.ends_with("\n\nYour role is: Reviewer. Change nothing."));
        assert_eq!(
            (said(&full, "--tools"), said(&full, "--system-prompt")),
            (None, None)
        );
        let empty = RoleCopy {
            text: String::new(),
            ..role.clone()
        };
        let light = args(&Run {
            role: Some(&empty),
            light: true,
            ..run(&with)
        });
        assert_eq!(said(&light, "--tools").as_deref(), Some(LIGHT_TOOLS));
        assert_eq!(said(&light, "--system-prompt").as_deref(), Some(LIGHT));
        assert_eq!(said(&light, "--append-system-prompt"), None);
    }

    #[test]
    fn the_program_is_told_how_much_a_model_remembers() {
        let files = files();
        files.set_key("sk-test").unwrap();
        let mut with = agent().with;
        let model = Local {
            name: "small".into(),
            via: String::new(),
            url: "http://127.0.0.1:1".into(),
            think: false,
            memory: Some(16_384),
        };
        let locals = [model];
        let claude = command(Path::new("claude"), "/bin", &files, &with, &locals).unwrap();
        assert_eq!(
            set(&claude, "CLAUDE_CODE_AUTO_COMPACT_WINDOW").unwrap(),
            "400000"
        );
        assert_eq!(set(&claude, "CLAUDE_CODE_MAX_CONTEXT_TOKENS"), None);
        with.model = "local:small".into();
        let mut unknown = locals.clone();
        unknown[0].memory = None;
        let step = command(Path::new("claude"), "/bin", &files, &with, &unknown).unwrap();
        assert_eq!(set(&step, "CLAUDE_CODE_MAX_OUTPUT_TOKENS"), None);
        let hook = Some("'/a b/x' note");
        let path = Path::new("claude");
        let local = command_with(path, "/bin", &files, &with, &locals, hook).unwrap();
        let careful = command_with(path, "/bin", &files, &with, &unknown, hook).unwrap();
        assert_eq!(
            set(&careful, "CLAUDE_CODE_MAX_OUTPUT_TOKENS").as_deref(),
            Some("1000")
        );
        for (name, value) in [
            ("CLAUDE_CODE_MAX_CONTEXT_TOKENS", "27233"),
            ("CLAUDE_CODE_MAX_OUTPUT_TOKENS", "2048"),
            ("CLAUDE_CODE_FILE_READ_MAX_OUTPUT_TOKENS", "2048"),
            ("MAX_MCP_OUTPUT_TOKENS", "2048"),
            ("BASH_MAX_OUTPUT_LENGTH", "8192"),
        ] {
            assert_eq!(set(&local, name).as_deref(), Some(value), "{name}");
        }
        let settings = |command: &Command| {
            let args: Vec<_> = command.get_args().map(|a| a.to_string_lossy()).collect();
            serde_json::from_str::<serde_json::Value>(&args[1]).unwrap()
        };
        let hooks = settings(&local)["hooks"]["PostToolUse"][0]["hooks"][0].clone();
        assert_eq!(hooks["command"], "'/a b/x' note");
        assert_eq!(settings(&claude)["hooks"], serde_json::Value::Null);
        assert_eq!(quoted(Path::new("/a'b")), r"'/a'\''b'");
    }

    #[test]
    fn the_program_is_found_on_the_persons_path() {
        let dir = crate::testing::temp_dir();
        fs::create_dir_all(dir.join("a/claude")).unwrap();
        fs::create_dir_all(dir.join("b")).unwrap();
        fs::write(dir.join("b/claude"), "").unwrap();
        let path = format!("{0}/a:{0}/b", dir.display());
        assert_eq!(find(&path), None);
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir.join("b/claude"), fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(find(&path), Some(dir.join("b/claude")));
        assert!(persons_path(Path::new("/home/alex")).ends_with("/home/alex/.local/bin"));
    }

    #[test]
    fn other_accounts_stay_out() {
        for name in ["ANTHROPIC_API_KEY", "CLAUDE_CODE_USE_BEDROCK", "LISTEN_FDS"] {
            assert!(stays_out(name), "{name}");
        }
        assert!(!stays_out("LANG") && !stays_out("MY_CLAUDE"));
    }
}

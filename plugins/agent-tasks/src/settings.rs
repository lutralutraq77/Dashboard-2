//! Every model, time and limit of this program. Change them here.

use std::time::Duration;

/// Claude's models until Claude's program has said which ones there are, see `models.rs`: the
/// name it is called with, and the name people see. The first one is chosen for a new agent.
pub const MODELS: [(&str, &str); 4] = [
    ("claude-opus-5-6", "Opus 5.6"),
    ("claude-sonnet-5-6", "Sonnet 5.6"),
    ("claude-haiku-5-5", "Haiku 5.5"),
    ("claude-fable-5-2", "Fable 5.2"),
];

/// How often Claude's program is looked at, and how often a newer one is looked for.
pub const LOOK_FOR_PROGRAM: Duration = Duration::from_secs(60);
pub const UPDATE_EVERY: Duration = Duration::from_secs(24 * 3600);
/// How long an update may take. The program is large, and a line can be slow.
pub const UPDATE_FOR: Duration = Duration::from_secs(20 * 60);

/// How often it is checked whether the person signed in to Claude's program, or out.
pub const LOOK_AT_SIGN_IN: Duration = Duration::from_secs(5);
/// How old the limits of a Claude plan may be while an agent works, and when none does.
pub const PLAN_IN_USE: Duration = Duration::from_secs(5 * 60);
pub const PLAN_AT_REST: Duration = Duration::from_secs(30 * 60);

pub const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

pub fn usual_effort(model: &str) -> &'static str {
    match model.starts_with("claude-fable-") {
        true => "high",
        false => "medium",
    }
}

/// A new agent may spend this much, in US dollars, and work this long on one message.
pub const LIMIT: f64 = 5.0;
pub const MINUTES: u32 = 60;
pub const HIGHEST_LIMIT: f64 = 1000.0;
pub const MOST_MINUTES: u32 = 24 * 60;

/// Memory (the context size of a model), in tokens. Everything else follows from these numbers,
/// see `memory.rs`. Claude's models have this much.
pub const CLAUDE_MEMORY: u64 = 1_000_000;
/// An agent does not fit in less. A local model without a size is used as if it had this.
pub const LEAST_MEMORY: u64 = 8_000;
/// From here up an agent gets every tool. Below, it gets the light setup.
pub const FULL_FROM: u64 = 32_000;
/// What is loaded before the first message, about.
pub const START_FULL: u64 = 12_500;
pub const START_LIGHT: u64 = 3_700;
/// The longest answer. A small memory keeps an eighth of itself free for it.
pub const LONGEST_ANSWER: u64 = 32_000;
/// The older part of a chat is shortened here at the latest.
pub const SHORTEN_AT: u64 = 367_000;
pub const LIGHT_TOOLS: &str = "Read,Edit,Write,Bash,Glob,Grep";
/// The tools of an agent that may only read. Nothing in here changes a file or runs a program.
pub const READING_TOOLS: &str = "Read,Glob,Grep,WebFetch,WebSearch,AskUserQuestion";
pub const LIGHT_READING_TOOLS: &str = "Read,Glob,Grep";
/// How long a server with a local model may take to say how much memory it has.
pub const ASK_FOR: Duration = Duration::from_secs(3);

pub const LONGEST_NOTE: usize = 500;
/// An agent hears its pinned note again after this many tools.
pub const NOTE_EVERY: u32 = 20;
pub const LONGEST_ROLE: usize = 4_000;
pub const LONGEST_BUTTON: usize = 1_000;
/// How many roles, and how many buttons.
pub const MOST_ITEMS: usize = 40;
/// How many ways one task can be tried.
pub const MOST_TRIES: usize = 3;
/// How long the other tries may take to stop, once a person kept one.
pub const TRIES_STOP: Duration = Duration::from_secs(60);

/// A run waits this long for an answer. Then it ends, and the answer starts a new one.
pub const PATIENCE: Duration = Duration::from_secs(600);
/// Time to stop by itself after being asked, before it is made to.
pub const STOPPING: Duration = Duration::from_secs(10);
/// Log lines kept in the record. The file has all of them.
pub const LOG_LINES: usize = 200;
/// Past chats that the list shows.
pub const CHATS_SHOWN: usize = 50;
pub const LONGEST_MESSAGE: usize = 100_000;
/// Files in a message: the largest, in bytes, how many, and how long one stays that is not sent.
pub const LARGEST_FILE: u64 = 10 * 1024 * 1024;
pub const MOST_ATTACHED: usize = 10;
pub const UPLOAD_KEPT: Duration = Duration::from_secs(24 * 3600);
/// A command that a person runs from an answer: its longest text, how long it may take, and how
/// many bytes of its output are kept.
pub const LONGEST_COMMAND: usize = 10_000;
pub const RUN_FOR: Duration = Duration::from_secs(10 * 60);
pub const RUN_SHOWN: usize = 60_000;
pub const LONGEST_LINE: usize = 200;
pub const MOST_STEPS: usize = 60;
pub const MOST_AGENTS: usize = 40;
/// A move sends an agent to another server in parts of this many bytes. In a request they take
/// twice as much, and a request has at most a million.
pub const MOVE_PART: usize = 400_000;
/// The most that an agent can take along, and how many can be arriving at the same time.
pub const MOST_MOVED: u64 = 256 * 1024 * 1024;
pub const MOST_ARRIVING: usize = 3;
/// The most that comes along of what waits, and of the files of one step.
pub const MOST_WAITING: usize = 100;
pub const MOST_FILES: usize = 1000;
/// What an unfinished move left behind goes after this long.
pub const MOVE_KEPT: Duration = Duration::from_secs(3600);
/// How many answers are kept for requests that may come twice.
pub const ANSWERS_KEPT: usize = 200;
/// How often the courier looks at a helper on another server that works, and at every how many
/// of those looks also at one that does not.
pub const HELPER_EVERY: Duration = Duration::from_secs(3);
pub const HELPER_REST: u32 = 10;
/// So many helpers that were given up are remembered until their server has heard it.
pub const FAREWELLS: usize = 100;
/// How often an agent may ask its helper before a person writes again.
pub const MOST_ASKED: u32 = 20;
/// The most letters of a helper's answer.
pub const HELPER_ANSWER: usize = 8_000;
/// Lines of one file's changes that the page gets.
pub const DIFF_LINES: usize = 3000;
/// A new local model may take this long for its trial: it has to be loaded first.
pub const TRY_FOR: Duration = Duration::from_secs(600);
/// One answer of a local model may take an hour, in milliseconds. The time limit of the
/// message still counts.
pub const SLOW_ANSWER_MS: &str = "3600000";
/// The changed files are looked up at most this often while an agent works.
pub const LOOK_EVERY: Duration = Duration::from_secs(2);

/// What every agent is told about working here, after Claude's own instructions.
pub const ABOUT_THE_PAGE: &str = "\
You work as an agent on a server. The person follows you on a web page and may be away for hours.

Report with the tools of the server called dashboard:
- For work with more than one part, call plan first: short steps, each with a goal that says when \
it is done. Skip the plan for a question you can answer at once.
- Call progress when you begin a step and when you are well into it. `about` is one or two plain \
sentences on what you do now and why; it is shown large.
- Call step_done as soon as a step is finished, with a note on its result. Your changed files are \
then committed for you, so do not commit them yourself.
- Call finish when the whole task is done, with a short summary.

Ask with AskUserQuestion before anything that cannot be undone, or when a choice is the person's to \
make. Tools that need permission are shown to them, and a refusal comes with their reason.
Only the person merges your branch. Push nothing anywhere unless they ask for it.
In a message you can point at a step by its id in square brackets, such as [s2].";

/// What an agent that may only read is told as well.
pub const ONLY_READ: &str = "

You may only read here. You cannot change files or run commands, and nobody will allow it. Say \
what you found, and what should be changed, with the file and the line.";

/// All that an agent with a small memory is told: this takes the place of Claude's own
/// instructions, which would fill most of it.
pub const LIGHT: &str = "\
You are an agent that works on a server, in the current folder. Use the tools to read, search and \
change files and to run commands. Read a file before you change it, in parts if it is long. Keep \
answers and command output short: your memory is small, and older messages are shortened.
Tools that need permission are shown to the person, who may be away for hours.
Report with the tools of the server called dashboard: plan first if the task has parts, then \
progress when you begin a step, step_done when it is finished, and finish when all is done. \
Changed files are committed for you. Never merge or push.
If you need a decision from the person, end your answer with the question.";

pub const GO_ON: &str = "Go on from where you stopped.";

/// What an agent does while Claude's program is being updated.
pub const WAITS: &str = "Waiting for an update of Claude Code";
pub const RESTARTED: &str = "The server or this program was restarted while you worked. Check what \
is there, then go on from where you stopped.";

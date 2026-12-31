//! Limits, times, and the words that every chat starts with.

use std::time::Duration;

/// The version of `ai-box program` that this plugin understands. From 2 on, AI Box has limits and a
/// space of its own.
pub const PROGRAM: u64 = 2;
/// A question to ai-box. The dashboard waits 20 seconds for an answer.
pub const SHORT: Duration = Duration::from_secs(16);
/// Building the box, or getting a new Claude Code.
pub const LONG: Duration = Duration::from_secs(60 * 60);
/// A chat gets this long to end by itself.
pub const TO_END: Duration = Duration::from_secs(5);
/// How long a new chat waits for the old one to close. Less than the 20 seconds for an answer.
pub const TO_CLOSE: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 15 });
/// A shell that nobody uses is closed after this.
pub const SHELL_IDLE: Duration = Duration::from_secs(15 * 60);

/// The same for the box that shows files and changes.
pub const DESK_IDLE: Duration = Duration::from_secs(5 * 60);

/// How long a box may take to pack commits, or to take them in.
pub const TO_SYNC: Duration = Duration::from_secs(10 * 60);
/// Most bytes of commits that go in or out at once.
pub const LARGEST_PACK: u64 = 500 * 1024 * 1024;

/// Longest line that is read from Claude, in bytes.
pub const LINE: u64 = 16 * 1024 * 1024;
/// Longest text that is kept of one entry in a chat, in bytes.
pub const TEXT: usize = 100_000;
/// The same for what a tool said, of which the page shows only a part.
pub const TOOL_TEXT: usize = 4_000;
/// Most entries that are kept of a chat. The oldest go first.
pub const ENTRIES: usize = 1_000;
/// Most earlier chats that a project keeps. The one that was used longest ago goes first.
pub const CHATS: usize = 500;
/// Most bytes of a chat that are sent to the page at once.
pub const CHAT: usize = 4_000_000;
/// Longest message to Claude, in bytes.
pub const MESSAGE: usize = 200_000;
/// Longest answer to a plan or to questions, in bytes.
pub const ANSWER: usize = 20_000;
/// Most steps in Claude's list that are kept.
pub const STEPS: usize = 100;
/// Longest reason for a site, in letters.
pub const WHY: usize = 200;

/// Claude's models until the Claude Code in the box has said which ones it knows.
pub const MODELS: [(&str, &str); 4] = [
    ("claude-opus-5-6", "Opus 5.6"),
    ("claude-sonnet-5-6", "Sonnet 5.6"),
    ("claude-haiku-5-5", "Haiku 5.5"),
    ("claude-fable-5-2", "Fable 5.2"),
];
pub const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// The skill of Claude Code that does research.
pub const RESEARCH: &str = "/deep-research";
/// Skills that come with Claude Code, but only change its own settings or need more than the
/// sign-in of a box can do.
pub const HIDDEN_SKILLS: [&str; 6] = [
    "debug",
    "doctor",
    "fewer-permission-prompts",
    "plugin-authoring",
    "schedule",
    "update-config",
];
pub const MOST_SKILLS: usize = 200;

/// Files in a message, in bytes. web/files.js has the first two as well.
pub const MOST_FILES: usize = 10;
pub const LARGEST_FILE: usize = 10 * 1024 * 1024;
pub const LARGEST_PICTURE: usize = 5 * 1024 * 1024;
pub const LARGEST_TEXT: usize = 1024 * 1024;
/// Claude takes 32 MB, and letters need a third more room than bytes.
pub const MOST_AT_ONCE: usize = 20 * 1024 * 1024;
/// Files that were not sent yet, of all messages together.
pub const MOST_WAITING: usize = 60 * 1024 * 1024;

/// What Claude is told about where it is.
pub const ABOUT: &str = "You run in AI Box, a closed box on the user's server. You see only this project's \
    folder. The user watches this chat on a web page and cannot see a terminal. Files that hold secrets look \
    empty to you on purpose: say so if you need one, and do not try to get around it, and never commit such \
    a file, because it would lose what is in it. The user can open the files of the project on the page, also \
    pictures. Only a few sites are open. \
    When a site is refused (error 403 from the proxy), use the tool ask_for_site with the site's name and one \
    short sentence about what you need it for. Only the user can open it. If they say no, go on without it and \
    do not ask for it again. Addresses in the user's home network and on this server always stay closed. The user \
    sees your list of steps beside the chat: keep one with TaskCreate and TaskUpdate for work with several steps.";

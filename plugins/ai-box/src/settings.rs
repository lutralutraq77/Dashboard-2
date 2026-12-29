//! Limits, times, and the words that every chat starts with.

use std::time::Duration;

/// The oldest `ai-box program` that this plugin understands, and the only one so far.
pub const PROGRAM: u64 = 1;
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

/// Longest line that is read from Claude, in bytes.
pub const LINE: u64 = 16 * 1024 * 1024;
/// Longest text that is kept of one entry in a chat, in bytes.
pub const TEXT: usize = 100_000;
/// The same for what a tool said, of which the page shows only a part.
pub const TOOL_TEXT: usize = 4_000;
/// Most entries that are kept of a chat. The oldest go first.
pub const ENTRIES: usize = 1_000;
/// Most bytes of a chat that are sent to the page at once.
pub const CHAT: usize = 4_000_000;
/// Longest message to Claude, in bytes.
pub const MESSAGE: usize = 200_000;
/// Longest reason for a site, in letters.
pub const WHY: usize = 200;

/// What Claude is told about where it is.
pub const ABOUT: &str = "You run in AI Box, a closed box on the user's server. You see only this project's \
    folder. The user watches this chat on a web page and cannot see a terminal. Files that hold secrets look \
    empty to you on purpose: say so if you need one, and do not try to get around it. Only a few sites are open. \
    When a site is refused (error 403 from the proxy), use the tool ask_for_site with the site's name and one \
    short sentence about what you need it for. Only the user can open it. If they say no, go on without it and \
    do not ask for it again. Addresses in the user's home network and on this server always stay closed.";

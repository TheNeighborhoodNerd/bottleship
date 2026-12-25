//! A container's console (C5 Task 8, decision 1): a shell started in the
//! container with a terminal (exec), or the container's own terminal
//! (attach), relayed between the engine on the machine and a browser.
//!
//! - Needs the machine-only allow word `console`; a protected container,
//!   or one whose `ghostship.deny` lists `console`, is refused.
//! - What is typed and shown is relayed in pages and never logged or kept,
//!   here or in Bottleship: only "opened" and "closed", who and which
//!   container.
//! - Closed after [`IDLE_SECONDS`] without anything typed, at both ends.

use serde::{Deserialize, Serialize};

/// The allow word (machine only) and the Hello feature.
pub const WORD: &str = "console";
pub const FEATURE_CONSOLE: &str = "console";
/// Most bytes in one page of output, before base64 (well under
/// [`crate::MAX_MESSAGE`]).
pub const MAX_CHUNK: usize = 16 * 1024;
/// Most bytes in one page of typing (a paste is sent in pages).
pub const MAX_INPUT: usize = 4096;
/// Closed after this long without anything typed (decision 1).
pub const IDLE_SECONDS: u64 = 15 * 60;
/// Most consoles open on one machine at once.
pub const MAX_OPEN: usize = 4;
/// Most words in a command, and characters in one word.
pub const MAX_WORDS: usize = 16;
pub const MAX_WORD: usize = 256;
/// The shells offered first; any other command can be typed.
pub const SHELLS: [&str; 3] = ["/bin/sh", "/bin/bash", "/bin/ash"];
/// The size used when the browser says none.
pub const DEFAULT_ROWS: u16 = 24;
pub const DEFAULT_COLS: u16 = 80;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerminalKind {
    /// A new process in the container, with a terminal.
    Exec,
    /// The container's own main process (its terminal must be on).
    Attach,
}

/// Open a console. Answered once it is open (or refused); its output follows
/// as [`TerminalOutput`] and its end as [`TerminalClosed`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerminalOpen {
    pub id: u64,
    pub at: i64,
    /// Bottleship's name for this console ([`session_ok`]).
    pub session: String,
    pub container: String,
    pub kind: TerminalKind,
    /// Exec only: the command, as words.
    #[serde(default)]
    pub command: Vec<String>,
    /// Exec only: who runs it (empty: the container's own user).
    #[serde(default)]
    pub user: String,
    pub rows: u16,
    pub cols: u16,
}

/// What was typed: [`encode`]d bytes, at most [`MAX_INPUT`] before encoding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerminalInput {
    pub at: i64,
    pub session: String,
    pub data: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerminalResize {
    pub at: i64,
    pub session: String,
    pub rows: u16,
    pub cols: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerminalClose {
    pub at: i64,
    pub session: String,
}

/// A page of output: [`encode`]d bytes, at most [`MAX_CHUNK`] before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerminalOutput {
    pub session: String,
    pub data: String,
}

/// A console ended: the process ended, it was idle, it was closed, or the
/// engine went away.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerminalClosed {
    pub session: String,
    pub why: String,
}

/// Bytes for a message.
pub fn encode(bytes: &[u8]) -> String {
    data_encoding::BASE64.encode(bytes)
}

/// Bytes from a message; `None` if not base64 or longer than `max`.
pub fn decode(text: &str, max: usize) -> Option<Vec<u8>> {
    if text.len() > max.div_ceil(3) * 4 {
        return None;
    }
    let bytes = data_encoding::BASE64.decode(text.as_bytes()).ok()?;
    (bytes.len() <= max).then_some(bytes)
}

/// A console's name: 32 lower-case hex characters.
pub fn session_ok(session: &str) -> bool {
    session.len() == 32
        && session
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// A container's name as the engines allow them.
pub fn container_ok(name: &str) -> bool {
    name.len() <= 128
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c))
}

/// A user for exec: a name or number, optionally `:group`.
pub fn user_ok(user: &str) -> bool {
    user.len() <= 64
        && user.split(':').count() <= 2
        && user.split(':').all(|part| {
            !part.is_empty()
                && !part.starts_with('-')
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
        })
        || user.is_empty()
}

/// A size the engine takes (zero or silly sizes become the default).
pub fn size(rows: u16, cols: u16) -> (u16, u16) {
    let rows = if (2..=500).contains(&rows) {
        rows
    } else {
        DEFAULT_ROWS
    };
    let cols = if (10..=1000).contains(&cols) {
        cols
    } else {
        DEFAULT_COLS
    };
    (rows, cols)
}

/// What's wrong with an open request, if anything (checked at both ends).
pub fn problem(open: &TerminalOpen) -> Option<&'static str> {
    if !session_ok(&open.session) {
        return Some("that isn't a console's name");
    }
    if !container_ok(&open.container) {
        return Some("that isn't a container's name");
    }
    match open.kind {
        TerminalKind::Attach => {
            if !open.command.is_empty() || !open.user.is_empty() {
                return Some("attaching takes no command or user");
            }
        }
        TerminalKind::Exec => {
            if open.command.is_empty() || open.command.len() > MAX_WORDS {
                return Some("say which command to run");
            }
            if open.command.iter().any(|word| {
                word.is_empty() || word.len() > MAX_WORD || word.chars().any(char::is_control)
            }) {
                return Some("a word of the command isn't plain text");
            }
            if !user_ok(&open.user) {
                return Some("that isn't a user");
            }
        }
    }
    None
}

/// Whether a console that last had typing at `last` (seconds) is idle at
/// `now` (decision 1: 15 minutes).
pub fn idle(last: u64, now: u64) -> bool {
    now.saturating_sub(last) >= IDLE_SECONDS
}

#[cfg(test)]
#[path = "terminal_tests.rs"]
mod tests;

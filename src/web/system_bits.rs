//! Class names and time formats of a host's System tab (kept out of the
//! pages folder, as the screens test asks).

/// A day's heading in the log.
pub const DAY: &str = "%A %-d %B %Y";
/// The day itself, to tell two apart.
pub const DAY_KEY: &str = "%Y-%m-%d";

/// A message's level, as its class.
pub fn level_class(level: u8) -> &'static str {
    match level {
        0..=3 => "sys-level sys-level-error",
        4 => "sys-level sys-level-warning",
        _ => "sys-level",
    }
}

/// `host-system-20261213T120000Z.log`, with anything but plain letters,
/// digits, dots and dashes made `-`.
pub fn file_name(host: &str, stamp: &str) -> String {
    let safe: String = host
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect();
    format!("{safe}-system-{stamp}.log")
}

/// Names of the change forms' fields and what they ask for.
pub const DO: &str = "do";
pub const ON: &str = "on";
pub const MOUNT: &str = "mount";
pub const UNMOUNT: &str = "unmount";
pub const FORMAT: &str = "format";
pub const CARD: &str = "card";
pub const KEEP: &str = "keep";
pub const UNDO: &str = "undo";
pub const ADD: &str = "add";
pub const SAVE: &str = "save";
pub const LOCK: &str = "lock";
pub const UNLOCK: &str = "unlock";
pub const REMOVE: &str = "remove";
/// The passwords' fields, never repeated into a page.
pub const PASSWORD: &str = "password";
pub const AGAIN: &str = "again";
/// Said in place of the passwords: one was typed.
pub const PASSWORD_TYPED: &str = "password_typed";
/// When a trial ends, carried in the page's address.
pub const TRIAL: &str = "trial";
/// How a trial's time left is written: `0:47`.
pub fn left(seconds: u32) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

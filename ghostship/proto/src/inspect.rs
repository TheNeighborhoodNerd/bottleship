//! A container's details (C1 "See more", spec 3.2) and the rules that hide
//! secrets in them. The rules live here so Ghostship hides before sending
//! and Bottleship can hide again before drawing (defence in depth).
//! Portainer shows every value in plain text (measured 2026-12-13); ours
//! never sends a secret value at all.
use serde::{Deserialize, Serialize};

use crate::inventory::{ContainerNetwork, Mount, PAGE_BUDGET};

pub const FEATURE_INSPECT: &str = "inspect";
pub const MAX_ENV: usize = 100;
pub const MAX_LABELS: usize = 64;
/// Longest value kept, in characters.
pub const MAX_VALUE: usize = 300;
/// What a hidden part of a value is replaced with.
pub const HIDDEN: &str = "hidden";

pub const FEATURE_CONTAINER_STATS: &str = "container_stats";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContainerStatsRequest {
    pub id: u64,
    pub at: i64,
    pub container: String,
}

/// One container's use right now, for its Stats tab (spec 3.3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContainerLive {
    pub at: i64,
    pub usage: crate::ContainerUsage,
    /// False when the engine gave no network numbers (rootless Podman on
    /// pasta often does not): `usage.receive` and `usage.send` are then 0
    /// and must not be drawn as 0.
    pub network_reported: bool,
    /// Disk reads and writes, bytes a second.
    pub block_read: u64,
    pub block_write: u64,
    pub pids: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InspectRequest {
    pub id: u64,
    pub at: i64,
    pub container: String,
}

/// `value: None` means hidden.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvVar {
    pub name: String,
    pub value: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortLine {
    pub container_port: u16,
    pub protocol: String,
    pub host_ip: String,
    pub host_port: Option<u16>,
}

/// A mount as the inventory shows it, plus its options as given
/// (`Z`, `z`, `ro`, ...).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetailMount {
    pub mount: Mount,
    pub mode: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetailNetwork {
    pub network: ContainerNetwork,
    pub aliases: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Health {
    pub status: String,
    pub failing_streak: u32,
    /// The last check's output, cut and hidden by rule.
    pub last_output: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContainerDetails {
    pub name: String,
    /// 12 characters.
    pub id: String,
    pub image: String,
    pub image_id: String,
    /// The repo digest of the image it runs (what C2 compares); none for a
    /// locally built image.
    pub image_digest: Option<String>,
    pub created: String,
    pub started_at: Option<String>,
    pub state: String,
    pub exit_code: i64,
    pub restart_policy: String,
    pub restart_count: u32,
    pub health: Option<Health>,
    pub command: Vec<String>,
    pub entrypoint: Vec<String>,
    pub working_dir: String,
    pub user: String,
    pub network_mode: String,
    pub pod: Option<String>,
    pub privileged: bool,
    pub cap_add: Vec<String>,
    pub read_only_root: bool,
    /// Bytes; 0 means no limit.
    pub memory_limit: u64,
    /// Billionths of a CPU; 0 means no limit.
    pub nano_cpus: u64,
    pub pids_limit: Option<i64>,
    pub env: Vec<EnvVar>,
    pub ports: Vec<PortLine>,
    pub mounts: Vec<DetailMount>,
    pub networks: Vec<DetailNetwork>,
    pub labels: Vec<(String, Option<String>)>,
    /// The checked quadlet unit that runs it.
    pub quadlet_unit: Option<String>,
    /// `io.containers.autoupdate`.
    pub auto_update: Option<String>,
    /// How many values were hidden.
    pub hidden: u32,
    /// Something was cut to fit one message.
    pub cut: bool,
    /// What isn't shown exactly as it is: `env:NAME`, `label:NAME`,
    /// `command`, `entrypoint`. A form never sends such a value back.
    #[serde(default)]
    pub not_whole: Vec<String>,
    /// What an Edit that changes another setting needs typed again, as
    /// nobody was shown it: `env:NAME`, and where nothing can be typed,
    /// `command`, `entrypoint`, `health check`, `log settings`, `network
    /// settings`.
    #[serde(default)]
    pub retype: Vec<String>,
}

const SECRET_PARTS: [&str; 20] = [
    "password",
    "passwd",
    "pass",
    "pwd",
    "secret",
    "token",
    "key",
    "apikey",
    "auth",
    "credential",
    "credentials",
    "cred",
    "creds",
    "private",
    "salt",
    "cookie",
    "session",
    "signature",
    "dsn",
    "cert",
];
const HASH_MARKS: [&str; 7] = ["$2a$", "$2b$", "$2y$", "$apr1$", "$5$", "$6$", "$argon2"];

/// `DB_PASSWORD` -> `db`, `password`; `apiKey` -> `api`, `key`.
fn name_parts(name: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut part = String::new();
    let mut previous_lower = false;
    for letter in name.chars() {
        if matches!(letter, '_' | '-' | '.') {
            parts.push(std::mem::take(&mut part));
            previous_lower = false;
            continue;
        }
        if letter.is_uppercase() && previous_lower {
            parts.push(std::mem::take(&mut part));
        }
        previous_lower = letter.is_lowercase();
        part.extend(letter.to_lowercase());
    }
    parts.push(part);
    parts.retain(|part| !part.is_empty());
    parts
}

/// A name whose value is secret, whatever the value.
pub fn secret_name(name: &str) -> bool {
    name_parts(name)
        .iter()
        .any(|part| SECRET_PARTS.iter().any(|word| part.ends_with(word)))
}

fn looks_like_jwt(value: &str) -> bool {
    // Anywhere in the value: a JWT is often one word of a longer line
    // (`Authorization: Bearer eyJ...`, `token=eyJ...`).
    value
        .split(|letter: char| {
            !(letter.is_ascii_alphanumeric() || matches!(letter, '-' | '_' | '.'))
        })
        .any(|word| {
            let parts: Vec<&str> = word.split('.').collect();
            word.len() > 40 && parts.len() == 3 && parts.iter().all(|part| !part.is_empty())
        })
}

fn has_key_like_run(value: &str) -> bool {
    value
        .split(|letter: char| !(letter.is_ascii_alphanumeric() || matches!(letter, '+' | '=')))
        .any(|run| {
            run.len() >= 32
                && run.chars().any(|letter| letter.is_ascii_alphabetic())
                && run.chars().any(|letter| letter.is_ascii_digit())
        })
}

/// A value that is secret whatever its name.
pub fn secret_value(value: &str) -> bool {
    value.contains("-----BEGIN")
        || looks_like_jwt(value)
        || HASH_MARKS.iter().any(|mark| value.contains(mark))
        || has_key_like_run(value)
}

/// `scheme://user:password@host/...` with the password replaced; `None`
/// when the value has no such password.
pub fn without_url_password(value: &str) -> Option<String> {
    let start = value.find("://")? + 3;
    let rest = &value[start..];
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let at = rest[..authority_end].rfind('@')?;
    let colon = rest[..at].find(':')?;
    Some(format!(
        "{}{}{HIDDEN}{}",
        &value[..start],
        &rest[..=colon],
        &rest[at..]
    ))
}

/// The value to show for `name`, or `None` when it is hidden. A file path
/// under a `..._FILE` name is shown (it points at a secret, as Docker
/// secrets do); a URL keeps everything but its password.
pub fn hide_value(name: &str, value: &str) -> Option<String> {
    let points_at_a_file = name.to_ascii_uppercase().ends_with("_FILE") && value.starts_with('/');
    if (secret_name(name) && !points_at_a_file) || secret_value(value) {
        return None;
    }
    Some(without_url_password(value).unwrap_or_else(|| value.to_owned()))
}

/// Hides the values of what look like secrets in web addresses in a log
/// line, so a proxy's access log can't hand them to whoever reads it:
/// `?code=abc` → `?code=…`. A name counts as secret if it contains token,
/// key, secret, pass, code, sig, auth or session (X-Plex-Token,
/// access_token, X-Amz-Signature…); encoded and HTML-escaped addresses are
/// read too. Not every secret can be recognised.
pub fn redact(line: &str) -> String {
    const SECRET_PARTS: [&str; 8] = [
        "token", "key", "secret", "pass", "code", "sig", "auth", "session",
    ];
    // Encoded separators read as plain ones (a redirect address inside an
    // address), and HTML's &amp; as &.
    let mut plain = String::with_capacity(line.len());
    let mut rest = line;
    while !rest.is_empty() {
        let lower = rest
            .get(..5)
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        let (swap, skip) = if lower.starts_with("%3f") {
            ("?", 3)
        } else if lower.starts_with("%26") {
            ("&", 3)
        } else if lower.starts_with("%3d") {
            ("=", 3)
        } else if lower == "&amp;" {
            ("&", 5)
        } else {
            let first = rest.chars().next().map_or(1, char::len_utf8);
            plain.push_str(rest.get(..first).unwrap_or(""));
            rest = rest.get(first..).unwrap_or("");
            continue;
        };
        plain.push_str(swap);
        rest = rest.get(skip..).unwrap_or("");
    }
    let mut out = String::with_capacity(plain.len());
    let mut rest = plain.as_str();
    while let Some(at) = rest.find(['?', '&', '#', ';']) {
        let (before, from) = rest.split_at(at);
        out.push_str(before);
        let (mark, after) = from.split_at(1);
        out.push_str(mark);
        let name_end = after.find('=').unwrap_or(0);
        let name = after.get(..name_end).unwrap_or("");
        let lower = name.to_ascii_lowercase();
        let is_secret = name_end > 0
            && name.len() <= 64
            && !name.contains(|c: char| c.is_whitespace() || "?&#;".contains(c))
            && SECRET_PARTS.iter().any(|part| lower.contains(part));
        if is_secret {
            out.push_str(name);
            out.push_str("=…");
            let value = after.get(name_end + 1..).unwrap_or("");
            let end = value
                .find(|c: char| "&#;\"'<>".contains(c) || c.is_whitespace())
                .unwrap_or(value.len());
            rest = value.get(end..).unwrap_or("");
        } else {
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// Whether nothing of `value` goes unseen on a page: it isn't hidden, masked
/// or cut.
pub fn shown_in_full(name: &str, value: &str) -> bool {
    hide_value(name, value).as_deref() == Some(value)
        && redact(value) == value
        && value.chars().count() < MAX_VALUE
}

/// Whether nothing of these words goes unseen.
pub fn words_shown_in_full(words: &[String]) -> bool {
    hide_args(words) == words
        && words
            .iter()
            .all(|word| redact(word) == *word && word.chars().count() < MAX_VALUE)
}

/// Whether a form can hold `value` and send it back exactly: seen in full,
/// and on one line.
pub fn shown_whole(name: &str, value: &str) -> bool {
    shown_in_full(name, value) && !value.contains(['\n', '\r'])
}

/// The same for a program's words.
pub fn words_shown_whole(words: &[String]) -> bool {
    words_shown_in_full(words) && !words.iter().any(|word| word.contains(['\n', '\r']))
}

/// One log line with its secrets hidden (containers C1, logs). Shown and
/// downloaded log lines go through this; container details use
/// [`hide_value`] and [`hide_args`], with the same idea of a secret:
///
/// - `Authorization: Bearer x`, `Bearer x` and `Basic x` (a credential
///   whatever comes before it);
/// - the value after a secret-like name (see [`secret_name`]) in
///   `NAME=value`, `name: value` and `"name": "value"`;
/// - any word that is secret by itself (see [`secret_value`]): a JWT, a long
///   run of letters and digits, a password hash, a private key's first line.
///   An image digest (`sha256:...`) is shown.
pub fn hide_log_line(line: &str) -> String {
    let line = hide_auth_schemes(line);
    let line = hide_named_values(&line);
    hide_secret_words(&line)
}

fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.')
}

/// Where a value starting at `from` ends: its closing quote, or the first
/// space or separator.
fn value_end(bytes: &[u8], from: usize, quote: Option<u8>) -> usize {
    let found = match quote {
        Some(quote) => bytes[from..].iter().position(|byte| *byte == quote),
        None => bytes[from..].iter().position(|byte| {
            byte.is_ascii_whitespace()
                || matches!(byte, b',' | b';' | b'&' | b')' | b']' | b'}' | b'"' | b'\'')
        }),
    };
    found.map_or(bytes.len(), |at| from + at)
}

fn hide_auth_schemes(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut last = 0;
    let mut from = 0;
    while from < line.len() {
        let found = ["bearer ", "basic "]
            .iter()
            .filter_map(|scheme| {
                lower[from..]
                    .find(scheme)
                    .map(|at| (from + at, scheme.len(), *scheme == "basic "))
            })
            .min_by_key(|(at, ..)| *at);
        let Some((at, length, basic)) = found else {
            break;
        };
        from = at + length;
        // A word of its own, not the end of a longer one.
        if at > 0 && bytes[at - 1].is_ascii_alphanumeric() {
            continue;
        }
        let mut start = at + length;
        while start < bytes.len() && bytes[start] == b' ' {
            start += 1;
        }
        let end = value_end(bytes, start, None);
        let value = &line[start..end];
        // "basic" is also an ordinary word: only a base64-looking value is a
        // credential after it.
        let credential = value.len() >= 8
            && (!basic
                || value.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'=')
                }));
        if credential {
            out.push_str(&line[last..start]);
            out.push_str(HIDDEN);
            last = end;
            from = end;
        }
    }
    out.push_str(&line[last..]);
    out
}

fn hide_named_values(line: &str) -> String {
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let (mut last, mut at) = (0, 0);
    while at < bytes.len() {
        let mark = bytes[at];
        if !(mark == b'=' || mark == b':') || at < last {
            at += 1;
            continue;
        }
        // `scheme://` is an address, not a name and its value.
        if mark == b':' && bytes.get(at + 1) == Some(&b'/') {
            at += 1;
            continue;
        }
        let mut name_end = at;
        while name_end > 0 && bytes[name_end - 1] == b' ' {
            name_end -= 1;
        }
        if name_end > 0 && matches!(bytes[name_end - 1], b'"' | b'\'') {
            name_end -= 1;
        }
        let mut name_start = name_end;
        while name_start > 0 && is_name_byte(bytes[name_start - 1]) {
            name_start -= 1;
        }
        let name = &line[name_start..name_end];
        if name.is_empty() || !secret_name(name) {
            at += 1;
            continue;
        }
        let mut start = at + 1;
        while start < bytes.len() && bytes[start] == b' ' {
            start += 1;
        }
        let quote = bytes
            .get(start)
            .copied()
            .filter(|byte| matches!(byte, b'"' | b'\''));
        if quote.is_some() {
            start += 1;
        }
        let end = value_end(bytes, start, quote);
        if end > start && &line[start..end] != HIDDEN {
            out.push_str(&line[last..start]);
            out.push_str(HIDDEN);
            last = end;
            at = end;
        } else {
            at += 1;
        }
    }
    out.push_str(&line[last..]);
    out
}

fn hide_secret_words(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        if !word.is_empty() {
            let digest = word
                .trim_start_matches(|letter: char| !letter.is_ascii_alphanumeric())
                .starts_with("sha256:");
            if !digest && secret_value(word) {
                out.push_str(HIDDEN);
            } else {
                out.push_str(word);
            }
            word.clear();
        }
    };
    for letter in line.chars() {
        if letter.is_whitespace() {
            flush(&mut word, &mut out);
            out.push(letter);
        } else {
            word.push(letter);
        }
    }
    flush(&mut word, &mut out);
    out
}

/// Short flags whose attached value is a password by long custom
/// (`mysql -pSECRET`, `redis-cli -aSECRET`).
const SECRET_SHORT_FLAGS: [char; 2] = ['p', 'a'];

/// Request headers that carry a credential whatever follows.
const SECRET_HEADERS: [&str; 3] = ["authorization", "proxy-authorization", "cookie"];

/// A `Name: value` header with its value hidden when the name says secret.
fn hide_header(header: &str) -> String {
    let Some((name, _)) = header.split_once(':') else {
        return hide_value("", header).unwrap_or_else(|| HIDDEN.to_owned());
    };
    let lower = name.trim().to_ascii_lowercase();
    if SECRET_HEADERS.contains(&lower.as_str()) || secret_name(name.trim()) {
        return format!("{}: {HIDDEN}", name.trim());
    }
    hide_value("", header).unwrap_or_else(|| HIDDEN.to_owned())
}

/// Command arguments with secrets hidden: `--name=value` and `--name value`
/// follow the name rule; `--header`/`-H` values hide credential headers
/// (`Authorization: Bearer x` shows as `Authorization: hidden`); an attached
/// short password flag (`-pSECRET`, `-aSECRET`) is hidden; secret-looking
/// values are hidden wherever they are. Limits: a short flag with its value
/// apart (`-p SECRET`) is shown, since for most programs that is a port or a
/// prompt; the value rules still hide anything that looks like a key.
pub fn hide_args(args: &[String]) -> Vec<String> {
    let mut shown = Vec::with_capacity(args.len());
    let mut hide_next = false;
    let mut header_next = false;
    for arg in args {
        if hide_next {
            hide_next = false;
            shown.push(HIDDEN.to_owned());
            continue;
        }
        if header_next {
            header_next = false;
            shown.push(hide_header(arg));
            continue;
        }
        let flag = arg.trim_start_matches('-');
        let dashes = &arg[..arg.len() - flag.len()];
        if dashes == "-" && flag.len() > 1 {
            let mut letters = flag.chars();
            if letters
                .next()
                .is_some_and(|letter| SECRET_SHORT_FLAGS.contains(&letter))
            {
                let letter = &flag[..1];
                shown.push(format!("-{letter}{HIDDEN}"));
                continue;
            }
        }
        if arg.starts_with('-') && !flag.is_empty() {
            if let Some((name, value)) = flag.split_once('=') {
                let value = if name.eq_ignore_ascii_case("header") {
                    hide_header(value)
                } else {
                    hide_value(name, value).unwrap_or_else(|| HIDDEN.to_owned())
                };
                shown.push(format!("{dashes}{name}={value}"));
                continue;
            }
            header_next = flag.eq_ignore_ascii_case("header") || arg == "-H";
            hide_next = !header_next && secret_name(flag);
            shown.push(arg.clone());
            continue;
        }
        shown.push(hide_value("", arg).unwrap_or_else(|| HIDDEN.to_owned()));
    }
    shown
}

fn cut_text(value: &mut String) -> bool {
    match value.char_indices().nth(MAX_VALUE) {
        Some((end, _)) => {
            value.truncate(end);
            true
        }
        None => false,
    }
}

fn json_len(details: &ContainerDetails) -> usize {
    serde_json::to_vec(details).map_or(usize::MAX, |json| json.len())
}

/// Cuts `details` to fit one message: values to [`MAX_VALUE`], at most
/// [`MAX_ENV`] variables and [`MAX_LABELS`] labels, then labels and then
/// variables dropped from the end while the JSON is over [`PAGE_BUDGET`].
pub fn fit(details: &mut ContainerDetails) {
    let mut cut = false;
    for value in details.env.iter_mut().filter_map(|env| env.value.as_mut()) {
        cut |= cut_text(value);
    }
    for value in details
        .labels
        .iter_mut()
        .filter_map(|(_, value)| value.as_mut())
    {
        cut |= cut_text(value);
    }
    if let Some(output) = details
        .health
        .as_mut()
        .and_then(|health| health.last_output.as_mut())
    {
        cut |= cut_text(output);
    }
    for arg in details
        .command
        .iter_mut()
        .chain(details.entrypoint.iter_mut())
    {
        cut |= cut_text(arg);
    }
    cut |= details.env.len() > MAX_ENV || details.labels.len() > MAX_LABELS;
    details.env.truncate(MAX_ENV);
    details.labels.truncate(MAX_LABELS);
    while json_len(details) > PAGE_BUDGET {
        cut = true;
        if details.labels.pop().is_none() && details.env.pop().is_none() {
            break;
        }
    }
    details.cut |= cut;
}

#[cfg(test)]
#[path = "inspect_tests.rs"]
mod tests;

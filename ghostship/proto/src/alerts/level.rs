//! A log line's level, guessed the way Dozzle 11.6 does (C6, from the Dozzle study: MIT, its
//! behaviour rebuilt here, its test lines used as ours in `tests/dozzle_levels.rs`).
//!
//! Order, as Dozzle reads a line: a JSON object; text followed by a JSON object (console
//! encoders such as zap's); `key=value` (logfmt); otherwise the text itself, in five tiers of
//! confidence (a level at the start of the line beats one buried in the message), and two
//! different levels in one tier mean "unknown" rather than a guess.

use std::borrow::Cow;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
    Fatal,
    Unknown,
}

impl LogLevel {
    pub const ALL: [LogLevel; 7] = [
        LogLevel::Info,
        LogLevel::Debug,
        LogLevel::Warn,
        LogLevel::Error,
        LogLevel::Fatal,
        LogLevel::Trace,
        LogLevel::Unknown,
    ];

    /// The stored and shown word: "info", "warn", ...
    pub fn word(self) -> &'static str {
        match self {
            LogLevel::Trace => "trace",
            LogLevel::Debug => "debug",
            LogLevel::Info => "info",
            LogLevel::Warn => "warn",
            LogLevel::Error => "error",
            LogLevel::Fatal => "fatal",
            LogLevel::Unknown => "unknown",
        }
    }

    pub fn from_word(word: &str) -> Option<LogLevel> {
        LogLevel::ALL.into_iter().find(|level| level.word() == word)
    }
}

/// Each level's words; the first is its own name.
const WORDS: [(LogLevel, &[&str]); 6] = [
    (LogLevel::Error, &["error", "err", "fail"]),
    (LogLevel::Warn, &["warn", "warning", "wrn"]),
    (
        LogLevel::Info,
        &["info", "inf", "information", "notice", "note"],
    ),
    (LogLevel::Debug, &["debug", "dbg", "dbug"]),
    (
        LogLevel::Trace,
        &[
            "trace",
            "trce",
            "verbose",
            "ver",
            "vbs",
            "tracedebug",
            "heavydebug",
        ],
    ),
    (
        LogLevel::Fatal,
        &["fatal", "sev", "severe", "crit", "critical"],
    ),
];

/// Words that are a level only in capitals: Postgres's "LOG" and "PANIC" (in prose, "log" is
/// just a word).
const UPPER_ONLY: [(&str, LogLevel); 2] = [("LOG", LogLevel::Info), ("PANIC", LogLevel::Fatal)];

/// JSON keys that hold a level, in order (the last two are OpenTelemetry's).
const JSON_KEYS: [&str; 6] = [
    "@l",
    "level",
    "log.level",
    "severity",
    "severityText",
    "severityNumber",
];

fn alias(word: &str) -> Option<LogLevel> {
    let lower = word.to_ascii_lowercase();
    WORDS
        .iter()
        .find(|(_, words)| words.contains(&lower.as_str()))
        .map(|(level, _)| *level)
}

fn single_letter(letter: u8) -> Option<LogLevel> {
    match letter {
        b'E' => Some(LogLevel::Error),
        b'W' => Some(LogLevel::Warn),
        b'I' => Some(LogLevel::Info),
        b'D' => Some(LogLevel::Debug),
        b'T' | b'V' => Some(LogLevel::Trace),
        b'F' => Some(LogLevel::Fatal),
        _ => None,
    }
}

/// A level field's value ("WARNING", "err", "panic") as a level, or `Unknown`.
pub fn normalize(value: &str) -> LogLevel {
    let value = super::text::strip_ansi(value);
    if let Some(level) = alias(&value) {
        return level;
    }
    // A level field is never prose, so "panic" counts in any case here.
    let upper = value.to_ascii_uppercase();
    UPPER_ONLY
        .iter()
        .find(|(word, _)| *word == upper)
        .map_or(LogLevel::Unknown, |(_, level)| *level)
}

struct Matcher {
    re: Regex,
    single: bool,
}

impl Matcher {
    /// `None` only if a built-in pattern were wrong (the fixture test builds every one).
    fn new(pattern: &str, single: bool) -> Option<Matcher> {
        Some(Matcher {
            re: Regex::new(pattern).ok()?,
            single,
        })
    }

    fn level(&self, word: &str) -> Option<LogLevel> {
        if self.single {
            return word.bytes().next().and_then(single_letter);
        }
        if let Some((_, level)) = UPPER_ONLY.iter().find(|(upper, _)| *upper == word) {
            return Some(*level);
        }
        alias(word)
    }
}

struct Patterns {
    tiers: Vec<Vec<Matcher>>,
    mid_line: Vec<Matcher>,
    timestamp: Option<Regex>,
}

fn built(matchers: Vec<Option<Matcher>>) -> Vec<Matcher> {
    matchers.into_iter().flatten().collect()
}

static PATTERNS: LazyLock<Patterns> = LazyLock::new(|| {
    let mut words: Vec<&str> = WORDS
        .iter()
        .flat_map(|(_, words)| words.iter().copied())
        .collect();
    // Longest first, so "warning" wins over "warn".
    words.sort_by_key(|word| std::cmp::Reverse(word.len()));
    let joined = words.join("|");
    let upper_only = "LOG|PANIC";
    let upper = format!("{}|{upper_only}", joined.to_ascii_uppercase());
    Patterns {
        tiers: vec![
            built(vec![
                Matcher::new(&format!(r"(?i)^({joined})(?:[^a-z0-9]|\d+\s|$)"), false),
                Matcher::new(&format!(r"^({upper_only})(?::?\s|$)"), false),
                // Kubernetes klog: "E0806 14:55:55.980915 ..."
                Matcher::new(r"^([EWIDFTV])\d{4} \d{2}:\d{2}:\d{2}\.\d{6}", true),
                // Serilog's "[2026-09-28 09:58:00.046 ERR] ..."
                Matcher::new(&format!(r"(?i)^\[[^\]]*\d\s+({joined})\s*\]"), false),
                // Asterisk's "[2026-10-25 06:44:27] WARNING[1]: ..."
                Matcher::new(&format!(r"(?i)^\[[^\]]*\d\]\s+({joined})\[\d+\](?:\[[^\]]+\])?:"), false),
            ]),
            built(vec![
                Matcher::new(&format!(r"(?i)\[ ?({joined}) ?\]"), false),
                Matcher::new(r"(?:^|[^\w])\[([EWIDFTV])\]", true),
            ]),
            // signale/consola: the first word after "›".
            built(vec![Matcher::new(&format!(r"(?i)\x{{203a}}[^a-z]*({joined})(?:[^a-z0-9]|$)"), false)]),
            built(vec![
                Matcher::new(&format!(r"(?i):({joined})(?:[^a-z0-9]|$)"), false),
                Matcher::new(&format!(r":\s+({upper})(?:\s|$)"), false),
            ]),
            built(vec![Matcher::new(&format!(r#""({upper})""#), false)]),
        ],
        mid_line: built(vec![
            Matcher::new(&format!(r"\s({upper})(?::?\s)"), false),
            Matcher::new(&format!(r"(?i) ({joined})[/|:-]"), false),
        ]),
        timestamp: Regex::new(
            r"^(?:\d{4}[-/]\d{2}[-/]\d{2}(?:[T ](?:\d{2}:\d{2}:\d{2}(?:[.,]\d+)?Z?|\d{2}:\d{2}(?:AM|PM)))?\s+)",
        )
        .ok(),
    }
});

/// The text without a leading date and time ("2026-09-05 10:00:00 ...").
pub(super) fn strip_timestamp(text: &str) -> Cow<'_, str> {
    match &PATTERNS.timestamp {
        Some(timestamp) => timestamp.replace(text, ""),
        None => Cow::Borrowed(text),
    }
}

/// The level of plain text (no JSON, no logfmt).
pub fn from_text(text: &str) -> LogLevel {
    let text = super::text::strip_ansi(text);
    let patterns = &*PATTERNS;
    let text = strip_timestamp(&text);
    for tier in &patterns.tiers {
        let mut found: Option<LogLevel> = None;
        for matcher in tier {
            for captures in matcher.re.captures_iter(&text) {
                let Some(level) = captures
                    .get(1)
                    .and_then(|word| matcher.level(word.as_str()))
                else {
                    continue;
                };
                match found {
                    None => found = Some(level),
                    Some(other) if other != level => return LogLevel::Unknown,
                    Some(_) => {}
                }
            }
        }
        if let Some(level) = found {
            return level;
        }
    }
    // A level word inside the line: the one that comes first wins.
    let mut best: Option<(usize, LogLevel)> = None;
    for matcher in &patterns.mid_line {
        let mut found: Option<(usize, LogLevel)> = None;
        for captures in matcher.re.captures_iter(&text) {
            let Some(word) = captures.get(1) else {
                continue;
            };
            let Some(level) = matcher.level(word.as_str()) else {
                continue;
            };
            found = match found {
                None => Some((word.start(), level)),
                Some((at, other)) if other != level => Some((at, LogLevel::Unknown)),
                same => same,
            };
        }
        if let Some((at, level)) = found
            && best.is_none_or(|(first, _)| at < first)
        {
            best = Some((at, level));
        }
    }
    best.map_or(LogLevel::Unknown, |(_, level)| level)
}

fn json_key<'a>(fields: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    if let Some(value) = fields.get(key) {
        return Some(value);
    }
    // "log.level" also reaches inside {"log": {"level": ...}}.
    let (outer, inner) = key.split_once('.')?;
    fields.get(outer)?.as_object()?.get(inner)
}

fn otel_number(number: f64) -> Option<LogLevel> {
    if number.fract() != 0.0 {
        return None;
    }
    match number as i64 {
        1..=4 => Some(LogLevel::Trace),
        5..=8 => Some(LogLevel::Debug),
        9..=12 => Some(LogLevel::Info),
        13..=16 => Some(LogLevel::Warn),
        17..=20 => Some(LogLevel::Error),
        21..=24 => Some(LogLevel::Fatal),
        _ => None,
    }
}

/// pino/bunyan's numbers (10 trace ... 60 fatal) and syslog-like hundreds.
fn numeric_level(number: f64) -> Option<LogLevel> {
    let level = match number as i64 {
        10 => LogLevel::Trace,
        20 | 100 => LogLevel::Debug,
        30 | 200 | 250 => LogLevel::Info,
        40 | 300 => LogLevel::Warn,
        50 | 400 => LogLevel::Error,
        60 | 500 | 550 | 600 => LogLevel::Fatal,
        _ => return None,
    };
    (number.fract() == 0.0).then_some(level)
}

/// The level of a JSON object's fields.
pub fn from_fields(fields: &Map<String, Value>) -> LogLevel {
    for key in JSON_KEYS {
        let Some(value) = json_key(fields, key) else {
            continue;
        };
        match key {
            "severityText" => {
                if let Some(text) = value.as_str() {
                    let level = normalize(text);
                    if level != LogLevel::Unknown {
                        return level;
                    }
                    // "INFO2", "WARN4": a level and a sub-level.
                    let text = text.trim_end_matches(['1', '2', '3', '4']);
                    if text.len() + 1 == value.as_str().map_or(0, str::len) {
                        let level = normalize(text);
                        if level != LogLevel::Unknown {
                            return level;
                        }
                    }
                }
            }
            "severityNumber" => {
                let number = match value {
                    Value::Number(number) => number.as_f64(),
                    Value::String(text) => text.trim().parse::<i64>().ok().map(|n| n as f64),
                    _ => None,
                };
                if let Some(level) = number.and_then(otel_number) {
                    return level;
                }
            }
            _ => match value {
                Value::String(text) => return normalize(text),
                Value::Number(number) if key == "level" => {
                    if let Some(level) = number.as_f64().and_then(numeric_level) {
                        return level;
                    }
                }
                _ => {}
            },
        }
    }
    LogLevel::Unknown
}

/// The level of one log line (one message, without the engine's timestamp).
pub fn guess(line: &str) -> LogLevel {
    read(line).0
}

/// The level of one line, and whether it is plain text (only plain lines are grouped into
/// multi-line entries; JSON and logfmt lines stand alone).
pub fn read(line: &str) -> (LogLevel, bool) {
    let line = line.strip_suffix('\n').unwrap_or(line);
    if line.is_empty() {
        return (LogLevel::Unknown, true);
    }
    if let Ok(value) = serde_json::from_str::<Value>(line) {
        return match value {
            Value::Object(fields) => (from_fields(&fields), false),
            Value::Null => (LogLevel::Unknown, true),
            _ => (from_text(line), true),
        };
    }
    if let Some(fields) = super::parse::prefixed_json(line) {
        return (from_fields(&fields), false);
    }
    if let Some(pairs) = super::parse::logfmt(line) {
        let fields: Map<String, Value> = pairs
            .into_iter()
            .map(|(key, value)| (key, Value::String(value)))
            .collect();
        return (from_fields(&fields), false);
    }
    (from_text(line), true)
}

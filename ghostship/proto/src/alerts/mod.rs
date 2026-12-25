//! Alert rules on container logs, usage and events (C6, from the Dozzle study), shared:
//! Ghostship applies them on the machine (logs and five-second usage samples never leave it)
//! and sends only matches; Bottleship keeps the rules, counts and sends the alerts.
//!
//! People fill in forms, not an expression language; every rule reads back as a sentence.

pub mod group;
pub mod level;
pub mod parse;
pub mod readable;
pub mod text;
pub mod watch;

use std::collections::{HashMap, VecDeque};

use serde::{Deserialize, Serialize};

pub use level::LogLevel;
pub use text::{Matcher, Pick, Subject, TextMatch};

/// The most rules of all kinds together.
pub const MAX_RULES: usize = 50;
/// The most lines one match carries (a stack trace is one entry, but its lines are cut here).
pub const MAX_MATCH_LINES: usize = 20;
/// The most characters of one line in a match.
pub const MAX_LINE: usize = 300;
/// The most matches in one message (more wait for the next).
pub const MAX_MATCHES_PER_MESSAGE: usize = 20;
/// A rule's name.
pub const MAX_NAME: usize = 80;

/// Waits between two alerts of one rule for one container (Dozzle's steps, seconds).
pub const COOLDOWN_STOPS: [u32; 8] = [0, 10, 30, 60, 300, 900, 1800, 3600];
/// Log rules may also wait 2, 3 or 6 hours.
pub const LOG_COOLDOWN_STOPS: [u32; 11] = [0, 10, 30, 60, 300, 900, 1800, 3600, 7200, 10800, 21600];
/// How long usage must stay over a limit (seconds of samples).
pub const WINDOW_STOPS: [u32; 8] = [15, 30, 45, 60, 120, 180, 240, 300];
pub const DEFAULT_WINDOW: u32 = 15;
pub const DEFAULT_METRIC_COOLDOWN: u32 = 300;
/// Seconds between two usage samples on the machine (Dozzle samples every second; every
/// five is enough for windows of 15 s and up, and lighter on the engine).
pub const SAMPLE_SECONDS: u32 = 5;
/// Share of a full window's samples that must be over the limit (Dozzle's 80 %).
pub const WINDOW_SHARE: f64 = 0.8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stream {
    Out,
    Err,
}

/// Lines in a container's log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogRule {
    pub id: u32,
    pub name: String,
    pub pick: Pick,
    /// Only lines at these levels (empty: any level).
    #[serde(default)]
    pub levels: Vec<LogLevel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<TextMatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream: Option<Stream>,
    #[serde(default)]
    pub cooldown_s: u32,
}

/// Processor or memory use over a limit for most of a window (Dozzle's metric alerts).
/// Limits are whole percents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetricRule {
    pub id: u32,
    pub name: String,
    pub pick: Pick,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_over: Option<u32>,
    /// Percent of the container's memory limit (or the machine's memory, without one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_over: Option<u32>,
    #[serde(default = "default_window")]
    pub window_s: u32,
    #[serde(default = "default_metric_cooldown")]
    pub cooldown_s: u32,
}

fn default_window() -> u32 {
    DEFAULT_WINDOW
}

fn default_metric_cooldown() -> u32 {
    DEFAULT_METRIC_COOLDOWN
}

/// What happened to a container.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventName {
    Die,
    Oom,
    Restart,
    Stop,
    Start,
    Unhealthy,
    Healthy,
    Update,
    UpdateAvailable,
}

impl EventName {
    pub const ALL: [EventName; 9] = [
        EventName::Die,
        EventName::Oom,
        EventName::Restart,
        EventName::Stop,
        EventName::Start,
        EventName::Unhealthy,
        EventName::Healthy,
        EventName::Update,
        EventName::UpdateAvailable,
    ];

    /// From the engine's event action ("die", "oom", "health_status: unhealthy", ...).
    pub fn from_engine(action: &str) -> Option<EventName> {
        let action = action.trim();
        Some(match action {
            "die" => EventName::Die,
            "oom" => EventName::Oom,
            "restart" => EventName::Restart,
            "stop" => EventName::Stop,
            "start" => EventName::Start,
            "health_status: unhealthy" | "health_status:unhealthy" => EventName::Unhealthy,
            "health_status: healthy" | "health_status:healthy" => EventName::Healthy,
            "update" => EventName::Update,
            "update_available" => EventName::UpdateAvailable,
            _ => return None,
        })
    }
}

/// Things that happen to containers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventRule {
    pub id: u32,
    pub name: String,
    pub pick: Pick,
    pub events: Vec<EventName>,
    #[serde(default)]
    pub cooldown_s: u32,
}

fn check_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("Give the alert a name.".into());
    }
    if name.chars().count() > MAX_NAME {
        return Err(format!("The name is longer than {MAX_NAME} characters."));
    }
    Ok(())
}

/// Processor may pass 100 (one core each); 6400 is 64 busy cores.
fn check_percent(value: Option<u32>, most: u32) -> Result<(), String> {
    match value {
        Some(v) if v > most => Err(format!("A limit is a percent from 0 to {most}.")),
        _ => Ok(()),
    }
}

impl LogRule {
    pub fn check(&self) -> Result<(), String> {
        check_name(&self.name)?;
        self.pick.check()?;
        if self.levels.is_empty() && self.text.is_none() && self.stream.is_none() {
            return Err("Choose which lines: a level, some text, or the error stream.".into());
        }
        if let Some(text) = &self.text {
            text.compile()?;
        }
        if !LOG_COOLDOWN_STOPS.contains(&self.cooldown_s) {
            return Err("Choose one of the offered waits.".into());
        }
        Ok(())
    }

    /// Whether one line (colour codes already removed) is one this rule looks for.
    pub fn line_matches(
        &self,
        matcher: Option<&Matcher>,
        line: &str,
        level: LogLevel,
        stream: Stream,
    ) -> bool {
        (self.levels.is_empty() || self.levels.contains(&level))
            && self.stream.is_none_or(|wanted| wanted == stream)
            && matcher.is_none_or(|m| m.is_match(line))
    }
}

impl MetricRule {
    pub fn check(&self) -> Result<(), String> {
        check_name(&self.name)?;
        self.pick.check()?;
        if self.cpu_over.is_none() && self.memory_over.is_none() {
            return Err("Choose a limit: processor or memory.".into());
        }
        check_percent(self.cpu_over, 6400)?;
        check_percent(self.memory_over, 100)?;
        if !WINDOW_STOPS.contains(&self.window_s) || !COOLDOWN_STOPS.contains(&self.cooldown_s) {
            return Err("Choose one of the offered times.".into());
        }
        Ok(())
    }

    /// Whether one sample is over either limit. Processor is a percent of one core, as engines
    /// report it (a busy two-core container reads 200, so a limit may pass 100).
    pub fn over(&self, cpu: f64, memory: f64) -> bool {
        self.cpu_over.is_some_and(|limit| cpu > f64::from(limit))
            || self
                .memory_over
                .is_some_and(|limit| memory > f64::from(limit))
    }
}

impl EventRule {
    pub fn check(&self) -> Result<(), String> {
        check_name(&self.name)?;
        self.pick.check()?;
        if self.events.is_empty() {
            return Err("Choose at least one thing that happens.".into());
        }
        if !COOLDOWN_STOPS.contains(&self.cooldown_s) {
            return Err("Choose one of the offered waits.".into());
        }
        Ok(())
    }
}

/// When each rule last alerted for each container.
#[derive(Debug, Default)]
pub struct Cooldowns(HashMap<(u32, String), i64>);

impl Cooldowns {
    /// May rule `rule` alert for `container` now? Records the alert when it may.
    pub fn allow(&mut self, rule: u32, container: &str, now_s: i64, cooldown_s: u32) -> bool {
        let key = (rule, container.to_owned());
        if let Some(last) = self.0.get(&key)
            && now_s - last < i64::from(cooldown_s)
        {
            return false;
        }
        self.0.insert(key, now_s);
        true
    }

    /// Forget a rule (removed or changed).
    pub fn forget(&mut self, rule: u32) {
        self.0.retain(|(id, _), _| *id != rule);
    }
}

/// The last samples of one container for one usage rule.
#[derive(Debug, Clone)]
pub struct Window {
    samples: VecDeque<bool>,
    size: usize,
}

impl Window {
    /// `size` samples (one a second, so a 15 s window holds 15).
    pub fn new(size: usize) -> Window {
        let size = size.max(1);
        Window {
            samples: VecDeque::with_capacity(size),
            size,
        }
    }

    /// Adds a sample; true when the window is full and at least 80 % of it was over.
    pub fn push(&mut self, over: bool) -> bool {
        if self.samples.len() == self.size {
            self.samples.pop_front();
        }
        self.samples.push_back(over);
        if self.size == 1 {
            return over;
        }
        if self.samples.len() < self.size {
            return false;
        }
        let count = self.samples.iter().filter(|over| **over).count();
        count as f64 / self.size as f64 >= WINDOW_SHARE
    }
}

/// An exit code with its signal: "137 (SIGKILL)". A stop that took too long ends in SIGKILL,
/// which isn't running out of memory (that comes as its own event).
pub fn exit_words(code: i64) -> String {
    let signal = match code {
        129 => "SIGHUP",
        130 => "SIGINT",
        131 => "SIGQUIT",
        134 => "SIGABRT",
        137 => "SIGKILL",
        139 => "SIGSEGV",
        143 => "SIGTERM",
        _ => return code.to_string(),
    };
    format!("{code} ({signal})")
}

/// In a Ghostship's Hello: it applies [`WatchRules`] and sends [`LogMatch`]es and
/// [`EventMatch`]es. Bottleship sends rules only to a Ghostship that lists it.
pub const FEATURE_ALERT_RULES: &str = "alert-rules";

/// Bottleship → Ghostship: the rules to apply (replaces the ones before; empty lists stop
/// watching).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchRules {
    /// When Bottleship sent it (every message to Ghostship carries this).
    pub at: i64,
    #[serde(default)]
    pub logs: Vec<LogRule>,
    #[serde(default)]
    pub events: Vec<EventRule>,
    #[serde(default)]
    pub metrics: Vec<MetricRule>,
}

/// Ghostship → Bottleship: a usage rule matched (over for 80 % of its window).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetricMatch {
    pub rule: u32,
    pub container: String,
    pub at_s: i64,
    /// The last sample: percent of one core, and percent of its memory limit.
    pub cpu: f64,
    pub memory: f64,
}

/// Ghostship → Bottleship: a log rule matched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogMatch {
    pub rule: u32,
    pub container: String,
    pub at_ns: i64,
    pub level: LogLevel,
    /// The entry's lines (a stack trace's too), each cut to [`MAX_LINE`], at most
    /// [`MAX_MATCH_LINES`]. Not yet redacted: Bottleship redacts before storing or sending.
    pub lines: Vec<String>,
}

/// Ghostship → Bottleship: an event rule matched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventMatch {
    pub rule: u32,
    pub container: String,
    pub at_s: i64,
    pub event: EventName,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i64>,
}

/// Cuts a match's lines to the limits.
pub fn cut_lines<'a>(lines: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    lines
        .into_iter()
        .take(MAX_MATCH_LINES)
        .map(|line| match line.char_indices().nth(MAX_LINE) {
            Some((end, _)) => format!("{}…", &line[..end]),
            None => line.to_owned(),
        })
        .collect()
}

#[cfg(test)]
mod tests;

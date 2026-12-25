//! The Container alerts page's forms, read into rules, and each rule said back as a sentence
//! (C6). Pure: the page gives the answers as two lookups.

use ghostship_proto::alerts::{
    COOLDOWN_STOPS, DEFAULT_METRIC_COOLDOWN, DEFAULT_WINDOW, EventName, EventRule,
    LOG_COOLDOWN_STOPS, LogLevel, LogRule, MetricRule, Pick, Stream, TextMatch, WINDOW_STOPS,
};

use super::alert_rules::Rule;

/// How containers are chosen, as the form offers it.
pub const PICK_BY: [(&str, &str); 6] = [
    ("name", "Name contains"),
    ("image", "Image starts with"),
    ("label", "Has the label (name=value)"),
    ("stack", "Part of the stack"),
    ("machine", "On the host"),
    ("all", "Every container"),
];

/// The levels, in the order offered.
pub const LEVELS: [LogLevel; 7] = [
    LogLevel::Fatal,
    LogLevel::Error,
    LogLevel::Warn,
    LogLevel::Info,
    LogLevel::Debug,
    LogLevel::Trace,
    LogLevel::Unknown,
];

pub fn level_words(level: LogLevel) -> &'static str {
    match level {
        LogLevel::Fatal => "fatal",
        LogLevel::Error => "error",
        LogLevel::Warn => "warning",
        LogLevel::Info => "info",
        LogLevel::Debug => "debug",
        LogLevel::Trace => "trace",
        LogLevel::Unknown => "no level",
    }
}

pub fn event_words(event: EventName) -> &'static str {
    match event {
        EventName::Die => "stops or crashes",
        EventName::Oom => "runs out of memory",
        EventName::Restart => "restarts",
        EventName::Stop => "is stopped",
        EventName::Start => "starts",
        EventName::Unhealthy => "turns unhealthy",
        EventName::Healthy => "is healthy again",
        EventName::Update => "is updated",
        EventName::UpdateAvailable => "has an update",
    }
}

pub fn event_key(event: EventName) -> &'static str {
    match event {
        EventName::Die => "die",
        EventName::Oom => "oom",
        EventName::Restart => "restart",
        EventName::Stop => "stop",
        EventName::Start => "start",
        EventName::Unhealthy => "unhealthy",
        EventName::Healthy => "healthy",
        EventName::Update => "update",
        EventName::UpdateAvailable => "update_available",
    }
}

/// "Off", "10 seconds", "1 minute", "6 hours".
pub fn seconds_words(seconds: u32) -> String {
    match seconds {
        0 => "no wait".to_owned(),
        s if s % 3600 == 0 => plural(s / 3600, "hour"),
        s if s % 60 == 0 => plural(s / 60, "minute"),
        s => plural(s, "second"),
    }
}

fn plural(n: u32, word: &str) -> String {
    if n == 1 {
        format!("1 {word}")
    } else {
        format!("{n} {word}s")
    }
}

/// The containers, in words: "containers whose name contains “db”".
pub fn pick_words(pick: &Pick, machine_name: impl Fn(&str) -> String) -> String {
    if pick.all {
        return "any container".to_owned();
    }
    let mut parts = Vec::new();
    if let Some(name) = &pick.name_contains {
        parts.push(format!("whose name contains “{name}”"));
    }
    if let Some(image) = &pick.image_starts {
        parts.push(format!("whose image starts with “{image}”"));
    }
    if let Some((key, value)) = &pick.label {
        parts.push(format!("with the label {key}={value}"));
    }
    if let Some(stack) = &pick.stack {
        parts.push(format!("in the stack “{stack}”"));
    }
    if let Some(machine) = &pick.machine {
        parts.push(format!("on {}", machine_name(machine)));
    }
    format!("containers {}", parts.join(" and "))
}

/// The rule as one sentence, as the page lists it.
pub fn describe(rule: &Rule, machine_name: impl Fn(&str) -> String) -> String {
    let who = pick_words(rule.pick(), machine_name);
    let wait = rule.cooldown_s();
    let then = if wait == 0 {
        String::new()
    } else {
        format!(", then wait {}", seconds_words(wait))
    };
    match rule {
        Rule::Log(rule) => {
            let mut what = Vec::new();
            if !rule.levels.is_empty() {
                let levels: Vec<&str> = rule.levels.iter().map(|l| level_words(*l)).collect();
                what.push(format!("at level {}", levels.join(" or ")));
            }
            if let Some(text) = &rule.text {
                let how = if text.regex {
                    "matching the pattern"
                } else {
                    "containing"
                };
                what.push(format!("{how} “{}”", text.text));
            }
            if let Some(stream) = rule.stream {
                what.push(match stream {
                    Stream::Err => "on the error stream".to_owned(),
                    Stream::Out => "on the normal stream".to_owned(),
                });
            }
            format!("Alert on log lines {}, in {who}{then}.", what.join(", "))
        }
        Rule::Metric(rule) => {
            let mut over = Vec::new();
            if let Some(cpu) = rule.cpu_over {
                over.push(format!("processor is over {cpu}%"));
            }
            if let Some(memory) = rule.memory_over {
                over.push(format!("memory is over {memory}%"));
            }
            format!(
                "Alert when {} for most of {}, in {who}{then}.",
                over.join(" or "),
                seconds_words(rule.window_s)
            )
        }
        Rule::Event(rule) => {
            let events: Vec<&str> = rule.events.iter().map(|e| event_words(*e)).collect();
            format!(
                "Alert when a container {}, in {who}{then}.",
                events.join(" or ")
            )
        }
    }
}

fn wait(typed: &str, stops: &[u32], default: u32) -> Result<u32, String> {
    if typed.is_empty() {
        return Ok(default);
    }
    typed
        .parse()
        .ok()
        .filter(|s| stops.contains(s))
        .ok_or_else(|| "Choose one of the offered times.".to_owned())
}

fn percent(typed: &str) -> Result<Option<u32>, String> {
    let typed = typed.trim().trim_end_matches('%').trim();
    if typed.is_empty() {
        return Ok(None);
    }
    typed
        .parse()
        .map(Some)
        .map_err(|_| "A limit is a whole percent, like 80.".to_owned())
}

/// The containers chosen on the form.
pub fn read_pick(by: &str, value: &str) -> Result<Pick, String> {
    let value = value.trim().to_owned();
    let mut pick = Pick::default();
    match by {
        "all" => pick.all = true,
        "name" => pick.name_contains = Some(value),
        "image" => pick.image_starts = Some(value),
        "stack" => pick.stack = Some(value),
        "machine" => pick.machine = Some(value),
        "label" => {
            let (key, label_value) = value.split_once('=').unwrap_or((value.as_str(), ""));
            pick.label = Some((key.trim().to_owned(), label_value.trim().to_owned()));
        }
        _ => return Err("Choose which containers to watch.".to_owned()),
    }
    pick.check()?;
    Ok(pick)
}

/// A rule from the form, or why not (in words for the page). `one` reads a field, `all` a
/// field's ticked boxes.
pub fn read<'a>(
    one: impl Fn(&str) -> &'a str,
    all: impl Fn(&str) -> Vec<String>,
) -> Result<Rule, String> {
    let name = one("name").trim().to_owned();
    let pick = read_pick(one("pick_by"), one("pick_value"))?;
    let rule = match one("kind") {
        "log" => {
            let levels = all("level")
                .iter()
                .filter_map(|word| LogLevel::from_word(word))
                .collect();
            let typed = one("text");
            let text = (!typed.is_empty()).then(|| TextMatch {
                text: typed.to_owned(),
                regex: one("regex") == "1",
            });
            let stream = match one("stream") {
                "err" => Some(Stream::Err),
                "out" => Some(Stream::Out),
                _ => None,
            };
            let cooldown_s = wait(one("cooldown"), &LOG_COOLDOWN_STOPS, 60)?;
            Rule::Log(LogRule {
                id: 0,
                name,
                pick,
                levels,
                text,
                stream,
                cooldown_s,
            })
        }
        "metric" => Rule::Metric(MetricRule {
            id: 0,
            name,
            pick,
            cpu_over: percent(one("cpu"))?,
            memory_over: percent(one("memory"))?,
            window_s: wait(one("window"), &WINDOW_STOPS, DEFAULT_WINDOW)?,
            cooldown_s: wait(one("cooldown"), &COOLDOWN_STOPS, DEFAULT_METRIC_COOLDOWN)?,
        }),
        "event" => {
            let ticked = all("event");
            let events = EventName::ALL
                .into_iter()
                .filter(|e| ticked.iter().any(|t| t == event_key(*e)))
                .collect();
            Rule::Event(EventRule {
                id: 0,
                name,
                pick,
                events,
                cooldown_s: wait(one("cooldown"), &COOLDOWN_STOPS, 0)?,
            })
        }
        _ => return Err("Choose what the rule watches.".to_owned()),
    };
    rule.check()?;
    Ok(rule)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn form(pairs: &[(&'static str, &'static str)]) -> Result<Rule, String> {
        let mut map: HashMap<&str, Vec<&'static str>> = HashMap::new();
        for (k, v) in pairs {
            map.entry(k).or_default().push(v);
        }
        read(
            |name| map.get(name).and_then(|v| v.first().copied()).unwrap_or(""),
            |name| {
                map.get(name)
                    .map(|v| v.iter().map(|s| (*s).to_owned()).collect())
                    .unwrap_or_default()
            },
        )
    }

    #[test]
    fn a_log_rule_from_the_form_reads_back_as_a_sentence() {
        let rule = form(&[
            ("kind", "log"),
            ("name", "DB errors"),
            ("pick_by", "image"),
            ("pick_value", "postgres"),
            ("level", "error"),
            ("level", "fatal"),
            ("text", "deadlock"),
            ("cooldown", "300"),
        ])
        .unwrap();
        assert_eq!(
            describe(&rule, str::to_owned),
            "Alert on log lines at level error or fatal, containing “deadlock”, in containers whose image starts with “postgres”, then wait 5 minutes."
        );
    }

    #[test]
    fn usage_and_event_rules() {
        let usage = form(&[
            ("kind", "metric"),
            ("name", "Busy"),
            ("pick_by", "all"),
            ("cpu", "80%"),
            ("window", "60"),
        ])
        .unwrap();
        assert_eq!(
            describe(&usage, str::to_owned),
            "Alert when processor is over 80% for most of 1 minute, in any container, then wait 5 minutes."
        );
        let event = form(&[
            ("kind", "event"),
            ("name", "Crashes"),
            ("pick_by", "label"),
            ("pick_value", "env=prod"),
            ("event", "die"),
            ("event", "oom"),
        ])
        .unwrap();
        assert_eq!(
            describe(&event, str::to_owned),
            "Alert when a container stops or crashes or runs out of memory, in containers with the label env=prod."
        );
    }

    #[test]
    fn wrong_answers_say_why() {
        assert!(
            form(&[
                ("kind", "log"),
                ("name", "x"),
                ("pick_by", "name"),
                ("pick_value", "a")
            ])
            .is_err()
        );
        assert_eq!(
            form(&[
                ("kind", "metric"),
                ("name", "x"),
                ("pick_by", "all"),
                ("cpu", "lots")
            ]),
            Err("A limit is a whole percent, like 80.".to_owned())
        );
        assert!(
            form(&[
                ("kind", "event"),
                ("name", "x"),
                ("pick_by", "all"),
                ("event", "die"),
                ("cooldown", "7")
            ])
            .is_err()
        );
        assert!(
            form(&[
                ("kind", "log"),
                ("name", "x"),
                ("pick_by", "name"),
                ("pick_value", "a"),
                ("text", "("),
                ("regex", "1")
            ])
            .is_err()
        );
    }
}

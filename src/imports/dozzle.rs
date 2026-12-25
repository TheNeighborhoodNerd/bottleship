//! Dozzle's alerts (`notifications.yml`) as container alert rules. Dozzle
//! writes conditions in a small expression language; Bottleship has choices.
//! The shapes Dozzle's own forms and examples make are understood; anything
//! else is left out and said so, never guessed at.
//!
//! Only the alerts are looked at: where Dozzle sent them (addresses with
//! keys in them) is never read into anything that is shown or kept.

use ghostship_proto::alerts::{
    COOLDOWN_STOPS, DEFAULT_METRIC_COOLDOWN, DEFAULT_WINDOW, EventName, EventRule,
    LOG_COOLDOWN_STOPS, LogLevel, LogRule, MAX_RULES, MetricRule, Pick, Stream, TextMatch,
    WINDOW_STOPS,
};
use yaml_rust2::Yaml;

use super::words;
use crate::machines::alert_rules::Rule;

/// The biggest file read.
pub const MAX_BYTES: usize = 256 * 1024;

/// One alert of the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alert {
    pub name: String,
    pub paused: bool,
    /// The rule it becomes, or why there is none, in words for the page.
    pub becomes: Result<Rule, String>,
}

/// Every alert of the file, at most as many as Bottleship keeps. `Err` says
/// why the file can't be read, in words for the page.
pub fn read(text: &str) -> Result<Vec<Alert>, &'static str> {
    let file = super::yaml(text).map_err(|_| words::ALERTS_NOT_READ)?;
    let Some(list) = file["subscriptions"].as_vec() else {
        // A file with no alerts yet says `subscriptions: []` or leaves it out.
        return Err(if file["dispatchers"].is_badvalue() {
            words::ALERTS_NOT_READ
        } else {
            words::ALERTS_NONE
        });
    };
    if list.is_empty() {
        return Err(words::ALERTS_NONE);
    }
    Ok(list.iter().take(MAX_RULES).map(alert).collect())
}

fn alert(entry: &Yaml) -> Alert {
    let name: String = entry["name"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(ghostship_proto::alerts::MAX_NAME)
        .collect();
    let becomes = rule(entry, &name).and_then(|rule| rule.check().map(|()| rule));
    Alert {
        name,
        paused: entry["enabled"].as_bool() == Some(false),
        becomes,
    }
}

fn rule(entry: &Yaml, name: &str) -> Result<Rule, String> {
    let said = |key: &str| {
        entry[key]
            .as_str()
            .map(str::trim)
            .filter(|text| !text.is_empty())
    };
    let seconds = |key: &str| {
        entry[key]
            .as_i64()
            .and_then(|seconds| u32::try_from(seconds).ok())
            .filter(|seconds| *seconds > 0)
    };
    let pick = said("containerExpression")
        .and_then(pick)
        .ok_or(words::WHICH_CONTAINERS)?;
    let name = name.to_owned();
    if let Some(wanted) = said("metricExpression") {
        let (cpu_over, memory_over) = limits(wanted).ok_or(words::WHICH_USAGE)?;
        return Ok(Rule::Metric(MetricRule {
            id: 0,
            name,
            pick,
            cpu_over,
            memory_over,
            window_s: stop(
                &WINDOW_STOPS,
                seconds("sampleWindow").unwrap_or(DEFAULT_WINDOW),
            ),
            cooldown_s: stop(
                &COOLDOWN_STOPS,
                seconds("cooldown").unwrap_or(DEFAULT_METRIC_COOLDOWN),
            ),
        }));
    }
    if let Some(wanted) = said("eventExpression") {
        return Ok(Rule::Event(EventRule {
            id: 0,
            name,
            pick,
            events: events(wanted).ok_or(words::WHICH_EVENTS)?,
            cooldown_s: stop(&COOLDOWN_STOPS, seconds("cooldown").unwrap_or(0)),
        }));
    }
    let lines = said("logExpression")
        .and_then(lines)
        .ok_or(words::WHICH_LINES)?;
    Ok(Rule::Log(LogRule {
        id: 0,
        name,
        pick,
        levels: lines.levels,
        text: lines.text,
        stream: lines.stream,
        cooldown_s: stop(&LOG_COOLDOWN_STOPS, seconds("cooldown").unwrap_or(0)),
    }))
}

/// The first offered time that is at least as long (else the longest).
fn stop(stops: &[u32], wanted: u32) -> u32 {
    stops
        .iter()
        .copied()
        .find(|stop| *stop >= wanted)
        .or(stops.last().copied())
        .unwrap_or(wanted)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Is {
    Equal,
    Over,
    Contains,
    Starts,
    Matches,
    In,
}

/// `field is value`, such as `message contains "error"`.
#[derive(Debug, PartialEq, Eq)]
struct Clause<'a> {
    field: &'a str,
    is: Is,
    values: Vec<String>,
}

/// Splits at `by` (`&&` or `||`), outside quotes and brackets.
fn split<'a>(text: &'a str, by: &str) -> Vec<&'a str> {
    let mut parts = Vec::new();
    let (mut from, mut depth, mut quote, mut skip) = (0usize, 0i32, None::<char>, 0usize);
    let mut escaped = false;
    for (at, c) in text.char_indices() {
        if at < skip {
            continue;
        }
        if let Some(open) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' && open != '`' {
                escaped = true;
            } else if c == open {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' | '`' => quote = Some(c),
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ if depth == 0 && text[at..].starts_with(by) => {
                parts.push(&text[from..at]);
                from = at + by.len();
                skip = from;
            }
            _ => {}
        }
    }
    parts.push(&text[from..]);
    parts
}

/// Without brackets around the whole of it.
fn bare(text: &str) -> &str {
    let mut text = text.trim();
    while let Some(inside) = text
        .strip_prefix('(')
        .and_then(|rest| rest.strip_suffix(')'))
    {
        // `(a) && (b)` begins and ends with one, but isn't inside one.
        let mut depth = 0i32;
        if inside.chars().any(|c| {
            depth += i32::from(c == '(') - i32::from(c == ')');
            depth < 0
        }) {
            break;
        }
        text = inside.trim();
    }
    text
}

/// One quoted text, and what comes after it.
fn quoted(text: &str) -> Option<(String, &str)> {
    let open = text
        .chars()
        .next()
        .filter(|c| matches!(c, '"' | '\'' | '`'))?;
    let mut out = String::new();
    let mut escaped = false;
    for (at, c) in text.char_indices().skip(1) {
        if escaped {
            match c {
                '\\' | '"' | '\'' => out.push(c),
                // Other escapes (a new line, a Unicode number) are left out.
                _ => return None,
            }
            escaped = false;
        } else if c == '\\' && open != '`' {
            escaped = true;
        } else if c == open {
            return Some((out, &text[at + c.len_utf8()..]));
        } else {
            out.push(c);
        }
    }
    None
}

fn clause(text: &str) -> Option<Clause<'_>> {
    let text = bare(text);
    // The field: letters, then `["label"]` for a label or an attribute.
    let mut end = text
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.'))
        .filter(|end| *end > 0)?;
    if text[end..].starts_with('[') {
        let (_, rest) = quoted(&text[end + 1..])?;
        end = text.len() - rest.strip_prefix(']')?.len();
    }
    let (field, rest) = text.split_at(end);
    let rest = rest.trim_start();
    let (is, rest) = [
        ("==", Is::Equal),
        (">=", Is::Over),
        (">", Is::Over),
        ("contains", Is::Contains),
        ("startsWith", Is::Starts),
        ("matches", Is::Matches),
        ("in", Is::In),
    ]
    .into_iter()
    .find_map(|(word, is)| Some((is, rest.strip_prefix(word)?.trim_start())))?;
    let values = if is == Is::In {
        let list = rest.trim_end().strip_prefix('[')?.strip_suffix(']')?;
        split(list, ",")
            .into_iter()
            .map(|one| {
                quoted(one.trim())
                    .filter(|(_, rest)| rest.is_empty())
                    .map(|(value, _)| value)
            })
            .collect::<Option<Vec<_>>>()?
    } else if is == Is::Over {
        vec![rest.trim().to_owned()]
    } else {
        let (value, after) = quoted(rest)?;
        if !after.trim().is_empty() {
            return None;
        }
        vec![value]
    };
    Some(Clause { field, is, values })
}

/// Puts `value` in an empty place; a second value for it is refused.
fn once<T>(place: &mut Option<T>, value: T) -> Option<()> {
    place.is_none().then(|| *place = Some(value))
}

/// Which containers. `name == "x"` becomes "the name contains x", which
/// watches at least as many; the page shows what it became.
fn pick(text: &str) -> Option<Pick> {
    let mut pick = Pick::default();
    if bare(text) == "true" {
        pick.all = true;
        return Some(pick);
    }
    for part in split(bare(text), "&&") {
        let Clause { field, is, values } = clause(part)?;
        let value = values.into_iter().next()?;
        match (field, is) {
            ("name", Is::Contains | Is::Equal) => once(&mut pick.name_contains, value)?,
            ("image", Is::Starts | Is::Equal) => once(&mut pick.image_starts, value)?,
            (label, Is::Equal) if label.starts_with("labels[") => {
                let (key, _) = quoted(label.strip_prefix("labels[")?)?;
                once(&mut pick.label, (key, value))?;
            }
            _ => return None,
        }
    }
    Some(pick)
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Lines {
    levels: Vec<LogLevel>,
    text: Option<TextMatch>,
    stream: Option<Stream>,
}

fn lines(text: &str) -> Option<Lines> {
    let mut lines = Lines::default();
    for part in split(bare(text), "&&") {
        let either = split(bare(part), "||");
        let several = either.len() > 1;
        // Only levels may be joined with "or", and only in one place.
        let fresh = lines.levels.is_empty();
        for one in either {
            let Clause { field, is, values } = clause(one)?;
            match (field, is) {
                ("level", Is::Equal | Is::In) if fresh => {
                    for value in &values {
                        lines.levels.push(LogLevel::from_word(value)?);
                    }
                }
                ("message", Is::Contains | Is::Matches) if !several => once(
                    &mut lines.text,
                    TextMatch {
                        text: values.into_iter().next()?,
                        regex: is == Is::Matches,
                    },
                )?,
                ("stream", Is::Equal) if !several => {
                    let stream = match values.first()?.as_str() {
                        "stdout" => Stream::Out,
                        "stderr" => Stream::Err,
                        _ => return None,
                    };
                    once(&mut lines.stream, stream)?;
                }
                _ => return None,
            }
        }
    }
    Some(lines)
}

/// Processor and memory limits in whole percents: either one is enough, as
/// Bottleship's rule is.
fn limits(text: &str) -> Option<(Option<u32>, Option<u32>)> {
    let (mut cpu, mut memory) = (None, None);
    for part in split(bare(text), "||") {
        let Clause { field, is, values } = clause(part)?;
        if is != Is::Over {
            return None;
        }
        let value: f64 = values.first()?.parse().ok()?;
        if !(0.0..=6400.0).contains(&value) {
            return None;
        }
        let value = value.round() as u32;
        match field {
            "cpu" => once(&mut cpu, value)?,
            "memory" => once(&mut memory, value)?,
            _ => return None,
        }
    }
    Some((cpu, memory))
}

fn events(text: &str) -> Option<Vec<EventName>> {
    let mut events = Vec::new();
    for part in split(bare(text), "||") {
        let mut both = split(bare(part), "&&").into_iter();
        let Clause { field, is, values } = clause(both.next()?)?;
        if field != "name" || !matches!(is, Is::Equal | Is::In) {
            return None;
        }
        let health = match both.next().map(clause) {
            None => None,
            Some(Some(Clause {
                field: r#"attributes["healthStatus"]"#,
                is: Is::Equal,
                values,
            })) => Some(values.into_iter().next()?),
            Some(_) => return None,
        };
        if both.next().is_some() {
            return None;
        }
        for value in &values {
            match (value.as_str(), health.as_deref()) {
                ("health_status", None) => {
                    events.extend([EventName::Unhealthy, EventName::Healthy]);
                }
                ("health_status", Some("unhealthy")) => events.push(EventName::Unhealthy),
                ("health_status", Some("healthy")) => events.push(EventName::Healthy),
                (_, Some(_)) => return None,
                (name, None) => events.push(EventName::from_engine(name)?),
            }
        }
    }
    events.sort_unstable();
    events.dedup();
    Some(events)
}

/// A rule as one answer of the form: on or paused, its kind, its settings.
pub fn sent(rule: &Rule, paused: bool) -> String {
    [
        if paused { "paused" } else { "on" },
        ":",
        rule.kind(),
        ":",
        &rule.to_json(),
    ]
    .concat()
}

/// The way back; a rule is checked again when it is kept.
pub fn from_sent(value: &str) -> Option<(Rule, bool)> {
    let (state, rest) = value.split_once(':')?;
    let (kind, json) = rest.split_once(':')?;
    Some((Rule::from_row(kind, json)?, state == "paused"))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    const FILE: &str = r#"
subscriptions:
  - id: 1
    name: Errors in the database
    enabled: true
    dispatcherId: 1
    logExpression: 'level in ["error", "fatal"] && message contains "disk \"full\""'
    containerExpression: 'image startsWith "postgres"'
    cooldown: 45
  - id: 2
    name: Busy
    enabled: false
    dispatcherId: 1
    logExpression: ""
    containerExpression: 'name contains "api" && labels["env"] == "prod"'
    metricExpression: cpu > 80 || memory >= 90
    sampleWindow: 20
  - id: 3
    name: Stopped
    enabled: true
    containerExpression: "true"
    eventExpression: 'name in ["die", "oom"] || (name == "health_status" && attributes["healthStatus"] == "unhealthy")'
  - id: 4
    name: Only one host
    enabled: true
    containerExpression: 'hostName == "attic"'
    logExpression: 'level == "error"'
dispatchers:
  - id: 1
    name: secret
    type: webhook
    url: https://example.com/hook/verysecret
"#;

    #[test]
    fn its_alerts_become_rules_and_the_rest_is_said() {
        let alerts = read(FILE).unwrap();
        assert_eq!(alerts.len(), 4);
        let Ok(Rule::Log(log)) = &alerts[0].becomes else {
            panic!("{:?}", alerts[0]);
        };
        assert_eq!(log.levels, [LogLevel::Error, LogLevel::Fatal]);
        assert_eq!(log.text.as_ref().unwrap().text, "disk \"full\"");
        assert_eq!(log.pick.image_starts.as_deref(), Some("postgres"));
        // 45 seconds isn't offered: the next longer wait is.
        assert_eq!(log.cooldown_s, 60);
        let Ok(Rule::Metric(busy)) = &alerts[1].becomes else {
            panic!("{:?}", alerts[1]);
        };
        assert!(alerts[1].paused);
        assert_eq!((busy.cpu_over, busy.memory_over), (Some(80), Some(90)));
        assert_eq!((busy.window_s, busy.cooldown_s), (30, 300));
        assert_eq!(busy.pick.label, Some(("env".into(), "prod".into())));
        let Ok(Rule::Event(stopped)) = &alerts[2].becomes else {
            panic!("{:?}", alerts[2]);
        };
        assert!(stopped.pick.all);
        assert_eq!(
            stopped.events,
            [EventName::Die, EventName::Oom, EventName::Unhealthy]
        );
        assert_eq!(alerts[3].becomes, Err(words::WHICH_CONTAINERS.to_owned()));
        assert!(!format!("{alerts:?}").contains("verysecret"));
    }

    #[test]
    fn what_bottleship_cannot_say_is_never_guessed() {
        for odd in [
            r#"message contains "a" || message contains "b""#,
            r#"level == "error" || message contains "b""#,
            r#"message.status == "500""#,
            r#"not (level == "error")"#,
            r#"message contains "a" && message contains "b""#,
            r#"level == "loud""#,
            r#"message contains "a" + "b""#,
            "",
        ] {
            assert_eq!(lines(odd), None, "{odd}");
        }
        assert_eq!(limits("cpu > 80 && memory > 90"), None);
        assert_eq!(limits("any(mounts, .usedPercent >= 85)"), None);
        assert_eq!(
            events(r#"name == "die" && attributes["exitCode"] == "1""#),
            None
        );
        assert!(pick(r#"name contains "a" || name contains "b""#).is_none());
        // "&&" inside the text it looks for doesn't split it.
        assert_eq!(
            lines(r#"(message contains "a && b")"#)
                .unwrap()
                .text
                .unwrap()
                .text,
            "a && b"
        );
    }

    #[test]
    fn another_file_is_refused() {
        assert_eq!(read("services:\n  a: 1\n"), Err(words::ALERTS_NOT_READ));
        assert_eq!(
            read("subscriptions: []\ndispatchers: []\n"),
            Err(words::ALERTS_NONE)
        );
        assert_eq!(read("- just\n- a list\n"), Err(words::ALERTS_NOT_READ));
    }

    #[test]
    fn an_alert_comes_back_from_the_form_as_it_was() {
        let file = "subscriptions:\n  - name: 'Odd: name'\n    enabled: false\n    containerExpression: 'name contains \"api\"'\n    logExpression: 'message contains \"a:b\"'\n";
        let found = read(file).unwrap();
        let rule = found[0].becomes.clone().unwrap();
        assert_eq!(from_sent(&sent(&rule, true)), Some((rule, true)));
        assert_eq!(from_sent("on:log:not json"), None);
    }
}

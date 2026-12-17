//! [`WatchRules`] made ready on the machine: which rules a container gets, and whether an
//! entry or an event is one they look for. Pure, so the engine only streams.

use super::group::Entry;
use super::{
    Cooldowns, EventMatch, EventName, EventRule, LogMatch, LogRule, Matcher, MetricMatch,
    MetricRule, SAMPLE_SECONDS, Subject, WatchRules, Window, cut_lines,
};

/// The most containers whose logs are followed at once.
pub const MAX_FOLLOWED: usize = 200;

/// Rules ready to use. Rules that don't compile are left out (Bottleship checks them before
/// sending, so this only guards against a newer Bottleship's rules).
#[derive(Debug, Default)]
pub struct Compiled {
    logs: Vec<(LogRule, Option<Matcher>)>,
    events: Vec<EventRule>,
    metrics: Vec<MetricRule>,
}

impl Compiled {
    pub fn new(rules: &WatchRules) -> Compiled {
        let logs = rules
            .logs
            .iter()
            .take(super::MAX_RULES)
            .filter(|rule| rule.check().is_ok())
            .filter_map(|rule| {
                let matcher = match &rule.text {
                    Some(text) => Some(text.compile().ok()?),
                    None => None,
                };
                Some((rule.clone(), matcher))
            })
            .collect();
        let events = rules
            .events
            .iter()
            .take(super::MAX_RULES)
            .filter(|rule| rule.check().is_ok())
            .cloned()
            .collect();
        let metrics = rules
            .metrics
            .iter()
            .take(super::MAX_RULES)
            .filter(|rule| rule.check().is_ok())
            .cloned()
            .collect();
        Compiled {
            logs,
            events,
            metrics,
        }
    }

    pub fn has_metric_rules(&self) -> bool {
        !self.metrics.is_empty()
    }

    /// The usage rules that watch this container, each with an empty window.
    pub fn metric_state_for(&self, subject: &Subject<'_>) -> MetricState {
        MetricState {
            windows: self
                .metrics
                .iter()
                .enumerate()
                .filter(|(_, rule)| rule.pick.matches(subject))
                .map(|(index, rule)| {
                    let samples = (rule.window_s / SAMPLE_SECONDS).max(1);
                    (index, Window::new(usize::try_from(samples).unwrap_or(1)))
                })
                .collect(),
        }
    }

    /// One usage sample of a container: the rules whose window is now full and 80 % over,
    /// each at most once per its cooldown.
    pub fn metric_matches(
        &self,
        state: &mut MetricState,
        container: &str,
        cpu: f64,
        memory: f64,
        now_s: i64,
        cooldowns: &mut Cooldowns,
    ) -> Vec<MetricMatch> {
        let mut found = Vec::new();
        for (index, window) in &mut state.windows {
            let Some(rule) = self.metrics.get(*index) else {
                continue;
            };
            if window.push(rule.over(cpu, memory))
                && cooldowns.allow(rule.id, container, now_s, rule.cooldown_s)
            {
                found.push(MetricMatch {
                    rule: rule.id,
                    container: container.to_owned(),
                    at_s: now_s,
                    cpu,
                    memory,
                });
            }
        }
        found
    }

    pub fn has_log_rules(&self) -> bool {
        !self.logs.is_empty()
    }

    pub fn has_event_rules(&self) -> bool {
        !self.events.is_empty()
    }

    /// The log rules that watch this container (indexes, for [`Compiled::log_matches`]).
    pub fn log_rules_for(&self, subject: &Subject<'_>) -> Vec<usize> {
        self.logs
            .iter()
            .enumerate()
            .filter(|(_, (rule, _))| rule.pick.matches(subject))
            .map(|(index, _)| index)
            .collect()
    }

    /// The matches one entry makes among `rules` (from [`Compiled::log_rules_for`]), each rule
    /// at most once per its cooldown for this container. The text is matched against every
    /// line of the entry; the level and stream are the entry's.
    pub fn log_matches(
        &self,
        rules: &[usize],
        container: &str,
        entry: &Entry,
        now_s: i64,
        cooldowns: &mut Cooldowns,
    ) -> Vec<LogMatch> {
        let mut found = Vec::new();
        for (rule, matcher) in rules.iter().filter_map(|index| self.logs.get(*index)) {
            let hit = entry
                .lines
                .iter()
                .any(|line| rule.line_matches(matcher.as_ref(), line, entry.level, entry.stream));
            if hit && cooldowns.allow(rule.id, container, now_s, rule.cooldown_s) {
                found.push(LogMatch {
                    rule: rule.id,
                    container: container.to_owned(),
                    at_ns: entry.at_ns,
                    level: entry.level,
                    lines: cut_lines(entry.lines.iter().map(String::as_str)),
                });
            }
        }
        found
    }

    /// The matches one container event makes.
    pub fn event_matches(
        &self,
        subject: &Subject<'_>,
        event: EventName,
        exit_code: Option<i64>,
        now_s: i64,
        cooldowns: &mut Cooldowns,
    ) -> Vec<EventMatch> {
        self.events
            .iter()
            .filter(|rule| rule.events.contains(&event) && rule.pick.matches(subject))
            .filter(|rule| cooldowns.allow(rule.id, subject.name, now_s, rule.cooldown_s))
            .map(|rule| EventMatch {
                rule: rule.id,
                container: subject.name.to_owned(),
                at_s: now_s,
                event,
                exit_code: exit_code.filter(|_| event == EventName::Die),
            })
            .collect()
    }
}

/// One container's usage windows, one per rule that watches it.
#[derive(Debug, Clone)]
pub struct MetricState {
    windows: Vec<(usize, Window)>,
}

impl MetricState {
    pub fn is_empty(&self) -> bool {
        self.windows.is_empty()
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::identity_op
)]
mod tests {
    use super::super::{LogLevel, MetricRule, Pick, Stream, TextMatch};
    use super::*;

    fn rules() -> WatchRules {
        WatchRules {
            at: 0,
            logs: vec![
                LogRule {
                    id: 1,
                    name: "errors".into(),
                    pick: Pick {
                        name_contains: Some("chatter".into()),
                        ..Pick::default()
                    },
                    levels: vec![LogLevel::Error],
                    text: None,
                    stream: None,
                    cooldown_s: 60,
                },
                LogRule {
                    id: 2,
                    name: "bad".into(),
                    pick: Pick {
                        all: true,
                        ..Pick::default()
                    },
                    levels: vec![],
                    text: Some(TextMatch {
                        text: "(".into(),
                        regex: true,
                    }),
                    stream: None,
                    cooldown_s: 0,
                },
                LogRule {
                    id: 3,
                    name: "timeouts".into(),
                    pick: Pick {
                        all: true,
                        ..Pick::default()
                    },
                    levels: vec![],
                    text: Some(TextMatch {
                        text: "timeout".into(),
                        regex: false,
                    }),
                    stream: None,
                    cooldown_s: 0,
                },
            ],
            metrics: vec![MetricRule {
                id: 7,
                name: "busy".into(),
                pick: Pick {
                    name_contains: Some("cpuhog".into()),
                    ..Pick::default()
                },
                cpu_over: Some(50),
                memory_over: None,
                window_s: 15,
                cooldown_s: 300,
            }],
            events: vec![EventRule {
                id: 9,
                name: "deaths".into(),
                pick: Pick {
                    all: true,
                    ..Pick::default()
                },
                events: vec![EventName::Die],
                cooldown_s: 0,
            }],
        }
    }

    fn subject(name: &str) -> Subject<'_> {
        Subject {
            name,
            image: "x",
            labels: &[],
            stack: None,
            machine: "",
        }
    }

    #[test]
    fn rules_that_dont_compile_are_left_out() {
        let compiled = Compiled::new(&rules());
        assert_eq!(compiled.log_rules_for(&subject("chatter")), vec![0, 1]);
        assert_eq!(compiled.log_rules_for(&subject("other")), vec![1]);
    }

    #[test]
    fn text_in_any_line_of_a_stack_trace_matches() {
        let compiled = Compiled::new(&rules());
        let entry = Entry {
            at_ns: 5,
            stream: Stream::Err,
            level: LogLevel::Error,
            lines: vec!["ERROR request failed".into(), "  caused by: timeout".into()],
        };
        let mut cooldowns = Cooldowns::default();
        let wanted = compiled.log_rules_for(&subject("chatter"));
        let found = compiled.log_matches(&wanted, "chatter", &entry, 100, &mut cooldowns);
        assert_eq!(found.iter().map(|m| m.rule).collect::<Vec<_>>(), vec![1, 3]);
        assert_eq!(found[0].lines.len(), 2);
        let again = compiled.log_matches(&wanted, "chatter", &entry, 110, &mut cooldowns);
        assert_eq!(
            again.iter().map(|m| m.rule).collect::<Vec<_>>(),
            vec![3],
            "rule 1 waits a minute"
        );
    }

    #[test]
    fn usage_fires_once_the_window_is_full_then_waits() {
        let compiled = Compiled::new(&rules());
        assert!(compiled.metric_state_for(&subject("chatter")).is_empty());
        let mut state = compiled.metric_state_for(&subject("cpuhog"));
        let mut cooldowns = Cooldowns::default();
        let mut fired = Vec::new();
        for second in [0, 5, 10, 15] {
            fired.push(
                compiled
                    .metric_matches(&mut state, "cpuhog", 60.0, 1.0, second, &mut cooldowns)
                    .len(),
            );
        }
        assert_eq!(
            fired,
            vec![0, 0, 1, 0],
            "3 samples fill 15 s; then the 5-minute wait"
        );
    }

    #[test]
    fn exit_code_only_on_die() {
        let compiled = Compiled::new(&rules());
        let mut cooldowns = Cooldowns::default();
        let found =
            compiled.event_matches(&subject("db"), EventName::Die, Some(137), 1, &mut cooldowns);
        assert_eq!(found[0].exit_code, Some(137));
        assert!(
            compiled
                .event_matches(&subject("db"), EventName::Start, None, 1, &mut cooldowns)
                .is_empty()
        );
    }
}

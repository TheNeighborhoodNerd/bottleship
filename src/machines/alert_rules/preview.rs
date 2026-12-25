//! A log rule tried on recent lines, before anyone waits for an alert (Dozzle's "87 matching
//! lines in the last 2h"). Only the lines are looked at; containers' command lines are never
//! shown (Dozzle's preview sends them, and they can hold passwords).

use ghostship_proto::LogLine;
use ghostship_proto::alerts::group::Grouper;
use ghostship_proto::alerts::{LogRule, Stream};

/// The most sample entries shown.
pub const SAMPLES: usize = 5;
/// How far back a preview looks, and how many lines of each container.
pub const LOOK_BACK_S: i64 = 2 * 60 * 60;
pub const LINES: u32 = 500;
/// The most containers a preview reads.
pub const CONTAINERS: usize = 10;

/// What a rule would have matched in one container's lines.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Preview {
    pub matched: usize,
    /// "container: first line (+n lines)", redacted.
    pub samples: Vec<String>,
}

impl Preview {
    /// Adds one container's lines (oldest first, colour codes already removed).
    pub fn add(&mut self, rule: &LogRule, container: &str, lines: &[LogLine]) {
        let matcher = rule.text.as_ref().and_then(|text| text.compile().ok());
        if rule.text.is_some() && matcher.is_none() {
            return;
        }
        let mut grouper = Grouper::default();
        let mut entries = Vec::new();
        for line in lines {
            let stream = if line.error_stream {
                Stream::Err
            } else {
                Stream::Out
            };
            entries.extend(grouper.push(line.at_ns, stream, line.text.clone()));
        }
        entries.extend(grouper.flush());
        for entry in entries {
            let hit = entry
                .lines
                .iter()
                .any(|line| rule.line_matches(matcher.as_ref(), line, entry.level, entry.stream));
            if !hit {
                continue;
            }
            self.matched += 1;
            if self.samples.len() < SAMPLES {
                let first = entry.lines.first().map(String::as_str).unwrap_or_default();
                let mut shown = crate::machines::words::redact(first);
                if shown.chars().count() > 200 {
                    shown = shown.chars().take(200).chain(['…']).collect();
                }
                let more = entry.lines.len().saturating_sub(1);
                let more = if more > 0 {
                    format!(" (+{more} lines)")
                } else {
                    String::new()
                };
                self.samples.push(format!("{container}: {shown}{more}"));
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use ghostship_proto::alerts::{LogLevel, Pick, TextMatch};

    fn line(at_ms: i64, text: &str, error_stream: bool) -> LogLine {
        LogLine {
            at_ns: at_ms * 1_000_000,
            error_stream,
            text: text.into(),
        }
    }

    #[test]
    fn counts_entries_and_shows_a_few_redacted() {
        let rule = LogRule {
            id: 1,
            name: "errors".into(),
            pick: Pick {
                all: true,
                ..Pick::default()
            },
            levels: vec![LogLevel::Error],
            text: Some(TextMatch {
                text: "failed".into(),
                regex: false,
            }),
            stream: None,
            cooldown_s: 0,
        };
        let mut lines = vec![
            line(0, "ERROR login failed for /reset?token=abc123", false),
            line(1, "  at auth.check", false),
            line(1000, "INFO all good", false),
        ];
        for n in 0..8 {
            lines.push(line(2000 + n * 1000, "ERROR job failed", true));
        }
        let mut preview = Preview::default();
        preview.add(&rule, "api", &lines);
        assert_eq!(preview.matched, 9);
        assert_eq!(preview.samples.len(), SAMPLES);
        assert!(
            preview.samples[0].starts_with("api: ERROR login failed"),
            "{}",
            preview.samples[0]
        );
        assert!(!preview.samples[0].contains("abc123"));
        assert!(preview.samples[0].ends_with("(+1 lines)"));
    }
}

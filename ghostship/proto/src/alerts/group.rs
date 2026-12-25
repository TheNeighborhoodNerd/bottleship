//! Multi-line entries (a stack trace is one entry), as Dozzle 11.6 groups them: a plain line
//! with a level starts an entry, and each next plain line joins it when it has no level of its
//! own (or the same one) and was written within 50 ms of the line before. JSON and logfmt lines
//! always stand alone. An entry stops at 1000 lines or 1 MiB.

use super::{LogLevel, Stream, level};

/// Lines further apart than this (nanoseconds) are separate entries.
pub const GROUP_GAP_NS: i64 = 50_000_000;
pub const MAX_GROUP_LINES: usize = 1000;
pub const MAX_GROUP_BYTES: usize = 1024 * 1024;

/// One log entry: one line, or several grouped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub at_ns: i64,
    pub stream: Stream,
    pub level: LogLevel,
    pub lines: Vec<String>,
}

struct Line {
    at_ns: i64,
    stream: Stream,
    level: LogLevel,
    plain: bool,
    text: String,
}

/// Groups one container's lines as they arrive. Call [`Grouper::flush`] when no line has come
/// for a while (more than [`GROUP_GAP_NS`]), so the last entry isn't held.
#[derive(Default)]
pub struct Grouper {
    pending: Vec<Line>,
    bytes: usize,
    /// A full entry's level, carried to the rest of its run.
    carry: Option<LogLevel>,
}

impl Grouper {
    /// Adds a line (colour codes already removed); returns the entries now complete.
    pub fn push(&mut self, at_ns: i64, stream: Stream, text: String) -> Vec<Entry> {
        let (mut level, plain) = level::read(&text);
        let mut done = Vec::new();
        if let Some(last) = self.pending.last() {
            let group_level = self.pending[0].level;
            let continues = plain
                && (level == LogLevel::Unknown || level == group_level)
                && (at_ns - last.at_ns).abs() < GROUP_GAP_NS;
            if continues && self.pending.len() < MAX_GROUP_LINES && self.bytes < MAX_GROUP_BYTES {
                self.bytes += text.len();
                self.pending.push(Line {
                    at_ns,
                    stream,
                    level: group_level,
                    plain,
                    text,
                });
                return done;
            }
            self.carry = continues.then_some(group_level);
            done.extend(self.flush());
        }
        if let Some(carried) = self.carry.take()
            && level == LogLevel::Unknown
        {
            level = carried;
        }
        let line = Line {
            at_ns,
            stream,
            level,
            plain,
            text,
        };
        if line.plain && line.level != LogLevel::Unknown {
            self.bytes = line.text.len();
            self.pending.push(line);
        } else {
            done.push(single(line));
        }
        done
    }

    /// The entry still being collected, if any.
    pub fn flush(&mut self) -> Option<Entry> {
        let mut lines = std::mem::take(&mut self.pending).into_iter();
        self.bytes = 0;
        let first = lines.next()?;
        let mut entry = single(first);
        entry.lines.extend(lines.map(|line| line.text));
        Some(entry)
    }
}

fn single(line: Line) -> Entry {
    Entry {
        at_ns: line.at_ns,
        stream: line.stream,
        level: line.level,
        lines: vec![line.text],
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
    use super::*;

    const MS: i64 = 1_000_000;

    fn all(lines: &[(i64, &str)]) -> Vec<Entry> {
        let mut g = Grouper::default();
        let mut out = Vec::new();
        for (at, text) in lines {
            out.extend(g.push(*at, Stream::Out, (*text).to_string()));
        }
        out.extend(g.flush());
        out
    }

    #[test]
    fn stack_trace_is_one_entry() {
        let out = all(&[
            (0, "ERROR Unhandled exception in worker"),
            (1 * MS, "java.lang.IllegalStateException: queue closed"),
            (2 * MS, "\tat com.example.Queue.take(Queue.java:42)"),
            (3 * MS, "\tat com.example.Worker.run(Worker.java:17)"),
            (2000 * MS, "INFO next"),
        ]);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].level, LogLevel::Error);
        assert_eq!(out[0].lines.len(), 4);
        assert_eq!(out[1].lines, vec!["INFO next"]);
    }

    #[test]
    fn far_apart_lines_stay_single() {
        let out = all(&[(0, "ERROR a"), (60 * MS, "continued?")]);
        assert_eq!(out.len(), 2);
        assert_eq!(out[1].level, LogLevel::Unknown);
    }

    #[test]
    fn json_lines_never_group() {
        let out = all(&[
            (0, "ERROR start"),
            (1 * MS, r#"{"level":"info","msg":"x"}"#),
            (2 * MS, "more"),
        ]);
        assert_eq!(out.len(), 3);
        assert_eq!(out[1].level, LogLevel::Info);
    }

    #[test]
    fn a_different_level_starts_a_new_entry() {
        let out = all(&[(0, "ERROR one"), (1 * MS, "WARN two")]);
        assert_eq!(out.len(), 2);
    }

    #[test]
    fn a_full_entry_carries_its_level_on() {
        let mut lines = vec![(0, "ERROR first".to_string())];
        lines.extend((1..=MAX_GROUP_LINES + 5).map(|i| (i as i64 * MS, format!("  frame {i}"))));
        let refs: Vec<(i64, &str)> = lines.iter().map(|(at, t)| (*at, t.as_str())).collect();
        let out = all(&refs);
        assert_eq!(out[0].lines.len(), MAX_GROUP_LINES);
        assert!(out[1..].iter().all(|entry| entry.level == LogLevel::Error));
    }
}

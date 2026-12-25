//! The host itself (0.0.6): its system logs. One request and one answer for
//! every part of the host page's System tab; each part has its own feature
//! word (what this Ghostship can do) and its own allow word (what the host
//! lets it do, set on the host only).

use serde::{Deserialize, Serialize};

use crate::host_sheets::{self, AccountSheet, DiskSheet, NetworkSheet};
use crate::inspect::hide_log_line;

/// Reading the host's journal: the feature and the allow word.
pub const FEATURE_SYSTEM_LOGS: &str = "system_logs";
pub const WORD_LOGS: &str = "system_logs";

/// The most lines in one answer.
pub const MAX_LINES: u32 = 200;
/// The most characters of one message.
pub const MAX_TEXT: usize = 1_000;
/// The most bytes of lines in one answer (a message holds 60 KiB).
pub const LINES_BUDGET: usize = 44 * 1024;
/// The most characters searched for.
pub const MAX_SEARCH: usize = 200;
/// The most characters in a service's name (systemd's own limit is 255).
pub const MAX_UNIT: usize = 255;
/// The most bars in the chart.
pub const MAX_BARS: u32 = 96;
/// The furthest back a search may start.
pub const MAX_DAYS: i64 = 366;
/// What a kernel message is asked for by, in place of a service.
pub const KERNEL: &str = "kernel";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SystemRequest {
    pub id: u64,
    pub at: i64,
    pub ask: SystemAsk,
}

/// One thing asked about the host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SystemAsk {
    /// Lines of the journal.
    Logs(JournalAsk),
    /// How many messages there were over time.
    LogBars(BarsAsk),
    /// Its disks and what is on them.
    Disks,
    /// Its network settings.
    Network,
    /// The people with an account.
    Accounts,
}

impl SystemAsk {
    /// The feature word a Ghostship must list for this.
    pub fn feature(&self) -> &'static str {
        match self {
            Self::Logs(_) | Self::LogBars(_) => FEATURE_SYSTEM_LOGS,
            Self::Disks => host_sheets::FEATURE_DISKS,
            Self::Network => host_sheets::FEATURE_NETWORK,
            Self::Accounts => host_sheets::FEATURE_ACCOUNTS,
        }
    }

    /// The allow word the host must give for this.
    pub fn word(&self) -> &'static str {
        match self {
            Self::Logs(_) | Self::LogBars(_) => WORD_LOGS,
            Self::Disks => host_sheets::WORD_DISKS,
            Self::Network => host_sheets::WORD_NETWORK,
            Self::Accounts => host_sheets::WORD_ACCOUNTS,
        }
    }
}

/// How serious a message has to be.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Least {
    #[default]
    Everything,
    /// Warnings and errors.
    Warnings,
    Errors,
}

/// What the lines are picked by.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JournalFilter {
    /// From when, in seconds since 1970.
    pub since: i64,
    /// Until when; 0 for now.
    pub until: i64,
    pub least: Least,
    /// One service by its full name, [`KERNEL`], or empty for all.
    pub unit: String,
    /// Text to find, as it is typed (never a pattern); empty for all.
    pub contains: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JournalAsk {
    pub filter: JournalFilter,
    /// Where an earlier answer ended; empty to start at the newest.
    pub cursor: String,
    /// Lines newer than the cursor, for the live view; else older ones.
    pub newer: bool,
    pub most: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BarsAsk {
    pub filter: JournalFilter,
    pub bars: u32,
}

/// One message of the journal.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalLine {
    /// Microseconds since 1970.
    pub at_us: i64,
    /// syslog's number: 0 to 3 are errors, 4 a warning.
    pub level: u8,
    /// What the program calls itself.
    pub who: String,
    /// The service it belongs to, if any.
    pub unit: String,
    pub text: String,
}

/// Lines, newest first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalPage {
    pub lines: Vec<JournalLine>,
    /// Where the newest and the oldest line are, for the next question.
    pub newest: String,
    pub oldest: String,
    /// There are more in the direction asked.
    pub more: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bar {
    pub all: u32,
    pub warnings: u32,
    pub errors: u32,
}

/// Messages over time, oldest bar first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bars {
    pub since: i64,
    pub until: i64,
    pub bars: Vec<Bar>,
    /// Counting everything took too long: `all` holds the warnings and
    /// errors only.
    pub problems_only: bool,
    /// Even those took too long: the counts are too low.
    pub cut: bool,
}

/// What came back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SystemPart {
    Logs(JournalPage),
    LogBars(Bars),
    Disks(DiskSheet),
    Network(NetworkSheet),
    Accounts(AccountSheet),
}

/// A service's name as systemd writes them: no spaces, no pattern
/// characters, never something that could pass for an option.
pub fn unit_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_UNIT
        && !name.starts_with('-')
        && name.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b':' | b'_' | b'.' | b'\\' | b'@' | b'-')
        })
}

/// A place in the journal, as journalctl writes them (`s=…;i=…`).
pub fn cursor_ok(cursor: &str) -> bool {
    cursor.len() <= 300
        && cursor
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'=' | b';'))
}

impl JournalFilter {
    /// Why this can't be asked, or nothing. `now` is the host's clock.
    pub fn refusal(&self, now: i64) -> Option<&'static str> {
        if !self.unit.is_empty() && !unit_ok(&self.unit) {
            return Some("that isn't the name of a service");
        }
        if self.contains.chars().count() > MAX_SEARCH || self.contains.chars().any(char::is_control)
        {
            return Some("that search is too long, or has characters that can't be searched for");
        }
        if self.since < now - MAX_DAYS * 24 * 3600 || self.since > now + 3600 {
            return Some("that is too far back");
        }
        if self.until != 0 && self.until <= self.since {
            return Some("the end is before the start");
        }
        None
    }
}

fn cut(text: &str, most: usize) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(most)
        .collect()
}

/// A line as it may be sent or shown: secrets hidden, no control
/// characters, cut. Used on the host and again in Bottleship.
pub fn clean_line(line: &JournalLine) -> JournalLine {
    // A message of several lines becomes one: the gaps stay readable.
    let text = line.text.replace(['\n', '\r', '\t'], " ");
    JournalLine {
        at_us: line.at_us.clamp(0, LATEST * 1_000_000),
        level: line.level.min(7),
        who: cut(&line.who, 80),
        unit: if unit_ok(&line.unit) {
            line.unit.clone()
        } else {
            String::new()
        },
        text: cut(&hide_log_line(&text), MAX_TEXT),
    }
}

/// Whether a message still has the text searched for once its secrets are
/// hidden. journalctl searches the message as it was written, so a line that
/// only matched inside a hidden value would confirm a guessed password.
pub fn still_found(message: &str, contains: &str) -> bool {
    contains.is_empty()
        || hide_log_line(&message.replace(['\n', '\r', '\t'], " "))
            .to_lowercase()
            .contains(&contains.to_lowercase())
}

/// The latest time taken from a host, in seconds (the year 2200): sums with
/// it can't run over.
const LATEST: i64 = 7_258_118_400;

/// A time from a host as one that can be counted with.
pub fn sane_time(at: i64) -> i64 {
    at.clamp(0, LATEST)
}

/// Roughly what a line takes in a message.
pub fn weight(line: &JournalLine) -> usize {
    // Quotes and backslashes are written as two characters.
    let doubled = line
        .text
        .bytes()
        .filter(|b| matches!(b, b'"' | b'\\'))
        .count();
    line.text.len() + doubled + line.who.len() + line.unit.len() + 80
}

/// A page made safe again in Bottleship.
pub fn clean_page(page: &JournalPage) -> JournalPage {
    let place = |cursor: &String| {
        if cursor_ok(cursor) {
            cursor.clone()
        } else {
            String::new()
        }
    };
    JournalPage {
        lines: page
            .lines
            .iter()
            .take(MAX_LINES as usize)
            .map(clean_line)
            .collect(),
        newest: place(&page.newest),
        oldest: place(&page.oldest),
        more: page.more,
    }
}

/// An answer made safe again in Bottleship.
pub fn clean(part: &SystemPart) -> SystemPart {
    match part {
        SystemPart::Logs(page) => SystemPart::Logs(clean_page(page)),
        SystemPart::LogBars(bars) => {
            let mut bars = bars.clone();
            bars.bars.truncate(MAX_BARS as usize);
            bars.since = sane_time(bars.since);
            bars.until = sane_time(bars.until).max(bars.since);
            SystemPart::LogBars(bars)
        }
        SystemPart::Disks(sheet) => SystemPart::Disks(host_sheets::clean_disks(sheet)),
        SystemPart::Network(sheet) => SystemPart::Network(host_sheets::clean_network(sheet)),
        SystemPart::Accounts(sheet) => SystemPart::Accounts(host_sheets::clean_accounts(sheet)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_service_name_can_never_be_an_option_or_a_pattern() {
        for good in [
            "ssh.service",
            "getty@tty1.service",
            "dev-disk-by\\x2duuid.swap",
        ] {
            assert!(unit_ok(good), "{good}");
        }
        for bad in ["", "--file=/etc/shadow", "a b", "*.service", "a\nb", "a/b"] {
            assert!(!unit_ok(bad), "{bad}");
        }
    }

    #[test]
    fn a_cursor_is_only_what_journalctl_writes() {
        assert!(cursor_ok("s=0f;i=1a;b=9;m=2;t=5;x=c"));
        assert!(cursor_ok(""));
        assert!(!cursor_ok("s=0f --file=/x"));
        assert!(!cursor_ok(&"a".repeat(301)));
    }

    #[test]
    fn a_guess_inside_a_hidden_value_finds_nothing() {
        let guess = ["hun", "ter", "-two"].concat();
        let message = format!("Sign-in with password={guess} for sam");
        assert!(!still_found(&message, &guess));
        assert!(!still_found(&message, &guess[..5]));
        assert!(!still_found(&message, &format!("password={guess}")));
        assert!(still_found(&message, "SIGN-IN"));
        assert!(still_found(&message, "for sam"));
        assert!(still_found(&message, ""));
    }

    #[test]
    fn numbers_from_a_host_can_be_counted_with() {
        let SystemPart::LogBars(bars) = clean(&SystemPart::LogBars(Bars {
            since: i64::MIN,
            until: i64::MAX,
            ..Bars::default()
        })) else {
            unreachable!();
        };
        assert!(bars.since == 0 && bars.until == LATEST);
    }

    #[test]
    fn a_line_hides_secrets_and_stays_one_line() {
        let value = ["hun", "ter", "-two"].concat();
        let line = clean_line(&JournalLine {
            at_us: 1,
            level: 200,
            who: "app\u{1b}[31m".to_string(),
            unit: "not a unit".to_string(),
            text: format!("start\n--db-password={value}"),
        });
        assert!(!line.text.contains(&value));
        assert!(!line.text.contains('\n'));
        assert!(line.text.starts_with("start "));
        assert_eq!(line.level, 7);
        assert!(!line.who.contains('\u{1b}'));
        assert_eq!(line.unit, "");
    }

    #[test]
    fn a_filter_is_refused_for_what_it_cannot_ask() {
        let now = 1_797_000_000;
        let good = JournalFilter {
            since: now - 3600,
            ..JournalFilter::default()
        };
        assert_eq!(good.refusal(now), None);
        let with = |change: fn(&mut JournalFilter)| {
            let mut filter = good.clone();
            change(&mut filter);
            filter.refusal(now)
        };
        assert!(with(|f| f.unit = "-x".into()).is_some());
        assert!(with(|f| f.contains = "a\nb".into()).is_some());
        assert!(with(|f| f.since = 5).is_some());
        assert!(with(|f| f.until = f.since).is_some());
    }

    #[test]
    fn only_the_hosts_code_or_file_gives_the_words() {
        assert!(crate::ALLOW_WORDS.contains(&WORD_LOGS));
        assert!(crate::CODE_ONLY_WORDS.contains(&WORD_LOGS));
    }
}

//! Each monitor's own timing and rules (Uptime Kuma parity, part U2;
//! an unpublished planning note, dissection
//! K§2.1, K§2.2, K§3.1, K§3.2): how often it is checked, how many misses in a
//! row are retries before it counts as down (pending until then, never an
//! alert), how long a check may take, which status codes count as up, and
//! upside-down (an answer means down).
//!
//! The defaults are what Bottleship did before: every minute, one retry
//! (down at the second miss), a 10-second wait, and the old status rule.

use std::collections::HashMap;
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension};

/// The fewest and most minutes between checks.
pub const MIN_EVERY: i64 = 1;
pub const MAX_EVERY: i64 = 1440;
/// The most retries before down.
pub const MAX_RETRIES: i64 = 10;
/// The longest a check may take, in seconds (0 means the default).
pub const MAX_TIMEOUT: i64 = 48;
/// The most misses between two "still not answering" alerts (0: never).
pub const MAX_RESEND: i64 = 1000;
/// The default wait.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);
/// The most status code ranges.
pub const MAX_RANGES: usize = 10;

/// One monitor's timing and rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Timing {
    pub every_minutes: i64,
    pub retries: i64,
    pub upside_down: bool,
    /// Status codes that count as up, as ranges; empty: Bottleship's rule
    /// (a health page 200 to 299, a front page anything under 500).
    pub accepted: Vec<(u16, u16)>,
    /// 0: [`DEFAULT_TIMEOUT`].
    pub timeout_seconds: i64,
    /// While down, tell again every this many misses (0: never; U3).
    pub resend_every: i64,
    /// A value the page's JSON answer must hold: where (`data.state`) and
    /// what (`ok`). Both empty: not asked.
    pub json_path: String,
    pub json_value: String,
    /// An HTTP proxy a web check asks through (`http://192.0.2.9:3128`, no
    /// password); empty: asked directly.
    pub proxy: String,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            every_minutes: 1,
            retries: 1,
            upside_down: false,
            accepted: Vec::new(),
            timeout_seconds: 0,
            resend_every: 0,
            json_path: String::new(),
            json_value: String::new(),
            proxy: String::new(),
        }
    }
}

impl Timing {
    /// How long a check may take.
    pub fn timeout(&self) -> Duration {
        if self.timeout_seconds > 0 {
            Duration::from_secs(self.timeout_seconds.unsigned_abs())
        } else {
            DEFAULT_TIMEOUT
        }
    }

    /// Misses in a row that make it down.
    pub fn misses_for_down(&self) -> i64 {
        self.retries + 1
    }

    /// Whether `status` counts as an answer, when ranges are set.
    pub fn accepts(&self, status: u16) -> Option<bool> {
        (!self.accepted.is_empty()).then(|| {
            self.accepted
                .iter()
                .any(|(low, high)| (*low..=*high).contains(&status))
        })
    }

    /// Whether a monitor last checked at `checked_at` is due at `now`: when
    /// its interval has passed, or every minute while it is pending (missed,
    /// not down yet: checked again soon, as Uptime Kuma's retry interval).
    /// Once down it goes back to its own interval.
    pub fn is_due(&self, checked_at: Option<i64>, misses: i64, up: Option<bool>, now: i64) -> bool {
        match checked_at {
            None => true,
            // Pending: about a minute after the last try, never sooner, so
            // early rounds (an app saved, a board changed) can't use up the
            // retries in seconds and send a false "down".
            Some(at) if misses > 0 && up != Some(false) => now - at >= 60 - 5,
            // A little slack, so a minute loop that runs a second early
            // doesn't skip a round.
            Some(at) => now - at >= self.every_minutes * 60 - 5,
        }
    }
}

/// The longest proxy address kept.
pub const MOST_PROXY_CHARS: usize = 200;

/// A proxy an admin typed: empty (none) or `http://host:port`, with no name
/// and password, no path and no query.
pub fn proxy_ok(proxy: &str) -> bool {
    proxy.is_empty()
        || (proxy.len() <= MOST_PROXY_CHARS
            && proxy.chars().all(|c| c.is_ascii_graphic())
            && crate::fetch::AppAddress::parse(proxy).is_some_and(|parsed| parsed.base.is_empty()))
}

/// Reads `"200-299, 301"` as ranges. Empty is no ranges (the default rule);
/// `None` is text that isn't a list of status-code ranges.
pub fn parse_accepted(text: &str) -> Option<Vec<(u16, u16)>> {
    let mut found = Vec::new();
    for part in text
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
    {
        let (low, high) = match part.split_once('-') {
            Some((low, high)) => (low.trim(), high.trim()),
            None => (part, part),
        };
        let low: u16 = low.parse().ok()?;
        let high: u16 = high.parse().ok()?;
        if !(100..=599).contains(&low) || !(100..=599).contains(&high) || low > high {
            return None;
        }
        found.push((low, high));
    }
    if found.len() > MAX_RANGES {
        return None;
    }
    Some(found)
}

/// The ranges written back as text: `"200-299, 301"`.
pub fn accepted_text(ranges: &[(u16, u16)]) -> String {
    ranges
        .iter()
        .map(|(low, high)| {
            if low == high {
                low.to_string()
            } else {
                format!("{low}-{high}")
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// What an admin typed, checked: the problems by field.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TimingForm {
    pub every_minutes: String,
    pub retries: String,
    pub timeout_seconds: String,
    pub accepted: String,
    pub resend_every: String,
    pub upside_down: bool,
    pub json_path: String,
    pub json_value: String,
    pub proxy: String,
}

/// Which field was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimingRefused {
    Every,
    Retries,
    Timeout,
    Accepted,
    Resend,
    /// A JSON path or value that isn't acceptable, or one without the other.
    Json,
    /// A proxy that isn't a plain `http://host:port`.
    Proxy,
}

pub fn check(form: &TimingForm) -> Result<Timing, Vec<TimingRefused>> {
    let mut refused = Vec::new();
    let number = |text: &str, default: i64, low: i64, high: i64| -> Option<i64> {
        let text = text.trim();
        if text.is_empty() {
            return Some(default);
        }
        text.parse::<i64>()
            .ok()
            .filter(|n| (low..=high).contains(n))
    };
    let every = number(&form.every_minutes, 1, MIN_EVERY, MAX_EVERY);
    if every.is_none() {
        refused.push(TimingRefused::Every);
    }
    let retries = number(&form.retries, 1, 0, MAX_RETRIES);
    if retries.is_none() {
        refused.push(TimingRefused::Retries);
    }
    let timeout = number(&form.timeout_seconds, 0, 0, MAX_TIMEOUT);
    if timeout.is_none() {
        refused.push(TimingRefused::Timeout);
    }
    let accepted = parse_accepted(&form.accepted);
    if accepted.is_none() {
        refused.push(TimingRefused::Accepted);
    }
    let resend = number(&form.resend_every, 0, 0, MAX_RESEND);
    if resend.is_none() {
        refused.push(TimingRefused::Resend);
    }
    let (json_path, json_value) = (form.json_path.trim(), form.json_value.trim());
    if !super::health::json_rule_ok(json_path, json_value) {
        refused.push(TimingRefused::Json);
    }
    let proxy = form.proxy.trim();
    if !proxy_ok(proxy) {
        refused.push(TimingRefused::Proxy);
    }
    match (every, retries, timeout, accepted, resend) {
        (
            Some(every_minutes),
            Some(retries),
            Some(timeout_seconds),
            Some(accepted),
            Some(resend_every),
        ) if refused.is_empty() => Ok(Timing {
            every_minutes,
            retries,
            upside_down: form.upside_down,
            accepted,
            timeout_seconds,
            resend_every,
            json_path: json_path.to_string(),
            json_value: json_value.to_string(),
            proxy: proxy.to_string(),
        }),
        _ => Err(refused),
    }
}

/// One monitor's timing (the defaults when it has none yet).
pub fn read(db: &Connection, address: &str) -> rusqlite::Result<Timing> {
    Ok(db
        .query_row(
            "SELECT every_minutes, retries, upside_down, accepted, timeout_seconds, resend_every,
                    json_path, json_value, proxy
             FROM monitors WHERE address = ?1",
            [address],
            row_timing,
        )
        .optional()?
        .unwrap_or_default())
}

/// Every monitor's timing, with when it was last checked and its misses, by
/// address.
pub fn all(db: &Connection) -> rusqlite::Result<HashMap<String, Seen>> {
    db.prepare(
        "SELECT every_minutes, retries, upside_down, accepted, timeout_seconds, resend_every,
                json_path, json_value, proxy, address, checked_at, misses, up
         FROM monitors",
    )?
    .query_map([], |row| {
        Ok((
            row.get(9)?,
            Seen {
                timing: row_timing(row)?,
                checked_at: row.get(10)?,
                misses: row.get(11)?,
                up: row.get(12)?,
            },
        ))
    })?
    .collect()
}

/// A monitor's timing and where its checks stand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    pub timing: Timing,
    pub checked_at: Option<i64>,
    pub misses: i64,
    pub up: Option<bool>,
}

impl Seen {
    pub fn is_due(&self, now: i64) -> bool {
        self.timing
            .is_due(self.checked_at, self.misses, self.up, now)
    }
}

fn row_timing(row: &rusqlite::Row<'_>) -> rusqlite::Result<Timing> {
    let accepted: String = row.get(3)?;
    Ok(Timing {
        every_minutes: row.get(0)?,
        retries: row.get(1)?,
        upside_down: row.get::<_, i64>(2)? == 1,
        accepted: parse_accepted(&accepted).unwrap_or_default(),
        timeout_seconds: row.get(4)?,
        resend_every: row.get(5)?,
        json_path: row.get(6)?,
        json_value: row.get(7)?,
        proxy: row.get(8)?,
    })
}

/// Saves a monitor's timing. `false` when there is no such monitor.
pub fn set(db: &Connection, address: &str, timing: &Timing) -> rusqlite::Result<bool> {
    Ok(db.execute(
        "UPDATE monitors SET every_minutes = ?1, retries = ?2, upside_down = ?3,
             accepted = ?4, timeout_seconds = ?5, resend_every = ?6,
             json_path = ?7, json_value = ?8, proxy = ?9
         WHERE address = ?10",
        (
            timing.every_minutes,
            timing.retries,
            i64::from(timing.upside_down),
            accepted_text(&timing.accepted),
            timing.timeout_seconds,
            timing.resend_every,
            &timing.json_path,
            &timing.json_value,
            &timing.proxy,
            address,
        ),
    )? == 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_ranges_are_read_and_written_back() {
        assert_eq!(parse_accepted(""), Some(vec![]));
        assert_eq!(
            parse_accepted("200-299, 301 ,404"),
            Some(vec![(200, 299), (301, 301), (404, 404)])
        );
        for bad in ["99", "600", "300-200", "abc", "200-", "2000"] {
            assert_eq!(parse_accepted(bad), None, "{bad}");
        }
        assert_eq!(accepted_text(&[(200, 299), (301, 301)]), "200-299, 301");
        let many = ["200"; MAX_RANGES + 1].join(",");
        assert_eq!(parse_accepted(&many), None);
    }

    #[test]
    fn a_form_is_checked_whole_and_empty_means_the_defaults() {
        assert_eq!(check(&TimingForm::default()), Ok(Timing::default()));
        let refused = check(&TimingForm {
            every_minutes: "0".into(),
            retries: "11".into(),
            timeout_seconds: "99".into(),
            accepted: "nope".into(),
            resend_every: "1001".into(),
            upside_down: false,
            ..TimingForm::default()
        });
        assert_eq!(
            refused,
            Err(vec![
                TimingRefused::Every,
                TimingRefused::Retries,
                TimingRefused::Timeout,
                TimingRefused::Accepted,
                TimingRefused::Resend
            ])
        );
        let chosen = check(&TimingForm {
            every_minutes: "5".into(),
            retries: "0".into(),
            timeout_seconds: "30".into(),
            accepted: "200-399".into(),
            resend_every: "1000".into(),
            upside_down: true,
            ..TimingForm::default()
        })
        .unwrap_or_default();
        assert_eq!(chosen.misses_for_down(), 1);
        assert_eq!(chosen.resend_every, 1000);
        assert_eq!(chosen.timeout(), Duration::from_secs(30));
        assert_eq!(chosen.accepts(302), Some(true));
        assert_eq!(chosen.accepts(404), Some(false));
        assert_eq!(Timing::default().accepts(404), None);
    }

    #[test]
    fn a_monitor_is_due_when_its_interval_passed_or_it_is_pending() {
        let five = Timing {
            every_minutes: 5,
            ..Timing::default()
        };
        assert!(five.is_due(None, 0, None, 1000));
        assert!(!five.is_due(Some(1000), 0, Some(true), 1060));
        assert!(five.is_due(Some(1000), 0, Some(true), 1296));
        assert!(
            five.is_due(Some(1000), 1, Some(true), 1060),
            "pending: again soon"
        );
        assert!(
            !five.is_due(Some(1000), 1, Some(true), 1010),
            "pending: not on an early round seconds later"
        );
        assert!(
            !five.is_due(Some(1000), 3, Some(false), 1060),
            "down: its own interval"
        );
    }

    #[test]
    fn resend_every_takes_zero_to_a_thousand_and_blank_means_never() {
        let with = |text: &str| {
            check(&TimingForm {
                resend_every: text.into(),
                ..TimingForm::default()
            })
        };
        assert_eq!(with("").map(|t| t.resend_every), Ok(0));
        assert_eq!(with("0").map(|t| t.resend_every), Ok(0));
        assert_eq!(with("1000").map(|t| t.resend_every), Ok(1000));
        for bad in ["1001", "-1", "often", "2.5"] {
            assert_eq!(with(bad), Err(vec![TimingRefused::Resend]), "{bad}");
        }
    }

    #[test]
    #[allow(clippy::unwrap_used)]
    fn a_json_rule_is_saved_with_the_timing_and_read_back() {
        let form = |path: &str, value: &str| {
            check(&TimingForm {
                json_path: path.into(),
                json_value: value.into(),
                ..TimingForm::default()
            })
        };
        assert_eq!(form("", ""), Ok(Timing::default()));
        let timing = form(" data.state ", " ok ").unwrap();
        assert_eq!(
            (timing.json_path.as_str(), timing.json_value.as_str()),
            ("data.state", "ok")
        );
        assert_eq!(form("data.state", ""), Err(vec![TimingRefused::Json]));
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        db.execute(
            "INSERT INTO monitors (address, name, seen_at) VALUES ('http://x:1', 'X', 1)",
            [],
        )
        .unwrap();
        assert!(set(&db, "http://x:1", &timing).unwrap());
        assert_eq!(read(&db, "http://x:1").unwrap(), timing);
        assert_eq!(all(&db).unwrap()["http://x:1"].timing, timing);
    }

    #[test]
    #[allow(clippy::unwrap_used)]
    fn a_proxy_is_empty_or_a_plain_http_address_with_a_port() {
        for good in [
            "",
            "http://192.0.2.9:3128",
            "http://proxy.example.org:8080",
            "http://proxy",
            // The same address, as a browser writes it.
            "http://proxy:3128/",
        ] {
            assert!(proxy_ok(good), "{good}");
        }
        for bad in [
            "https://proxy.example.org:8080",
            "socks5://proxy:1080",
            "http://user:pass@proxy:3128",
            "http://proxy:3128/path",
            "http://proxy:3128?x=1",
            "proxy:3128",
            "http://pro xy:3128",
            &format!("http://{}:3128", "a".repeat(200)),
        ] {
            assert!(!proxy_ok(bad), "{bad}");
        }
        let form = TimingForm {
            proxy: " http://192.0.2.9:3128 ".into(),
            ..TimingForm::default()
        };
        assert_eq!(check(&form).unwrap().proxy, "http://192.0.2.9:3128");
        let form = TimingForm {
            proxy: "ftp://x".into(),
            ..TimingForm::default()
        };
        assert_eq!(check(&form), Err(vec![TimingRefused::Proxy]));
    }
}

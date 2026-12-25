//! A check's badge (2026-12-21): a small picture of how the check is doing,
//! for a README, a wiki or a forum. Anyone with its address can see it, so it
//! holds only what the admin chose: never the check's name or address, and
//! nothing the visitor asks for is used (no words or days in the address).

use maud::{Markup, html};
use rusqlite::{Connection, OptionalExtension};

use super::DAY;

/// Where a badge is: `/badge/<code>.svg`, no session.
pub const PATH: &str = "/badge/{file}";
pub const PREFIX: &str = "/badge/";
const ENDING: &str = ".svg";
/// The most characters on the left of a badge.
pub const MOST_LABEL_CHARS: usize = 30;
/// The spans a badge can cover, in days.
pub const SPANS: [i64; 4] = [1, 7, 30, 90];
/// How long the random part of an address is (12 of 64 characters: 72 bits).
const CODE_BYTES: usize = 9;
const CODE_CHARS: usize = 12;

/// How the activity log names a change to one.
pub const LOG_SUBJECT: &str = "check badge";

const LEFT: &str = "#3c4043";

/// What a badge shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shows {
    Status,
    Uptime,
    Response,
    Certificate,
}

impl Shows {
    pub const ALL: [Shows; 4] = [
        Shows::Status,
        Shows::Uptime,
        Shows::Response,
        Shows::Certificate,
    ];

    pub fn word(self) -> &'static str {
        match self {
            Shows::Status => "status",
            Shows::Uptime => "uptime",
            Shows::Response => "response",
            Shows::Certificate => "certificate",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|shows| shows.word() == word)
    }

    /// Whether it covers a span of days.
    pub fn has_span(self) -> bool {
        matches!(self, Shows::Uptime | Shows::Response)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Round,
    Square,
    Large,
}

impl Shape {
    pub const ALL: [Shape; 3] = [Shape::Round, Shape::Square, Shape::Large];

    pub fn word(self) -> &'static str {
        match self {
            Shape::Round => "round",
            Shape::Square => "square",
            Shape::Large => "large",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|shape| shape.word() == word)
    }
}

/// The choices of one badge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Badge {
    pub shows: Shows,
    pub days: i64,
    pub label: String,
    pub shape: Shape,
}

impl Default for Badge {
    fn default() -> Self {
        Badge {
            shows: Shows::Uptime,
            days: 30,
            label: Shows::Uptime.word().to_string(),
            shape: Shape::Round,
        }
    }
}

impl Badge {
    /// The choices as a form sent them; `None` if one isn't offered. Empty
    /// words on the left are the usual ones.
    pub fn parse(shows: &str, days: &str, label: &str, shape: &str) -> Option<Self> {
        let shows = Shows::parse(shows)?;
        let days = days.parse().ok().filter(|days| SPANS.contains(days))?;
        let label = label.trim();
        if label.chars().count() > MOST_LABEL_CHARS || label.chars().any(char::is_control) {
            return None;
        }
        Some(Badge {
            shows,
            days,
            label: if label.is_empty() {
                shows.word().to_string()
            } else {
                label.to_string()
            },
            shape: Shape::parse(shape)?,
        })
    }
}

/// How the right side is coloured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Good,
    Warn,
    Bad,
    /// Planned work, or nothing known.
    Plain,
}

impl Tone {
    fn colour(self) -> &'static str {
        match self {
            Tone::Good => "#1f7a4d",
            Tone::Warn => "#8a5a00",
            Tone::Bad => "#b3261e",
            Tone::Plain => "#5f6368",
        }
    }
}

/// What the right side says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Value {
    pub words: String,
    pub tone: Tone,
}

impl Value {
    fn new(words: impl Into<String>, tone: Tone) -> Self {
        Value {
            words: words.into(),
            tone,
        }
    }

    /// Not checked yet, or turned off.
    pub fn unknown() -> Self {
        Value::new("?", Tone::Plain)
    }

    pub fn status(up: bool) -> Self {
        if up {
            Value::new("Up", Tone::Good)
        } else {
            Value::new("Down", Tone::Bad)
        }
    }

    pub fn maintenance() -> Self {
        Value::new("Maintenance", Tone::Plain)
    }

    pub fn uptime(ups: i64, checks: i64) -> Self {
        if checks <= 0 {
            return Value::unknown();
        }
        let tone = if ups * 100 < checks * 95 {
            Tone::Bad
        } else if ups * 100 < checks * 99 {
            Tone::Warn
        } else {
            Tone::Good
        };
        Value::new(super::percent_text(ups, checks), tone)
    }

    pub fn certificate(days: i64) -> Self {
        match days {
            ..0 => Value::new("Expired", Tone::Bad),
            1 => Value::new("1 day", Tone::Warn),
            0..14 => Value::new(format!("{days} days"), Tone::Warn),
            _ => Value::new(format!("{days} days"), Tone::Good),
        }
    }
}

/// What `badge` of the check at `address` says now.
pub fn value(db: &Connection, address: &str, badge: &Badge, now: i64) -> rusqlite::Result<Value> {
    let row: Option<(Option<bool>, bool)> = db
        .query_row(
            "SELECT up, skip FROM monitors WHERE address = ?1",
            [address],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((up, false)) = row else {
        return Ok(Value::unknown());
    };
    Ok(match badge.shows {
        Shows::Status => {
            if super::maintenance::active_addresses(db, now)?.contains(address) {
                Value::maintenance()
            } else {
                up.map_or_else(Value::unknown, Value::status)
            }
        }
        Shows::Uptime => {
            let (ups, checks, _) = totals(db, address, badge.days, now)?;
            Value::uptime(ups, checks)
        }
        Shows::Response => {
            let (ups, _, total_ms) = totals(db, address, badge.days, now)?;
            if ups > 0 {
                Value::new(format!("{} ms", total_ms / ups), Tone::Good)
            } else {
                Value::unknown()
            }
        }
        Shows::Certificate => super::certificates::runs_out(db, address)?
            .map_or_else(Value::unknown, |at| {
                Value::certificate((at - now).div_euclid(DAY))
            }),
    })
}

/// Ups, checks and milliseconds over the last `days`: the last 24 hours from
/// the checks themselves, longer from the daily totals, as the check's page
/// counts them.
fn totals(
    db: &Connection,
    address: &str,
    days: i64,
    now: i64,
) -> rusqlite::Result<(i64, i64, i64)> {
    let (sql, from) = if days == 1 {
        (
            "SELECT COALESCE(SUM(up), 0), COUNT(*),
                    COALESCE(SUM(CASE WHEN up = 1 THEN ms END), 0)
             FROM uptime_checks WHERE address = ?1 AND at > ?2",
            now - DAY,
        )
    } else {
        (
            "SELECT COALESCE(SUM(ups), 0), COALESCE(SUM(checks), 0), COALESCE(SUM(total_ms), 0)
             FROM uptime_days WHERE address = ?1 AND day > ?2",
            now.div_euclid(DAY) - days,
        )
    };
    db.query_row(sql, (address, from), |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?))
    })
}

/// The badge of a check and the random part of its address, if it has one.
pub fn of(db: &Connection, address: &str) -> rusqlite::Result<Option<(String, Badge)>> {
    db.query_row(
        "SELECT code, shows, days, label, shape FROM check_badges WHERE address = ?1",
        [address],
        |row| Ok((row.get(0)?, read(row, 1)?)),
    )
    .optional()
}

fn read(row: &rusqlite::Row, from: usize) -> rusqlite::Result<Badge> {
    // The table's own rules allow no other words.
    Ok(Badge {
        shows: Shows::parse(&row.get::<_, String>(from)?).unwrap_or(Shows::Status),
        days: row.get(from + 1)?,
        label: row.get(from + 2)?,
        shape: Shape::parse(&row.get::<_, String>(from + 3)?).unwrap_or(Shape::Round),
    })
}

/// The picture at `/badge/<file>`; `None` if no badge has that address.
pub fn drawn(db: &Connection, file: &str, now: i64) -> rusqlite::Result<Option<String>> {
    let Some(code) = file.strip_suffix(ENDING).filter(|code| {
        code.len() == CODE_CHARS
            && code
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
    }) else {
        return Ok(None);
    };
    let found = db
        .query_row(
            "SELECT address, shows, days, label, shape FROM check_badges WHERE code = ?1",
            [code],
            |row| Ok((row.get::<_, String>(0)?, read(row, 1)?)),
        )
        .optional()?;
    let Some((address, badge)) = found else {
        return Ok(None);
    };
    let value = value(db, &address, &badge, now)?;
    Ok(Some(svg(&badge.label, &value, badge.shape).into_string()))
}

/// The address of the badge with this random part.
pub fn path(code: &str) -> String {
    [PREFIX, code, ENDING].concat()
}

/// The Markdown and HTML lines that show the badge at `url`.
pub fn lines(url: &str, label: &str) -> (String, String) {
    // In Markdown a bracket or a backslash would end the words early.
    let mut plain = String::new();
    for c in label.chars() {
        if matches!(c, '[' | ']' | '\\') {
            plain.push('\\');
        }
        plain.push(c);
    }
    (
        format!("![{plain}]({url})"),
        html! { img src=(url) alt=(label); }.into_string(),
    )
}

/// Gives the check a badge with these choices, or changes them; its address
/// stays. `Ok(false)`: no such check, or no random numbers.
pub fn save(db: &Connection, address: &str, badge: &Badge) -> rusqlite::Result<bool> {
    let known: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM monitors WHERE address = ?1)",
        [address],
        |row| row.get(0),
    )?;
    let (true, Some(code)) = (known, new_code()) else {
        return Ok(false);
    };
    db.execute(
        "INSERT INTO check_badges (address, code, shows, days, label, shape)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (address) DO UPDATE SET shows = excluded.shows, days = excluded.days,
             label = excluded.label, shape = excluded.shape",
        (
            address,
            code,
            badge.shows.word(),
            badge.days,
            &badge.label,
            badge.shape.word(),
        ),
    )?;
    Ok(true)
}

/// Takes the badge away: its address stops working. Whether there was one.
pub fn remove(db: &Connection, address: &str) -> rusqlite::Result<bool> {
    Ok(db.execute("DELETE FROM check_badges WHERE address = ?1", [address])? == 1)
}

/// Gives the badge a new address; the old one stops working. `Ok(false)`: the
/// check has no badge, or no random numbers.
pub fn new_address(db: &Connection, address: &str) -> rusqlite::Result<bool> {
    let Some(code) = new_code() else {
        return Ok(false);
    };
    Ok(db.execute(
        "UPDATE check_badges SET code = ?1 WHERE address = ?2",
        (code, address),
    )? == 1)
}

fn new_code() -> Option<String> {
    use base64::Engine;
    let bytes = crate::auth::random_bytes::<CODE_BYTES>().ok()?;
    Some(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes))
}

/// About how wide `text` is at `size` pixels in Verdana. The picture tells
/// the browser this width (`textLength`), so another font fits it too.
fn width(text: &str, size: u32) -> u32 {
    let thousandths: u32 = text
        .chars()
        .map(|c| match c {
            'i' | 'j' | 'l' | 'I' | '\'' | '|' => 290,
            ' ' | '.' | ',' | ':' | ';' | 'f' | 't' | 'r' | '!' | '(' | ')' | '[' | ']' | '/'
            | '-' => 400,
            'm' | 'M' | 'w' | 'W' | '%' | '@' => 960,
            'A'..='Z' => 710,
            c if (c as u32) >= 0x2e80 => 1000,
            _ => 620,
        })
        .sum();
    (thousandths * size).div_ceil(1000).max(1)
}

/// The badge as an SVG picture.
pub fn svg(label: &str, value: &Value, shape: Shape) -> Markup {
    let (size, pad, height, radius) = match shape {
        Shape::Round => (11, 6, 20, 4),
        Shape::Square => (11, 6, 20, 0),
        Shape::Large => (14, 10, 30, 6),
    };
    let words = value.words.as_str();
    let (label_width, value_width) = (width(label, size), width(words, size));
    let left = label_width + pad * 2;
    let whole = left + value_width + pad * 2;
    let base = height / 2 + (size * 36).div_ceil(100);
    let said = format!("{label}: {words}");
    // The left side draws its own rounded corners: ids for a clip would clash
    // when a page holds several badges.
    let left_side = format!(
        "M{left} 0H{radius}A{radius} {radius} 0 0 0 0 {radius}V{low}\
         A{radius} {radius} 0 0 0 {radius} {height}H{left}Z",
        low = height - radius,
    );
    html! {
        svg xmlns="http://www.w3.org/2000/svg" width=(whole) height=(height)
            viewBox=(format!("0 0 {whole} {height}")) role="img" aria-label=(said) {
            title { (said) }
            rect width=(whole) height=(height) rx=(radius) fill=(value.tone.colour()) {}
            path d=(left_side) fill=(LEFT) {}
            g fill="#fff" font-family="Verdana,DejaVu Sans,sans-serif" font-size=(size) {
                text x=(pad) y=(base) textLength=(label_width) lengthAdjust="spacingAndGlyphs" { (label) }
                text x=(left + pad) y=(base) textLength=(value_width) lengthAdjust="spacingAndGlyphs" { (words) }
            }
        }
    }
}

/// The states the check's page explains: words on the left, what the badge
/// says, and which explanation goes under it.
pub fn examples() -> [(Shows, Value, Example); 7] {
    [
        (Shows::Status, Value::status(true), Example::Up),
        (Shows::Status, Value::status(false), Example::Down),
        (Shows::Status, Value::maintenance(), Example::Maintenance),
        (Shows::Uptime, Value::uptime(972, 1000), Example::UnderWarn),
        (Shows::Uptime, Value::uptime(881, 1000), Example::UnderBad),
        (Shows::Certificate, Value::certificate(9), Example::CertSoon),
        (Shows::Status, Value::unknown(), Example::Unknown),
    ]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Example {
    Up,
    Down,
    Maintenance,
    UnderWarn,
    UnderBad,
    CertSoon,
    Unknown,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn values_and_their_colours() {
        assert_eq!(Value::unknown().words, "?");
        assert_eq!(Value::uptime(0, 0), Value::unknown());
        assert_eq!(Value::uptime(100, 100).tone, Tone::Good);
        assert_eq!(Value::uptime(99, 100).tone, Tone::Good);
        assert_eq!(Value::uptime(98, 100).tone, Tone::Warn);
        assert_eq!(Value::uptime(95, 100).tone, Tone::Warn);
        assert_eq!(Value::uptime(94, 100).tone, Tone::Bad);
        assert_eq!(Value::certificate(-1).tone, Tone::Bad);
        assert_eq!(Value::certificate(1).words, "1 day");
        assert_eq!(Value::certificate(13).tone, Tone::Warn);
        assert_eq!(Value::certificate(14).tone, Tone::Good);
    }

    #[test]
    fn only_offered_choices_are_taken() {
        let parsed = Badge::parse("uptime", "7", "  My site ", "large").unwrap();
        assert_eq!((parsed.days, parsed.label.as_str()), (7, "My site"));
        assert_eq!(
            Badge::parse("certificate", "30", " ", "round")
                .unwrap()
                .label,
            "certificate"
        );
        assert!(Badge::parse("address", "7", "x", "round").is_none());
        assert!(Badge::parse("uptime", "8", "x", "round").is_none());
        assert!(Badge::parse("uptime", "7", "x", "star").is_none());
        assert!(Badge::parse("uptime", "7", &"x".repeat(31), "round").is_none());
        assert!(Badge::parse("uptime", "7", "a\nb", "round").is_none());
    }

    #[test]
    fn words_typed_in_cannot_become_markup() {
        let drawn = svg("<script>\"&", &Value::status(true), Shape::Round).into_string();
        assert!(!drawn.contains("<script>"), "{drawn}");
        assert!(drawn.contains("&lt;script&gt;&quot;&amp;"), "{drawn}");
        let (markdown, html) = lines("https://example.com/badge/a.svg", "a]\"<b");
        assert_eq!(markdown, "![a\\]\"<b](https://example.com/badge/a.svg)");
        assert!(html.ends_with("alt=\"a]&quot;&lt;b\">"), "{html}");
    }

    #[test]
    fn an_address_that_is_no_badge_draws_nothing() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        for file in ["", ".svg", "abc.svg", "k7Qm2xT9vLw4", "k7Qm2xT9vLw4.svg"] {
            assert_eq!(drawn(&db, file, 0).unwrap(), None, "{file}");
        }
    }
}

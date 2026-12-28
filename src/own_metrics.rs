//! Bottleship's own `/metrics` (step 49f, `f139`), for people who keep
//! Prometheus anyway.
//!
//! Prometheus's text format, behind a scrape token: `Authorization: Bearer
//! bsm_…`, made by an admin on Settings, Status checks and shown once (only its
//! SHA-256 is kept, as for program tokens). A scrape token can do one
//! thing: read these numbers. Not a program token, and no capability: it
//! reaches nothing else.
//!
//! What it says is Bottleship's own state, by the names an admin gave:
//! the version, each uptime monitor's state and last answer time, each
//! heartbeat's lateness, and alerts waiting to be sent. Never an address,
//! an account or anything a member did.

use rusqlite::{Connection, OptionalExtension};
use sha2::Digest;

/// A check as the metrics show it: name, up, last answer in ms, paused.
type OwnMonitor = (String, Option<bool>, Option<i64>, bool);

/// How a scrape token starts.
pub const PREFIX: &str = "bsm_";
/// The address Prometheus asks.
pub const PATH: &str = "/metrics";
/// The answer's type (Prometheus text format 0.0.4).
pub const CONTENT_TYPE: &str = "text/plain; version=0.0.4; charset=utf-8";
/// Never kept by a cache on the way.
pub const CACHE: &str = "no-store";
/// What the activity log calls these.
pub const LOG_SUBJECT: &str = "metrics token";
/// The most scrape tokens kept, and the longest name.
pub const MOST: i64 = 20;
pub const MOST_NAME_CHARS: usize = 100;

/// One scrape token, as the admin's list shows it (never its secret).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScrapeToken {
    pub id: i64,
    pub name: String,
    pub made_at: i64,
    pub last_used_at: Option<i64>,
}

/// Why a token couldn't be made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    Name,
    NameTaken,
    TooMany,
    NoRandom,
}

fn hash(secret: &str) -> Vec<u8> {
    sha2::Sha256::digest(secret.as_bytes()).to_vec()
}

/// Makes a scrape token and gives its secret, shown once.
pub fn make(db: &Connection, name: &str, now: i64) -> rusqlite::Result<Result<String, Refused>> {
    let name = name.trim();
    if name.is_empty()
        || name.chars().count() > MOST_NAME_CHARS
        || name.chars().any(char::is_control)
    {
        return Ok(Err(Refused::Name));
    }
    let count: i64 = db.query_row("SELECT count(*) FROM scrape_tokens", [], |row| row.get(0))?;
    if count >= MOST {
        return Ok(Err(Refused::TooMany));
    }
    let taken: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM scrape_tokens WHERE name = ?1)",
        [name],
        |row| row.get(0),
    )?;
    if taken {
        return Ok(Err(Refused::NameTaken));
    }
    let Ok(bytes) = crate::auth::random_bytes::<32>() else {
        return Ok(Err(Refused::NoRandom));
    };
    let secret = {
        use base64::Engine;
        [
            PREFIX,
            &base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes),
        ]
        .concat()
    };
    db.execute(
        "INSERT INTO scrape_tokens (name, secret_hash, made_at) VALUES (?1, ?2, ?3)",
        (name, hash(&secret), now),
    )?;
    Ok(Ok(secret))
}

/// The token in `Authorization: Bearer bsm_…`, if it is one.
pub fn from_headers(headers: &axum::http::HeaderMap) -> Option<String> {
    let value = headers
        .get(axum::http::header::AUTHORIZATION)?
        .to_str()
        .ok()?;
    let (scheme, token) = value.trim().split_once(' ')?;
    let token = token.trim();
    (scheme.eq_ignore_ascii_case("bearer")
        && token.starts_with(PREFIX)
        && token.len() <= 100
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
    .then(|| token.to_string())
}

/// Whether `secret` is a scrape token; marks it used.
pub fn check(db: &Connection, secret: &str, now: i64) -> rusqlite::Result<bool> {
    let found: Option<i64> = db
        .query_row(
            "SELECT id FROM scrape_tokens WHERE secret_hash = ?1",
            [hash(secret)],
            |row| row.get(0),
        )
        .optional()?;
    let Some(id) = found else {
        return Ok(false);
    };
    db.execute(
        "UPDATE scrape_tokens SET last_used_at = ?2 WHERE id = ?1",
        (id, now),
    )?;
    Ok(true)
}

/// Every scrape token, by name.
pub fn list(db: &Connection) -> rusqlite::Result<Vec<ScrapeToken>> {
    db.prepare("SELECT id, name, made_at, last_used_at FROM scrape_tokens ORDER BY name")?
        .query_map([], |row| {
            Ok(ScrapeToken {
                id: row.get(0)?,
                name: row.get(1)?,
                made_at: row.get(2)?,
                last_used_at: row.get(3)?,
            })
        })?
        .collect()
}

/// Removes one; it stops working. Its name, if it was there.
pub fn remove(db: &Connection, id: i64) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "DELETE FROM scrape_tokens WHERE id = ?1 RETURNING name",
        [id],
        |row| row.get(0),
    )
    .optional()
}

/// A label value as Prometheus reads it: `\`, `"` and line breaks escaped.
pub fn label(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

fn family(out: &mut String, name: &str, kind: &str, help: &str) {
    out.push_str(&format!("# HELP {name} {help}\n# TYPE {name} {kind}\n"));
}

/// Everything `/metrics` says, as Prometheus text.
pub fn render(db: &Connection) -> rusqlite::Result<String> {
    let mut out = String::new();
    family(
        &mut out,
        "bottleship_build_info",
        "gauge",
        "Bottleship's version.",
    );
    out.push_str(&format!(
        "bottleship_build_info{{version=\"{}\"}} 1\n",
        label(crate::VERSION)
    ));

    // Without the checks no list shows.
    let hidden = crate::uptime::removed::hidden(db)?;
    let monitors: Vec<OwnMonitor> = db
        .prepare(
            "SELECT name, up, last_ms, skip, address FROM monitors
              ORDER BY name COLLATE NOCASE, address",
        )?
        .query_map([], |row| {
            let address: String = row.get(4)?;
            Ok((
                (row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?),
                address,
            ))
        })?
        .filter_map(|row| match row {
            Ok((monitor, address)) => (!hidden.contains(&address)).then_some(Ok(monitor)),
            Err(error) => Some(Err(error)),
        })
        .collect::<rusqlite::Result<_>>()?;
    let checked: Vec<_> = monitors.iter().filter(|(.., skip)| !skip).collect();
    family(
        &mut out,
        "bottleship_monitor_up",
        "gauge",
        "Whether an uptime monitor is up (1) or down (0); left out before its first check.",
    );
    for (name, up, ..) in &checked {
        if let Some(up) = up {
            out.push_str(&format!(
                "bottleship_monitor_up{{monitor=\"{}\"}} {}\n",
                label(name),
                i64::from(*up)
            ));
        }
    }
    family(
        &mut out,
        "bottleship_monitor_response_seconds",
        "gauge",
        "How long an uptime monitor's last answer took.",
    );
    for (name, _, ms, _) in &checked {
        if let Some(ms) = ms {
            out.push_str(&format!(
                "bottleship_monitor_response_seconds{{monitor=\"{}\"}} {}\n",
                label(name),
                *ms as f64 / 1000.0
            ));
        }
    }

    family(
        &mut out,
        "bottleship_heartbeat_late",
        "gauge",
        "Whether a heartbeat is late (1) or on time (0).",
    );
    for beat in crate::uptime::heartbeats::list(db)? {
        out.push_str(&format!(
            "bottleship_heartbeat_late{{heartbeat=\"{}\"}} {}\n",
            label(&beat.name),
            i64::from(beat.late)
        ));
    }

    let waiting: i64 = db.query_row("SELECT count(*) FROM event_outbox", [], |row| row.get(0))?;
    family(
        &mut out,
        "bottleship_alerts_waiting",
        "gauge",
        "Alerts recorded and not yet sent.",
    );
    out.push_str(&format!("bottleship_alerts_waiting {waiting}\n"));
    Ok(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn db() -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        db
    }

    #[test]
    fn a_token_works_until_removed_and_only_its_hash_is_kept() {
        let db = db();
        let secret = make(&db, "Prometheus", 1).unwrap().unwrap();
        assert!(secret.starts_with(PREFIX));
        assert!(check(&db, &secret, 5).unwrap());
        assert_eq!(list(&db).unwrap()[0].last_used_at, Some(5));
        for wrong in ["", "bsm_", "bsm_nope", &secret[..secret.len() - 1]] {
            assert!(!check(&db, wrong, 6).unwrap(), "{wrong:?}");
        }
        let kept: Vec<u8> = db
            .query_row("SELECT secret_hash FROM scrape_tokens", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(kept, hash(&secret));
        assert_eq!(make(&db, "Prometheus", 2).unwrap(), Err(Refused::NameTaken));
        assert_eq!(make(&db, " ", 2).unwrap(), Err(Refused::Name));
        let id = list(&db).unwrap()[0].id;
        assert_eq!(remove(&db, id).unwrap().as_deref(), Some("Prometheus"));
        assert!(!check(&db, &secret, 7).unwrap());
    }

    #[test]
    fn only_a_bearer_scrape_token_is_read_from_the_headers() {
        let mut headers = axum::http::HeaderMap::new();
        assert_eq!(from_headers(&headers), None);
        for (value, found) in [
            ("Bearer bsm_abc-_1", Some("bsm_abc-_1")),
            ("bearer  bsm_abc ", Some("bsm_abc")),
            ("Bearer bst_abc", None),
            ("Basic bsm_abc", None),
            ("Bearer bsm_a\"b", None),
        ] {
            headers.insert(
                axum::http::header::AUTHORIZATION,
                axum::http::HeaderValue::from_str(value).unwrap(),
            );
            assert_eq!(from_headers(&headers).as_deref(), found, "{value}");
        }
    }

    #[test]
    fn metrics_say_bottleships_state_by_name_and_never_an_address() {
        let db = db();
        let target = |address: &str, name: &str| crate::uptime::Target {
            address: address.into(),
            name: name.into(),
            trusted: None,
            health: None,
            timing: Default::default(),
            exact: false,
            login: None,
        };
        crate::uptime::record(
            &db,
            &[
                (
                    target("http://jellyfin:8096", "Jelly\"fin\n"),
                    true,
                    Some(250),
                ),
                (target("http://nas:5000", "NAS"), false, None),
            ],
            100,
        )
        .unwrap();
        crate::uptime::heartbeats::make(&db, "Backup", 3600, 0, Default::default(), 0)
            .unwrap()
            .unwrap();
        crate::uptime::heartbeats::check(&db, 10_000).unwrap();
        let text = render(&db).unwrap();
        assert!(
            text.contains("bottleship_monitor_up{monitor=\"Jelly\\\"fin\\n\"} 1\n"),
            "{text}"
        );
        assert!(
            text.contains(
                "bottleship_monitor_response_seconds{monitor=\"Jelly\\\"fin\\n\"} 0.25\n"
            )
        );
        // One miss isn't down yet: NAS has no state, so no line.
        assert!(!text.contains("monitor=\"NAS\"} 0"));
        assert!(text.contains("bottleship_heartbeat_late{heartbeat=\"Backup\"} 1\n"));
        assert!(text.contains("bottleship_alerts_waiting 1\n"));
        assert!(!text.contains("jellyfin:8096") && !text.contains("nas:5000"));
        // Every line is a comment or `name{labels} value`.
        for line in text.lines() {
            assert!(
                line.starts_with("# ") || line.starts_with("bottleship_"),
                "{line}"
            );
        }
    }
}

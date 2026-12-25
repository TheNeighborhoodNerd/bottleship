//! Health pages for uptime checks (issue #60, `f146`).
//!
//! An uptime check normally asks an address for its front page and counts
//! any answer below 500 as up. Some apps have a page that says how they
//! really are (Grimoire's `/health`, Logchef's `/api/v1/health`, HealthLog's
//! `/api/health`, which says `ok` or `degraded`). A check can ask that page
//! instead: then only a success (200 to 299) counts as up, and if a word is
//! wanted (`ok`), the answer must hold it on its own.
//!
//! Decided by Claude, 2026-11-20, because the issue asks for both and they
//! fit different places: the page an app *offers* is a fact about the app,
//! so a built-in integration names it in an optional `health` field (data,
//! checked as strictly as an action's path); the page a check *asks* is an
//! uptime choice, kept on the monitor and changed on Settings, Status checks. An
//! admin's choice always wins over the integration's.
//!
//! The page is on the monitor's own address (its scheme, machine, port and
//! path prefix): the path rules are an integration's (starts with `/`, not
//! `//`, no `..`, no `%`, no host), and nothing is sent with it, never a
//! connection's key.

use rusqlite::{Connection, OptionalExtension};

pub use crate::integrations::Health;

/// The longest wanted word.
pub const MOST_EXPECT_CHARS: usize = 64;
/// The most of a health page read when a word is wanted; a bigger answer
/// counts as down (a health page is a few words).
pub const MOST_BODY_BYTES: usize = 16 * 1024;

/// Why a health page wasn't saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// Not a plain path on the app's own address.
    Path,
    /// Not a plain word.
    Expect,
    /// A word with no page to look for it on.
    ExpectWithoutPath,
    /// A TCP or DNS check, which asks no page.
    NotWeb,
}

/// A path on the monitor's own address, by an integration's rules
/// (an action's path: no placeholders).
pub fn path_ok(path: &str) -> bool {
    crate::integrations::plain_path_ok(path)
}

/// A wanted word: letters, digits, `-`, `_`, `.` or `:`, up to
/// [`MOST_EXPECT_CHARS`].
pub fn expect_ok(word: &str) -> bool {
    !word.is_empty()
        && word.len() <= MOST_EXPECT_CHARS
        && word
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b':'))
}

/// The most of a JSON answer read when a value in it is wanted.
pub const MOST_JSON_BYTES: usize = 256 * 1024;
/// The longest JSON path and wanted value.
pub const MOST_JSON_PATH_CHARS: usize = 100;
pub const MOST_JSON_VALUE_CHARS: usize = 200;

/// The steps of a JSON path: `data.state`, `items.0.ok`, `items[0].ok` and
/// `$.data.state` all read as steps of letters, digits, `-` and `_`.
fn json_steps(path: &str) -> Option<Vec<String>> {
    let path = path.strip_prefix('$').unwrap_or(path);
    let path = path.strip_prefix('.').unwrap_or(path);
    let flat = path.replace('[', ".").replace(']', "");
    let steps: Vec<String> = flat.split('.').map(str::to_string).collect();
    steps
        .iter()
        .all(|step| {
            !step.is_empty()
                && step
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        })
        .then_some(steps)
}

/// A JSON rule an admin typed: both empty (not asked), or a readable path
/// and a plain wanted value (no control characters, not too long).
pub fn json_rule_ok(path: &str, value: &str) -> bool {
    match (path.is_empty(), value.is_empty()) {
        (true, true) => true,
        (false, false) => {
            path.chars().count() <= MOST_JSON_PATH_CHARS
                && json_steps(path).is_some()
                && value.chars().count() <= MOST_JSON_VALUE_CHARS
                && !value.chars().any(char::is_control)
        }
        _ => false,
    }
}

/// Whether the JSON answer holds `wanted` at `path`: text as it is, a number,
/// `true`, `false` or `null` as they are written. An object or a list there,
/// a missing step or an answer that isn't JSON is no.
pub fn json_holds(body: &[u8], path: &str, wanted: &str) -> bool {
    let Some(steps) = json_steps(path) else {
        return false;
    };
    let Ok(mut here) = serde_json::from_slice::<serde_json::Value>(body) else {
        return false;
    };
    for step in steps {
        here = match here {
            serde_json::Value::Object(mut map) => match map.remove(&step) {
                Some(next) => next,
                None => return false,
            },
            serde_json::Value::Array(mut list) => match step.parse::<usize>() {
                Ok(at) if at < list.len() => list.swap_remove(at),
                _ => return false,
            },
            _ => return false,
        };
    }
    match here {
        serde_json::Value::String(text) => text == wanted,
        serde_json::Value::Number(number) => number.to_string() == wanted,
        serde_json::Value::Bool(flag) => flag.to_string() == wanted,
        serde_json::Value::Null => wanted == "null",
        _ => false,
    }
}

/// An integration's (or an admin's) health page, checked.
pub fn health_ok(health: &Health) -> bool {
    path_ok(&health.path)
        && health.or_path.as_deref().is_none_or(path_ok)
        && health.expect.as_deref().is_none_or(expect_ok)
}

/// Whether `body` holds `word` on its own, ignoring case: `ok` is found in
/// `ok`, `{"status":"ok"}` and `OK\n`, not in `token` or `not-ok`.
pub fn holds_word(body: &[u8], word: &str) -> bool {
    let word = word.as_bytes();
    if word.is_empty() {
        return false;
    }
    let part_of_word = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_');
    body.windows(word.len()).enumerate().any(|(at, window)| {
        window.eq_ignore_ascii_case(word)
            && at
                .checked_sub(1)
                .and_then(|before| body.get(before))
                .is_none_or(|byte| !part_of_word(*byte))
            && body
                .get(at + word.len())
                .is_none_or(|byte| !part_of_word(*byte))
    })
}

/// Up, for a health page: a success, and the word if one is wanted (a
/// HealthLog saying `degraded`, with 503 or even 200, is down).
pub fn answered(status: u16, body: Option<&[u8]>, expect: Option<&str>) -> bool {
    (200..300).contains(&status)
        && expect.is_none_or(|word| body.is_some_and(|body| holds_word(body, word)))
}

/// Each app connection's health page from its integration (one that is on
/// and names one), by the connection's address.
pub fn defaults(db: &Connection) -> rusqlite::Result<Vec<(String, Health)>> {
    let by_kind: Vec<(String, Health)> = crate::integrations::registry::available(db)?
        .into_iter()
        .filter(|item| item.on)
        .filter_map(|item| {
            let health = item.integration.health?;
            health_ok(&health).then_some((item.integration.key, health))
        })
        .collect();
    if by_kind.is_empty() {
        return Ok(Vec::new());
    }
    let connections: Vec<(String, String)> = db
        .prepare("SELECT address, kind FROM app_connections ORDER BY name")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(connections
        .into_iter()
        .filter_map(|(address, kind)| {
            by_kind
                .iter()
                .find(|(key, _)| *key == kind)
                .map(|(_, health)| (address, health.clone()))
        })
        .collect())
}

/// The page each monitor's check asks, by address: the admin's choice, else
/// its integration's. An address not listed asks the front page.
pub fn pages(db: &Connection) -> rusqlite::Result<Vec<(String, Health)>> {
    let mut found = chosen(db)?;
    for (address, health) in defaults(db)? {
        if !found.iter().any(|(chosen, _)| *chosen == address) {
            found.push((address, health));
        }
    }
    Ok(found)
}

/// The pages admins chose on Settings, Status checks, by address.
pub fn chosen(db: &Connection) -> rusqlite::Result<Vec<(String, Health)>> {
    Ok(db
        .prepare("SELECT address, path, expect FROM monitors WHERE path IS NOT NULL")?
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                Health {
                    path: row.get(1)?,
                    expect: row.get(2)?,
                    or_path: None,
                },
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        // Written by this module only; checked again, as data from disk.
        .filter(|(_, health)| health_ok(health))
        .collect())
}

/// How the activity log shows a choice: empty for "the usual", else the
/// path and the word.
fn shown(path: Option<&str>, expect: Option<&str>) -> String {
    match (path, expect) {
        (None, _) => String::new(),
        (Some(path), None) => path.to_string(),
        (Some(path), Some(word)) => format!("{path} (wants \"{word}\")"),
    }
}

/// The activity log's words for a changed choice: the monitor's name and
/// the page it now asks.
pub fn log_entry(name: &str, after: &str) -> String {
    format!("{name}: {after}")
}

/// Saves an admin's health page for one monitor: `path` and `expect` as
/// typed, both empty for the usual (the integration's page, else the front
/// page). Gives the change as the activity log shows it (`None`: nothing
/// changed, or no such monitor).
pub fn choose(
    db: &Connection,
    address: &str,
    path: &str,
    expect: &str,
) -> rusqlite::Result<Result<Option<(String, String)>, Refused>> {
    let (path, expect) = (path.trim(), expect.trim());
    let path = (!path.is_empty()).then_some(path);
    let expect = (!expect.is_empty()).then_some(expect);
    if let Some(path) = path {
        if crate::uptime::probes::Probe::parse(address).is_some() {
            return Ok(Err(Refused::NotWeb));
        }
        if !path_ok(path) {
            return Ok(Err(Refused::Path));
        }
    }
    match (path, expect) {
        (None, Some(_)) => return Ok(Err(Refused::ExpectWithoutPath)),
        (_, Some(word)) if !expect_ok(word) => return Ok(Err(Refused::Expect)),
        _ => {}
    }
    let before: Option<(Option<String>, Option<String>)> = db
        .query_row(
            "SELECT path, expect FROM monitors WHERE address = ?1",
            [address],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((was_path, was_expect)) = before else {
        return Ok(Ok(None));
    };
    if was_path.as_deref() == path && was_expect.as_deref() == expect {
        return Ok(Ok(None));
    }
    db.execute(
        "UPDATE monitors SET path = ?1, expect = ?2 WHERE address = ?3",
        (path, expect, address),
    )?;
    Ok(Ok(Some((
        shown(was_path.as_deref(), was_expect.as_deref()),
        shown(path, expect),
    ))))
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

    fn monitor(db: &Connection, address: &str) {
        db.execute(
            "INSERT INTO monitors (address, name, seen_at) VALUES (?1, 'App', 1)",
            [address],
        )
        .unwrap();
    }

    #[test]
    fn health_paths_follow_the_integration_rules() {
        for good in [
            "/health",
            "/api/v1/health",
            "/api/health",
            "/status?full=1&x=y",
        ] {
            assert!(path_ok(good), "{good}");
        }
        for bad in [
            "",
            "health",
            "//other-host/health",
            "/../admin",
            "/a/../b",
            "/a/..",
            "http://other/health",
            "https://other/health",
            "/%2e%2e/admin",
            "/health#x",
            "/he alth",
            "/health\r\nHost: x",
            "/{key}",
            "\\\\host",
        ] {
            assert!(!path_ok(bad), "{bad:?}");
        }
        assert!(!path_ok(&["/", &"a".repeat(600)].concat()), "too long");
        assert!(expect_ok("ok") && expect_ok("UP") && expect_ok("status:ok"));
        for bad in ["", "o k", "ok\"", "<b>", &"a".repeat(65)] {
            assert!(!expect_ok(bad), "{bad:?}");
        }
    }

    #[test]
    fn the_wanted_word_must_stand_on_its_own() {
        for body in [
            &b"ok"[..],
            b"OK\n",
            b"{\"status\":\"ok\"}",
            b"{\"status\": \"ok\", \"db\": true}",
            b"status=ok",
        ] {
            assert!(holds_word(body, "ok"), "{}", String::from_utf8_lossy(body));
        }
        for body in [
            &b"degraded"[..],
            b"{\"status\":\"degraded\"}",
            b"token",
            b"not-ok",
            b"ok_not",
            b"",
            b"o",
        ] {
            assert!(!holds_word(body, "ok"), "{}", String::from_utf8_lossy(body));
        }
    }

    #[test]
    fn a_degraded_healthlog_is_down() {
        // HealthLog's `/api/health`: `ok` (200), or `degraded` (503).
        assert!(answered(200, Some(b"{\"status\":\"ok\"}"), Some("ok")));
        assert!(answered(200, Some(b"ok"), Some("ok")));
        assert!(!answered(
            503,
            Some(b"{\"status\":\"degraded\"}"),
            Some("ok")
        ));
        assert!(!answered(503, Some(b"degraded"), None), "503 alone is down");
        assert!(
            !answered(200, Some(b"degraded"), Some("ok")),
            "the word, even with 200"
        );
        assert!(!answered(200, None, Some("ok")), "cut off or too big");
        assert!(answered(204, None, None));
        assert!(!answered(302, None, None), "a redirect to a sign-in page");
        assert!(!answered(404, None, None));
    }

    #[test]
    fn a_new_check_asks_its_integrations_health_page() {
        let db = db();
        for (name, kind, address) in [
            ("Grimoire", "grimoire", "http://grimoire:3210"),
            ("Logchef", "logchef", "http://logchef:8125"),
            ("Sonarr", "sonarr", "http://sonarr:8989"),
        ] {
            db.execute(
                "INSERT INTO app_connections (name, kind, address, created_at) VALUES (?1, ?2, ?3, 1)",
                (name, kind, address),
            )
            .unwrap();
        }
        let grimoire = Health {
            path: "/health".into(),
            expect: Some("ok".into()),
            or_path: None,
        };
        let logchef = Health {
            path: "/api/v1/health".into(),
            expect: None,
            or_path: None,
        };
        let found = pages(&db).unwrap();
        assert_eq!(
            found,
            [
                ("http://grimoire:3210".to_string(), grimoire.clone()),
                ("http://logchef:8125".to_string(), logchef)
            ]
        );
        // The targets carry it; a connection with none asks the front page.
        let targets = crate::uptime::targets(&db, false).unwrap();
        let health_of = |address: &str| {
            targets
                .iter()
                .find(|target| target.address == address)
                .unwrap()
                .health
                .clone()
        };
        assert_eq!(health_of("http://grimoire:3210"), Some(grimoire));
        assert_eq!(health_of("http://sonarr:8989"), None);
        // A switched-off integration names none.
        crate::integrations::registry::set_switch(&db, "grimoire", false, 2).unwrap();
        assert!(
            pages(&db)
                .unwrap()
                .iter()
                .all(|(address, _)| address != "http://grimoire:3210")
        );
    }

    #[test]
    fn an_admins_choice_wins_and_is_checked() {
        let db = db();
        db.execute(
            "INSERT INTO app_connections (name, kind, address, created_at)
             VALUES ('Grimoire', 'grimoire', 'http://grimoire:3210', 1)",
            [],
        )
        .unwrap();
        monitor(&db, "http://grimoire:3210");
        monitor(&db, "http://healthlog:3000");
        monitor(&db, "tcp://nas:22");
        assert_eq!(
            choose(&db, "http://healthlog:3000", "/api/health", "ok").unwrap(),
            Ok(Some((String::new(), "/api/health (wants \"ok\")".into())))
        );
        assert_eq!(
            choose(&db, "http://healthlog:3000", " /api/health ", " ok ").unwrap(),
            Ok(None),
            "nothing changed"
        );
        assert_eq!(
            choose(&db, "http://grimoire:3210", "/", "").unwrap(),
            Ok(Some((String::new(), "/".into())))
        );
        for (path, expect, why) in [
            ("/../x", "", Refused::Path),
            ("//evil/x", "", Refused::Path),
            ("http://evil/x", "", Refused::Path),
            ("/x", "a b", Refused::Expect),
            ("", "ok", Refused::ExpectWithoutPath),
        ] {
            assert_eq!(
                choose(&db, "http://healthlog:3000", path, expect).unwrap(),
                Err(why),
                "{path} {expect}"
            );
        }
        assert_eq!(
            choose(&db, "tcp://nas:22", "/x", "").unwrap(),
            Err(Refused::NotWeb)
        );
        assert_eq!(choose(&db, "http://gone:1", "/x", "").unwrap(), Ok(None));
        let found = pages(&db).unwrap();
        let page = |address: &str| {
            found
                .iter()
                .find(|(at, _)| at == address)
                .map(|(_, health)| health.clone())
        };
        assert_eq!(
            page("http://grimoire:3210"),
            Some(Health {
                path: "/".into(),
                expect: None,
                or_path: None,
            }),
            "the admin's choice over the integration's"
        );
        assert_eq!(
            page("http://healthlog:3000"),
            Some(Health {
                path: "/api/health".into(),
                expect: Some("ok".into()),
                or_path: None,
            })
        );
        // Back to the usual.
        assert_eq!(
            choose(&db, "http://grimoire:3210", "", "").unwrap(),
            Ok(Some(("/".into(), String::new())))
        );
        assert_eq!(
            page_of(&db, "http://grimoire:3210").map(|health| health.path),
            Some("/health".into())
        );
    }

    fn page_of(db: &Connection, address: &str) -> Option<Health> {
        pages(db)
            .unwrap()
            .into_iter()
            .find(|(at, _)| at == address)
            .map(|(_, health)| health)
    }

    /// A tiny web server giving each answer once, in turn.
    async fn serve(answers: Vec<&'static str>) -> u16 {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            for answer in answers {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut seen = [0u8; 2048];
                let _ = stream.read(&mut seen).await.unwrap();
                let asked = String::from_utf8_lossy(&seen);
                assert!(asked.starts_with("GET /app/api/health HTTP/1.1"), "{asked}");
                assert!(!asked.to_ascii_lowercase().contains("authorization"));
                stream.write_all(answer.as_bytes()).await.unwrap();
                stream.shutdown().await.unwrap();
            }
        });
        port
    }

    #[tokio::test]
    async fn a_check_asks_the_page_and_reads_the_word() {
        let port = serve(vec![
            "HTTP/1.1 200 OK\r\nContent-Length: 15\r\n\r\n{\"status\":\"ok\"}",
            "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 21\r\n\r\n{\"status\":\"degraded\"}",
            "HTTP/1.1 200 OK\r\nContent-Length: 8\r\n\r\ndegraded",
        ])
        .await;
        let target = crate::uptime::Target {
            address: format!("http://127.0.0.1:{port}/app"),
            name: "HealthLog".into(),
            trusted: None,
            health: Some(Health {
                path: "/api/health".into(),
                expect: Some("ok".into()),
                or_path: None,
            }),
            timing: Default::default(),
            exact: false,
            login: None,
        };
        let (up, ms) = crate::uptime::check(&target).await;
        assert!(up);
        assert!(ms.is_some());
        assert_eq!(crate::uptime::check(&target).await, (false, None));
        assert_eq!(crate::uptime::check(&target).await, (false, None));
    }

    #[test]
    fn a_value_inside_a_json_answer_is_found_by_its_path() {
        let body = br#"{"status":"ok","n":3,"up":true,"gone":null,"data":{"state":"running","items":[{"ok":true},{"ok":false}]},"list":[1,2]}"#;
        for (path, wanted) in [
            ("status", "ok"),
            ("$.status", "ok"),
            (".status", "ok"),
            ("n", "3"),
            ("up", "true"),
            ("gone", "null"),
            ("data.state", "running"),
            ("data.items.0.ok", "true"),
            ("data.items[1].ok", "false"),
            ("list.1", "2"),
        ] {
            assert!(json_holds(body, path, wanted), "{path} {wanted}");
        }
        for (path, wanted) in [
            ("status", "OK"),
            ("status", "fine"),
            ("n", "3.0"),
            ("data", "running"),
            ("data.items", "x"),
            ("data.items.2.ok", "true"),
            ("data.nope", "x"),
            ("status.deeper", "ok"),
            ("list.x", "1"),
            ("", "ok"),
            ("a..b", "ok"),
            ("a b", "ok"),
        ] {
            assert!(!json_holds(body, path, wanted), "{path} {wanted}");
        }
        assert!(!json_holds(b"not json", "status", "ok"));
        assert!(!json_holds(b"", "status", "ok"));
    }

    #[test]
    fn a_json_rule_is_both_parts_or_neither() {
        assert!(json_rule_ok("", ""));
        assert!(json_rule_ok("data.state", "running"));
        assert!(!json_rule_ok("data.state", ""));
        assert!(!json_rule_ok("", "running"));
        assert!(!json_rule_ok("data/state", "x"));
        assert!(!json_rule_ok(&"a".repeat(101), "x"));
        assert!(!json_rule_ok("a", &"x".repeat(201)));
        assert!(!json_rule_ok("a", "x\ny"));
    }
}

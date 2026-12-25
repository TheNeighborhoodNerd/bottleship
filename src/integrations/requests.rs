//! "Someone asked for a film or show" (0.0.6): new requests in a connected
//! Seerr, asked for every five minutes and only while a place takes the
//! alert. Read: who asked (their name there, never an email address) and the
//! title. Kept: the number of the newest request, nothing else.

use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;

use super::cameras::reach;
use super::{Body, Integration, ask, sign_in};
use crate::connections::Connections;
use crate::db::Db;
use crate::events::{self, EventKind};
use crate::widgets::Problem;
use crate::widgets::apps::Target;

/// The app connections that take requests.
const SEERR: &str = "seerr";
const EVERY: std::time::Duration = std::time::Duration::from_secs(5 * 60);
/// The newest ones, asked for at once.
const LIST: &str = "/api/v1/request?take=20&skip=0&sort=added";
/// More new ones than this are one message.
const ONE_EACH: usize = 3;
/// Asked for longer ago than this is no news (Bottleship was off, say).
const OLD_NEWS: i64 = 24 * 60 * 60;
const MOST_NAME: usize = 60;
const MOST_TITLE: usize = 90;

/// One request, before its title is known.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Request {
    id: i64,
    who: Option<String>,
    /// Where Seerr gives its title, and the field it is in.
    title_at: Option<(String, &'static str)>,
    at: Option<i64>,
}

fn plain(text: &str, most: usize) -> Option<String> {
    let text: String = text
        .chars()
        .filter(|c| !c.is_control())
        .take(most)
        .collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

fn requests(answer: &Value) -> Option<Vec<Request>> {
    let all = answer.get("results")?.as_array()?;
    Some(
        all.iter()
            .filter_map(|one| {
                let film = match one.get("type").and_then(Value::as_str) {
                    Some("movie") => Some(("/api/v1/movie/", "title")),
                    Some("tv") => Some(("/api/v1/tv/", "name")),
                    _ => None,
                };
                let number = one.pointer("/media/tmdbId").and_then(Value::as_u64);
                Some(Request {
                    id: one.get("id")?.as_i64()?,
                    // Seerr shows someone's email address when it has no
                    // name for them: that isn't sent on.
                    who: one
                        .pointer("/requestedBy/displayName")
                        .and_then(Value::as_str)
                        .filter(|name| !name.contains('@'))
                        .and_then(|name| plain(name, MOST_NAME)),
                    title_at: film.zip(number).map(|((path, field), number)| {
                        ([path, &number.to_string()].concat(), field)
                    }),
                    at: one.get("createdAt").and_then(super::template::moment),
                })
            })
            .collect(),
    )
}

/// "Sam asked for Paddington 2.": the whole message.
fn said(who: Option<&str>, title: Option<&str>) -> String {
    [
        who.unwrap_or("Someone"),
        " asked for ",
        title.unwrap_or("a film or show"),
        ".",
    ]
    .concat()
}

/// The new ones, oldest first, and the newest number to keep. The first look
/// at a Seerr only notes where it stands.
fn new_ones(all: Vec<Request>, seen: Option<i64>, now: i64) -> (Vec<Request>, Option<i64>) {
    let newest = all.iter().map(|one| one.id).max().or(seen).or(Some(0));
    let mut new: Vec<Request> = match seen {
        None => Vec::new(),
        Some(seen) => all
            .into_iter()
            .filter(|one| one.id > seen && one.at.is_none_or(|at| now - at <= OLD_NEWS))
            .collect(),
    };
    new.sort_by_key(|one| one.id);
    (new, newest.max(seen))
}

async fn get(
    integration: &Integration,
    target: &Target,
    key: &str,
    path: &str,
) -> Result<Value, Problem> {
    let session = sign_in(integration, target, key).await?;
    let headers: Vec<(&str, &str)> = session
        .headers
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    let answer = ask(target, "GET", path, &headers, Body::Nothing).await?;
    match answer.status {
        200..=299 => serde_json::from_str(&answer.body).map_err(|_| Problem::Unreadable),
        401 | 403 => Err(Problem::Refused),
        status => Err(Problem::Status(status)),
    }
}

/// Every Seerr connection and the newest request seen there; `None` when no
/// place takes the alert (what was seen is forgotten then, so ticking it
/// again doesn't bring old ones).
fn to_ask(db: &mut Connection) -> rusqlite::Result<Vec<(i64, Option<i64>)>> {
    if !crate::alerts::wanted(db, EventKind::MediaRequest)? {
        let any: Option<i64> = db
            .query_row(
                "SELECT connection_id FROM media_requests_seen LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional()?;
        if any.is_some() {
            db.execute("DELETE FROM media_requests_seen", [])?;
        }
        return Ok(Vec::new());
    }
    db.prepare(
        "SELECT c.id, s.newest FROM app_connections c
           LEFT JOIN media_requests_seen s ON s.connection_id = c.id
          WHERE c.kind = ?1 ORDER BY c.id",
    )?
    .query_map([SEERR], |row| Ok((row.get(0)?, row.get(1)?)))?
    .collect()
}

/// Asks one Seerr and tells what is new there.
async fn look(
    db: &Db,
    connections: &Connections,
    id: i64,
    seen: Option<i64>,
    now: i64,
) -> Result<(), Problem> {
    let (integration, target, key) = reach(db, connections, SEERR, id).await?;
    let answer = get(&integration, &target, &key, LIST).await?;
    let all = requests(&answer).ok_or(Problem::Unreadable)?;
    let (new, newest) = new_ones(all, seen, now);
    if newest == seen {
        return Ok(());
    }
    let mut lines = Vec::new();
    if new.len() > ONE_EACH {
        lines.push(format!("{} new requests for films and shows.", new.len()));
    } else {
        for one in new {
            let title = match &one.title_at {
                Some((path, field)) => get(&integration, &target, &key, path)
                    .await
                    .ok()
                    .and_then(|about| about.get(*field)?.as_str().map(str::to_string))
                    .and_then(|title| plain(&title, MOST_TITLE)),
                None => None,
            };
            lines.push(said(one.who.as_deref(), title.as_deref()));
        }
    }
    let noted = db
        .call(move |db| {
            let step = db.transaction()?;
            // The connection may have been removed meanwhile.
            let kept = step.execute(
                "INSERT INTO media_requests_seen (connection_id, newest)
                 SELECT id, ?2 FROM app_connections WHERE id = ?1
                 ON CONFLICT (connection_id) DO UPDATE SET newest = excluded.newest",
                (id, newest),
            )?;
            if kept == 1 {
                for line in &lines {
                    events::record(&step, EventKind::MediaRequest, line, now)?;
                }
            }
            step.commit()
        })
        .await;
    if let Err(error) = noted {
        eprintln!("Bottleship could not note a new request: {error}");
    }
    Ok(())
}

/// Looks for as long as Bottleship runs.
pub async fn keep_watching(db: Db, connections: Connections) {
    let mut every = tokio::time::interval(EVERY);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        let found = match db.call(to_ask).await {
            Ok(found) => found,
            Err(error) => {
                eprintln!("Bottleship could not look for new requests: {error}");
                continue;
            }
        };
        for (id, seen) in found {
            // One that doesn't answer: its uptime check says so.
            let _ = look(&db, &connections, id, seen, crate::web::now()).await;
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn answer() -> Value {
        serde_json::json!({
            "pageInfo": {"results": 3},
            "results": [
                {"id": 9, "type": "movie", "createdAt": "2026-11-11T18:04:09.000Z",
                 "media": {"tmdbId": 346648}, "requestedBy": {"displayName": "Sam"}},
                {"id": 8, "type": "tv", "createdAt": "2026-11-11T17:00:00.000Z",
                 "media": {"tmdbId": 1399}, "requestedBy": {"displayName": "robin@example.org"}},
                {"id": 7, "type": "movie", "createdAt": "2026-11-01T17:00:00.000Z",
                 "media": {"tmdbId": 1}, "requestedBy": {"displayName": "Kim"}},
            ],
        })
    }

    #[test]
    fn a_request_is_read_without_anyones_email() {
        let all = requests(&answer()).unwrap();
        assert_eq!(all[0].who.as_deref(), Some("Sam"));
        assert_eq!(
            all[0].title_at,
            Some(("/api/v1/movie/346648".to_string(), "title"))
        );
        assert_eq!(all[1].who, None, "an email address isn't sent on");
        assert_eq!(
            all[1].title_at,
            Some(("/api/v1/tv/1399".to_string(), "name"))
        );
        assert_eq!(
            said(Some("Sam"), Some("Paddington 2")),
            "Sam asked for Paddington 2."
        );
        assert_eq!(said(None, None), "Someone asked for a film or show.");
    }

    #[test]
    fn only_new_ones_are_told_and_never_at_the_first_look() {
        let now = 1_794_420_300;
        let all = || requests(&answer()).unwrap();
        assert_eq!(new_ones(all(), None, now), (Vec::new(), Some(9)));
        // Seven is new here, but ten days old.
        let (new, newest) = new_ones(all(), Some(6), now);
        assert_eq!(new.iter().map(|one| one.id).collect::<Vec<_>>(), [8, 9]);
        assert_eq!(newest, Some(9));
        assert_eq!(new_ones(all(), Some(9), now), (Vec::new(), Some(9)));
        // A Seerr with none yet: the first one ever is news.
        assert_eq!(new_ones(Vec::new(), None, now), (Vec::new(), Some(0)));
        assert_eq!(new_ones(Vec::new(), Some(9), now), (Vec::new(), Some(9)));
    }
}

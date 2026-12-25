//! Alerts for the zones of a Frigate connection (0.0.6): an admin picks
//! zones on the connection's page, and an alert says when Frigate detects
//! something in one. Only names are read (what was detected, the camera, the
//! zone): no picture, no recognised face or number plate, and nothing is
//! kept beyond the alert but the ids of what was already told.

use std::collections::{BTreeMap, HashMap, VecDeque};

use rusqlite::Connection;
use serde_json::Value;

use super::{Body, Integration, ask, sign_in};
use crate::connections::Connections;
use crate::db::Db;
use crate::events::{self, EventKind};
use crate::web::form::encode_value;
use crate::widgets::Problem;
use crate::widgets::apps::Target;

/// The app connections that have zones.
pub const FRIGATE: &str = "frigate";
/// What the activity log says was changed.
pub const CHANGED: &str = "camera zones";
/// How often Frigate is asked, in seconds.
const EVERY: u64 = 30;
/// How far back each question looks. Something can enter a zone long after
/// it was first seen.
const LOOK_BACK: i64 = 60 * 60;
/// What ended longer ago than this is no news (Bottleship was off, say).
const OLD_NEWS: i64 = 10 * 60;
/// The least time between two alerts for one zone.
const ZONE_WAIT: i64 = 5 * 60;
/// The most alerts an hour, for all zones together.
const PER_HOUR: usize = 10;
/// The most detections asked for at once.
const MOST_ASKED: usize = 100;
/// The most zones one connection may have picked.
pub const MOST_PICKED: usize = 50;
/// The longest name of a camera or zone.
const MOST_NAME: usize = 100;
/// How long a sign-in is used again. Frigate's own runs for a day, and each
/// new one costs it a slow password check.
const SESSION_FOR: i64 = 6 * 60 * 60;
/// How long to wait after a refused sign-in with the same key.
const REFUSED_WAIT: i64 = 30 * 60;

/// A camera's zone.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Zone {
    pub camera: String,
    pub zone: String,
}

impl Zone {
    /// As a tick box sends it. A camera's name has no `/`.
    pub fn value(&self) -> String {
        [&self.camera, "/", &self.zone].concat()
    }

    pub fn from_value(value: &str) -> Option<Self> {
        let (camera, zone) = value.split_once('/')?;
        (camera_ok(camera) && zone_ok(zone)).then(|| Self {
            camera: camera.to_string(),
            zone: zone.to_string(),
        })
    }
}

fn camera_ok(name: &str) -> bool {
    !name.is_empty() && name.len() <= MOST_NAME && !name.contains('/') && zone_ok(name)
}

/// Frigate reads a comma between two zones' names, so one in a name can't
/// be asked for.
fn zone_ok(name: &str) -> bool {
    !name.is_empty() && name.len() <= MOST_NAME && !name.contains([',']) && plain(name)
}

fn plain(text: &str) -> bool {
    !text.chars().any(char::is_control)
}

/// The zones Frigate has, from its settings. Nothing else of them is kept.
fn zones_in(settings: &Value) -> Option<Vec<Zone>> {
    let cameras = settings.get("cameras")?.as_object()?;
    let mut found: Vec<Zone> = cameras
        .iter()
        .filter(|(camera, _)| camera_ok(camera))
        .flat_map(|(camera, one)| {
            one.get("zones")
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
                .filter(|(zone, _)| zone_ok(zone))
                .map(|(zone, _)| Zone {
                    camera: camera.clone(),
                    zone: zone.clone(),
                })
        })
        .collect();
    found.sort();
    Some(found)
}

/// One thing Frigate detected.
#[derive(Debug, Clone, PartialEq)]
struct Sighting {
    id: String,
    label: String,
    camera: String,
    zones: Vec<String>,
    ended: Option<i64>,
}

fn sightings(answer: &Value) -> Option<Vec<Sighting>> {
    let text = |one: &Value, field: &str| {
        one.get(field)
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty() && text.len() <= MOST_NAME && plain(text))
            .map(str::to_string)
    };
    Some(
        answer
            .as_array()?
            .iter()
            .take(MOST_ASKED)
            .filter_map(|one| {
                Some(Sighting {
                    id: text(one, "id")?,
                    label: text(one, "label")?,
                    camera: text(one, "camera")?,
                    zones: one
                        .get("zones")?
                        .as_array()?
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect(),
                    ended: one.get("end_time").and_then(super::template::moment),
                })
            })
            .collect(),
    )
}

/// A zone someone picked, as kept.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Picked {
    zone: Zone,
    seen: Option<Vec<String>>,
    told_at: Option<i64>,
}

/// What a zone's new sightings come to: the ids to keep, and what to tell.
fn judge(picked: &Picked, all: &[Sighting], now: i64) -> (Vec<String>, Vec<String>) {
    let here: Vec<&Sighting> = all
        .iter()
        .filter(|one| one.camera == picked.zone.camera && one.zones.contains(&picked.zone.zone))
        .collect();
    let mut labels: Vec<String> = Vec::new();
    let waits = picked
        .told_at
        .is_some_and(|told| (0..ZONE_WAIT).contains(&(now - told)));
    if let (Some(seen), false) = (&picked.seen, waits) {
        for one in &here {
            let recent = one.ended.is_none_or(|ended| now - ended <= OLD_NEWS);
            if recent && !seen.contains(&one.id) && !labels.contains(&one.label) {
                labels.push(one.label.clone());
            }
        }
    }
    (here.into_iter().map(|one| one.id.clone()).collect(), labels)
}

/// `Person, cat in gate (driveway)`.
fn words(zone: &Zone, labels: &[String]) -> String {
    let what = labels.join(", ").replace('_', " ");
    let mut letters = what.chars();
    let what: String = letters
        .next()
        .into_iter()
        .flat_map(char::to_uppercase)
        .chain(letters)
        .take(80)
        .collect();
    [&what, " in ", &zone.zone, " (", &zone.camera, ")"].concat()
}

/// The zones picked on a connection.
pub fn picked(db: &Connection, connection: i64) -> rusqlite::Result<Vec<Zone>> {
    Ok(rows(db, connection)?
        .into_iter()
        .map(|one| one.zone)
        .collect())
}

fn rows(db: &Connection, connection: i64) -> rusqlite::Result<Vec<Picked>> {
    db.prepare(
        "SELECT camera, zone, seen, told_at FROM camera_zones
          WHERE connection_id = ?1 ORDER BY camera, zone",
    )?
    .query_map([connection], |row| {
        Ok(Picked {
            zone: Zone {
                camera: row.get(0)?,
                zone: row.get(1)?,
            },
            seen: row
                .get::<_, Option<String>>(2)?
                .and_then(|kept| serde_json::from_str(&kept).ok()),
            told_at: row.get(3)?,
        })
    })?
    .collect()
}

/// Every Frigate connection with zones picked, by name: its id, its name and
/// how many.
pub fn watched(db: &Connection) -> rusqlite::Result<Vec<(i64, String, i64)>> {
    db.prepare(
        "SELECT c.id, c.name, COUNT(*) FROM camera_zones z
           JOIN app_connections c ON c.id = z.connection_id
          WHERE c.kind = ?1 GROUP BY c.id ORDER BY c.name COLLATE NOCASE, c.id",
    )?
    .query_map([FRIGATE], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
    .collect()
}

/// Keeps exactly these zones picked. One that stays keeps what it told.
/// Gives whether anything changed.
pub fn pick(db: &Connection, connection: i64, zones: &[Zone]) -> rusqlite::Result<bool> {
    let before = picked(db, connection)?;
    let mut changed = false;
    for gone in before.iter().filter(|one| !zones.contains(one)) {
        db.execute(
            "DELETE FROM camera_zones WHERE connection_id = ?1 AND camera = ?2 AND zone = ?3",
            (connection, &gone.camera, &gone.zone),
        )?;
        changed = true;
    }
    for new in zones
        .iter()
        .take(MOST_PICKED)
        .filter(|one| !before.contains(one))
    {
        db.execute(
            "INSERT OR IGNORE INTO camera_zones (connection_id, camera, zone) VALUES (?1, ?2, ?3)",
            (connection, &new.camera, &new.zone),
        )?;
        changed = true;
    }
    Ok(changed)
}

/// Judges an answer against each picked zone, keeps what was seen and
/// records the alerts. `hour`: when the last ones were told.
fn note(
    db: &Connection,
    connection: i64,
    all: &[Sighting],
    hour: &mut VecDeque<i64>,
    now: i64,
) -> rusqlite::Result<()> {
    hour.retain(|told| (0..60 * 60).contains(&(now - told)));
    for one in rows(db, connection)? {
        let (seen, labels) = judge(&one, all, now);
        let tell = !labels.is_empty() && hour.len() < PER_HOUR;
        // Nothing new is nothing written: this runs twice a minute.
        if !tell && one.seen.as_ref() == Some(&seen) {
            continue;
        }
        db.execute(
            "UPDATE camera_zones SET seen = ?4, told_at = ?5
              WHERE connection_id = ?1 AND camera = ?2 AND zone = ?3",
            (
                connection,
                &one.zone.camera,
                &one.zone.zone,
                serde_json::json!(seen).to_string(),
                if tell { Some(now) } else { one.told_at },
            ),
        )?;
        if tell {
            hour.push_back(now);
            let mut subject = words(&one.zone, &labels);
            if hour.len() == PER_HOUR {
                subject.push_str(LAST_THIS_HOUR);
            }
            events::record(db, EventKind::CameraZone, &subject, now)?;
        }
    }
    Ok(())
}

const LAST_THIS_HOUR: &str = ". That is the 10th this hour: more are not told until it is over.";

/// A sign-in used again, for the address and key it was made with.
struct Kept {
    address: String,
    key: String,
    headers: Vec<(String, String)>,
    at: i64,
}

/// Asks Frigate for one answer, signing in only when it must.
async fn get(
    integration: &Integration,
    target: &Target,
    key: &str,
    path: &str,
    kept: &mut Option<Kept>,
    now: i64,
) -> Result<Value, Problem> {
    let address = target.address.to_string();
    let mut again = kept.as_ref().is_some_and(|kept| {
        kept.address == address && kept.key == key && (0..SESSION_FOR).contains(&(now - kept.at))
    });
    loop {
        if !again {
            let session = sign_in(integration, target, key).await?;
            *kept = Some(Kept {
                address: address.clone(),
                key: key.to_string(),
                headers: session.headers,
                at: now,
            });
        }
        let headers: Vec<(&str, &str)> = kept
            .iter()
            .flat_map(|kept| &kept.headers)
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        let answer = ask(target, "GET", path, &headers, Body::Nothing).await?;
        match answer.status {
            200..=299 => {
                return serde_json::from_str(&answer.body).map_err(|_| Problem::Unreadable);
            }
            // The kept sign-in ran out: once more with a new one.
            401 | 403 if again => again = false,
            401 | 403 if key.is_empty() => return Err(Problem::NoKey),
            401 | 403 => return Err(Problem::Refused),
            status => return Err(Problem::Status(status)),
        }
    }
}

/// How to ask a connection, if its kind is switched on.
type Reachable = (Integration, Target, String);

pub(super) async fn reach(
    db: &Db,
    connections: &Connections,
    kind: &'static str,
    id: i64,
) -> Result<Reachable, Problem> {
    let unreadable = |error: String| {
        eprintln!("bottleship: a {kind} connection couldn't be read: {error}");
        Problem::Unreadable
    };
    let integration = db
        .read(move |db| super::registry::find(db, kind))
        .await
        .map_err(|error| unreadable(error.to_string()))?
        .ok_or(Problem::Unreadable)?;
    let (target, key) = connections
        .target(id)
        .await
        .map_err(|error| unreadable(error.to_string()))?
        .ok_or(Problem::Unreadable)?;
    let key = key.map_err(|()| Problem::NoKey)?.unwrap_or_default();
    Ok((integration, target, key))
}

/// The zones a connection's Frigate has now.
pub async fn offered(
    db: &Db,
    connections: &Connections,
    id: i64,
    now: i64,
) -> Result<Vec<Zone>, Problem> {
    let (integration, target, key) = reach(db, connections, FRIGATE, id).await?;
    let settings = get(&integration, &target, &key, "/api/config", &mut None, now).await?;
    zones_in(&settings).ok_or(Problem::Unreadable)
}

/// What is asked for the zones picked: each once.
fn question(picked: &[Zone], now: i64) -> String {
    let names: BTreeMap<&str, ()> = picked.iter().map(|one| (one.zone.as_str(), ())).collect();
    let names: Vec<String> = names.keys().map(|name| encode_value(name)).collect();
    [
        "/api/events?include_thumbnails=0&limit=",
        &MOST_ASKED.to_string(),
        "&after=",
        &(now - LOOK_BACK).to_string(),
        "&zones=",
        &names.join(","),
    ]
    .concat()
}

/// Watches the picked zones for as long as Bottleship runs. Without any,
/// nothing is asked.
pub async fn keep_watching(db: Db, connections: Connections) {
    let mut every = tokio::time::interval(std::time::Duration::from_secs(EVERY));
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut signed_in: HashMap<i64, Option<Kept>> = HashMap::new();
    // Who refused which key, and when: a wrong password isn't tried on.
    let mut refused: HashMap<i64, (String, i64)> = HashMap::new();
    let mut hour: VecDeque<i64> = VecDeque::new();
    loop {
        every.tick().await;
        let watched = db
            .read(|db| {
                db.prepare(
                    "SELECT DISTINCT z.connection_id FROM camera_zones z
                       JOIN app_connections c ON c.id = z.connection_id
                      WHERE c.kind = ?1 ORDER BY z.connection_id",
                )?
                .query_map([FRIGATE], |row| row.get(0))?
                .collect::<rusqlite::Result<Vec<i64>>>()
            })
            .await;
        let watched = match watched {
            Ok(watched) => watched,
            Err(error) => {
                eprintln!("bottleship: the camera zones couldn't be read: {error}");
                continue;
            }
        };
        signed_in.retain(|id, _| watched.contains(id));
        refused.retain(|id, _| watched.contains(id));
        for id in watched {
            let now = crate::web::now();
            let Ok((integration, target, key)) = reach(&db, &connections, FRIGATE, id).await else {
                continue;
            };
            if refused
                .get(&id)
                .is_some_and(|(was, at)| *was == key && (0..REFUSED_WAIT).contains(&(now - at)))
            {
                continue;
            }
            let Ok(zones) = db.read(move |db| picked(db, id)).await else {
                continue;
            };
            let kept = signed_in.entry(id).or_default();
            let asked = get(
                &integration,
                &target,
                &key,
                &question(&zones, now),
                kept,
                now,
            )
            .await;
            match asked.map(|answer| sightings(&answer)) {
                Ok(Some(all)) => {
                    refused.remove(&id);
                    let mut told = hour.clone();
                    let noted = db
                        .call(move |db| {
                            let transaction = db.transaction()?;
                            note(&transaction, id, &all, &mut told, now)?;
                            transaction.commit()?;
                            Ok(told)
                        })
                        .await;
                    match noted {
                        Ok(told) => hour = told,
                        Err(error) => {
                            eprintln!("bottleship: a camera zone couldn't be noted: {error}");
                        }
                    }
                }
                Err(Problem::Refused) => {
                    refused.insert(id, (key, now));
                }
                // Its uptime check says that it is down.
                Ok(None) | Err(_) => {}
            }
        }
    }
}

#[cfg(test)]
#[path = "cameras_tests.rs"]
mod tests;

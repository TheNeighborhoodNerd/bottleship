//! City-level places for the Map's other tabs (#517): sign-ins, failed ones,
//! visits, blocked tries and security alerts. Under the same switch as
//! streams. The address waits in memory until the watcher has turned it into
//! a city, and is never written here.

use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use rusqlite::{Connection, OptionalExtension, params};

use crate::visits::city::City;

/// The most events waiting to be placed; more are dropped until the next round.
const MOST_WAITING: usize = 2000;
/// The same thing from the same city in the same hour of the clock is one row.
/// A row never reaches further back than its hour, so a busy city still ages
/// out and a shorter view counts only its own time.
const TOGETHER: i64 = 3600;
/// The most rows kept; the oldest go first.
const MOST_ROWS: i64 = 20_000;
/// The most events read for one view, and the most places and events shown.
/// Every row kept can be read, so a city's count never falls short.
const MOST_READ: i64 = MOST_ROWS;
pub const MOST_PLACES: usize = 200;
pub const MOST_PER_PLACE: usize = 10;
const DAY: i64 = 86_400;

/// What happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    SignIn,
    Failed,
    Visit,
    Blocked,
    Attack,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Self::SignIn => "sign_in",
            Self::Failed => "failed",
            Self::Visit => "visit",
            Self::Blocked => "blocked",
            Self::Attack => "attack",
        }
    }

    fn from_word(word: &str) -> Option<Self> {
        [
            Self::SignIn,
            Self::Failed,
            Self::Visit,
            Self::Blocked,
            Self::Attack,
        ]
        .into_iter()
        .find(|kind| kind.word() == word)
    }

    /// Failed, blocked and attacks are marked apart on the map.
    pub fn is_bad(self) -> bool {
        matches!(self, Self::Failed | Self::Blocked | Self::Attack)
    }
}

/// One event waiting for its city.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Noted {
    pub kind: Kind,
    pub from: IpAddr,
    /// The other end of an alert, placed if `from` is on the home network.
    pub or: Option<IpAddr>,
    /// How many times it happened.
    pub times: i64,
    /// The account, for a sign-in that worked.
    pub account: Option<i64>,
    /// The way in, the place visited, or the alert's name.
    pub what: String,
    pub at: i64,
}

static ON: AtomicBool = AtomicBool::new(false);
static WAITING: Mutex<Vec<Noted>> = Mutex::new(Vec::new());

fn waiting() -> MutexGuard<'static, Vec<Noted>> {
    WAITING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether events are taken in at all: follows the Map's switch.
pub(crate) fn listen(on: bool) {
    ON.store(on, Ordering::Relaxed);
    if !on {
        waiting().clear();
    }
}

/// Remembers one event until the next round. Does nothing while off.
pub fn note(kind: Kind, from: IpAddr, account: Option<i64>, what: &str) {
    queue(kind, from, None, account, what, 1);
}

/// One thing that happened `times` times between `ends`, the likelier outside
/// one first. The home networks are left out when it is placed.
pub fn note_ends(kind: Kind, ends: &[IpAddr], what: &str, times: i64) {
    if let Some(from) = ends.first() {
        queue(kind, *from, ends.get(1).copied(), None, what, times);
    }
}

fn queue(
    kind: Kind,
    from: IpAddr,
    or: Option<IpAddr>,
    account: Option<i64>,
    what: &str,
    times: i64,
) {
    if !ON.load(Ordering::Relaxed) || times < 1 {
        return;
    }
    let mut waiting = waiting();
    if waiting.len() < MOST_WAITING {
        waiting.push(Noted {
            kind,
            from,
            or,
            times,
            account,
            what: what.chars().filter(|c| !c.is_control()).take(300).collect(),
            at: crate::web::now(),
        });
    }
}

/// Everything waiting, handed over once.
pub(crate) fn take() -> Vec<Noted> {
    std::mem::take(&mut *waiting())
}

/// Writes events with the cities they came from.
pub fn write(db: &Connection, placed: &[(Noted, City)]) -> rusqlite::Result<()> {
    for (event, place) in placed {
        let known: Option<i64> = db
            .query_row(
                "SELECT id FROM map_places
                 WHERE kind = ?1 AND last >= ?2 AND last < ?2 + ?8 AND account IS ?3
                   AND what = ?4 AND country = ?5 AND region IS ?6 AND city IS ?7
                 ORDER BY last DESC LIMIT 1",
                params![
                    event.kind.word(),
                    event.at - event.at.rem_euclid(TOGETHER),
                    event.account,
                    event.what,
                    place.country,
                    place.region,
                    place.city,
                    TOGETHER,
                ],
                |row| row.get(0),
            )
            .optional()?;
        match known {
            Some(id) => db.execute(
                "UPDATE map_places SET times = times + ?3, last = max(last, ?2) WHERE id = ?1",
                params![id, event.at, event.times],
            )?,
            // An account deleted while its sign-in waited is left out.
            None => db.execute(
                "INSERT INTO map_places (kind, account, what, country, region, city,
                     latitude, longitude, last, times)
                 SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10
                 WHERE ?2 IS NULL OR EXISTS (SELECT 1 FROM accounts WHERE id = ?2)",
                params![
                    event.kind.word(),
                    event.account,
                    event.what,
                    place.country,
                    place.region,
                    place.city,
                    place.latitude,
                    place.longitude,
                    event.at,
                    event.times,
                ],
            )?,
        };
    }
    Ok(())
}

/// Forgets rows past their time. Sign-ins are kept no longer than the address
/// of a sign-in is (an admin may have shortened that).
pub fn sweep(db: &Connection, now: i64) -> rusqlite::Result<()> {
    let (full, _) = crate::privacy::places::limits(db)?;
    // By the start of a row's hour: nothing in it is older than that.
    db.execute(
        "DELETE FROM map_places WHERE last - last % ?3 < ?1
            OR (last - last % ?3 < ?2 AND kind IN ('sign_in', 'failed'))",
        [
            now - super::KEEP_DAYS * DAY,
            now - full.min(super::KEEP_DAYS) * DAY,
            TOGETHER,
        ],
    )?;
    db.execute(
        "DELETE FROM map_places WHERE id IN
            (SELECT id FROM map_places ORDER BY last DESC, id DESC LIMIT -1 OFFSET ?1)",
        [MOST_ROWS],
    )?;
    Ok(())
}

/// One line under a place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Happening {
    pub kind: Kind,
    /// The account's name, for a sign-in that worked.
    pub person: Option<String>,
    pub what: String,
    pub at: i64,
    pub times: i64,
}

/// A city things came from.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub country: String,
    pub region: Option<String>,
    pub city: Option<String>,
    /// Longitude, latitude.
    pub at: (f64, f64),
    pub times: i64,
    /// How many of `times` were failed, blocked or attacks.
    pub bad: i64,
    /// The newest first.
    pub latest: Vec<Happening>,
}

/// The places of `kinds` (one or two) since `since`, busiest first, of
/// everyone or one `account`.
pub fn places(
    db: &Connection,
    kinds: [Kind; 2],
    since: i64,
    account: Option<i64>,
) -> rusqlite::Result<Vec<Place>> {
    let mut read = db.prepare(
        "SELECT m.kind, a.username, m.what, m.country, m.region, m.city,
                m.latitude, m.longitude, m.last, m.times
         FROM map_places m LEFT JOIN accounts a ON a.id = m.account
         WHERE m.last >= ?1 AND m.kind IN (?2, ?3) AND (?4 IS NULL OR m.account = ?4)
         ORDER BY m.last DESC, m.id DESC LIMIT ?5",
    )?;
    let mut rows = read.query(params![
        since,
        kinds[0].word(),
        kinds[1].word(),
        account,
        MOST_READ
    ])?;
    let mut found: std::collections::BTreeMap<(String, Option<String>, Option<String>), Place> =
        std::collections::BTreeMap::new();
    while let Some(row) = rows.next()? {
        let word: String = row.get(0)?;
        let Some(kind) = Kind::from_word(&word) else {
            continue;
        };
        let (country, region, city): (String, Option<String>, Option<String>) =
            (row.get(3)?, row.get(4)?, row.get(5)?);
        let times: i64 = row.get(9)?;
        let place = found
            .entry((country.clone(), region.clone(), city.clone()))
            .or_insert(Place {
                country,
                region,
                city,
                at: (row.get(7)?, row.get(6)?),
                times: 0,
                bad: 0,
                latest: Vec::new(),
            });
        place.times += times;
        if kind.is_bad() {
            place.bad += times;
        }
        if place.latest.len() < MOST_PER_PLACE {
            place.latest.push(Happening {
                kind,
                person: row.get(1)?,
                what: row.get(2)?,
                at: row.get(8)?,
                times,
            });
        }
    }
    let mut places: Vec<Place> = found.into_values().collect();
    places.sort_by_key(|place| std::cmp::Reverse(place.times));
    places.truncate(MOST_PLACES);
    Ok(places)
}

/// Everything of `kinds` since `since`, not only what is shown: how often, how
/// many of those were failed or blocked, and from how many places.
pub fn totals(
    db: &Connection,
    kinds: [Kind; 2],
    since: i64,
    account: Option<i64>,
) -> rusqlite::Result<(i64, i64, i64)> {
    db.query_row(
        "SELECT coalesce(sum(times), 0),
                coalesce(sum(CASE WHEN kind IN ('failed', 'blocked', 'attack') THEN times END), 0),
                count(DISTINCT country || '|' || coalesce(region, '') || '|' || coalesce(city, ''))
         FROM map_places
         WHERE last >= ?1 AND kind IN (?2, ?3) AND (?4 IS NULL OR account = ?4)",
        params![since, kinds[0].word(), kinds[1].word(), account],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )
}

/// Everyone with a sign-in on the map since `since`, by name.
pub fn people(db: &Connection, since: i64) -> rusqlite::Result<Vec<(i64, String)>> {
    db.prepare(
        "SELECT DISTINCT a.id, a.username FROM map_places m
         JOIN accounts a ON a.id = m.account
         WHERE m.last >= ?1 ORDER BY a.username_key",
    )?
    .query_map([since], |row| Ok((row.get(0)?, row.get(1)?)))?
    .collect()
}

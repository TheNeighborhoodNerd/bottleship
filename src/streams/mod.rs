//! Where streams come from (#517). While an admin has it switched on,
//! Bottleship asks the Jellyfin and Plex servers under App connections what
//! is playing, turns each viewer's address into a city with the list in the
//! image, and keeps the city for [`KEEP_DAYS`] days. The address itself is
//! never kept, and nothing is looked up online.

pub mod events;
pub mod read;

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, params};
use tokio::sync::Notify;
use tokio::task::JoinSet;

use crate::auth::WidgetSealer;
use crate::db::Db;
use crate::fetch::{self, Request};
use crate::net::Network;
use crate::visits::city::{Cities, City};
use read::Viewing;

/// The activity log's subject for the switch.
pub const LOG_SUBJECT: &str = "map places";
const ON_KEY: &str = "stream_places";
const HOME_KEY: &str = "stream_home";
/// How long a play's city is kept.
pub const KEEP_DAYS: i64 = 30;
const DAY: i64 = 86_400;
/// How often the servers are asked.
const EVERY: Duration = Duration::from_secs(15);
/// A play not seen for this long has ended.
pub const LOST: i64 = 90;
/// The same thing in the same session, seen again within this, is the same
/// play.
const SAME_PLAY: i64 = 300;
/// The most addresses whose city is remembered between askings.
const REMEMBERED: usize = 1000;

static WAKE: Notify = Notify::const_new();

/// Whether places are kept: off until an admin turns it on.
pub fn is_on(db: &Connection) -> rusqlite::Result<bool> {
    let stored: Option<String> = db
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            [ON_KEY],
            |row| row.get(0),
        )
        .optional()?;
    Ok(stored.as_deref() == Some("1"))
}

fn keep(db: &Connection, key: &str, value: &str) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

/// Turns it on, or off: off also forgets every kept place.
/// The one switch covers streams and the Map's other tabs ([`events`]).
pub fn set_on(db: &Connection, on: bool) -> rusqlite::Result<()> {
    keep(db, ON_KEY, if on { "1" } else { "0" })?;
    events::listen(on);
    if on {
        WAKE.notify_one();
    } else {
        db.execute("DELETE FROM stream_places", [])?;
        db.execute("DELETE FROM map_places", [])?;
    }
    Ok(())
}

/// Where the home server is, as the admin set it: latitude, longitude.
pub fn home(db: &Connection) -> rusqlite::Result<Option<(f64, f64)>> {
    let stored: Option<String> = db
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            [HOME_KEY],
            |row| row.get(0),
        )
        .optional()?;
    Ok(stored.and_then(|value| {
        let (latitude, longitude) = value.split_once(',')?;
        place_of(latitude, longitude)
    }))
}

/// A latitude and longitude as typed, if they are on the Earth.
pub fn place_of(latitude: &str, longitude: &str) -> Option<(f64, f64)> {
    let latitude: f64 = latitude.trim().parse().ok()?;
    let longitude: f64 = longitude.trim().parse().ok()?;
    ((-90.0..=90.0).contains(&latitude) && (-180.0..=180.0).contains(&longitude))
        .then_some((latitude, longitude))
}

/// Saves where home is, to about a kilometre.
pub fn set_home(db: &Connection, latitude: f64, longitude: f64) -> rusqlite::Result<()> {
    keep(db, HOME_KEY, &format!("{latitude:.2},{longitude:.2}"))
}

/// One play and where its viewer is.
#[derive(Debug, Clone, PartialEq)]
pub struct Seen {
    pub viewing: Viewing,
    /// On the home network: no city.
    pub home: bool,
    pub place: Option<City>,
}

/// Writes what one server is playing now. Plays it no longer names end.
pub fn record(db: &Connection, connection: i64, seen: &[Seen], now: i64) -> rusqlite::Result<()> {
    for Seen {
        viewing,
        home,
        place,
    } in seen
    {
        let known: Option<i64> = db
            .query_row(
                "SELECT id FROM stream_places
                 WHERE connection = ?1 AND session = ?2 AND item = ?3 AND seen >= ?4
                 ORDER BY seen DESC LIMIT 1",
                params![connection, viewing.session, viewing.item, now - SAME_PLAY],
                |row| row.get(0),
            )
            .optional()?;
        let country = place.as_ref().map(|place| place.country.as_str());
        let region = place.as_ref().and_then(|place| place.region.as_deref());
        let city = place.as_ref().and_then(|place| place.city.as_deref());
        let latitude = place.as_ref().map(|place| place.latitude);
        let longitude = place.as_ref().map(|place| place.longitude);
        match known {
            Some(id) => db.execute(
                "UPDATE stream_places SET title = ?2, user = ?3, device = ?4, home = ?5,
                     country = ?6, region = ?7, city = ?8, latitude = ?9, longitude = ?10,
                     state = ?11, seen = ?12
                 WHERE id = ?1",
                params![
                    id,
                    viewing.title,
                    viewing.user,
                    viewing.device,
                    home,
                    country,
                    region,
                    city,
                    latitude,
                    longitude,
                    viewing.state.word(),
                    now,
                ],
            )?,
            None => db.execute(
                "INSERT INTO stream_places (connection, session, item, title, user, device,
                     home, country, region, city, latitude, longitude, state, started, seen)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?14)",
                params![
                    connection,
                    viewing.session,
                    viewing.item,
                    viewing.title,
                    viewing.user,
                    viewing.device,
                    home,
                    country,
                    region,
                    city,
                    latitude,
                    longitude,
                    viewing.state.word(),
                    now,
                ],
            )?,
        };
    }
    db.execute(
        "UPDATE stream_places SET state = 'ended'
         WHERE connection = ?1 AND state <> 'ended' AND seen < ?2",
        params![connection, now],
    )?;
    Ok(())
}

/// Forgets places older than [`KEEP_DAYS`], and ends plays whose server
/// stopped answering.
pub fn sweep(db: &Connection, now: i64) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM stream_places WHERE seen < ?1",
        [now - KEEP_DAYS * DAY],
    )?;
    db.execute(
        "UPDATE stream_places SET state = 'ended' WHERE state <> 'ended' AND seen < ?1",
        [now - LOST],
    )?;
    Ok(())
}

/// A play going on now.
#[derive(Debug, Clone, PartialEq)]
pub struct Play {
    pub id: i64,
    pub title: String,
    pub user: String,
    pub device: String,
    pub home: bool,
    pub state: String,
    pub country: Option<String>,
    pub region: Option<String>,
    pub city: Option<String>,
    /// Longitude, latitude.
    pub at: Option<(f64, f64)>,
}

/// What is playing now.
pub fn playing(db: &Connection, now: i64) -> rusqlite::Result<Vec<Play>> {
    db.prepare(
        "SELECT id, title, user, device, home, state, country, region, city, longitude, latitude
         FROM stream_places WHERE state <> 'ended' AND seen >= ?1
         ORDER BY started DESC, id DESC LIMIT 200",
    )?
    .query_map([now - LOST], |row| {
        let longitude: Option<f64> = row.get(9)?;
        let latitude: Option<f64> = row.get(10)?;
        Ok(Play {
            id: row.get(0)?,
            title: row.get(1)?,
            user: row.get(2)?,
            device: row.get(3)?,
            home: row.get(4)?,
            state: row.get(5)?,
            country: row.get(6)?,
            region: row.get(7)?,
            city: row.get(8)?,
            at: longitude.zip(latitude),
        })
    })?
    .collect()
}

/// A city that was watched from, and how often.
#[derive(Debug, Clone, PartialEq)]
pub struct Spot {
    pub country: String,
    pub region: Option<String>,
    pub city: Option<String>,
    /// Longitude, latitude.
    pub at: (f64, f64),
    pub times: i64,
}

/// The cities watched from since `since`, busiest first, by everyone or one
/// user of the media server.
pub fn cities_since(db: &Connection, since: i64, who: Option<&str>) -> rusqlite::Result<Vec<Spot>> {
    db.prepare(
        "SELECT country, region, city, avg(longitude), avg(latitude), count(*) AS times
         FROM stream_places
         WHERE seen >= ?1 AND home = 0 AND country IS NOT NULL AND longitude IS NOT NULL
           AND (?2 IS NULL OR user = ?2)
         GROUP BY country, region, city
         ORDER BY times DESC, country, region, city LIMIT 200",
    )?
    .query_map(params![since, who], |row| {
        Ok(Spot {
            country: row.get(0)?,
            region: row.get(1)?,
            city: row.get(2)?,
            at: (row.get(3)?, row.get(4)?),
            times: row.get(5)?,
        })
    })?
    .collect()
}

/// How many plays there were since `since`, at home or away.
pub fn plays_since(db: &Connection, since: i64, who: Option<&str>) -> rusqlite::Result<i64> {
    db.query_row(
        "SELECT count(*) FROM stream_places WHERE seen >= ?1 AND (?2 IS NULL OR user = ?2)",
        params![since, who],
        |row| row.get(0),
    )
}

/// One earlier play from a city.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Watched {
    pub country: String,
    pub region: Option<String>,
    pub city: Option<String>,
    pub user: String,
    pub title: String,
    pub at: i64,
}

/// The plays from away since `since`, newest first.
pub fn watched_since(
    db: &Connection,
    since: i64,
    who: Option<&str>,
) -> rusqlite::Result<Vec<Watched>> {
    db.prepare(
        "SELECT country, region, city, user, title, seen FROM stream_places
         WHERE seen >= ?1 AND home = 0 AND country IS NOT NULL AND longitude IS NOT NULL
           AND (?2 IS NULL OR user = ?2)
         ORDER BY seen DESC, id DESC LIMIT 2000",
    )?
    .query_map(params![since, who], |row| {
        Ok(Watched {
            country: row.get(0)?,
            region: row.get(1)?,
            city: row.get(2)?,
            user: row.get(3)?,
            title: row.get(4)?,
            at: row.get(5)?,
        })
    })?
    .collect()
}

/// Everyone who played something since `since`, by name.
pub fn watchers_since(db: &Connection, since: i64) -> rusqlite::Result<Vec<String>> {
    db.prepare("SELECT DISTINCT user FROM stream_places WHERE seen >= ?1 ORDER BY user LIMIT 500")?
        .query_map([since], |row| row.get(0))?
        .collect()
}

/// The app connections asked: their number and kind.
pub fn sources(db: &Connection) -> rusqlite::Result<Vec<(i64, String)>> {
    db.prepare(
        "SELECT id, kind FROM app_connections WHERE kind IN ('jellyfin', 'plex') ORDER BY id",
    )?
    .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
    .collect()
}

/// `Dallas, Texas, United States`, as much as is known.
pub fn place_words(city: Option<&str>, region: Option<&str>, country: &str) -> String {
    let country = crate::visits::country::name(country).unwrap_or(country);
    let mut parts: Vec<&str> = Vec::new();
    for part in [city, region, Some(country)].into_iter().flatten() {
        if parts.last() != Some(&part) {
            parts.push(part);
        }
    }
    parts.join(", ")
}

/// Asks one server what is playing. `None` when it didn't answer properly.
async fn ask(kind: &str, reach: crate::connections::Reach) -> Option<Vec<Viewing>> {
    let (target, secret) = reach;
    let key = secret.ok().flatten().filter(|key| !key.contains('"'))?;
    let signed;
    let (path, header) = if kind == "plex" {
        signed = key;
        ("/status/sessions", ("X-Plex-Token", signed.as_str()))
    } else {
        signed = format!("MediaBrowser Token=\"{key}\"");
        (
            "/Sessions?activeWithinSeconds=960",
            ("Authorization", signed.as_str()),
        )
    };
    let headers = [header];
    let request = Request {
        method: "GET",
        path,
        headers: &headers,
        json: None,
        form: None,
    };
    let answer = fetch::send_trusting(&target.address, &request, target.trusted.as_deref())
        .await
        .ok()
        .filter(|answer| answer.status == 200)?;
    let body = serde_json::from_str(&answer.body).ok()?;
    Some(if kind == "plex" {
        read::plex(&body)
    } else {
        read::jellyfin(&body)
    })
}

/// Adds the cities of `new` addresses to `remembered`, opening the list only
/// when there are some.
async fn look_up(
    new: Vec<IpAddr>,
    remembered: &mut HashMap<IpAddr, Option<City>>,
    list: &std::path::Path,
) {
    if new.is_empty() {
        return;
    }
    if remembered.len() + new.len() > REMEMBERED {
        remembered.clear();
    }
    let list = list.to_path_buf();
    let found = tokio::task::spawn_blocking(move || {
        let cities = Cities::open(&list)?;
        Some(
            new.into_iter()
                .map(|address| (address, cities.of(address)))
                .collect::<Vec<_>>(),
        )
    })
    .await;
    if let Ok(Some(found)) = found {
        remembered.extend(found);
    }
}

/// Places the Map's waiting events and writes them. Those from the home
/// network, and addresses the list doesn't know, are left out.
/// What came from outside, each with the address to place: the first of its
/// ends that isn't on a home network.
fn from_outside(noted: Vec<events::Noted>, home_networks: &[Network]) -> Vec<events::Noted> {
    noted
        .into_iter()
        .filter_map(|mut event| {
            event.from = [Some(event.from), event.or]
                .into_iter()
                .flatten()
                .find(|address| !crate::net::is_home_address(*address, home_networks))?;
            Some(event)
        })
        .collect()
}

async fn place_events(
    db: &Db,
    home_networks: &Arc<[Network]>,
    remembered: &mut HashMap<IpAddr, Option<City>>,
    list: &std::path::Path,
) {
    let noted = from_outside(events::take(), home_networks);
    if noted.is_empty() {
        return;
    }
    let mut new: Vec<IpAddr> = noted
        .iter()
        .map(|event| event.from)
        .filter(|address| !remembered.contains_key(address))
        .collect();
    new.sort_unstable();
    new.dedup();
    new.truncate(REMEMBERED);
    look_up(new, remembered, list).await;
    let placed: Vec<(events::Noted, City)> = noted
        .into_iter()
        .filter_map(|event| {
            let place = remembered.get(&event.from).cloned().flatten()?;
            Some((event, place))
        })
        .collect();
    let written = db
        .call(move |db| {
            let tx = db.transaction()?;
            // Turned off while placing: nothing is written.
            if is_on(&tx)? {
                events::write(&tx, &placed)?;
            }
            tx.commit()
        })
        .await;
    if let Err(error) = written {
        crate::web::log_problem(&error);
    }
}

/// Turns addresses into cities, opening the list only for new ones.
async fn place(
    viewings: Vec<Viewing>,
    home_networks: &Arc<[Network]>,
    remembered: &mut HashMap<IpAddr, Option<City>>,
    list: &std::path::Path,
) -> Vec<Seen> {
    let at_home = |viewing: &Viewing| {
        viewing.local
            || viewing
                .address
                .is_some_and(|address| crate::net::is_home_address(address, home_networks))
    };
    let new: Vec<IpAddr> = viewings
        .iter()
        .filter(|viewing| !at_home(viewing))
        .filter_map(|viewing| viewing.address)
        .filter(|address| !remembered.contains_key(address))
        .collect();
    look_up(new, remembered, list).await;
    viewings
        .into_iter()
        .map(|viewing| {
            let home = at_home(&viewing);
            let place = viewing
                .address
                .filter(|_| !home)
                .and_then(|address| remembered.get(&address).cloned().flatten());
            Seen {
                viewing,
                home,
                place,
            }
        })
        .collect()
}

/// Runs for as long as Bottleship does: while switched on, asks every
/// Jellyfin and Plex server what is playing, and tidies old places.
pub async fn keep_watching(db: Db, sealer: WidgetSealer, home_networks: Arc<[Network]>) {
    let list = crate::visits::city::path();
    let mut remembered = HashMap::new();
    let mut every = tokio::time::interval(EVERY);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = every.tick() => {}
            () = WAKE.notified() => tokio::time::sleep(Duration::from_secs(1)).await,
        }
        let on = db.read(is_on).await.unwrap_or(false);
        events::listen(on);
        place_events(&db, &home_networks, &mut remembered, &list).await;
        let sealer = sealer.clone();
        let asked = db
            .read(move |db| {
                if !is_on(db)? {
                    return Ok(Vec::new());
                }
                let mut asked = Vec::new();
                for (id, kind) in sources(db)? {
                    if let Some(reach) = crate::connections::target(db, &sealer, id)? {
                        asked.push((id, kind, reach));
                    }
                }
                Ok(asked)
            })
            .await;
        let asked = match asked {
            Ok(asked) => asked,
            Err(error) => {
                crate::web::log_problem(&error);
                continue;
            }
        };
        let mut asking = JoinSet::new();
        for (id, kind, reach) in asked {
            asking.spawn(async move { (id, ask(&kind, reach).await) });
        }
        while let Some(answered) = asking.join_next().await {
            let Ok((connection, Some(viewings))) = answered else {
                continue;
            };
            let seen = place(viewings, &home_networks, &mut remembered, &list).await;
            let written = db
                .call(move |db| {
                    // Turned off while asking: nothing is written.
                    let tx = db.transaction()?;
                    if is_on(&tx)? {
                        record(&tx, connection, &seen, crate::web::now())?;
                    }
                    tx.commit()
                })
                .await;
            if let Err(error) = written {
                crate::web::log_problem(&error);
            }
        }
        let swept = db.call(|db| {
            sweep(db, crate::web::now())?;
            events::sweep(db, crate::web::now())
        });
        if let Err(error) = swept.await {
            crate::web::log_problem(&error);
        }
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

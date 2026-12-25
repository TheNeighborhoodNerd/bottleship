//! "A device you choose goes offline" (0.0.6): ticked on a device's page, told
//! once its sources haven't seen it for ten minutes, and again only after it
//! was back. A router or controller that lists who is there is believed over a
//! host: a host's own list keeps a device long after it has gone.

use rusqlite::{Connection, OptionalExtension};

use crate::events::EventKind;

/// How long it must be gone.
const GONE: i64 = 10 * 60;
/// The sources that saw it this long before it went must all have looked
/// since: with the router's answer missing, everyone behind it seems gone.
const SEEN_WITH: i64 = 60 * 60;
/// A router that last saw it this long before the others did isn't the one to
/// ask: the device moved to where only they see it.
const MOVED: i64 = 24 * 60 * 60;
/// More than this many at once are one message.
const ONE_EACH: usize = 3;

/// When one source really saw a device, and how it last looked.
#[derive(Debug, Clone)]
struct Sighting {
    /// It knows who is there now. Hosts only remember (the kernel's list of
    /// neighbours), and so does OpenWrt's list of host names.
    knows: bool,
    at: i64,
    last_look: i64,
    problem: bool,
}

fn sightings(db: &Connection, mac: &str) -> rusqlite::Result<Vec<Sighting>> {
    db.prepare(
        "SELECT c.kind IS NOT NULL AND c.kind <> 'openwrt', s.sighted,
                COALESCE(r.last_look, 0), r.problem IS NOT NULL
           FROM network_seen s
           JOIN network_sources r ON r.source = s.source
           LEFT JOIN app_connections c ON s.source = 'connection:' || c.id
          WHERE s.mac = ?1 AND s.sighted IS NOT NULL",
    )?
    .query_map([mac], |row| {
        Ok(Sighting {
            knows: row.get(0)?,
            at: row.get(1)?,
            last_look: row.get(2)?,
            problem: row.get(3)?,
        })
    })?
    .collect()
}

/// The sightings that count: those of the sources that know, when there are
/// any. `told`: it was told as gone, and only they say that it is back.
fn that_count(all: Vec<Sighting>, told: bool) -> Vec<Sighting> {
    let newest = all.iter().map(|one| one.at).max().unwrap_or(0);
    let knows = |one: &Sighting| one.knows && (told || one.at >= newest - MOVED);
    if all.iter().any(knows) {
        all.into_iter().filter(knows).collect()
    } else {
        all
    }
}

fn last_of(sightings: &[Sighting]) -> Option<i64> {
    sightings.iter().map(|one| one.at).max()
}

/// How well it can be told that a device went offline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Known {
    /// Its router or controller says who is there.
    Soon,
    /// Only sources that remember: late, or not at all.
    Late,
    /// Nothing says whether it is there.
    Never,
}

/// How well it can be told that this device went offline.
pub fn known(db: &Connection, mac: &str) -> rusqlite::Result<Known> {
    let counted = that_count(sightings(db, mac)?, false);
    Ok(match counted.first() {
        None => Known::Never,
        Some(one) if one.knows => Known::Soon,
        Some(_) => Known::Late,
    })
}

/// Whether a device is watched.
pub fn is(db: &Connection, mac: &str) -> rusqlite::Result<bool> {
    Ok(db
        .query_row(
            "SELECT watched FROM network_devices WHERE mac = ?1",
            [mac],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or(false))
}

/// Switches it on or off. One that is away already isn't news until it has
/// been back.
pub fn set(db: &Connection, mac: &str, on: bool, now: i64) -> rusqlite::Result<()> {
    let last = last_of(&that_count(sightings(db, mac)?, false));
    let away = on && last.is_some_and(|last| last < now - GONE);
    db.execute(
        "UPDATE network_devices SET watched = ?2, away_told = ?3
          WHERE mac = ?1 AND watched <> ?2",
        (mac, on, away),
    )?;
    Ok(())
}

fn called(device: &super::Listed) -> String {
    device
        .name
        .as_ref()
        .or(device.reported.as_ref())
        .unwrap_or(&device.mac)
        .chars()
        .take(60)
        .collect()
}

/// Every watched device: its hardware address and what it is called.
pub fn list(db: &Connection) -> rusqlite::Result<Vec<(String, String)>> {
    let watched: Vec<String> = db
        .prepare("SELECT mac FROM network_devices WHERE watched = 1 ORDER BY mac")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if watched.is_empty() {
        return Ok(Vec::new());
    }
    let mut named: Vec<(String, String)> = super::list(db, None)?
        .iter()
        .filter(|device| watched.contains(&device.mac))
        .map(|device| (device.mac.clone(), called(device)))
        .collect();
    named.sort_by(|a, b| a.1.cmp(&b.1));
    Ok(named)
}

/// "Front door camera hasn't answered for 10 minutes.": the whole message.
fn said(names: &[String]) -> String {
    match names {
        [one] => format!("{one} hasn't answered for 10 minutes."),
        _ => {
            let shown: Vec<&str> = names.iter().map(String::as_str).take(2).collect();
            format!(
                "{} devices you chose haven't answered for 10 minutes: {} and {} more.",
                names.len(),
                shown.join(", "),
                names.len() - shown.len()
            )
        }
    }
}

/// Looks at every watched device, after the network's sources were asked.
pub fn look(db: &mut Connection, now: i64) -> rusqlite::Result<()> {
    let watched: Vec<(String, bool)> = db
        .prepare("SELECT mac, away_told FROM network_devices WHERE watched = 1 ORDER BY mac")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    if watched.is_empty() {
        return Ok(());
    }
    let step = db.transaction()?;
    let mut gone = Vec::new();
    for (mac, told) in watched {
        let counted = that_count(sightings(&step, &mac)?, told);
        let Some(last) = last_of(&counted) else {
            continue;
        };
        let away = last < now - GONE;
        if told && !away {
            step.execute(
                "UPDATE network_devices SET away_told = 0 WHERE mac = ?1",
                [&mac],
            )?;
        }
        let looked = counted
            .iter()
            .filter(|one| one.at >= last - SEEN_WITH)
            .all(|one| !one.problem && one.last_look >= last + GONE);
        if away && !told && looked {
            gone.push(mac);
        }
    }
    let mut names = Vec::with_capacity(gone.len());
    for mac in &gone {
        step.execute(
            "UPDATE network_devices SET away_told = 1 WHERE mac = ?1",
            [mac],
        )?;
        names.extend(super::list(&step, Some(mac))?.iter().map(called));
    }
    if names.len() > ONE_EACH {
        crate::events::record(&step, EventKind::DeviceOffline, &said(&names), now)?;
    } else {
        for name in names {
            crate::events::record(&step, EventKind::DeviceOffline, &said(&[name]), now)?;
        }
    }
    step.commit()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    const CAMERA: &str = "02:00:00:00:00:03";

    fn db() -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        db.execute_batch(
            "INSERT INTO network_devices (mac, name, known, first_seen, last_seen)
             VALUES ('02:00:00:00:00:03', 'Front door camera', 1, 1, 10000);
             INSERT INTO app_connections (id, name, kind, address, created_at)
             VALUES (1, 'Router', 'unifi', 'https://router.example.org', 1);
             INSERT INTO network_seen (mac, source, ips, seen, sighted)
             VALUES ('02:00:00:00:00:03', 'connection:1', '', 10000, 10000);
             INSERT INTO network_sources (source, first_look, last_look)
             VALUES ('connection:1', 1, 10000);",
        )
        .unwrap();
        db
    }

    fn looked(db: &Connection, at: i64, problem: Option<&str>) {
        db.execute(
            "UPDATE network_sources SET last_look = ?1, problem = ?2",
            (at, problem),
        )
        .unwrap();
    }

    fn told(db: &Connection) -> Vec<String> {
        db.prepare("SELECT subject FROM event_outbox WHERE kind = 'device_offline' ORDER BY id")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[test]
    fn a_watched_device_gone_for_ten_minutes_is_told_once_until_it_is_back() {
        let mut db = db();
        looked(&db, 10_700, None);
        look(&mut db, 10_700).unwrap();
        assert!(told(&db).is_empty(), "nobody chose it");

        set(&db, CAMERA, true, 10_100).unwrap();
        assert!(is(&db, CAMERA).unwrap());
        assert_eq!(
            list(&db).unwrap(),
            [(CAMERA.to_string(), "Front door camera".to_string())]
        );
        looked(&db, 10_300, None);
        look(&mut db, 10_300).unwrap();
        assert!(told(&db).is_empty(), "five minutes");
        looked(&db, 10_900, Some("unreachable"));
        look(&mut db, 10_900).unwrap();
        assert!(told(&db).is_empty(), "the router didn't answer");
        looked(&db, 10_900, None);
        look(&mut db, 10_900).unwrap();
        look(&mut db, 11_200).unwrap();
        assert_eq!(
            told(&db),
            ["Front door camera hasn't answered for 10 minutes."]
        );
        // Back, and gone again.
        db.execute_batch(
            "UPDATE network_devices SET last_seen = 12000; UPDATE network_seen SET sighted = 12000;",
        )
        .unwrap();
        looked(&db, 12_000, None);
        look(&mut db, 12_000).unwrap();
        looked(&db, 12_700, None);
        look(&mut db, 12_700).unwrap();
        assert_eq!(told(&db).len(), 2);
    }

    /// A host whose own list still has the camera, `at` that time.
    fn host_saw(db: &Connection, at: i64) {
        db.execute(
            "INSERT OR REPLACE INTO network_seen (mac, source, ips, seen, sighted)
             VALUES (?1, 'machine:nas', '', ?2, ?2)",
            (CAMERA, at),
        )
        .unwrap();
        db.execute(
            "INSERT OR REPLACE INTO network_sources (source, first_look, last_look)
             VALUES ('machine:nas', 1, ?1)",
            [at],
        )
        .unwrap();
        db.execute("UPDATE network_devices SET last_seen = ?1", [at])
            .unwrap();
    }

    #[test]
    fn a_host_that_still_remembers_it_does_not_hide_that_the_router_lost_it() {
        let mut db = db();
        set(&db, CAMERA, true, 10_000).unwrap();
        assert_eq!(known(&db, CAMERA).unwrap(), Known::Soon);
        looked(&db, 10_700, None);
        host_saw(&db, 10_700);
        look(&mut db, 10_700).unwrap();
        assert_eq!(told(&db).len(), 1);
        // The host's list says nothing about it being back either, a day on.
        looked(&db, 200_000, None);
        host_saw(&db, 200_000);
        look(&mut db, 200_000).unwrap();
        assert_eq!(told(&db).len(), 1);
    }

    #[test]
    fn without_a_router_the_hosts_and_a_mere_memory_are_what_there_is() {
        let mut db = db();
        host_saw(&db, 10_000);
        db.execute("UPDATE app_connections SET kind = 'openwrt'", [])
            .unwrap();
        assert_eq!(known(&db, CAMERA).unwrap(), Known::Late);
        set(&db, CAMERA, true, 10_000).unwrap();
        looked(&db, 10_700, None);
        look(&mut db, 10_700).unwrap();
        assert_eq!(told(&db).len(), 1, "both lists dropped it");
        db.execute("UPDATE network_seen SET sighted = NULL", [])
            .unwrap();
        assert_eq!(known(&db, CAMERA).unwrap(), Known::Never);
    }

    #[test]
    fn one_that_is_away_when_chosen_is_not_news() {
        let mut db = db();
        looked(&db, 90_000, None);
        set(&db, CAMERA, true, 90_000).unwrap();
        look(&mut db, 90_000).unwrap();
        assert!(told(&db).is_empty());
    }

    #[test]
    fn many_at_once_are_one_message() {
        let names: Vec<String> = ["Camera", "Printer", "TV", "Thermostat"]
            .map(String::from)
            .to_vec();
        assert_eq!(
            said(&names),
            "4 devices you chose haven't answered for 10 minutes: Camera, Printer and 2 more."
        );
    }
}

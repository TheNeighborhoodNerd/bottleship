//! Network history (Network plan, 2026-12-12): what the drawn map can show
//! about the past, so a disconnect can be found afterwards. "History would
//! be helpful for spotting disconnects"; recording your own data isn't a
//! privacy matter, it stays on this server and an admin chooses how long.
//!
//! Each look ([`super::EVERY`], five minutes) writes, when history is on, a
//! row when a device went away or came back, and one reading of the rate on
//! each link that has one. Both are dropped once older than the days chosen
//! ([`days`]; 0 means nothing is recorded), and an admin can forget it all. A
//! device an admin forgets takes its history with it.

use std::collections::{BTreeMap, HashMap};

use rusqlite::{Connection, params};

use super::Listed;

/// The most days history may be kept.
pub const MOST_DAYS: i64 = 365;
/// Readings are rounded down to this many seconds (one per look).
pub const STEP: i64 = 300;
/// The most links read at each look.
pub const MAX_SAMPLED: usize = 300;
/// What the line to the internet goes by in the history: the gateway's own
/// link, the one the world is reached by.
pub const INTERNET: &str = "internet";
/// Not seen for this long is away, as the map counts online.
pub const AWAY_AFTER: i64 = 11 * 60;
/// The most events an answer carries.
pub const MOST_EVENTS: i64 = 500;
/// The most readings an answer carries.
pub const MOST_READINGS: i64 = 2000;

/// How many days history is kept (0: not at all).
pub fn days(db: &Connection) -> rusqlite::Result<i64> {
    db.query_row(
        "SELECT history_days FROM network_settings WHERE id = 1",
        [],
        |row| row.get(0),
    )
}

/// Sets [`days`]; `false` (nothing written) outside 0 to [`MOST_DAYS`].
/// Turning it down drops what is now too old at the next look.
pub fn set_days(db: &Connection, days: i64) -> rusqlite::Result<bool> {
    if !(0..=MOST_DAYS).contains(&days) {
        return Ok(false);
    }
    db.execute(
        "UPDATE network_settings SET history_days = ?1 WHERE id = 1",
        [days],
    )?;
    Ok(true)
}

/// The log's words for a new [`days`].
pub fn days_log(days: i64) -> String {
    format!("Network history is kept for {days} days (0: not recorded)")
}

/// The log's words for forgetting it all.
pub const FORGOT_LOG: &str = "Network history forgotten";

/// Forgets all of it.
pub fn forget_all(db: &Connection) -> rusqlite::Result<()> {
    db.execute("DELETE FROM network_events", [])?;
    db.execute("DELETE FROM network_samples", [])?;
    Ok(())
}

/// Forgets one device's history (when the device itself is forgotten).
pub fn forget_device(db: &Connection, mac: &str) -> rusqlite::Result<()> {
    db.execute("DELETE FROM network_events WHERE mac = ?1", [mac])?;
    db.execute("DELETE FROM network_samples WHERE mac = ?1", [mac])?;
    Ok(())
}

/// The gateway: a router nothing is above (the first by address if several).
fn gateway(devices: &[Listed]) -> Option<&Listed> {
    devices
        .iter()
        .filter(|device| {
            device.kind == Some(crate::integrations::devices::Kind::Router)
                && device.uplink.is_none()
        })
        .min_by_key(|device| device.mac.as_str())
}

fn rates(device: &Listed) -> Option<(i64, i64)> {
    if device.now.down.is_none() && device.now.up.is_none() {
        return None;
    }
    Some((
        device.now.down.unwrap_or(0).max(0),
        device.now.up.unwrap_or(0).max(0),
    ))
}

/// Writes this look's history (nothing while [`days`] is 0), from the
/// devices as the look left them. `looked` is whether any source answered
/// without a problem just now: when none did, nobody is said to have gone
/// away (every device would seem gone).
pub fn record(db: &mut Connection, now: i64, looked: bool) -> rusqlite::Result<()> {
    let keep = days(db)?;
    if keep == 0 {
        return Ok(());
    }
    let devices = super::list(db, None)?;
    let tx = db.transaction()?;
    // The newest event of each, to tell a change from more of the same.
    let mut last: HashMap<String, String> = HashMap::new();
    {
        let mut ask = tx.prepare(
            "SELECT e.mac, e.kind FROM network_events e
              WHERE e.id = (SELECT MAX(id) FROM network_events WHERE mac = e.mac)",
        )?;
        for row in ask.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })? {
            let (mac, kind) = row?;
            last.insert(mac, kind);
        }
    }
    if looked {
        for device in &devices {
            let away = last.get(&device.mac).is_some_and(|kind| kind == "offline");
            let age = now - device.last_seen;
            if age < AWAY_AFTER && away {
                tx.execute(
                    "INSERT INTO network_events (at, mac, kind) VALUES (?1, ?2, 'online')",
                    params![now, device.mac],
                )?;
            } else if age >= AWAY_AFTER && !away && age < 2 * AWAY_AFTER + STEP {
                // Only one that was here a moment ago has just gone away;
                // one long gone was never seen going.
                tx.execute(
                    "INSERT INTO network_events (at, mac, kind) VALUES (?1, ?2, 'offline')",
                    params![now, device.mac],
                )?;
            }
        }
    }
    let at = now - now % STEP;
    let mut taken = 0;
    // A reading is only written while its source is answering and the device
    // was seen just now: the newest rate a source ever gave is kept for weeks,
    // and writing it again would draw an outage as healthy.
    let fresh = |device: &Listed| looked && now - device.last_seen < AWAY_AFTER;
    for device in devices.iter().filter(|device| fresh(device)) {
        if taken >= MAX_SAMPLED {
            break;
        }
        if let Some((down, up)) = rates(device) {
            tx.execute(
                "INSERT OR REPLACE INTO network_samples (at, mac, down, up) VALUES (?1, ?2, ?3, ?4)",
                params![at, device.mac, down, up],
            )?;
            taken += 1;
        }
    }
    if let Some((down, up)) = gateway(&devices)
        .filter(|device| fresh(device))
        .and_then(rates)
    {
        tx.execute(
            "INSERT OR REPLACE INTO network_samples (at, mac, down, up) VALUES (?1, ?2, ?3, ?4)",
            params![at, INTERNET, down, up],
        )?;
    }
    let cut = now - keep * 86_400;
    tx.execute("DELETE FROM network_events WHERE at < ?1", [cut])?;
    tx.execute("DELETE FROM network_samples WHERE at < ?1", [cut])?;
    tx.commit()
}

/// One event: when a device went away or came back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub at: i64,
    pub mac: String,
    pub online: bool,
}

/// Events over a window, oldest first, at most [`MOST_EVENTS`].
pub fn events(db: &Connection, from: i64, to: i64) -> rusqlite::Result<Vec<Event>> {
    // The newest ones when there are more than fit, oldest first in the answer.
    let mut ask = db.prepare(
        "SELECT at, mac, kind FROM network_events WHERE at >= ?1 AND at <= ?2 ORDER BY id DESC LIMIT ?3",
    )?;
    let mut found: Vec<Event> = ask
        .query_map(params![from, to, MOST_EVENTS], |row| {
            Ok(Event {
                at: row.get(0)?,
                mac: row.get(1)?,
                online: row.get::<_, String>(2)? == "online",
            })
        })?
        .collect::<Result<_, _>>()?;
    found.reverse();
    Ok(found)
}

/// The internet line's readings over a window: `(at, down, up)`, oldest first.
pub fn internet_series(
    db: &Connection,
    from: i64,
    to: i64,
) -> rusqlite::Result<Vec<(i64, i64, i64)>> {
    let mut ask = db.prepare(
        "SELECT at, down, up FROM network_samples WHERE mac = ?1 AND at >= ?2 AND at <= ?3 ORDER BY at DESC LIMIT ?4",
    )?;
    let mut found: Vec<(i64, i64, i64)> = ask
        .query_map(params![INTERNET, from, to, MOST_READINGS], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?
        .collect::<Result<_, _>>()?;
    found.reverse();
    Ok(found)
}

/// The internet line over a long window, averaged into `bucket` seconds so a
/// week or a month stays a few hundred points: `(at, average down, average
/// up, highest down, highest up)`, oldest first. `at` is the bucket's start.
#[allow(clippy::type_complexity)]
pub fn internet_series_bucketed(
    db: &Connection,
    from: i64,
    to: i64,
    bucket: i64,
) -> rusqlite::Result<Vec<(i64, i64, i64, i64, i64)>> {
    let bucket = bucket.max(1);
    let mut ask = db.prepare(
        "SELECT (at / ?2) * ?2, CAST(AVG(down) AS INTEGER), CAST(AVG(up) AS INTEGER), MAX(down), MAX(up) \
         FROM network_samples WHERE mac = ?1 AND at >= ?3 AND at <= ?4 \
         GROUP BY at / ?2 ORDER BY 1 LIMIT ?5",
    )?;
    let found: Vec<(i64, i64, i64, i64, i64)> = ask
        .query_map(params![INTERNET, bucket, from, to, MOST_READINGS], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })?
        .collect::<Result<_, _>>()?;
    Ok(found)
}

/// The ping check the latency line follows, and its readings over a window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Latency {
    /// The host pinged (`ping://` taken off).
    pub host: String,
    /// `(bucket start, average ms, highest ms, lost percent)`, oldest first.
    /// The times are `None` for a bucket where nothing answered.
    pub points: Vec<(i64, Option<i64>, Option<i64>, i64)>,
}

/// Whether a ping host is a name or an address outside the home network: the
/// kind that says how the internet is doing, not just the router.
fn is_outside(host: &str) -> bool {
    match host.trim_matches(['[', ']']).parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => {
            !(ip.is_private() || ip.is_loopback() || ip.is_link_local())
        }
        Ok(std::net::IpAddr::V6(ip)) => !(ip.is_loopback() || ip.is_unique_local()),
        Err(_) => !host.ends_with(".home") && !host.ends_with(".lan") && !host.ends_with(".local"),
    }
}

/// Latency and packet loss over a window, from the Status page's ping checks
/// (one is followed: an outside host if there is one, else the one with the
/// most readings), averaged into `bucket` seconds. `None` when no ping check
/// has been read in the window. The checks are kept a week.
pub fn latency(
    db: &Connection,
    from: i64,
    to: i64,
    bucket: i64,
) -> rusqlite::Result<Option<Latency>> {
    let bucket = bucket.max(STEP);
    let mut pick = db.prepare(
        "SELECT address FROM uptime_checks WHERE address LIKE 'ping://%' AND at >= ?1 AND at <= ?2 \
         GROUP BY address ORDER BY COUNT(*) DESC, address LIMIT 20",
    )?;
    let addresses: Vec<String> = pick
        .query_map(params![from, to], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let hosts: Vec<(String, String)> = addresses
        .into_iter()
        .map(|a| {
            let host = a.trim_start_matches("ping://").to_string();
            (a, host)
        })
        .collect();
    let chosen = hosts
        .iter()
        .find(|(_, host)| is_outside(host))
        .or_else(|| hosts.first());
    let Some((address, host)) = chosen else {
        return Ok(None);
    };
    let mut ask = db.prepare(
        "SELECT (at / ?2) * ?2, \
                CAST(ROUND(AVG(CASE WHEN up = 1 THEN ms END)) AS INTEGER), \
                MAX(CASE WHEN up = 1 THEN ms END), \
                CAST(ROUND(100.0 * SUM(CASE WHEN up = 0 THEN 1 ELSE 0 END) / COUNT(*)) AS INTEGER) \
         FROM uptime_checks WHERE address = ?1 AND at >= ?3 AND at <= ?4 \
         GROUP BY at / ?2 ORDER BY 1 LIMIT ?5",
    )?;
    let points: Vec<(i64, Option<i64>, Option<i64>, i64)> = ask
        .query_map(params![address, bucket, from, to, MOST_READINGS], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<Result<_, _>>()?;
    Ok(Some(Latency {
        host: host.clone(),
        points,
    }))
}

/// How the network was at a moment: what was away, and each link's rate at
/// the reading nearest before it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Then {
    pub away: Vec<String>,
    /// Every device the history says anything about by then (an event, or
    /// a reading then): the rest have no reading for that moment.
    pub known: Vec<String>,
    pub rates: BTreeMap<String, (i64, i64)>,
    /// The reading's time, if there is one.
    pub reading: Option<i64>,
}

pub fn then(db: &Connection, at: i64) -> rusqlite::Result<Then> {
    let mut found = Then::default();
    let mut ask = db.prepare(
        "SELECT e.mac FROM network_events e
          WHERE e.kind = 'offline'
            AND e.id = (SELECT id FROM network_events WHERE mac = e.mac AND at <= ?1
                         ORDER BY at DESC, id DESC LIMIT 1)",
    )?;
    found.away = ask
        .query_map([at], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let mut ask = db.prepare("SELECT DISTINCT mac FROM network_events WHERE at <= ?1")?;
    found.known = ask
        .query_map([at], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    // Only a reading taken about then: into a gap (the internet was down, or
    // nothing was looking) there is none, not an old one dressed as then.
    let reading: Option<i64> = db.query_row(
        "SELECT MAX(at) FROM network_samples WHERE at <= ?1 AND at >= ?1 - ?2",
        params![at, 2 * STEP],
        |row| row.get(0),
    )?;
    if let Some(reading) = reading {
        found.reading = Some(reading);
        let mut ask = db.prepare("SELECT mac, down, up FROM network_samples WHERE at = ?1")?;
        for row in ask.query_map([reading], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })? {
            let (mac, down, up) = row?;
            if !found.known.contains(&mac) {
                found.known.push(mac.clone());
            }
            found.rates.insert(mac, (down, up));
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    use crate::integrations::devices::{Device, Kind, Now};

    fn db() -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        db.pragma_update(None, "foreign_keys", "ON").unwrap();
        crate::db::migrate(&mut db).unwrap();
        db.execute(
            "INSERT INTO app_connections (name, kind, address, created_at) VALUES ('Router', 'openwrt', 'http://192.0.2.1', 1)",
            [],
        )
        .unwrap();
        db
    }

    fn device(mac: &str, kind: Option<Kind>, rate: Option<(i64, i64)>) -> Device {
        Device {
            mac: mac.to_string(),
            name: Some("Thing".to_string()),
            ips: vec!["192.0.2.9".parse().unwrap()],
            kind,
            uplink: None,
            signal: None,
            maker: None,
            name_from: None,
            seen_ago: Some(0),
            announced: Vec::new(),
            now: Now {
                down: rate.map(|r| r.0),
                up: rate.map(|r| r.1),
                ..Default::default()
            },
        }
    }

    fn count(db: &Connection, table: &str) -> i64 {
        db.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn nothing_is_written_while_history_is_off() {
        let mut db = db();
        let home = [device(
            "02:00:00:00:00:01",
            Some(Kind::Router),
            Some((5, 6)),
        )];
        super::super::record(&mut db, "connection:1", &home, 1000).unwrap();
        assert_eq!(days(&db).unwrap(), 0);
        record(&mut db, 1000, true).unwrap();
        assert_eq!(
            count(&db, "network_samples") + count(&db, "network_events"),
            0
        );
    }

    #[test]
    fn the_days_are_kept_within_their_limits() {
        let db = db();
        assert!(set_days(&db, 30).unwrap());
        assert_eq!(days(&db).unwrap(), 30);
        assert!(!set_days(&db, 366).unwrap() && !set_days(&db, -1).unwrap());
        assert_eq!(days(&db).unwrap(), 30);
    }

    #[test]
    fn rates_are_read_each_look_and_the_gateway_is_the_internet() {
        let mut db = db();
        set_days(&db, 7).unwrap();
        let home = [
            device("02:00:00:00:00:01", Some(Kind::Router), Some((500, 60))),
            device("02:00:00:00:00:02", None, Some((20, 3))),
            device("02:00:00:00:00:03", None, None),
        ];
        super::super::record(&mut db, "connection:1", &home, 1000).unwrap();
        record(&mut db, 1000, true).unwrap();
        // The same look twice in a window writes one reading, not two.
        record(&mut db, 1010, true).unwrap();
        assert_eq!(count(&db, "network_samples"), 3);
        let series = internet_series(&db, 0, 2000).unwrap();
        assert_eq!(series, vec![(900, 500, 60)]);
        let then = then(&db, 1500).unwrap();
        assert_eq!(then.rates.get("02:00:00:00:00:02"), Some(&(20, 3)));
        assert!(!then.rates.contains_key("02:00:00:00:00:03"));
    }

    #[test]
    fn a_device_that_goes_away_and_comes_back_is_noted_once_each() {
        let mut db = db();
        set_days(&db, 7).unwrap();
        let home = [device("02:00:00:00:00:02", None, None)];
        super::super::record(&mut db, "connection:1", &home, 1000).unwrap();
        record(&mut db, 1000, true).unwrap();
        assert_eq!(count(&db, "network_events"), 0);
        // Not seen for a while: away, once, however many looks.
        record(&mut db, 1000 + AWAY_AFTER + 10, true).unwrap();
        record(&mut db, 1000 + AWAY_AFTER + 310, true).unwrap();
        let said = events(&db, 0, 100_000).unwrap();
        assert_eq!(said.len(), 1);
        assert!(!said[0].online);
        let gone = then(&db, 1000 + AWAY_AFTER + 400).unwrap();
        assert_eq!(gone.away, vec!["02:00:00:00:00:02".to_string()]);
        // Seen again.
        let back = 1000 + AWAY_AFTER + 600;
        super::super::record(&mut db, "connection:1", &home, back).unwrap();
        record(&mut db, back, true).unwrap();
        assert!(events(&db, 0, 100_000).unwrap().last().unwrap().online);
        assert!(then(&db, back).unwrap().away.is_empty());
    }

    #[test]
    fn when_no_source_answered_nobody_is_said_to_have_gone() {
        let mut db = db();
        set_days(&db, 7).unwrap();
        let home = [device("02:00:00:00:00:02", None, None)];
        super::super::record(&mut db, "connection:1", &home, 1000).unwrap();
        record(&mut db, 1000 + AWAY_AFTER + 10, false).unwrap();
        assert_eq!(count(&db, "network_events"), 0);
    }

    #[test]
    fn a_stale_rate_is_never_written_as_a_fresh_reading() {
        let mut db = db();
        set_days(&db, 7).unwrap();
        let home = [
            device("02:00:00:00:00:01", Some(Kind::Router), Some((500, 60))),
            device("02:00:00:00:00:02", None, Some((20, 3))),
        ];
        super::super::record(&mut db, "connection:1", &home, 1000).unwrap();
        // The source stops answering: the rates it last gave stay stored, but
        // nothing new is written for them, and the map's bar shows the gap.
        record(&mut db, 1000 + 3600, false).unwrap();
        assert_eq!(count(&db, "network_samples"), 0);
        // Answering, but the devices were last seen long ago: still none.
        record(&mut db, 1000 + 3600, true).unwrap();
        assert_eq!(count(&db, "network_samples"), 0);
        record(&mut db, 1000, true).unwrap();
        assert_eq!(count(&db, "network_samples"), 3);
    }

    #[test]
    fn into_a_gap_there_is_no_reading_not_an_old_one() {
        let mut db = db();
        set_days(&db, 7).unwrap();
        let home = [device("02:00:00:00:00:02", None, Some((20, 3)))];
        super::super::record(&mut db, "connection:1", &home, 1000).unwrap();
        record(&mut db, 1000, true).unwrap();
        assert_eq!(then(&db, 1100).unwrap().reading, Some(900));
        let later = then(&db, 1000 + 4 * STEP).unwrap();
        assert_eq!(later.reading, None);
        assert!(later.rates.is_empty());
    }

    #[test]
    fn then_follows_the_events_time_and_knows_who_it_says_nothing_about() {
        let db = db();
        // Written out of order: the newest by time says the device is back.
        for (at, kind) in [(2000, "online"), (1000, "offline")] {
            db.execute(
                "INSERT INTO network_events (at, mac, kind) VALUES (?1, '02:00:00:00:00:02', ?2)",
                rusqlite::params![at, kind],
            )
            .unwrap();
        }
        let then = then(&db, 2500).unwrap();
        assert!(then.away.is_empty());
        assert_eq!(then.known, vec!["02:00:00:00:00:02".to_string()]);
        assert!(super::then(&db, 500).unwrap().known.is_empty());
    }

    #[test]
    fn when_there_are_too_many_events_the_newest_are_kept() {
        let db = db();
        for n in 0..(MOST_EVENTS + 20) {
            db.execute(
                "INSERT INTO network_events (at, mac, kind) VALUES (?1, '02:00:00:00:00:02', 'offline')",
                [n],
            )
            .unwrap();
        }
        let said = events(&db, 0, i64::MAX).unwrap();
        assert_eq!(said.len() as i64, MOST_EVENTS);
        assert_eq!(said.last().unwrap().at, MOST_EVENTS + 19);
        assert!(said.windows(2).all(|pair| pair[0].at < pair[1].at));
    }

    #[test]
    fn old_history_is_dropped_and_an_admin_can_forget_it_all() {
        let mut db = db();
        set_days(&db, 1).unwrap();
        let home = [device("02:00:00:00:00:02", None, Some((1, 1)))];
        super::super::record(&mut db, "connection:1", &home, 1000).unwrap();
        record(&mut db, 1000, true).unwrap();
        assert_eq!(count(&db, "network_samples"), 1);
        super::super::record(&mut db, "connection:1", &home, 1000 + 2 * 86_400).unwrap();
        record(&mut db, 1000 + 2 * 86_400, true).unwrap();
        assert_eq!(count(&db, "network_samples"), 1, "only the new one stays");
        forget_all(&db).unwrap();
        assert_eq!(count(&db, "network_samples"), 0);
    }

    #[test]
    fn long_windows_are_averaged_into_buckets() {
        let db = db();
        for (at, down, up) in [(0, 100, 10), (300, 300, 30), (3600, 500, 50)] {
            db.execute(
                "INSERT INTO network_samples (at, mac, down, up) VALUES (?1, ?2, ?3, ?4)",
                params![at, INTERNET, down, up],
            )
            .unwrap();
        }
        let found = internet_series_bucketed(&db, 0, 10_000, 1800).unwrap();
        assert_eq!(found, vec![(0, 200, 20, 300, 30), (3600, 500, 50, 500, 50)]);
    }

    #[test]
    fn latency_follows_an_outside_ping_check_and_counts_lost_replies() {
        let db = db();
        for (address, at, up, ms) in [
            ("ping://192.168.1.1", 10, 1, Some(1)),
            ("ping://192.168.1.1", 70, 1, Some(1)),
            ("ping://192.168.1.1", 130, 1, Some(1)),
            ("ping://example.net", 10, 1, Some(20)),
            ("ping://example.net", 70, 0, None),
            ("ping://example.net", 130, 1, Some(40)),
            ("https://not-a-ping.example", 10, 1, Some(5)),
        ] {
            db.execute(
                "INSERT INTO uptime_checks (address, at, up, ms) VALUES (?1, ?2, ?3, ?4)",
                params![address, at, up, ms],
            )
            .unwrap();
        }
        let found = latency(&db, 0, 1000, 300).unwrap().unwrap();
        assert_eq!(found.host, "example.net");
        assert_eq!(found.points, vec![(0, Some(30), Some(40), 33)]);
        assert!(latency(&db, 5000, 6000, 300).unwrap().is_none());
    }
}

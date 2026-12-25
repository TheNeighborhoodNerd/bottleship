//! What the containers on each machine used, over time (#519, task 7): kept
//! by the hour for a week and by the day for 90 days, so "busiest
//! containers" can look back past the raw readings. Keyed by machine,
//! container name and time, so a renamed container is a new one and a
//! removed machine takes its history with it.

use std::collections::HashMap;

use ghostship_proto::ContainerUsage;
use rusqlite::Connection;

const HOUR: i64 = 3600;
const DAY: i64 = 86_400;
const MINUTE: i64 = 60;
/// Minutes are kept a day and an hour, so a full day can be drawn.
const MINUTES_KEPT: i64 = DAY + HOUR;
/// Hours are kept this many days, days this many.
const HOURS_KEPT_DAYS: i64 = 7;
const DAYS_KEPT: i64 = 90;

/// What the busiest list is ordered by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    Cpu,
    Memory,
    Network,
    Disk,
}

impl By {
    pub fn key(self) -> &'static str {
        match self {
            By::Cpu => "cpu",
            By::Memory => "memory",
            By::Network => "network",
            By::Disk => "disk",
        }
    }

    /// Anything not understood is the processor.
    pub fn from_key(key: &str) -> Self {
        match key {
            "memory" => By::Memory,
            "network" => By::Network,
            "disk" => By::Disk,
            _ => By::Cpu,
        }
    }
}

/// One container in the busiest list.
#[derive(Debug, Clone, PartialEq)]
pub struct Top {
    pub machine: String,
    pub name: String,
    /// The average over the time asked about: processor share (100 is one
    /// core), memory bytes, or network bytes a second (both ways together).
    pub average: f64,
}

fn number(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

/// Adds one reading's usage to its hour and its day, in whatever
/// transaction the caller is in.
pub fn add(
    db: &Connection,
    machine: &str,
    now: i64,
    usage: &[ContainerUsage],
) -> rusqlite::Result<()> {
    for one in usage {
        let cpu = if one.cpu_percent.is_finite() {
            f64::from(one.cpu_percent).max(0.0)
        } else {
            0.0
        };
        let name: String = one.name.chars().take(100).collect();
        for (table, column, at) in [
            ("container_minutes", "minute", now - now.rem_euclid(MINUTE)),
            ("container_hours", "hour", now - now.rem_euclid(HOUR)),
            ("container_days", "day", now - now.rem_euclid(DAY)),
        ] {
            db.execute(
                &format!(
                    "INSERT INTO {table} (machine_id, name, {column}, cpu_sum, memory_sum, memory_max, receive_sum, send_sum, readings, network_readings, disk_read_sum, disk_write_sum, disk_readings)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6, ?7, 1, ?8, ?9, ?10, ?11)
                     ON CONFLICT (machine_id, name, {column}) DO UPDATE SET
                         cpu_sum = cpu_sum + excluded.cpu_sum,
                         memory_sum = memory_sum + excluded.memory_sum,
                         memory_max = MAX(memory_max, excluded.memory_max),
                         receive_sum = receive_sum + excluded.receive_sum,
                         send_sum = send_sum + excluded.send_sum,
                         readings = readings + 1,
                         network_readings = COALESCE(network_readings, readings) + excluded.network_readings,
                         disk_read_sum = disk_read_sum + excluded.disk_read_sum,
                         disk_write_sum = disk_write_sum + excluded.disk_write_sum,
                         disk_readings = disk_readings + excluded.disk_readings"
                ),
                rusqlite::params![
                    machine,
                    name,
                    at,
                    cpu,
                    number(one.memory_used),
                    // A reading with no network count adds no traffic and isn't counted.
                    number(if one.network_missing { 0 } else { one.receive }),
                    number(if one.network_missing { 0 } else { one.send }),
                    i64::from(!one.network_missing),
                    // Likewise a reading with no block counts.
                    number(one.disk_read.unwrap_or(0)),
                    number(one.disk_write.unwrap_or(0)),
                    i64::from(one.disk_read.is_some() || one.disk_write.is_some())
                ],
            )?;
        }
    }
    Ok(())
}

/// Each container's hours since `since`, oldest first, by name: its average
/// processor share and memory bytes in each.
pub fn recent(
    db: &Connection,
    machine: &str,
    since: i64,
) -> rusqlite::Result<HashMap<String, Vec<(f64, f64)>>> {
    let mut statement = db.prepare(
        "SELECT name, cpu_sum / readings, CAST(memory_sum AS REAL) / readings
         FROM container_hours WHERE machine_id = ?1 AND hour >= ?2 ORDER BY name, hour",
    )?;
    let mut found: HashMap<String, Vec<(f64, f64)>> = HashMap::new();
    let rows = statement.query_map(rusqlite::params![machine, since], |row| {
        Ok((row.get::<_, String>(0)?, (row.get(1)?, row.get(2)?)))
    })?;
    for row in rows {
        let (name, hour) = row?;
        found.entry(name).or_default().push(hour);
    }
    Ok(found)
}

/// One container's minutes since `since`, oldest first: its average processor
/// share and memory bytes in each.
pub type Minutes = Vec<(f64, f64)>;

/// Each container's minutes since `since` (up to a day and an hour back), oldest first,
/// by name; `thin` of 1 keeps every minute, 5 takes the average of each five.
pub fn minutes(
    db: &Connection,
    machine: &str,
    since: i64,
    thin: i64,
) -> rusqlite::Result<HashMap<String, Minutes>> {
    let thin = thin.max(1) * MINUTE;
    let mut statement = db.prepare(
        "SELECT name, SUM(cpu_sum) / SUM(readings), CAST(SUM(memory_sum) AS REAL) / SUM(readings)
         FROM container_minutes WHERE machine_id = ?1 AND minute >= ?2
         GROUP BY name, minute / ?3 ORDER BY name, minute / ?3",
    )?;
    let mut found: HashMap<String, Minutes> = HashMap::new();
    let rows = statement.query_map(rusqlite::params![machine, since, thin], |row| {
        Ok((row.get::<_, String>(0)?, (row.get(1)?, row.get(2)?)))
    })?;
    for row in rows {
        let (name, minute) = row?;
        found.entry(name).or_default().push(minute);
    }
    Ok(found)
}

/// The last day of every container's use, for a trend line: by the five
/// minutes once the host's minute history reaches back about a day, else by
/// the hour (a history that just started would show minutes as a whole day).
pub fn last_day(
    db: &Connection,
    machine: &str,
    now: i64,
) -> rusqlite::Result<HashMap<String, Minutes>> {
    let oldest: Option<i64> = db
        .prepare("SELECT MIN(minute) FROM container_minutes WHERE machine_id = ?1")?
        .query_row([machine], |row| row.get(0))?;
    if oldest.is_none_or(|oldest| oldest > now - DAY + HOUR) {
        return recent(db, machine, now - DAY);
    }
    minutes(db, machine, now - DAY, 5)
}

/// Minutes older than a day and an hour, hours older than a week and days
/// older than 90 go.
pub fn tidy(db: &Connection, now: i64) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM container_minutes WHERE minute < ?1",
        [now - MINUTES_KEPT],
    )?;
    db.execute(
        "DELETE FROM container_hours WHERE hour < ?1",
        [now - HOURS_KEPT_DAYS * DAY],
    )?;
    db.execute(
        "DELETE FROM container_days WHERE day < ?1",
        [now - DAYS_KEPT * DAY],
    )?;
    Ok(())
}

/// The busiest containers since `since`: at most ten, for one machine or
/// all of them. A week or less is read from the hours, more from the days.
pub fn top(
    db: &Connection,
    machine: Option<&str>,
    now: i64,
    since: i64,
    by: By,
) -> rusqlite::Result<Vec<Top>> {
    let (table, column) = if now - since <= HOURS_KEPT_DAYS * DAY {
        ("container_hours", "hour")
    } else {
        ("container_days", "day")
    };
    let value = match by {
        By::Cpu => "SUM(u.cpu_sum) / SUM(u.readings)",
        By::Memory => "CAST(SUM(u.memory_sum) AS REAL) / SUM(u.readings)",
        By::Network => {
            "CAST(SUM(u.receive_sum + u.send_sum) AS REAL) / SUM(COALESCE(u.network_readings, u.readings))"
        }
        By::Disk => "CAST(SUM(u.disk_read_sum + u.disk_write_sum) AS REAL) / SUM(u.disk_readings)",
    };
    // A container no reading gave a network (or block) count for is not in
    // that list (it would only be a 0 that reads as "no traffic").
    let counted = match by {
        By::Network => "HAVING SUM(COALESCE(u.network_readings, u.readings)) > 0",
        By::Disk => "HAVING SUM(u.disk_readings) > 0",
        By::Cpu | By::Memory => "",
    };
    let mut statement = db.prepare(&format!(
        "SELECT m.name, u.name, {value} AS average
           FROM {table} u JOIN machines m ON m.id = u.machine_id
          WHERE u.{column} >= ?1 AND (?2 IS NULL OR u.machine_id = ?2)
          GROUP BY u.machine_id, u.name {counted}
          ORDER BY average DESC, m.name, u.name LIMIT 10"
    ))?;
    let rows = statement.query_map((since, machine), |row| {
        Ok(Top {
            machine: row.get(0)?,
            name: row.get(1)?,
            average: row.get(2)?,
        })
    })?;
    rows.collect()
}

/// How many days until a disk is full, from its fullest share (0 to 1) on
/// each of the last days, oldest first: a straight line, only with three
/// days or more, only if it is growing, and nothing past a year.
pub fn days_until_full(days: &[(i64, f64)]) -> Option<i64> {
    let recent: Vec<&(i64, f64)> = days.iter().rev().take(7).collect();
    if recent.len() < 3 {
        return None;
    }
    #[allow(clippy::cast_precision_loss)]
    let n = recent.len() as f64;
    let xs: Vec<f64> = recent
        .iter()
        .map(|(day, _)| {
            #[allow(clippy::cast_precision_loss)]
            let x = (*day as f64) / DAY as f64;
            x
        })
        .collect();
    let ys: Vec<f64> = recent.iter().map(|(_, share)| *share).collect();
    let mean_x = xs.iter().sum::<f64>() / n;
    let mean_y = ys.iter().sum::<f64>() / n;
    let spread: f64 = xs.iter().map(|x| (x - mean_x).powi(2)).sum();
    if spread <= f64::EPSILON {
        return None;
    }
    let slope = xs
        .iter()
        .zip(&ys)
        .map(|(x, y)| (x - mean_x) * (y - mean_y))
        .sum::<f64>()
        / spread;
    if !slope.is_finite() || slope <= 1e-6 {
        return None;
    }
    let latest = days.last().map_or(0.0, |(_, share)| *share);
    let left = ((1.0 - latest) / slope).ceil();
    if !left.is_finite() || left > 365.0 {
        return None;
    }
    #[allow(clippy::cast_possible_truncation)]
    Some(left.max(0.0) as i64)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn db() -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        for (id, name) in [("machine-01", "Media box"), ("machine-02", "Dev box")] {
            db.execute(
                "INSERT INTO machines (id, name, hostname, version, os, arch, allowed, made_at)
                 VALUES (?1, ?2, '', '', '', '', '', 0)",
                (id, name),
            )
            .unwrap();
        }
        db
    }

    fn used(name: &str, cpu: f32, memory: u64) -> ContainerUsage {
        ContainerUsage {
            name: name.into(),
            cpu_percent: cpu,
            memory_used: memory,
            memory_limit: 0,
            receive: 100,
            send: 50,
            network_missing: false,
            disk_read: Some(300),
            disk_write: Some(100),
        }
    }

    #[test]
    fn top_ten_is_per_machine_and_name() {
        let db = db();
        let now = 10 * DAY + 5 * HOUR;
        add(
            &db,
            "machine-01",
            now,
            &[used("jellyfin", 40.0, 1000), used("sonarr", 3.0, 500)],
        )
        .unwrap();
        add(&db, "machine-01", now + 10, &[used("jellyfin", 60.0, 1000)]).unwrap();
        add(&db, "machine-02", now, &[used("jellyfin", 5.0, 100)]).unwrap();
        let all = top(&db, None, now + 20, now - DAY, By::Cpu).unwrap();
        // The same name on two machines is two rows, and the average is
        // over the readings it had.
        assert_eq!(all.len(), 3, "{all:?}");
        assert_eq!(
            (all[0].machine.as_str(), all[0].name.as_str()),
            ("Media box", "jellyfin")
        );
        assert!((all[0].average - 50.0).abs() < 1e-9);
        let one = top(&db, Some("machine-02"), now + 20, now - DAY, By::Cpu).unwrap();
        assert_eq!(one.len(), 1);
        let memory = top(&db, None, now + 20, now - DAY, By::Memory).unwrap();
        assert!((memory[0].average - 1000.0).abs() < 1e-9);
        let network = top(&db, Some("machine-01"), now + 20, now - DAY, By::Network).unwrap();
        assert!((network[0].average - 150.0).abs() < 1e-9);
    }

    #[test]
    fn readings_with_no_network_count_are_left_out_of_the_network_average() {
        let db = db();
        let now = 10 * DAY + 5 * HOUR;
        let none = |name: &str| ContainerUsage {
            network_missing: true,
            receive: 0,
            send: 0,
            ..used(name, 1.0, 1)
        };
        // One container has a count (150 B/s both ways) in two of three
        // readings; the other never has one.
        add(
            &db,
            "machine-01",
            now,
            &[used("web", 1.0, 1), none("host-net")],
        )
        .unwrap();
        add(
            &db,
            "machine-01",
            now + 10,
            &[none("web"), none("host-net")],
        )
        .unwrap();
        add(
            &db,
            "machine-01",
            now + 20,
            &[used("web", 1.0, 1), none("host-net")],
        )
        .unwrap();
        let network = top(&db, Some("machine-01"), now + 30, now - DAY, By::Network).unwrap();
        // The average is over the two readings that had a count, and the
        // container with none is not listed as a 0.
        assert_eq!(network.len(), 1, "{network:?}");
        assert_eq!(network[0].name, "web");
        assert!((network[0].average - 150.0).abs() < 1e-9, "{network:?}");
        // The other lists still have both.
        assert_eq!(
            top(&db, Some("machine-01"), now + 30, now - DAY, By::Cpu)
                .unwrap()
                .len(),
            2
        );
    }

    #[test]
    fn disk_speed_is_averaged_over_the_readings_with_block_counts() {
        let db = db();
        let now = 10 * DAY + 5 * HOUR;
        let none = |name: &str| ContainerUsage {
            disk_read: None,
            disk_write: None,
            ..used(name, 1.0, 1)
        };
        add(
            &db,
            "machine-01",
            now,
            &[used("db", 1.0, 1), none("old-ghostship")],
        )
        .unwrap();
        add(
            &db,
            "machine-01",
            now + 10,
            &[none("db"), none("old-ghostship")],
        )
        .unwrap();
        let disk = top(&db, Some("machine-01"), now + 20, now - DAY, By::Disk).unwrap();
        // 300 read and 100 written a second in the one reading that had counts.
        assert_eq!(disk.len(), 1, "{disk:?}");
        assert_eq!(disk[0].name, "db");
        assert!((disk[0].average - 400.0).abs() < 1e-9, "{disk:?}");
        assert_eq!(By::from_key("disk"), By::Disk);
        assert_eq!(By::Disk.key(), "disk");
    }

    #[test]
    fn a_renamed_container_is_a_new_one() {
        let db = db();
        let now = 10 * DAY;
        add(&db, "machine-01", now, &[used("old-name", 10.0, 1)]).unwrap();
        add(&db, "machine-01", now + 10, &[used("new-name", 10.0, 1)]).unwrap();
        let rows = top(&db, None, now + 20, now - DAY, By::Cpu).unwrap();
        assert_eq!(rows.len(), 2);
    }

    #[test]
    fn a_long_look_reads_the_days() {
        let db = db();
        let now = 80 * DAY;
        add(&db, "machine-01", now - 60 * DAY, &[used("old", 90.0, 1)]).unwrap();
        // 60 days back is past the hours (a week), so only the days know.
        let rows = top(&db, None, now, now - 90 * DAY, By::Cpu).unwrap();
        assert_eq!(rows.len(), 1);
        let week = top(&db, None, now, now - 7 * DAY, By::Cpu).unwrap();
        assert!(week.is_empty());
    }

    #[test]
    fn minutes_are_read_oldest_first_and_thinned() {
        let db = db();
        let now = 10 * DAY;
        for step in 0u8..10 {
            add(
                &db,
                "machine-01",
                now + i64::from(step) * MINUTE,
                &[used("jellyfin", 10.0 * f32::from(step + 1), 1000)],
            )
            .unwrap();
        }
        let every = minutes(&db, "machine-01", now, 1).unwrap();
        let line = &every["jellyfin"];
        assert_eq!(line.len(), 10);
        assert!(line[0].0 < line[9].0);
        let fives = minutes(&db, "machine-01", now, 5).unwrap();
        assert_eq!(fives["jellyfin"].len(), 2);
        assert!(minutes(&db, "machine-01", now + DAY, 1).unwrap().is_empty());
        assert!(minutes(&db, "machine-02", now, 1).unwrap().is_empty());
    }

    #[test]
    fn the_last_day_comes_from_the_hours_until_the_minutes_reach_back_a_day() {
        let db = db();
        let now = 10 * DAY;
        for hours_ago in (0..24).rev() {
            add(
                &db,
                "machine-01",
                now - hours_ago * HOUR,
                &[used("jellyfin", 10.0, 1000)],
            )
            .unwrap();
        }
        // Just updated: the hours reach back a day, the minutes only a little.
        db.execute(
            "DELETE FROM container_minutes WHERE minute < ?1",
            [now - 2 * HOUR],
        )
        .unwrap();
        assert_eq!(
            last_day(&db, "machine-01", now).unwrap()["jellyfin"].len(),
            24
        );
        // A day later the minutes are enough: two an hour show as two points.
        let later = now + DAY;
        for half_hours_ago in (0..48).rev() {
            add(
                &db,
                "machine-01",
                later - half_hours_ago * 30 * MINUTE,
                &[used("jellyfin", 10.0, 1000)],
            )
            .unwrap();
        }
        assert_eq!(
            last_day(&db, "machine-01", later).unwrap()["jellyfin"].len(),
            49
        );
    }

    #[test]
    fn removing_a_machine_removes_its_usage() {
        let db = db();
        add(&db, "machine-01", DAY, &[used("a", 1.0, 1)]).unwrap();
        db.execute("DELETE FROM machines WHERE id = 'machine-01'", [])
            .unwrap();
        for table in ["container_minutes", "container_hours", "container_days"] {
            let left: i64 = db
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                    row.get(0)
                })
                .unwrap();
            assert_eq!(left, 0, "{table}");
        }
    }

    #[test]
    fn tidy_drops_old_hours_and_days() {
        let db = db();
        let now = 200 * DAY;
        add(&db, "machine-01", now - 10 * DAY, &[used("a", 1.0, 1)]).unwrap();
        add(&db, "machine-01", now - 100 * DAY, &[used("b", 1.0, 1)]).unwrap();
        add(&db, "machine-01", now, &[used("c", 1.0, 1)]).unwrap();
        tidy(&db, now).unwrap();
        let hours: i64 = db
            .query_row("SELECT COUNT(*) FROM container_hours", [], |r| r.get(0))
            .unwrap();
        let days: i64 = db
            .query_row("SELECT COUNT(*) FROM container_days", [], |r| r.get(0))
            .unwrap();
        assert_eq!(hours, 1, "only today's hour stays");
        assert_eq!(days, 2, "10 days old stays, 100 days old goes");
    }

    #[test]
    fn a_shrinking_disk_has_no_full_date() {
        let days = [(1, 0.9), (2, 0.8), (3, 0.7), (4, 0.6)].map(|(d, s)| (d * DAY, s));
        assert_eq!(days_until_full(&days), None);
        let flat = [(1, 0.5), (2, 0.5), (3, 0.5)].map(|(d, s)| (d * DAY, s));
        assert_eq!(days_until_full(&flat), None);
    }

    #[test]
    fn two_days_of_readings_give_no_full_date() {
        let days = [(1, 0.5), (2, 0.6)].map(|(d, s)| (d * DAY, s));
        assert_eq!(days_until_full(&days), None);
    }

    #[test]
    fn a_growing_disk_says_how_long_and_nothing_past_a_year() {
        // One point of a hundred a day, at 90%: ten days left.
        let days = [(1, 0.87), (2, 0.88), (3, 0.89), (4, 0.90)].map(|(d, s)| (d * DAY, s));
        assert_eq!(days_until_full(&days), Some(10));
        // A hair of growth is more than a year away: nothing said.
        let slow = [(1, 0.5000), (2, 0.5001), (3, 0.5002)].map(|(d, s)| (d * DAY, s));
        assert_eq!(days_until_full(&slow), None);
    }
}

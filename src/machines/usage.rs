//! What the containers on each machine used, over time (#519, task 7): kept
//! by the hour for a week and by the day for 90 days, so "busiest
//! containers" can look back past the raw readings. Keyed by machine,
//! container name and time, so a renamed container is a new one and a
//! removed machine takes its history with it.

use ghostship_proto::ContainerUsage;
use rusqlite::Connection;

const HOUR: i64 = 3600;
const DAY: i64 = 86_400;
/// Hours are kept this many days, days this many.
const HOURS_KEPT_DAYS: i64 = 7;
const DAYS_KEPT: i64 = 90;

/// What the busiest list is ordered by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    Cpu,
    Memory,
    Network,
}

impl By {
    pub fn key(self) -> &'static str {
        match self {
            By::Cpu => "cpu",
            By::Memory => "memory",
            By::Network => "network",
        }
    }

    /// Anything not understood is the processor.
    pub fn from_key(key: &str) -> Self {
        match key {
            "memory" => By::Memory,
            "network" => By::Network,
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
            ("container_hours", "hour", now - now.rem_euclid(HOUR)),
            ("container_days", "day", now - now.rem_euclid(DAY)),
        ] {
            db.execute(
                &format!(
                    "INSERT INTO {table} (machine_id, name, {column}, cpu_sum, memory_sum, memory_max, receive_sum, send_sum, readings)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6, ?7, 1)
                     ON CONFLICT (machine_id, name, {column}) DO UPDATE SET
                         cpu_sum = cpu_sum + excluded.cpu_sum,
                         memory_sum = memory_sum + excluded.memory_sum,
                         memory_max = MAX(memory_max, excluded.memory_max),
                         receive_sum = receive_sum + excluded.receive_sum,
                         send_sum = send_sum + excluded.send_sum,
                         readings = readings + 1"
                ),
                rusqlite::params![
                    machine,
                    name,
                    at,
                    cpu,
                    number(one.memory_used),
                    number(one.receive),
                    number(one.send)
                ],
            )?;
        }
    }
    Ok(())
}

/// Hours older than a week and days older than 90 go.
pub fn tidy(db: &Connection, now: i64) -> rusqlite::Result<()> {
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
        By::Network => "CAST(SUM(u.receive_sum + u.send_sum) AS REAL) / SUM(u.readings)",
    };
    let mut statement = db.prepare(&format!(
        "SELECT m.name, u.name, {value} AS average
           FROM {table} u JOIN machines m ON m.id = u.machine_id
          WHERE u.{column} >= ?1 AND (?2 IS NULL OR u.machine_id = ?2)
          GROUP BY u.machine_id, u.name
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
    fn removing_a_machine_removes_its_usage() {
        let db = db();
        add(&db, "machine-01", DAY, &[used("a", 1.0, 1)]).unwrap();
        db.execute("DELETE FROM machines WHERE id = 'machine-01'", [])
            .unwrap();
        for table in ["container_hours", "container_days"] {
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

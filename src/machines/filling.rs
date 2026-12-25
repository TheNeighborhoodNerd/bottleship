//! A disk that will be full soon (0.0.6): from the hours kept for the 30-day
//! charts, how fast it has been filling lately, and how many days are left at
//! that pace.

use std::collections::BTreeMap;

use rusqlite::Connection;

use super::{conditions, told, words};
use crate::events::EventKind;

const HOUR: i64 = 60 * 60;
const DAY: i64 = 24 * HOUR;
/// The days looked at, and the fewest that say anything.
const LOOKED_AT: usize = 14;
const FEWEST: usize = 7;
/// Told when fewer days than this are left; news again after as long, or
/// once more than [`ENOUGH`] were left in between.
const SOON: f64 = 14.0;
const ENOUGH: f64 = 21.0;
const EVERY: i64 = 14 * DAY;

/// One hour of one disk: when, what is used of it, and its size.
type Point = (i64, f64, f64);

/// Looks at every host's disks: told once when one will be full within two
/// weeks. Called by the hourly tidy, after the hours are summed.
pub(super) fn look(db: &Connection, now: i64) -> rusqlite::Result<()> {
    let machines: Vec<(String, String)> = db
        .prepare("SELECT id, name FROM machines WHERE ghostship_key IS NOT NULL")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (machine, name) in machines {
        for (disk, points) in hours_of(db, &machine, now)? {
            // A host that has been off says nothing about today.
            let Some(&(_, used, total)) = points.last().filter(|(at, ..)| *at > now - DAY) else {
                continue;
            };
            let what = ["disk:", &disk].concat();
            let left = pace(&points).map(|pace| (total - used).max(0.0) / pace);
            match left {
                Some(days) if days < SOON => {
                    if told::due(db, &machine, &what, EVERY, now)? {
                        let said = words::disk_full_soon(&name, &disk, days, used * 100.0 / total);
                        if conditions::alert(
                            db,
                            &machine,
                            &name,
                            EventKind::DiskFullSoon,
                            &said,
                            now,
                        )? {
                            told::note(db, &machine, &what, None, now)?;
                        }
                    }
                }
                Some(days) if days < ENOUGH => {}
                _ => told::forget(db, &machine, &what)?,
            }
        }
    }
    Ok(())
}

/// Each disk's hours of the last two weeks, oldest first.
fn hours_of(
    db: &Connection,
    machine: &str,
    now: i64,
) -> rusqlite::Result<BTreeMap<String, Vec<Point>>> {
    let since = now - (i64::try_from(LOOKED_AT).unwrap_or(14) + 1) * DAY;
    let mut found: BTreeMap<String, Vec<Point>> = BTreeMap::new();
    let mut statement = db.prepare(
        "SELECT json_extract(disk.value, '$.name'), h.hour,
                json_extract(disk.value, '$.used'), json_extract(disk.value, '$.total')
           FROM machine_stats_hours h, json_each(h.reading, '$.disks') AS disk
          WHERE h.machine_id = ?1 AND h.highest = 0 AND h.hour >= ?2 AND json_valid(h.reading)
          ORDER BY h.hour",
    )?;
    let rows = statement.query_map((machine, since), |row| {
        Ok((
            row.get::<_, Option<String>>(0)?.unwrap_or_default(),
            (
                row.get(1)?,
                row.get::<_, Option<f64>>(2)?.unwrap_or(0.0),
                row.get::<_, Option<f64>>(3)?.unwrap_or(0.0),
            ),
        ))
    })?;
    for row in rows {
        let (name, point) = row?;
        if !name.is_empty() && point.2 > 0.0 {
            found.entry(name).or_default().push(point);
        }
    }
    Ok(found)
}

/// How much a day a disk has been filling lately, or `None` when it hasn't,
/// or when too few days are known. The lower of two: the middle one of the
/// days' changes (so one big copy isn't taken for a pace), and the change
/// over all of them (so a folder that is emptied every week isn't either).
fn pace(points: &[Point]) -> Option<f64> {
    let &(last, _, size) = points.last()?;
    // The same hour of each day before, newest first, as long as the disk
    // had this size. A day that is missing is stepped over.
    let mut days: Vec<(f64, f64)> = Vec::new();
    for back in 0..=i64::try_from(LOOKED_AT).ok()? {
        let at = last - back * DAY;
        let near = points
            .iter()
            .rev()
            .find(|(hour, ..)| *hour <= at && *hour > at - DAY / 2);
        let Some(&(hour, used, total)) = near else {
            continue;
        };
        if (total - size).abs() > size / 100.0 {
            break;
        }
        #[allow(clippy::cast_precision_loss)]
        days.push(((last - hour) as f64 / DAY as f64, used));
    }
    if days.len() < FEWEST {
        return None;
    }
    let mut changes: Vec<f64> = days
        .windows(2)
        .filter_map(|pair| match pair {
            [(newer, now), (older, before)] => Some((now - before) / (older - newer)),
            _ => None,
        })
        .collect();
    changes.sort_by(f64::total_cmp);
    let middle = *changes.get(changes.len() / 2)?;
    let (first, last) = (days.last()?, days.first()?);
    let whole = (last.1 - first.1) / (first.0 - last.0);
    let pace = middle.min(whole);
    (pace > 0.0).then_some(pace)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    const NOW: i64 = 400 * DAY;

    /// One point a day at the same hour, the last one an hour ago.
    fn daily(used: &[f64]) -> Vec<Point> {
        let days = i64::try_from(used.len()).unwrap();
        used.iter()
            .enumerate()
            .map(|(n, used)| {
                let back = days - 1 - i64::try_from(n).unwrap();
                (NOW - HOUR - back * DAY, *used, 1000.0)
            })
            .collect()
    }

    #[test]
    fn a_steady_disk_has_a_pace_and_one_big_copy_has_not() {
        let steady: Vec<f64> = (0..14).map(|n| 500.0 + f64::from(n) * 20.0).collect();
        assert_eq!(pace(&daily(&steady)), Some(20.0));
        // Three days known: nothing is said yet.
        assert_eq!(pace(&daily(&[500.0, 600.0, 700.0])), None);
        // A copy of 400 one day, still otherwise.
        let mut copied = vec![300.0; 7];
        copied.extend([700.0; 7]);
        assert_eq!(pace(&daily(&copied)), None);
        // Filled for six days and emptied, over and over.
        let emptied: Vec<f64> = (0..15).map(|n| 500.0 + f64::from(n % 7) * 30.0).collect();
        let over_it_all = pace(&daily(&emptied)).unwrap_or(0.0);
        assert!(over_it_all < 5.0, "{over_it_all}");
        // Getting emptier.
        let emptier: Vec<f64> = (0..14).map(|n| 900.0 - f64::from(n) * 5.0).collect();
        assert_eq!(pace(&daily(&emptier)), None);
    }

    #[test]
    fn a_disk_nearly_full_is_told_once() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        let (id, _) = super::super::add(&db, "media-box", 0).unwrap().unwrap();
        db.execute(
            "UPDATE machines SET ghostship_key = zeroblob(32) WHERE id = ?1",
            [&id],
        )
        .unwrap();
        // 780 of 1000 used, 24 more each day: about nine days left.
        for back in 0..14 {
            let used = 780 - back * 24;
            db.execute(
                "INSERT INTO machine_stats_hours (machine_id, hour, highest, reading)
                 VALUES (?1, ?2, 0, ?3)",
                (
                    &id,
                    NOW - HOUR - back * DAY,
                    format!(
                        r#"{{"disks":[{{"name":"films","used":{used},"total":1000}},{{"name":"system","used":100,"total":1000}}]}}"#
                    ),
                ),
            )
            .unwrap();
        }
        look(&db, NOW).unwrap();
        look(&db, NOW + HOUR).unwrap();
        let told: Vec<String> = db
            .prepare("SELECT subject FROM event_outbox WHERE kind = 'disk_full_soon'")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            told,
            ["media-box: the disk “films” will be full in about 9 days. It is 78% full."]
        );
        // Off for days: old figures are not today's news.
        db.execute("DELETE FROM machine_told", []).unwrap();
        look(&db, NOW + 3 * DAY).unwrap();
        let count: i64 = db
            .query_row("SELECT COUNT(*) FROM machine_told", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 0);
    }
}

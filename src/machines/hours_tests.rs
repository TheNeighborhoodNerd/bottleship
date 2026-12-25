use rusqlite::Connection;

use super::{KEPT_DAYS, readings, tidy};
use crate::machines::Pick;

const DAY: i64 = 86_400;

fn db() -> Result<Connection, Box<dyn std::error::Error>> {
    let mut db = Connection::open_in_memory()?;
    crate::db::migrate(&mut db)?;
    db.execute(
        "INSERT INTO machines (id, name, hostname, version, os, arch, allowed, made_at)
         VALUES ('machine-01', 'Media box', '', '', '', '', '', 0)",
        [],
    )?;
    Ok(db)
}

fn add(db: &Connection, at: i64, cpu: f64, container: f64) -> rusqlite::Result<usize> {
    let usage = format!(
        r#"[{{"name":"web","cpu_percent":{container},"memory_used":100,"memory_limit":0,"receive":10,"send":20}}]"#
    );
    db.execute(
        "INSERT INTO machine_stats
             (machine_id, at, cpu, memory_used, memory_total, load1, uptime, disks, temperatures, container_usage)
         VALUES ('machine-01', ?1, ?2, 50, 100, 1.0, 1, '[]', '[]', ?3)",
        (at, cpu, usage),
    )
}

#[test]
fn a_finished_hour_is_kept_once_with_its_average_and_highest()
-> Result<(), Box<dyn std::error::Error>> {
    let db = db()?;
    let start = 100 * DAY;
    add(&db, start + 10, 10.0, 2.0)?;
    add(&db, start + 40, 30.0, 6.0)?;
    // The hour now running is not summed, but still drawn.
    add(&db, start + 3600 + 5, 50.0, 1.0)?;
    tidy(&db, start + 3600 + 60)?;
    tidy(&db, start + 3600 + 90)?;
    let rows: i64 = db.query_row("SELECT COUNT(*) FROM machine_stats_hours", [], |r| r.get(0))?;
    assert_eq!(rows, 2, "one average and one highest");
    for (pick, cpu, container) in [(Pick::Average, 20.0, 4.0), (Pick::Highest, 30.0, 6.0)] {
        let found = readings(&db, "machine-01", start - DAY, pick)?;
        assert_eq!(found.len(), 2, "{pick:?}");
        let first = found.first().ok_or("nothing")?;
        assert!((first.cpu - cpu).abs() < 0.001, "{pick:?} {}", first.cpu);
        let usage = first.container_usage.first().ok_or("no container")?;
        assert!((f64::from(usage.cpu_percent) - container).abs() < 0.001);
    }
    Ok(())
}

#[test]
fn a_kept_hour_carries_the_longer_load_and_the_file_cache() -> Result<(), Box<dyn std::error::Error>>
{
    let db = db()?;
    let start = 100 * DAY;
    for (at, five, cache) in [(10, 1.0, 100), (40, 3.0, 300)] {
        db.execute(
            "INSERT INTO machine_stats
                 (machine_id, at, cpu, memory_used, memory_total, load1, load5, load15, memory_cache, uptime, disks, temperatures)
             VALUES ('machine-01', ?1, 1.0, 50, 1000, 1.0, ?2, 2.0, ?3, 1, '[]', '[]')",
            (start + at, five, cache),
        )?;
    }
    // An hour made before they were kept has none.
    add(&db, start + 3600 + 10, 1.0, 1.0)?;
    tidy(&db, start + 7200 + 60)?;
    for (pick, five, cache) in [(Pick::Average, 2.0, 200), (Pick::Highest, 3.0, 300)] {
        let found = readings(&db, "machine-01", start - DAY, pick)?;
        let first = found.first().ok_or("nothing")?;
        assert_eq!(first.load5, Some(five), "{pick:?}");
        assert_eq!(first.load15, Some(2.0), "{pick:?}");
        assert_eq!(first.memory_cache, Some(cache), "{pick:?}");
        let old = found.get(1).ok_or("no old hour")?;
        assert_eq!((old.load5, old.memory_cache), (None, None), "{pick:?}");
    }
    Ok(())
}

#[test]
fn hours_past_thirty_days_go() -> Result<(), Box<dyn std::error::Error>> {
    let db = db()?;
    let start = 100 * DAY;
    add(&db, start, 1.0, 1.0)?;
    tidy(&db, start + 3700)?;
    db.execute("DELETE FROM machine_stats", [])?;
    tidy(&db, start + (KEPT_DAYS + 1) * DAY)?;
    let rows: i64 = db.query_row("SELECT COUNT(*) FROM machine_stats_hours", [], |r| r.get(0))?;
    assert_eq!(rows, 0);
    Ok(())
}

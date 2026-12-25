//! History of widgets' numbers (step 49b, f135): the numbers a read works
//! out exactly (a summary's `count` and its `sums`), kept like Ghostship's
//! readings: every reading [`READINGS_DAYS`] days, then a daily summary
//! [`SUMMARY_DAYS`] days.
//!
//! Who may see a tile's history is decided where it is read
//! ([`crate::dashboards::Dashboards::tile_history`]), with the same checks
//! as the tile itself.

use std::time::Duration;

use rusqlite::{Connection, OptionalExtension};
use sha2::Digest;

use crate::db::Db;

pub mod rules;
pub mod words;

/// Every reading is kept this long, then only the daily summary.
pub const READINGS_DAYS: i64 = 7;
/// Daily summaries are kept this long.
pub const SUMMARY_DAYS: i64 = 90;
/// The most numbers kept for one tile; more are not kept.
pub const MAX_SERIES_PER_TILE: i64 = 16;
/// The most numbers kept in all; more are not kept.
pub const MAX_SERIES: i64 = 200;
/// The longest name a number may have (a sum's name in a file).
pub const MAX_NAME_CHARS: usize = 64;
/// The fewest seconds between two kept readings of one number.
pub const KEEP_EVERY: i64 = 60;
const DAY: i64 = 24 * 60 * 60;

/// One number from one read of a widget.
#[derive(Debug, Clone, PartialEq)]
pub struct Number {
    /// The read's place in its integration's file (0, 1, …).
    pub read: usize,
    /// `count`, or the name of one of the read's sums.
    pub name: String,
    pub value: f64,
}

/// One kept number of a tile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Series {
    pub id: i64,
    pub read: i64,
    pub name: String,
}

/// One number's history: its last 24 hours, and its daily summaries.
#[derive(Debug, Clone, PartialEq)]
pub struct NumberHistory {
    pub series: Series,
    /// Its alert rules (step 49c).
    pub rules: Vec<rules::Rule>,
    pub day: Vec<(i64, f64)>,
    pub days: Vec<Day>,
}

/// One day's summary of one number.
#[derive(Debug, Clone, PartialEq)]
pub struct Day {
    pub day: i64,
    pub average: f64,
    pub low: f64,
    pub high: f64,
}

/// A read's numbers, and the integration file (key and version) that made
/// them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Kept {
    pub file: String,
    pub numbers: Vec<Number>,
}

/// What a tile reads, as kept: a digest of the app, the address and the
/// integration file's version, so a tile moved to another app or address,
/// or read with a changed file (whose reads may have moved), starts a new
/// history instead of joining two different numbers in one graph.
pub fn source(service: &str, fetch_from: &str, file: &str) -> Vec<u8> {
    let mut hasher = sha2::Sha256::new();
    for part in [service, fetch_from, file] {
        hasher.update(part.as_bytes());
        hasher.update([0]);
    }
    hasher.finalize().to_vec()
}

/// The app and address alone, as kept: numbers of the same place read
/// with another version of the file keep their alert rules (step 49c).
pub fn place(service: &str, fetch_from: &str) -> Vec<u8> {
    let mut hasher = sha2::Sha256::new();
    for part in [service, fetch_from] {
        hasher.update(part.as_bytes());
        hasher.update([0]);
    }
    hasher.finalize().to_vec()
}

fn name_ok(name: &str) -> bool {
    !name.is_empty() && name.chars().count() <= MAX_NAME_CHARS
}

/// [`record`] in a savepoint of its own, inside the caller's transaction:
/// if any of it fails, all of it is undone, and the rest of the
/// transaction (the tile's lines) goes on.
pub fn record_apart(
    db: &Connection,
    tile: i64,
    (source, place): (&[u8], &[u8]),
    numbers: &[Number],
    now: i64,
) -> rusqlite::Result<()> {
    db.execute_batch("SAVEPOINT number_history")?;
    match record_at(db, tile, (source, Some(place)), numbers, now) {
        Ok(()) => db.execute_batch("RELEASE number_history"),
        Err(error) => {
            db.execute_batch("ROLLBACK TO number_history; RELEASE number_history")?;
            Err(error)
        }
    }
}

/// Whether [`MAX_SERIES`] numbers are kept, so no new ones are.
pub fn full(db: &Connection) -> rusqlite::Result<bool> {
    let in_all: i64 = db.query_row("SELECT COUNT(*) FROM number_series", [], |row| row.get(0))?;
    Ok(in_all >= MAX_SERIES)
}

/// Keeps a tile's numbers from one whole read of `source`. Numbers it read
/// from another app, address or file before are forgotten. A number this
/// read didn't make (a file changed, or one odd answer) is marked missing,
/// and [`tidy`] forgets it once it has been missing [`READINGS_DAYS`] days,
/// so one odd read never wipes 90 days. Past the caps, new numbers are not
/// kept. At most one reading a minute
/// per number: times are kept to the minute, and a second in the same
/// minute is ignored.
pub fn record(
    db: &Connection,
    tile: i64,
    source: &[u8],
    numbers: &[Number],
    now: i64,
) -> rusqlite::Result<()> {
    record_at(db, tile, (source, None), numbers, now)
}

/// [`record`], knowing the app and address alone ([`place`]): when only
/// the integration file's version changed, alert rules on numbers the new
/// version still makes move to them (step 49c).
pub fn record_at(
    db: &Connection,
    tile: i64,
    (source, place): (&[u8], Option<&[u8]>),
    numbers: &[Number],
    now: i64,
) -> rusqlite::Result<()> {
    let leaving = rules::leaving(db, tile, source, place)?;
    db.execute(
        "DELETE FROM number_series WHERE tile_id = ?1 AND source <> ?2",
        (tile, source),
    )?;
    let minute = now - now.rem_euclid(KEEP_EVERY);
    let mut made: Vec<i64> = Vec::new();
    for number in numbers {
        let Ok(read) = i64::try_from(number.read) else {
            continue;
        };
        if read > 255 || !name_ok(&number.name) || !number.value.is_finite() {
            continue;
        }
        let found: Option<i64> = db
            .query_row(
                "SELECT id FROM number_series WHERE tile_id = ?1 AND read = ?2 AND name = ?3",
                (tile, read, &number.name),
                |row| row.get(0),
            )
            .optional()?;
        let id = match found {
            Some(id) => id,
            None => {
                let (for_tile, in_all): (i64, i64) = db.query_row(
                    "SELECT (SELECT COUNT(*) FROM number_series WHERE tile_id = ?1),
                            (SELECT COUNT(*) FROM number_series)",
                    [tile],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?;
                if for_tile >= MAX_SERIES_PER_TILE || in_all >= MAX_SERIES {
                    continue;
                }
                db.execute(
                    "INSERT INTO number_series (tile_id, read, name, source, place)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    (tile, read, &number.name, source, place),
                )?;
                db.last_insert_rowid()
            }
        };
        made.push(id);
        let kept = db.execute(
            "INSERT OR IGNORE INTO number_readings (series_id, at, value) VALUES (?1, ?2, ?3)",
            (id, minute, number.value),
        )?;
        // Alert rules (step 49c) look at each reading once, when it is kept.
        if kept == 1 {
            rules::check(db, id, minute, number.value)?;
        }
    }
    let now_kept = series(db, tile)?;
    rules::arrive(db, &now_kept, leaving, now)?;
    for kept in now_kept {
        if made.contains(&kept.id) {
            db.execute(
                "UPDATE number_series SET missing_since = NULL WHERE id = ?1",
                [kept.id],
            )?;
        } else {
            db.execute(
                "UPDATE number_series SET missing_since = ?2
                  WHERE id = ?1 AND missing_since IS NULL",
                (kept.id, now),
            )?;
        }
    }
    Ok(())
}

/// A tile's kept numbers, in file order.
pub fn series(db: &Connection, tile: i64) -> rusqlite::Result<Vec<Series>> {
    db.prepare("SELECT id, read, name FROM number_series WHERE tile_id = ?1 ORDER BY read, name")?
        .query_map([tile], |row| {
            Ok(Series {
                id: row.get(0)?,
                read: row.get(1)?,
                name: row.get(2)?,
            })
        })?
        .collect()
}

/// One number's readings since `since`, oldest first.
pub fn readings(db: &Connection, series: i64, since: i64) -> rusqlite::Result<Vec<(i64, f64)>> {
    db.prepare(
        "SELECT at, value FROM number_readings WHERE series_id = ?1 AND at >= ?2 ORDER BY at",
    )?
    .query_map((series, since), |row| Ok((row.get(0)?, row.get(1)?)))?
    .collect()
}

/// One number's daily summaries, oldest first.
pub fn days(db: &Connection, series: i64) -> rusqlite::Result<Vec<Day>> {
    db.prepare(
        "SELECT day, average, low, high FROM number_daily WHERE series_id = ?1 ORDER BY day",
    )?
    .query_map([series], |row| {
        Ok(Day {
            day: row.get(0)?,
            average: row.get(1)?,
            low: row.get(2)?,
            high: row.get(3)?,
        })
    })?
    .collect()
}

/// Daily summaries for the last finished days still whole in the readings,
/// then readings older than [`READINGS_DAYS`], summaries older than
/// [`SUMMARY_DAYS`], numbers missing from their reads for
/// [`READINGS_DAYS`], and numbers with nothing left, go. Every step reads
/// by time through an index, not the whole table.
pub fn tidy(db: &Connection, now: i64) -> rusqlite::Result<()> {
    let today = now - now.rem_euclid(DAY);
    let cutoff = now - READINGS_DAYS * DAY;
    // A day partly tidied away keeps the summary made while it was whole.
    // Only the last two days: readings are only ever added for now, so
    // older days were summarised when they ended (two, in case the hour
    // after midnight was missed).
    let first_whole = (cutoff + (DAY - cutoff.rem_euclid(DAY)) % DAY).max(today - 2 * DAY);
    // Each finished day once: readings are only ever added for now.
    db.execute(
        "INSERT OR IGNORE INTO number_daily (series_id, day, average, low, high, readings)
         SELECT series_id, at - (at % ?3) AS day, AVG(value), MIN(value), MAX(value), COUNT(*)
           FROM number_readings r WHERE at >= ?1 AND at < ?2
            AND NOT EXISTS (SELECT 1 FROM number_daily d
                             WHERE d.series_id = r.series_id AND d.day = r.at - (r.at % ?3))
          GROUP BY series_id, day",
        (first_whole, today, DAY),
    )?;
    db.execute("DELETE FROM number_readings WHERE at < ?1", [cutoff])?;
    db.execute(
        "DELETE FROM number_daily WHERE day < ?1",
        [now - SUMMARY_DAYS * DAY],
    )?;
    db.execute(
        "DELETE FROM number_series WHERE missing_since < ?1",
        [cutoff],
    )?;
    db.execute(
        "DELETE FROM number_series WHERE
             NOT EXISTS (SELECT 1 FROM number_readings r WHERE r.series_id = number_series.id)
         AND NOT EXISTS (SELECT 1 FROM number_daily d WHERE d.series_id = number_series.id)",
        [],
    )?;
    Ok(())
}

/// Summarises and tidies once an hour, for as long as Bottleship runs.
pub async fn keep_tidy(db: Db) {
    let mut hourly = tokio::time::interval(Duration::from_secs(60 * 60));
    hourly.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        hourly.tick().await;
        let now = crate::web::now();
        if let Err(error) = db.call(move |db| tidy(db, now)).await {
            eprintln!("Bottleship couldn't tidy the history of widgets' numbers: {error}");
        }
    }
}

/// A number as people read it: whole numbers grouped (`52,310`), others
/// with up to two decimals.
pub fn shown(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        #[allow(clippy::cast_possible_truncation)]
        let whole = value as i64;
        crate::widgets::grouped(whole)
    } else {
        let text = format!("{value:.2}");
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

#[cfg(test)]
mod tests;

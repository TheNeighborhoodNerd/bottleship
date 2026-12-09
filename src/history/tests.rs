#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use super::*;

const NOW: i64 = 1_800_000_000 - 1_800_000_000 % DAY + 12 * 60 * 60;

fn db() -> Connection {
    let mut connection = Connection::open_in_memory().unwrap();
    crate::db::migrate(&mut connection).unwrap();
    // Whatever a new database starts with, then one dashboard of 20 tiles.
    connection
        .execute_batch(
            "DELETE FROM tiles; DELETE FROM dashboards;
             INSERT INTO dashboards (id, name, created_at) VALUES (1, 'Home', 0);",
        )
        .unwrap();
    for tile in 1..=20 {
        connection
            .execute(
                "INSERT INTO tiles (id, dashboard_id, kind, title) VALUES (?1, 1, 'note', 'Tile')",
                [tile],
            )
            .unwrap();
    }
    connection
}

fn number(read: usize, name: &str, value: f64) -> Number {
    Number {
        read,
        name: name.to_string(),
        value,
    }
}

fn src() -> Vec<u8> {
    source("sonarr", "http://sonarr.lan:8989", "sonarr 1")
}

fn count(db: &Connection, table: &str) -> i64 {
    db.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
        row.get(0)
    })
    .unwrap()
}

#[test]
fn readings_are_kept_once_a_minute_per_number() {
    let db = db();
    let numbers = [number(0, "count", 12.0), number(1, "down", 3.5)];
    record(&db, 1, &src(), &numbers, NOW).unwrap();
    // Thirty seconds later, the same minute: not kept again.
    record(&db, 1, &src(), &numbers, NOW + 30 - NOW % 60).unwrap();
    record(
        &db,
        1,
        &src(),
        &[number(0, "count", 13.0), number(1, "down", 4.0)],
        NOW + 60,
    )
    .unwrap();
    let kept = series(&db, 1).unwrap();
    assert_eq!(kept.len(), 2);
    assert_eq!((kept[0].read, kept[0].name.as_str()), (0, "count"));
    let values: Vec<f64> = readings(&db, kept[0].id, 0)
        .unwrap()
        .into_iter()
        .map(|(_, value)| value)
        .collect();
    assert_eq!(values, [12.0, 13.0]);
    // Not finite, nameless or too long a name: not kept.
    record(
        &db,
        2,
        &src(),
        &[
            number(0, "count", f64::NAN),
            number(0, "", 1.0),
            number(0, &"x".repeat(MAX_NAME_CHARS + 1), 1.0),
            number(300, "count", 1.0),
        ],
        NOW,
    )
    .unwrap();
    assert!(series(&db, 2).unwrap().is_empty());
}

#[test]
fn another_app_address_or_file_starts_again() {
    let db = db();
    record(
        &db,
        1,
        &src(),
        &[number(0, "count", 1.0), number(0, "up", 2.0)],
        NOW,
    )
    .unwrap();
    // A new address: the old history goes.
    let moved = source("sonarr", "http://elsewhere:8989", "sonarr 1");
    record(&db, 1, &moved, &[number(0, "count", 9.0)], NOW + 120).unwrap();
    let kept = series(&db, 1).unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(
        readings(&db, kept[0].id, 0).unwrap(),
        [(NOW + 120 - NOW % 60, 9.0)]
    );
    assert_ne!(moved, source("sonarr", "http://elsewhere:8989", "sonarr 2"));
    assert_ne!(moved, source("radarr", "http://elsewhere:8989", "sonarr 1"));
}

#[test]
fn one_odd_read_never_wipes_a_number_but_7_days_missing_does() {
    let db = db();
    let both = |count: f64, up: f64| [number(0, "count", count), number(0, "up", up)];
    record(&db, 1, &src(), &both(1.0, 2.0), NOW).unwrap();
    tidy(&db, NOW + DAY + 60).unwrap();
    // A hostile total that isn't finite: "up" is missing from this read...
    record(&db, 1, &src(), &both(1.0, f64::INFINITY), NOW + DAY + 120).unwrap();
    tidy(&db, NOW + DAY + 180).unwrap();
    // ...but kept, with its day summary, and back next read.
    let up = series(&db, 1).unwrap()[1].id;
    assert_eq!(series(&db, 1).unwrap().len(), 2);
    assert_eq!(days(&db, up).unwrap().len(), 1);
    record(&db, 1, &src(), &both(1.0, 3.0), NOW + DAY + 240).unwrap();
    let missing: Option<i64> = db
        .query_row(
            "SELECT missing_since FROM number_series WHERE id = ?1",
            [up],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(missing, None);
    // A file that no longer makes it: forgotten after 7 days missing, not before.
    let later = NOW + 2 * DAY;
    record(&db, 1, &src(), &[number(0, "count", 1.0)], later).unwrap();
    tidy(&db, later + READINGS_DAYS * DAY - 60).unwrap();
    assert_eq!(series(&db, 1).unwrap().len(), 2);
    record(
        &db,
        1,
        &src(),
        &[number(0, "count", 1.0)],
        later + READINGS_DAYS * DAY,
    )
    .unwrap();
    tidy(&db, later + READINGS_DAYS * DAY + 60).unwrap();
    let left = series(&db, 1).unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].name, "count");
}

#[test]
fn caps_hold_per_tile_and_in_all() {
    let db = db();
    let many: Vec<Number> = (0..40).map(|n| number(0, &format!("n{n}"), 1.0)).collect();
    record(&db, 1, &src(), &many, NOW).unwrap();
    assert_eq!(count(&db, "number_series"), MAX_SERIES_PER_TILE);
    // In all: fill up to the cap with tiles of their own.
    let mut tile = 2;
    while count(&db, "number_series") < MAX_SERIES {
        let extra: Vec<Number> = (0..MAX_SERIES_PER_TILE)
            .map(|n| number(0, &format!("n{n}"), 1.0))
            .collect();
        if tile > 20 {
            db.execute(
                "INSERT INTO tiles (id, dashboard_id, kind, title) VALUES (?1, 1, 'note', 'T')",
                [tile],
            )
            .unwrap();
        }
        record(&db, tile, &src(), &extra, NOW).unwrap();
        tile += 1;
    }
    assert_eq!(count(&db, "number_series"), MAX_SERIES);
    db.execute(
        "INSERT INTO tiles (id, dashboard_id, kind, title) VALUES (999, 1, 'note', 'T')",
        [],
    )
    .unwrap();
    record(&db, 999, &src(), &[number(0, "count", 1.0)], NOW).unwrap();
    assert_eq!(count(&db, "number_series"), MAX_SERIES);
    assert!(series(&db, 999).unwrap().is_empty());
    // The page can say so.
    assert!(full(&db).unwrap());
    db.execute("DELETE FROM tiles WHERE id = 1", []).unwrap();
    assert!(!full(&db).unwrap());
}

#[test]
fn tidying_keeps_readings_7_days_and_summaries_90() {
    let db = db();
    // One reading an hour for 100 days, 10 in the morning and 20 after noon.
    let start = NOW - 100 * DAY;
    let mut at = start;
    while at <= NOW {
        let value = if at.rem_euclid(DAY) < DAY / 2 {
            10.0
        } else {
            20.0
        };
        record(&db, 1, &src(), &[number(0, "count", value)], at).unwrap();
        // Hourly, as the job runs.
        if at.rem_euclid(60 * 60) == 0 {
            tidy(&db, at).unwrap();
        }
        at += 60 * 60;
    }
    tidy(&db, NOW).unwrap();
    let id = series(&db, 1).unwrap()[0].id;
    let left = readings(&db, id, 0).unwrap();
    assert!(left.iter().all(|(at, _)| *at >= NOW - READINGS_DAYS * DAY));
    assert!(left.len() >= 7 * 24);
    let summaries = days(&db, id).unwrap();
    assert!(summaries.iter().all(|d| d.day >= NOW - SUMMARY_DAYS * DAY));
    assert!(summaries.len() >= 89, "{}", summaries.len());
    // Every finished day is whole: 24 readings, average 15, 10 to 20, and
    // the oldest day was not cut short by tidying.
    let whole: Vec<i64> = db
        .prepare("SELECT readings FROM number_daily ORDER BY day")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert!(whole.iter().all(|n| *n == 24), "{whole:?}");
    for day in &summaries {
        assert_eq!((day.average, day.low, day.high), (15.0, 10.0, 20.0));
    }
    // Today isn't summarised yet.
    assert!(summaries.iter().all(|d| d.day < NOW - NOW.rem_euclid(DAY)));

    // A number with nothing left goes.
    tidy(&db, NOW + 200 * DAY).unwrap();
    assert!(series(&db, 1).unwrap().is_empty());
}

#[test]
fn a_deleted_tile_takes_its_history() {
    let db = db();
    record(&db, 1, &src(), &[number(0, "count", 1.0)], NOW).unwrap();
    db.execute("DELETE FROM tiles WHERE id = 1", []).unwrap();
    assert_eq!(count(&db, "number_series"), 0);
    assert_eq!(count(&db, "number_readings"), 0);
}

#[test]
fn numbers_are_shown_as_people_read_them() {
    assert_eq!(shown(52_310.0), "52,310");
    assert_eq!(shown(3.5), "3.5");
    assert_eq!(shown(2.0 / 3.0), "0.67");
    assert_eq!(shown(-4.0), "-4");
}

mod page {
    use super::*;
    use crate::history::words::{NOT_ENOUGH, number_name};
    use crate::machines::words::polyline;
    use crate::web::pages::admin_history::number;

    fn found(day: Vec<(i64, f64)>, days: Vec<Day>) -> NumberHistory {
        NumberHistory {
            series: Series {
                id: 1,
                read: 0,
                name: "count".into(),
            },
            rules: Vec::new(),
            day,
            days,
        }
    }

    #[test]
    fn a_number_with_no_readings_says_so_without_a_graph() {
        let shown = number(&found(Vec::new(), Vec::new())).into_string();
        assert!(shown.contains("How many"));
        assert!(shown.contains(NOT_ENOUGH));
        assert!(!shown.contains("<svg"));
        // One reading is not a line either.
        let one = number(&found(vec![(100, 5.0)], Vec::new())).into_string();
        assert!(!one.contains("<svg"));
    }

    #[test]
    fn readings_are_drawn_from_lowest_to_highest_with_words() {
        let shown = number(&found(
            vec![(0, 1_000.0), (60, 1_500.0), (120, 2_000.0)],
            vec![
                Day {
                    day: 0,
                    average: 4.0,
                    low: 1.0,
                    high: 9.0,
                },
                Day {
                    day: 86_400,
                    average: 6.0,
                    low: 2.0,
                    high: 8.0,
                },
            ],
        ))
        .into_string();
        assert_eq!(shown.matches("<svg").count(), 2);
        assert!(
            shown.contains("points=\"0.0,120.0 300.0,60.0 600.0,0.0\""),
            "{shown}"
        );
        assert!(
            shown.contains("aria-label=\"How many: latest 2,000, lowest 1,000, highest 2,000\"")
        );
        assert!(shown.contains("How many: latest 6, lowest 1, highest 9"));
        // When each starts and ends.
        assert!(
            shown.contains("From 1970-01-01 00:00 UTC to 1970-01-01 00:02 UTC"),
            "{shown}"
        );
        assert!(shown.contains("From 1970-01-01 to 1970-01-02"));
        // The Ghostship graph still draws 0 to 100.
        assert_eq!(
            polyline(&[(0, 0.0), (10, 100.0)], 0.0, 100.0).unwrap(),
            "0.0,120.0 600.0,0.0"
        );
    }

    #[test]
    fn a_flat_line_is_drawn_across_the_middle() {
        assert_eq!(
            polyline(&[(0, 7.0), (10, 7.0)], 7.0, 7.0).unwrap(),
            "0.0,60.0 600.0,60.0"
        );
        assert!(polyline(&[], 0.0, 1.0).is_none());
    }

    #[test]
    fn a_later_read_is_named() {
        assert_eq!(number_name(0, "count"), "How many");
        assert_eq!(number_name(2, "down"), "down (read 3)");
    }
}

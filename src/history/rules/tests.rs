#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use super::*;
use crate::history::{Number, record, source, tidy};

const NOW: i64 = 1_800_000_000 - 1_800_000_000 % 86_400 + 12 * 60 * 60;
const MIN: i64 = 60;

fn db() -> Connection {
    let mut connection = Connection::open_in_memory().unwrap();
    crate::db::migrate(&mut connection).unwrap();
    connection
        .execute_batch(
            "DELETE FROM tiles; DELETE FROM dashboards;
             INSERT INTO dashboards (id, name, created_at) VALUES (1, 'Home', 0);
             INSERT INTO tiles (id, dashboard_id, kind, title) VALUES (1, 1, 'note', 'Sonarr queue');
             INSERT INTO tiles (id, dashboard_id, kind, title) VALUES (2, 1, 'note', 'Other');",
        )
        .unwrap();
    connection
}

fn src() -> Vec<u8> {
    source("sonarr", "http://sonarr.lan:8989", "sonarr 1")
}

fn read(db: &Connection, at: i64, value: f64) {
    record(
        db,
        1,
        &src(),
        &[Number {
            read: 0,
            name: "count".into(),
            value,
        }],
        at,
    )
    .unwrap();
}

fn series(db: &Connection) -> i64 {
    crate::history::series(db, 1).unwrap()[0].id
}

fn rule(db: &Connection, direction: Direction, value: f64, for_m: i64, clear_m: i64) -> i64 {
    let series = series(db);
    add(
        db,
        1,
        &NewRule {
            series,
            direction,
            value,
            for_minutes: for_m,
            clear_minutes: clear_m,
        },
        None,
        NOW,
    )
    .unwrap()
    .unwrap()
}

/// What waits in the outbox (kind, subject), and empties it.
fn alerts(db: &Connection) -> Vec<(String, String)> {
    let found = db
        .prepare("SELECT kind, subject FROM event_outbox ORDER BY id")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    db.execute("DELETE FROM event_outbox", []).unwrap();
    found
}

fn kinds(db: &Connection) -> Vec<String> {
    alerts(db).into_iter().map(|(kind, _)| kind).collect()
}

#[test]
fn a_rule_starts_once_after_its_minutes_and_not_before() {
    let db = db();
    read(&db, NOW, 10.0);
    rule(&db, Direction::Above, 50.0, 5, 10);
    // Above from minute 1; four minutes is not five.
    for minute in 1..=5 {
        read(&db, NOW + minute * MIN, 57.0);
        assert!(kinds(&db).is_empty(), "started at minute {minute}");
    }
    read(&db, NOW + 6 * MIN, 57.0);
    let started = alerts(&db);
    assert_eq!(started.len(), 1);
    assert_eq!(started[0].0, "number_alert");
    assert_eq!(
        started[0].1,
        "Sonarr queue: How many is 57, above 50 for 5 minutes"
    );
    // Still above: nothing more.
    for minute in 7..30 {
        read(&db, NOW + minute * MIN, 60.0);
    }
    assert!(kinds(&db).is_empty());
    assert!(rules(&db, series(&db)).unwrap()[0].firing);
}

#[test]
fn a_rule_clears_once_after_its_minutes_back() {
    let db = db();
    read(&db, NOW, 10.0);
    rule(&db, Direction::Above, 50.0, 1, 5);
    read(&db, NOW + MIN, 60.0);
    read(&db, NOW + 2 * MIN, 60.0);
    assert_eq!(kinds(&db), ["number_alert"]);
    for minute in 3..=7 {
        read(&db, NOW + minute * MIN, 40.0);
        assert!(kinds(&db).is_empty(), "cleared at minute {minute}");
    }
    read(&db, NOW + 8 * MIN, 42.0);
    let cleared = alerts(&db);
    assert_eq!(cleared.len(), 1);
    assert_eq!(cleared[0].0, "number_cleared");
    assert_eq!(
        cleared[0].1,
        "Sonarr queue: How many is back to 42 (the rule: above 50)"
    );
    for minute in 9..30 {
        read(&db, NOW + minute * MIN, 40.0);
    }
    assert!(kinds(&db).is_empty());
    assert!(!rules(&db, series(&db)).unwrap()[0].firing);
}

#[test]
fn a_flapping_number_sends_nothing_extra() {
    let db = db();
    read(&db, NOW, 0.0);
    rule(&db, Direction::Below, 5.0, 5, 5);
    // Below for four minutes, then back, again and again: never started.
    let mut at = NOW;
    for _ in 0..5 {
        for _ in 0..4 {
            at += MIN;
            read(&db, at, 1.0);
        }
        at += MIN;
        read(&db, at, 9.0);
    }
    assert!(kinds(&db).is_empty());
    // Exactly the value is not past it.
    for _ in 0..10 {
        at += MIN;
        read(&db, at, 5.0);
    }
    assert!(kinds(&db).is_empty());
    // Started; then back for under five minutes, again and again: no clear.
    for _ in 0..6 {
        at += MIN;
        read(&db, at, 1.0);
    }
    assert_eq!(kinds(&db), ["number_alert"]);
    for _ in 0..5 {
        for _ in 0..4 {
            at += MIN;
            read(&db, at, 9.0);
        }
        at += MIN;
        read(&db, at, 1.0);
    }
    assert!(kinds(&db).is_empty());
}

#[test]
fn a_gap_or_the_clock_stepping_back_starts_a_run_again() {
    let db = db();
    read(&db, NOW, 60.0);
    rule(&db, Direction::Above, 50.0, 30, 5);
    read(&db, NOW + MIN, 60.0);
    // Two hours with no readings (the app was down): the run starts again.
    read(&db, NOW + 121 * MIN, 60.0);
    assert!(kinds(&db).is_empty());
    for minute in 122..=150 {
        read(&db, NOW + minute * MIN, 60.0);
    }
    assert!(kinds(&db).is_empty());
    read(&db, NOW + 151 * MIN, 60.0);
    assert_eq!(kinds(&db), ["number_alert"]);
    // While on: a gap only starts the run back again, it never clears.
    read(&db, NOW + 152 * MIN, 10.0);
    read(&db, NOW + 300 * MIN, 10.0);
    assert!(kinds(&db).is_empty());
    assert!(rules(&db, series(&db)).unwrap()[0].firing);
    // The clock steps back an hour: the run back starts again too.
    for minute in 241..=245 {
        read(&db, NOW + minute * MIN, 10.0);
    }
    assert!(kinds(&db).is_empty());
    read(&db, NOW + 246 * MIN, 10.0);
    assert_eq!(kinds(&db), ["number_cleared"]);
}

#[test]
fn a_number_read_once_an_hour_still_has_runs() {
    let mut state = State::default();
    let mut raised = Vec::new();
    // Read every two hours: the first gap isn't known to be usual yet, so
    // the run starts at the second reading and the rule starts at the third.
    for (reading, expected) in [(0, None), (1, None), (2, Some(EventKind::NumberAlert))] {
        let (next, event) = step(
            state,
            Direction::Above,
            1.0,
            (60, 60),
            NOW + reading * 7200,
            2.0,
        );
        state = next;
        assert_eq!(event, expected, "reading {reading}");
        raised.extend(event);
    }
    assert_eq!(raised, [EventKind::NumberAlert]);
    // Back, two hours later: a usual gap, so the run back counts from here.
    let (next, event) = step(state, Direction::Above, 1.0, (60, 60), NOW + 3 * 7200, 0.0);
    assert_eq!(event, None);
    let (_, event) = step(next, Direction::Above, 1.0, (60, 60), NOW + 4 * 7200, 0.0);
    assert_eq!(event, Some(EventKind::NumberCleared));
}

#[test]
fn a_rule_made_while_past_waits_its_minutes_from_the_next_reading() {
    let db = db();
    for minute in 0..30 {
        read(&db, NOW - 30 * MIN + minute * MIN, 99.0);
    }
    rule(&db, Direction::Above, 50.0, 5, 5);
    for minute in 0..5 {
        read(&db, NOW + minute * MIN, 99.0);
    }
    assert!(kinds(&db).is_empty());
    read(&db, NOW + 5 * MIN, 99.0);
    assert_eq!(kinds(&db), ["number_alert"]);
}

#[test]
fn rules_go_with_their_number() {
    let db = db();
    read(&db, NOW, 60.0);
    rule(&db, Direction::Above, 50.0, 1, 5);
    // The tile reads another app: its numbers, and their rules, go.
    record(
        &db,
        1,
        &source("radarr", "http://radarr.lan", "radarr 1"),
        &[Number {
            read: 0,
            name: "count".into(),
            value: 60.0,
        }],
        NOW + MIN,
    )
    .unwrap();
    assert_eq!(count(&db).unwrap(), 0);
    assert!(kinds(&db).is_empty());
    // A number missing for 7 days goes with its rules.
    read(&db, NOW + 2 * MIN, 60.0);
    rule(&db, Direction::Above, 50.0, 1, 5);
    record(&db, 1, &src(), &[], NOW + 3 * MIN).unwrap();
    tidy(&db, NOW + 8 * 86_400).unwrap();
    assert_eq!(count(&db).unwrap(), 0);
    // A deleted tile takes them too.
    read(&db, NOW + 9 * 86_400, 60.0);
    rule(&db, Direction::Above, 50.0, 1, 5);
    db.execute("DELETE FROM tiles WHERE id = 1", []).unwrap();
    assert_eq!(count(&db).unwrap(), 0);
}

#[test]
fn rules_are_limited_and_checked() {
    let db = db();
    read(&db, NOW, 1.0);
    let series = series(&db);
    let new = |value: f64, for_minutes: i64, clear_minutes: i64| NewRule {
        series,
        direction: Direction::Above,
        value,
        for_minutes,
        clear_minutes,
    };
    assert_eq!(
        add(&db, 2, &new(1.0, 5, 5), None, NOW).unwrap(),
        Err(Refused::NoNumber),
        "another tile's number"
    );
    for bad in [f64::INFINITY, f64::NAN, 1e16] {
        assert_eq!(
            add(&db, 1, &new(bad, 5, 5), None, NOW).unwrap(),
            Err(Refused::BadValue)
        );
    }
    for (for_minutes, clear_minutes) in [(0, 5), (2, 5), (5, 1), (5, 0)] {
        assert_eq!(
            add(&db, 1, &new(1.0, for_minutes, clear_minutes), None, NOW).unwrap(),
            Err(Refused::BadMinutes)
        );
    }
    for _ in 0..MAX_PER_NUMBER {
        assert!(add(&db, 1, &new(1.0, 5, 5), None, NOW).unwrap().is_ok());
    }
    assert_eq!(
        add(&db, 1, &new(1.0, 5, 5), None, NOW).unwrap(),
        Err(Refused::NumberFull)
    );
    // Fill up to 100 in all, on numbers of their own.
    for name in 0..30 {
        db.execute(
            "INSERT INTO number_series (id, tile_id, read, name, source)
             VALUES (?1, 2, 0, ?2, randomblob(32))",
            (1000 + name, format!("n{name}")),
        )
        .unwrap();
    }
    let mut made = MAX_PER_NUMBER;
    'fill: for name in 0..30 {
        for _ in 0..MAX_PER_NUMBER {
            if made == MAX_RULES {
                break 'fill;
            }
            let mut rule = new(1.0, 5, 5);
            rule.series = 1000 + name;
            assert!(add(&db, 2, &rule, None, NOW).unwrap().is_ok());
            made += 1;
        }
    }
    let mut rule = new(1.0, 5, 5);
    rule.series = 1029;
    assert_eq!(add(&db, 2, &rule, None, NOW).unwrap(), Err(Refused::Full));
}

#[test]
fn values_are_read_as_typed() {
    assert_eq!(parse_value(" 50 "), Some(50.0));
    assert_eq!(parse_value("2.5"), Some(2.5));
    assert_eq!(parse_value("-3"), Some(-3.0));
    assert_eq!(parse_value("1,000"), Some(1000.0));
    for bad in ["", "inf", "NaN", "1e400", "fifty", "1e16"] {
        assert_eq!(parse_value(bad), None, "{bad}");
    }
}

#[test]
fn number_alerts_are_limited_to_ten_an_hour_in_all() {
    let db = db();
    read(&db, NOW, 0.0);
    for _ in 0..MAX_PER_NUMBER {
        rule(&db, Direction::Above, 50.0, 1, 5);
    }
    // Four rules start at once, three times in under an hour: 12 alerts
    // would go, 10 do, the last saying more are held back.
    let mut at = NOW;
    let mut all = Vec::new();
    for _ in 0..3 {
        at += MIN;
        read(&db, at, 60.0);
        at += MIN;
        read(&db, at, 60.0);
        for _ in 0..6 {
            at += MIN;
            read(&db, at, 0.0);
        }
        all.extend(alerts(&db));
    }
    assert_eq!(all.len(), 10, "{all:?}");
    assert!(all[9].1.ends_with(HELD_NOTE));
    // The next hour, the two rules whose starts were held start, and the
    // two whose "back to normal" was held clear.
    at += 3600;
    read(&db, at, 60.0);
    read(&db, at + MIN, 60.0);
    assert_eq!(kinds(&db), ["number_alert", "number_alert"]);
    for minute in 2..8 {
        read(&db, at + minute * MIN, 0.0);
    }
    assert_eq!(kinds(&db).len(), 4);
}

#[test]
fn a_long_title_never_pushes_out_the_number() {
    let db = db();
    let long = "T".repeat(300);
    db.execute("UPDATE tiles SET title = ?1 WHERE id = 1", [&long])
        .unwrap();
    read(&db, NOW, 0.0);
    rule(&db, Direction::Above, 50.0, 1, 5);
    read(&db, NOW + MIN, 70.0);
    read(&db, NOW + 2 * MIN, 70.0);
    let found = alerts(&db);
    assert!(
        found[0]
            .1
            .ends_with("How many is 70, above 50 for 1 minute")
    );
    assert!(found[0].1.chars().count() <= 200);
}

#[test]
fn number_alerts_are_private_from_code_plugins() {
    for kind in [EventKind::NumberAlert, EventKind::NumberCleared] {
        assert!(crate::plugins::PRIVATE_EVENTS.contains(&kind));
        assert_eq!(EventKind::from_key(kind.key()), Some(kind));
    }
}

/// The migration keeps what waits in the outbox and takes the new kinds.
#[test]
fn the_migration_keeps_the_outbox() {
    let mut db = Connection::open_in_memory().unwrap();
    crate::db::migrate_to(&mut db, 59).unwrap();
    db.execute(
        "INSERT INTO event_outbox (kind, subject, at) VALUES ('device_new', 'a phone', 7)",
        [],
    )
    .unwrap();
    assert!(
        db.execute(
            "INSERT INTO event_outbox (kind, subject, at) VALUES ('number_alert', 'x', 8)",
            [],
        )
        .is_err()
    );
    crate::db::migrate(&mut db).unwrap();
    db.execute(
        "INSERT INTO event_outbox (kind, subject, at) VALUES ('number_alert', 'x', 8)",
        [],
    )
    .unwrap();
    assert_eq!(
        alerts(&db),
        [
            ("device_new".to_string(), "a phone".to_string()),
            ("number_alert".to_string(), "x".to_string())
        ]
    );
}

/// The hour's 10 number alerts are used up from `at`.
fn hour_full(db: &Connection, at: i64) {
    db.execute(
        "INSERT INTO number_alert_hour (id, hour_start, told) VALUES (1, ?1, 10)
         ON CONFLICT (id) DO UPDATE SET hour_start = ?1, told = 10",
        [at],
    )
    .unwrap();
}

#[test]
fn held_back_alerts_go_out_the_next_hour() {
    let db = db();
    read(&db, NOW, 0.0);
    rule(&db, Direction::Above, 50.0, 1, 5);
    hour_full(&db, NOW);
    // Past its value all hour: the start waits for the hour to turn.
    for minute in 1..60 {
        read(&db, NOW + minute * MIN, 60.0);
        assert!(kinds(&db).is_empty(), "minute {minute}");
        assert!(!rules(&db, series(&db)).unwrap()[0].firing);
    }
    read(&db, NOW + 60 * MIN, 60.0);
    let started = alerts(&db);
    assert_eq!(started.len(), 1);
    assert_eq!(
        started[0].1,
        "Sonarr queue: How many is 60, above 50 for 1 minute"
    );
    // Its "back to normal" is held too, and goes out once there is room;
    // the alert stays on until then.
    hour_full(&db, NOW + 61 * MIN);
    for minute in 61..121 {
        read(&db, NOW + minute * MIN, 10.0);
        assert!(kinds(&db).is_empty(), "minute {minute}");
        assert!(rules(&db, series(&db)).unwrap()[0].firing);
    }
    read(&db, NOW + 121 * MIN, 10.0);
    assert_eq!(kinds(&db), ["number_cleared"]);
    assert!(!rules(&db, series(&db)).unwrap()[0].firing);
}

#[test]
fn a_start_never_told_sends_no_back_to_normal() {
    let db = db();
    read(&db, NOW, 0.0);
    rule(&db, Direction::Above, 50.0, 1, 5);
    hour_full(&db, NOW);
    for minute in 1..10 {
        read(&db, NOW + minute * MIN, 60.0);
    }
    // Back before the hour is over: nothing was told, so nothing clears.
    for minute in 10..90 {
        read(&db, NOW + minute * MIN, 10.0);
    }
    assert!(kinds(&db).is_empty());
    assert!(!rules(&db, series(&db)).unwrap()[0].firing);
}

#[test]
fn the_clock_stepping_back_keeps_the_hours_count() {
    let db = db();
    hour_full(&db, NOW);
    assert_eq!(take_hour(&db, NOW - 3 * 3600).unwrap(), None);
    // An hour after the step back, there is room again.
    assert!(take_hour(&db, NOW - 2 * 3600).unwrap().is_some());
}

#[test]
fn rules_move_when_only_the_files_version_changes() {
    let db = db();
    let at_sonarr = crate::history::place("sonarr", "http://sonarr.lan:8989");
    let numbers = |value: f64| {
        [Number {
            read: 0,
            name: "count".into(),
            value,
        }]
    };
    let keep = |source: &[u8], place: &[u8], value: f64, at: i64| {
        crate::history::record_at(&db, 1, (source, Some(place)), &numbers(value), at).unwrap();
    };
    keep(&src(), &at_sonarr, 0.0, NOW);
    rule(&db, Direction::Above, 50.0, 1, 5);
    keep(&src(), &at_sonarr, 60.0, NOW + MIN);
    keep(&src(), &at_sonarr, 60.0, NOW + 2 * MIN);
    assert_eq!(kinds(&db), ["number_alert"]);
    // A new version of the file, same app and address: the rule moves,
    // still on.
    let newer = source("sonarr", "http://sonarr.lan:8989", "sonarr 2");
    keep(&newer, &at_sonarr, 60.0, NOW + 3 * MIN);
    let moved = rules(&db, series(&db)).unwrap();
    assert_eq!(moved.len(), 1);
    assert!(moved[0].firing);
    assert!(kinds(&db).is_empty());
    // Another address: the rule goes, and its alert says it isn't watched.
    let elsewhere = crate::history::place("sonarr", "http://nas.lan:8989");
    let there = source("sonarr", "http://nas.lan:8989", "sonarr 2");
    keep(&there, &elsewhere, 60.0, NOW + 4 * MIN);
    assert_eq!(count(&db).unwrap(), 0);
    let gone = alerts(&db);
    assert_eq!(gone.len(), 1);
    assert_eq!(gone[0].0, "number_cleared");
    assert!(
        gone[0]
            .1
            .starts_with("Sonarr queue: How many is no longer watched")
    );
}

#[test]
fn the_rule_and_note_survive_a_long_name() {
    let rule = Rule {
        id: 1,
        series: 1,
        direction: Direction::Above,
        value: 123_456_789_012_345.0,
        for_minutes: 60,
        clear_minutes: 5,
        made_by: None,
        firing: false,
    };
    let about = [
        "T".repeat(60),
        "…: ".to_string(),
        "n".repeat(64),
        " (read 200)".to_string(),
    ]
    .concat();
    let tail = [
        started_tail(&rule, 999_999_999_999_999.0),
        HELD_NOTE.to_string(),
    ]
    .concat();
    let words = fitted(&about, &tail);
    assert_eq!(words.chars().count(), 200);
    assert!(words.ends_with(&tail), "{words}");
    assert!(words.contains("for 60 minutes"));
}

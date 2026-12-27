#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;

fn db() -> Connection {
    let mut connection = Connection::open_in_memory().unwrap();
    crate::db::migrate(&mut connection).unwrap();
    connection
}

fn machine(db: &Connection) -> String {
    crate::machines::add(db, "box", 0).unwrap().unwrap().0
}

const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;

#[test]
fn due_once_per_window() {
    // Window opened 10:00 (here: at 10 h), now 10:30.
    let opened = 10 * HOUR;
    let now = opened + HOUR / 2;
    // Ran at 10:01 in this opening: not again.
    assert!(!due(Every::Day, Some(opened), Some(opened + 60), now));
    // Last ran yesterday: due.
    assert!(due(Every::Day, Some(opened), Some(opened - DAY), now));
    // Never ran: due.
    assert!(due(Every::Day, Some(opened), None, now));
    // Window closed: never due.
    assert!(!due(Every::Day, None, None, now));
}

#[test]
fn weekly_waits_six_and_a_half_days() {
    let opened = 100 * DAY;
    let now = opened + 60;
    assert!(!due(Every::Week, Some(opened), Some(opened - 6 * DAY), now));
    assert!(due(Every::Week, Some(opened), Some(now - 7 * DAY), now));
    assert!(due(
        Every::Week,
        Some(opened),
        Some(now - WEEK_SECONDS),
        now
    ));
}

#[test]
fn only_two_kinds_exist() {
    let db = db();
    let machine = machine(&db);
    let refused = db.execute(
        "INSERT INTO container_jobs (machine_id, kind) VALUES (?1, 'script')",
        [&machine],
    );
    assert!(refused.is_err());
    assert_eq!(JobKind::ALL.len(), 2);
    for kind in JobKind::ALL {
        assert_eq!(JobKind::from_key(kind.key()), Some(kind));
    }
}

#[test]
fn jobs_are_set_and_noted() {
    let db = db();
    let machine = machine(&db);
    assert!(of_machine(&db, &machine).unwrap().is_empty());
    set(&db, &machine, JobKind::PruneImages, true, Every::Day).unwrap();
    set(&db, &machine, JobKind::UpdateWindow, false, Every::Week).unwrap();
    let on = all_on(&db).unwrap();
    assert_eq!(on.len(), 1);
    assert_eq!(on[0].kind, JobKind::PruneImages);
    assert_eq!(on[0].every, Every::Day);
    note_run(&db, &machine, JobKind::PruneImages, 500, "Removed 3.").unwrap();
    let job = last_of(&db, &machine, JobKind::PruneImages)
        .unwrap()
        .unwrap();
    assert_eq!(job.last_run_at, Some(500));
    assert_eq!(job.last_result.as_deref(), Some("Removed 3."));
    // Switching it off keeps how often.
    set(&db, &machine, JobKind::PruneImages, false, Every::Day).unwrap();
    assert!(all_on(&db).unwrap().is_empty());
}

#[test]
fn the_window_start_is_its_end_less_its_hours() {
    let window = Window {
        days: 0x7f,
        start_minute: 3 * 60,
        hours: 2,
    };
    let zone = jiff::tz::TimeZone::UTC;
    // 2026-12-14 03:30 UTC.
    let now = 1_797_219_000;
    let opened = opened_at(&window, now, &zone).unwrap();
    assert_eq!(opened, now - 30 * 60);
    assert_eq!(opened_at(&window, now + 2 * HOUR, &zone), None);
}

#[test]
fn a_put_back_image_is_left_alone_until_a_newer_one() {
    use crate::machines::updates::{note_outcome, store};
    use ghostship_proto::UpdateOutcome;
    use ghostship_proto::updates::{UpdateItem, UpdateReport, UpdateSource};
    let db = db();
    let id = machine(&db);
    let newer = |version: &str| UpdateReport {
        at: 100,
        checked_at: 100,
        items: vec![UpdateItem {
            change: None,
            container: "web".into(),
            image: "registry.example.com/web:1".into(),
            state: UpdateState::Newer,
            source: UpdateSource::Registry,
            can_update: true,
            why_not: None,
            quadlet: false,
            volumes: Vec::new(),
            version: Some(version.into()),
        }],
        podman_error: None,
    };
    let note = |outcome, remade, same_image| {
        note_outcome(&db, &id, "web", outcome, remade, same_image).unwrap();
    };
    let queued = || updatable(&db, &id).unwrap();
    store(&db, &id, &newer("aaa"), 200).unwrap();
    // Nothing was stopped, or it was a Recreate: neither says the image is bad.
    note(UpdateOutcome::NotUpdated, false, false);
    note(UpdateOutcome::PutBack, true, false);
    assert_eq!(queued(), ["web"]);
    note(UpdateOutcome::PutBack, false, false);
    assert!(queued().is_empty());
    assert_eq!(left_out(&db, &id).unwrap(), ["web"]);
    // A Recreate that works on the image it had leaves the entry.
    note(UpdateOutcome::Updated, true, true);
    assert!(queued().is_empty());
    // The same image at the next check, then a newer one.
    store(&db, &id, &newer("aaa"), 200).unwrap();
    assert!(queued().is_empty());
    store(&db, &id, &newer("bbb"), 200).unwrap();
    assert_eq!(queued(), ["web"]);
    // An image the check can't name is never held for good.
    store(&db, &id, &newer(""), 200).unwrap();
    note(UpdateOutcome::PutBack, false, false);
    assert_eq!(queued(), ["web"]);
}

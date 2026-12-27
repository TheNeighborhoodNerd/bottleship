#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;

fn london() -> TimeZone {
    TimeZone::get("Europe/London").unwrap()
}

fn at(text: &str) -> i64 {
    text.parse::<Timestamp>().unwrap().as_second()
}

const SATURDAY: u8 = 1 << 5;
const SUNDAY: u8 = 1 << 6;

#[test]
fn window_open_across_midnight_and_clock_changes() {
    let zone = london();
    // Sat 23:00 for 3 hours (winter: London is UTC).
    let late = Window::checked(SATURDAY, 23 * 60, 3).unwrap();
    assert_eq!(
        open_at(&late, at("2026-01-11T01:30:00Z"), &zone),
        Some(at("2026-01-11T02:00:00Z"))
    );
    assert_eq!(open_at(&late, at("2026-01-11T02:05:00Z"), &zone), None);
    assert_eq!(open_at(&late, at("2026-01-10T22:59:00Z"), &zone), None);
    // Spring forward, Sun 29 March 2026: 01:30 doesn't exist; the window
    // opens at the first minute after the gap (02:00 BST, 01:00 UTC).
    let spring = Window::checked(SUNDAY, 90, 2).unwrap();
    assert_eq!(open_at(&spring, at("2026-03-29T00:59:00Z"), &zone), None);
    assert_eq!(
        open_at(&spring, at("2026-03-29T01:00:30Z"), &zone),
        Some(at("2026-03-29T03:00:00Z"))
    );
    // Fall back, Sun 25 October 2026: 01:30 happens twice; only the first
    // (BST, 00:30 UTC) opens it.
    let autumn = Window::checked(SUNDAY, 90, 1).unwrap();
    assert_eq!(
        open_at(&autumn, at("2026-10-25T00:45:00Z"), &zone),
        Some(at("2026-10-25T01:30:00Z"))
    );
    assert_eq!(open_at(&autumn, at("2026-10-25T01:45:00Z"), &zone), None);
}

#[test]
fn next_open_finds_the_next_picked_day() {
    let zone = TimeZone::UTC;
    // Thursday 2026-01-01 noon; the next Saturday 03:00 is 2026-01-03.
    let window = Window::checked(SATURDAY, 3 * 60, 2).unwrap();
    assert_eq!(
        next_open(&window, at("2026-01-01T12:00:00Z"), &zone),
        Some(at("2026-01-03T03:00:00Z"))
    );
    // Already past this Saturday's start: the week after.
    assert_eq!(
        next_open(&window, at("2026-01-03T03:00:00Z"), &zone),
        Some(at("2026-01-10T03:00:00Z"))
    );
    assert_eq!(shown(at("2026-01-03T03:00:00Z"), &zone), "Sat 03:00");
}

#[test]
fn no_days_is_refused() {
    assert_eq!(Window::checked(0, 60, 2), Err(words::WINDOW_NEEDS_DAY));
    assert_eq!(
        Window::checked(SUNDAY, 24 * 60, 2),
        Err(words::WINDOW_BAD_TIME)
    );
    assert_eq!(Window::checked(SUNDAY, 60, 0), Err(words::WINDOW_BAD_TIME));
    assert_eq!(
        Window::checked(SUNDAY, 60, MAX_HOURS + 1),
        Err(words::WINDOW_BAD_TIME)
    );
    assert!(Window::checked(0xff, 60, 2).is_ok_and(|window| window.days == 0x7f));
}

fn db() -> Connection {
    let mut connection = Connection::open_in_memory().unwrap();
    crate::db::migrate(&mut connection).unwrap();
    connection
}

#[test]
fn queue_refuses_a_second_open_item_for_the_same_container() {
    let db = db();
    let (id, _) = crate::machines::add(&db, "pi", 0).unwrap().unwrap();
    assert!(queue(&db, &id, "web", None, 10).unwrap());
    assert!(!queue(&db, &id, "web", None, 11).unwrap());
    assert!(queue(&db, &id, "db", None, 12).unwrap());
    let list = waiting(&db, &id).unwrap();
    assert_eq!(
        list.iter()
            .map(|q| q.container.as_str())
            .collect::<Vec<_>>(),
        ["web", "db"]
    );
    // Cancelled, it may be queued again; a cancel names its machine.
    assert!(!cancel(&db, list[0].id, "another-machine", 13).unwrap());
    assert!(cancel(&db, list[0].id, &id, 13).unwrap());
    assert!(queue(&db, &id, "web", None, 14).unwrap());
}

#[test]
fn a_window_is_kept_replaced_and_removed() {
    let db = db();
    let (id, _) = crate::machines::add(&db, "pi", 0).unwrap().unwrap();
    assert_eq!(get(&db, &id).unwrap(), None);
    let window = Window::checked(SATURDAY | SUNDAY, 180, 2).unwrap();
    set(&db, &id, &window).unwrap();
    assert_eq!(get(&db, &id).unwrap(), Some(window));
    let later = Window::checked(SUNDAY, 240, 4).unwrap();
    set(&db, &id, &later).unwrap();
    assert_eq!(get(&db, &id).unwrap(), Some(later));
    clear(&db, &id).unwrap();
    assert_eq!(get(&db, &id).unwrap(), None);
}

#[test]
fn update_word_removed_refuses_the_queued_item() {
    let db = db();
    let (id, _) = crate::machines::add(&db, "pi", 0).unwrap().unwrap();
    queue(&db, &id, "web", None, 10).unwrap();
    let item = waiting(&db, &id).unwrap().remove(0);
    let why = refusal(&db, &id, &item).unwrap().unwrap();
    assert!(why.contains("“Update to the newest image”"), "{why}");
}

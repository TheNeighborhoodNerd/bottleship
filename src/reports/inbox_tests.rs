#![allow(clippy::unwrap_used)]
use super::*;
use crate::reports::{Kind, New, create};

fn database() -> Connection {
    let mut db = Connection::open_in_memory().unwrap();
    crate::db::migrate(&mut db).unwrap();
    db.execute_batch(
        "INSERT INTO accounts (id, username, username_key, password_hash, role, created_at) VALUES
             (1, 'Sam', 'sam', 'x', 'admin', 0),
             (2, 'Robin', 'robin', 'x', 'member', 0),
             (3, 'Casey', 'casey', 'x', 'member', 0);",
    )
    .unwrap();
    db
}

fn send(db: &mut Connection, by: i64, title: &str, body: &str, at: i64) -> i64 {
    create(
        db,
        by,
        &New {
            kind: Kind::Problem,
            title,
            body,
            page: "/",
            app: "",
        },
        at,
    )
    .unwrap()
    .unwrap()
}

fn ids(db: &Connection, show: Show, search: &str) -> Vec<i64> {
    list(db, show, search, 1)
        .unwrap()
        .into_iter()
        .map(|r| r.id)
        .collect()
}

#[test]
fn urgent_then_new_come_first() {
    let mut db = database();
    let old_new = send(&mut db, 2, "Old new", "", 100);
    let seen = send(&mut db, 2, "Seen", "", 200);
    let urgent = send(&mut db, 3, "Urgent", "", 300);
    let newest = send(&mut db, 3, "Newest new", "", 400);
    db.execute("UPDATE reports SET status = 'open' WHERE id = ?1", [seen])
        .unwrap();
    db.execute(
        "UPDATE reports SET urgent = 1, status = 'open' WHERE id = ?1",
        [urgent],
    )
    .unwrap();
    // Urgent, then New (newest first), then the rest by newest answer.
    assert_eq!(ids(&db, Show::Open, ""), [urgent, newest, old_new, seen]);
}

#[test]
fn search_finds_a_number_a_name_and_words() {
    let mut db = database();
    let a = send(&mut db, 2, "Plex stutters", "at night", 100);
    let b = send(&mut db, 3, "Login", "forgot Password", 200);
    assert_eq!(ids(&db, Show::All, "plex"), [a]);
    assert_eq!(ids(&db, Show::All, "PASSWORD"), [b]);
    assert_eq!(ids(&db, Show::All, "casey"), [b]);
    assert_eq!(ids(&db, Show::All, &a.to_string()), [a]);
    assert_eq!(ids(&db, Show::All, &format!("#{b}")), [b]);
    assert!(ids(&db, Show::All, "nothing like it").is_empty());
}

#[test]
fn search_treats_percent_and_underscore_as_text() {
    let mut db = database();
    let a = send(&mut db, 2, "100% full", "disk_space", 100);
    send(&mut db, 3, "Something else", "", 200);
    assert_eq!(ids(&db, Show::All, "%"), [a]);
    assert_eq!(ids(&db, Show::All, "_"), [a]);
    assert_eq!(ids(&db, Show::All, "k_s"), [a]);
    assert!(ids(&db, Show::All, "s%e").is_empty());
}

#[test]
fn the_lists_and_their_counts_agree() {
    let mut db = database();
    let mine = send(&mut db, 2, "Mine", "", 100);
    let other = send(&mut db, 2, "Other", "", 110);
    let done = send(&mut db, 3, "Done", "", 120);
    db.execute("UPDATE reports SET assigned_to = 1 WHERE id = ?1", [mine])
        .unwrap();
    db.execute(
        "UPDATE reports SET status = 'waiting' WHERE id = ?1",
        [other],
    )
    .unwrap();
    db.execute(
        "UPDATE reports SET status = 'done', finished_at = 130 WHERE id = ?1",
        [done],
    )
    .unwrap();
    assert_eq!(ids(&db, Show::Mine, ""), [mine]);
    assert_eq!(ids(&db, Show::Waiting, ""), [other]);
    assert_eq!(ids(&db, Show::Done, ""), [done]);
    assert_eq!(ids(&db, Show::Open, "").len(), 2);
    let counts = counts(&db, 1).unwrap();
    assert_eq!(
        (
            counts.open,
            counts.mine,
            counts.waiting,
            counts.done,
            counts.all
        ),
        (2, 1, 1, 1, 3)
    );
    assert_eq!(mine_count(&db, 1).unwrap(), 1);
    assert_eq!(mine_count(&db, 2).unwrap(), 0);
}

#[test]
fn cleanup_leaves_open_reports_and_never_deletes_nothing() {
    let mut db = database();
    let open = send(&mut db, 2, "Still open", "", 100);
    let old_done = send(&mut db, 2, "Old done", "", 100);
    let recent_done = send(&mut db, 3, "Recent done", "", 100);
    let day = 24 * 60 * 60;
    db.execute(
        "UPDATE reports SET status = 'done', finished_at = ?2 WHERE id = ?1",
        [old_done, 10],
    )
    .unwrap();
    db.execute(
        "UPDATE reports SET status = 'declined', finished_at = ?2 WHERE id = ?1",
        [recent_done, 200 * day],
    )
    .unwrap();
    let now = 200 * day + 5;
    // Never (the start): nothing goes.
    assert_eq!(keep_for(&db).unwrap(), KeepFor::Always);
    assert_eq!(tidy(&db, now).unwrap(), 0);
    // 90 days: the old finished one goes; the recent and the open stay.
    set_keep_for(&db, KeepFor::Days90).unwrap();
    assert_eq!(tidy(&db, now).unwrap(), 1);
    assert_eq!(ids(&db, Show::All, "").len(), 2);
    assert!(ids(&db, Show::All, "").contains(&open));
    // A year later, the recent one goes too, and the open one never does.
    set_keep_for(&db, KeepFor::Year).unwrap();
    assert_eq!(tidy(&db, now + 366 * day).unwrap(), 1);
    assert_eq!(ids(&db, Show::All, ""), [open]);
}

#[test]
fn search_matches_a_capital_with_an_accent_when_typed_the_same_way() {
    let mut db = database();
    let a = send(&mut db, 2, "Über uns kaputt", "", 100);
    assert_eq!(ids(&db, Show::All, "Über"), [a]);
    assert_eq!(ids(&db, Show::All, "uns"), [a]);
}

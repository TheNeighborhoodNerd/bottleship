#![allow(clippy::unwrap_used)]
use super::*;
use crate::reports::{EntryKind, Kind, New, Status, Viewer};

fn db() -> Connection {
    let mut connection = Connection::open_in_memory().unwrap();
    crate::db::migrate(&mut connection).unwrap();
    connection
}

fn person(db: &Connection, id: i64, role: &str, email: Option<&str>, confirmed: bool) {
    db.execute(
        "INSERT INTO accounts (id, username, username_key, password_hash, role, created_at, email, email_key, email_confirmed)
         VALUES (?1, ?2, ?2, 'x', ?3, 0, ?4, ?4, ?5)",
        params![id, format!("person{id}"), role, email, confirmed],
    )
    .unwrap();
}

fn send_report(db: &mut Connection) -> i64 {
    crate::reports::create(
        db,
        3,
        &New {
            kind: Kind::Problem,
            title: "Plex won't play\r\nBcc: x@y.z",
            body: "It spins.",
            page: "/apps",
            app: "Plex",
        },
        100,
    )
    .unwrap()
    .unwrap()
}

fn world() -> Connection {
    let db = db();
    person(&db, 1, "admin", Some("sam@example.com"), true);
    person(&db, 2, "admin", Some("kit@example.com"), false);
    person(&db, 3, "member", Some("robin@example.com"), true);
    db
}

#[test]
fn a_new_report_emails_confirmed_admins_once() {
    let mut db = world();
    let id = send_report(&mut db);
    let ready = due(&db, 100, 50).unwrap();
    assert_eq!(ready.len(), 1, "{ready:?}");
    assert_eq!(
        (ready[0].to.as_str(), ready[0].what, ready[0].report),
        ("sam@example.com", What::New, id)
    );
    sent(&db, ready[0].id).unwrap();
    assert!(due(&db, 100, 50).unwrap().is_empty());
}

#[test]
fn an_unconfirmed_address_gets_nothing() {
    let mut db = world();
    send_report(&mut db);
    db.execute("UPDATE accounts SET email_confirmed = 0 WHERE id = 1", [])
        .unwrap();
    assert!(due(&db, 100, 50).unwrap().is_empty());
    let left: i64 = db
        .query_row("SELECT COUNT(*) FROM report_outbox", [], |r| r.get(0))
        .unwrap();
    assert_eq!(left, 0, "dropped, not waiting for ever");
}

#[test]
fn a_member_gets_email_only_if_ticked_and_allowed() {
    let mut db = world();
    let id = send_report(&mut db);
    db.execute("DELETE FROM report_outbox", []).unwrap();
    let answer = |db: &mut Connection, at| {
        crate::reports::add_entry(
            db,
            id,
            Viewer::Admin(1),
            EntryKind::Reply,
            "Which show?",
            false,
            "x",
            at,
        )
        .unwrap()
        .unwrap();
    };
    answer(&mut db, 200);
    assert!(due(&db, 200, 50).unwrap().is_empty(), "off until they tick");
    set_member_wants(&db, 3, true).unwrap();
    answer(&mut db, 300);
    let ready = due(&db, 300, 50).unwrap();
    assert_eq!(ready.len(), 1);
    assert_eq!(
        (ready[0].to.as_str(), ready[0].what),
        ("robin@example.com", What::AdminAnswered)
    );
    sent(&db, ready[0].id).unwrap();
    // The admin may switch member email off for everyone.
    save_settings(&db, true, false).unwrap();
    answer(&mut db, 400);
    assert!(due(&db, 400, 50).unwrap().is_empty());
    // Finishing tells a member who ticked it, when allowed.
    save_settings(&db, true, true).unwrap();
    crate::reports::set_status(&mut db, id, Status::Done, ("a", "b"), 500).unwrap();
    assert!(
        due(&db, 500, 50)
            .unwrap()
            .iter()
            .any(|d| d.what == What::Finished)
    );
}

#[test]
fn a_note_is_never_emailed() {
    let mut db = world();
    let id = send_report(&mut db);
    db.execute("DELETE FROM report_outbox", []).unwrap();
    set_member_wants(&db, 3, true).unwrap();
    crate::reports::add_entry(
        &mut db,
        id,
        Viewer::Admin(1),
        EntryKind::Note,
        "private",
        false,
        "x",
        200,
    )
    .unwrap()
    .unwrap();
    let n: i64 = db
        .query_row("SELECT COUNT(*) FROM report_outbox", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 0);
}

#[test]
fn a_members_answer_goes_to_the_assigned_admin_only() {
    let mut db = world();
    person(&db, 4, "admin", Some("june@example.com"), true);
    let id = send_report(&mut db);
    db.execute("DELETE FROM report_outbox", []).unwrap();
    crate::reports::assign(&db, id, Some(4), 150).unwrap();
    crate::reports::add_entry(
        &mut db,
        id,
        Viewer::Member(3),
        EntryKind::Reply,
        "All of them",
        false,
        "x",
        200,
    )
    .unwrap()
    .unwrap();
    let ready = due(&db, 200, 50).unwrap();
    assert_eq!(
        ready.iter().map(|d| d.to.as_str()).collect::<Vec<_>>(),
        ["june@example.com"]
    );
}

#[test]
fn mail_down_retries_later_and_gives_up_after_a_day() {
    let mut db = world();
    send_report(&mut db);
    let first = due(&db, 100, 50).unwrap()[0].id;
    failed(&db, first, 100).unwrap();
    assert!(due(&db, 100 + 59, 50).unwrap().is_empty());
    assert_eq!(due(&db, 100 + 60, 50).unwrap().len(), 1, "after a minute");
    failed(&db, first, 160).unwrap();
    assert_eq!(wait_after(2), 300);
    assert_eq!(given_up(&db).unwrap(), 0);
    failed(&db, first, 100 + GIVE_UP_AFTER).unwrap();
    assert_eq!(given_up(&db).unwrap(), 1);
    assert!(
        due(&db, 100 + GIVE_UP_AFTER + 10_000, 50)
            .unwrap()
            .is_empty()
    );
    forget_given_up(&db).unwrap();
    assert_eq!(given_up(&db).unwrap(), 0);
}

#[test]
fn an_alert_place_for_new_reports_is_not_emailed_twice() {
    let mut db = world();
    db.execute(
        "INSERT INTO alert_destinations (service, shown, sealed, kinds, made_at) VALUES ('email', 'SAM@example.com', x'00', 'report_new,other', 0)",
        [],
    )
    .unwrap();
    send_report(&mut db);
    assert!(due(&db, 100, 50).unwrap().is_empty());
}

#[test]
fn a_line_break_in_a_title_cannot_add_a_header() {
    let mut db = world();
    send_report(&mut db);
    let d = due(&db, 100, 50).unwrap().remove(0);
    let (subject, body) = text(&d, "https://b.example/reports/one?id=1");
    // The subject is made one line by the mail layer; the body keeps the
    // text as plain text after a blank line, so it can't be a header.
    let message = crate::mail::Message::new("sam@example.com", &subject, &body).unwrap();
    let _ = message;
    assert!(body.contains("Open report: https://b.example/reports/one?id=1"));
    assert!(!crate::mail::one_line(&subject).contains('\n'));
}

#[test]
fn the_admin_switch_stops_admin_email() {
    let mut db = world();
    save_settings(&db, false, true).unwrap();
    send_report(&mut db);
    assert!(due(&db, 100, 50).unwrap().is_empty());
}

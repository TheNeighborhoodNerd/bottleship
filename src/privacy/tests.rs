#![allow(clippy::unwrap_used)]
use super::*;

fn db() -> Connection {
    let mut connection = Connection::open_in_memory().unwrap();
    crate::db::migrate(&mut connection).unwrap();
    connection.execute("PRAGMA foreign_keys = OFF", []).unwrap();
    connection
}

fn account(db: &Connection, id: i64, role: &str) {
    db.execute(
        "INSERT INTO accounts (id, username, username_key, password_hash, role, created_at) VALUES (?1, ?2, ?2, 'x', ?3, 0)",
        params![id, format!("person{id}"), role],
    )
    .unwrap();
}

#[test]
fn every_kind_of_data_has_a_complete_plain_sentence_in_four_parts() {
    for feature in Feature::ALL {
        let sheet = words::sheet(feature);
        for part in [sheet.what, sheet.why, sheet.how_long, sheet.who] {
            assert!(
                part.len() > 5 && part.ends_with('.'),
                "{feature:?}: {part:?}"
            );
        }
        assert!(
            sheet.how_long.chars().any(|c| c.is_ascii_digit())
                || sheet.how_long.contains("Until")
                || sheet.how_long.contains("days"),
            "{feature:?}"
        );
    }
    for share in Share::ALL {
        assert!(words::share(share).ends_with('.'));
    }
    // A required item says it is needed to have an account.
    for feature in Feature::ALL
        .into_iter()
        .filter(|f| f.required() && !f.admins_only())
    {
        assert!(
            words::sheet(feature)
                .why
                .contains("needed to have an account"),
            "{feature:?}"
        );
    }
}

#[test]
fn the_notice_lists_what_is_on_and_only_what_is_on() {
    let db = db();
    let plain = facts(&db).unwrap();
    assert!(plain.keeps(Feature::Account));
    assert!(
        !plain.keeps(Feature::Visits),
        "a new install counts nothing"
    );
    assert!(
        !plain.keeps(Feature::Funnels)
            && !plain.keeps(Feature::Notices)
            && !plain.shares_anything()
    );
    let before = items(&plain, false);
    db.execute(
        "INSERT INTO visit_links (name, target, made_at) VALUES ('donate', '/x', 0)",
        [],
    )
    .unwrap();
    db.execute("INSERT INTO mail_settings (id, preset, host, port, security, username, sealed_password, from_address, from_name, link_address) VALUES (1,'x','h',25,'tls','u',x'00','a@b.c','n','l')", []).unwrap();
    let more = facts(&db).unwrap();
    assert!(more.keeps(Feature::Funnels) && more.shares(Share::Mail) && more.shares_anything());
    assert_eq!(items(&more, false).len(), before.len() + 2);
    // An admin is told about the admin-only item too.
    assert_eq!(items(&more, true).len(), items(&more, false).len() + 1);
}

#[test]
fn more_collection_asks_again_and_less_does_not() {
    let db = db();
    account(&db, 1, "member");
    assert!(
        needs_ok(&db, 1, false).unwrap(),
        "a new person has something to read"
    );
    acknowledge(&db, 1, false, 10).unwrap();
    assert!(!needs_ok(&db, 1, false).unwrap());
    // Switching a feature on that keeps more asks again.
    db.execute(
        "INSERT INTO visit_links (name, target, made_at) VALUES ('donate', '/x', 0)",
        [],
    )
    .unwrap();
    assert!(needs_ok(&db, 1, false).unwrap());
    acknowledge(&db, 1, false, 20).unwrap();
    assert!(!needs_ok(&db, 1, false).unwrap());
    // Switching it off again keeps less: nothing to read.
    db.execute("DELETE FROM visit_links", []).unwrap();
    assert!(!needs_ok(&db, 1, false).unwrap());
}

#[test]
fn each_person_is_told_once_while_it_is_unread() {
    let db = db();
    account(&db, 1, "member");
    account(&db, 2, "admin");
    assert_eq!(tell_members(&db, 5).unwrap(), 2);
    assert_eq!(tell_members(&db, 6).unwrap(), 0, "not twice while unread");
    acknowledge(&db, 1, false, 7).unwrap();
    db.execute("UPDATE notifications SET read_at = 8", [])
        .unwrap();
    assert_eq!(
        tell_members(&db, 9).unwrap(),
        1,
        "the admin still hasn't said OK"
    );
    let link: String = db
        .query_row(
            "SELECT link FROM notifications WHERE kind = 'privacy' LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(link, "/privacy");
}

#[test]
fn the_sell_line_is_on_until_turned_off_and_the_extra_text_is_kept_short() {
    let db = db();
    assert!(facts(&db).unwrap().sell_nothing);
    save_admin_part(&db, false, &"a".repeat(3000)).unwrap();
    let saved = facts(&db).unwrap();
    assert!(!saved.sell_nothing);
    assert_eq!(saved.extra.len(), MAX_EXTRA);
}

#[test]
fn turning_visits_on_asks_members_again() {
    let db = db();
    account(&db, 1, "member");
    acknowledge(&db, 1, false, 10).unwrap();
    assert!(!needs_ok(&db, 1, false).unwrap());
    db.execute(
        "INSERT INTO settings (key, value) VALUES ('feature_visits', '1')
         ON CONFLICT (key) DO UPDATE SET value = '1'",
        [],
    )
    .unwrap();
    assert!(facts(&db).unwrap().keeps(Feature::Visits));
    assert!(needs_ok(&db, 1, false).unwrap());
}

fn visits_on(db: &Connection) {
    db.execute(
        "INSERT INTO settings (key, value) VALUES ('feature_visits', '1')
         ON CONFLICT (key) DO UPDATE SET value = '1'",
        [],
    )
    .unwrap();
}

#[test]
fn a_member_who_has_not_answered_is_not_allowed() {
    let db = db();
    account(&db, 1, "member");
    visits_on(&db);
    assert!(!allows(&db, 1, Feature::Visits).unwrap());
    assert_eq!(choices(&db, 1).unwrap(), vec![(Feature::Visits, None)]);
}

#[test]
fn only_what_is_on_is_asked() {
    let db = db();
    account(&db, 1, "member");
    assert!(choices(&db, 1).unwrap().is_empty(), "visits are off");
}

#[test]
fn yes_then_no_thanks_keeps_the_last_answer() {
    let db = db();
    account(&db, 1, "member");
    visits_on(&db);
    let notice = "a".repeat(64);
    choose(&db, 1, Feature::Visits, true, &notice, 10).unwrap();
    assert!(allows(&db, 1, Feature::Visits).unwrap());
    choose(&db, 1, Feature::Visits, false, &notice, 20).unwrap();
    assert!(!allows(&db, 1, Feature::Visits).unwrap());
    assert_eq!(
        choices(&db, 1).unwrap(),
        vec![(Feature::Visits, Some(false))]
    );
    assert_eq!(said_yes(&db, Feature::Visits).unwrap(), Vec::<i64>::new());
}

#[test]
fn each_answer_saves_member_notice_date_and_choice() {
    let db = db();
    account(&db, 4, "member");
    let shown = items(&facts(&db).unwrap(), false);
    let version = notice_version(&shown);
    assert_eq!(version.len(), 64);
    choose(&db, 4, Feature::Visits, true, &version, 1234).unwrap();
    let row: (i64, String, i64, String) = db
        .query_row(
            "SELECT account_id, feature, at, notice FROM privacy_choices",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    assert_eq!(row, (4, "visits".to_string(), 1234, version));
}

#[test]
fn no_feature_today_keeps_anything_personal_about_visitors() {
    for feature in Feature::ALL {
        assert!(!feature.about_visitors(), "{feature:?}");
    }
    let everything = Facts {
        visits: true,
        machines: true,
        network: true,
        stream_places: false,
        funnels: true,
        notices: true,
        mail: true,
        cloudflare: true,
        plex: true,
        unknown_apps: true,
        sell_nothing: true,
        ..Facts::default()
    };
    assert!(!visitors_need_notice(&everything));
}

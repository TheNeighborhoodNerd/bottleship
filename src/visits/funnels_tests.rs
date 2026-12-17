#![allow(clippy::unwrap_used)]
use super::*;

fn db() -> Connection {
    let mut connection = Connection::open_in_memory().unwrap();
    crate::db::migrate(&mut connection).unwrap();
    connection
}

#[test]
fn a_link_goes_only_where_it_may() {
    for good in [
        "https://ko-fi.com/club",
        "http://example.org",
        "/donate",
        "/p/thanks?x=1",
    ] {
        assert!(target_ok(good), "{good}");
    }
    for bad in [
        "javascript:alert(1)",
        "//evil.example",
        "/\\evil.example",
        "ftp://x.example",
        "https://",
        "https://nodot",
        "/a b",
        "",
        "data:text/html,hi",
    ] {
        assert!(!target_ok(bad), "{bad}");
    }
}

#[test]
fn steps_are_two_to_six_pages_or_link_names() {
    assert_eq!(
        parse_steps("/invite\n sign-up \n/welcome").unwrap(),
        [
            Step::Page("/invite".into()),
            Step::Link("sign-up".into()),
            Step::Page("/welcome".into())
        ]
    );
    assert_eq!(parse_steps("/only"), Err(Refused::StepsBad));
    assert_eq!(parse_steps("/a\n/a"), Err(Refused::StepsBad));
    assert_eq!(parse_steps("/a\nNot A Name"), Err(Refused::StepsBad));
    assert_eq!(
        parse_steps("/1\n/2\n/3\n/4\n/5\n/6\n/7"),
        Err(Refused::StepsBad)
    );
}

#[test]
fn a_counted_link_counts_by_day_and_sends_on() {
    let db = db();
    assert_eq!(
        add_link(&db, "donate", "https://ko-fi.com/club", 1).unwrap(),
        Ok(())
    );
    assert_eq!(
        add_link(&db, "donate", "/x", 1).unwrap(),
        Err(Refused::NameTaken)
    );
    assert_eq!(
        add_link(&db, "Bad Name", "/x", 1).unwrap(),
        Err(Refused::NameBad)
    );
    assert_eq!(
        hit(&db, "donate", "2026-12-12").unwrap().as_deref(),
        Some("https://ko-fi.com/club")
    );
    hit(&db, "donate", "2026-12-12").unwrap();
    hit(&db, "donate", "2026-12-13").unwrap();
    assert_eq!(hit(&db, "nope", "2026-12-12").unwrap(), None);
    let step = Step::Link("donate".into());
    assert_eq!(count(&db, &step, "2026-12-12", "2026-12-12").unwrap(), 2);
    assert_eq!(count(&db, &step, "2026-12-01", "2026-12-31").unwrap(), 3);
    delete_link(&db, "donate").unwrap();
    assert_eq!(count(&db, &step, "2026-12-01", "2026-12-31").unwrap(), 0);
}

#[test]
fn a_funnel_shows_each_step_and_the_drop() {
    let db = db();
    add_link(&db, "donate", "https://ko-fi.com/club", 1)
        .unwrap()
        .unwrap();
    db.execute(
        "INSERT INTO visits_daily VALUES ('2026-12-12','bottleship','/support',100,0,100)",
        [],
    )
    .unwrap();
    for _ in 0..30 {
        hit(&db, "donate", "2026-12-12").unwrap();
    }
    assert_eq!(
        add_funnel(&db, "Giving", "/support\ndonate", 1).unwrap(),
        Ok(())
    );
    assert_eq!(
        add_funnel(&db, "Bad", "/support\nmissing", 1).unwrap(),
        Err(Refused::NoSuchLink)
    );
    let all = funnels(&db).unwrap();
    assert_eq!(all.len(), 1);
    let result = counted(&db, &all[0], "2026-12-01", "2026-12-31").unwrap();
    assert_eq!(result[0].count, 100);
    assert_eq!(result[1].count, 30);
    assert_eq!(result[1].dropped, Some(70));
    assert_eq!(result[0].dropped, None);
}

#[test]
fn no_table_holds_a_person() {
    let db = db();
    for table in ["visit_links", "visit_link_days", "visit_funnels"] {
        let columns: Vec<String> = db
            .prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        for column in columns {
            for banned in [
                "address", "ip", "agent", "cookie", "visitor", "account", "hash",
            ] {
                assert!(!column.contains(banned), "{table}.{column}");
            }
        }
    }
}

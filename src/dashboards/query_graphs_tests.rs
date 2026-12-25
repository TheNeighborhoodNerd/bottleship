#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use super::*;
use crate::integrations::queries::Line;
use crate::web::pieces::chart::Unit;

const NOW: i64 = 1_800_000_000;

fn db() -> Connection {
    let mut db = Connection::open_in_memory().unwrap();
    crate::db::migrate(&mut db).unwrap();
    db.execute_batch(
        "PRAGMA foreign_keys = ON;
         INSERT INTO app_connections (id, name, kind, address, created_at) VALUES
             (1, 'Home', 'prometheus', 'http://prom.lan', 0),
             (2, 'News', 'rss', 'http://news.lan/feed', 0);",
    )
    .unwrap();
    db
}

fn graph(connection: i64, name: &str, query: &str) -> QueryGraph {
    QueryGraph {
        id: 0,
        name: name.to_string(),
        connection,
        query: query.to_string(),
        span: Range::Day,
        shown: Shown::Share,
    }
}

fn answered(id: i64, query: &str, address: &str) -> Answered {
    Answered {
        graph: id,
        connection: 1,
        query: query.to_string(),
        span: Range::Hour,
        address: address.to_string(),
        drawn: Some(Drawn {
            lines: vec![Line {
                label: String::new(),
                points: vec![(NOW, 0.25)],
            }],
            found: 1,
            title: None,
        }),
    }
}

#[test]
fn a_graph_needs_a_name_a_query_and_an_app_that_can_be_asked() {
    let db = db();
    for wrong in [
        graph(1, " ", "up"),
        graph(1, "Up", " "),
        graph(1, &"a".repeat(MOST_NAME + 1), "up"),
        graph(2, "Up", "up"),
        graph(9, "Up", "up"),
    ] {
        assert_eq!(save(&db, &wrong, NOW).unwrap(), None, "{wrong:?}");
    }
    let id = save(&db, &graph(1, " Up ", "up"), NOW).unwrap().unwrap().id;
    let kept = get(&db, id).unwrap().unwrap();
    assert_eq!((kept.name.as_str(), kept.shown), ("Up", Shown::Share));
    // Its connection going takes it along.
    db.execute("DELETE FROM app_connections WHERE id = 1", [])
        .unwrap();
    assert!(list(&db).unwrap().is_empty());
}

#[test]
fn an_item_draws_the_last_answer_from_where_the_app_is_now() {
    let db = db();
    let id = save(&db, &graph(1, "Up", "up"), NOW).unwrap().unwrap().id;
    record(&db, &answered(id, "up", "http://prom.lan"), NOW).unwrap();
    let shown = reading(&db, id).unwrap().unwrap();
    assert_eq!((shown.source.as_str(), shown.unit), ("Home", Unit::Percent));
    assert_eq!(shown.lines[0].label, "Up");
    assert_eq!(shown.lines[0].points[0], [(NOW, 250_000)]);
    // An answer to what it asked before is left out.
    record(&db, &answered(id, "down", "http://prom.lan"), NOW + 60).unwrap();
    let asked_at: i64 = db
        .query_row("SELECT asked_at FROM query_graph_lines", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(asked_at, NOW);
    db.execute(
        "UPDATE app_connections SET address = 'http://new.lan' WHERE id = 1",
        [],
    )
    .unwrap();
    assert!(reading(&db, id).unwrap().unwrap().lines.is_empty());
    // Asking something else forgets the old answer.
    let changed = QueryGraph {
        id,
        ..graph(1, "Up", "other")
    };
    assert_eq!(save(&db, &changed, NOW).unwrap().unwrap().id, id);
    let kept: i64 = db
        .query_row("SELECT COUNT(*) FROM query_graph_lines", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(kept, 0);
    assert_eq!(remove(&db, id).unwrap().as_deref(), Some("Up"));
    assert!(reading(&db, id).unwrap().is_none());
}

#[test]
fn a_newly_chosen_graph_is_told_from_one_that_was_there() {
    let with = |id| graph::item_of(id, Range::Month);
    assert!(newly_chosen(&with(1), &Map::new()));
    assert!(newly_chosen(&with(2), &with(1)));
    assert!(!newly_chosen(&with(1), &with(1)));
    assert_eq!(with(1)["range"], "24 hours", "an item has no month");
}

#[test]
fn a_failed_try_waits_its_turn_and_keeps_the_last_answer() {
    let db = db();
    let id = save(&db, &graph(1, "Up", "up"), NOW).unwrap().unwrap().id;
    let kept = || -> (i64, String) {
        db.query_row("SELECT asked_at, lines FROM query_graph_lines", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap()
    };
    let failed = |address: &str| Answered {
        drawn: None,
        ..answered(id, "up", address)
    };
    record(&db, &failed("http://prom.lan"), NOW).unwrap();
    assert_eq!(kept(), (NOW, "[]".to_string()), "a first try counts too");
    record(&db, &answered(id, "up", "http://prom.lan"), NOW + 60).unwrap();
    let last = kept().1;
    record(&db, &failed("http://prom.lan"), NOW + 120).unwrap();
    assert_eq!(kept(), (NOW + 120, last));
    // The app moved: the old one's answer isn't shown as the new one's.
    record(&db, &failed("http://new.lan"), NOW + 180).unwrap();
    assert_eq!(kept(), (NOW + 180, "[]".to_string()));
}

fn put_on(db: &Connection, tile: i64, graph: i64, visibility: &str) {
    let options = Value::Object(graph::item_of(graph, Range::Day)).to_string();
    db.execute(
        "INSERT INTO tiles (id, dashboard_id, position, kind, title, address, body, width, height,
                            visibility, options)
         VALUES (?1, 1, ?1, 'graph', 'Up', '', '', 3, 3, ?2, ?3)",
        params![tile, visibility, options],
    )
    .unwrap();
}

fn seen_by(db: &Connection) -> Vec<String> {
    db.prepare("SELECT visibility FROM tiles ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

#[test]
fn a_graph_that_shows_something_else_goes_back_to_admins() {
    let db = db();
    db.execute_batch(
        "INSERT INTO app_connections (id, name, kind, address, created_at)
             VALUES (3, 'Other', 'prometheus', 'http://other.lan', 0);
         INSERT INTO dashboards (id, name, position, created_at) VALUES (1, 'Family', 1, 0);",
    )
    .unwrap();
    let id = save(&db, &graph(1, "Up", "up"), NOW).unwrap().unwrap().id;
    let other = save(&db, &graph(1, "Else", "up"), NOW).unwrap().unwrap().id;
    let open = || {
        db.execute("DELETE FROM tiles", []).unwrap();
        put_on(&db, 1, id, "same");
        put_on(&db, 2, id, "signed_in");
        put_on(&db, 3, id, "admins");
        put_on(&db, 4, other, "same");
    };
    let change = |to: QueryGraph| save(&db, &QueryGraph { id, ..to }, NOW).unwrap().unwrap();
    open();
    // How it is called or drawn is not what it shows.
    let looks = QueryGraph {
        span: Range::Hour,
        shown: Shown::Number,
        ..graph(1, "Renamed", " up ")
    };
    assert_eq!(change(looks).narrowed, 0);
    assert_eq!(seen_by(&db), ["same", "signed_in", "admins", "same"]);
    assert_eq!(change(graph(1, "Up", "secret_thing")).narrowed, 2);
    assert_eq!(seen_by(&db), ["admins", "admins", "admins", "same"]);
    open();
    assert_eq!(change(graph(3, "Up", "secret_thing")).narrowed, 2);
    assert_eq!(seen_by(&db), ["admins", "admins", "admins", "same"]);
}

#[test]
fn a_removed_graphs_number_is_never_used_again() {
    let db = db();
    let id = save(&db, &graph(1, "Up", "up"), NOW).unwrap().unwrap().id;
    remove(&db, id).unwrap();
    let next = save(&db, &graph(1, "Else", "other"), NOW).unwrap().unwrap();
    assert!(next.id > id);
}

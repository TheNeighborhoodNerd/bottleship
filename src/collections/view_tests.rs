#![allow(clippy::unwrap_used)]
use super::*;
use crate::access::Access;
use crate::collections::{CollectionId, RowId};

fn field(key: &str, kind: FieldKind, options: &[&str]) -> Field {
    Field {
        key: key.into(),
        label: key.into(),
        kind,
        options: options.iter().map(|o| (*o).to_string()).collect(),
        required: false,
    }
}

fn table() -> Collection {
    Collection {
        id: CollectionId::new(1),
        slug: "sign-ups".into(),
        name: "Sign-ups".into(),
        shape: None,
        currency: "$".into(),
        access: Access::Admins,
        editors: Access::Admins,
        version: 1,
        made_at: 0,
        fields: vec![
            field("name", FieldKind::Text, &[]),
            field("shift", FieldKind::Choice, &["Morning", "Evening"]),
            field("paid", FieldKind::Money, &[]),
            field("done", FieldKind::YesNo, &[]),
        ],
    }
}

fn row(id: i64, values: serde_json::Value) -> Row {
    Row {
        id: RowId::new(id),
        values: values.as_object().unwrap().clone(),
        changed_at: 0,
        changed_by: None,
    }
}

fn rows() -> Vec<Row> {
    vec![
        row(
            1,
            serde_json::json!({"name": "sam", "shift": "Morning", "paid": 1000, "done": true}),
        ),
        row(
            2,
            serde_json::json!({"name": "Robin", "shift": "Evening", "paid": 250}),
        ),
        row(
            3,
            serde_json::json!({"name": "alex", "paid": 99900, "done": true}),
        ),
        row(4, serde_json::json!({"name": "Blake", "shift": "Morning"})),
    ]
}

fn ids(shown: &[&Row]) -> Vec<i64> {
    shown.iter().map(|row| row.id.get()).collect()
}

fn query(search: &str, sort: Option<&str>, dir: &str, filter: Option<&str>, is: &str) -> RowQuery {
    let only = filter.map(|key| format!("{key}={is}"));
    RowQuery::parse(&table(), Some(search), sort, Some(dir), only.as_deref())
}

#[test]
fn no_choice_keeps_the_tables_own_order() {
    let all = rows();
    let q = query("", None, "up", None, "");
    assert!(!q.is_active());
    assert_eq!(ids(&apply(&table(), &all, &q)), [1, 2, 3, 4]);
}

#[test]
fn sort_by_text_without_case_and_by_amount_by_size_with_empty_ones_last() {
    let all = rows();
    let by =
        |key: &str, dir: &str| ids(&apply(&table(), &all, &query("", Some(key), dir, None, "")));
    assert_eq!(by("name", "up"), [3, 4, 2, 1]);
    assert_eq!(by("name", "down"), [1, 2, 4, 3]);
    // 250, 1000, 99900 (not "1000" < "250" as words); blank last both ways.
    assert_eq!(by("paid", "up"), [2, 1, 3, 4]);
    assert_eq!(by("paid", "down"), [3, 1, 2, 4]);
    assert_eq!(by("shift", "up").last(), Some(&3));
    assert_eq!(by("shift", "down").last(), Some(&3));
}

#[test]
fn search_looks_in_every_field_as_shown() {
    let all = rows();
    let found = |text: &str| ids(&apply(&table(), &all, &query(text, None, "up", None, "")));
    assert_eq!(found("ROBIN"), [2]);
    assert_eq!(found("morning"), [1, 4]);
    assert_eq!(found("$10.00"), [1], "money as it is shown");
    assert!(found("nothing like it").is_empty());
}

#[test]
fn filter_by_a_choice_or_yes_no_and_the_search_narrows_further() {
    let all = rows();
    let morning = query("", None, "up", Some("shift"), "Morning");
    assert_eq!(ids(&apply(&table(), &all, &morning)), [1, 4]);
    let done = query("", None, "up", Some("done"), "yes");
    assert_eq!(ids(&apply(&table(), &all, &done)), [1, 3]);
    let not_done = query("", None, "up", Some("done"), "no");
    assert_eq!(
        ids(&apply(&table(), &all, &not_done)),
        [2, 4],
        "a blank is not done"
    );
    let both = query("sam", None, "up", Some("shift"), "Morning");
    assert_eq!(ids(&apply(&table(), &all, &both)), [1]);
}

#[test]
fn things_that_make_no_sense_are_dropped() {
    let q = query("", Some("password"), "up", Some("name"), "sam");
    assert_eq!(
        (q.sort, q.filter),
        (None, None),
        "no such field; text can't be filtered"
    );
    let long = "x".repeat(500);
    assert_eq!(query(&long, None, "up", None, "").search.len(), 60);
}

#[test]
fn a_click_goes_up_down_back_and_links_keep_the_rest() {
    let q = query("a b", Some("name"), "up", Some("shift"), "Morning");
    assert_eq!(q.next_sort("name"), Some(("name".into(), false)));
    assert_eq!(
        query("", Some("name"), "down", None, "").next_sort("name"),
        None
    );
    assert_eq!(q.next_sort("paid"), Some(("paid".into(), true)));
    assert_eq!(
        q.link(
            "/collection",
            "sign-ups",
            Some(&("paid".to_string(), false))
        ),
        "/collection?c=sign-ups&q=a%20b&sort=paid&dir=down&only=shift%3DMorning"
    );
}

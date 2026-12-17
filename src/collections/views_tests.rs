#![allow(clippy::unwrap_used)]
use super::*;
use crate::access::Access;
use crate::collections::CollectionId;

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
        slug: "jobs".into(),
        name: "Jobs".into(),
        shape: None,
        currency: "$".into(),
        access: Access::Admins,
        editors: Access::Admins,
        version: 1,
        made_at: 0,
        fields: vec![
            field("name", FieldKind::Text, &[]),
            field("stage", FieldKind::Choice, &["Todo", "Doing", "Done"]),
            field("due", FieldKind::Date, &[]),
            field("cost", FieldKind::Money, &[]),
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
            serde_json::json!({"name": "Paint", "stage": "Todo", "due": "2026-12-11 18:30", "cost": 1000}),
        ),
        row(
            2,
            serde_json::json!({"name": "Fence", "stage": "Done", "due": "2026-12-11", "cost": 3000}),
        ),
        row(
            3,
            serde_json::json!({"name": "Roof", "stage": "Todo", "due": "2027-01-02"}),
        ),
        row(4, serde_json::json!({"name": "Gutter"})),
    ]
}

#[test]
fn the_mode_is_the_table_unless_a_known_one_is_asked_for() {
    assert_eq!(Mode::parse(Some("cards")), Mode::Cards);
    assert_eq!(Mode::parse(Some("calendar")), Mode::Calendar);
    assert_eq!(Mode::parse(Some("nonsense")), Mode::Table);
    assert_eq!(Mode::parse(None), Mode::Table);
}

#[test]
fn the_calendar_puts_rows_on_their_day_and_counts_the_undated() {
    let collection = table();
    let all = rows();
    let shown: Vec<&Row> = all.iter().collect();
    let by = date_field(&collection, None).unwrap();
    let today = Date::new(2026, 12, 11).unwrap();
    let month = calendar(&collection, &shown, by, None, today);
    assert_eq!(month.title, "December 2026");
    assert_eq!(month.this, "2026-12");
    assert_eq!(month.before, "2026-11");
    assert_eq!(month.after, "2027-01");
    assert_eq!(month.undated, 1);
    let day = month.weeks.iter().flatten().find(|d| d.today).unwrap();
    assert_eq!(day.date, "2026-12-11");
    let titles: Vec<&str> = day.entries.iter().map(|e| e.title.as_str()).collect();
    assert_eq!(titles, ["Paint", "Fence"]);
    // The week of the 2nd of January falls in December's last row.
    let january = calendar(&collection, &shown, by, Some("2027-01"), today);
    let found = january
        .weeks
        .iter()
        .flatten()
        .find(|d| d.date == "2027-01-02")
        .unwrap();
    assert_eq!(found.entries.len(), 1);
}

#[test]
fn a_month_that_cannot_be_read_is_this_month() {
    let collection = table();
    let by = date_field(&collection, None).unwrap();
    let today = Date::new(2026, 12, 11).unwrap();
    let month = calendar(&collection, &[], by, Some("not-a-month"), today);
    assert_eq!(month.this, "2026-12");
}

#[test]
fn the_chart_counts_by_choice_in_the_lists_order_and_adds_money() {
    let collection = table();
    let all = rows();
    let shown: Vec<&Row> = all.iter().collect();
    let group = group_field(&collection, None).unwrap();
    assert_eq!(group.key, "stage");
    let counted = chart(
        &collection,
        &shown,
        group,
        None,
        "No stage",
        ("Yes", "No"),
        "Other",
    );
    let seen: Vec<(&str, &str, u8)> = counted
        .iter()
        .map(|b| (b.label.as_str(), b.words.as_str(), b.percent))
        .collect();
    assert_eq!(
        seen,
        [
            ("Todo", "2", 100),
            ("Doing", "0", 0),
            ("Done", "1", 50),
            ("No stage", "1", 50)
        ]
    );
    let cost = collection.field("cost");
    let added = chart(
        &collection,
        &shown,
        group,
        cost,
        "No stage",
        ("Yes", "No"),
        "Other",
    );
    assert_eq!(added[0].words, "$10.00");
    assert_eq!(added[2].words, "$30.00");
    assert_eq!(added[2].percent, 100);
}

#[test]
fn the_chart_groups_dates_by_month() {
    let collection = table();
    let all = rows();
    let shown: Vec<&Row> = all.iter().collect();
    let due = collection.field("due").unwrap();
    let bars = chart(&collection, &shown, due, None, "None", ("Y", "N"), "Other");
    let labels: Vec<&str> = bars.iter().map(|b| b.label.as_str()).collect();
    assert_eq!(labels, ["2026-12", "2027-01", "None"]);
}

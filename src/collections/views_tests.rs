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
    let month = calendar(&collection, &shown, by, None, None, today);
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
    let january = calendar(&collection, &shown, by, None, Some("2027-01"), today);
    let found = january
        .weeks
        .iter()
        .flatten()
        .find(|d| d.date == "2027-01-02")
        .unwrap();
    assert_eq!(found.entries.len(), 1);
}

/// A table with an event's start and end dates.
fn events() -> Collection {
    let mut collection = table();
    collection.fields.push(field("ends", FieldKind::Date, &[]));
    collection
}

#[test]
fn an_event_that_lasts_days_is_on_each_of_them() {
    let collection = events();
    let all = [
        row(
            1,
            serde_json::json!({"name": "Fair", "due": "2026-12-30", "ends": "2027-01-02 17:00"}),
        ),
        row(2, serde_json::json!({"name": "Walk", "due": "2026-12-31"})),
    ];
    let shown: Vec<&Row> = all.iter().collect();
    let by = date_field(&collection, Some("due")).unwrap();
    let until = end_field(&collection, by, Some("ends"));
    assert!(until.is_some());
    let today = Date::new(2026, 12, 11).unwrap();
    let on = |month: &Month, date: &str| -> Vec<String> {
        month
            .weeks
            .iter()
            .flatten()
            .find(|day| day.date == date && day.in_month)
            .map(|day| {
                day.entries
                    .iter()
                    .map(|entry| entry.title.clone())
                    .collect()
            })
            .unwrap_or_default()
    };
    let december = calendar(&collection, &shown, by, until, Some("2026-12"), today);
    assert_eq!(on(&december, "2026-12-29"), Vec::<String>::new());
    assert_eq!(on(&december, "2026-12-30"), ["Fair"]);
    // A row with no end is on its start day only.
    assert_eq!(on(&december, "2026-12-31"), ["Fair", "Walk"]);
    let january = calendar(&collection, &shown, by, until, Some("2027-01"), today);
    assert_eq!(on(&january, "2027-01-01"), ["Fair"]);
    assert_eq!(on(&january, "2027-01-02"), ["Fair"]);
    assert_eq!(on(&january, "2027-01-03"), Vec::<String>::new());
    // Without the end field the same event is on its first day only.
    let one_day = calendar(&collection, &shown, by, None, Some("2027-01"), today);
    assert_eq!(on(&one_day, "2027-01-01"), Vec::<String>::new());
}

#[test]
fn an_end_before_the_start_or_far_away_cannot_fill_the_calendar() {
    let collection = events();
    let all = [
        row(
            1,
            serde_json::json!({"name": "Backwards", "due": "2026-12-20", "ends": "2026-12-10"}),
        ),
        row(
            2,
            serde_json::json!({"name": "Forever", "due": "2026-12-01", "ends": "2099-01-01"}),
        ),
        row(
            3,
            serde_json::json!({"name": "No start", "ends": "2026-12-05"}),
        ),
    ];
    let shown: Vec<&Row> = all.iter().collect();
    let by = date_field(&collection, Some("due")).unwrap();
    let until = end_field(&collection, by, Some("ends"));
    let today = Date::new(2026, 12, 11).unwrap();
    let december = calendar(&collection, &shown, by, until, Some("2026-12"), today);
    let titles_on = |date: &str| -> Vec<String> {
        december
            .weeks
            .iter()
            .flatten()
            .find(|day| day.date == date && day.in_month)
            .map(|day| {
                day.entries
                    .iter()
                    .map(|entry| entry.title.clone())
                    .collect()
            })
            .unwrap_or_default()
    };
    // The backwards one stays on its start day.
    assert_eq!(titles_on("2026-12-10"), ["Forever"]);
    assert_eq!(titles_on("2026-12-20"), ["Backwards", "Forever"]);
    assert_eq!(titles_on("2026-12-21"), ["Forever"]);
    // The faraway end is cut at 62 days: from the 1st of December to the 1st of February.
    let february = calendar(&collection, &shown, by, until, Some("2027-02"), today);
    let forever_on = |date: &str| {
        february
            .weeks
            .iter()
            .flatten()
            .find(|day| day.date == date && day.in_month)
            .is_some_and(|day| day.entries.iter().any(|entry| entry.title == "Forever"))
    };
    assert!(forever_on("2027-02-01"));
    assert!(!forever_on("2027-02-02"));
    // A row without a start is counted as undated, whatever its end.
    assert_eq!(december.undated, 1);
}

#[test]
fn the_end_field_is_a_date_field_other_than_the_start() {
    let collection = events();
    let by = date_field(&collection, Some("due")).unwrap();
    assert_eq!(
        end_field(&collection, by, Some("ends")).map(|field| field.key.as_str()),
        Some("ends")
    );
    // The start itself, a field that isn't a date, one that isn't there, and none.
    for asked in [Some("due"), Some("cost"), Some("nope"), Some(""), None] {
        assert!(end_field(&collection, by, asked).is_none(), "{asked:?}");
    }
}

#[test]
fn a_month_that_cannot_be_read_is_this_month() {
    let collection = table();
    let by = date_field(&collection, None).unwrap();
    let today = Date::new(2026, 12, 11).unwrap();
    let month = calendar(&collection, &[], by, None, Some("not-a-month"), today);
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

//! Other ways to look at a table's rows (#523 task 3): cards, a month
//! calendar and a bar chart. Pure: rows in, plain cells out, nothing is
//! changed. The look follows the public guide of a database app (cards with
//! a small label over each value, a month grid with arrows and Today, bars
//! grouped by a field); none of that app's code was read.

use jiff::ToSpan;
use jiff::civil::{Date, Weekday};
use serde_json::Value;

use super::{Collection, Field, FieldKind, Row, RowId, hundredths, value_words};

/// How the rows are laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Table,
    Cards,
    Calendar,
    Chart,
}

impl Mode {
    pub const ALL: [Self; 4] = [Self::Table, Self::Cards, Self::Calendar, Self::Chart];

    pub fn key(self) -> &'static str {
        match self {
            Self::Table => "table",
            Self::Cards => "cards",
            Self::Calendar => "calendar",
            Self::Chart => "chart",
        }
    }

    /// Anything unknown is the table.
    pub fn parse(key: Option<&str>) -> Self {
        Self::ALL
            .into_iter()
            .find(|mode| Some(mode.key()) == key)
            .unwrap_or_default()
    }
}

/// The field the calendar places rows by: the one asked for if it is a date
/// field, else the first date field.
pub fn date_field<'a>(collection: &'a Collection, asked: Option<&str>) -> Option<&'a Field> {
    asked
        .and_then(|key| collection.field(key))
        .filter(|field| field.kind == FieldKind::Date)
        .or_else(|| {
            collection
                .fields
                .iter()
                .find(|field| field.kind == FieldKind::Date)
        })
}

/// The field that says when an event ends: the one asked for, if it is a
/// date field other than the one that says when it starts.
pub fn end_field<'a>(
    collection: &'a Collection,
    start: &Field,
    asked: Option<&str>,
) -> Option<&'a Field> {
    asked
        .and_then(|key| collection.field(key))
        .filter(|field| field.kind == FieldKind::Date && field.key != start.key)
}

/// The most days after its start one event is drawn on, so a wrong end date
/// can't fill the calendar.
pub const MOST_DAYS_AFTER_START: i64 = 62;

/// The first and last day a row is on: its start day, and its end day when
/// it has one that isn't before the start (cut at [`MOST_DAYS_AFTER_START`]).
/// `None` for a row with no start day.
fn span_of(start: &Field, end: Option<&Field>, row: &Row) -> Option<(Date, Date)> {
    let first = day_of(start, row)?;
    let last = end
        .and_then(|field| day_of(field, row))
        .filter(|last| *last >= first)
        .unwrap_or(first);
    let latest = first
        .checked_add(MOST_DAYS_AFTER_START.days())
        .unwrap_or(first);
    Some((first, last.min(latest)))
}

/// The day a date field holds (`2026-12-11`, with or without a time).
pub fn day_of(field: &Field, row: &Row) -> Option<Date> {
    match row.values.get(&field.key) {
        Some(Value::String(text)) if field.kind == FieldKind::Date => {
            text.get(..10)?.parse::<Date>().ok()
        }
        _ => None,
    }
}

/// A row on a day: its address and the words that name it (its first
/// field).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: RowId,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Day {
    pub number: i8,
    pub date: String,
    pub in_month: bool,
    pub today: bool,
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Month {
    /// `December 2026`.
    pub title: String,
    /// `2026-12`, `2026-11` and `2027-01`: for the arrows.
    pub this: String,
    pub before: String,
    pub after: String,
    pub weekdays: Vec<String>,
    pub weeks: Vec<Vec<Day>>,
    /// Rows with no date in the chosen field (or one that can't be read):
    /// they are left out of the grid.
    pub undated: usize,
}

pub fn year_month(date: Date) -> String {
    format!("{:04}-{:02}", date.year(), date.month())
}

/// The first day of the month a `YYYY-MM` names.
fn first_of(text: &str) -> Option<Date> {
    let (year, month) = text.get(..7)?.split_once('-')?;
    Date::new(year.parse().ok()?, month.parse().ok()?, 1).ok()
}

/// The month grid for `asked` (`YYYY-MM`, else the month of `today`), weeks
/// starting on Monday, with each of `rows` on its day by `by`. An event with
/// an end day in `until` is on every day from its start to its end.
pub fn calendar(
    collection: &Collection,
    rows: &[&Row],
    by: &Field,
    until: Option<&Field>,
    asked: Option<&str>,
    today: Date,
) -> Month {
    let first = asked
        .and_then(first_of)
        .or_else(|| Date::new(today.year(), today.month(), 1).ok())
        .unwrap_or(today);
    let back = i64::from(
        (first.weekday().to_monday_zero_offset() - Weekday::Monday.to_monday_zero_offset())
            .rem_euclid(7),
    );
    let mut cursor = first.checked_sub(back.days()).unwrap_or(first);
    let title_of = |row: &Row| {
        collection
            .fields
            .first()
            .and_then(|field| {
                row.values
                    .get(&field.key)
                    .map(|value| value_words(field.kind, value, &collection.currency))
            })
            .unwrap_or_default()
    };
    // Each row's days, worked out once.
    let spans: Vec<(&Row, Option<(Date, Date)>)> = rows
        .iter()
        .map(|row| (*row, span_of(by, until, row)))
        .collect();
    let mut weeks = Vec::new();
    loop {
        let mut week = Vec::with_capacity(7);
        for _ in 0..7 {
            let entries = spans
                .iter()
                .filter(|(_, span)| {
                    span.is_some_and(|(first, last)| first <= cursor && cursor <= last)
                })
                .map(|(row, _)| Entry {
                    id: row.id,
                    title: title_of(row),
                })
                .collect();
            week.push(Day {
                number: cursor.day(),
                date: cursor.to_string(),
                in_month: cursor.month() == first.month(),
                today: cursor == today,
                entries,
            });
            cursor = cursor.checked_add(1.day()).unwrap_or(cursor);
        }
        weeks.push(week);
        if cursor.month() != first.month() || weeks.len() >= 6 {
            break;
        }
    }
    let weekdays = (0..7_i64)
        .filter_map(|step| {
            let monday = Date::new(2024, 1, 1).ok()?;
            jiff::fmt::strtime::format("%a", monday.checked_add(step.days()).ok()?).ok()
        })
        .collect();
    Month {
        title: jiff::fmt::strtime::format("%B %Y", first).unwrap_or_default(),
        this: year_month(first),
        before: year_month(first.checked_sub(1.month()).unwrap_or(first)),
        after: year_month(first.checked_add(1.month()).unwrap_or(first)),
        weekdays,
        weeks,
        undated: spans.iter().filter(|(_, span)| span.is_none()).count(),
    }
}

/// The classes of a day's cell in the month grid.
pub fn day_class(day: &Day) -> String {
    let mut classes = String::from("month-day");
    for (on, name) in [
        (!day.in_month, "month-out"),
        (day.today, "month-today"),
        (!day.entries.is_empty(), "month-busy"),
    ] {
        if on {
            classes.push(' ');
            classes.push_str(name);
        }
    }
    classes
}

/// The classes of a day on a page that isn't Bottleship's own (#523).
pub fn embed_day_class(day: &Day) -> String {
    let mut classes = String::from("bs-embed-day");
    for (on, name) in [
        (!day.in_month, "bs-embed-out"),
        (day.today, "bs-embed-today"),
    ] {
        if on {
            classes.push(' ');
            classes.push_str(name);
        }
    }
    classes
}

/// One bar: what it stands for, its size in words and as a share of the
/// longest bar (0 to 100).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bar {
    pub label: String,
    pub words: String,
    pub percent: u8,
    /// The bar's size in hundredths (a count for counted rows); below zero is a debt or loss.
    pub total: i64,
}

/// Which fields rows can be grouped by in a chart.
pub fn can_group(kind: FieldKind) -> bool {
    matches!(
        kind,
        FieldKind::Choice | FieldKind::YesNo | FieldKind::Date | FieldKind::Text
    )
}

/// The field a chart groups by: the one asked for, else the first choice,
/// yes/no or date field.
pub fn group_field<'a>(collection: &'a Collection, asked: Option<&str>) -> Option<&'a Field> {
    asked
        .and_then(|key| collection.field(key))
        .filter(|field| can_group(field.kind))
        .or_else(|| {
            [FieldKind::Choice, FieldKind::YesNo, FieldKind::Date]
                .into_iter()
                .find_map(|kind| collection.fields.iter().find(|field| field.kind == kind))
        })
}

/// The group a row belongs to; empty for a row with no value.
fn group_of(group: &Field, row: &Row) -> String {
    match (group.kind, row.values.get(&group.key)) {
        (FieldKind::YesNo, Some(Value::Bool(yes))) => String::from(if *yes { "yes" } else { "no" }),
        (FieldKind::Date, _) => day_of(group, row).map(year_month).unwrap_or_default(),
        (_, Some(Value::String(text))) => text.trim().to_string(),
        _ => String::new(),
    }
}

/// Most bars a chart draws; the smallest of the rest are added into one
/// "Other" bar.
pub const MOST_BARS: usize = 30;

/// The rows counted (or, with `sum` an amount field, added up) by `group`.
/// A choice keeps its list's order, a date goes by month, anything else by
/// the biggest first. `none` names the bar of rows with no value, `yes` and
/// `no` name the two answers of a yes/no field.
pub fn chart(
    collection: &Collection,
    rows: &[&Row],
    group: &Field,
    sum: Option<&Field>,
    none: &str,
    yes_no: (&str, &str),
    other: &str,
) -> Vec<Bar> {
    let mut totals: Vec<(String, i64)> = Vec::new();
    if group.kind == FieldKind::Choice {
        totals = group.options.iter().map(|o| (o.clone(), 0)).collect();
    }
    for row in rows {
        let key = group_of(group, row);
        let add = match sum {
            Some(field) => row
                .values
                .get(&field.key)
                .and_then(|value| hundredths(field.kind, value))
                .unwrap_or(0),
            None => 1,
        };
        match totals.iter_mut().find(|(label, _)| *label == key) {
            Some((_, total)) => *total += add,
            None => totals.push((key, add)),
        }
    }
    match group.kind {
        FieldKind::Choice => {}
        FieldKind::Date => totals.sort_by(|a, b| a.0.cmp(&b.0)),
        _ => totals.sort_by_key(|(_, total)| std::cmp::Reverse(*total)),
    }
    // Rows with no value go last.
    totals.sort_by_key(|(label, _)| label.is_empty());
    if totals.len() > MOST_BARS {
        let rest: i64 = totals
            .split_off(MOST_BARS - 1)
            .into_iter()
            .map(|(_, total)| total)
            .sum();
        totals.push((other.to_string(), rest));
    }
    let longest = totals.iter().map(|(_, total)| *total).max().unwrap_or(0);
    totals
        .into_iter()
        .map(|(label, total)| Bar {
            total,
            words: match sum {
                Some(field) if field.kind == FieldKind::Money => {
                    super::money_words(&collection.currency, total)
                }
                Some(_) if total % 100 == 0 => (total / 100).to_string(),
                Some(_) => format!("{}.{:02}", total / 100, total.abs() % 100),
                None => total.to_string(),
            },
            percent: if longest > 0 && total > 0 {
                u8::try_from((total * 100 / longest).clamp(1, 100)).unwrap_or(100)
            } else {
                0
            },
            label: match label.as_str() {
                "" => none.to_string(),
                "yes" if group.kind == FieldKind::YesNo => yes_no.0.to_string(),
                "no" if group.kind == FieldKind::YesNo => yes_no.1.to_string(),
                _ => label,
            },
        })
        .collect()
}

#[cfg(test)]
#[path = "views_tests.rs"]
mod tests;

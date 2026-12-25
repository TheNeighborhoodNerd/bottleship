//! A table's rows as cards, a month calendar or a bar chart (#523 task 3):
//! the picker, and the three layouts. Plain links and forms, no script; the
//! search, filter and sort of the page narrow what every layout shows.

use maud::{Markup, html};

use crate::collections::view::{RowQuery, encode};
use crate::collections::views::{self, Mode};
use crate::collections::{Collection, Field, FieldKind, Row};
use crate::machines::words;
use crate::web::Context;
use crate::web::pages::admin_collections::cell;
use crate::web::pages::common::{COLLECTION, COLLECTION_ROW};
use crate::web::text::Text;
use crate::web::ui::{Ui, hidden_field, secondary_button};

fn mode_text(mode: Mode) -> Text {
    match mode {
        Mode::Table => Text::CollectionViewTable,
        Mode::Cards => Text::CollectionViewCards,
        Mode::Calendar => Text::CollectionViewCalendar,
        Mode::Chart => Text::CollectionViewChart,
    }
}

/// The address of this table in `mode`, keeping the search and filter, with
/// more `name=value` parts (their values are plain: a field key, a month).
fn address(collection: &Collection, query: &RowQuery, mode: Mode, more: &[(&str, &str)]) -> String {
    let mut link = query.link(COLLECTION, &collection.slug, query.sort.as_ref());
    if mode != Mode::Table {
        link.push_str("&view=");
        link.push_str(mode.key());
    }
    for (name, value) in more {
        link.push('&');
        link.push_str(name);
        link.push('=');
        link.push_str(&encode(value));
    }
    link
}

/// The pick of layouts: the table, cards, calendar and chart, as links.
pub fn switch(ui: &Ui, collection: &Collection, query: &RowQuery, mode: Mode) -> Markup {
    html! {
        nav.view-switch aria-label=(ui.t(Text::CollectionViewsLabel)) {
            @for each in Mode::ALL {
                @if each == mode {
                    strong aria-current="true" { (ui.t(mode_text(each))) }
                } @else {
                    a href=(address(collection, query, each, &[])) { (ui.t(mode_text(each))) }
                }
            }
        }
    }
}

/// Hidden parts that keep the page's view through a small form.
fn keep(collection: &Collection, query: &RowQuery, mode: Mode) -> Markup {
    html! {
        (hidden_field("c", &collection.slug))
        (hidden_field("view", mode.key()))
        @if !query.search.is_empty() { (hidden_field("q", &query.search)) }
        @if let Some((key, wanted)) = &query.filter {
            (hidden_field("only", &[key.as_str(), "=", wanted.as_str()].concat()))
        }
    }
}

/// One card for each row: the first field is its name (a link to change
/// it), every field has a small label over its value.
pub fn cards(ui: &Ui, collection: &Collection, shown: &[&Row]) -> Markup {
    html! {
        ul.cards {
            @for row in shown {
                @let id = row.id.get().to_string();
                li.card {
                    @for (at, field) in collection.fields.iter().enumerate() {
                        @let said = cell(ui, collection, row, &field.key);
                        @if at == 0 {
                            h3 { a href=(format!("{}?c={}&row={id}", COLLECTION_ROW, collection.slug)) { @if said.is_empty() { (ui.t(Text::CollectionRowEditLink)) } @else { (said) } } }
                        } @else if !said.is_empty() {
                            div.card-pair {
                                span.card-label { (field.label) }
                                span.card-value {
                                    @if field.kind == FieldKind::Choice { span.choice-pill { (said) } } @else { (said) }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn date_fields(collection: &Collection) -> Vec<&Field> {
    collection
        .fields
        .iter()
        .filter(|field| field.kind == FieldKind::Date)
        .collect()
}

/// The month grid: arrows, Today, which date field places the rows, and each
/// row's name on its day as a link.
pub fn calendar(
    ui: &Ui,
    collection: &Collection,
    shown: &[&Row],
    query: &RowQuery,
    context: &Context,
) -> Markup {
    let dates = date_fields(collection);
    let Some(by) = views::date_field(collection, context.query.get("by")) else {
        return html! { p { (ui.t(Text::CollectionCalNoDate)) } };
    };
    let today = today(ui);
    let until = views::end_field(collection, by, context.query.get("until"));
    let until_key = until.map_or("", |field| field.key.as_str());
    let month = views::calendar(
        collection,
        shown,
        by,
        until,
        context.query.get("month"),
        today,
    );
    let go = |month: &str| {
        address(
            collection,
            query,
            Mode::Calendar,
            &[("by", &by.key), ("until", until_key), ("month", month)],
        )
    };
    html! {
        div.cal-bar {
            a.button.button-secondary href=(go(&month.before)) { (ui.t(Text::CollectionCalBefore)) }
            a.button.button-secondary href=(address(collection, query, Mode::Calendar, &[("by", &by.key), ("until", until_key)])) { (ui.t(Text::CollectionCalToday)) }
            a.button.button-secondary href=(go(&month.after)) { (ui.t(Text::CollectionCalAfter)) }
            strong.month-title { (month.title) }
            @if dates.len() > 1 {
                form method="get" action=(COLLECTION) {
                    (keep(collection, query, Mode::Calendar))
                    (hidden_field("month", &month.this))
                    label for="cal-by" { (ui.t(Text::CollectionCalBy)) }
                    (' ')
                    select id="cal-by" name="by" {
                        @for field in &dates { option value=(field.key) selected[field.key == by.key] { (field.label) } }
                    }
                    (' ')
                    label for="cal-until" { (ui.t(Text::CollectionCalUntil)) }
                    (' ')
                    select id="cal-until" name="until" {
                        option value="" selected[until.is_none()] { (ui.t(Text::CollectionCalNoEnd)) }
                        @for field in dates.iter().filter(|field| field.key != by.key) { option value=(field.key) selected[field.key == until_key] { (field.label) } }
                    }
                    (' ')
                    (secondary_button(ui, Text::CollectionViewApply, None))
                }
            }
        }
        table.month-grid.cal {
            thead { tr { @for head in &month.weekdays { th scope="col" { (head) } } } }
            tbody {
                @for week in &month.weeks {
                    tr {
                        @for day in week {
                            td class=(views::day_class(day)) {
                                time datetime=(day.date) { (day.number) }
                                @if !day.entries.is_empty() {
                                    ul.month-events {
                                        @for entry in &day.entries {
                                            li { a href=(format!("{}?c={}&row={}", COLLECTION_ROW, collection.slug, entry.id.get())) { (entry.title) } }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        @if month.undated > 0 {
            p.users-count { (ui.t(Text::CollectionCalUndated { count: month.undated })) }
        }
    }
}

/// Today in the viewer's zone.
pub fn today(ui: &Ui) -> jiff::civil::Date {
    jiff::Timestamp::from_second(crate::web::now())
        .unwrap_or(jiff::Timestamp::UNIX_EPOCH)
        .to_zoned_datetime(ui.time_zone.clone())
        .date()
}

/// Bars: the rows counted (or an amount field added up) by a field.
pub fn chart(
    ui: &Ui,
    collection: &Collection,
    shown: &[&Row],
    query: &RowQuery,
    context: &Context,
) -> Markup {
    let Some(group) = views::group_field(collection, context.query.get("group")) else {
        return html! { p { (ui.t(Text::CollectionChartNoField)) } };
    };
    let amounts: Vec<&Field> = collection
        .fields
        .iter()
        .filter(|field| field.kind.is_amount())
        .collect();
    let sum = context
        .query
        .get("sum")
        .and_then(|key| amounts.iter().copied().find(|field| field.key == key));
    let yes = ui.t(Text::CollectionYes).into_owned();
    let no = ui.t(Text::CollectionNo).into_owned();
    let bars = views::chart(
        collection,
        shown,
        group,
        sum,
        &ui.t(Text::CollectionChartNone),
        (&yes, &no),
        &ui.t(Text::CollectionChartOther),
    );
    html! {
        form.cal-bar method="get" action=(COLLECTION) {
            (keep(collection, query, Mode::Chart))
            label for="chart-group" { (ui.t(Text::CollectionChartGroup)) }
            (' ')
            select id="chart-group" name="group" {
                @for field in collection.fields.iter().filter(|field| views::can_group(field.kind)) {
                    option value=(field.key) selected[field.key == group.key] { (field.label) }
                }
            }
            @if !amounts.is_empty() {
                (' ')
                label for="chart-sum" { (ui.t(Text::CollectionChartShow)) }
                (' ')
                select id="chart-sum" name="sum" {
                    option value="" { (ui.t(Text::CollectionChartCount)) }
                    @for field in &amounts {
                        option value=(field.key) selected[sum.is_some_and(|picked| picked.key == field.key)] { (field.label) }
                    }
                }
            }
            (' ')
            (secondary_button(ui, Text::CollectionViewApply, None))
        }
        ul.busiest-bars.chart-bars {
            @for bar in &bars {
                li {
                    span.busiest-name { (bar.label) }
                    span.busiest-bar { span class=(words::bar_width(f64::from(bar.percent))) {} }
                    span.busiest-value { (bar.words) }
                }
            }
        }
    }
}

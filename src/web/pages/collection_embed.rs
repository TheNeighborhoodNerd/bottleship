//! A table drawn on a page (#523 tasks 3 and 4): a list, cards, a month
//! calendar or a chart, for a simple page's `{{block events calendar}}` and
//! an own HTML page's `<bottleship-block>` tag. For anyone: no row is
//! linked to an admin page, every value is escaped, and nothing needs a
//! script. Colours come from the look; the charts are SVG with the same
//! numbers in a table for screen readers.

use maud::{Markup, html};

use crate::collections::embed::{Problem, Shape, Spec, View};
use crate::collections::views::{self, Bar};
use crate::collections::{Block, Collection, Field, FieldKind, Row};
use crate::web::pages::collection_blocks;
use crate::web::text::Text;
use crate::web::ui::Ui;

/// The look of every view; a page that isn't Bottleship's own gets it inline.
pub const CSS: &str = include_str!("../../../static/embed.css");

/// What a table's note says to admins when it can't be drawn as asked.
pub fn problem_note(ui: &Ui, problem: &Problem) -> Markup {
    let _ = problem;
    html! { p.bs-embed-note { (ui.t(Text::CollectionEmbedProblem)) } }
}

/// The note an admin sees where a table that isn't open to everyone was asked for.
pub fn closed_note(ui: &Ui) -> Markup {
    html! { div.bs-embed { p.bs-embed-note { (ui.t(Text::CollectionEmbedClosed)) } } }
}

/// The name of the web address part that carries a table's calendar month.
pub fn month_key(collection: &Collection) -> String {
    ["m-", &collection.slug].concat()
}

/// A table as asked for in `spec`. `month` is the `YYYY-MM` a visitor
/// moved the calendar to. `admin`: whether to say why nothing is drawn.
pub fn draw(
    ui: &Ui,
    collection: &Collection,
    rows: &[Row],
    spec: &Spec,
    month: Option<&str>,
    admin: bool,
) -> Markup {
    if let Some(problem) = spec.problem(collection) {
        return html! {
            div.bs-embed { @if admin { (problem_note(ui, &problem)) } }
        };
    }
    html! {
        div.bs-embed role="group" aria-label=(collection.name) {
            @if rows.is_empty() {
                p { (ui.t(Text::CollectionNothingYet)) }
            } @else {
                @match spec.view {
                    View::List => (collection_blocks::draw(ui, collection, rows, &Block::plain(), None)),
                    View::Cards => (cards(ui, collection, crate::collections::most_rows(rows))),
                    // Every row: it shows one month, and a later one would miss rows.
                    View::Calendar => (calendar(ui, collection, rows, spec, month)),
                    View::Chart => (chart(ui, collection, rows, spec)),
                }
            }
        }
    }
}

fn said(ui: &Ui, collection: &Collection, row: &Row, field: &Field) -> String {
    match (field.kind, row.values.get(&field.key)) {
        (FieldKind::YesNo, Some(serde_json::Value::Bool(yes))) => ui
            .t(if *yes {
                Text::CollectionYes
            } else {
                Text::CollectionNo
            })
            .into_owned(),
        (kind, Some(value)) => crate::collections::value_words(kind, value, &collection.currency),
        (_, None) => String::new(),
    }
}

/// One card for each row: its first field is its name, up to three more fields
/// have a small label over the value.
fn cards(ui: &Ui, collection: &Collection, rows: &[Row]) -> Markup {
    html! {
        ul.bs-embed-cards {
            @for row in rows {
                li.bs-embed-card {
                    @for (at, field) in collection.fields.iter().take(4).enumerate() {
                        @let value = said(ui, collection, row, field);
                        @if at == 0 {
                            h3 { (value) }
                        } @else if !value.is_empty() {
                            span {
                                span.bs-embed-label { (field.label) }
                                (value)
                            }
                        }
                    }
                }
            }
        }
    }
}

fn calendar(
    ui: &Ui,
    collection: &Collection,
    rows: &[Row],
    spec: &Spec,
    month: Option<&str>,
) -> Markup {
    let Some(by) = views::date_field(collection, spec.from.as_deref()) else {
        return html! {};
    };
    let shown: Vec<&Row> = rows.iter().collect();
    let today = super::collection_views::today(ui);
    let until = views::end_field(collection, by, spec.until.as_deref());
    let grid = views::calendar(collection, &shown, by, until, month, today);
    let key = month_key(collection);
    let go = |month: &str| ["?", &key, "=", month].concat();
    html! {
        div.bs-embed-bar {
            a href=(go(&grid.before)) { (ui.t(Text::CollectionCalBefore)) }
            a href=(["?", &key, "=", &views::year_month(today)].concat()) { (ui.t(Text::CollectionCalToday)) }
            a href=(go(&grid.after)) { (ui.t(Text::CollectionCalAfter)) }
            strong { (grid.title) }
        }
        table.bs-embed-grid {
            thead { tr { @for head in &grid.weekdays { th scope="col" { (head) } } } }
            tbody {
                @for week in &grid.weeks {
                    tr {
                        @for day in week {
                            td class=(views::embed_day_class(day)) {
                                time datetime=(day.date) { (day.number) }
                                @if day.today { span.bs-embed-sr { (' ') (ui.t(Text::CollectionEmbedToday)) } }
                                @if !day.entries.is_empty() {
                                    ul { @for entry in &day.entries { li { (entry.title) } } }
                                }
                            }
                        }
                    }
                }
            }
        }
        // On a phone, and for screen readers: the days that have something.
        ol.bs-embed-bydays aria-label=(ui.t(Text::CollectionEmbedByDay)) {
            @for week in &grid.weeks {
                @for day in week.iter().filter(|day| day.in_month && !day.entries.is_empty()) {
                    li {
                        time datetime=(day.date) { strong { (day.date) } }
                        ul { @for entry in &day.entries { li { (entry.title) } } }
                    }
                }
            }
        }
        @if grid.undated > 0 {
            p { (ui.t(Text::CollectionCalUndated { count: grid.undated })) }
        }
    }
}

fn chart(ui: &Ui, collection: &Collection, rows: &[Row], spec: &Spec) -> Markup {
    let shown: Vec<&Row> = rows.iter().collect();
    let group = views::group_field(collection, spec.label.as_deref()).or_else(|| {
        collection
            .fields
            .iter()
            .find(|field| views::can_group(field.kind))
    });
    let Some(group) = group else {
        return html! {};
    };
    let sum = spec
        .value
        .as_deref()
        .and_then(|key| collection.field(key))
        .filter(|field| field.kind.is_amount());
    let yes = ui.t(Text::CollectionYes).into_owned();
    let no = ui.t(Text::CollectionNo).into_owned();
    let bars = views::chart(
        collection,
        &shown,
        group,
        sum,
        &ui.t(Text::CollectionChartNone),
        (&yes, &no),
        &ui.t(Text::CollectionChartOther),
    );
    let words_of = |total: i64| match sum {
        Some(field) if field.kind == FieldKind::Money => {
            crate::collections::money_words(&collection.currency, total)
        }
        Some(_) if total % 100 == 0 => (total / 100).to_string(),
        Some(_) => format!("{}.{:02}", total / 100, total.abs() % 100),
        None => total.to_string(),
    };
    let all: i64 = bars.iter().map(|bar| bar.total).sum();
    html! {
        @if spec.shape == Shape::Total {
            p.bs-embed-total { (words_of(all)) }
            p { (ui.t(Text::CollectionEmbedTotal)) }
        } @else {
            (chart_svg(&bars, spec.shape, &collection.name))
            // The same numbers, for screen readers. In a box: a table takes the
            // room its words need whatever its size says, and made the page
            // scroll sideways.
            div.bs-embed-sr {
                table {
                    tbody { @for bar in &bars { tr { th scope="row" { (bar.label) } td { (bar.words) } } } }
                }
            }
        }
    }
}

fn clipped(text: &str) -> String {
    let short: String = text.chars().take(22).collect();
    if short.chars().count() < text.chars().count() {
        [short.as_str(), "…"].concat()
    } else {
        short
    }
}

/// Bars (sideways, so long names fit) or a line, drawn as SVG. Values below
/// zero go to the left of the zero line (or below it, in a line).
fn chart_svg(bars: &[Bar], shape: Shape, title: &str) -> Markup {
    let high = bars.iter().map(|bar| bar.total).max().unwrap_or(0).max(0);
    let low = bars
        .iter()
        .map(|bar| bar.total)
        .min()
        .unwrap_or(0)
        .min(0)
        .abs();
    let range = ((high + low).max(1)) as f64;
    if shape == Shape::Line {
        let (width, height, left, top) = (600.0_f64, 190.0_f64, 10.0_f64, 10.0_f64);
        let (plot_w, plot_h) = (width - 2.0 * left, height - 2.0 * top);
        let zero_y = top + plot_h * (high as f64) / range;
        let step = if bars.len() > 1 {
            plot_w / (bars.len() - 1) as f64
        } else {
            0.0
        };
        let point = |at: usize, total: i64| {
            (
                left + step * at as f64,
                zero_y - plot_h * (total as f64) / range,
            )
        };
        let points: Vec<String> = bars
            .iter()
            .enumerate()
            .map(|(at, bar)| {
                let (x, y) = point(at, bar.total);
                format!("{x:.1},{y:.1}")
            })
            .collect();
        return html! {
            svg.bs-embed-chart viewBox=(crate::collections::embed::view_box(width, height)) role="img" aria-label=(title) {
                line.bs-embed-axis x1=(left) x2=(width - left) y1=(format!("{zero_y:.1}")) y2=(format!("{zero_y:.1}")) {}
                polyline.bs-embed-line points=(points.join("\u{20}")) {}
                @for (at, bar) in bars.iter().enumerate() {
                    @let (x, y) = point(at, bar.total);
                    circle.bs-embed-dot cx=(format!("{x:.1}")) cy=(format!("{y:.1}")) r="4" {}
                }
            }
            // The end labels are page text: inside the drawing they would
            // shrink with it.
            div.bs-embed-ends aria-hidden="true" {
                @if let Some(first) = bars.first() { span { (clipped(&first.label)) } }
                @if bars.len() > 1 {
                    @if let Some(last) = bars.last() { span { (clipped(&last.label)) } }
                }
            }
        };
    }
    let row = 26_i64;
    let height = row * i64::try_from(bars.len()).unwrap_or(1) + 8;
    // Places across are shares of the width, not units of a drawing that is
    // scaled to fit, so the words stay their size on a narrow screen.
    let long = bars
        .iter()
        .any(|bar| clipped(&bar.label).chars().count() > 14);
    let plot_left = if long { 40.0_f64 } else { 32.0_f64 };
    // Long amounts need more of the right side.
    let wide = bars.iter().any(|bar| bar.words.chars().count() > 9);
    let plot_right = if wide { 62.0_f64 } else { 80.0_f64 };
    let plot_w = plot_right - plot_left;
    let zero_x = plot_left + plot_w * (low as f64) / range;
    let across = |share: f64| format!("{share:.2}%");
    html! {
        svg.bs-embed-chart height=(height) role="img" aria-label=(title) {
            @for (at, bar) in bars.iter().enumerate() {
                @let y = row * i64::try_from(at).unwrap_or(0) + 4;
                @let span = plot_w * (bar.total.abs() as f64) / range;
                @let x = if bar.total < 0 { zero_x - span } else { zero_x };
                // A box of its own, so a long name is cut before the bar.
                svg x="0" y=(y) width=(across(plot_left - 2.0)) height="18" { text x="0" y="14" { (clipped(&bar.label)) } }
                rect class=(if bar.total < 0 { "bs-embed-loss" } else { "bs-embed-fill" }) x=(across(x)) y=(y) width=(across(span)) height="18" rx="3" {}
                text x=(across(plot_right + 1.5)) y=(y + 14) { (bar.words) }
            }
            line.bs-embed-axis x1=(across(zero_x)) x2=(across(zero_x)) y1="0" y2=(height) {}
        }
    }
}

/// Draws a table for an own HTML page: [`CSS`] once, then the view.
pub fn page_fill(ui: &Ui, drawn: &mut usize, view: Markup) -> String {
    let _ = ui;
    let mut out = String::new();
    if *drawn == 0 {
        out.push_str("<style>");
        out.push_str(CSS);
        out.push_str("</style>");
    }
    *drawn += 1;
    out.push_str(&view.into_string());
    out
}

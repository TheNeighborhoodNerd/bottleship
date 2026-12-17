//! The table face (widget faces, part 1), drawn from fixed lines. Here,
//! not in the page file, because the word rule reads page files' tests too.
#![allow(clippy::expect_used)]

use crate::web::pages::dashboards::{ShownLine, WidgetView, view_markup};
use crate::web::text::Text;
use crate::web::ui::Ui;
use crate::widgets::{Cell, Look};

fn shown(main: &str, cells: &[(&str, &str)], look: Look, total: bool) -> ShownLine {
    ShownLine {
        main: main.to_string(),
        cells: cells
            .iter()
            .map(|(label, text)| Cell {
                label: (*label).to_string(),
                text: (*text).to_string(),
            })
            .collect(),
        total,
        source: String::new(),
        look,
        day: None,
        when: None,
        sub: String::new(),
        picture: None,
        link: None,
        code: None,
    }
}

#[test]
fn the_table_face_is_a_real_table_with_its_total_as_the_footer() {
    // Sample words in lower case without spaces (the word rule reads
    // test code in page files too).
    let lines = [
        shown(
            "ubuntu.iso",
            &[("down", "1mb"), ("left", "2m")],
            Look::Bar { value: 1, max: 4 },
            false,
        ),
        shown(
            "<b>odd</b>",
            &[("down", "0b"), ("left", "")],
            Look::Bar { value: 4, max: 4 },
            false,
        ),
        // Fewer cells than the rows: lined up by header.
        shown("all", &[("down", "1mb")], Look::Plain, true),
    ];
    let html = view_markup(WidgetView::Table(lines.to_vec())).into_string();
    assert!(html.contains("<table class=\"widget-table\">"), "{html}");
    let name = Ui::current().t(Text::WidgetColName);
    let progress = Ui::current().t(Text::WidgetColProgress);
    let head = format!(
        "<th scope=\"col\">{name}</th><th scope=\"col\">{progress}</th><th scope=\"col\">down</th><th scope=\"col\">left</th>"
    );
    assert!(html.contains(&head), "{html}");
    assert!(html.contains("<th scope=\"row\">ubuntu.iso</th>"));
    assert!(html.contains("25%"), "{html}");
    // A name is text, never markup.
    assert!(html.contains("&lt;b&gt;odd&lt;/b&gt;") && !html.contains("<b>odd"));
    let footer = &html[html.find("<tfoot>").expect("a footer")..];
    assert!(footer.contains("<th scope=\"row\">all</th>"));
    assert!(
        footer.contains(
            "<td data-label=\"down\"><span class=\"widget-cell\">1mb</span></td><td data-label=\"left\"><span class=\"widget-cell\">–</span></td>"
        ),
        "{footer}"
    );
}

#[test]
fn a_totals_own_column_is_a_header_and_a_line_without_cells_is_a_note() {
    // Sample words in lower case without spaces, as above.
    let lines = [
        shown("paused", &[], Look::Plain, false),
        shown(
            "show.s01e01",
            &[("left", "1gb")],
            Look::Bar { value: 1, max: 2 },
            false,
        ),
        shown("all", &[("down", "0b"), ("left", "1gb")], Look::Plain, true),
    ];
    let html = view_markup(WidgetView::Table(lines.to_vec())).into_string();
    // Headers: every label, first seen first.
    assert!(
        html.contains("<th scope=\"col\">left</th><th scope=\"col\">down</th>"),
        "{html}"
    );
    // Name, progress, left and down: the note spans all four.
    assert!(
        html.contains("<tr class=\"widget-table-note\"><td colspan=\"4\">paused</td></tr>"),
        "{html}"
    );
}

#[test]
fn the_month_face_is_a_table_of_weeks_with_events_in_their_days() {
    use crate::web::month::month;
    let now: i64 = 1_797_000_000;
    let day = now - now.rem_euclid(86_400);
    let events = [
        (day + 3600, "alpha".to_string()),
        (day + 7200, "beta".to_string()),
        (day + 86_400 * 3, "gamma".to_string()),
    ];
    let grid = month(now, &jiff::tz::TimeZone::UTC, &events, true);
    let html = view_markup(WidgetView::Month(Box::new(grid), Vec::new())).into_string();
    assert!(html.contains("<table class=\"month-grid\">"), "{html}");
    assert!(html.contains("<th scope=\"col\">Mon</th>"));
    assert!(html.contains("month-day month-today month-busy"));
    assert!(html.contains("<li>alpha</li>") && html.contains("<li>gamma</li>"));
    // One preview file for the picture rig, when asked for.
    if let Ok(path) = std::env::var("MONTH_PREVIEW") {
        std::fs::write(path, html).expect("write the preview");
    }
}

//! The Visits page's bar graph: one bar a day, drawn on the server. The
//! numbers are in the table under it, and each bar carries its own title,
//! so nothing depends on seeing the shape or the colour.

use maud::{Markup, html};

/// Bars for `(day, count)` pairs, oldest first. `label` names the graph for
/// screen readers.
pub fn bars(points: &[(String, i64)], label: &str) -> Markup {
    const WIDTH: i64 = 600;
    const HEIGHT: i64 = 200;
    const TOP: i64 = 16;
    /// Room on the left for the numbers.
    const LEFT: i64 = 32;
    const BOTTOM: i64 = 22;
    let most = points
        .iter()
        .map(|(_, count)| *count)
        .max()
        .unwrap_or(0)
        .max(1);
    let count = i64::try_from(points.len()).unwrap_or(1).max(1);
    let slot = (WIDTH - LEFT) * 10 / count;
    let drawn = HEIGHT - TOP - BOTTOM;
    let first = points
        .first()
        .map(|(day, _)| day.as_str())
        .unwrap_or_default();
    let last = points
        .last()
        .map(|(day, _)| day.as_str())
        .unwrap_or_default();
    html! {
        figure.visits-graph {
            svg viewBox=(format!("0 0 {WIDTH} {HEIGHT}")) role="img" aria-label=(label) {
                // Four grid lines, labelled 0, a half and the most (a
                // quarter and three quarters are lines only).
                @for step in 1..=4_i64 {
                    @let y = HEIGHT - BOTTOM - drawn * step / 4;
                    line.graph-grid x1=(LEFT) y1=(y) x2=(WIDTH) y2=(y) {}
                }
                line.graph-axis x1=(LEFT) y1=(HEIGHT - BOTTOM) x2=(WIDTH) y2=(HEIGHT - BOTTOM) {}
                text.graph-text x="0" y=(TOP + 4) font-size="11" { (most) }
                @if most >= 2 {
                    text.graph-text x="0" y=(HEIGHT - BOTTOM - drawn / 2 + 4) font-size="11" { (most / 2) }
                }
                text.graph-text x="0" y=(HEIGHT - BOTTOM) font-size="11" { (0) }
                // The first and last day, and evenly between them.
                @if count >= 8 {
                    @for quarter in 1..4_i64 {
                        @let at = count * quarter / 4;
                        @if let Some((day, _)) = usize::try_from(at).ok().and_then(|at| points.get(at)) {
                            text.graph-text x=(LEFT + at * slot / 10 + slot / 20) y=(HEIGHT - 6) font-size="11" text-anchor="middle" { (day) }
                        }
                    }
                }
                text.graph-text x=(LEFT) y=(HEIGHT - 6) font-size="11" { (first) }
                text.graph-text x=(WIDTH) y=(HEIGHT - 6) font-size="11" text-anchor="end" { (last) }
                @for (index, (day, value)) in points.iter().enumerate() {
                    @let index = i64::try_from(index).unwrap_or(0);
                    @let height = (value * drawn / most).max(i64::from(*value > 0));
                    @let x = LEFT + index * slot / 10;
                    rect.graph-bar x=(x) y=(HEIGHT - BOTTOM - height) width=((slot / 10 - 2).max(1)) height=(height) {
                        title { (day) ": " (value) }
                    }
                }
            }
        }
    }
}

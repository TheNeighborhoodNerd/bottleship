//! Drawing a graph item (#585): the hosts' chart cards, one set for each
//! stretch of time, with the choice between them on the tile.

use maud::{Markup, html};

use crate::dashboards::Tile;
use crate::dashboards::graph::{Graph, GraphReading, SPANS};
use crate::machines::words;
use crate::web::pieces::chart::{self, Chart, Series, Top, Unit};

fn top(unit: Unit) -> Top {
    match unit {
        Unit::Percent => Top::Fixed(100.0),
        Unit::Speed => Top::AtLeast(102_400.0),
        Unit::Celsius => Top::Fitted,
        Unit::Count => Top::AtLeast(4.0),
        _ => Top::AtLeast(1.0),
    }
}

/// The cards of one stretch. Together, readings share a card only when they
/// are in the same unit.
fn cards(graph: &Graph, span: usize, together: bool) -> Vec<Markup> {
    let mut groups: Vec<Vec<&GraphReading>> = Vec::new();
    for reading in &graph.readings {
        match groups
            .iter_mut()
            .find(|group| together && group[0].unit == reading.unit)
        {
            Some(group) => group.push(reading),
            None => groups.push(vec![reading]),
        }
    }
    let from = graph.now - SPANS[span].seconds();
    groups
        .iter()
        .map(|group| {
            let shared = group.len() > 1;
            let labels: Vec<String> = group
                .iter()
                .flat_map(|reading| {
                    reading.lines.iter().map(move |line| {
                        if shared {
                            [reading.source.as_str(), words::SPACE, &line.label].concat()
                        } else {
                            line.label.clone()
                        }
                    })
                })
                .collect();
            let series = group
                .iter()
                .flat_map(|reading| reading.lines.iter())
                .zip(&labels)
                .map(|(line, label)| Series {
                    label,
                    points: line.points[span]
                        .iter()
                        .map(|(at, value)| (*at, *value as f64 / 100.0))
                        .collect(),
                })
                .collect();
            let unit = group[0].unit;
            let title = if group.iter().all(|reading| reading.what == group[0].what) {
                group[0].what.as_str()
            } else {
                words::graph_unit(unit == Unit::Percent, unit == Unit::Speed)
            };
            let subtitle = if shared { "" } else { group[0].source.as_str() };
            chart::card(&Chart {
                title,
                subtitle,
                unit,
                series,
                from,
                to: graph.now,
                top: top(unit),
                low: false,
            })
        })
        .collect()
}

/// What goes inside the tile's refreshed part.
pub fn charts(tile: &Tile, graph: &Graph) -> Markup {
    let together = tile
        .options
        .get("layout")
        .and_then(serde_json::Value::as_str)
        == Some(words::GRAPH_TOGETHER);
    html! {
        @if graph.readings.is_empty() {
            p.widget-note { (words::GRAPH_NOTHING) }
        } @else {
            @for span in 0..SPANS.len() {
                div.graph-span data-span=(span) {
                    (chart::group(&cards(graph, span, together)))
                }
            }
        }
    }
}

/// The choice of stretch: plain radio buttons, so it works without a script
/// and stays as it is while the charts are refreshed.
pub fn spans(tile: &Tile) -> Markup {
    let start = tile
        .options
        .get("range")
        .and_then(serde_json::Value::as_str);
    let chosen = SPANS
        .iter()
        .position(|span| Some(words::range_label(*span)) == start)
        .unwrap_or(0);
    let name = ["graph-", &tile.id.get().to_string()].concat();
    html! {
        fieldset.graph-ranges {
            legend.visually-hidden { (words::RANGE_NAV) }
            @for (at, span) in SPANS.iter().enumerate() {
                label {
                    input type="radio" class={ "graph-r" (at) } name=(name) checked[at == chosen];
                    span { (words::range_label(*span)) }
                }
            }
        }
    }
}

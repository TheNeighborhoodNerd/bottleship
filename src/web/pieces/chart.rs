//! A chart card: a title and a plain subtitle, one or more lines over the
//! same stretch of time (in and out; 1, 5 and 15 minutes; each sensor),
//! the first one filled, horizontal grid lines, the top value and zero at
//! the left, times along the bottom ("-24 h" … "now"), and a legend when
//! there is more than one line. The server draws it as SVG, so it shows
//! without a script; its summary in words is its accessible name. With
//! the shared script (`/static/chart.js`) pointing at a chart shows every
//! line's value at that moment and marks the same moment on every chart
//! of the group.

use maud::{Markup, html};

use super::words;

/// The drawing box (stretched to the card; text is HTML, so it isn't).
pub const WIDTH: f64 = 600.0;
pub const HEIGHT: f64 = 160.0;

/// How a value reads, for the labels, the summary and the hover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    /// 0 to 100.
    Percent,
    /// Bytes a second.
    Speed,
    /// Bytes.
    Bytes,
    /// Degrees Celsius.
    Celsius,
    /// A plain number (load).
    Number,
    /// Milliseconds (response times).
    Millis,
    /// Revolutions a minute (fans).
    Rpm,
    /// Watts (power draw).
    Watts,
    /// A whole number of things (queries, streams).
    Count,
}

impl Unit {
    fn key(self) -> &'static str {
        match self {
            Unit::Percent => "percent",
            Unit::Speed => "speed",
            Unit::Bytes => "bytes",
            Unit::Celsius => "celsius",
            Unit::Number => "number",
            Unit::Millis => "millis",
            Unit::Rpm => "rpm",
            Unit::Watts => "watts",
            Unit::Count => "count",
        }
    }

    /// The unit for these values: numbers that are all whole are said
    /// without the "." and its zeros.
    pub fn for_values(self, mut values: impl Iterator<Item = f64>) -> Self {
        if self == Self::Number && values.all(|value| value.fract() == 0.0) {
            Self::Count
        } else {
            self
        }
    }

    /// A value in words.
    pub fn say(self, value: f64) -> String {
        match self {
            Unit::Percent => format!("{value:.0} %"),
            Unit::Celsius => format!("{value:.0} °C"),
            Unit::Number => plain(value),
            Unit::Millis => format!("{value:.0} ms"),
            Unit::Rpm => format!("{value:.0} rpm"),
            Unit::Watts => format!("{value:.0} W"),
            Unit::Count => format!("{value:.0}"),
            Unit::Speed => [words::bytes(value), "/s".to_string()].concat(),
            Unit::Bytes => words::bytes(value),
        }
    }
}

/// A number with two decimals; a small one (a rate) with as many as show
/// two of its digits, up to six. The hover script says it the same way.
fn plain(value: f64) -> String {
    let size = value.abs();
    if size >= 0.1 || size < 0.000_001 {
        return format!("{value:.2}");
    }
    let mut decimals = 2;
    let mut least = 0.1;
    while size < least && decimals < 6 {
        decimals += 1;
        least /= 10.0;
    }
    let said = format!("{value:.decimals$}");
    // "0.050" is "0.05", but never shorter than two decimals.
    let shorter = said.trim_end_matches('0');
    let whole = said.find('.').unwrap_or(0) + 3;
    said[..shorter.len().max(whole)].to_string()
}

/// One line.
#[derive(Debug, Clone)]
pub struct Series<'a> {
    pub label: &'a str,
    /// (unix seconds, value), oldest first.
    pub points: Vec<(i64, f64)>,
}

/// One chart card.
#[derive(Debug, Clone)]
pub struct Chart<'a> {
    pub title: &'a str,
    /// What the lines are, in plain words ("used, cache and swap").
    pub subtitle: &'a str,
    pub unit: Unit,
    pub series: Vec<Series<'a>>,
    /// The stretch shown; the lines are placed on it, gaps stay gaps.
    pub from: i64,
    pub to: i64,
    /// The top of the box: a fixed top (100 for shares), or the highest
    /// value seen but never less than this.
    pub top: Top,
    /// The lines show each stretch's lowest value (a battery's worst case),
    /// so the summary says "lowest", not "highest".
    pub low: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Top {
    Fixed(f64),
    AtLeast(f64),
    /// Both ends follow the data, with a little room: for a value that
    /// stays in a narrow band (a temperature), so its changes show.
    Fitted,
}

impl Chart<'_> {
    /// The bottom and top of the box.
    fn range(&self) -> (f64, f64) {
        let values = || {
            self.series
                .iter()
                .flat_map(|s| s.points.iter().map(|(_, v)| *v))
        };
        let highest = values().fold(0.0_f64, f64::max);
        // Zero, unless something goes below it.
        let bottom = values().fold(0.0_f64, f64::min);
        match self.top {
            Top::Fixed(top) => (0.0, top.max(f64::MIN_POSITIVE)),
            Top::AtLeast(least) => (bottom, highest.max(least).max(f64::MIN_POSITIVE)),
            Top::Fitted => {
                let lowest = values().fold(f64::MAX, f64::min);
                if lowest > highest {
                    return (0.0, 1.0);
                }
                // Whole degrees: a tenth of the spread, at least 2 either side.
                let pad = ((highest - lowest) / 10.0).max(2.0);
                let low = (lowest - pad).floor();
                (
                    if lowest < 0.0 { low } else { low.max(0.0) },
                    (highest + pad).ceil(),
                )
            }
        }
    }

    fn x(&self, at: i64) -> f64 {
        let span = (self.to - self.from).max(1);
        #[allow(clippy::cast_precision_loss)]
        let share = (at - self.from) as f64 / span as f64;
        (share.clamp(0.0, 1.0) * WIDTH * 10.0).round() / 10.0
    }

    fn y(&self, value: f64, (bottom, top): (f64, f64)) -> f64 {
        let share = ((value - bottom) / (top - bottom).max(f64::MIN_POSITIVE)).clamp(0.0, 1.0);
        ((HEIGHT - share * HEIGHT) * 10.0).round() / 10.0
    }

    /// The summary in words: each line's average and highest.
    pub fn summary(&self) -> String {
        let parts: Vec<String> = self
            .series
            .iter()
            .filter(|s| !s.points.is_empty())
            .map(|s| {
                let values: Vec<f64> = s.points.iter().map(|(_, v)| *v).collect();
                #[allow(clippy::cast_precision_loss)]
                let average = values.iter().sum::<f64>() / values.len() as f64;
                let extreme = if self.low {
                    values.iter().copied().fold(f64::MAX, f64::min)
                } else {
                    values.iter().copied().fold(f64::MIN, f64::max)
                };
                words::chart_line(
                    s.label,
                    &self.unit.say(average),
                    self.low,
                    &self.unit.say(extreme),
                )
            })
            .collect();
        words::chart_summary(self.title, &parts)
    }

    /// The points of one line; a gap longer than three usual steps breaks
    /// it. The usual step is the median: thinned readings can sit a few
    /// seconds apart at a slice's edge, and the shortest step would then
    /// break the line everywhere.
    fn paths(&self, points: &[(i64, f64)], range: (f64, f64)) -> Vec<Vec<(f64, f64)>> {
        let mut steps: Vec<i64> = points
            .windows(2)
            .map(|pair| pair[1].0 - pair[0].0)
            .collect();
        steps.sort_unstable();
        let step = steps.get(steps.len() / 2).copied().unwrap_or(0).max(1);
        let mut runs: Vec<Vec<(f64, f64)>> = Vec::new();
        let mut last: Option<i64> = None;
        for (at, value) in points {
            if last.is_none_or(|before| at - before > step * 3) {
                runs.push(Vec::new());
            }
            if let Some(run) = runs.last_mut() {
                run.push((self.x(*at), self.y(*value, range)));
            }
            last = Some(*at);
        }
        runs
    }
}

fn line_of(run: &[(f64, f64)]) -> String {
    run.iter()
        .map(|(x, y)| format!("{x},{y}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Filled down (or up) to `base`, where zero is.
fn area_of(run: &[(f64, f64)], base: f64) -> String {
    let (Some(first), Some(last)) = (run.first(), run.last()) else {
        return String::new();
    };
    format!(
        "M{},{base} L{} L{},{base} Z",
        first.0,
        line_of(run).replace(' ', " L"),
        last.0
    )
}

/// Rounded as finely as [`plain`] may say it.
fn to_send(value: f64) -> f64 {
    let fine = if value.abs() < 0.1 {
        1_000_000.0
    } else {
        100.0
    };
    (value * fine).round() / fine
}

/// The values for the hover script: `[[label, [[t, v], …]], …]`.
fn hover_data(chart: &Chart<'_>) -> String {
    let series: Vec<serde_json::Value> = chart
        .series
        .iter()
        .map(|s| {
            serde_json::json!([
                s.label,
                s.points
                    .iter()
                    .map(|(at, v)| serde_json::json!([at, to_send(*v)]))
                    .collect::<Vec<_>>()
            ])
        })
        .collect();
    serde_json::Value::Array(series).to_string()
}

/// A line's colour. After the six, the same ones again but dashed, so that
/// no two of twelve look the same.
fn line_class(at: usize) -> String {
    let dash = if at / 6 % 2 == 1 { " chart-dash" } else { "" };
    format!("chart-s{}{dash}", at % 6 + 1)
}

/// The little mark in a line's colour beside its name.
pub fn key(at: usize) -> Markup {
    html! { span class={ "chart-key " (line_class(at)) } aria-hidden="true" {} }
}

/// [`key`] outside a card, such as in a table: a theme sets the lines'
/// colours on the card, so this stands in one that has no box of its own.
pub fn key_apart(at: usize) -> Markup {
    html! { span.chart-card.chart-apart { (key(at)) } }
}

/// The card.
pub fn card(chart: &Chart<'_>) -> Markup {
    frame(chart, chart.range(), chart.series.len() > 1, |range| {
        html! {
            @for (at, series) in chart.series.iter().enumerate() {
                                @let class = line_class(at);
                                @for run in chart.paths(&series.points, range) {
                                    @if at == 0 && run.len() > 1 {
                                        path class={ "chart-area " (class) } d=(area_of(&run, chart.y(0.0, range))) {}
                                    }
                                    @if run.len() > 1 {
                                        polyline class={ "chart-line " (class) } points=(line_of(&run)) {}
                                    }
                                }
                            }
        }
    })
}

/// A card's title, axes, legend and summary around the drawn `lines`.
fn frame(
    chart: &Chart<'_>,
    range: (f64, f64),
    keyed: bool,
    lines: impl Fn((f64, f64)) -> Markup,
) -> Markup {
    let has_points = chart.series.iter().any(|s| s.points.len() > 1);
    let span = chart.to - chart.from;
    html! {
        figure.chart-card data-from=(chart.from) data-to=(chart.to) data-unit=(chart.unit.key()) data-series=(hover_data(chart)) {
            figcaption.chart-head {
                span.chart-title { (chart.title) }
                @if !chart.subtitle.is_empty() { span.chart-sub { (chart.subtitle) } }
            }
            @if has_points {
                div.chart-plot {
                    span.chart-y.chart-y-top aria-hidden="true" { (chart.unit.say(range.1)) }
                    span.chart-y.chart-y-zero aria-hidden="true" { (if range.0 != 0.0 { chart.unit.say(range.0) } else { "0".to_string() }) }
                    svg.chart-svg viewBox={ "0 0 " (WIDTH) " " (HEIGHT) } preserveAspectRatio="none" role="img" aria-label=(chart.summary()) {
                        @for step in 1..4 {
                            @let y = HEIGHT * f64::from(step) / 4.0;
                            line.chart-grid x1="0" x2=(WIDTH) y1=(y) y2=(y) {}
                        }
                        (lines(range))
                    }
                    div.chart-x aria-hidden="true" {
                        @for tick in ticks(span) {
                            span { (tick) }
                        }
                    }
                }
                @if keyed {
                    ul.chart-legend {
                        @for (at, series) in chart.series.iter().enumerate() {
                            li { (key(at)) (series.label) }
                        }
                    }
                }
            } @else {
                p.chart-empty { (words::CHART_WAITING) }
            }
        }
    }
}

/// A card whose lines sit on one another, each a filled band, so the top
/// edge is all of them together. Every series has a value at the same
/// moments. Pointing at it still says each one's own value.
pub fn stacked(chart: &Chart<'_>) -> Markup {
    let mut sum: Vec<f64> = Vec::new();
    let summed: Vec<Series<'_>> = chart
        .series
        .iter()
        .map(|series| {
            sum.resize(series.points.len(), 0.0);
            Series {
                label: series.label,
                points: series
                    .points
                    .iter()
                    .zip(sum.iter_mut())
                    .map(|((at, value), total)| {
                        *total += value;
                        (*at, *total)
                    })
                    .collect(),
            }
        })
        .collect();
    let drawn = Chart {
        series: summed,
        ..chart.clone()
    };
    // Named even alone: the title doesn't say whose band it is.
    frame(chart, drawn.range(), true, |range| {
        // The tallest band first, so each one below covers it up to its own edge.
        html! {
            @for (at, series) in drawn.series.iter().enumerate().rev() {
                @let class = format!("chart-s{}", at % 6 + 1);
                @for run in drawn.paths(&series.points, range) {
                    @if run.len() > 1 {
                        path class={ "chart-band " (class) } d=(area_of(&run, drawn.y(0.0, range))) {}
                        polyline class={ "chart-line " (class) } points=(line_of(&run)) {}
                    }
                }
            }
        }
    })
}

/// Steps a time axis may use, shortest first.
const STEPS: [i64; 18] = [
    10, 15, 30, 60, 120, 300, 600, 900, 1_800, 3_600, 7_200, 10_800, 14_400, 21_600, 43_200,
    86_400, 172_800, 604_800,
];

/// The time ticks, evenly spread: whole steps ("-6 h, -5 h … now") when a
/// step divides the span into at most seven, else quarters; a tick that
/// would repeat the one before it is left blank.
fn ticks(span: i64) -> Vec<String> {
    let parts = STEPS
        .iter()
        .find(|step| span > 0 && span % **step == 0 && span / **step <= 7)
        .map_or(4, |step| span / step);
    let mut shown: Vec<String> = Vec::new();
    let mut last = String::new();
    for part in 0..=parts {
        let before = span - span * part / parts;
        // One unit to an axis: past a day, days only ("-1 d", not "-24 h").
        let tick = if span > 86_400 && before > 0 {
            words::tick_days(before)
        } else {
            words::tick(before)
        };
        shown.push(if tick == last {
            String::new()
        } else {
            tick.clone()
        });
        last = tick;
    }
    shown
}

/// A group of charts over the same stretch, two to a row on a wide
/// screen: the hover marks the same moment on all of them.
pub fn group(cards: &[Markup]) -> Markup {
    html! {
        div.chart-group {
            @for card in cards { (card) }
        }
        script src=(SCRIPT_PATH) defer {}
    }
}

pub const SCRIPT_PATH: &str = "/static/chart.js";

/// A little line over `values` (oldest first), scaled to their own lowest
/// and highest; a flat run is drawn across the middle. Nothing but an empty
/// mark for fewer than two values.
pub fn spark(values: &[f64]) -> Markup {
    if values.len() < 2 {
        return html! { span.spark.spark-empty aria-hidden="true" {} };
    }
    const WIDTH: f64 = 120.0;
    const HEIGHT: f64 = 24.0;
    // At most 60 points: a stride over a long history.
    let step = values.len().div_ceil(60);
    let shown: Vec<f64> = values.iter().copied().step_by(step).collect();
    let low = shown.iter().copied().fold(f64::MAX, f64::min);
    let high = shown.iter().copied().fold(f64::MIN, f64::max);
    #[allow(clippy::cast_precision_loss)]
    let last = (shown.len() - 1) as f64;
    let points: Vec<String> = shown
        .iter()
        .enumerate()
        .map(|(at, value)| {
            #[allow(clippy::cast_precision_loss)]
            let x = at as f64 / last * WIDTH;
            let y = if high > low {
                HEIGHT - 2.0 - (value - low) / (high - low) * (HEIGHT - 4.0)
            } else {
                HEIGHT / 2.0
            };
            format!("{x:.1},{y:.1}")
        })
        .collect();
    html! {
        svg.spark viewBox={ "0 0 " (WIDTH) " " (HEIGHT) } preserveAspectRatio="none" aria-hidden="true" {
            polyline points=(points.join(" ")) {}
        }
    }
}

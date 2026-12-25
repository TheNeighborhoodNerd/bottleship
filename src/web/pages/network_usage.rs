//! Network, Analytics (0.0.6; the owner approved the mockup, 2026-12-22):
//! traffic over time by device, the biggest devices and apps, and the
//! busiest hours. Everything comes from [`crate::network::usage`].

use std::collections::{HashMap, HashSet};

use maud::{Markup, html};

use crate::integrations::devices::Kind;
use crate::network::usage::{self, App, Bar, Read, Span, Used, Window};
use crate::network::{Listed, history, words};
use crate::web::Context;
use crate::web::pages::admin::table_box;
use crate::web::pages::common::{ADMIN_NETWORK, ADMIN_NETWORK_MAP, CONTAINERS_ONE};
use crate::web::pages::network_map::{device_link, shown_name};
use crate::web::pieces::words::bytes;
use crate::web::text::Text;
use crate::web::ui::Ui;

/// Devices with a colour of their own in the graph; the rest are one part.
const COLOURED: usize = 4;
/// Devices listed by name.
const LISTED: usize = 10;
/// The graph's drawing, in units: a pixel high each, as wide as the card.
const WIDTH: f64 = 1000.0;
const HEIGHT: f64 = 208.0;
/// The gap between two parts of a bar.
const GAP: f64 = 2.0;

fn is_gear(device: &Listed) -> bool {
    matches!(
        device.kind,
        Some(Kind::Router | Kind::Switch | Kind::AccessPoint)
    )
}

#[allow(clippy::cast_precision_loss)]
fn real(number: i64) -> f64 {
    number as f64
}

fn size(number: i64) -> String {
    bytes(real(number))
}

/// `30 GB` rather than `30.0 GB`: the scale is round numbers.
fn round_size(number: i64) -> String {
    size(number).replace(".0\u{20}", "\u{20}")
}

fn link(span: Span, device: Option<&str>) -> String {
    let base = [ADMIN_NETWORK_MAP, "?tab=analytics&time=", span.word()].concat();
    match device {
        Some(mac) => [&base, "&device=", mac].concat(),
        None => base,
    }
}

/// The tab's body.
pub async fn body(
    context: &Context,
    ui: &Ui,
    devices: &[Listed],
    at: i64,
) -> Result<Markup, crate::db::DbError> {
    let span = Span::parse(context.query.get("time").unwrap_or_default());
    let window = Window::new(span, at, &ui.time_zone);
    let gear: HashSet<String> = devices
        .iter()
        .filter(|device| is_gear(device))
        .map(|device| device.mac.clone())
        .collect();
    let (days, read, apps) = context
        .state
        .db
        .read(move |db| {
            Ok((
                history::days(db)?,
                usage::read(db, window, &gear)?,
                usage::apps(db, window, span)?,
            ))
        })
        .await?;
    let chosen = context
        .query
        .get("device")
        .and_then(crate::integrations::devices::mac)
        .filter(|mac| devices.iter().any(|device| device.mac == *mac));
    Ok(show(
        ui,
        &Shown {
            span,
            window,
            days,
            devices,
            read: &read,
            apps: &apps,
            chosen: chosen.as_deref(),
        },
    ))
}

struct Shown<'a> {
    span: Span,
    window: Window,
    /// How many days the history is kept.
    days: i64,
    devices: &'a [Listed],
    read: &'a Read,
    apps: &'a [App],
    chosen: Option<&'a str>,
}

fn show(ui: &Ui, shown: &Shown<'_>) -> Markup {
    let names: HashMap<&str, &Listed> = shown
        .devices
        .iter()
        .map(|device| (device.mac.as_str(), device))
        .collect();
    let used: Vec<&Used> = shown
        .read
        .devices
        .iter()
        .filter(|used| shown.chosen.is_none_or(|mac| used.mac == mac))
        .collect();
    html! {
        (tools(shown, &names))
        @if shown.days == 0 {
            div.empty-state {
                p { strong { (words::OFF) } }
                p { (words::OFF_HOW) a href=(ADMIN_NETWORK) { (words::SETTINGS) } "." }
            }
        } @else {
            @if shown.days < shown.span.days() {
                p.hint { (words::kept(shown.days)) }
            }
            @if used.is_empty() {
                div.empty-state {
                    p { strong { (words::NONE_YET) } }
                    p { (words::NONE_YET_HOW) }
                }
            }
        }
        @if !used.is_empty() || (shown.chosen.is_none() && !shown.apps.is_empty()) {
            (numbers(ui, shown, &names, &used))
            p.hint { (words::NOTE) }
        }
    }
}

/// The time and the device to look at.
fn tools(shown: &Shown<'_>, names: &HashMap<&str, &Listed>) -> Markup {
    let mut choices: Vec<(&str, &str)> = shown
        .read
        .devices
        .iter()
        .map(|used| used.mac.as_str())
        .chain(shown.chosen)
        .filter_map(|mac| Some((mac, shown_name(names.get(mac)?))))
        .collect();
    choices.sort_by_key(|(mac, name)| (name.to_lowercase(), *mac));
    choices.dedup();
    html! {
        div.visit-bar {
            nav.tabs aria-label=(words::RANGES) {
                ul {
                    @for span in Span::ALL {
                        li { a href=(link(span, shown.chosen)) aria-current=[(span == shown.span).then_some("page")] { (words::range(span)) } }
                    }
                }
            }
            form.row-tools method="get" action=(ADMIN_NETWORK_MAP) {
                input type="hidden" name="tab" value="analytics";
                input type="hidden" name="time" value=(shown.span.word());
                label for="usage-device" { (words::DEVICE) }
                select.text-input #usage-device name="device" {
                    option value="" selected[shown.chosen.is_none()] { (words::ALL_DEVICES) }
                    @for (mac, name) in &choices {
                        option value=(mac) selected[shown.chosen == Some(*mac)] { (name) }
                    }
                }
                button.button.button-secondary type="submit" { (words::SHOW) }
            }
        }
    }
}

fn number_box(label: &str, number: &str, note: Option<&str>) -> Markup {
    html! {
        div.visit-box {
            dt { (label) }
            dd {
                span.visit-number { (number) }
                @if let Some(note) = note { span.visit-change { (note) } }
            }
        }
    }
}

fn numbers(ui: &Ui, shown: &Shown<'_>, names: &HashMap<&str, &Listed>, used: &[&Used]) -> Markup {
    let zone = &ui.time_zone;
    let (window, span) = (shown.window, shown.span);
    let name = |mac: &str| {
        names
            .get(mac)
            .map_or(mac, |device| shown_name(device))
            .to_string()
    };
    let sum = |of: fn(&Used) -> i64| {
        used.iter()
            .fold(0_i64, |sum, one| sum.saturating_add(of(one)))
    };
    let (down, up) = (sum(|one| one.down), sum(|one| one.up));
    let whole = down.saturating_add(up);
    let before = shown.read.before.as_ref().map(|before| match shown.chosen {
        Some(mac) => before.get(mac).copied().unwrap_or_default(),
        None => before.values().fold((0_i64, 0_i64), |sum, one| {
            (sum.0.saturating_add(one.0), sum.1.saturating_add(one.1))
        }),
    });
    let total = usage::together(used.iter().copied(), window);
    // The biggest have a colour each, the rest are one part.
    let split = used.len().min(COLOURED);
    let (top, rest) = used.split_at(split);
    let mut series: Vec<Vec<i64>> = top.iter().map(|one| one.slots.clone()).collect();
    let mut labels: Vec<String> = top.iter().map(|one| name(&one.mac)).collect();
    if !rest.is_empty() {
        series.push(usage::together(rest.iter().copied(), window));
        labels.push(words::REST.to_string());
    }
    let bars = usage::bars(window, span, zone, &series);
    let busiest = usage::busiest(window, zone, &total);
    html! {
        dl.visit-boxes.usage-boxes {
            (number_box(words::DOWNLOADED, &size(down), before.and_then(|one| words::change(down, one.0, span)).as_deref()))
            (number_box(words::UPLOADED, &size(up), before.and_then(|one| words::change(up, one.1, span)).as_deref()))
            @if let Some((from, most)) = busiest {
                @let (day, hour, minute) = usage::clock(from, zone);
                (number_box(words::BUSIEST_HOUR, &words::day_time(day, hour, minute),
                    Some(&words::in_that_hour(&size(most), &crate::web::clock::day(from, zone)))))
            }
            @if shown.chosen.is_none() {
                @if let Some(one) = used.first() {
                    (number_box(words::BIGGEST_DEVICE, &name(&one.mac), Some(&words::share(one.total(), whole))))
                }
                @if let Some(app) = shown.apps.first() {
                    (number_box(words::BIGGEST_APP, &app.name, Some(&bytes(app.down + app.up))))
                }
            }
        }
        @if !used.is_empty() {
            section.chart-card.usage-card aria-labelledby="usage-time" {
                h2.chart-title #usage-time { (words::OVER_TIME) }
                (graph(ui, shown, &bars, &labels, &size(whole)))
            }
        }
        div.usage-two.usage-one[shown.chosen.is_some()] {
            @if shown.chosen.is_none() && !used.is_empty() {
                section.chart-card.usage-card aria-labelledby="usage-devices" {
                    h2.chart-title #usage-devices { (words::DEVICES) }
                    (devices_table(ui, names, used))
                }
            }
            div.usage-side {
                // One day has each hour once: the graph above already shows it.
                @if !used.is_empty() && span != Span::Day {
                    section.chart-card.usage-card aria-labelledby="usage-hours" {
                        h2.chart-title #usage-hours { (words::HOURS) }
                        (hours(&usage::by_hour(window, zone, &total, &shown.read.seen)))
                    }
                }
                @if shown.chosen.is_none() {
                    section.chart-card.usage-card aria-labelledby="usage-apps" {
                        h2.chart-title #usage-apps { (words::APPS) }
                        @if shown.apps.is_empty() {
                            p { (words::NO_APPS) }
                        } @else {
                            (apps_table(shown.apps))
                        }
                    }
                }
            }
        }
    }
}

/// The class of a series: the biggest four, then the rest.
fn colour(at: usize) -> &'static str {
    ["usage-s1", "usage-s2", "usage-s3", "usage-s4"]
        .get(at)
        .copied()
        .unwrap_or("usage-rest")
}

/// Bars of each device's bytes on one another. The scale and the times are
/// ordinary text beside the drawing, so they don't stretch with it.
fn graph(ui: &Ui, shown: &Shown<'_>, bars: &[Bar], labels: &[String], whole: &str) -> Markup {
    let zone = &ui.time_zone;
    let most = bars
        .iter()
        .map(|bar| {
            bar.parts
                .iter()
                .fold(0_i64, |sum, one| sum.saturating_add(*one))
        })
        .max()
        .unwrap_or(0);
    let quarter = usage::quarter(most);
    let full = real(quarter) * 4.0;
    #[allow(clippy::cast_precision_loss)]
    let wide = WIDTH / bars.len().max(1) as f64;
    // How many bars one label of the time line stands for.
    let step = match shown.span {
        Span::Day => 3,
        Span::Week => 4,
        Span::Month => 5,
    };
    let when = |at: i64| {
        let (day, hour, minute) = usage::clock(at, zone);
        match shown.span {
            Span::Month => crate::web::clock::day(at, zone),
            _ => words::day_time(day, hour, minute),
        }
    };
    let drawn = |at: usize, bar: &Bar| {
        #[allow(clippy::cast_precision_loss)]
        let x = at as f64 * wide + wide * 0.1;
        let mut top = HEIGHT;
        let mut parts = Vec::new();
        for (series, one) in bar.parts.iter().enumerate() {
            let high = real(*one) / full * HEIGHT;
            top -= high;
            // Too thin to see beside the gap: its height still counts.
            if high > GAP {
                let class = if series == COLOURED {
                    "usage-rest"
                } else {
                    colour(series)
                };
                parts.push((class, x, top + GAP, high - GAP));
            }
        }
        parts
    };
    let tip = |bar: &Bar| {
        let mut lines = vec![match shown.span {
            Span::Month => when(bar.from),
            _ => words::bar(&when(bar.from), &when(bar.until)),
        }];
        if !shown.read.any(shown.window, bar) {
            lines.push(words::NO_READING.to_string());
            return lines.join("\n");
        }
        for (label, one) in labels.iter().zip(&bar.parts) {
            lines.push(words::part(label, &size(*one)));
        }
        lines.join("\n")
    };
    html! {
        div.usage-plot {
            div.usage-scale aria-hidden="true" {
                @for at in (0..=4).rev() { span { (round_size(quarter.saturating_mul(at))) } }
            }
            svg.usage-svg viewBox=(words::GRAPH_BOX) preserveAspectRatio="none" role="img" aria-label=(words::graph(shown.span, whole)) {
                @for at in 0..=4 {
                    @let y = HEIGHT * f64::from(at) / 4.0;
                    line.chart-grid x1="0" x2=(WIDTH) y1=(y) y2=(y) {}
                }
                @for (at, bar) in bars.iter().enumerate() {
                    g.usage-stack {
                        title { (tip(bar)) }
                        rect.usage-hit x=(format!("{:.2}", real(i64::try_from(at).unwrap_or(0)) * wide)) y="0" width=(format!("{wide:.2}")) height=(HEIGHT) {}
                        @for (class, x, y, high) in drawn(at, bar) {
                            rect class=(class) x=(format!("{x:.2}")) y=(format!("{y:.2}")) width=(format!("{:.2}", wide * 0.8)) height=(format!("{high:.2}")) {}
                        }
                    }
                }
            }
            div.usage-times aria-hidden="true" {
                @for some in bars.chunks(step) {
                    @if let Some(bar) = some.first() {
                        @let (day, hour, minute) = usage::clock(bar.from, zone);
                        span {
                            @match shown.span {
                                Span::Day => (words::time(hour, minute)),
                                Span::Week => (words::weekday(day)),
                                Span::Month => (crate::web::clock::day(bar.from, zone)),
                            }
                        }
                    }
                }
            }
        }
        @if labels.len() > 1 {
            ul.chart-legend {
                @for (at, label) in labels.iter().enumerate() {
                    li { (key(if label == words::REST { COLOURED } else { at })) (label) }
                }
            }
        }
    }
}

fn key(at: usize) -> Markup {
    html! {
        svg.usage-key viewBox=(words::KEY_BOX) aria-hidden="true" { rect class=(colour(at)) width="10" height="10" rx="2" {} }
    }
}

/// A thin bar for a row's size beside the biggest.
fn share_bar(part: f64, most: f64) -> Markup {
    let wide = (part / most.max(1.0) * 100.0).clamp(0.5, 100.0);
    html! {
        svg.usage-share viewBox=(words::SHARE_BOX) preserveAspectRatio="none" aria-hidden="true" {
            rect width=(format!("{wide:.1}")) height="8" {}
        }
    }
}

fn head(first: &str) -> Markup {
    html! {
        thead {
            tr {
                th scope="col" { (first) }
                th scope="col" { span.visually-hidden { (words::SHARE) } }
                th scope="col" { (words::DOWN) }
                th scope="col" { (words::UP) }
                th scope="col" { (words::TOTAL) }
            }
        }
    }
}

fn devices_table(ui: &Ui, names: &HashMap<&str, &Listed>, used: &[&Used]) -> Markup {
    // One left over is listed by its name rather than as "Others (1)".
    let listed = if used.len() == LISTED + 1 {
        used.len()
    } else {
        used.len().min(LISTED)
    };
    let (named, rest) = used.split_at(listed);
    let most = used.first().map_or(0, |one| one.total());
    let (down, up) = rest.iter().fold((0_i64, 0_i64), |sum, one| {
        (sum.0.saturating_add(one.down), sum.1.saturating_add(one.up))
    });
    table_box(
        "usage-devices",
        html! {
            table.usage-table {
                (head(words::DEVICE))
                tbody {
                    @for (at, one) in named.iter().enumerate() {
                        tr {
                            th scope="row" {
                                @if at < COLOURED { (key(at)) }
                                @if let Some(device) = names.get(one.mac.as_str()) {
                                    a href=(device_link(device)) { bdi { (shown_name(device)) } }
                                    @match device.kind {
                                        Some(Kind::Wired) => small { (ui.t(Text::NetworkCountWired)) },
                                        Some(Kind::Wireless) => small { (ui.t(Text::NetworkCountWireless)) },
                                        _ => {}
                                    }
                                } @else { (one.mac) }
                            }
                            td { (share_bar(real(one.total()), real(most))) }
                            td { (size(one.down)) }
                            td { (size(one.up)) }
                            td { strong { (size(one.total())) } }
                        }
                    }
                    @if !rest.is_empty() {
                        tr {
                            th scope="row" { (words::others(rest.len())) }
                            td { (share_bar(real(down) + real(up), real(most))) }
                            td { (size(down)) }
                            td { (size(up)) }
                            td { strong { (size(down.saturating_add(up))) } }
                        }
                    }
                }
            }
        },
    )
}

fn apps_table(apps: &[App]) -> Markup {
    let most = apps.first().map_or(0.0, |one| one.down + one.up);
    let page = |app: &App| {
        [
            CONTAINERS_ONE,
            "?id=",
            &crate::web::form::percent_encode(&app.machine),
            "&name=",
            &crate::web::form::percent_encode(&app.name),
        ]
        .concat()
    };
    table_box(
        "usage-apps",
        html! {
            table.usage-table {
                (head(words::APP))
                tbody {
                    @for app in apps {
                        tr {
                            th scope="row" {
                                a href=(page(app)) title=(app.name) { bdi { (app.name) } }
                                small { (words::on_host(&app.machine_name)) }
                            }
                            td { (share_bar(app.down + app.up, most)) }
                            td { (bytes(app.down)) }
                            td { (bytes(app.up)) }
                            td { strong { (bytes(app.down + app.up)) } }
                        }
                    }
                }
            }
        },
    )
}

/// How bright an hour is: one of eleven steps, since pages take no styles
/// of their own.
fn level(bytes: i64, most: i64) -> &'static str {
    const LEVELS: [&str; 11] = [
        "usage-l0",
        "usage-l1",
        "usage-l2",
        "usage-l3",
        "usage-l4",
        "usage-l5",
        "usage-l6",
        "usage-l7",
        "usage-l8",
        "usage-l9",
        "usage-l10",
    ];
    let step = i128::from(bytes.max(0)) * 10 / i128::from(most.max(1));
    LEVELS
        .get(usize::try_from(step).unwrap_or(10))
        .copied()
        .unwrap_or("usage-l10")
}

/// The grid of weekdays and hours.
fn hours(hours: &usage::Hours) -> Markup {
    let mut best: Option<(usize, usize, i64)> = None;
    for (day, row) in hours.iter().enumerate() {
        for (hour, bytes) in row.iter().enumerate() {
            if let Some(bytes) = bytes
                && *bytes > best.map_or(0, |(_, _, most)| most)
            {
                best = Some((day, hour, *bytes));
            }
        }
    }
    let Some((top_day, top_hour, most)) = best else {
        return html! { p { (words::NOTHING) } };
    };
    let time = |hour: usize| words::time(i8::try_from(hour).unwrap_or(0), 0);
    let at = |day: usize, hour: usize| [words::weekday(day), &time(hour)].join("\u{20}");
    let class = |day: usize, hour: usize, bytes: i64| {
        let mut words = vec![level(bytes, most)];
        if (day, hour) == (top_day, top_hour) {
            words.push("usage-most");
        }
        words.join("\u{20}")
    };
    html! {
        div.usage-heat role="img" aria-label=(words::hours(&at(top_day, top_hour))) {
            span {}
            @for hour in 0..8 { span.usage-hour { (time(hour * 3)) } }
            @for (day, row) in hours.iter().enumerate() {
                span.usage-day { (words::weekday(day)) }
                @for (hour, bytes) in row.iter().enumerate() {
                    @if let Some(bytes) = bytes {
                        i class=(class(day, hour, *bytes))
                            title=(words::part(&at(day, hour), &words::an_hour(&size(*bytes)))) {}
                    } @else {
                        i.usage-unknown title=(words::part(&at(day, hour), words::NO_READING)) {}
                    }
                }
            }
        }
        p.usage-ramp aria-hidden="true" {
            span { (words::QUIET) }
            @for step in 0..=10 { i class=(level(step, 10)) {} }
            span { (words::busy(&size(most))) }
        }
    }
}

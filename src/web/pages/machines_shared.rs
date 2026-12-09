//! What the two Machines pages share (#323): the Settings page for admins and
//! the health view anyone allowed may open draw a machine's readings and
//! graphs, and say its state and times, with the same code.

use maud::{Markup, html};

use crate::machines::range::Range;
use crate::machines::table::{self, Column, Row, State, View};
use crate::machines::{self, Machine, Reading, words};
use crate::web::clock::Moment;
use crate::web::text::Text;
use crate::web::ui::{Ui, secondary_button};

pub(crate) fn state_words(hub: &machines::Hub, machine: &Machine) -> &'static str {
    if !machine.paired {
        words::STATE_WAITING
    } else if hub.is_connected(&machine.id) {
        words::STATE_CONNECTED
    } else {
        words::STATE_OFFLINE
    }
}

pub(crate) fn shown_time(at: Option<i64>) -> String {
    at.map_or_else(
        || words::NEVER.to_string(),
        |at| Moment::in_zone(at, &jiff::tz::TimeZone::UTC).shown,
    )
}

pub(crate) fn memory_share(reading: &Reading) -> f64 {
    if reading.memory_total > 0 {
        #[allow(clippy::cast_precision_loss)]
        let share = reading.memory_used as f64 / reading.memory_total as f64;
        share
    } else {
        0.0
    }
}

pub(crate) fn now_readings(reading: &Reading) -> Markup {
    html! {
        dl {
            dt { (words::COL_CPU) } dd { (words::percent(reading.cpu)) }
            dt { (words::COL_MEMORY) } dd { (words::used_of(reading.memory_used, reading.memory_total)) }
            dt { (words::LOAD) } dd { (words::load(reading.load1)) }
            dt { (words::UPTIME) } dd { (words::duration(reading.uptime)) }
            @if reading.cpu_cores.len() > 1 {
                dt { (words::CORES) } dd { (words::cores_line(&reading.cpu_cores)) }
            }
            @if reading.swap_total > 0 {
                dt { (words::SWAP) } dd { (words::used_of(reading.swap_used, reading.swap_total)) }
            }
        }
        @if !reading.fans.is_empty() {
            h3 { (words::FANS) }
            ul {
                @for fan in &reading.fans {
                    li { (words::labelled(&fan.name, &words::fan_line(fan.rpm))) }
                }
            }
        }
        @if !reading.pools.is_empty() {
            h3 { (words::POOLS) }
            ul {
                @for pool in &reading.pools {
                    li { (words::labelled(&pool.name, &words::pool_line(pool))) }
                }
            }
        }
        @if let Some(updates) = reading.updates {
            h3 { (words::UPDATES) }
            p { (words::updates_line(updates)) }
        }
        @if !reading.checks.is_empty() {
            h3 { (words::CHECKS) }
            ul {
                @for check in &reading.checks {
                    li { (words::labelled(&check.name, &words::check_line(check))) }
                }
            }
        }
        @if !reading.batteries.is_empty() {
            h3 { (words::BATTERIES) }
            ul {
                @for battery in &reading.batteries {
                    li { (words::labelled(&battery.name, &words::battery_line(battery.percent, &battery.state))) }
                }
            }
        }
        @if !reading.network.is_empty() {
            h3 { (words::NETWORK) }
            ul {
                @for rate in &reading.network {
                    li { (words::labelled(&rate.name, &words::network_line(rate.receive, rate.send))) }
                }
            }
        }
        @if !reading.container_usage.is_empty() {
            h3 { (words::CONTAINER_USE) }
            ul {
                @for usage in &reading.container_usage {
                    li { (words::labelled(&usage.name, &words::container_usage_line(usage))) }
                }
            }
        }
        @if !reading.disk_io.is_empty() {
            h3 { (words::DISK_SPEED) }
            ul {
                @for rate in &reading.disk_io {
                    li { (words::labelled(&rate.name, &words::disk_io_line(rate.read, rate.write))) }
                }
            }
        }
        (disk_meters(reading))
        @if !reading.temperatures.is_empty() {
            h3 { (words::TEMPERATURES) }
            ul {
                @for temperature in &reading.temperatures {
                    li { (words::labelled(&temperature.name, &words::celsius(temperature.celsius))) }
                }
            }
        }
        @if !reading.gpus.is_empty() {
            h3 { (words::GPUS) }
            ul.machine-disks {
                @for gpu in &reading.gpus {
                    li {
                        (words::labelled(words::gpu_name(&gpu.name), &words::gpu_line(gpu.temperature, gpu.busy_percent, gpu.power_watts)))
                        @if let (Some(used), Some(total)) = (gpu.memory_used, gpu.memory_total) {
                            @let used = i64::try_from(used).unwrap_or(i64::MAX);
                            @let total = i64::try_from(total).unwrap_or(i64::MAX);
                            @if total > 0 {
                                meter min="0" max=(total) value=(used) high=(total - total / 10) optimum="0" { (words::used_of(used, total)) }
                            }
                        }
                    }
                }
            }
        }
        @if !reading.drives.is_empty() {
            h3 { (words::DRIVES) }
            ul {
                @for drive in &reading.drives {
                    li { (words::labelled(&words::drive_name(drive), &words::drive_line(drive))) }
                }
            }
        }
    }
}

/// Each disk with its meter (nothing if there are none).
pub(crate) fn disk_meters(reading: &Reading) -> Markup {
    html! {
        @if !reading.disks.is_empty() {
            h3 { (words::DISKS) }
            ul.machine-disks {
                @for disk in &reading.disks {
                    @let used = i64::try_from(disk.used).unwrap_or(i64::MAX);
                    @let total = i64::try_from(disk.total).unwrap_or(i64::MAX);
                    li {
                        (words::labelled(&disk.name, &words::used_of(used, total)))
                        meter min="0" max=(total) value=(used) high=(total / 100 * 85) optimum="0" { (words::used_of(used, total)) }
                    }
                }
            }
        }
    }
}

pub(crate) fn graph(title: &str, points: &[(i64, f64)]) -> Markup {
    drawn(words::graph(title, points))
}

/// Like [`graph`], for a number with a unit that isn't a share of 100.
pub(crate) fn number_graph(
    title: &str,
    points: &[(i64, f64)],
    least_top: f64,
    unit: &str,
) -> Markup {
    drawn(words::number_graph(title, points, least_top, unit))
}

/// Like [`graph`], for speeds in bytes a second.
pub(crate) fn speed_graph(title: &str, points: &[(i64, f64)]) -> Markup {
    drawn(words::speed_graph(title, points))
}

/// The links that change how far back the graphs go. `path` is the page's
/// own address and `id` the machine's.
pub(crate) fn range_links(path: &str, id: &str, current: Range) -> Markup {
    html! {
        nav.range-nav aria-label=(words::RANGE_NAV) {
            @for range in Range::ALL {
                @if range == current {
                    strong aria-current="true" { (words::range_label(range)) }
                } @else {
                    a href=([path, "?id=", id, "&range=", range.key()].concat()) { (words::range_label(range)) }
                }
            }
        }
    }
}

/// The most containers drawn: the ones using the most processor.
const MOST_CONTAINER_GRAPHS: usize = 8;

/// The graphs of a stretch of readings: CPU, memory, load, temperature and,
/// for what the machine reports, swap, each disk's use, network speed, disk
/// speed and the busiest containers' processor use.
pub(crate) fn recent_graphs(readings: &[Reading]) -> Markup {
    let series = |value: &dyn Fn(&Reading) -> f64| -> Vec<(i64, f64)> {
        readings.iter().map(|r| (r.at, value(r))).collect()
    };
    #[allow(clippy::cast_precision_loss)]
    let total = |sum: u64| sum as f64;
    let any_swap = readings.iter().any(|r| r.swap_total > 0);
    let any_network = readings.iter().any(|r| !r.network.is_empty());
    let any_disk = readings.iter().any(|r| !r.disk_io.is_empty());
    let any_hot = readings.iter().any(|r| !r.temperatures.is_empty());
    // Every disk and container named in any reading, in a steady order.
    let disk_names: std::collections::BTreeSet<&str> = readings
        .iter()
        .flat_map(|r| r.disks.iter().map(|d| d.name.as_str()))
        .collect();
    let mut busiest: Vec<(&str, f64)> = Vec::new();
    for reading in readings {
        for usage in &reading.container_usage {
            let seen = f64::from(usage.cpu_percent);
            match busiest.iter_mut().find(|(name, _)| *name == usage.name) {
                Some(found) => found.1 = found.1.max(seen),
                None => busiest.push((usage.name.as_str(), seen)),
            }
        }
    }
    busiest.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(b.0)));
    busiest.truncate(MOST_CONTAINER_GRAPHS);
    html! {
        (graph(words::GRAPH_CPU, &series(&|r| r.cpu)))
        (graph(words::GRAPH_MEMORY, &series(&|r| memory_share(r) * 100.0)))
        (number_graph(words::GRAPH_LOAD, &series(&|r| r.load1), 1.0, ""))
        @if any_hot {
            (number_graph(words::GRAPH_TEMPERATURE, &readings.iter().filter_map(|r| table::hottest(r).map(|c| (r.at, f64::from(c)))).collect::<Vec<_>>(), 100.0, words::UNIT_CELSIUS))
        }
        @if any_swap {
            (graph(words::GRAPH_SWAP, &series(&|r| {
                if r.swap_total > 0 { total(r.swap_used.max(0).unsigned_abs()) / total(r.swap_total.unsigned_abs()) * 100.0 } else { 0.0 }
            })))
        }
        @for name in &disk_names {
            (graph(&words::graph_disk(name), &readings.iter().filter_map(|r| {
                r.disks.iter().find(|d| d.name == *name && d.total > 0)
                    .map(|d| (r.at, total(d.used) / total(d.total) * 100.0))
            }).collect::<Vec<_>>()))
        }
        @if any_network {
            (speed_graph(words::GRAPH_NETWORK_DOWN, &series(&|r| total(r.network.iter().map(|n| n.receive).sum()))))
            (speed_graph(words::GRAPH_NETWORK_UP, &series(&|r| total(r.network.iter().map(|n| n.send).sum()))))
        }
        @if any_disk {
            (speed_graph(words::GRAPH_DISK_READ, &series(&|r| total(r.disk_io.iter().map(|n| n.read).sum()))))
            (speed_graph(words::GRAPH_DISK_WRITE, &series(&|r| total(r.disk_io.iter().map(|n| n.write).sum()))))
        }
        @for (name, _) in &busiest {
            (number_graph(&words::graph_container(name), &readings.iter().filter_map(|r| {
                r.container_usage.iter().find(|u| u.name == *name).map(|u| (r.at, f64::from(u.cpu_percent)))
            }).collect::<Vec<_>>(), 100.0, words::UNIT_PERCENT))
        }
    }
}

fn drawn(found: Option<(String, String)>) -> Markup {
    match found {
        None => html! {},
        Some((points, summary)) => html! {
            figure.machine-graph-figure {
                svg.machine-graph viewBox=(words::graph_box()) preserveAspectRatio="none" role="img" aria-label=(summary) {
                    polyline points=(points) {}
                }
                figcaption { (summary) }
            }
        },
    }
}

/// The row's state, from what the hub says.
pub(crate) fn row_state(hub: &machines::Hub, machine: &Machine) -> State {
    if !machine.paired {
        State::Waiting
    } else if hub.is_connected(&machine.id) {
        State::Connected
    } else {
        State::Offline
    }
}

/// The address that shows `view`, from the page's own path.
fn view_address(view: &View) -> String {
    use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
    if view.is_plain() {
        return "?".to_string();
    }
    let mut parts = Vec::new();
    if !view.search.is_empty() {
        parts.push(format!(
            "q={}",
            utf8_percent_encode(&view.search, NON_ALPHANUMERIC)
        ));
    }
    parts.push(format!("show={}", view.show.key()));
    parts.push(format!("sort={}", view.column.key()));
    if view.descending {
        parts.push("dir=desc".to_string());
    }
    ["?", &parts.join("&")].concat()
}

/// The machines table with its search and filter: a plain form and plain
/// links, so it works without JavaScript. `link` is the address of one
/// machine's page; `with_version` adds the agent's version column.
pub(crate) fn machines_table(
    ui: &Ui,
    rows: Vec<Row<'_>>,
    view: &View,
    link: impl Fn(&Machine) -> String,
    with_version: bool,
) -> Markup {
    let rows = table::arranged(rows, view);
    // The agent's version is for Settings → Machines; the health view leaves it out.
    let columns: Vec<Column> = Column::ALL
        .into_iter()
        .filter(|column| with_version || *column != Column::Version)
        .collect();
    html! {
        form method="get" role="search" {
            p {
                label for="machines-q" { (words::FILTER_SEARCH) }
                (' ')
                input.text-input id="machines-q" type="search" name="q" value=(view.search) maxlength="60" autocomplete="off";
            }
            p {
                label for="machines-show" { (words::FILTER_SHOW) }
                (' ')
                select id="machines-show" name="show" {
                    @for show in table::Show::ALL {
                        option value=(show.key()) selected[show == view.show] { (words::show_label(show)) }
                    }
                }
            }
            input type="hidden" name="sort" value=(view.column.key());
            @if view.descending { input type="hidden" name="dir" value="desc"; }
            (secondary_button(ui, Text::MachinesFilterButton, None))
        }
        @if rows.is_empty() {
            p { (words::FILTER_NONE) }
        } @else {
            div.table-wrap tabindex="0" role="region" aria-label=(words::TITLE) {
                table {
                    thead { tr {
                        @for column in columns.iter().copied() {
                            th scope="col" aria-sort=(
                                if view.column != column { "none" }
                                else if view.descending { "descending" }
                                else { "ascending" }
                            ) {
                                a href=(view_address(&view.ordered_by(column))) { (words::column_label(column)) }
                            }
                        }
                    } }
                    tbody {
                        @for row in &rows {
                            @let found = table::levels(row);
                            tr {
                                th scope="row" { a href=(link(row.machine)) { (row.machine.name) } }
                                td { (match row.state {
                                    State::Waiting => words::STATE_WAITING,
                                    State::Connected => words::STATE_CONNECTED,
                                    State::Offline => words::STATE_OFFLINE,
                                }) }
                                (level_cell(row.reading.map(|r| words::percent(r.cpu)), found.cpu))
                                (level_cell(row.reading.and_then(table::memory_percent).map(words::percent), found.memory))
                                (level_cell(row.reading.and_then(table::disk_percent).map(words::percent), found.disk))
                                (level_cell(row.reading.and_then(table::hottest).map(words::celsius), found.temperature))
                                (level_cell(row.reading.and_then(table::gpu_busy).map(words::percent), None))
                                (level_cell(row.reading.map(|r| words::load(r.load1)), None))
                                @if with_version { td { (row.machine.version) } }
                                td { (shown_time(row.machine.last_seen)) }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// One measure's cell: empty when the machine hasn't reported it, otherwise
/// the value, with the level in words and a mark at the edge.
fn level_cell(value: Option<String>, level: Option<ghostship_proto::conditions::Level>) -> Markup {
    use ghostship_proto::conditions::Level;
    let class = match level {
        Some(Level::Warning) => "cell-warning",
        Some(Level::Critical) => "cell-critical",
        None => "",
    };
    html! {
        td class=(class) { @if let Some(value) = value { (words::with_level(&value, level)) } }
    }
}

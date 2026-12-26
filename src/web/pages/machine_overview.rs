//! A host's charts (the mockup approved 2026-12-18): Core, Network, Disk and
//! Sensors, each a set of large charts over the chosen stretch, with what
//! each container used stacked beside the host's own. The facts line, the
//! range and the View menu sit above them.

use maud::{Markup, html};

use crate::machines::range::Range;
use crate::machines::{Pick, Reading, words};
use crate::web::form::percent_encode;
use crate::web::pieces::chart::{self, Chart, Series, Top, Unit};

use super::machines_tabs::{One, Tab, tab_address};

/// The most lines on one chart (each disk, each sensor).
const MOST_LINES: usize = 6;
/// The containers drawn on their own in a stacked chart; the rest are one band.
const MOST_STACKED: usize = 5;
/// The longest container search kept.
const MOST_SEARCH: usize = 60;

/// How the charts are laid out, as the address says it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HostView {
    /// One chart a row instead of two.
    pub wide: bool,
    /// Every group on one page instead of a tab each.
    pub all: bool,
    /// Only containers with this in their name, in the stacked charts.
    pub containers: String,
}

impl HostView {
    pub fn read(get: impl Fn(&str) -> Option<String>) -> Self {
        Self {
            wide: get("row").as_deref() == Some("1"),
            all: get("one").as_deref() == Some("1"),
            containers: get("containers")
                .unwrap_or_default()
                .trim()
                .chars()
                .filter(|c| !c.is_control())
                .take(MOST_SEARCH)
                .collect(),
        }
    }
}

/// Whether `tab` is one of the chart tabs.
pub fn charted(tab: Tab) -> bool {
    matches!(tab, Tab::Overview | Tab::Network | Tab::Disk | Tab::Sensors)
}

fn address(one: &One<'_>, tab: Tab, range: Range, pick: Pick, view: &HostView) -> String {
    let mut to = [
        tab_address(&one.machine.id, tab).as_str(),
        "&range=",
        range.key(),
    ]
    .concat();
    if pick == Pick::Highest {
        to.push_str("&stat=highest");
    }
    if view.wide {
        to.push_str("&row=1");
    }
    if view.all {
        to.push_str("&one=1");
    }
    if !view.containers.is_empty() {
        to.push_str("&containers=");
        to.push_str(&percent_encode(&view.containers));
    }
    to
}

/// The 1 minute choice, for a host whose Ghostship offers it, on a tab
/// that has it: the chart tabs on their own page (with everything on one
/// page it would leave out the containers' list below).
pub fn live_choice(one: &One<'_>, tab: Tab) -> Option<Range> {
    live_here(one.machine, tab, one.view.all).then_some(Range::Live)
}

/// Whether the 1 minute view is on offer on `tab` of this host.
pub fn live_here(machine: &crate::machines::Machine, tab: Tab, all: bool) -> bool {
    charted(tab) && !all && crate::machines::host_live::offered(machine)
}

/// The address the 1 minute view's refresh reads: this page's charts only.
fn live_part_address(one: &One<'_>, tab: Tab) -> String {
    [
        address(one, tab, Range::Live, one.pick, &one.view).as_str(),
        "&part=live",
    ]
    .concat()
}

/// The range and the View menu, for a chart tab.
fn toolbar(one: &One<'_>, tab: Tab) -> Markup {
    let shown = shown_range(one.range);
    let view = &one.view;
    let item = |href: String, label: &str, chosen: bool| {
        html! { li { a href=(href) aria-current=[chosen.then_some("true")] { (label) } } }
    };
    let with = |wide: bool, all: bool| HostView {
        wide,
        all,
        containers: view.containers.clone(),
    };
    html! {
            details.ct-more.host-range {
                summary.button.button-secondary aria-label=(words::RANGE_NAV) { (words::range_label(shown)) (words::SPACE) (crate::web::shell::icon("chevron-down")) }
                ul.ct-more-list {
                    @for range in live_choice(one, tab).into_iter().chain(Range::HOST) {
                        (item(address(one, tab, range, one.pick, view), words::range_label(range), range == shown))
                    }
                }
            }
            details.ct-more.host-view {
                summary.button.button-secondary { (crate::web::shell::icon("layout-grid")) (words::SPACE) (words::HOST_VIEW) }
                ul.ct-more-list {
                    // Past an hour each point stands for a stretch of readings: its
                    // average (a steady line) or its highest (a short spike shows).
                    @if shown != Range::Hour && shown != Range::Live {
                        li.lr-cap { (words::PICK_NAV) }
                        (item(address(one, tab, shown, Pick::Average, view), words::PICK_AVERAGE, one.pick == Pick::Average))
                        (item(address(one, tab, shown, Pick::Highest, view), words::PICK_HIGHEST, one.pick == Pick::Highest))
                    }
                    li.lr-cap { (words::HOST_VIEW_CHARTS) }
                    (item(address(one, tab, shown, one.pick, &with(false, view.all)), words::HOST_VIEW_TWO, !view.wide))
                    (item(address(one, tab, shown, one.pick, &with(true, view.all)), words::HOST_VIEW_ONE, view.wide))
                    (item(address(one, tab, shown, one.pick, &with(view.wide, false)), words::HOST_VIEW_TABS, !view.all))
                    (item(address(one, Tab::Overview, shown, one.pick, &with(view.wide, true)), words::HOST_VIEW_ALL, view.all))
                }
            }
    }
}

/// The charts of each tab.
struct Cards {
    core: Vec<Markup>,
    network: Vec<Markup>,
    disk: Vec<Markup>,
    sensors: Vec<Markup>,
}

pub fn draw(one: &One<'_>, tab: Tab) -> Markup {
    let cards = cards(one);
    let range = words::range_label(shown_range(one.range));
    let group = |title: &str, list: &[Markup]| {
        html! {
            section.host-charts.host-wide[one.view.wide] {
                h2.visually-hidden { (words::charts_of(title, range)) }
                @if list.is_empty() {
                    p.hint {
                        @if tab == Tab::Sensors && one.latest.is_some() {
                            (words::HOST_NO_SENSORS)
                        } @else {
                            (crate::web::pieces::words::CHART_WAITING)
                        }
                    }
                } @else {
                    (chart::group(list))
                }
            }
        }
    };
    html! {
        div.host-core {
            @if tab == Tab::Overview && one.latest.is_some() {
                (dials(one))
            }
            @if tab == Tab::Overview {
                (super::machines_cards::apparmor(one.machine))
                (super::machines_cards::old_file(one.machine))
                (super::machines_cards::read_problems([one.machine]))
                @if !one.conditions.is_empty() {
                    div.host-alerts-strip { (super::machines_tabs::host_alerts(one)) }
                }
            }
            @if one.latest.is_none() {
                (crate::web::pieces::chips::empty(words::WAITING_FIRST, words::OVERVIEW_EMPTY_HOW))
            } @else if !one.live {
                p.hint { (words::STALE_NOTE) }
            }
            @if matches!(tab, Tab::Overview | Tab::Network) {
                (container_search(one, tab))
                @if matches_none(one) { p.hint role="status" { (words::HOST_NO_MATCH) } }
            }
            @match tab {
                Tab::Network => (group(words::TAB_NET, &cards.network)),
                Tab::Disk => (group(words::TAB_DISK, &cards.disk)),
                Tab::Sensors => (group(words::TAB_SENSORS, &cards.sensors)),
                _ if one.view.all => {
                    (group(words::TAB_CORE, &[cards.core.as_slice(), cards.sensors.as_slice()].concat()))
                }
                _ => (group(words::TAB_CORE, &cards.core)),
            }
        }
        @if one.range == Range::Live {
            @if one.live_failed {
                p.hint role="status" { (words::HOST_LIVE_FAILED) }
            } @else if one.readings.is_empty() {
                p.hint role="status" { (words::HOST_LIVE_WAITING) }
            }
            @if one.containers_every > 1 {
                p.hint { (words::host_live_containers_every(one.containers_every)) }
            }
            @if one.containers_every > 0 {
                p.hint { (words::HOST_LIVE_LEAVES_OUT_WITH_CONTAINERS) }
            } @else {
                p.hint { (words::HOST_LIVE_LEAVES_OUT) }
            }
        }
        // With all on one page it follows the containers instead; the 1 minute view has only live figures.
        @if tab == Tab::Overview && !one.view.all && one.range != Range::Live {
            @if let Some(reading) = one.latest {
                (super::machines_tabs::host_more(one, reading))
            }
        }
    }
}

/// The processor, memory and disk as three dials. Only a theme that paints
/// instruments shows them (Pirate's compasses and steel gauges); the others
/// keep to the charts, which say the same over time.
fn dials(one: &One<'_>) -> Markup {
    use super::machines_cards::{Level, Numbers, ring, ring_as};
    use crate::machines::limits::Pair;
    let numbers = Numbers::of(one.latest, one.live);
    let level =
        |value: Option<f64>, pair: Pair| value.map_or(Level::Unknown, |v| Level::of(v, pair));
    let limits = one.limits;
    html! {
        div.rings.host-dials {
            (ring_as(true, words::RING_CPU, numbers.cpu, words::UNIT_PERCENT, level(numbers.cpu, limits.cpu), None))
            (ring(words::RING_MEMORY, numbers.memory, words::UNIT_PERCENT, level(numbers.memory, limits.memory), None))
            (ring(words::RING_DISK, numbers.disk, words::UNIT_PERCENT, level(numbers.disk, limits.disk), None))
        }
    }
}

/// Whether the containers asked for are in none of the readings shown.
fn matches_none(one: &One<'_>) -> bool {
    let wanted = one.view.containers.to_lowercase();
    !wanted.is_empty()
        && !one
            .readings
            .iter()
            .flat_map(|reading| &reading.container_usage)
            .any(|usage| usage.name.to_lowercase().contains(&wanted))
}

/// Narrows the stacked charts to containers by name; works without script.
fn container_search(one: &One<'_>, tab: Tab) -> Markup {
    let shown = one.view.containers.as_str();
    html! {
        @if one.readings.iter().any(|r| !r.container_usage.is_empty()) {
            form.host-containers method="get" action=(crate::web::pages::common::MACHINES_ONE) role="search" {
                input type="hidden" name="id" value=(one.machine.id);
                input type="hidden" name="tab" value=(tab.key());
                input type="hidden" name="range" value=(shown_range(one.range).key());
                @if one.pick == Pick::Highest { input type="hidden" name="stat" value="highest"; }
                @if one.view.wide { input type="hidden" name="row" value="1"; }
                @if one.view.all { input type="hidden" name="one" value="1"; }
                label.visually-hidden for="host-containers" { (words::HOST_FILTER_CONTAINERS) }
                input.text-input #host-containers type="search" name="containers" value=(shown)
                    maxlength=(MOST_SEARCH) placeholder=(words::HOST_FILTER_CONTAINERS) autocomplete="off";
                button.button.button-secondary type="submit" { (words::HOST_FILTER_APPLY) }
            }
        }
    }
}

/// What each container used over the stretch, the biggest first, the rest
/// as one band. `None` where no reading says anything about containers.
fn per_container<'a>(
    readings: &[&'a Reading],
    wanted: &str,
    value: impl Fn(&ghostship_proto::ContainerUsage) -> Option<f64>,
) -> Option<Vec<Series<'a>>> {
    let wanted = wanted.to_lowercase();
    let mut totals: std::collections::BTreeMap<&'a str, f64> = std::collections::BTreeMap::new();
    for reading in readings {
        for usage in &reading.container_usage {
            if wanted.is_empty() || usage.name.to_lowercase().contains(&wanted) {
                // A figure the engine didn't report is no figure: a container
                // with none at all is left out, not drawn as a flat 0.
                if let Some(figure) = value(usage) {
                    *totals.entry(usage.name.as_str()).or_default() += figure;
                }
            }
        }
    }
    if totals.is_empty() {
        return None;
    }
    let mut names: Vec<(&str, f64)> = totals.into_iter().collect();
    names.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(b.0)));
    let rest: std::collections::HashSet<&str> = names
        .iter()
        .skip(MOST_STACKED)
        .map(|(name, _)| *name)
        .collect();
    names.truncate(MOST_STACKED);
    // Every line has a value at every reading (none is 0), so they stack.
    let line = |label, of: &dyn Fn(&Reading) -> f64| Series {
        label,
        points: readings
            .iter()
            .filter(|r| !r.container_usage.is_empty())
            .map(|r| (r.at, of(r)))
            .collect(),
    };
    let mut series: Vec<Series<'a>> = names
        .iter()
        .map(|(name, _)| {
            line(*name, &|r| {
                r.container_usage
                    .iter()
                    .find(|usage| usage.name == *name)
                    .map_or(0.0, |usage| value(usage).unwrap_or(0.0))
            })
        })
        .collect();
    if !rest.is_empty() {
        series.push(line(words::HOST_OTHERS, &|r| {
            r.container_usage
                .iter()
                .filter(|usage| rest.contains(usage.name.as_str()))
                .map(|usage| value(usage).unwrap_or(0.0))
                .sum()
        }));
    }
    Some(series)
}

/// What the header says of the host besides its figures.
pub struct Header<'a> {
    pub state: &'a str,
    pub up: bool,
    /// Its address, for a two-step session only.
    pub address: Option<&'a str>,
}

/// The host's name, one strip of facts (up or down, address, up time,
/// kernel, processor, memory) and the page's controls beside them.
pub fn header(one: &One<'_>, tab: Tab, said: &Header<'_>) -> Markup {
    let machine = one.machine;
    let mut parts: Vec<String> = Vec::new();
    if let Some(address) = said.address {
        parts.push(address.to_string());
    }
    if one.two_step && !machine.reach.is_empty() && said.address != Some(machine.reach.as_str()) {
        parts.push(machine.reach.clone());
    }
    if let Some(reading) = one.latest {
        parts.push(words::up_for(&words::duration(reading.uptime)));
    }
    if !one.details.os_name.is_empty() {
        parts.push(one.details.os_name.clone());
    }
    if !machine.os.is_empty() {
        parts.push(
            [machine.os.as_str(), machine.arch.as_str()]
                .join(words::FACTS_SPACE)
                .trim()
                .to_string(),
        );
    }
    if let Some(reading) = one.latest {
        let shown = words::cores_threads(reading.cpu_cores.len(), one.details.threads);
        if !shown.is_empty() {
            parts.push(shown);
        }
        // Just the model: "N cores / N threads" is said already, and a "2×"
        // in front would say the count twice.
        if !one.details.cpu_model.is_empty() {
            parts.push(one.details.cpu_model.clone());
        }
        if reading.memory_total > 0 {
            parts.push(words::memory_total(&chips_bytes(reading.memory_total)));
        }
    }
    let alerts = one.conditions.len();
    html! {
        p.view-choice { a href=(crate::web::pages::common::MACHINES) { (words::BACK_TO_MACHINES) } }
        div.host-head {
            div.host-head-name {
                h1 { (machine.name) }
                ul.host-strip {
                    li {
                        @if machine.paired {
                            span.lr-dot.lr-up[said.up] aria-hidden="true" {}
                            (if said.up { words::HOST_UP } else { words::HOST_DOWN })
                        } @else {
                            (said.state)
                        }
                    }
                    @for part in &parts { li { (part) } }
                }
                p.hint data-live="state" {
                    (said.state)
                    @if let Some(reading) = one.latest { (words::DOT) (words::updated_ago(one.now - reading.at)) }
                }
            }
            div.host-head-tools {
                @if charted(tab) { (toolbar(one, tab)) }
                @if machine.paired {
                    a.button.button-secondary href=(super::machines_tabs::alerts_link(machine)) {
                        (crate::web::shell::icon("bell")) (words::SPACE) (words::HOSTS_ALERTS)
                        @if alerts > 0 { (words::SPACE) span.tab-count { (alerts) } }
                    }
                }
                details.ct-more.host-more-menu {
                    summary.button.button-secondary aria-label=(words::HOST_MORE) { (crate::web::shell::icon("ellipsis")) }
                    ul.ct-more-list {
                        li { a href=([crate::web::pages::common::ADMIN_MACHINE, "?id=", machine.id.as_str()].concat()) { (words::HOST_SETTINGS) } }
                        li { a href=(tab_address(&machine.id, Tab::Usage)) { (words::HOST_STRETCH) } }
                    }
                }
                // The Containers tab's list has its own.
                @if one.range == Range::Live && charted(tab) {
                    (super::machines_tabs::live_controls_with(Some(&live_part_address(one, tab)), true))
                } @else if tab != Tab::Containers {
                    (super::machines_tabs::live_controls())
                }
            }
        }
    }
}

#[allow(clippy::cast_precision_loss)]
fn chips_bytes(value: i64) -> String {
    crate::web::pieces::words::bytes(value.max(0) as f64)
}

/// A host's charts go up to 30 days; anything longer reads as a day.
pub fn shown_range(range: Range) -> Range {
    if range == Range::Quarter {
        Range::Day
    } else {
        range
    }
}

#[allow(clippy::cast_precision_loss)]
fn share(used: i64, total: i64) -> Option<f64> {
    (total > 0).then(|| used as f64 / total as f64 * 100.0)
}

/// The readings over the chosen stretch, oldest first.
fn sorted<'a>(one: &One<'a>) -> Vec<&'a Reading> {
    let mut readings: Vec<&Reading> = one.readings.iter().collect();
    readings.sort_by_key(|reading| reading.at);
    readings
}

#[allow(clippy::cast_precision_loss, clippy::too_many_lines)]
fn cards(one: &One<'_>) -> Cards {
    let readings = sorted(one);
    let range = shown_range(one.range);
    let to = one.now;
    let from = to - range.seconds();
    let line = |label, pick: &dyn Fn(&Reading) -> Option<f64>| Series {
        label,
        points: readings
            .iter()
            .filter_map(|r| pick(r).map(|v| (r.at, v)))
            .collect(),
    };
    let make = |title, subtitle, unit, series: Vec<Series<'static>>, top| Chart {
        title,
        subtitle,
        unit,
        series: series
            .into_iter()
            .filter(|s| !s.points.is_empty())
            .collect(),
        from,
        to,
        top,
        low: false,
    };
    let cpu = make(
        words::RING_CPU,
        words::CHART_CPU_SUB,
        Unit::Percent,
        vec![line(words::LINE_USED, &|r| Some(r.cpu))],
        Top::Fixed(100.0),
    );
    let has_swap = readings.iter().any(|r| r.swap_total > 0);
    // The file cache beside it only for a host that reports it.
    let has_cache = readings.iter().any(|r| r.memory_cache.is_some());
    let memory = make(
        words::RING_MEMORY,
        if has_cache {
            words::CHART_MEMORY_CACHE_SUB
        } else {
            words::CHART_MEMORY_SUB
        },
        Unit::Percent,
        vec![
            line(words::LINE_USED, &|r| share(r.memory_used, r.memory_total)),
            line(words::LINE_CACHE, &|r| {
                r.memory_cache
                    .and_then(|cache| share(cache, r.memory_total))
            }),
        ],
        Top::Fixed(100.0),
    );
    let swap = make(
        words::LINE_SWAP,
        words::CHART_SWAP_SUB,
        Unit::Percent,
        vec![line(words::LINE_SWAP, &|r| {
            share(r.swap_used, r.swap_total)
        })],
        Top::Fixed(100.0),
    );
    let disk_io = make(
        words::CHART_DISK_IO,
        words::CHART_DISK_IO_SUB,
        Unit::Speed,
        vec![
            line(words::LINE_READ, &|r| {
                r.disk_io_total().map(|(read, _)| read)
            }),
            line(words::LINE_WRITE, &|r| {
                r.disk_io_total().map(|(_, write)| write)
            }),
        ],
        Top::AtLeast(102_400.0),
    );
    let network = make(
        words::FIGURE_NETWORK,
        words::CHART_NETWORK_SUB,
        Unit::Speed,
        vec![
            line(words::LINE_IN, &|r| {
                r.network_total().map(|(receive, _)| receive)
            }),
            line(words::LINE_OUT, &|r| {
                r.network_total().map(|(_, send)| send)
            }),
        ],
        Top::AtLeast(102_400.0),
    );
    let cores = one.latest.map_or(1, |r| r.cpu_cores.len().max(1));
    // Readings made before the longer averages were kept have only the first.
    let has_longer = readings
        .iter()
        .any(|r| r.load5.is_some() || r.load15.is_some());
    let load = make(
        words::FIGURE_LOAD,
        if has_longer {
            words::CHART_LOAD_ALL_SUB
        } else {
            words::CHART_LOAD_SUB
        },
        Unit::Number,
        vec![
            line(words::LINE_ONE_MINUTE, &|r| Some(r.load1)),
            line(words::LINE_FIVE_MINUTES, &|r| r.load5),
            line(words::LINE_FIFTEEN_MINUTES, &|r| r.load15),
        ],
        Top::AtLeast(cores as f64),
    );
    // The hottest sensors first, up to six lines.
    let mut sensors: Vec<(String, f32)> = Vec::new();
    for reading in &readings {
        for t in &reading.temperatures {
            match sensors.iter_mut().find(|(name, _)| *name == t.name) {
                Some(seen) => seen.1 = seen.1.max(t.celsius),
                None => sensors.push((t.name.clone(), t.celsius)),
            }
        }
    }
    sensors.sort_by(|a, b| b.1.total_cmp(&a.1));
    sensors.truncate(MOST_LINES);
    let heat_lines: Vec<Series<'_>> = sensors
        .iter()
        .map(|(name, _)| Series {
            label: name.as_str(),
            points: readings
                .iter()
                .filter_map(|r| {
                    r.temperatures
                        .iter()
                        .find(|t| t.name == *name)
                        .map(|t| (r.at, f64::from(t.celsius)))
                })
                .collect(),
        })
        .collect();
    let heat = Chart {
        title: words::FIGURE_TEMP,
        subtitle: words::CHART_TEMP_SUB,
        unit: Unit::Celsius,
        series: heat_lines,
        from,
        to,
        top: Top::Fitted,
        low: false,
    };
    // Graphics cards, fans and batteries by name, like the sensors: a host
    // without them gets no card.
    let named = |pick: &dyn Fn(&Reading) -> Vec<(&str, f64)>| -> Vec<Series<'_>> {
        let mut names: Vec<&str> = Vec::new();
        for reading in &readings {
            for (name, _) in pick(reading) {
                if !names.contains(&name) && names.len() < MOST_LINES {
                    names.push(name);
                }
            }
        }
        names
            .into_iter()
            .map(|name| Series {
                label: name,
                points: readings
                    .iter()
                    .filter_map(|r| {
                        pick(r)
                            .into_iter()
                            .find(|(seen, _)| *seen == name)
                            .map(|(_, value)| (r.at, value))
                    })
                    .collect(),
            })
            .collect()
    };
    let more_card = |title, subtitle, unit, series, top| Chart {
        title,
        subtitle,
        unit,
        series,
        from,
        to,
        top,
        low: false,
    };
    let graphics = more_card(
        words::CHART_GPU,
        words::CHART_GPU_SUB,
        Unit::Percent,
        named(&|r| {
            r.gpus
                .iter()
                .filter_map(|g| g.busy_percent.map(|b| (g.name.as_str(), f64::from(b))))
                .collect()
        }),
        Top::Fixed(100.0),
    );
    let gpu_values = |pick: fn(&ghostship_proto::Gpu) -> Option<f64>| {
        named(&|r| {
            r.gpus
                .iter()
                .filter_map(|g| pick(g).map(|v| (g.name.as_str(), v)))
                .collect()
        })
    };
    let graphics_heat = more_card(
        words::CHART_GPU_HEAT,
        words::CHART_GPU_HEAT_SUB,
        Unit::Celsius,
        gpu_values(|g| g.temperature.map(f64::from)),
        Top::Fitted,
    );
    let graphics_memory = more_card(
        words::CHART_GPU_MEMORY,
        words::CHART_GPU_MEMORY_SUB,
        Unit::Bytes,
        gpu_values(|g| g.memory_used.map(|b| b as f64)),
        Top::AtLeast(1_073_741_824.0),
    );
    let graphics_power = more_card(
        words::CHART_GPU_POWER,
        words::CHART_GPU_POWER_SUB,
        Unit::Watts,
        gpu_values(|g| g.power_watts.map(f64::from)),
        Top::AtLeast(25.0),
    );
    let fans = more_card(
        words::FANS,
        words::CHART_FANS_SUB,
        Unit::Rpm,
        named(&|r| {
            r.fans
                .iter()
                .map(|f| (f.name.as_str(), f64::from(f.rpm)))
                .collect()
        }),
        Top::AtLeast(1_000.0),
    );
    // Past an hour "Highest" would hide a battery running down, so its card
    // shows each stretch's lowest charge and says so.
    let worst = one.pick == crate::machines::Pick::Highest && range != Range::Hour;
    let mut battery = more_card(
        words::CHART_BATTERY,
        if worst {
            words::CHART_BATTERY_LOWEST_SUB
        } else {
            words::CHART_BATTERY_SUB
        },
        Unit::Percent,
        named(&|r| {
            r.batteries
                .iter()
                .map(|b| (b.name.as_str(), f64::from(b.percent)))
                .collect()
        }),
        Top::Fixed(100.0),
    );
    battery.low = worst;

    // What each container used, stacked.
    let stacked = |title,
                   subtitle,
                   unit,
                   value: &dyn Fn(&ghostship_proto::ContainerUsage) -> Option<f64>,
                   least| {
        per_container(&readings, &one.view.containers, value).map(|series| {
            chart::stacked(&Chart {
                title,
                subtitle,
                unit,
                series,
                from,
                to,
                top: Top::AtLeast(least),
                low: false,
            })
        })
    };
    let container_cpu = stacked(
        words::CHART_CONTAINER_CPU,
        words::CHART_CONTAINER_CPU_SUB,
        Unit::Percent,
        &|u| Some(f64::from(u.cpu_percent)),
        10.0,
    );
    let container_memory = stacked(
        words::CHART_CONTAINER_MEMORY,
        words::CHART_CONTAINER_MEMORY_SUB,
        Unit::Bytes,
        &|u| Some(u.memory_used as f64),
        1_048_576.0,
    );
    let container_network = stacked(
        words::CHART_CONTAINER_NETWORK,
        words::CHART_CONTAINER_NETWORK_SUB,
        Unit::Speed,
        &|u| (!u.network_missing).then(|| (u.receive + u.send) as f64),
        10_240.0,
    );
    let container_disk = stacked(
        words::CHART_CONTAINER_DISK,
        words::CHART_CONTAINER_DISK_SUB,
        Unit::Speed,
        &crate::web::pages::container_page::disk_together,
        10_240.0,
    );
    let disk_space = more_card(
        words::CHART_DISK_SPACE,
        words::CHART_DISK_SPACE_SUB,
        Unit::Percent,
        named(&|r| {
            r.disks
                .iter()
                .filter(|d| d.total > 0)
                .map(|d| (d.name.as_str(), d.used as f64 / d.total as f64 * 100.0))
                .collect()
        }),
        Top::Fixed(100.0),
    );
    // Each interface and each disk on its own. The month's figures are
    // whole-host only, so they have neither.
    let whole = range == Range::Month;
    let each_connection = more_card(
        words::CHART_CONNECTIONS,
        words::CHART_CONNECTIONS_SUB,
        Unit::Speed,
        if whole {
            Vec::new()
        } else {
            named(&|r| {
                r.network
                    .iter()
                    .map(|n| (n.name.as_str(), (n.receive + n.send) as f64))
                    .collect()
            })
        },
        Top::AtLeast(102_400.0),
    );
    let each_disk = more_card(
        words::CHART_EACH_DISK,
        words::CHART_EACH_DISK_SUB,
        Unit::Speed,
        if whole {
            Vec::new()
        } else {
            named(&|r| {
                r.disk_io
                    .iter()
                    .map(|d| (d.name.as_str(), (d.read + d.write) as f64))
                    .collect()
            })
        },
        Top::AtLeast(102_400.0),
    );
    // How busy each disk was and how long its reads and writes took: only a
    // host whose Ghostship reports them gets the cards, and (like each disk
    // above) not the month, whose figures are whole-host only.
    let disk_time =
        |title, subtitle, unit, pick: fn(&ghostship_proto::DiskRate) -> Option<f32>, top| {
            more_card(
                title,
                subtitle,
                unit,
                if whole {
                    Vec::new()
                } else {
                    named(&|r| {
                        r.disk_io
                            .iter()
                            .filter_map(|d| {
                                pick(d).map(|value| (d.name.as_str(), f64::from(value)))
                            })
                            .collect()
                    })
                },
                top,
            )
        };
    let disk_busy = disk_time(
        words::CHART_DISK_BUSY,
        words::CHART_DISK_BUSY_SUB,
        Unit::Percent,
        |d| d.busy,
        Top::Fixed(100.0),
    );
    let disk_wait = disk_time(
        words::CHART_DISK_WAIT,
        words::CHART_DISK_WAIT_SUB,
        Unit::Millis,
        |d| d.wait,
        Top::AtLeast(10.0),
    );
    // A host that doesn't report something gets no chart of it.
    let some = |card: &Chart<'_>| (!card.series.is_empty()).then(|| chart::card(card));
    let cpu = chart::card(&cpu);
    let memory = chart::card(&memory);
    let space = some(&disk_space);
    let speed = chart::card(&disk_io);
    let network = chart::card(&network);
    let list = |cards: Vec<Option<Markup>>| cards.into_iter().flatten().collect::<Vec<_>>();
    Cards {
        core: list(vec![
            Some(cpu),
            container_cpu,
            Some(memory),
            container_memory,
            space.clone(),
            Some(speed.clone()),
            Some(network.clone()),
            container_network.clone(),
            has_swap.then(|| chart::card(&swap)),
            Some(chart::card(&load)),
        ]),
        network: list(vec![
            Some(network),
            container_network,
            some(&each_connection),
        ]),
        disk: list(vec![
            space,
            Some(speed),
            container_disk,
            some(&each_disk),
            some(&disk_busy),
            some(&disk_wait),
        ]),
        sensors: list(vec![
            some(&heat),
            some(&graphics),
            some(&graphics_heat),
            some(&graphics_memory),
            some(&graphics_power),
            some(&fans),
            some(&battery),
        ]),
    }
}

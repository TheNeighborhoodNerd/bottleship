//! One machine, in tabs (#519, tasks 4 to 6): Overview, Containers, Services,
//! Drives, Usage, Network and Alerts. Each tab is a real link
//! (`/machines/one?id=…&tab=…`), so it works without a script and can be
//! bookmarked. Everything here only shows: a password is enough, and
//! nothing asks the machine for anything. Starting, stopping and logs stay
//! on Settings → Hosts behind two-step sign-in.

use maud::{Markup, html};

use crate::machines::drives::{self, Verdict};
use crate::machines::limits::Limits;
use crate::machines::{Day, Machine, Reading, conditions, units, words};
use crate::web::pages::common::{ADMIN_MACHINE, MACHINES, MACHINES_ONE};
use crate::web::pages::machines_cards::{self, Level, Numbers, has_problem};
use crate::web::pages::machines_shared::{Group, graph, graphs_of, memory_share, number_graph};

/// The parts of one machine's page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Overview,
    Containers,
    /// C3: shown when the machine allows `containers` and its Ghostship
    /// lists `stacks`.
    Stacks,
    Services,
    Drives,
    Usage,
    Network,
    Alerts,
}

impl Tab {
    pub const ALL: [Tab; 8] = [
        Tab::Overview,
        Tab::Containers,
        Tab::Stacks,
        Tab::Services,
        Tab::Drives,
        Tab::Usage,
        Tab::Network,
        Tab::Alerts,
    ];

    /// The word in the address.
    pub fn key(self) -> &'static str {
        match self {
            Tab::Overview => "overview",
            Tab::Containers => "containers",
            Tab::Stacks => "stacks",
            Tab::Services => "services",
            Tab::Drives => "drives",
            Tab::Usage => "usage",
            Tab::Network => "network",
            Tab::Alerts => "alerts",
        }
    }

    /// Anything not understood is the Overview.
    pub fn from_key(key: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|tab| tab.key() == key)
            .unwrap_or(Tab::Overview)
    }

    fn name(self) -> &'static str {
        match self {
            Tab::Overview => words::TAB_OVERVIEW,
            Tab::Containers => words::TAB_CONTAINERS,
            Tab::Stacks => words::TAB_STACKS,
            Tab::Services => words::TAB_SERVICES,
            Tab::Drives => words::TAB_DRIVES,
            Tab::Usage => words::TAB_USAGE,
            Tab::Network => words::TAB_NETWORK,
            Tab::Alerts => words::TAB_ALERTS,
        }
    }
}

/// The address of one machine's tab.
pub fn tab_address(machine: &str, tab: Tab) -> String {
    [
        MACHINES_ONE,
        "?id=",
        &crate::web::form::percent_encode(machine),
        "&tab=",
        tab.key(),
    ]
    .concat()
}

/// The tab a warning belongs on.
pub fn tab_of(kind: &str) -> Tab {
    match kind {
        "disk" | "drive" | "pool" => Tab::Drives,
        "container" => Tab::Containers,
        "unit" => Tab::Services,
        "check" => Tab::Network,
        _ => Tab::Alerts,
    }
}

/// What a tab's label counts.
#[derive(Debug, Clone, Copy, Default)]
pub struct Counts {
    pub containers: usize,
    pub services: usize,
    pub drives_to_watch: usize,
    pub alerts: usize,
    /// C3: whether the Stacks tab is shown.
    pub stacks: bool,
}

/// The row of tabs. The current one is marked for screen readers too.
pub fn nav(machine: &str, current: Tab, counts: &Counts) -> Markup {
    let label = |tab: Tab| -> String {
        let count = match tab {
            Tab::Containers => counts.containers,
            Tab::Services => counts.services,
            Tab::Drives => counts.drives_to_watch,
            Tab::Alerts => counts.alerts,
            _ => 0,
        };
        if count > 0 {
            words::tab_with_count(tab.name(), count)
        } else {
            tab.name().to_string()
        }
    };
    html! {
        nav.machine-tabs aria-label=(words::TABS_NAV) data-live="tabs" {
            ul {
                @for tab in Tab::ALL.into_iter().filter(|tab| *tab != Tab::Stacks || counts.stacks || current == Tab::Stacks) {
                    li {
                        @if tab == current {
                            a href=(tab_address(machine, tab)) aria-current="page" { (label(tab)) }
                        } @else {
                            a href=(tab_address(machine, tab)) { (label(tab)) }
                        }
                    }
                }
            }
        }
    }
}

/// What a tab's empty page says is missing.
pub enum Missing {
    /// The machine's host doesn't allow this word yet.
    NotAllowed(&'static str),
    /// Nothing has come in yet.
    NothingYet(&'static str),
    /// Ghostship is older than the page.
    OldGhostship,
}

/// An empty tab says what is missing and how to turn it on.
pub fn empty(missing: &Missing) -> Markup {
    html! {
        div.machine-empty {
            p {
                @match missing {
                    Missing::NotAllowed(word) => (words::tab_not_allowed(word)),
                    Missing::NothingYet(text) => (text),
                    Missing::OldGhostship => (words::UPDATE_GHOSTSHIP),
                }
            }
        }
    }
}

fn allows(machine: &Machine, word: &str) -> bool {
    machine.allowed.iter().any(|allowed| allowed == word)
}

/// What every tab needs to be drawn: the machine as stored, its newest
/// reading, readings over the chosen range, daily summaries, the units
/// and what is wrong now.
pub struct One<'a> {
    pub machine: &'a Machine,
    pub latest: Option<&'a Reading>,
    pub readings: &'a [Reading],
    pub week: &'a [Reading],
    pub days: &'a [Day],
    pub units: &'a [units::Row],
    /// The switch ports it is plugged into, from its lldpd.
    pub uplinks: &'a [ghostship_proto::lldp::LldpNeighbour],
    pub conditions: &'a [conditions::Condition],
    pub limits: &'a Limits,
    pub hours: &'a [Option<f64>],
    pub live: bool,
    pub range: crate::machines::range::Range,
    /// What each point of the graphs shows.
    pub pick: crate::machines::Pick,
    /// A stretch the viewer picked, instead of the range.
    pub custom: Option<crate::machines::range::Custom>,
    pub zone: &'a jiff::tz::TimeZone,
    pub now: i64,
    /// C3: the machine's stored stacks, read only for the Stacks tab.
    pub stacks: Option<&'a crate::stacks::store::StoredStacks>,
    /// C3: every machine on the same host (this one included).
    pub same_host: &'a [(String, String, ghostship_proto::stacks::Seat)],
}

impl One<'_> {
    pub fn counts(&self) -> Counts {
        Counts {
            containers: self.machine.containers.len(),
            services: self.units.len(),
            drives_to_watch: self.latest.map_or(0, |r| {
                r.drives
                    .iter()
                    .filter(|d| drives::verdict(d) < Verdict::Unknown)
                    .count()
            }),
            alerts: self.conditions.len(),
            stacks: crate::web::pages::machines_stacks::shown(self.machine),
        }
    }
}

pub fn draw(tab: Tab, one: &One<'_>) -> Markup {
    match tab {
        Tab::Overview => overview(one),
        Tab::Containers => containers(one),
        Tab::Stacks => crate::web::pages::machines_stacks::stacks_tab(
            &crate::web::ui::Ui::current(),
            one.machine,
            one.stacks,
            one.same_host,
        ),
        Tab::Services => services(one),
        Tab::Drives => drives_tab(one),
        Tab::Usage => usage(one),
        Tab::Network => network(one),
        Tab::Alerts => alerts(one),
    }
}

fn level(value: Option<f64>, pair: crate::machines::limits::Pair) -> Level {
    value.map_or(Level::Unknown, |v| Level::of(v, pair))
}

fn overview(one: &One<'_>) -> Markup {
    let Some(reading) = one.latest else {
        return empty(&Missing::NothingYet(words::WAITING_FIRST));
    };
    let numbers = Numbers::of(Some(reading), one.live);
    let limits = one.limits;
    let mut busiest: Vec<&ghostship_proto::ContainerUsage> =
        reading.container_usage.iter().collect();
    busiest.sort_by(|a, b| {
        b.cpu_percent
            .total_cmp(&a.cpu_percent)
            .then(a.name.cmp(&b.name))
    });
    busiest.truncate(5);
    html! {
        div.rings.rings-overview {
            (machines_cards::ring_as(true, words::RING_CPU, numbers.cpu, words::UNIT_PERCENT, level(numbers.cpu, limits.cpu), None))
            (machines_cards::ring(words::RING_MEMORY, numbers.memory, words::UNIT_PERCENT, level(numbers.memory, limits.memory), None))
            (machines_cards::ring(words::RING_DISK, numbers.disk, words::UNIT_PERCENT, level(numbers.disk, limits.disk), None))
            (machines_cards::ring(words::RING_TEMP, numbers.heat, words::UNIT_CELSIUS, level(numbers.heat, limits.hot), numbers.heat.map(|c| c.min(100.0))))
        }
        @if !one.live {
            p.hint { (words::STALE_NOTE) }
        }
        h2 { (words::BUSY_HEADING) }
        (machines_cards::busy_strip(one.hours))
        @if !reading.cpu_cores.is_empty() {
            h3 { (words::CORES) }
            (graph_cores(&reading.cpu_cores))
        }
        div.overview-columns {
            section {
                h2 { (words::BUSIEST_CONTAINERS) }
                @if busiest.is_empty() {
                    p { (words::NO_USAGE_YET) }
                } @else {
                    ul.busiest {
                        @for usage in busiest {
                            li { strong { (usage.name) } (' ') (words::container_cpu(usage.cpu_percent)) }
                        }
                    }
                }
            }
            section {
                h2 { (words::THIS_MACHINE) }
                ul.machine-facts {
                    li { (words::UPTIME) (' ') (words::duration(reading.uptime)) }
                    @if !one.machine.os.is_empty() {
                        li { (words::OS_LINE) (' ') (one.machine.os) (' ') (one.machine.arch) }
                    }
                    @if let Some(updates) = reading.updates {
                        li { (words::updates_line(updates)) }
                    }
                    // Where it is plugged in, from its lldpd (Scanopy P5).
                    @for uplink in one.uplinks {
                        li.machine-uplink {
                            (words::PLUGGED_INTO) (':') (' ')
                            code { (uplink.interface) } (' ') (words::UPLINK_TO) (' ')
                            strong { bdi { (uplink.switch.as_deref().or(uplink.switch_mac.as_deref()).unwrap_or(words::UPLINK_UNNAMED)) } }
                            @if let Some(port) = &uplink.port {
                                (',') (' ')
                                // Many switches already name it "Port 7": no "port Port 7".
                                @if !port.get(..4).is_some_and(|start| start.eq_ignore_ascii_case("port")) {
                                    (words::UPLINK_PORT) (' ')
                                }
                                bdi { (port) }
                            }
                            @if let Some(about) = &uplink.port_description {
                                (' ') small { ('(') bdi { (about) } (')') }
                            }
                        }
                    }
                }
            }
        }
        @for gpu in &reading.gpus {
            p.machine-gpu {
                strong { (gpu.name) } (' ')
                @if let Some(heat) = gpu.temperature { (words::degrees(heat)) (' ') }
                @if let Some(busy) = gpu.busy_percent { (words::percent_busy(busy)) }
            }
        }
        @if !reading.fans.is_empty() {
            p { strong { (words::FANS) } (' ') (reading.fans.iter().map(|fan| words::fan_line(fan.rpm)).collect::<Vec<_>>().join(words::LIST_JOIN)) }
        }
    }
}

/// Each core's busy share as a small row of bars.
fn graph_cores(cores: &[f32]) -> Markup {
    html! {
        ul.core-bars {
            @for (at, share) in cores.iter().enumerate() {
                li title=(words::core_title(at + 1, *share)) {
                    span class=(words::bar_height(*share)) {}
                }
            }
        }
    }
}

/// The filter the Containers tab was opened with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Show {
    All,
    Running,
    Stopped,
    Problems,
}

impl Show {
    pub fn from_key(key: &str) -> Self {
        match key {
            "running" => Show::Running,
            "stopped" => Show::Stopped,
            "problems" => Show::Problems,
            _ => Show::All,
        }
    }

    fn key(self) -> &'static str {
        match self {
            Show::All => "all",
            Show::Running => "running",
            Show::Stopped => "stopped",
            Show::Problems => "problems",
        }
    }

    fn keeps(self, container: &ghostship_proto::Container) -> bool {
        match self {
            Show::All => true,
            Show::Running => container.state == words::TILE_RUNNING && !has_problem(container),
            Show::Stopped => container.state != words::TILE_RUNNING && !has_problem(container),
            Show::Problems => has_problem(container),
        }
    }
}

fn containers(one: &One<'_>) -> Markup {
    containers_filtered(
        one,
        Show::All,
        false,
        &crate::web::pages::container_list_view::View::default(),
    )
}

/// The Containers tab, with a filter, under the Containers · Images ·
/// Volumes · Networks navigation when Ghostship can list them.
/// `ticked_all`: the shown containers drawn ticked ("Select all shown").
/// `view`: how many to a page and which facts (C5 Task 15).
pub fn containers_filtered(
    one: &One<'_>,
    show: Show,
    ticked_all: bool,
    view: &crate::web::pages::container_list_view::View,
) -> Markup {
    let machine = one.machine;
    let nav = allows(machine, "containers")
        && machine
            .features
            .iter()
            .any(|word| word == ghostship_proto::storage::FEATURE_STORAGE);
    html! {
        @if nav {
            (crate::web::pages::machine_storage::engine_nav(
                &machine.id,
                crate::web::pages::machine_storage::Part::Containers,
            ))
        }
        (containers_list(one, show, ticked_all, view))
    }
}

fn containers_list(
    one: &One<'_>,
    show: Show,
    ticked_all: bool,
    view: &crate::web::pages::container_list_view::View,
) -> Markup {
    use crate::web::pages::container_list_view::{self as list_view, Fact};
    use crate::web::pages::machines_bulk;
    let machine = one.machine;
    if machine.containers.is_empty() {
        return if allows(machine, "containers") {
            empty(&Missing::NothingYet(words::NO_CONTAINERS))
        } else {
            empty(&Missing::NotAllowed("containers"))
        };
    }
    let (total, running, stopped, problems) = machines_cards::container_counts(&machine.containers);
    let usage = one.latest.filter(|_| one.live).map(|r| &r.container_usage);
    let memory_total = one
        .latest
        .map_or(0, |r| u64::try_from(r.memory_total).unwrap_or(0));
    let mut shown: Vec<&ghostship_proto::Container> = machine
        .containers
        .iter()
        .filter(|c| show.keeps(c))
        .collect();
    shown.sort_by_key(|c| (!has_problem(c), c.name.to_lowercase()));
    let shown_empty = shown.is_empty();
    let kept = view.query();
    let base = [
        tab_address(&machine.id, Tab::Containers).as_str(),
        "&show=",
        show.key(),
        &kept,
    ]
    .concat();
    let (shown, page, pages) = view.slice(&shown);
    let filter = |choice: Show, label: &str, count: usize| {
        let text = words::tab_with_count(label, count);
        html! {
            li {
                @if choice == show {
                    strong aria-current="true" { (text) }
                } @else {
                    a href=([tab_address(&machine.id, Tab::Containers).as_str(), "&show=", choice.key(), &kept].concat()) { (text) }
                }
            }
        }
    };
    html! {
        nav.container-filters aria-label=(words::CONTAINERS_FILTER) {
            ul {
                (filter(Show::All, words::FILTER_ALL, total))
                (filter(Show::Running, words::FILTER_RUNNING, running))
                (filter(Show::Stopped, words::FILTER_STOPPED, stopped))
                (filter(Show::Problems, words::FILTER_PROBLEMS, problems))
            }
        }
        (list_view::view_form(&machine.id, show.key(), view))
        @if shown.is_empty() {
            p { (words::NO_CONTAINERS) }
        }
        ul.container-cards {
            @for container in shown {
                @let used = usage.and_then(|list| list.iter().find(|u| u.name == container.name));
                @let (shape, word) = container_sign(container);
                li.container-card.container-problem[has_problem(container)] {
                    h3 {
                        (machines_bulk::pick_box(machines_bulk::FORM, &machine.id, container, ticked_all))
                        span.ring-sign { (shape) } (' ')
                        @if words::container_name_ok(&container.name) {
                            a href=(crate::web::pages::container_page::container_address(&machine.id, &container.name, None)) { (container.name) }
                        } @else {
                            (container.name)
                        }
                        (' ') span.container-word { (word) }
                    }
                    (list_view::quick_links_markup(machine, container))
                    @if view.shows(Fact::Status) { p { (container.status) } }
                    @if view.shows(Fact::Image) { p.container-fact { (words::CONTAINER_IMAGE) (' ') code { (container.image) } } }
                    @if view.shows(Fact::Ports) && !container.ports.is_empty() {
                        p.container-fact { (words::CONTAINER_PORTS) (' ') (container.ports.join(words::LIST_JOIN)) }
                    }
                    @if let Some(used) = used.filter(|_| view.shows(Fact::Use)) {
                        p { (words::container_cpu(used.cpu_percent)) }
                        p {
                            (words::CONTAINER_MEMORY) (' ')
                            (words::container_memory(
                                used.memory_used,
                                (used.memory_limit > 0 && (memory_total == 0 || used.memory_limit < memory_total)).then_some(used.memory_limit),
                            ))
                        }
                    }
                    details {
                        summary { (words::CONTAINER_MORE) }
                        dl {
                            dt { (words::CONTAINER_IMAGE) } dd { (container.image) }
                            @if !container.ports.is_empty() {
                                dt { (words::CONTAINER_PORTS) } dd { (container.ports.join(words::LIST_JOIN)) }
                            }
                        }
                    }
                }
            }
        }
        (list_view::pager(&base, page, pages))
        @if !shown_empty {
            (machines_bulk::bar(
                &machines_bulk::with_all(&[tab_address(&machine.id, Tab::Containers).as_str(), "&show=", show.key()].concat()),
                allows(machine, "update"),
                "containers",
            ))
        }
        p.hint { (words::ACTIONS_ELSEWHERE) (' ') a href=([ADMIN_MACHINE, "?id=", machine.id.as_str()].concat()) { (words::ALERTS_LINK) } }
    }
}

fn container_sign(container: &ghostship_proto::Container) -> (&'static str, &'static str) {
    if has_problem(container) {
        (words::SHAPE_PROBLEM, words::TILE_PROBLEM)
    } else if container.state == words::TILE_RUNNING {
        (words::SHAPE_OK, words::TILE_RUNNING)
    } else {
        (words::SHAPE_STOPPED, words::TILE_STOPPED)
    }
}

fn services(one: &One<'_>) -> Markup {
    if one.units.is_empty() {
        return if allows(one.machine, "units") {
            empty(&Missing::NothingYet(words::SERVICE_COUNT_NONE))
        } else {
            empty(&Missing::NotAllowed("units"))
        };
    }
    // A failed service is first.
    let mut rows: Vec<&units::Row> = one.units.iter().collect();
    rows.sort_by_key(|row| (row.active != "failed", row.name.to_lowercase()));
    html! {
        table.machine-table {
            thead { tr { th scope="col" { (words::COL_SERVICE) } th scope="col" { (words::COL_STATUS) } th scope="col" { (words::COL_SINCE) } } }
            tbody {
                @for row in rows {
                    @let (shape, word) = match row.active.as_str() {
                        "failed" => (words::SHAPE_PROBLEM, words::SERVICE_FAILED),
                        "active" => (words::SHAPE_OK, words::SERVICE_RUNNING),
                        _ => (words::SHAPE_STOPPED, words::SERVICE_STOPPED),
                    };
                    tr {
                        th scope="row" { (row.name) }
                        td { span.ring-sign { (shape) } (' ') (word) }
                        td { (words::ago_words(one.now - row.since)) }
                    }
                }
            }
        }
        p.hint { (words::ACTIONS_ELSEWHERE) (' ') a href=([ADMIN_MACHINE, "?id=", one.machine.id.as_str()].concat()) { (words::ALERTS_LINK) } }
    }
}

fn drives_tab(one: &One<'_>) -> Markup {
    let Some(reading) = one.latest else {
        return empty(&Missing::NothingYet(words::WAITING_FIRST));
    };
    let mut found: Vec<(&ghostship_proto::Drive, Verdict)> = reading
        .drives
        .iter()
        .map(|d| (d, drives::verdict(d)))
        .collect();
    found.sort_by_key(|(drive, verdict)| (*verdict, drive.device.clone()));
    let space: Vec<_> = reading.disks.iter().filter(|d| d.total > 0).collect();
    if found.is_empty() && space.is_empty() && reading.pools.is_empty() {
        return if allows(one.machine, "drives") || allows(one.machine, "disks") {
            empty(&Missing::NothingYet(words::DRIVES_OFF))
        } else {
            empty(&Missing::NotAllowed("drives"))
        };
    }
    html! {
        @if found.is_empty() {
            p { (words::DRIVES_OFF) }
        }
        ul.drive-cards {
            @for (drive, verdict) in found {
                @let (shape, word) = match verdict {
                    Verdict::Failing => (words::SHAPE_PROBLEM, words::DRIVE_FAILING),
                    Verdict::Watch => (words::SHAPE_PROBLEM, words::DRIVE_WATCH),
                    Verdict::Unknown => (words::SHAPE_NONE, words::DRIVE_UNKNOWN),
                    Verdict::Healthy => (words::SHAPE_OK, words::DRIVE_HEALTHY),
                };
                @let rate = reading.disk_io.iter().find(|io| drive.device.ends_with(io.name.as_str()));
                li.drive-card.drive-bad[verdict < Verdict::Unknown] {
                    h3 { span.ring-sign { (shape) } (' ') (word) }
                    p { strong { (drive.model) } (' ') code { (drive.device) } }
                    @if let Some(capacity) = drive.capacity_bytes {
                        p { (words::capacity(capacity)) }
                    }
                    p {
                        (words::DRIVE_TEMP) (' ')
                        @if let Some(heat) = drive.temperature { (words::degrees(heat)) } @else { (words::NOT_KNOWN) }
                    }
                    @if let Some(hours) = drive.power_on_hours { p { (words::DRIVE_HOURS) (' ') (words::years_on(hours)) } }
                    @if let Some(bad) = drives::bad_sectors(drive) {
                        p { (words::DRIVE_BAD) (' ') (words::bad_sectors_line(bad, drives::grown(one.week, drive))) }
                    }
                    @if let Some(wear) = drive.wear_percent { p { (words::DRIVE_WEAR) (' ') (wear) "%" } }
                    @if let Some(spare) = drive.available_spare { p { (words::DRIVE_SPARE) (' ') (spare) "%" } }
                    @if let Some(errors) = drive.media_errors { p { (words::DRIVE_MEDIA) (' ') (errors) } }
                    @if let Some(rate) = rate {
                        p { (words::DRIVE_READ) (' ') (words::speed(rate.read)) (' ') (words::DRIVE_WRITE) (' ') (words::speed(rate.write)) }
                    }
                }
            }
        }
        @if !space.is_empty() {
            h2 { (words::DRIVES_SPACE) }
            (crate::web::pages::machines_shared::disk_meters(reading))
        }
        @if !reading.pools.is_empty() {
            h2 { (words::DRIVES_POOLS) }
            ul { @for pool in &reading.pools { li { (words::pool_line(pool)) } } }
        }
    }
}

fn usage(one: &One<'_>) -> Markup {
    use crate::machines::range::Range;
    let links = html! {
        nav.range-nav aria-label=(words::RANGE_NAV) {
            @for range in Range::WITH_QUARTER {
                @if range == one.range {
                    strong aria-current="true" { (words::range_label(range)) }
                } @else {
                    a href=([tab_address(&one.machine.id, Tab::Usage).as_str(), "&range=", range.key(), "&stat=", one.pick.key()].concat()) { (words::range_label(range)) }
                }
            }
        }
        nav.range-nav aria-label=(words::PICK_NAV) {
            @for (choice, label) in [(crate::machines::Pick::Average, words::PICK_AVERAGE), (crate::machines::Pick::Highest, words::PICK_HIGHEST)] {
                @if choice == one.pick {
                    strong aria-current="true" { (label) }
                } @else {
                    a href=([tab_address(&one.machine.id, Tab::Usage).as_str(), "&range=", one.range.key(), "&stat=", choice.key()].concat()) { (label) }
                }
            }
        }
    };
    if one.range == Range::Quarter {
        let series = |value: &dyn Fn(&Day) -> Option<f64>| -> Vec<(i64, f64)> {
            one.days
                .iter()
                .filter_map(|d| value(d).map(|v| (d.day, v)))
                .collect()
        };
        return html! {
            (links)
            @if one.days.len() < 2 {
                p { (words::USAGE_WAIT) }
            } @else {
                h2 { (words::range_heading(one.range)) }
                (graph(words::GRAPH_CPU, &series(&|d| Some(d.cpu_avg))))
                (graph(words::GRAPH_MEMORY, &series(&|d| Some(d.memory_avg * 100.0))))
                (graph(words::GRAPH_DISK_FULLEST, &series(&|d| Some(d.disk_max * 100.0))))
                @if one.days.iter().any(|d| d.temp_max.is_some()) {
                    (number_graph(words::GRAPH_TEMPERATURE, &series(&|d| d.temp_max), 100.0, words::UNIT_CELSIUS))
                }
            }
        };
    }
    let base = tab_address(&one.machine.id, Tab::Usage);
    let (from, to, base) = crate::web::pages::machines_shared::zoom_attributes(one.readings, &base);
    html! {
        (links)
        (crate::web::pages::machines_shared::window_form(
            crate::web::pages::common::MACHINES_ONE,
            &[(words::PARAM_ID, one.machine.id.as_str()), (words::PARAM_TAB, words::TAB_USAGE_KEY)],
            one.custom,
            one.zone,
        ))
        @if one.readings.len() < 2 {
            p { (words::USAGE_WAIT) }
        } @else {
            @if let Some(custom) = one.custom {
                h2 { (words::custom_heading(&words::stamp(custom.since, one.zone), &words::stamp(custom.until, one.zone))) }
            } @else {
                h2 { (words::range_heading(one.range)) }
            }
            (summary_line(one.readings))
            div.usage-graphs data-from=(from) data-to=(to) data-base=(base) { (graphs_of(one.readings, Group::All)) }
            p.hint { (words::WINDOW_DRAG_NOTE) }
            script src=(crate::web::assets::MACHINE_USAGE_SCRIPT_PATH) defer {}
        }
    }
}

/// The lowest, average and highest processor use over the readings shown.
fn summary_line(readings: &[Reading]) -> Markup {
    let values: Vec<f64> = readings.iter().map(|r| r.cpu).collect();
    let lowest = values.iter().copied().fold(f64::INFINITY, f64::min);
    let highest = values.iter().copied().fold(0.0_f64, f64::max);
    #[allow(clippy::cast_precision_loss)]
    let average = values.iter().sum::<f64>() / values.len().max(1) as f64;
    let memory = readings
        .iter()
        .map(|r| memory_share(r) * 100.0)
        .fold(0.0_f64, f64::max);
    html! {
        p.usage-summary { (words::usage_summary(lowest, average, highest, memory)) }
    }
}

fn network(one: &One<'_>) -> Markup {
    let Some(reading) = one.latest else {
        return empty(&Missing::NothingYet(words::WAITING_FIRST));
    };
    html! {
        @if reading.network.is_empty() {
            p { (words::NETWORK_NONE) }
        } @else {
            ul.network-rates {
                @for rate in &reading.network {
                    li { strong { (rate.name) } (' ') (words::network_line(rate.receive, rate.send)) }
                }
            }
        }
        h2 { (words::NETWORK_CHECKS_HEADING) }
        @if reading.checks.is_empty() {
            p { (words::NETWORK_CHECKS_OFF) }
        } @else {
            ul.network-checks {
                @for check in &reading.checks {
                    li {
                        span.ring-sign { (if check.ok { words::SHAPE_OK } else { words::SHAPE_PROBLEM }) }
                        (' ') strong { (check.name) } (' ')
                        (check.detail) (' ') (words::millis(check.millis))
                        @if !check.ok && check.failures > 0 { (' ') (words::checks_failed(check.failures)) }
                    }
                }
            }
        }
    }
}

fn alerts(one: &One<'_>) -> Markup {
    if one.conditions.is_empty() {
        return html! { p { (words::ALERTS_NONE) } };
    }
    let mut sorted: Vec<&conditions::Condition> = one.conditions.iter().collect();
    sorted.sort_by_key(|c| (c.level != conditions::Level::Critical, c.first_seen));
    html! {
        ul.conditions {
            @for condition in sorted {
                li.notice {
                    strong.notice-label {
                        (if condition.level == conditions::Level::Critical { words::CRITICAL } else { words::WARNING })
                    }
                    (' ') (condition.detail) (' ')
                    small { (words::ALERTS_SINCE) (' ') (words::ago_words(one.now - condition.first_seen)) }
                    (' ') a href=(tab_address(&one.machine.id, tab_of(&condition.kind))) { (tab_of(&condition.kind).name()) }
                }
            }
        }
        p.hint { (words::ALERTS_LIMITS) (' ') a href=([ADMIN_MACHINE, "?id=", one.machine.id.as_str()].concat()) { (words::ALERTS_LINK) } }
    }
}

/// The heading block every tab starts with.
pub fn head(machine: &Machine, state: &str, last_reading: Option<i64>, now: i64) -> Markup {
    html! {
        p.view-choice { a href=(MACHINES) { (words::BACK_TO_MACHINES) } }
        h1 { (machine.name) }
        p data-live="state" {
            (state)
            @if let Some(at) = last_reading { (words::DOT) (words::updated_ago(now - at)) }
        }
        (live_controls())
    }
}

/// Where the script puts Pause and Resume, and the words it uses. Empty
/// without the script.
pub fn live_controls() -> Markup {
    html! {
        div.live-controls data-live-controls
            data-pause=(words::LIVE_PAUSE) data-resume=(words::LIVE_RESUME)
            data-failed=(words::LIVE_FAILED) data-idle=(words::LIVE_IDLE)
            data-every=(words::LIVE_EVERY) data-every-choices=(words::LIVE_EVERY_CHOICES) {}
        script src=(crate::web::assets::MACHINES_LIVE_SCRIPT_PATH) defer {}
    }
}

#[cfg(test)]
#[path = "../machines_tabs_tests.rs"]
mod tests;

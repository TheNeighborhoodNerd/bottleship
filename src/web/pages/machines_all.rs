//! All hosts at once (#519, task 7): a row of Machines, Containers and
//! Usage, and the last two. Containers shows every container on every
//! machine as a tile with search and filters. Usage answers "what is using
//! my machines?": the busiest containers, the busiest times of day and
//! which disks are filling up. Admins only, like the rest of the view;
//! nothing here asks a machine for anything.

use maud::{Markup, html};

use crate::machines::range::Range;
use crate::machines::usage::{self, By};
use crate::machines::{Machine, Reading, words};
use crate::web::pages::common::{MACHINES, MACHINES_ONE};
use crate::web::pages::machines_cards::{self, MachineContainers, has_problem};
use crate::web::pages::machines_shared::{TableBar, table_bar};
use crate::web::pages::machines_tabs::{Tab, tab_address};

/// The parts of the Hosts page that look across all machines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Top {
    Machines,
    Containers,
    Usage,
    /// C2 task 12: shown only when a machine allows `update`.
    Updates,
    /// C3: shown only when some machine shows its Stacks tab.
    Stacks,
    /// Drawn now for what comes later (UI overhaul M2, M3).
    Disks,
    Services,
    Network,
    Logs,
    Hardware,
    Scan,
}

impl Top {
    pub const ALL: [Top; 11] = [
        Top::Machines,
        Top::Containers,
        Top::Stacks,
        Top::Updates,
        Top::Usage,
        Top::Disks,
        Top::Services,
        Top::Network,
        Top::Logs,
        Top::Hardware,
        Top::Scan,
    ];

    /// Not built yet: the tab says so (M3).
    pub fn is_soon(self) -> bool {
        matches!(
            self,
            Top::Disks | Top::Services | Top::Network | Top::Logs | Top::Hardware | Top::Scan
        )
    }

    /// For a tab not built yet: what it will show, and its one way on.
    pub fn soon(self) -> Option<(&'static str, &'static str, &'static str)> {
        use crate::web::pages::common::{ADMIN_MACHINES, ADMIN_NETWORK, ADMIN_NETWORK_MAP};
        match self {
            Top::Disks => Some((
                words::SOON_DISKS_WHAT,
                words::SOON_OPEN_MACHINES,
                ADMIN_MACHINES,
            )),
            Top::Services => Some((
                words::SOON_SERVICES_WHAT,
                words::SOON_OPEN_MACHINES,
                ADMIN_MACHINES,
            )),
            Top::Network => Some((
                words::SOON_NETWORK_WHAT,
                words::SOON_OPEN_NETWORK,
                ADMIN_NETWORK_MAP,
            )),
            Top::Logs => Some((
                words::SOON_LOGS_WHAT,
                words::SOON_OPEN_MACHINES,
                ADMIN_MACHINES,
            )),
            Top::Hardware => Some((
                words::SOON_HARDWARE_WHAT,
                words::SOON_OPEN_RACKS,
                "/admin/network-map?tab=racks",
            )),
            Top::Scan => Some((
                words::SOON_SCAN_WHAT,
                words::SOON_OPEN_NETWORK_SETTINGS,
                ADMIN_NETWORK,
            )),
            _ => None,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Top::Machines => "machines",
            Top::Containers => "containers",
            Top::Usage => "usage",
            Top::Updates => "updates",
            Top::Stacks => "stacks",
            Top::Disks => "disks",
            Top::Services => "services",
            Top::Network => "network",
            Top::Logs => "logs",
            Top::Hardware => "hardware",
            Top::Scan => "scan",
        }
    }

    /// Anything not understood is the Machines tab.
    pub fn from_key(key: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|top| top.key() == key)
            .unwrap_or(Top::Machines)
    }

    pub fn name(self) -> &'static str {
        match self {
            Top::Machines => words::ALL_TAB_MACHINES,
            Top::Containers => words::ALL_TAB_CONTAINERS,
            Top::Usage => words::ALL_TAB_USAGE,
            Top::Updates => words::ALL_TAB_UPDATES,
            Top::Stacks => words::ALL_TAB_STACKS,
            Top::Disks => words::SOON_DISKS,
            Top::Services => words::SOON_SERVICES,
            Top::Network => words::SOON_NETWORK,
            Top::Logs => words::SOON_LOGS,
            Top::Hardware => words::SOON_HARDWARE,
            Top::Scan => words::SOON_SCAN,
        }
    }
}

fn address(top: Top) -> String {
    if top == Top::Machines {
        MACHINES.to_string()
    } else {
        [MACHINES, "?tab=", top.key()].concat()
    }
}

/// The row of tabs, with how many containers there are; Updates only when
/// some machine allows `update`, Stacks only when some machine shows them.
pub fn nav(current: Top, containers: usize, updates: bool, stacks: bool) -> Markup {
    html! {
        nav.machine-tabs aria-label=(words::ALL_TABS_NAV) {
            ul {
                @for top in Top::ALL.into_iter().filter(|top| (updates || *top != Top::Updates) && (stacks || *top != Top::Stacks)) {
                    // Tabs for later come after a divider, quieter (M3).
                    li class=[top.is_soon().then_some("machine-tab-soon")] {
                        @let label = if top == Top::Containers && containers > 0 { words::tab_with_count(top.name(), containers) } else { top.name().to_string() };
                        @if top == current {
                            a href=(address(top)) aria-current="page" { (label) }
                        } @else {
                            a href=(address(top)) { (label) }
                        }
                    }
                }
            }
        }
    }
}

/// A tab drawn now for what comes later (M3): it says it is not set up,
/// what it will show, and offers one way on.
pub fn soon_tab(top: Top) -> Markup {
    html! {
        @if let Some((what, button, href)) = top.soon() {
            div.empty-state.tab-soon {
                p { strong { (words::soon_title(top.name())) } }
                p { (what) }
                p { a.button.button-secondary href=(href) { (button) } }
            }
        }
    }
}

/// Which containers the Containers tab shows.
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

    pub const ALL: [Show; 4] = [Show::All, Show::Running, Show::Stopped, Show::Problems];

    fn label(self) -> &'static str {
        match self {
            Show::All => words::FILTER_ALL,
            Show::Running => words::FILTER_RUNNING,
            Show::Stopped => words::FILTER_STOPPED,
            Show::Problems => words::FILTER_PROBLEMS,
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

/// Whether a container matches what was searched for (its name, its image
/// or its machine's name, ignoring case).
pub fn matches(search: &str, machine: &Machine, container: &ghostship_proto::Container) -> bool {
    let wanted = search.trim().to_lowercase();
    wanted.is_empty()
        || [&container.name, &container.image, &machine.name]
            .iter()
            .any(|text| text.to_lowercase().contains(&wanted))
}

/// Tiles or one row each (a table with columns that sort).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    Tiles,
    Table,
}

/// A column of the containers table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Name,
    Machine,
    State,
    Status,
    Image,
    Ports,
    Cpu,
    /// C6 Task 10 (Dozzle's table): memory, network, disk (writable layer), created.
    Memory,
    Network,
    Disk,
    Created,
}

impl Column {
    const ALL: [Column; 11] = [
        Column::Name,
        Column::Machine,
        Column::State,
        Column::Status,
        Column::Image,
        Column::Ports,
        Column::Cpu,
        Column::Memory,
        Column::Network,
        Column::Disk,
        Column::Created,
    ];

    fn key(self) -> &'static str {
        match self {
            Column::Name => "name",
            Column::Machine => "machine",
            Column::State => "state",
            Column::Status => "status",
            Column::Image => "image",
            Column::Ports => "ports",
            Column::Cpu => "cpu",
            Column::Memory => "memory",
            Column::Network => "network",
            Column::Disk => "disk",
            Column::Created => "created",
        }
    }

    fn heading(self) -> &'static str {
        match self {
            Column::Name => words::CT_NAME,
            Column::Machine => words::CT_MACHINE,
            Column::State => words::CT_STATE,
            Column::Status => words::CT_STATUS,
            Column::Image => words::CT_IMAGE,
            Column::Ports => words::CT_PORTS,
            Column::Cpu => words::CT_CPU,
            Column::Memory => words::CT_MEMORY,
            Column::Network => words::CT_NETWORK,
            Column::Disk => words::CT_DISK,
            Column::Created => words::CT_CREATED,
        }
    }
}

/// How the Containers tab is laid out and in what order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Arrange {
    pub layout: Layout,
    pub column: Column,
    pub descending: bool,
}

impl Arrange {
    /// From the address's `view`, `sort` and `dir`; anything not understood
    /// is the tiles, by name, A to Z.
    pub fn from_query(view: &str, sort: &str, dir: &str) -> Self {
        Self {
            layout: if view == words::CT_VIEW_TABLE_KEY {
                Layout::Table
            } else {
                Layout::Tiles
            },
            column: Column::ALL
                .into_iter()
                .find(|column| column.key() == sort)
                .unwrap_or(Column::Name),
            descending: dir == words::CT_DIR_DOWN_KEY,
        }
    }
}

/// What the table shows beyond each container's own report (C6 Task 10), by
/// (machine id, container name): when it was made (the inventory) and its writable layer (the
/// storage answer, when the machine sends it).
#[derive(Debug, Clone, Default)]
pub struct TableExtra {
    pub created: std::collections::HashMap<(String, String), i64>,
    pub disk: std::collections::HashMap<(String, String), u64>,
}

impl TableExtra {
    fn created(&self, machine: &Machine, name: &str) -> Option<i64> {
        self.created
            .get(&(machine.id.clone(), name.to_owned()))
            .copied()
            .filter(|at| *at > 0)
    }

    fn disk(&self, machine: &Machine, name: &str) -> Option<u64> {
        self.disk
            .get(&(machine.id.clone(), name.to_owned()))
            .copied()
    }
}

/// One row: its machine, the container, its processor share and its live usage (when live).
type Row<'a> = (
    &'a Machine,
    &'a ghostship_proto::Container,
    Option<f32>,
    Option<&'a ghostship_proto::ContainerUsage>,
);

/// A container's live usage from its machine's last reading (none when not live).
fn usage_of<'a>(
    machines: &'a [(Machine, Option<Reading>)],
    live: &dyn Fn(&Machine, Option<&Reading>) -> bool,
    machine: &Machine,
    name: &str,
) -> Option<&'a ghostship_proto::ContainerUsage> {
    let (_, reading) = machines.iter().find(|(m, _)| m.id == machine.id)?;
    let reading = reading.as_ref().filter(|r| live(machine, Some(r)))?;
    reading.container_usage.iter().find(|u| u.name == name)
}

fn rows_of<'a>(
    tiles: &'a [MachineContainers<'a>],
    machines: &'a [(Machine, Option<Reading>)],
    live: &dyn Fn(&Machine, Option<&Reading>) -> bool,
    extra: &TableExtra,
    arrange: Arrange,
) -> Vec<Row<'a>> {
    let mut rows: Vec<Row<'a>> = tiles
        .iter()
        .flat_map(|(machine, list)| {
            list.iter()
                .map(move |(container, cpu)| (*machine, container, *cpu))
        })
        .map(|(machine, container, cpu)| {
            (
                machine,
                container,
                cpu,
                usage_of(machines, live, machine, &container.name),
            )
        })
        .collect();
    sorted(&mut rows, extra, arrange);
    rows
}

fn sorted(rows: &mut [Row<'_>], extra: &TableExtra, arrange: Arrange) {
    rows.sort_by(|a, b| {
        let by = match arrange.column {
            Column::Name => a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase()),
            Column::Machine => a.0.name.to_lowercase().cmp(&b.0.name.to_lowercase()),
            Column::State => a.1.state.cmp(&b.1.state),
            Column::Status => a.1.status.cmp(&b.1.status),
            Column::Image => a.1.image.to_lowercase().cmp(&b.1.image.to_lowercase()),
            Column::Ports => a.1.ports.first().cmp(&b.1.ports.first()),
            Column::Cpu => a.2.unwrap_or(-1.0).total_cmp(&b.2.unwrap_or(-1.0)),
            Column::Memory => a.3.map(|u| u.memory_used).cmp(&b.3.map(|u| u.memory_used)),
            Column::Network => {
                a.3.map(|u| u.receive.saturating_add(u.send))
                    .cmp(&b.3.map(|u| u.receive.saturating_add(u.send)))
            }
            Column::Disk => extra.disk(a.0, &a.1.name).cmp(&extra.disk(b.0, &b.1.name)),
            Column::Created => extra
                .created(a.0, &a.1.name)
                .cmp(&extra.created(b.0, &b.1.name)),
        };
        let by = if arrange.descending { by.reverse() } else { by };
        by.then_with(|| a.1.name.cmp(&b.1.name))
    });
}

/// "210 MB / 1.0 GB" (a limit of 0 means none).
fn memory_of(used: &ghostship_proto::ContainerUsage) -> String {
    words::container_memory(
        used.memory_used,
        (used.memory_limit > 0).then_some(used.memory_limit),
    )
}

/// A row's details, folded under its name (Dozzle's hover card, as a click: works without a
/// pointer): status, image, created, memory, network, disk and links to its tabs.
fn row_details(
    machine: &Machine,
    container: &ghostship_proto::Container,
    used: Option<&ghostship_proto::ContainerUsage>,
    extra: &TableExtra,
    at: i64,
) -> Markup {
    use crate::web::pages::container_page::container_address;
    let named = words::container_name_ok(&container.name);
    html! {
        details.row-details {
            summary { (words::CT_DETAILS) }
            dl {
                dt { (words::CT_STATUS) } dd { (container.status) }
                dt { (words::CT_IMAGE) } dd { code { (container.image) } }
                @if let Some(made) = extra.created(machine, &container.name) {
                    dt { (words::CT_CREATED) } dd { (words::ago_words(at.saturating_sub(made))) }
                }
                @if let Some(used) = used {
                    dt { (words::CT_CPU) } dd { (words::cpu_share(used.cpu_percent)) }
                    dt { (words::CT_MEMORY) } dd { (memory_of(used)) }
                    dt { (words::CT_NETWORK) } dd { (words::ct_network(&words::speed(used.receive), &words::speed(used.send))) }
                }
                @if let Some(bytes) = extra.disk(machine, &container.name) {
                    dt { (words::CT_DISK) } dd { (words::size(i64::try_from(bytes).unwrap_or(i64::MAX))) }
                }
            }
            @if named {
                p.row-links {
                    a href=(container_address(&machine.id, &container.name, Some("logs"))) { (words::CT_LINK_LOGS) }
                    a href=(container_address(&machine.id, &container.name, Some("stats"))) { (words::CT_LINK_STATS) }
                    a href=(container_address(&machine.id, &container.name, Some("details"))) { (words::CT_LINK_DETAILS) }
                }
            }
        }
    }
}

/// The tab's address with what was chosen kept.
fn tab_link(show: Show, search: &str, arrange: Arrange) -> String {
    [
        MACHINES,
        "?tab=containers&show=",
        show.key(),
        "&q=",
        &crate::web::form::percent_encode(search),
        if arrange.layout == Layout::Table {
            "&view="
        } else {
            ""
        },
        if arrange.layout == Layout::Table {
            words::CT_VIEW_TABLE_KEY
        } else {
            ""
        },
        "&sort=",
        arrange.column.key(),
        if arrange.descending { "&dir=" } else { "" },
        if arrange.descending {
            words::CT_DIR_DOWN_KEY
        } else {
            ""
        },
    ]
    .concat()
}

/// The Containers tab.
pub fn containers(
    machines: &[(Machine, Option<Reading>)],
    live: &dyn Fn(&Machine, Option<&Reading>) -> bool,
    show: Show,
    search: &str,
    arrange: Arrange,
    ticked_all: bool,
    extra: &TableExtra,
) -> Markup {
    use crate::web::pages::machines_bulk;
    let at = crate::web::now();
    // C2 task 13: Update in the bar only when a shown machine allows it.
    let with_update = machines
        .iter()
        .any(|(machine, _)| machine.allowed.iter().any(|word| word == "update"));
    let all = machines
        .iter()
        .flat_map(|(machine, _)| machine.containers.iter())
        .count();
    let tiles: Vec<MachineContainers<'_>> = machines
        .iter()
        .map(|(machine, reading)| {
            let live = live(machine, reading.as_ref());
            let list = machine
                .containers
                .iter()
                .filter(|container| show.keeps(container) && matches(search, machine, container))
                .map(|container| {
                    let cpu = reading.as_ref().filter(|_| live).and_then(|r| {
                        r.container_usage
                            .iter()
                            .find(|usage| usage.name == container.name)
                            .map(|usage| usage.cpu_percent)
                    });
                    (container.clone(), cpu)
                })
                .collect();
            (machine, list)
        })
        .collect();
    html! {
        (table_bar(&TableBar {
            action: Some(MACHINES),
            id: "containers",
            search,
            choices: Show::ALL
                .iter()
                .map(|choice| (choice.key(), choice.label()))
                .collect(),
            chosen: show.key(),
            hidden: {
                let mut hidden = vec![("tab", "containers"), ("sort", arrange.column.key())];
                if arrange.layout == Layout::Table { hidden.push(("view", words::CT_VIEW_TABLE_KEY)); }
                if arrange.descending { hidden.push(("dir", words::CT_DIR_DOWN_KEY)); }
                hidden
            },
            button: words::SEARCH_BUTTON.to_string(),
        }))
        nav.container-layouts aria-label=(words::CT_LAYOUT) {
            ul {
                @for (layout, label) in [(Layout::Tiles, words::CT_VIEW_TILES), (Layout::Table, words::CT_VIEW_TABLE)] {
                    li {
                        @if layout == arrange.layout {
                            strong aria-current="true" { (label) }
                        } @else {
                            a href=(tab_link(show, search, Arrange { layout, ..arrange })) { (label) }
                        }
                    }
                }
            }
        }
        @if all == 0 {
            p { (words::CONTAINERS_NONE) }
        } @else if tiles.iter().all(|(_, list)| list.is_empty()) {
            p { (words::NO_MATCH) }
        } @else if arrange.layout == Layout::Table {
            @let rows = rows_of(&tiles, machines, live, extra, arrange);
            // Ghostship may not report a share for any container: then the
            // column would be empty, so it isn't drawn. The same for the others.
            @let with_cpu = rows.iter().any(|row| row.2.is_some());
            @let with_usage = rows.iter().any(|row| row.3.is_some());
            @let with_disk = rows.iter().any(|row| extra.disk(row.0, &row.1.name).is_some());
            @let with_created = rows.iter().any(|row| extra.created(row.0, &row.1.name).is_some());
            @let shown = |column: &Column| match column {
                Column::Cpu => with_cpu,
                Column::Memory | Column::Network => with_usage,
                Column::Disk => with_disk,
                Column::Created => with_created,
                _ => true,
            };
            table.container-table {
                thead {
                    tr {
                        td.pick-cell {}
                        @for column in Column::ALL.into_iter().filter(|column| shown(column)) {
                            th scope="col" aria-sort=(if column != arrange.column { "none" } else if arrange.descending { "descending" } else { "ascending" }) {
                                a href=(tab_link(show, search, Arrange { column, descending: column == arrange.column && !arrange.descending, ..arrange })) { (column.heading()) }
                            }
                        }
                    }
                }
                tbody {
                    @for (machine, container, cpu, used) in &rows {
                        tr.container-problem[has_problem(container)] {
                            td.pick-cell { (machines_bulk::pick_box(machines_bulk::FORM, &machine.id, container, ticked_all)) }
                            th scope="row" {
                                @if words::container_name_ok(&container.name) {
                                    a href=(crate::web::pages::container_page::container_address(&machine.id, &container.name, None)) { (container.name) }
                                } @else {
                                    (container.name)
                                }
                                (row_details(machine, container, *used, extra, at))
                            }
                            td { a href=(tab_address(&machine.id, Tab::Containers)) { (machine.name) } }
                            td {
                                span class=(words::state_pill_class(words::state_pill_look(&container.state, &container.status, container.health.as_deref()))) {
                                    (words::state_pill_words(&container.state, &container.status, container.health.as_deref()))
                                }
                            }
                            td { (container.status) }
                            td.image title=(container.image) { (container.image) }
                            td.ports title=(words::ports_list(&container.ports)) { @for port in &container.ports { (words::port_short(port)) br; } }
                            @if with_cpu { td.number { (cpu.map_or_else(String::new, words::cpu_share)) } }
                            @if with_usage {
                                td.number { (used.map_or_else(String::new, memory_of)) }
                                td.number { (used.map_or_else(String::new, |u| words::ct_network(&words::speed(u.receive), &words::speed(u.send)))) }
                            }
                            @if with_disk {
                                td.number { (extra.disk(machine, &container.name).map_or_else(String::new, |bytes| words::size(i64::try_from(bytes).unwrap_or(i64::MAX)))) }
                            }
                            @if with_created {
                                td.number { (extra.created(machine, &container.name).map_or_else(String::new, |made| words::ago_words(at.saturating_sub(made)))) }
                            }
                        }
                    }
                }
            }
            p.table-count { (words::ct_count(rows.len(), all)) }
            (machines_bulk::bar(&machines_bulk::with_all(&tab_link(show, search, arrange)), with_update, "containers"))
        } @else {
            (machines_cards::container_tiles(&tiles, 12))
        }
    }
}

/// What the Usage tab needs.
pub struct UsageData<'a> {
    pub machines: &'a [Machine],
    pub chosen: Option<&'a str>,
    pub range: Range,
    pub by: By,
    pub top: &'a [usage::Top],
    /// Hour of day (0 to 23): the processor's average over the week.
    pub times: &'a [Option<f64>],
    /// Each machine, with its fullest disk's share on each of the last days.
    pub filling: &'a [(String, Vec<(i64, f64)>)],
}

/// The hour of the day (in `zone`) each reading was taken in, averaged.
pub fn hour_of_day(readings: &[Reading], zone: &jiff::tz::TimeZone) -> Vec<Option<f64>> {
    let mut sums = [(0.0_f64, 0u32); 24];
    for reading in readings {
        let Ok(moment) = jiff::Timestamp::from_second(reading.at) else {
            continue;
        };
        let hour = usize::try_from(moment.to_zoned(zone.clone()).hour())
            .unwrap_or(0)
            .min(23);
        sums[hour].0 += reading.cpu;
        sums[hour].1 += 1;
    }
    sums.iter()
        .map(|(sum, count)| (*count > 0).then(|| sum / f64::from(*count)))
        .collect()
}

/// The start of the busiest three hours in a row (wrapping past midnight),
/// or `None` with fewer than six hours of the day known.
pub fn busiest_window(times: &[Option<f64>]) -> Option<u32> {
    if times.iter().flatten().count() < 6 {
        return None;
    }
    (0..24u32)
        .filter_map(|start| {
            let hours: Vec<f64> = (0..3)
                .filter_map(|step| times.get(((start + step) % 24) as usize).copied().flatten())
                .collect();
            (hours.len() == 3).then(|| (start, hours.iter().sum::<f64>()))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(start, _)| start)
}

/// The Usage tab.
pub fn usage_tab(data: &UsageData<'_>) -> Markup {
    let chosen = data.chosen.unwrap_or("");
    let ranges = [Range::Day, Range::Week, Range::Quarter];
    let link = |range: Range, by: By| {
        [
            MACHINES,
            "?tab=usage&range=",
            range.key(),
            "&by=",
            by.key(),
            "&id=",
            &crate::web::form::percent_encode(chosen),
        ]
        .concat()
    };
    let widest = data
        .top
        .iter()
        .map(|row| row.average)
        .fold(0.0_f64, f64::max);
    html! {
        form method="get" action=(MACHINES) {
            input type="hidden" name="tab" value="usage";
            input type="hidden" name="range" value=(data.range.key());
            input type="hidden" name="by" value=(data.by.key());
            label for="usage-all-machine" { (words::MACHINE_PICK) } (' ')
            select #usage-all-machine name="id" {
                option value="" selected[data.chosen.is_none()] { (words::ALL_MACHINES) }
                @for machine in data.machines {
                    option value=(machine.id) selected[data.chosen == Some(machine.id.as_str())] { (machine.name) }
                }
            }
            (' ') button.button type="submit" { (words::SHOW_BUTTON) }
        }
        nav.range-nav aria-label=(words::RANGE_NAV) {
            @for range in ranges {
                @if range == data.range {
                    strong aria-current="true" { (words::range_label(range)) }
                } @else {
                    a href=(link(range, data.by)) { (words::range_label(range)) }
                }
            }
        }
        h2 { (words::BUSIEST_HEADING) }
        nav.range-nav aria-label=(words::BY_LABEL) {
            @for (by, label) in [(By::Cpu, words::BY_CPU), (By::Memory, words::BY_MEMORY), (By::Network, words::BY_NETWORK)] {
                @if by == data.by {
                    strong aria-current="true" { (label) }
                } @else {
                    a href=(link(data.range, by)) { (label) }
                }
            }
        }
        @if data.top.is_empty() {
            p { (words::NO_HISTORY_YET) }
        } @else {
            ul.busiest-bars {
                @for row in data.top {
                    li {
                        span.busiest-name { strong { (row.name) } (' ') small { (row.machine) } }
                        span.busiest-bar { span class=(words::bar_width(if widest > 0.0 { row.average / widest * 100.0 } else { 0.0 })) {} }
                        span.busiest-value { (words::top_value(data.by.key(), row.average)) }
                    }
                }
            }
        }
        div.overview-columns {
            section {
                h2 { (words::TIMES_HEADING) }
                @if let Some(start) = busiest_window(data.times) {
                    p { (words::busy_window(start)) }
                    (machines_cards::busy_strip(data.times))
                } @else {
                    p { (words::TIMES_WAIT) }
                }
            }
            section {
                h2 { (words::FILLING_HEADING) }
                @if data.filling.iter().all(|(_, days)| days.len() < 3) {
                    p { (words::FILLING_WAIT) }
                } @else {
                    ul.filling {
                        @for (name, days) in data.filling {
                            @if days.len() >= 3 {
                                li { strong { (name) } (' ') (usage::days_until_full(days).map_or(words::FILLING_NONE.to_string(), words::full_in)) }
                            }
                        }
                    }
                }
            }
        }
        @if let Some(id) = data.chosen {
            p { a href=(tab_address(id, Tab::Usage)) { (words::GRAPHS_LINK) } }
        } @else if let Some(first) = data.machines.first() {
            p { a href=([MACHINES_ONE, "?id=", first.id.as_str(), "&tab=usage"].concat()) { (words::GRAPHS_LINK) } }
        }
        p { a href=(crate::web::pages::common::MACHINES_USAGE) { (words::USAGE_GRAPHS_PAGE) } }
    }
}

#[cfg(test)]
#[path = "../machines_all_tests.rs"]
mod tests;

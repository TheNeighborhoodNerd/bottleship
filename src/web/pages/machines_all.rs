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
use crate::web::pages::common::{CONTAINERS_CHANGES, MACHINES, MACHINES_ONE};
use crate::web::pages::machines_cards::{self, MachineContainers, has_problem};
use crate::web::pages::machines_tabs::{Tab, tab_address};
use crate::web::pieces::chips::State;

/// The parts of the Hosts page that look across all machines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Top {
    Machines,
    /// Drawn now for what comes later (UI overhaul M2, M3).
    Services,
    /// C2 task 12: shown only when a machine allows `update`.
    Updates,
    Usage,
    Disks,
    /// Every host's containers: the Containers section's list.
    Containers,
}

impl Top {
    pub const ALL: [Top; 6] = [
        Top::Machines,
        Top::Services,
        Top::Updates,
        Top::Usage,
        Top::Disks,
        Top::Containers,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Top::Machines => "machines",
            Top::Usage => "usage",
            Top::Updates => "updates",
            Top::Disks => "disks",
            Top::Services => "services",
            // Not "containers": that old address moved to Containers.
            Top::Containers => "allcontainers",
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
            Top::Usage => words::ALL_TAB_USAGE,
            Top::Updates => words::ALL_TAB_UPDATES,
            Top::Disks => words::ALL_TAB_DISKS,
            Top::Services => words::ALL_TAB_SERVICES,
            Top::Containers => words::SECTION_TITLE,
        }
    }
}

/// Where an old Hosts tab lives now (five-item menu, 2026-12-17):
/// Containers, Stacks and Logs under Containers; the network, its hardware
/// map and scan under Network. `keep` is the list's own address values
/// (search, filter, view, sort), carried to Containers and its Stacks.
pub fn moved(key: &str, keep: &[(&str, String)]) -> Option<String> {
    use crate::web::pages::common::CONTAINERS;
    let kept: String = keep
        .iter()
        .filter(|(_, value)| !value.is_empty())
        .map(|(name, value)| ["&", name, "=", &crate::web::form::percent_encode(value)].concat())
        .collect();
    match key {
        // "allcontainers" was the Hosts page's own copy of the list.
        "containers" | "allcontainers" => Some([CONTAINERS, "?part=containers", &kept].concat()),
        "stacks" => Some([CONTAINERS, "?part=stacks", &kept].concat()),
        "logs" => Some([CONTAINERS, "?part=logs"].concat()),
        "network" => Some("/admin/network-map?tab=clients".to_string()),
        "scan" => Some("/admin/network-map?tab=scan".to_string()),
        "hardware" => Some("/admin/network-map?tab=diagram".to_string()),
        _ => None,
    }
}

fn address(top: Top) -> String {
    match top {
        Top::Machines => MACHINES.to_string(),
        // The tab leads to the Containers section itself.
        Top::Containers => [crate::web::pages::common::CONTAINERS, "?part=containers"].concat(),
        _ => [MACHINES, "?tab=", top.key()].concat(),
    }
}

/// The row of tabs; Updates only when some machine allows `update`.
pub fn nav(current: Top, updates: bool) -> Markup {
    html! {
        nav.machine-tabs aria-label=(words::ALL_TABS_NAV) {
            ul {
                @for top in Top::ALL.into_iter().filter(|top| updates || *top != Top::Updates) {
                    li {
                        @if top == current {
                            a href=(address(top)) aria-current="page" { (top.name()) }
                        } @else {
                            a href=(address(top)) { (top.name()) }
                        }
                    }
                }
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
    /// A newer image is waiting: the "Needs update" button, not the menu.
    Updates,
    /// A newer image that can't be used from here, or one pinned image.
    Cant,
}

impl Show {
    pub fn from_key(key: &str) -> Self {
        match key {
            "running" => Show::Running,
            "stopped" => Show::Stopped,
            "problems" => Show::Problems,
            "updates" => Show::Updates,
            "cant" => Show::Cant,
            _ => Show::All,
        }
    }

    pub const ALL: [Show; 5] = [
        Show::All,
        Show::Running,
        Show::Stopped,
        Show::Problems,
        Show::Cant,
    ];

    fn label(self) -> &'static str {
        match self {
            Show::All => words::FILTER_ALL,
            Show::Running => words::FILTER_RUNNING,
            Show::Stopped => words::FILTER_STOPPED,
            Show::Problems => words::FILTER_PROBLEMS,
            Show::Updates => words::CT_NEEDS_UPDATE,
            Show::Cant => words::FILTER_CANT_UPDATE,
        }
    }

    fn key(self) -> &'static str {
        match self {
            Show::All => "all",
            Show::Running => "running",
            Show::Stopped => "stopped",
            Show::Problems => "problems",
            Show::Updates => "updates",
            Show::Cant => "cant",
        }
    }

    fn keeps(self, container: &ghostship_proto::Container) -> bool {
        match self {
            Show::All => true,
            Show::Running => container.state == words::TILE_RUNNING && !has_problem(container),
            Show::Stopped => container.state != words::TILE_RUNNING && !has_problem(container),
            Show::Problems => has_problem(container),
            // Asked of the update reports: see [`Show::lists`].
            Show::Updates | Show::Cant => false,
        }
    }

    /// Whether the list shows this container.
    fn lists(
        self,
        machine: &Machine,
        container: &ghostship_proto::Container,
        extra: &TableExtra,
    ) -> bool {
        match self {
            Show::Updates => extra.newer(machine, &container.name),
            Show::Cant => extra
                .held
                .contains_key(&(machine.id.clone(), container.name.clone())),
            _ => self.keeps(container),
        }
    }
}

/// Whether a container matches what was searched for (its name, its image,
/// its stack, its pod or its machine's name, ignoring case).
pub fn matches(
    search: &str,
    machine: &Machine,
    container: &ghostship_proto::Container,
    stack: Option<&str>,
) -> bool {
    let wanted = search.trim().to_lowercase();
    wanted.is_empty()
        || [
            container.name.as_str(),
            &container.image,
            &machine.name,
            stack.unwrap_or_default(),
            container.pod.as_deref().unwrap_or_default(),
        ]
        .iter()
        .any(|text| text.to_lowercase().contains(&wanted))
}

/// A container's disk speed (read, written), when its Ghostship reported one.
fn disk_speed(usage: &ghostship_proto::ContainerUsage) -> Option<(u64, u64)> {
    match (usage.disk_read, usage.disk_write) {
        (None, None) => None,
        (read, write) => Some((read.unwrap_or(0), write.unwrap_or(0))),
    }
}

/// A column of the containers table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Name,
    Machine,
    State,
    /// Icon links to the container's pages; not a column that sorts.
    Quick,
    /// Its compose project (the inventory's).
    Stack,
    Image,
    Ports,
    Ip,
    Created,
    Status,
    Cpu,
    Memory,
    Network,
    /// Bytes read and written a second (the 15 second reading).
    DiskSpeed,
    Disk,
}

impl Column {
    const ALL: [Column; 15] = [
        Column::Name,
        Column::Machine,
        Column::State,
        Column::Quick,
        Column::Stack,
        Column::Image,
        Column::Ports,
        Column::Ip,
        Column::Created,
        Column::Status,
        Column::Cpu,
        Column::Memory,
        Column::Network,
        Column::DiskSpeed,
        Column::Disk,
    ];

    fn key(self) -> &'static str {
        match self {
            Column::Name => "name",
            Column::Machine => "machine",
            Column::State => "state",
            Column::Quick => "quick",
            Column::Stack => "stack",
            Column::Image => "image",
            Column::Ports => "ports",
            Column::Ip => "ip",
            Column::Created => "created",
            Column::Status => "status",
            Column::Cpu => "cpu",
            Column::Memory => "memory",
            Column::Network => "network",
            Column::DiskSpeed => "disk-speed",
            Column::Disk => "disk",
        }
    }

    fn heading(self) -> &'static str {
        match self {
            Column::Name => words::CT_NAME,
            Column::Machine => words::CT_MACHINE,
            Column::State => words::CT_STATE,
            Column::Quick => words::CT_QUICK,
            Column::Stack => words::CT_STACK,
            Column::Image => words::CT_IMAGE,
            Column::Ports => words::CT_PORTS,
            Column::Ip => words::CT_IP,
            Column::Created => words::CT_CREATED,
            Column::Status => words::CT_STATUS,
            Column::Cpu => words::CT_CPU,
            Column::Memory => words::CT_MEMORY,
            Column::Network => words::CT_NETWORK,
            Column::DiskSpeed => words::CT_DISK_SPEED,
            Column::Disk => words::CT_DISK,
        }
    }
}

/// In what order the containers are listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Arrange {
    pub column: Column,
    pub descending: bool,
}

impl Arrange {
    /// From the address's `sort` and `dir`; anything not understood is by
    /// name, A to Z.
    pub fn from_query(sort: &str, dir: &str) -> Self {
        Self {
            column: Column::ALL
                .into_iter()
                .find(|column| column.key() == sort && *column != Column::Quick)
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
    pub stack: std::collections::HashMap<(String, String), String>,
    pub ip: std::collections::HashMap<(String, String), String>,
    /// The containers with a newer image waiting, as the Updates tab has them.
    pub newer: std::collections::HashSet<(String, String)>,
    /// Why a container can't be updated from here.
    pub held: std::collections::HashMap<(String, String), String>,
    /// Those with nothing against them but their host not being connected:
    /// no update is offered now, and "Can't be updated" leaves them out.
    pub away: std::collections::HashSet<(String, String)>,
    /// The named volumes of a container with a newer image waiting.
    pub volumes: std::collections::HashMap<(String, String), String>,
    /// Whether rows say the two above, on a line of their own.
    pub notes: bool,
    /// Whether the quick links may open a published port: the link names the
    /// host's address, so it is for a two-step session only.
    pub open_ports: bool,
    /// "What is changing" with the way back to this list; empty: the plain one.
    pub changes: String,
}

impl TableExtra {
    fn created(&self, machine: &Machine, name: &str) -> Option<i64> {
        self.created
            .get(&(machine.id.clone(), name.to_owned()))
            .copied()
            .filter(|at| *at > 0)
    }

    fn stack(&self, machine: &Machine, name: &str) -> Option<&str> {
        self.stack
            .get(&(machine.id.clone(), name.to_owned()))
            .map(String::as_str)
    }

    fn newer(&self, machine: &Machine, name: &str) -> bool {
        self.newer.contains(&(machine.id.clone(), name.to_owned()))
    }

    fn ip(&self, machine: &Machine, name: &str) -> Option<&str> {
        self.ip
            .get(&(machine.id.clone(), name.to_owned()))
            .map(String::as_str)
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

/// Where a container's state comes in the list: what needs a look first, and
/// the same word together. By the chip's own word, so an unhealthy container
/// is not lost among the running ones.
fn state_order(container: &ghostship_proto::Container) -> (u8, &'static str) {
    let (state, word) = machines_cards::container_state(container);
    (state_place(state), word)
}

fn state_place(state: State) -> u8 {
    match state {
        State::Problem => 0,
        State::Warning => 1,
        State::Paused => 2,
        State::Stopped => 3,
        State::Unknown => 4,
        State::Good => 5,
    }
}

fn sorted(rows: &mut [Row<'_>], extra: &TableExtra, arrange: Arrange) {
    rows.sort_by(|a, b| {
        // Rows with nothing in the sorted column go last, either way round,
        // so the first page shows the values.
        let empty = |row: &Row<'_>| match arrange.column {
            Column::Stack => extra.stack(row.0, &row.1.name).is_none(),
            Column::Ports => row.1.ports.is_empty(),
            Column::Ip => extra.ip(row.0, &row.1.name).is_none(),
            Column::Cpu => row.2.is_none(),
            Column::Memory | Column::Network => row.3.is_none(),
            Column::DiskSpeed => row.3.and_then(disk_speed).is_none(),
            Column::Disk => extra.disk(row.0, &row.1.name).is_none(),
            Column::Created => extra.created(row.0, &row.1.name).is_none(),
            _ => false,
        };
        match (empty(a), empty(b)) {
            (true, false) => return std::cmp::Ordering::Greater,
            (false, true) => return std::cmp::Ordering::Less,
            _ => {}
        }
        let by = match arrange.column {
            Column::Name | Column::Quick => a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase()),
            Column::Ip => extra.ip(a.0, &a.1.name).cmp(&extra.ip(b.0, &b.1.name)),
            Column::Machine => a.0.name.to_lowercase().cmp(&b.0.name.to_lowercase()),
            Column::Stack => extra
                .stack(a.0, &a.1.name)
                .cmp(&extra.stack(b.0, &b.1.name)),
            Column::State => state_order(a.1).cmp(&state_order(b.1)),
            Column::Status => a.1.status.cmp(&b.1.status),
            Column::Image => a.1.image.to_lowercase().cmp(&b.1.image.to_lowercase()),
            Column::Ports => a.1.ports.first().cmp(&b.1.ports.first()),
            Column::Cpu => a.2.unwrap_or(-1.0).total_cmp(&b.2.unwrap_or(-1.0)),
            Column::Memory => a.3.map(|u| u.memory_used).cmp(&b.3.map(|u| u.memory_used)),
            Column::Network => {
                let traffic = |one: &Option<&ghostship_proto::ContainerUsage>| {
                    one.filter(|u| !u.network_missing)
                        .map(|u| u.receive.saturating_add(u.send))
                };
                traffic(&a.3).cmp(&traffic(&b.3))
            }
            Column::DiskSpeed => {
                let busy = |one: &Option<&ghostship_proto::ContainerUsage>| {
                    one.and_then(disk_speed)
                        .map(|(read, write)| read.saturating_add(write))
                };
                busy(&a.3).cmp(&busy(&b.3))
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

/// One entry of the list: a container by itself, or a pod with those of its
/// containers that are listed.
struct Item<'a> {
    pod: Option<&'a str>,
    rows: Vec<Row<'a>>,
}

impl Item<'_> {
    fn name(&self) -> &str {
        self.pod
            .or_else(|| self.rows.first().map(|row| row.1.name.as_str()))
            .unwrap_or_default()
    }

    /// The state it is sorted by: a pod's is the worst inside it.
    fn state(&self) -> (u8, &'static str) {
        self.rows
            .iter()
            .map(|row| state_order(row.1))
            .min()
            .unwrap_or((u8::MAX, ""))
    }
}

/// The sorted rows with each pod's containers together. A pod is sorted by
/// its own name and by the worst state inside it; in every other column it
/// stands where the first of its containers does.
fn items_of<'a>(rows: &[Row<'a>], arrange: Arrange) -> Vec<Item<'a>> {
    let mut items: Vec<Item<'a>> = Vec::new();
    let mut at: std::collections::HashMap<(&str, &str), usize> = std::collections::HashMap::new();
    for row in rows {
        let pod = row.1.pod.as_deref();
        if let Some(pod) = pod {
            if let Some(item) = at
                .get(&(row.0.id.as_str(), pod))
                .and_then(|place| items.get_mut(*place))
            {
                item.rows.push(*row);
                continue;
            }
            at.insert((row.0.id.as_str(), pod), items.len());
        }
        items.push(Item {
            pod,
            rows: vec![*row],
        });
    }
    let by_name =
        |a: &Item<'_>, b: &Item<'_>| a.name().to_lowercase().cmp(&b.name().to_lowercase());
    let turned = |by: std::cmp::Ordering| if arrange.descending { by.reverse() } else { by };
    match arrange.column {
        Column::Name | Column::Quick => items.sort_by(|a, b| turned(by_name(a, b))),
        Column::State => {
            items.sort_by(|a, b| turned(a.state().cmp(&b.state())).then_with(|| by_name(a, b)));
        }
        _ => {}
    }
    items
}

/// The entries of one page, and its pager's numbers: a page takes whole
/// entries until it holds the rows a page asks for, so a pod is never cut in
/// two and a page may run over. `lengths` are how many containers each holds.
struct Cut {
    items: std::ops::Range<usize>,
    /// The containers shown, counted from 1.
    first: usize,
    last: usize,
    page: crate::web::pieces::list::Page,
}

fn cut(lengths: &[usize], view: &crate::web::pieces::list::View) -> Cut {
    // Where each page starts: the entry, and the containers before it.
    let mut starts = vec![(0, 0)];
    let (mut held, mut before) = (0, 0);
    for (at, length) in lengths.iter().enumerate() {
        if held >= view.size.max(1) {
            starts.push((at, before));
            held = 0;
        }
        held += length;
        before += length;
    }
    let page = view.page.clamp(1, starts.len());
    let (from, skipped) = starts.get(page - 1).copied().unwrap_or((0, 0));
    let (to, last) = starts.get(page).copied().unwrap_or((lengths.len(), before));
    Cut {
        items: from..to,
        first: skipped + 1,
        last,
        page: crate::web::pieces::list::Page {
            page,
            pages: starts.len(),
            total: before,
            size: view.size,
        },
    }
}

/// "210 MB / 1.0 GB" (a limit of 0 means none).
fn memory_of(used: &ghostship_proto::ContainerUsage) -> String {
    words::container_memory(
        used.memory_used,
        (used.memory_limit > 0).then_some(used.memory_limit),
    )
}

/// Where the containers table is drawn: the Containers section, with its
/// host filter.
#[derive(Debug, Clone, Copy)]
pub struct Place<'a> {
    pub path: &'static str,
    /// The address's own field naming this table (`part`).
    pub field: &'static str,
    /// The one host shown, if a host was picked.
    pub host: Option<&'a str>,
    /// Where bulk changes send you back: this list's own address (see
    /// `machines_bulk`).
    pub back: &'a str,
    /// The shared list's place (page, rows a page, shown columns), read from
    /// the address.
    pub view: &'a crate::web::pieces::list::View,
}

/// The tab's address with what was chosen kept.
fn tab_link(place: Place<'_>, show: Show, search: &str, arrange: Arrange) -> String {
    let host = place
        .host
        .map(|host| ["&host=", &crate::web::form::percent_encode(host)].concat())
        .unwrap_or_default();
    [
        place.path,
        "?",
        place.field,
        "=containers",
        &host,
        "&show=",
        show.key(),
        "&q=",
        &crate::web::form::percent_encode(search),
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

/// The columns shown until the person picks their own (Name and the quick
/// links are always shown; the host only when every host is listed).
const OWN_COLUMNS: [&str; 7] = [
    "machine", "state", "stack", "image", "ports", "ip", "created",
];

/// The shared list's view of this table: its own address (without search,
/// sort or page, which the view adds), the order, page and columns.
fn list_view(
    place: Place<'_>,
    show: Show,
    search: &str,
    arrange: Arrange,
) -> crate::web::pieces::list::View {
    let mut base = [
        place.path,
        "?",
        place.field,
        "=containers&show=",
        show.key(),
    ]
    .concat();
    if let Some(host) = place.host {
        base.push_str("&host=");
        base.push_str(&crate::web::form::percent_encode(host));
    }
    crate::web::pieces::list::View {
        base,
        search: search.to_string(),
        sort: Some((arrange.column.key().to_string(), !arrange.descending)),
        page: place.view.page,
        size: place.view.size,
        usual: place.view.usual,
        cols: place.view.cols.clone(),
    }
}

/// The state filter: a menu of links with their counts.
fn state_menu(
    place: Place<'_>,
    machines: &[(Machine, Option<Reading>)],
    extra: &TableExtra,
    show: Show,
    search: &str,
    arrange: Arrange,
) -> Markup {
    // The same match as the rows, stack included.
    let count = |choice: Show| {
        machines
            .iter()
            .flat_map(|(machine, _)| machine.containers.iter().map(move |c| (machine, c)))
            .filter(|(machine, c)| {
                choice.lists(machine, c, extra)
                    && matches(search, machine, c, extra.stack(machine, &c.name))
            })
            .count()
    };
    html! {
        details.ct-drop name="ct-head-menu" {
            summary.ct-btn { (words::ct_state_filter(show.label())) }
            ul {
                @for choice in Show::ALL.into_iter().filter(|choice| *choice != Show::Cant || show == Show::Cant || count(Show::Cant) > 0) {
                    li {
                        a href=(tab_link(place, choice, search, arrange)) aria-current=[(choice == show).then_some("true")] {
                            (choice.label()) span.muted { (count(choice)) }
                        }
                    }
                }
            }
        }
    }
}

/// "Needs update" and "Update all", in the row with the page's pause button.
/// "Needs update" stays while a host shown allows updates, also at nothing
/// waiting: the last check, the window and Check now are behind it.
pub fn update_buttons(
    place: Place<'_>,
    machines: &[(Machine, Option<Reading>)],
    extra: &TableExtra,
    show: Show,
    search: &str,
    arrange: Arrange,
) -> Markup {
    let newer: Vec<(&Machine, &ghostship_proto::Container)> = machines
        .iter()
        .flat_map(|(machine, _)| machine.containers.iter().map(move |c| (machine, c)))
        .filter(|(machine, c)| extra.newer(machine, &c.name))
        .collect();
    let count = newer.len();
    // "Update all" only where there is something it can do.
    let any_can = newer.iter().any(|(machine, c)| {
        let key = (machine.id.clone(), c.name.clone());
        !extra.held.contains_key(&key) && !extra.away.contains(&key)
    });
    let on = show == Show::Updates;
    let updatable = machines
        .iter()
        .any(|(machine, _)| machine.paired && machine.allowed.iter().any(|word| word == "update"));
    let other = if on { Show::All } else { Show::Updates };
    let changes = crate::web::pages::machines_changes::address(place.host, place.back);
    html! {
        div.ct-updates data-live="update-buttons" {
            @if count > 0 || on || updatable {
                a.button.button-secondary.ct-needs-update href=(tab_link(place, other, search, arrange))
                    aria-current=[on.then_some("true")] {
                    (words::CT_NEEDS_UPDATE) span.ct-count { (count) }
                }
            }
            @if any_can {
                a.button.button-secondary href=(changes) { (words::CT_UPDATE_ALL) }
            }
        }
    }
}

/// The containers: a panel whose head holds the search, the state filter,
/// the actions for ticked rows and the columns, over a table of one line each.
#[allow(clippy::too_many_arguments)]
pub fn containers(
    place: Place<'_>,
    machines: &[(Machine, Option<Reading>)],
    live: &dyn Fn(&Machine, Option<&Reading>) -> bool,
    show: Show,
    search: &str,
    arrange: Arrange,
    ticked_all: bool,
    extra: &TableExtra,
    add: Markup,
) -> Markup {
    use crate::web::pages::machines_bulk;
    use crate::web::pieces::list;
    let at = crate::web::now();
    // C2 task 13: Update in the bar only when a shown machine allows it.
    let with_update = machines
        .iter()
        .any(|(machine, _)| machine.allowed.iter().any(|word| word == "update"));
    let all = machines
        .iter()
        .flat_map(|(machine, _)| machine.containers.iter())
        .count();
    let shown: Vec<MachineContainers<'_>> = machines
        .iter()
        .map(|(machine, reading)| {
            let live = live(machine, reading.as_ref());
            let listed = machine
                .containers
                .iter()
                .filter(|container| {
                    show.lists(machine, container, extra)
                        && matches(
                            search,
                            machine,
                            container,
                            extra.stack(machine, &container.name),
                        )
                })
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
            (machine, listed)
        })
        .collect();
    let every_row = rows_of(&shown, machines, live, extra, arrange);
    let view = list_view(place, show, search, arrange);
    let picked = view.shown(&OWN_COLUMNS);
    let items = items_of(&every_row, arrange);
    let lengths: Vec<usize> = items.iter().map(|item| item.rows.len()).collect();
    let cut = cut(&lengths, &view);
    let narrowed = !search.trim().is_empty() || show != Show::All;
    // Drawn when the person didn't hide it; the host only when rows can come
    // from more than one. The sorted column stays, so its head can turn round.
    let on = |column: Column| match column {
        Column::Name | Column::Quick => true,
        Column::Machine if place.host.is_some() || machines.len() < 2 => false,
        _ => column == arrange.column || picked.contains(&column.key()),
    };
    let columns: Vec<list::Column<'_>> = Column::ALL
        .into_iter()
        .map(|column| list::Column {
            key: column.key(),
            label: column.heading(),
            fixed: matches!(column, Column::Name | Column::Quick),
        })
        .collect();
    let mut keep = vec![
        (place.field, "containers".to_string()),
        ("show", show.key().to_string()),
    ];
    if let Some(host) = place.host {
        keep.push(("host", host.to_string()));
    }
    html! {
        (machines_cards::read_problems(machines.iter().map(|(machine, _)| machine)))
        section.ct-box {
            div.ct-boxhead {
                h2 { (words::ALL_TAB_CONTAINERS) span.muted { (every_row.len()) } }
                (list::search_form(&view, &list::Search { label: words::SEARCH_BUTTON, keep }))
                (state_menu(place, machines, extra, show, search, arrange))
                span.ct-spacer {}
                (machines_bulk::head_actions(with_update, extra.notes, place.back))
                (add)
                (list::columns_menu(&view, &columns, &OWN_COLUMNS))
            }
            @if all == 0 {
                p.ct-empty { (words::CONTAINERS_NONE) }
            } @else if every_row.is_empty() {
                p.ct-empty { (words::NO_MATCH) }
            } @else {
                div.ct-scroll {
                    table.container-table.ct-list.ct-rows {
                        thead {
                            tr {
                                td.pick-cell {
                                    input type="checkbox" data-pick-all aria-label=(words::BULK_SELECT_ALL);
                                }
                                @for column in Column::ALL.into_iter().filter(|column| on(*column)) {
                                    @if column == Column::Quick {
                                        th scope="col" { (column.heading()) }
                                    } @else {
                                        (list::sort_head(&view, column.key(), column.heading()))
                                    }
                                }
                            }
                        }
                        tbody {
                            @for item in items.get(cut.items.clone()).unwrap_or_default() {
                                @if let Some(pod) = item.pod {
                                    (pod_rows(pod, &item.rows, &on, search, narrowed, ticked_all, extra, at))
                                } @else {
                                    @for row in &item.rows {
                                        (container_row(row, &on, None, search, ticked_all, extra, at))
                                    }
                                }
                            }
                        }
                    }
                }
                div.ct-foot {
                    a.ct-all href=(machines_bulk::with_all(&tab_link(place, show, search, arrange))) { (words::BULK_SELECT_ALL) }
                    (list::pager_of(&view, &cut.page, cut.first, cut.last))
                }
            }
        }
    }
}

/// What a pod's containers share with their pod's row.
struct Inside<'a> {
    /// The pod's key, the same on its button and its containers' rows.
    key: &'a str,
    last: bool,
    shut: bool,
}

/// One container's row: by itself, or inside a pod.
fn container_row(
    (machine, container, cpu, used): &Row<'_>,
    on: &dyn Fn(Column) -> bool,
    inside: Option<&Inside<'_>>,
    search: &str,
    ticked: bool,
    extra: &TableExtra,
    at: i64,
) -> Markup {
    use crate::web::pages::machines_bulk;
    html! {
        tr.container-problem[has_problem(container)]
            .pod-in[inside.is_some()]
            .pod-last[inside.is_some_and(|pod| pod.last)]
            .pod-shut[inside.is_some_and(|pod| pod.shut)]
            data-in-pod=[inside.map(|pod| pod.key)] {
            td.pick-cell { (machines_bulk::pick_box(machines_bulk::FORM, &machine.id, container, ticked)) }
            th.ct-name scope="row" title=(container.name) {
                @if words::container_name_ok(&container.name) {
                    a href=(crate::web::pages::container_page::container_address(&machine.id, &container.name, None)) { (marked(&container.name, search)) }
                } @else {
                    (marked(&container.name, search))
                }
            }
            @for column in Column::ALL.into_iter().skip(1).filter(|column| on(*column)) {
                // One network for the whole pod: its row says these once.
                @if inside.is_some() && matches!(column, Column::Ports | Column::Ip) {
                    td {}
                } @else {
                    (cell(column, machine, container, *cpu, *used, extra, at))
                }
            }
        }
        (note_row(machine, &container.name, on, inside, extra))
    }
}

/// Under a row, where updates are looked at: what a newer image may do to
/// the container's volumes, or why it can't be updated from here.
fn note_row(
    machine: &Machine,
    name: &str,
    on: &dyn Fn(Column) -> bool,
    inside: Option<&Inside<'_>>,
    extra: &TableExtra,
) -> Markup {
    if !extra.notes {
        return html! {};
    }
    let key = (machine.id.clone(), name.to_string());
    let away = extra.away.contains(&key).then_some(words::STATE_OFFLINE);
    let held = extra.held.get(&key).map(String::as_str).or(away);
    let volumes = extra.volumes.get(&key);
    if held.is_none() && volumes.is_none() {
        return html! {};
    }
    let across = Column::ALL.into_iter().filter(|column| on(*column)).count();
    html! {
        tr.ct-note
            .pod-in[inside.is_some()]
            .pod-shut[inside.is_some_and(|pod| pod.shut)]
            data-in-pod=[inside.map(|pod| pod.key)] {
            td {}
            td colspan=(across) {
                @if let Some(why) = held { p.muted { (why) } }
                @if let Some(volumes) = volumes { p.update-warning { (words::update_volumes_warning(volumes)) } }
            }
        }
    }
}

/// A name with what was searched for marked in it.
fn marked(name: &str, search: &str) -> Markup {
    let wanted = search.trim().to_ascii_lowercase();
    let found = (!wanted.is_empty())
        .then(|| name.to_ascii_lowercase().find(&wanted))
        .flatten()
        .and_then(|at| {
            let (before, rest) = name.split_at_checked(at)?;
            let (hit, after) = rest.split_at_checked(wanted.len())?;
            Some((before, hit, after))
        });
    html! {
        @if let Some((before, hit, after)) = found {
            (before) mark { (hit) } (after)
        } @else {
            (name)
        }
    }
}

/// A pod: its own row, then its listed containers. When the list is
/// `narrowed` by the search or the state filter, a pod with a hit inside
/// starts open, and one found by its own name stays shut.
#[allow(clippy::too_many_arguments)]
fn pod_rows(
    pod: &str,
    rows: &[Row<'_>],
    on: &dyn Fn(Column) -> bool,
    search: &str,
    narrowed: bool,
    ticked: bool,
    extra: &TableExtra,
    at: i64,
) -> Markup {
    use crate::web::pages::machines_bulk;
    let Some((machine, first, ..)) = rows.first() else {
        return html! {};
    };
    let all: Vec<&ghostship_proto::Container> = machine
        .containers
        .iter()
        .filter(|container| container.pod.as_deref() == Some(pod))
        .collect();
    let wanted = search.trim().to_lowercase();
    let by_its_name = !wanted.is_empty() && pod.to_lowercase().contains(&wanted);
    let open = narrowed && (rows.len() < all.len() || !by_its_name);
    let key = [machine.id.as_str(), "/", pod].concat();
    let state = pod_state(&all);
    let newer: Vec<&str> = rows
        .iter()
        .map(|row| row.1.name.as_str())
        .filter(|name| extra.newer(machine, name))
        .collect();
    let can_tick = rows
        .iter()
        .any(|row| !row.1.protected && words::container_name_ok(&row.1.name));
    html! {
        tr.pod-row.pod-problem[state.state == State::Problem].pod-warning[state.state == State::Warning] {
            td.pick-cell { (machines_bulk::pod_box(&key, pod, can_tick)) }
            th.ct-name scope="row" title=(pod) {
                // The button works with the script; without it every pod is
                // open and only its name is shown.
                button.pod-toggle type="button" data-pod=(key) aria-expanded=(if open { "true" } else { "false" }) {
                    (crate::web::shell::icon("chevron-right"))
                    span { (marked(pod, search)) }
                }
                span.pod-name { (marked(pod, search)) }
                small data-pod-note=(key) data-ticked=(words::POD_TICKED) data-all-ticked=(words::POD_ALL_TICKED) {
                    (words::pod_note(rows.len(), all.len())) span {}
                }
            }
            @for column in Column::ALL.into_iter().skip(1).filter(|column| on(*column)) {
                @match column {
                    Column::Machine => (cell(column, machine, first, None, None, extra, at)),
                    Column::State => td.ct-state title=(state.names) { (crate::web::pieces::chips::state(state.state, &state.words)) },
                    Column::Ports => (cell(column, machine, &with_ports(first, &all), None, None, extra, at)),
                    Column::Ip => td.mono { (all.iter().find_map(|container| extra.ip(machine, &container.name)).unwrap_or("-")) },
                    Column::Image => td.image {
                        @if !newer.is_empty() {
                            span.pod-newer title=(words::pod_newer_title(&newer)) {
                                span.ct-newer { (crate::web::shell::icon("circle-arrow-up")) }
                                (words::pod_newer(newer.len()))
                            }
                        }
                    },
                    _ => td {},
                }
            }
        }
        @for (place, row) in rows.iter().enumerate() {
            (container_row(row, on, Some(&Inside { key: &key, last: place + 1 == rows.len(), shut: !open }), search, ticked, extra, at))
        }
    }
}

/// The pod's published ports: one network, so every container in it has the
/// same ones, but a stopped one may not say them.
fn with_ports(
    first: &ghostship_proto::Container,
    all: &[&ghostship_proto::Container],
) -> ghostship_proto::Container {
    let mut ports: Vec<String> = all.iter().flat_map(|one| one.ports.clone()).collect();
    ports.sort();
    ports.dedup();
    ghostship_proto::Container {
        ports,
        ..first.clone()
    }
}

/// A pod's state in one chip.
struct PodState {
    state: State,
    words: String,
    /// The containers it is about.
    names: String,
}

/// The worst state in a pod, with how many of its containers are in it.
fn pod_state(all: &[&ghostship_proto::Container]) -> PodState {
    let states: Vec<_> = all
        .iter()
        .map(|container| (machines_cards::container_state(container), &container.name))
        .collect();
    let worst = states
        .iter()
        .filter(|((state, _), _)| *state != State::Good)
        .min_by_key(|((state, _), _)| state_place(*state));
    let Some(((state, word), _)) = worst else {
        return PodState {
            state: State::Good,
            words: words::STATE_RUNNING.to_string(),
            names: String::new(),
        };
    };
    let in_it: Vec<&str> = states
        .iter()
        .filter(|((_, other), _)| other == word)
        .map(|(_, name)| name.as_str())
        .collect();
    PodState {
        state: *state,
        words: words::pod_state(word, in_it.len(), all.len()),
        names: words::names_list(&in_it),
    }
}

/// One cell of a row, after the name.
fn cell(
    column: Column,
    machine: &Machine,
    container: &ghostship_proto::Container,
    cpu: Option<f32>,
    used: Option<&ghostship_proto::ContainerUsage>,
    extra: &TableExtra,
    at: i64,
) -> Markup {
    use crate::web::pages::containers_section::{Part, address as section};
    let none = "-";
    match column {
        Column::Name => html! {},
        Column::Machine => html! {
            td.ct-host title=(machine.name) { a href=(tab_address(&machine.id, Tab::Overview)) { (machine.name) } }
        },
        Column::State => html! { td.ct-state { (machines_cards::container_chip(container)) } },
        Column::Quick => {
            html! { td.quick-actions { (quick_actions(machine, container, extra.open_ports)) } }
        }
        Column::Stack => html! {
            td {
                @if let Some(stack) = extra.stack(machine, &container.name) {
                    a href=(section(Part::Stacks, Some(&machine.id))) { (stack) }
                } @else {
                    (none)
                }
            }
        },
        Column::Image => html! {
            td.image title=(container.image) {
                // Before the name, so a long one never cuts it off.
                @if extra.newer(machine, &container.name) {
                    @let changes = if extra.changes.is_empty() { CONTAINERS_CHANGES } else { &extra.changes };
                    a.ct-newer href=([changes, "#", &crate::web::pages::machines_changes::anchor(&machine.id, &container.name)].concat()) title=(words::CT_IMAGE_UPDATE) aria-label=(words::CT_IMAGE_UPDATE) {
                        (crate::web::shell::icon("circle-arrow-up"))
                    }
                }
                a href=(section(Part::Images, Some(&machine.id))) { (words::image_short(&container.image)) }
            }
        },
        Column::Ports => {
            let short = words::ports_short(&container.ports);
            html! {
                td.ports title=(words::ports_list(&container.ports)) {
                    @for port in short.iter().take(2) {
                        span.ct-port { (port) }
                    }
                    @if short.len() > 2 {
                        span.muted { (words::more_count(short.len() - 2)) }
                    }
                    @if short.is_empty() { (none) }
                }
            }
        }
        Column::Ip => html! { td.mono { (extra.ip(machine, &container.name).unwrap_or(none)) } },
        Column::Created => {
            let age = extra
                .created(machine, &container.name)
                .map(|made| at.saturating_sub(made));
            html! {
                td.number title=[age.map(words::ago_words)] { (age.map_or_else(|| none.to_string(), words::ct_age)) }
            }
        }
        Column::Status => html! { td { (container.status) } },
        Column::Cpu => {
            html! { td.number { (cpu.map_or_else(|| none.to_string(), words::cpu_share)) } }
        }
        Column::Memory => {
            html! { td.number { (used.map_or_else(|| none.to_string(), memory_of)) } }
        }
        Column::Network => html! {
            td.number { (used.filter(|u| !u.network_missing).map_or_else(|| none.to_string(), |u| words::ct_network(&words::speed(u.receive), &words::speed(u.send)))) }
        },
        Column::DiskSpeed => html! {
            td.number { (used.and_then(disk_speed).map_or_else(|| none.to_string(), |(read, write)| words::ct_disk_speed(&words::speed(read), &words::speed(write)))) }
        },
        Column::Disk => html! {
            td.number { (extra.disk(machine, &container.name).map_or_else(|| none.to_string(), |bytes| words::size(i64::try_from(bytes).unwrap_or(i64::MAX)))) }
        },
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
        let hour = usize::try_from(moment.to_zoned_datetime(zone.clone()).hour())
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
        div.hosts-usage {
        div.usage-toolbar {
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
        }
        div.usage-columns {
        section {
        h2 { (words::BUSIEST_HEADING) }
        nav.range-nav aria-label=(words::BY_LABEL) {
            @for (by, label) in [(By::Cpu, words::BY_CPU), (By::Memory, words::BY_MEMORY), (By::Network, words::BY_NETWORK), (By::Disk, words::BY_DISK)] {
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
        }
        div.usage-side {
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
        }
        @if let Some(id) = data.chosen {
            p { a href=(tab_address(id, Tab::Usage)) { (words::GRAPHS_LINK) } }
        } @else if let Some(first) = data.machines.first() {
            p { a href=([MACHINES_ONE, "?id=", first.id.as_str(), "&tab=usage"].concat()) { (words::GRAPHS_LINK) } }
        }
        p { a href=(crate::web::pages::common::MACHINES_USAGE) { (words::USAGE_GRAPHS_PAGE) } }
        }
    }
}

/// One click from the list to a container's Logs, Details, Stats and
/// Console (the console only where it is offered), and to its first
/// published port (that one only with `open_port`).
fn quick_actions(
    machine: &Machine,
    container: &ghostship_proto::Container,
    open_port: bool,
) -> Markup {
    use crate::web::pages::container_page::container_address;
    use crate::web::shell::icon;
    if !words::container_name_ok(&container.name) {
        return html! {};
    }
    let link = |href: String, word: &str, picture: &str| {
        html! {
            a href=(href) aria-label=(words::quick_label(word, &container.name)) title=(word) { (icon(picture)) }
        }
    };
    let page = |key: &str| container_address(&machine.id, &container.name, Some(key));
    html! {
        span.ct-qa {
            (link(page("logs"), words::CONTAINER_TAB_LOGS, "file-text"))
            (link(page("inspect"), words::CONTAINER_TAB_INSPECT, "info"))
            (link(page("stats"), words::CONTAINER_TAB_STATS, "chart-column"))
            @if crate::web::pages::container_console::offered(machine, container).is_ok() {
                (link(crate::web::pages::container_console::console_address(&machine.id, &container.name), words::CONSOLE, "chevron-right"))
            }
            @if let Some(address) = crate::connections::find::port_address(machine, &container.ports).filter(|_| open_port) {
                a href=(address) rel="noreferrer" target="_blank" aria-label=(words::quick_label(words::CT_OPEN_PORT, &container.name)) title=(words::CT_OPEN_PORT) { (icon("link")) }
            }
        }
    }
}

#[cfg(test)]
#[path = "../machines_all_tests.rs"]
mod tests;

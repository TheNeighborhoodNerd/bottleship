//! One host, in tabs (#519; five-item menu, 2026-12-17): Overview,
//! Services, Drives, Usage and Traffic. Each tab is a real link
//! (`/machines/one?id=…&tab=…`), so it works without a script and can be
//! bookmarked. One home per thing: containers and stacks live under
//! Containers, and the row links there filtered to this host; every
//! host's alerts live on Status, and this host's own show on its Overview
//! next to the form for its alert limits (saving them needs two-step
//! sign-in, as before). The old Containers tab address still draws, for
//! the pages that link back to it, until the Containers list takes over.

use ghostship_proto::drives::FileState;
use maud::{Markup, html};

use crate::machines::drives::{self, Verdict};
use crate::machines::limits::Limits;
use crate::machines::{Day, Machine, Reading, conditions, units, words};
use crate::web::pages::common::{ADMIN_MACHINE, MACHINES_ONE};
use crate::web::pages::machines_shared::{Group, graph, graphs_of, memory_share, number_graph};

/// The parts of one machine's page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    /// Shown as "Core": the host's processor and memory.
    Overview,
    Network,
    Disk,
    Sensors,
    Services,
    Drives,
    Usage,
    /// The host's own network cards and checks (was "Network").
    Traffic,
    /// The host itself: its system logs (0.0.6).
    System,
    /// Not in the row: the old address, which container pages, pods and
    /// images still link back to. The row's Containers link goes to the
    /// Containers list instead.
    Containers,
}

impl Tab {
    /// The tabs in the row, in order.
    pub const ALL: [Tab; 9] = [
        Tab::Overview,
        Tab::Network,
        Tab::Disk,
        Tab::Sensors,
        Tab::Containers,
        Tab::Services,
        Tab::Drives,
        Tab::System,
        Tab::Traffic,
    ];

    /// The word in the address.
    pub fn key(self) -> &'static str {
        match self {
            Tab::Overview => "overview",
            // Not "network": that old address is Traffic.
            Tab::Network => "net",
            Tab::Disk => "disk",
            Tab::Sensors => "sensors",
            Tab::Services => "services",
            Tab::Drives => "drives",
            Tab::Usage => "usage",
            Tab::Traffic => "traffic",
            Tab::System => "system",
            Tab::Containers => "containers",
        }
    }

    /// Anything not understood is the Overview. Old words still land:
    /// "network" is Traffic now, and "alerts" is the Overview, which shows
    /// this host's alerts first. ("stacks" is sent on to Containers before
    /// this is asked.)
    pub fn from_key(key: &str) -> Self {
        match key {
            "network" => Tab::Traffic,
            // Not in the row: reached from the header's menu.
            "usage" => Tab::Usage,
            _ => Self::ALL
                .into_iter()
                .find(|tab| tab.key() == key)
                .unwrap_or(Tab::Overview),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Tab::Overview => words::TAB_CORE,
            Tab::Network => words::TAB_NET,
            Tab::Disk => words::TAB_DISK,
            Tab::Sensors => words::TAB_SENSORS,
            Tab::Services => words::TAB_SERVICES,
            Tab::Drives => words::TAB_DRIVES,
            Tab::Usage => words::TAB_USAGE,
            Tab::Traffic => words::TAB_TRAFFIC,
            Tab::System => crate::machines::system_words::TAB,
            Tab::Containers => words::TAB_CONTAINERS,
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

/// The Containers list, showing this host only (the Containers part owns
/// the address).
pub fn containers_address(machine: &str) -> String {
    [
        crate::web::pages::common::CONTAINERS,
        "?host=",
        &crate::web::form::percent_encode(machine),
    ]
    .concat()
}

/// The stacks under Containers, showing this host only. The old
/// `?tab=stacks` address is sent here.
pub fn stacks_address(machine: &str) -> String {
    [
        crate::web::pages::common::CONTAINERS,
        "?part=stacks&host=",
        &crate::web::form::percent_encode(machine),
    ]
    .concat()
}

/// Where a warning of this kind is looked into.
pub fn alert_address(machine: &str, kind: &str) -> String {
    match kind {
        "disk" | "drive" | "pool" => tab_address(machine, Tab::Drives),
        "container" => containers_address(machine),
        "unit" => tab_address(machine, Tab::Services),
        "check" => tab_address(machine, Tab::Traffic),
        _ => [tab_address(machine, Tab::Overview).as_str(), "#alerts"].concat(),
    }
}

/// The word for where a warning of this kind is looked into.
pub fn alert_place(kind: &str) -> &'static str {
    match kind {
        "disk" | "drive" | "pool" => words::TAB_DRIVES,
        "container" => words::TAB_CONTAINERS,
        "unit" => words::TAB_SERVICES,
        "check" => words::TAB_TRAFFIC,
        _ => words::TAB_OVERVIEW,
    }
}

/// What a tab's label counts.
#[derive(Debug, Clone, Copy, Default)]
pub struct Counts {
    pub containers: usize,
    pub services: usize,
    pub drives_to_watch: usize,
    /// On the Overview, which shows this host's alerts first.
    pub alerts: usize,
    /// C3: whether the Stacks link is shown.
    pub stacks: bool,
}

/// The row of tabs, then the links out to the lists that hold this host's
/// containers and stacks (the shared section strip).
pub fn nav(machine: &str, current: Tab, counts: &Counts) -> Markup {
    use crate::web::pieces::tabs::{self as strip, Out, Strip};
    let count = |tab: Tab| match tab {
        Tab::Overview => Some(counts.alerts),
        Tab::Services => Some(counts.services),
        Tab::Drives => Some(counts.drives_to_watch),
        Tab::Containers => Some(counts.containers),
        _ => None,
    };
    let mut out = Vec::new();
    if counts.stacks {
        out.push(Out {
            href: stacks_address(machine),
            label: words::TAB_STACKS,
            count: None,
            title: words::SHORTCUT_STACKS_TITLE,
        });
    }
    strip::strip(&Strip {
        label: words::TABS_NAV,
        tabs: Tab::ALL
            .into_iter()
            .map(|tab| strip::Tab {
                href: tab_address(machine, tab),
                label: tab.name(),
                count: count(tab),
                current: tab == current,
            })
            .collect(),
        out,
        out_label: words::TABS_ELSEWHERE,
        live: Some("tabs"),
    })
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
    /// The drive whose attribute table is open (its device), and the
    /// table's snapshots from the last 30 days.
    pub drive: Option<&'a str>,
    pub attributes: &'a [crate::machines::drive_attributes::Snapshot],
    /// Every attribute, not only the critical ones.
    pub attributes_all: bool,
    /// The names and archive marks of this host's drives.
    pub drive_notes: &'a [crate::machines::drive_notes::Note],
    /// The limits an admin set for this host's drives (#593), and what
    /// became of the one just sent.
    pub drive_limits: &'a [crate::machines::drive_limits::Limit],
    pub limit_said: Option<&'a str>,
    /// The distribution, processor and threads its Ghostship said.
    pub details: &'a ghostship_proto::HostDetails,
    /// Whether the viewer has passed the second step: only then the host's
    /// own name and its Ghostship version are shown (a password alone sees
    /// health only).
    pub two_step: bool,
    /// The switch ports it is plugged into, from its lldpd.
    pub uplinks: &'a [ghostship_proto::lldp::LldpNeighbour],
    /// Its virtual machines with the addresses they show up at (S4).
    pub vms: &'a [crate::network::vms::Shown],
    /// Switches it was told to read over SNMP and couldn't, with why (S6).
    pub switch_problems: &'a [(String, String)],
    pub conditions: &'a [conditions::Condition],
    pub limits: &'a Limits,
    pub hours: &'a [Option<f64>],
    pub live: bool,
    /// The 1 minute view could not be read just now (said once, in words).
    pub live_failed: bool,
    /// Seconds between container readings in the 1 minute view; 0 for none.
    pub containers_every: u32,
    pub range: crate::machines::range::Range,
    /// What each point of the graphs shows.
    pub pick: crate::machines::Pick,
    /// A stretch the viewer picked, instead of the range.
    pub custom: Option<crate::machines::range::Custom>,
    pub zone: &'a jiff::tz::TimeZone,
    pub now: i64,
    /// The Admin added this host and a Co-Admin is looking: its drive
    /// names can't be changed.
    pub limits_locked: bool,
    /// How the charts are laid out.
    pub view: super::machine_overview::HostView,
}

/// A drive's health in one chip, an admin's own limits taken into account.
pub fn verdict_chip(one: &One<'_>, drive: &ghostship_proto::Drive) -> Markup {
    use crate::web::pieces::chips::{self, State};
    let judged = one.judged(drive);
    let (state, word) = match judged.verdict() {
        Verdict::Failing => (State::Problem, words::DRIVE_FAILING),
        Verdict::Watch => (State::Warning, words::DRIVE_WATCH),
        Verdict::Unknown => (State::Unknown, words::DRIVE_UNKNOWN),
        Verdict::Healthy if !judged.within.is_empty() => (State::Unknown, words::DRIVE_WITHIN),
        Verdict::Healthy => (State::Good, words::DRIVE_HEALTHY),
    };
    chips::state(state, word)
}

impl One<'_> {
    /// A drive with an admin's own limits taken into account.
    pub fn judged(
        &self,
        drive: &ghostship_proto::Drive,
    ) -> crate::machines::drive_limits::Judged<'_> {
        crate::machines::drive_limits::judge(drive, self.drive_limits, self.now)
    }

    pub fn counts(&self) -> Counts {
        Counts {
            containers: self.machine.containers.len(),
            services: self.units.len(),
            drives_to_watch: self.latest.map_or(0, |r| {
                r.drives
                    .iter()
                    .filter(|d| self.judged(d).verdict() < Verdict::Unknown)
                    .count()
            }),
            alerts: self.conditions.len(),
            stacks: crate::web::pages::machines_stacks::shown(self.machine),
        }
    }
}

pub fn draw(tab: Tab, one: &One<'_>) -> Markup {
    match tab {
        Tab::Overview | Tab::Network | Tab::Disk | Tab::Sensors => {
            super::machine_overview::draw(one, tab)
        }
        // The page draws the Containers section's own list under the tabs.
        Tab::Containers => html! {},
        // Asked of the host itself (machines_system.rs), not drawn from what
        // is stored.
        Tab::System => html! {},
        Tab::Services => services(one),
        Tab::Drives => drives_tab(one),
        Tab::Usage => usage(one),
        Tab::Traffic => traffic(one),
    }
}

/// The host's other facts, under the Overview's charts: waiting updates,
/// where it is plugged in, switches it couldn't read, GPUs, fans and its
/// virtual machines.
pub(crate) fn host_more(one: &One<'_>, reading: &Reading) -> Markup {
    // Its own name for itself, when that is not what it is shown by.
    let own_name = Some(one.machine.hostname.as_str()).filter(|own| {
        one.two_step && !own.is_empty() && !own.eq_ignore_ascii_case(&one.machine.name)
    });
    let ghostship = Some(one.machine.version.as_str()).filter(|v| one.two_step && !v.is_empty());
    let facts = reading.updates.is_some()
        || own_name.is_some()
        || ghostship.is_some()
        || one.uplinks.iter().next().is_some()
        || one
            .switch_problems
            .iter()
            .any(|(_, reason)| words::switch_trouble(reason).is_some());
    html! {
        div.overview-columns.host-more {
            @if facts { section {
                h2 { (words::THIS_MACHINE) }
                ul.machine-facts {
                    @if let Some(updates) = reading.updates {
                        li { (words::updates_line(updates)) }
                    }
                    @if let Some(own) = own_name {
                        li { (words::host_name_line(own)) }
                    }
                    @if let Some(version) = ghostship {
                        li { (words::ghostship_line(version)) }
                    }
                    // Switches it couldn't read over SNMP, and the one fix (S6).
                    @for (switch, reason) in one.switch_problems {
                        @if let Some(fix) = words::switch_trouble(reason) {
                            li.machine-problem {
                                (words::SWITCH) (' ') strong { bdi { (switch) } } (' ') (fix)
                            }
                        }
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
            } }
        }
        @for gpu in &reading.gpus {
            p.machine-gpu {
                strong { (gpu.name) } (' ')
                @if let Some(heat) = gpu.temperature { (words::degrees(heat)) (' ') }
                @if let Some(busy) = gpu.busy_percent { (words::percent_busy(busy)) }
            }
        }
        @if !reading.batteries.is_empty() {
            p { strong { (words::BATTERIES) } (' ') (reading.batteries.iter().map(|b| [b.name.as_str(), words::NAME_JOIN, &words::battery_line(b.percent, &b.state)].concat()).collect::<Vec<_>>().join(words::LIST_JOIN)) }
        }
        @if !reading.fans.is_empty() {
            p { strong { (words::FANS) } (' ') (reading.fans.iter().map(|fan| words::fan_line(fan.rpm)).collect::<Vec<_>>().join(words::LIST_JOIN)) }
        }
        @if one.machine.allowed.iter().any(|word| word == "vms") {
            (virtual_machines(one))
        }
    }
}

/// The virtual machines libvirt lists on this host, read only (S4).
fn virtual_machines(one: &One<'_>) -> Markup {
    html! {
        h2 { (words::VMS_HEADING) }
        @if one.vms.is_empty() {
            p.hint { (words::VMS_NONE) }
        } @else {
            table.machine-table.machine-vms {
                thead { tr {
                    th scope="col" { (words::COL_VM_NAME) }
                    th scope="col" { (words::COL_VM_STATE) }
                    th scope="col" { (words::COL_VM_SIZE) }
                    th scope="col" { (words::COL_VM_ADDRESS) }
                } }
                tbody {
                    @for shown in one.vms {
                        @let shape = match shown.vm.state {
                            ghostship_proto::vms::VmState::Running => words::SHAPE_OK,
                            ghostship_proto::vms::VmState::Crashed => words::SHAPE_PROBLEM,
                            _ => words::SHAPE_STOPPED,
                        };
                        tr {
                            th scope="row" { bdi { (shown.vm.name) } }
                            td { span.ring-sign { (shape) } (' ') (words::vm_state(shown.vm.state)) }
                            td { (words::vm_size(shown.vm.cpus, shown.vm.memory_mib)) }
                            td {
                                @if shown.ips.is_empty() {
                                    span.muted { (words::VM_NO_ADDRESS) }
                                } @else {
                                    (shown.ips.join(words::LIST_JOIN))
                                }
                            }
                        }
                    }
                }
            }
            p.hint { (words::VMS_HINT) }
        }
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
        .map(|d| (d, one.judged(d).verdict()))
        .collect();
    found.sort_by_key(|(drive, verdict)| (*verdict, drive.device.clone()));
    let space: Vec<_> = reading.disks.iter().filter(|d| d.total > 0).collect();
    // Why there is no drive: nothing reads them, the reader failed, or it
    // works and found none.
    let trouble = reading
        .drives_read
        .filter(|read| read.state != FileState::Read)
        .map(|read| words::drives_reader(read.state, !found.is_empty()));
    let none = if reading.drives_read.is_some() {
        words::DRIVES_NONE
    } else {
        words::DRIVES_OFF
    };
    if found.is_empty() && trouble.is_none() && space.is_empty() && reading.pools.is_empty() {
        return if allows(one.machine, "drives") || allows(one.machine, "disks") {
            empty(&Missing::NothingYet(none))
        } else {
            empty(&Missing::NotAllowed("drives"))
        };
    }
    html! {
        @if let Some(why) = &trouble {
            p.notice.notice-important { (why) }
        } @else if found.is_empty() {
            p { (none) }
        }
        @if let Some(read) = reading.drives_read.filter(|read| read.left_out > 0) {
            p.hint { (words::drives_left_out(read.left_out)) }
        }
        ul.drive-cards {
            @for (drive, verdict) in found {
                @let judged = one.judged(drive);
                @let (shape, word) = match verdict {
                    Verdict::Failing => (words::SHAPE_PROBLEM, words::DRIVE_FAILING),
                    Verdict::Watch => (words::SHAPE_PROBLEM, words::DRIVE_WATCH),
                    Verdict::Unknown => (words::SHAPE_NONE, words::DRIVE_UNKNOWN),
                    // Healthy only because of a limit is said so.
                    Verdict::Healthy if !judged.within.is_empty() => (words::SHAPE_NONE, words::DRIVE_WITHIN),
                    Verdict::Healthy => (words::SHAPE_OK, words::DRIVE_HEALTHY),
                };
                @let rate = reading.disk_io.iter().find(|io| drive.device.ends_with(io.name.as_str()));
                li.drive-card.drive-bad[verdict < Verdict::Unknown] {
                    h3 { span.ring-sign { (shape) } (' ') (word) }
                    p { strong { (crate::machines::drive_notes::title(one.drive_notes, drive)) } (' ') code { (drive.device) } }
                    p { a href=(crate::web::pages::machines_attributes::address(&one.machine.id, &drive.device, false)) { (words::DRIVE_DETAILS) } }
                    (crate::web::pages::machines_limits::reasons(&judged))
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
                    @if let Some(ago) = last_read(one, reading, drive) { p { (words::DRIVE_LAST_READ) (' ') (ago) } }
                }
            }
        }
        @if let Some(device) = one.drive {
            @if let Some(drive) = reading.drives.iter().find(|d| d.device == device) {
                (crate::web::pages::machines_attributes::table(one, drive))
            }
        }
        (drive_heat(one))
        @if !space.is_empty() {
            h2 { (words::DRIVES_SPACE) }
            (crate::web::pages::machines_shared::disk_meters(reading))
            p.hint { (words::SPACE_MISSING) }
        }
        @if !reading.pools.is_empty() {
            h2 { (words::DRIVES_POOLS) }
            ul { @for pool in &reading.pools { li { (words::pool_line(pool)) } } }
        }
    }
}

/// "3 hours ago": when the drive itself was read, which can be long before
/// the reading when it sleeps or the host's timer has stopped.
fn last_read(one: &One<'_>, reading: &Reading, drive: &ghostship_proto::Drive) -> Option<String> {
    let age = i64::try_from(drive.age?).unwrap_or(i64::MAX);
    let read = reading.at.saturating_sub(age);
    Some(words::ago_words(one.now.saturating_sub(read)))
}

/// Each drive's temperature over the week (one reading an hour), one line
/// a drive; nothing when no drive reported a temperature.
fn drive_heat(one: &One<'_>) -> Markup {
    use crate::web::pieces::chart::{self, Chart, Series, Top, Unit};
    let mut devices: Vec<(&str, String)> = Vec::new();
    for reading in one.week {
        for drive in &reading.drives {
            if drive.temperature.is_some()
                && !devices.iter().any(|(device, _)| *device == drive.device)
            {
                devices.push((
                    &drive.device,
                    crate::machines::drive_notes::title(one.drive_notes, drive).to_string(),
                ));
            }
        }
    }
    devices.truncate(6);
    let series: Vec<Series<'_>> = devices
        .iter()
        .map(|(device, name)| Series {
            label: name.as_str(),
            points: one
                .week
                .iter()
                .filter_map(|reading| {
                    reading
                        .drives
                        .iter()
                        .find(|drive| drive.device == *device)
                        .and_then(|drive| drive.temperature)
                        .map(|celsius| (reading.at, f64::from(celsius)))
                })
                .collect(),
        })
        .collect();
    if series.iter().all(|line| line.points.len() < 2) {
        return html! {};
    }
    html! {
        h2 { (words::DRIVE_HEAT_HEADING) }
        (chart::card(&Chart {
            title: words::DRIVE_HEAT_TITLE,
            subtitle: words::DRIVE_HEAT_SUB,
            unit: Unit::Celsius,
            series,
            from: one.now - 7 * 24 * 3600,
            to: one.now,
            top: Top::Fitted,
            low: false,
        }))
    }
}

/// Names and archive marks, outside the live region (a refresh would drop
/// what is being typed): one small form a drive, then the archived ones.
pub(crate) fn drive_notes_form(one: &One<'_>) -> Markup {
    use crate::machines::drive_notes;
    use crate::web::pages::common::ADMIN_MACHINES_DRIVE;
    let Some(reading) = one.latest else {
        return html! {};
    };
    let archived: Vec<&drive_notes::Note> = one
        .drive_notes
        .iter()
        .filter(|note| note.archived)
        .collect();
    if reading.drives.is_empty() && archived.is_empty() {
        return html! {};
    }
    html! {
        h2 #drive-names { (words::DRIVE_NAMES_HEADING) }
        p { (words::DRIVE_NAMES_INTRO) }
        @if one.limits_locked {
            p.hint { (words::DRIVE_NAMES_LOCKED) }
        } @else {
            ul.drive-notes {
                @for drive in &reading.drives {
                    @let label = drive_notes::of(one.drive_notes, drive).map_or("", |note| note.label.as_str());
                    li {
                        form method="post" action=(ADMIN_MACHINES_DRIVE) {
                            (crate::web::ui::hidden_field("id", &one.machine.id))
                            (crate::web::ui::hidden_field("device", &drive.device))
                            (crate::web::ui::hidden_field("model", &drive.model))
                            label { code { (drive.device) } (' ') (drive.model) (' ')
                                input.text-input type="text" name="label" value=(label) maxlength=(drive_notes::MAX_LABEL) placeholder=(words::DRIVE_NAME_PLACEHOLDER);
                            }
                            button.button.button-secondary type="submit" { (words::DRIVE_SAVE_NAME) }
                            button.button.button-secondary type="submit" name="archive" value="1" { (words::DRIVE_ARCHIVE) }
                        }
                    }
                }
            }
            @if !archived.is_empty() {
                h3 { (words::DRIVE_ARCHIVED_HEADING) }
                p.hint { (words::DRIVE_ARCHIVED_HINT) }
                ul.drive-notes {
                    @for note in archived {
                        li {
                            form method="post" action=(ADMIN_MACHINES_DRIVE) {
                                (crate::web::ui::hidden_field("id", &one.machine.id))
                                (crate::web::ui::hidden_field("device", &note.device))
                                (crate::web::ui::hidden_field("model", &note.model))
                                (crate::web::ui::hidden_field("label", &note.label))
                                (crate::web::ui::hidden_field("unarchive", "1"))
                                code { (note.device) } (' ')
                                (if note.label.is_empty() { note.model.as_str() } else { note.label.as_str() }) (' ')
                                button.button.button-secondary type="submit" { (words::DRIVE_UNARCHIVE) }
                            }
                        }
                    }
                }
            }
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

fn traffic(one: &One<'_>) -> Markup {
    let Some(reading) = one.latest else {
        return empty(&Missing::NothingYet(words::WAITING_FIRST));
    };
    html! {
        @if reading.network.is_empty() {
            p { (words::NETWORK_NONE) }
        } @else {
            ul.network-rates {
                @for rate in &reading.network {
                    li {
                        strong { (rate.name) } (' ') (words::network_line(rate.receive, rate.send))
                        @if let Some(dbm) = rate.signal { (' ') (words::wifi_line(dbm)) }
                    }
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

/// This host's alerts, worst and oldest first.
pub(crate) fn host_alerts(one: &One<'_>) -> Markup {
    let mut sorted: Vec<&conditions::Condition> = one.conditions.iter().collect();
    sorted.sort_by_key(|c| (c.level != conditions::Level::Critical, c.first_seen));
    html! {
        section.host-alerts #alerts aria-labelledby="alerts-heading" {
            h2 #alerts-heading { (words::HOST_ALERTS_HEADING) }
            ul.conditions {
                    @for condition in sorted {
                        li.notice {
                            strong.notice-label {
                                (if condition.level == conditions::Level::Critical { words::CRITICAL } else { words::WARNING })
                            }
                            (' ') (condition.detail) (' ')
                            small { (words::ALERTS_SINCE) (' ') (words::ago_words(one.now - condition.first_seen)) }
                            (' ') a href=(alert_address(&one.machine.id, &condition.kind)) { (alert_place(&condition.kind)) }
                        }
                    }
                }
            p.hint { (words::HOST_ALERTS_ALL) (' ') a href=(alerts_link(one.machine)) { (words::HOST_ALERTS_ALL_LINK) } }
        }
    }
}

/// This page with the alerts panel open.
pub(crate) fn alerts_link(machine: &Machine) -> String {
    crate::web::pages::admin_machines::panel_address(
        crate::web::pages::common::MACHINES_ONE,
        &machine.id,
        false,
        None,
    )
}

/// Where the script puts Pause and Resume, and the words it uses. Empty
/// without the script.
pub fn live_controls() -> Markup {
    live_controls_from(None)
}

/// The same, reading `source` (a page address that answers with the parts) instead of the
/// page itself, for a page whose own address does more than the numbers need.
pub fn live_controls_from(source: Option<&str>) -> Markup {
    live_controls_with(source, false)
}

/// The same for the 1 minute view: asked every second (`rapid`), and only
/// while the page is looked at.
pub fn live_controls_with(source: Option<&str>, rapid: bool) -> Markup {
    live_row(source, rapid, &html! {})
}

/// [`live_controls`] with a page's own buttons before Pause, in its row.
pub fn live_controls_after(buttons: &Markup) -> Markup {
    live_row(None, false, buttons)
}

fn live_row(source: Option<&str>, rapid: bool, buttons: &Markup) -> Markup {
    html! {
        div.live-controls data-live-controls data-source=[source] data-rapid[rapid]
            data-pause=(words::LIVE_PAUSE) data-resume=(words::LIVE_RESUME)
            data-failed=(words::LIVE_FAILED) data-idle=(words::LIVE_IDLE)
            data-every=(words::LIVE_EVERY) data-every-choices=(words::LIVE_EVERY_CHOICES) { (buttons) }
        script src=(crate::web::assets::MACHINES_LIVE_SCRIPT_PATH) defer {}
    }
}

#[cfg(test)]
#[path = "../machines_tabs_tests.rs"]
mod tests;

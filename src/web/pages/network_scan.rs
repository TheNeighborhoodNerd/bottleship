//! Network's Scan tab (Scanopy port, P3; Scanopy's Scans, Historical,
//! Subnets and VLANs screens, <https://github.com/scanopy/scanopy>,
//! AGPL-3.0-only): the machines that sweep the network with "Scan now", then
//! the runs' history, the subnets and the VLANs, and a details panel that
//! floats over the list when a subnet or VLAN is opened. Owned by the scan
//! work; `network_map` only gives it the tab slot (`?tab=scan`) and calls
//! [`tab`]. Server drawn: the Hosts pages' live refresh (`machines.js`)
//! keeps the parts marked `data-live` fresh while a scan runs.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::net::Ipv4Addr;

use axum::response::Response;
use ghostship_proto::scan::{FEATURE_SCAN, ScanPhase, ScanWarning};
use maud::{Markup, html};

use crate::auth::TwoStepAdminSession;
use crate::machines::{Hub, Machine, words};
use crate::network::Listed;
use crate::network::scans::{self, Run};
use crate::web::Context;
use crate::web::Posted;
use crate::web::pages::common::{
    ADMIN_NETWORK_MAP, ADMIN_NETWORK_SCAN_NOW, answer, redirect, server_error,
};
use crate::web::pages::network_map::{device_link, is_online, shown_name};
use crate::web::pieces::chips::{self, Needs, State};
use crate::web::pieces::list;
use crate::web::pieces::tabs::Choice;
use crate::web::text::Text;
use crate::web::ui::Ui;

/// Whether the tab is in Network's tab strip and its address answers.
pub const SHOWN: bool = true;

/// The runs read for the page.
const RUNS_SHOWN: usize = 100;
/// The least seconds between the page's asks to one machine.
const ASK_EVERY: i64 = 5;
/// Quarter seconds "Scan now" waits for Ghostship's answer.
const ANSWER_TRIES: u32 = 20;
/// "New" devices: first seen within this many seconds.
const NEW_SECONDS: i64 = 7 * 86_400;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum View {
    History,
    Subnets,
    Vlans,
}

impl View {
    fn parse(word: &str) -> Self {
        match word {
            "subnets" => Self::Subnets,
            "vlans" => Self::Vlans,
            _ => Self::History,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::History => "history",
            Self::Subnets => "subnets",
            Self::Vlans => "vlans",
        }
    }
}

fn link(view: View) -> String {
    [ADMIN_NETWORK_MAP, "?tab=scan&view=", view.word()].concat()
}

/// A machine that sweeps (its host allows `sweep`), as the page shows it.
struct Scanner<'a> {
    machine: &'a Machine,
    last: Option<&'a Run>,
    connected: bool,
}

/// The tab's body, under Network's summary and tab strip. Asks each
/// sweeping machine that is connected for its runs (at most every few
/// seconds), so the next refresh shows them.
pub async fn tab(ui: &Ui, context: &Context, devices: &[Listed], at: i64) -> Markup {
    let view = View::parse(context.query.get("view").unwrap_or_default());
    let open = context.query.get("open").map(str::to_string);
    let notice = context.query.get("scan_notice").map(str::to_string);
    let found = context
        .state
        .db
        .read(|db| Ok((crate::machines::list(db)?, scans::list(db, RUNS_SHOWN)?)))
        .await;
    let (machines, runs) = match found {
        Ok(found) => found,
        Err(error) => {
            crate::web::log_problem(&error);
            (Vec::new(), Vec::new())
        }
    };
    let hub = Hub::new(context.state.db.clone());
    let sweeping: Vec<&Machine> = machines
        .iter()
        .filter(|machine| machine.paired && machine.allowed.iter().any(|word| word == "sweep"))
        .collect();
    for machine in &sweeping {
        if hub.is_connected(&machine.id)
            && !crate::machines::reach::lacks_feature(machine, FEATURE_SCAN)
            && scans::may_ask(&machine.id, at, ASK_EVERY)
        {
            hub.send(&machine.id, scans::request(at, false, false).1);
        }
    }
    let scanners: Vec<Scanner<'_>> = sweeping
        .iter()
        .map(|machine| Scanner {
            machine,
            last: runs.iter().find(|run| run.machine == machine.id),
            connected: hub.is_connected(&machine.id),
        })
        .collect();
    let subnets = subnet_rows(devices, &runs, at);
    let vlans = vlan_rows(devices, at);
    // The shared list's place (search, sort, page) for the chosen view.
    let listed = list::View::read(&link(view), |key| {
        context.query.get(key).map(str::to_string)
    });
    let (views_label, history_label, subnets_label, vlans_label, search_label) = (
        ui.t(Text::ScanViewsLabel),
        ui.t(Text::ScanViewHistory),
        ui.t(Text::ScanViewSubnets),
        ui.t(Text::ScanViewVlans),
        ui.t(Text::ScanSearch),
    );
    html! {
        div.scan-page {
            @if let Some(notice) = notice.as_deref() {
                p.notice role="status" { (ui.t(notice_text(notice))) }
            }
            section.scan-scanners aria-labelledby="scan-scanners-heading" data-live="scan-scanners" {
                h2 #scan-scanners-heading { (ui.t(Text::ScanScannersHeading)) }
                @if scanners.is_empty() {
                    (chips::empty(&ui.t(Text::ScanNoScanners), &ui.t(Text::ScanNoScannersHow)))
                    (chips::needs_ghostship(Needs::Allow("sweep")))
                    // Greyed, so it is plain what the tab can do once a host sweeps.
                    p { button.button type="button" disabled { (ui.t(Text::ScanNow)) } }
                } @else {
                    p.hint { (ui.t(Text::ScanScannersHint)) }
                    (scanners_table(ui, &scanners, at))
                }
            }
            (list::bar(&listed, &list::Bar {
                choices: Some((&views_label, vec![
                    Choice { href: link(View::History), label: &history_label, count: Some(runs.len()), chosen: view == View::History },
                    Choice { href: link(View::Subnets), label: &subnets_label, count: Some(subnets.len()), chosen: view == View::Subnets },
                    Choice { href: link(View::Vlans), label: &vlans_label, count: Some(vlans.len()), chosen: view == View::Vlans },
                ])),
                search: Some(list::Search { label: &search_label, keep: vec![("tab", "scan".to_string()), ("view", view.word().to_string())] }),
                columns: Vec::new(),
                own_columns: &[],
                actions: html! {},
            }))
            div.scan-view data-live="scan-view" {
                @match view {
                    View::History => (history(ui, &runs, devices, at, &listed)),
                    View::Subnets => (subnets_table(ui, &subnets, open.as_deref(), at, &listed)),
                    View::Vlans => (vlans_table(ui, &vlans, open.as_deref(), &listed)),
                }
                @if let Some(open) = open.as_deref() {
                    (panel(ui, view, open, devices, &subnets, &vlans, at, &listed.page_link(listed.page)))
                }
            }
            (crate::web::pages::machines_tabs::live_controls())
        }
    }
}

/// "just now" for the first minute, then "3 hours ago" (a run's first
/// seconds read "a minute ago" otherwise).
fn since(ui: &Ui, seconds: i64) -> String {
    if seconds < 60 {
        ui.t(Text::ScanJustNow).into_owned()
    } else {
        words::ago_words(seconds)
    }
}

/// The exact time, for a title.
fn stamp(at: i64) -> String {
    jiff::Timestamp::from_second(at)
        .map(|time| time.to_string())
        .unwrap_or_default()
}

/// "Every hour", or the pace its host set (`GHOSTSHIP_SWEEP_EVERY`).
fn schedule(ui: &Ui, machine: &str) -> String {
    match scans::every(machine) {
        Some(every) if every != 3600 && every % 3600 == 0 => {
            ui.t_with(Text::ScanEveryHours, &(every / 3600).to_string())
        }
        Some(every) if every != 3600 => {
            ui.t_with(Text::ScanEveryMinutes, &(every / 60).to_string())
        }
        _ => ui.t(Text::ScanEveryHour).into_owned(),
    }
}

fn notice_text(code: &str) -> Text {
    match code {
        "started" => Text::ScanNoticeStarted,
        "busy" => Text::ScanNoticeBusy,
        "recent" => Text::ScanNoticeRecent,
        "noanswer" => Text::ScanNoticeNoAnswer,
        "owner" => Text::ScanNoticeOwner,
        _ => Text::ScanNoticeOffline,
    }
}

fn phase_chip(ui: &Ui, run: &Run) -> Markup {
    let (state, words) = match run.phase {
        ScanPhase::Scanning => (State::Unknown, Text::ScanPhaseScanning),
        ScanPhase::Naming if run.full => (State::Unknown, Text::ScanPhaseChecking),
        ScanPhase::Naming => (State::Unknown, Text::ScanPhaseNaming),
        ScanPhase::Complete if run.warnings.is_empty() => (State::Good, Text::ScanPhaseComplete),
        ScanPhase::Complete => (State::Warning, Text::ScanPhaseComplete),
        ScanPhase::Failed => (State::Problem, Text::ScanPhaseFailed),
    };
    chips::state(state, &ui.t(words))
}

fn warning_text(warning: ScanWarning) -> Text {
    match warning {
        ScanWarning::SubnetTooLarge => Text::ScanWarnTooLarge,
        ScanWarning::NoSocket => Text::ScanWarnNoSocket,
        ScanWarning::SomeUnreachable => Text::ScanWarnUnreachable,
        ScanWarning::Interrupted => Text::ScanWarnInterrupted,
    }
}

/// A running run's bar and time left, or how long a finished one took.
fn progress(ui: &Ui, run: &Run, at: i64) -> Markup {
    let percent = run.percent();
    html! {
        @if run.phase.running() {
            (chips::bar(f64::from(percent), &ui.t_with(Text::ScanPercent, &percent.to_string()), None))
            @if let Some(left) = run.seconds_left().filter(|left| *left > 0) {
                span.scan-left { (ui.t_with(Text::ScanTimeLeft, &words::duration(i64::from(left)))) }
            }
        } @else {
            span.scan-mono { (words::duration(run.seconds(at))) }
        }
    }
}

fn scanners_table(ui: &Ui, scanners: &[Scanner<'_>], at: i64) -> Markup {
    html! {
        div.table-wrap.net-table-wrap {
            table.net-table.scan-table {
                thead {
                    tr {
                        th scope="col" { (ui.t(Text::ScanColMachine)) }
                        th scope="col" { (ui.t(Text::ScanColSubnets)) }
                        th scope="col" { (ui.t(Text::ScanColSchedule)) }
                        th scope="col" { (ui.t(Text::ScanColLastRun)) }
                        th scope="col" { (ui.t(Text::ScanColStatus)) }
                        th scope="col" { (ui.t(Text::ScanColProgress)) }
                        th scope="col" class="net-num" { (ui.t(Text::ScanColFound)) }
                        th scope="col" { span.visually-hidden { (ui.t(Text::ScanColActions)) } }
                    }
                }
                tbody {
                    @for scanner in scanners {
                        @let machine = scanner.machine;
                        @let running = scanner.last.is_some_and(|run| run.phase.running());
                        @let old = crate::machines::reach::lacks_feature(machine, FEATURE_SCAN);
                        tr {
                            th scope="row" {
                                @if scanner.connected { (chips::dot(State::Good, &ui.t(Text::ScanOnline))) } @else { (chips::dot(State::Stopped, &ui.t(Text::ScanOffline))) }
                                (' ') a href=([crate::web::pages::common::MACHINES_ONE, "?id=", &machine.id].concat()) { bdi { (machine.name) } }
                            }
                            td {
                                @if let Some(run) = scanner.last {
                                    @for subnet in &run.subnets { code.net-pill.net-pill-ip { (subnet) } (' ') }
                                } @else { span.muted { (ui.t(Text::ScanEmDash)) } }
                            }
                            td { (schedule(ui, &machine.id)) }
                            td {
                                @match scanner.last {
                                    Some(run) if run.phase.running() => { span title=(stamp(run.started_at)) { (ui.t_with(Text::ScanRunningSince, &since(ui, at - run.started_at))) } }
                                    Some(run) => { span title=(stamp(run.started_at)) { (since(ui, at - run.started_at)) } }
                                    None => { span.muted { (ui.t(Text::ScanNever)) } }
                                }
                            }
                            td { @if let Some(run) = scanner.last { (phase_chip(ui, run)) } @else { span.muted { (ui.t(Text::ScanEmDash)) } } }
                            td { @if let Some(run) = scanner.last { (progress(ui, run, at)) } }
                            td.net-num { @if let Some(run) = scanner.last { @if !run.phase.running() { (run.found) } } }
                            td.scan-actions {
                                @if scanner.connected && old {
                                    button.button.button-secondary type="button" disabled { (ui.t(Text::ScanNow)) }
                                    (chips::needs_ghostship(Needs::Update))
                                } @else if !scanner.connected || running {
                                    button.button.button-secondary type="button" disabled
                                        title=(ui.t(if running { Text::ScanNoticeBusy } else { Text::ScanNoticeOffline })) { (ui.t(Text::ScanNow)) }
                                    @if machine.allowed.iter().any(|word| word == "services") {
                                        (' ')
                                        button.button.button-secondary type="button" disabled { (ui.t(Text::ScanFull)) }
                                    }
                                } @else {
                                    form method="post" action=(ADMIN_NETWORK_SCAN_NOW) {
                                        input type="hidden" name="machine" value=(machine.id);
                                        button.button type="submit" name="mode" value="light" { (ui.t(Text::ScanNow)) }
                                        // Full: the service check too, only where the host allows it.
                                        @if machine.allowed.iter().any(|word| word == "services") {
                                            (' ')
                                            button.button.button-secondary type="submit" name="mode" value="full" title=(ui.t(Text::ScanFullHint)) { (ui.t(Text::ScanFull)) }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Devices first seen during a run (or within a minute of its end).
fn new_in(run: &Run, devices: &[Listed], at: i64) -> usize {
    let end = run.finished_at.unwrap_or(at) + 60;
    devices
        .iter()
        .filter(|device| device.first_seen >= run.started_at && device.first_seen <= end)
        .count()
}

/// Whether a row's words hold the search (any case).
fn matches(search: &str, words: &[&str]) -> bool {
    let search = search.to_lowercase();
    search.is_empty()
        || words
            .iter()
            .any(|word| word.to_lowercase().contains(&search))
}

/// Puts rows in the list's sorted order (its own order when unsorted).
fn sort_rows<T>(rows: &mut [T], view: &list::View, compare: impl Fn(&T, &T, &str) -> Ordering) {
    if let Some((key, up)) = &view.sort {
        rows.sort_by(|a, b| {
            let order = compare(a, b, key);
            if *up { order } else { order.reverse() }
        });
    }
}

fn history(ui: &Ui, runs: &[Run], devices: &[Listed], at: i64, view: &list::View) -> Markup {
    if runs.is_empty() {
        return chips::empty(&ui.t(Text::NetworkScanNone), &ui.t(Text::NetworkScanHow));
    }
    let mut rows: Vec<(&Run, usize)> = runs
        .iter()
        .filter(|run| {
            let subnets = run.subnets.join(",");
            matches(
                &view.search,
                &[&run.machine_name, &subnets, run.phase.word()],
            )
        })
        .map(|run| (run, new_in(run, devices, at)))
        .collect();
    sort_rows(&mut rows, view, |(a, a_new), (b, b_new), key| match key {
        "machine" => a
            .machine_name
            .to_lowercase()
            .cmp(&b.machine_name.to_lowercase()),
        "status" => a.phase.word().cmp(b.phase.word()),
        "mode" => a.full.cmp(&b.full),
        "duration" => a.seconds(at).cmp(&b.seconds(at)),
        "addresses" => a.total.cmp(&b.total),
        "found" => a.found.cmp(&b.found),
        "new" => a_new.cmp(b_new),
        _ => a.started_at.cmp(&b.started_at),
    });
    let paging = list::Page::of(rows.len(), view);
    html! {
        div.table-wrap.net-table-wrap {
            table.net-table.scan-table.scan-runs {
                thead {
                    tr {
                        (list::sort_head(view, "machine", &ui.t(Text::ScanColMachine)))
                        (list::sort_head(view, "status", &ui.t(Text::ScanColStatus)))
                        (list::sort_head(view, "started", &ui.t(Text::ScanColStarted)))
                        th scope="col" { (ui.t(Text::ScanColBy)) }
                        (list::sort_head(view, "mode", &ui.t(Text::ScanColMode)))
                        (list::sort_head(view, "duration", &ui.t(Text::ScanColDuration)))
                        (list::sort_head(view, "addresses", &ui.t(Text::ScanColAddresses)))
                        (list::sort_head(view, "found", &ui.t(Text::ScanColFound)))
                        (list::sort_head(view, "new", &ui.t(Text::ScanColNew)))
                        th scope="col" { (ui.t(Text::ScanColWarnings)) }
                    }
                }
                tbody {
                    @for (run, new) in paging.rows(&rows) {
                        tr {
                            th scope="row" { bdi { (run.machine_name) } }
                            td { (phase_chip(ui, run)) }
                            td { span title=(stamp(run.started_at)) { (since(ui, at - run.started_at)) } }
                            td { (ui.t(if run.asked { Text::ScanByHand } else { Text::ScanBySchedule })) }
                            td { (ui.t(if run.full { Text::ScanModeFull } else { Text::ScanModeLight })) }
                            td { (progress(ui, run, at)) }
                            td.net-num { (run.total) }
                            td.net-num { @if run.phase.running() { span.muted { (ui.t(Text::ScanEmDash)) } } @else { (run.found) } }
                            td.net-num { @if run.phase.running() { span.muted { (ui.t(Text::ScanEmDash)) } } @else { (new) } }
                            td {
                                @if run.warnings.is_empty() { span.muted { (ui.t(Text::ScanEmDash)) } }
                                @for warning in &run.warnings { span.scan-warning { (ui.t(warning_text(*warning))) } (' ') }
                            }
                        }
                    }
                }
            }
        }
        (list::pager(view, &paging))
    }
}

/// One subnet: from the sweeps' subnets, else the address's /24.
struct SubnetRow {
    /// Its network address and prefix, for the list's own order.
    order: (u32, u8),
    cidr: String,
    size: u32,
    devices: Vec<usize>,
    online: usize,
    new: usize,
    last_seen: i64,
    network: Option<String>,
    vlan: Option<u16>,
    scanned_by: Vec<String>,
}

fn parse_cidr(text: &str) -> Option<(Ipv4Addr, u8)> {
    let (network, prefix) = text.split_once('/')?;
    Some((
        network.parse().ok()?,
        prefix.parse().ok().filter(|p: &u8| *p <= 32)?,
    ))
}

fn contains(cidr: (Ipv4Addr, u8), ip: Ipv4Addr) -> bool {
    let mask = if cidr.1 == 0 {
        0
    } else {
        u32::MAX << (32 - u32::from(cidr.1))
    };
    u32::from(ip) & mask == u32::from(cidr.0) & mask
}

fn subnet_rows(devices: &[Listed], runs: &[Run], at: i64) -> Vec<SubnetRow> {
    // The sweeps' own subnets, each with the machines that swept it.
    let mut swept: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for run in runs {
        for subnet in &run.subnets {
            let by = swept.entry(subnet.clone()).or_default();
            if !by.contains(&run.machine_name) {
                by.push(run.machine_name.clone());
            }
        }
    }
    let known: Vec<((Ipv4Addr, u8), String)> = swept
        .keys()
        .filter_map(|text| parse_cidr(text).map(|cidr| (cidr, text.clone())))
        .collect();
    let mut rows: BTreeMap<(u32, u8), SubnetRow> = BTreeMap::new();
    for (index, device) in devices.iter().enumerate() {
        let Some(ip) = device.ips.iter().find_map(|ip| ip.parse::<Ipv4Addr>().ok()) else {
            continue;
        };
        let (cidr, text) = known
            .iter()
            .find(|(cidr, _)| contains(*cidr, ip))
            .cloned()
            .unwrap_or_else(|| {
                let [a, b, c, _] = ip.octets();
                let network = Ipv4Addr::new(a, b, c, 0);
                ((network, 24), format!("{network}/24"))
            });
        let row = rows
            .entry((u32::from(cidr.0), cidr.1))
            .or_insert_with(|| SubnetRow {
                order: (u32::from(cidr.0), cidr.1),
                size: (1u32 << (32 - u32::from(cidr.1).min(32)))
                    .saturating_sub(2)
                    .max(1),
                scanned_by: swept.get(&text).cloned().unwrap_or_default(),
                cidr: text,
                devices: Vec::new(),
                online: 0,
                new: 0,
                last_seen: 0,
                network: None,
                vlan: None,
            });
        row.devices.push(index);
        row.online += usize::from(is_online(device, at));
        row.new += usize::from(device.first_seen > at - NEW_SECONDS);
        row.last_seen = row.last_seen.max(device.last_seen);
        if row.network.is_none() {
            row.network.clone_from(&device.now.network);
        }
        if row.vlan.is_none() {
            row.vlan = device.now.vlan;
        }
    }
    rows.into_values().collect()
}

/// The address that opens one row's details panel, keeping the list's place.
fn open_link(view: &list::View, open: &str) -> String {
    [
        view.page_link(view.page).as_str(),
        "&open=",
        &crate::web::form::encode_value(open),
    ]
    .concat()
}

fn subnets_table(
    ui: &Ui,
    all: &[SubnetRow],
    open: Option<&str>,
    at: i64,
    view: &list::View,
) -> Markup {
    if all.is_empty() {
        return chips::empty(&ui.t(Text::ScanSubnetsNone), &ui.t(Text::NetworkScanHow));
    }
    let mut rows: Vec<&SubnetRow> = all
        .iter()
        .filter(|row| {
            let by = row.scanned_by.join(",");
            matches(
                &view.search,
                &[&row.cidr, row.network.as_deref().unwrap_or_default(), &by],
            )
        })
        .collect();
    sort_rows(&mut rows, view, |a, b, key| match key {
        "network" => a.network.cmp(&b.network),
        "devices" => a.devices.len().cmp(&b.devices.len()),
        "online" => a.online.cmp(&b.online),
        "new" => a.new.cmp(&b.new),
        "seen" => a.last_seen.cmp(&b.last_seen),
        _ => a.order.cmp(&b.order),
    });
    let paging = list::Page::of(rows.len(), view);
    html! {
        div.table-wrap.net-table-wrap {
            table.net-table.scan-table {
                thead {
                    tr {
                        (list::sort_head(view, "subnet", &ui.t(Text::ScanColSubnet)))
                        (list::sort_head(view, "network", &ui.t(Text::ScanColNetwork)))
                        (list::sort_head(view, "devices", &ui.t(Text::ScanColDevices)))
                        (list::sort_head(view, "online", &ui.t(Text::ScanColOnline)))
                        (list::sort_head(view, "new", &ui.t(Text::ScanColNew)))
                        (list::sort_head(view, "seen", &ui.t(Text::ScanColLastSeen)))
                        th scope="col" { (ui.t(Text::ScanColScannedBy)) }
                    }
                }
                tbody {
                    @for row in paging.rows(&rows) {
                        @let share = row.devices.len() as f64 * 100.0 / f64::from(row.size);
                        tr.scan-open[open == Some(row.cidr.as_str())] {
                            th scope="row" { a href=(open_link(view, &row.cidr)) { code { (row.cidr) } } }
                            td {
                                @if let Some(name) = &row.network { bdi { (name) } }
                                @if let Some(vlan) = row.vlan { (' ') span.net-vlan { (ui.t_with(Text::NetworkVlanValue, &vlan.to_string())) } }
                                @if row.network.is_none() && row.vlan.is_none() { span.muted { (ui.t(Text::ScanEmDash)) } }
                            }
                            td { (chips::bar(share, &[row.devices.len().to_string(), ui.t(Text::ScanOf).into_owned(), row.size.to_string()].concat(), None)) }
                            td.net-num { (row.online) }
                            td.net-num { (row.new) }
                            td { (words::ago_words(at - row.last_seen)) }
                            td {
                                @if row.scanned_by.is_empty() { span.muted { (ui.t(Text::ScanNotScanned)) } }
                                @for (index, name) in row.scanned_by.iter().enumerate() {
                                    @if index > 0 { (ui.t(Text::LinkSeparator)) }
                                    bdi { (name) }
                                }
                            }
                        }
                    }
                }
            }
        }
        (list::pager(view, &paging))
        p { a href=([ADMIN_NETWORK_MAP, "?tab=map&group=network"].concat()) { (ui.t(Text::ScanShowOnMap)) } }
    }
}

struct VlanRow {
    vlan: u16,
    names: Vec<String>,
    devices: Vec<usize>,
    online: usize,
}

fn vlan_rows(devices: &[Listed], at: i64) -> Vec<VlanRow> {
    let mut rows: BTreeMap<u16, VlanRow> = BTreeMap::new();
    for (index, device) in devices.iter().enumerate() {
        let Some(vlan) = device.now.vlan else {
            continue;
        };
        let row = rows.entry(vlan).or_insert_with(|| VlanRow {
            vlan,
            names: Vec::new(),
            devices: Vec::new(),
            online: 0,
        });
        row.devices.push(index);
        row.online += usize::from(is_online(device, at));
        if let Some(name) = &device.now.network
            && !row.names.contains(name)
        {
            row.names.push(name.clone());
        }
    }
    rows.into_values().collect()
}

fn vlans_table(ui: &Ui, all: &[VlanRow], open: Option<&str>, view: &list::View) -> Markup {
    if all.is_empty() {
        return chips::empty(&ui.t(Text::ScanVlansNone), &ui.t(Text::ScanVlansHow));
    }
    let mut rows: Vec<&VlanRow> = all
        .iter()
        .filter(|row| {
            let (number, names) = (row.vlan.to_string(), row.names.join(","));
            matches(&view.search, &[&number, &names])
        })
        .collect();
    sort_rows(&mut rows, view, |a, b, key| match key {
        "network" => a.names.cmp(&b.names),
        "devices" => a.devices.len().cmp(&b.devices.len()),
        "online" => a.online.cmp(&b.online),
        _ => a.vlan.cmp(&b.vlan),
    });
    let paging = list::Page::of(rows.len(), view);
    html! {
        div.table-wrap.net-table-wrap {
            table.net-table.scan-table {
                thead {
                    tr {
                        (list::sort_head(view, "vlan", &ui.t(Text::ScanColVlan)))
                        (list::sort_head(view, "network", &ui.t(Text::ScanColNetwork)))
                        (list::sort_head(view, "devices", &ui.t(Text::ScanColDevices)))
                        (list::sort_head(view, "online", &ui.t(Text::ScanColOnline)))
                    }
                }
                tbody {
                    @for row in paging.rows(&rows) {
                        @let key = row.vlan.to_string();
                        tr.scan-open[open == Some(key.as_str())] {
                            th scope="row" { a href=(open_link(view, &key)) { (ui.t_with(Text::NetworkVlanValue, &key)) } }
                            td {
                                @if row.names.is_empty() { span.muted { (ui.t(Text::ScanEmDash)) } }
                                @for (index, name) in row.names.iter().enumerate() {
                                    @if index > 0 { (ui.t(Text::LinkSeparator)) }
                                    bdi { (name) }
                                }
                            }
                            td.net-num { (row.devices.len()) }
                            td.net-num { (row.online) }
                        }
                    }
                }
            }
        }
        (list::pager(view, &paging))
    }
}

/// The details panel: the devices in the opened subnet or VLAN, floating
/// over the list (Scanopy's map panel), with a link back to close it.
#[allow(clippy::too_many_arguments)]
fn panel(
    ui: &Ui,
    view: View,
    open: &str,
    devices: &[Listed],
    subnets: &[SubnetRow],
    vlans: &[VlanRow],
    at: i64,
    close: &str,
) -> Markup {
    let (title, members): (String, &[usize]) = match view {
        View::Subnets => match subnets.iter().find(|row| row.cidr == open) {
            Some(row) => (row.cidr.clone(), &row.devices),
            None => return html! {},
        },
        View::Vlans => match vlans.iter().find(|row| row.vlan.to_string() == open) {
            Some(row) => (ui.t_with(Text::NetworkVlanValue, open), &row.devices),
            None => return html! {},
        },
        View::History => return html! {},
    };
    html! {
        aside.scan-panel aria-labelledby="scan-panel-heading" {
            div.scan-panel-head {
                h3 #scan-panel-heading { (title) }
                a.scan-panel-close href=(close) { (ui.t(Text::ScanPanelClose)) }
            }
            p.scan-panel-meta { (ui.t_with(Text::NetworkGroupCount, &members.len().to_string())) }
            ul.scan-panel-list {
                @for device in members.iter().filter_map(|index| devices.get(*index)) {
                    li {
                        @if is_online(device, at) { (chips::dot(State::Good, &ui.t(Text::ScanOnline))) } @else { (chips::dot(State::Stopped, &ui.t(Text::ScanOffline))) }
                        (' ') a href=(device_link(device)) { bdi { (shown_name(device)) } }
                        span.scan-panel-facts {
                            @if let Some(ip) = device.ips.first() { code { (ip) } (' ') }
                            code { (device.mac) }
                        }
                    }
                }
            }
        }
    }
}

/// `POST /admin/network-map/scan`: "Scan now" on one machine, if it sweeps,
/// is connected and understands the ask. Its Ghostship decides; the tab
/// shows the run once it begins. Two-factor admins only, and on the Admin's
/// own machine the Admin's alone (the same as a recheck or a file import).
pub async fn scan_now(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let id = answer(&answers, "machine").to_string();
    let full = answer(&answers, "mode") == "full";
    let back = |code: &str| redirect(&[ADMIN_NETWORK_MAP, "?tab=scan&scan_notice=", code].concat());
    // On the Admin's machine a scan is the Admin's alone (the rank rule, #211).
    if crate::web::pages::admin_machines::owners_machine_for_co_admin(
        &context,
        who.account_id(),
        &id,
    )
    .await
    .unwrap_or(true)
    {
        return back("owner");
    }
    let lookup = id.clone();
    let machine = context
        .state
        .db
        .read(move |db| crate::machines::get(db, &lookup))
        .await;
    let machine = match machine {
        Ok(machine) => machine,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let Some(machine) = machine.filter(|machine| {
        machine.paired
            && machine.allowed.iter().any(|word| word == "sweep")
            && !crate::machines::reach::lacks_feature(machine, FEATURE_SCAN)
    }) else {
        return back("offline");
    };
    let hub = Hub::new(context.state.db.clone());
    let (asked, request) = scans::request(
        crate::web::now(),
        true,
        full && machine.allowed.iter().any(|word| word == "services"),
    );
    if !hub.send(&machine.id, request) {
        return back("offline");
    }
    // Says "started" only once Ghostship's answer says so (live run, 12-18:
    // presses it refused looked started).
    for _ in 0..ANSWER_TRIES {
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        if let Some(outcome) = scans::outcome(asked) {
            return back(match outcome {
                scans::Outcome::Started => "started",
                scans::Outcome::Busy => "busy",
                scans::Outcome::Recent => "recent",
                scans::Outcome::Refused => "offline",
            });
        }
    }
    back("noanswer")
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn views_read_back() {
        for view in [View::History, View::Subnets, View::Vlans] {
            assert_eq!(View::parse(view.word()), view);
        }
        assert_eq!(View::parse("other"), View::History);
    }

    #[test]
    fn an_address_falls_in_its_subnet() {
        let home = parse_cidr("192.168.1.0/24").unwrap();
        assert!(contains(home, Ipv4Addr::new(192, 168, 1, 77)));
        assert!(!contains(home, Ipv4Addr::new(192, 168, 2, 1)));
        assert!(contains(
            parse_cidr("10.0.0.0/22").unwrap(),
            Ipv4Addr::new(10, 0, 3, 255)
        ));
        assert_eq!(parse_cidr("10.0.0.0/33"), None);
    }
}

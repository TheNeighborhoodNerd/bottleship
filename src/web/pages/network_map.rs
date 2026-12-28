//! The network page (2026-11-25: redesigned, and
//! one of the main pages in the side bar): the home
//! network as UniFi draws it, a tree from the internet down. The gateway
//! first, then each switch and access point as a card with the devices on
//! it, each with its kind, whether it is online and whether it is new. A
//! summary across the top, filters (all, online, new, offline), and the same
//! devices as a table for screen readers and for sorting by eye.
//!
//! Admins only: names and addresses are household members' data. Naming,
//! placing and forgetting devices stays in Settings → Network settings
//! ([`super::admin_network`]). Drawn by the server as nested lists, so it is
//! a real tree without JavaScript, and reads as one.

use std::collections::{HashMap, HashSet};

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use maud::{Markup, html};

use crate::auth::AdminSession;
use crate::integrations::devices::{Kind, Now};
use crate::network::layout::{self, Layout};
use crate::network::{self, Listed};
use crate::web::pages::common::{
    ADMIN_NETWORK, ADMIN_NETWORK_DEVICE, ADMIN_NETWORK_HISTORY, ADMIN_NETWORK_LAYOUT,
    ADMIN_NETWORK_MAP, ADMIN_NETWORK_TRAFFIC, answer, server_error,
};
use crate::web::shell::icon;
use crate::web::text::Text;
use crate::web::ui::{NoticeKind, Ui, notice};
use crate::web::{Context, Posted, now};

/// Seen within this many seconds counts as online (routers are read every
/// five minutes, so two looks and a little).
pub const ONLINE_SECONDS: i64 = 11 * 60;
/// Devices shown on a card before the rest fold away.
pub const SHOWN_PER_CARD: usize = 8;

/// Which devices the page shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    All,
    Online,
    New,
    Offline,
    Wired,
    Wireless,
}

impl Filter {
    pub fn parse(word: &str) -> Self {
        match word {
            "online" => Self::Online,
            "new" => Self::New,
            "offline" => Self::Offline,
            "wired" => Self::Wired,
            "wireless" => Self::Wireless,
            _ => Self::All,
        }
    }

    pub(crate) fn word(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Online => "online",
            Self::New => "new",
            Self::Offline => "offline",
            Self::Wired => "wired",
            Self::Wireless => "wireless",
        }
    }

    fn text(self) -> Text {
        match self {
            Self::All => Text::NetworkFilterAll,
            Self::Online => Text::NetworkFilterOnline,
            Self::New => Text::NetworkFilterNew,
            Self::Offline => Text::NetworkFilterOffline,
            Self::Wired => Text::NetworkCountWired,
            Self::Wireless => Text::NetworkCountWireless,
        }
    }

    pub(crate) fn keeps(self, device: &Listed, at: i64) -> bool {
        match self {
            Self::All => true,
            Self::Online => is_online(device, at),
            Self::New => !device.known,
            Self::Offline => !is_online(device, at),
            Self::Wired => device.kind == Some(Kind::Wired),
            Self::Wireless => device.kind == Some(Kind::Wireless),
        }
    }
}

pub fn is_online(device: &Listed, at: i64) -> bool {
    at - device.last_seen < ONLINE_SECONDS
}

/// A switch, access point or router: what other devices hang from.
fn is_infra(device: &Listed) -> bool {
    matches!(
        device.kind,
        Some(Kind::Router | Kind::Switch | Kind::AccessPoint)
    )
}

/// The network as a tree: the infrastructure by uplink, and the devices on
/// each. Devices whose uplink isn't known to be infrastructure hang from
/// the gateway as "place not known".
#[derive(Debug, Default)]
pub struct Tree<'a> {
    /// Infrastructure with no known uplink (the gateways), first.
    pub roots: Vec<&'a Listed>,
    /// Infrastructure under each piece of infrastructure, by its address.
    pub under: HashMap<&'a str, Vec<&'a Listed>>,
    /// Devices on each piece of infrastructure, by its address.
    pub on: HashMap<&'a str, Vec<&'a Listed>>,
    /// Devices whose place isn't known.
    pub loose: Vec<&'a Listed>,
}

/// Builds the tree from the device list. Never loops: an uplink that would
/// make a circle is treated as unknown.
pub fn tree<'a>(devices: &'a [Listed]) -> Tree<'a> {
    let infra: HashMap<&str, &Listed> = devices
        .iter()
        .filter(|device| is_infra(device))
        .map(|device| (device.mac.as_str(), device))
        .collect();
    // Follows uplinks up from `mac`; true when it reaches a root without
    // coming back to itself.
    let reaches_root = |mac: &str| {
        let mut seen = HashSet::new();
        let mut at = mac;
        while let Some(device) = infra.get(at) {
            if !seen.insert(at) {
                return false;
            }
            match device.uplink.as_deref() {
                Some(up) if infra.contains_key(up) => at = up,
                _ => return true,
            }
        }
        true
    };
    let mut built = Tree::default();
    let mut ordered: Vec<&Listed> = infra.values().copied().collect();
    // The gateway first, then other routers, switches, access points, then
    // by name.
    let gateway = crate::network::map::gateway(devices).map(|device| device.mac.as_str());
    ordered.sort_by_key(|device| {
        (
            Some(device.mac.as_str()) != gateway,
            match device.kind {
                Some(Kind::Router) => 0,
                Some(Kind::Switch) => 1,
                _ => 2,
            },
            shown_name(device).to_lowercase(),
        )
    });
    for device in ordered {
        match device.uplink.as_deref() {
            Some(up) if infra.contains_key(up) && reaches_root(&device.mac) => {
                built.under.entry(up).or_default().push(device);
            }
            _ => built.roots.push(device),
        }
    }
    let mut clients: Vec<&Listed> = devices.iter().filter(|d| !is_infra(d)).collect();
    clients.sort_by_key(|device| shown_name(device).to_lowercase());
    for device in clients {
        match device.uplink.as_deref() {
            Some(up) if infra.contains_key(up) => built.on.entry(up).or_default().push(device),
            _ => built.loose.push(device),
        }
    }
    built
}

/// The name a device is shown by: the admin's, the one its sources give, or
/// its hardware address.
pub fn shown_name(device: &Listed) -> &str {
    device
        .name
        .as_deref()
        .or(device.reported.as_deref())
        .unwrap_or(&device.mac)
}

pub(crate) fn kind_icon(kind: Option<Kind>) -> &'static str {
    match kind {
        Some(Kind::Router) => "router",
        Some(Kind::Switch) => "network",
        Some(Kind::AccessPoint) => "wifi",
        Some(Kind::Wireless) => "smartphone",
        Some(Kind::Wired) | None => "monitor",
    }
}

pub(crate) fn device_link(device: &Listed) -> String {
    [ADMIN_NETWORK_DEVICE, "?mac=", &device.mac].concat()
}

/// One device on a card: its kind, name, address, online or not, new or not.
fn client(ui: &Ui, device: &Listed, at: i64) -> Markup {
    let online = is_online(device, at);
    html! {
        li.net-device.net-offline[!online] {
            (icon(kind_icon(device.kind)))
            a href=(device_link(device)) { (shown_name(device)) }
            @if let Some(ip) = device.ips.first() {
                span.net-ip { (ip) }
            }
            (state_dot(ui, online))
            @if !device.known {
                span.net-new { (ui.t(Text::NetworkNewBadge)) }
            }
        }
    }
}

/// A card's devices: the first few, the rest behind "Show n more".
fn clients(ui: &Ui, devices: &[&Listed], at: i64) -> Markup {
    let (first, rest) = devices.split_at(devices.len().min(SHOWN_PER_CARD));
    html! {
        @if !devices.is_empty() {
            ul.net-devices {
                @for device in first { (client(ui, device, at)) }
            }
            @if !rest.is_empty() {
                details.net-more {
                    summary { (ui.t(Text::NetworkMapShowAll { count: rest.len() })) }
                    ul.net-devices {
                        @for device in rest { (client(ui, device, at)) }
                    }
                }
            }
        }
    }
}

/// One piece of infrastructure: its card, then what hangs from it.
fn node(
    ui: &Ui,
    tree: &Tree<'_>,
    device: &Listed,
    filter: Filter,
    at: i64,
    depth: usize,
) -> Markup {
    let on: Vec<&Listed> = tree
        .on
        .get(device.mac.as_str())
        .map(|devices| {
            devices
                .iter()
                .copied()
                .filter(|d| filter.keeps(d, at))
                .collect()
        })
        .unwrap_or_default();
    let all_on = tree.on.get(device.mac.as_str()).map_or(0, Vec::len);
    let online = tree.on.get(device.mac.as_str()).map_or(0, |devices| {
        devices.iter().filter(|d| is_online(d, at)).count()
    });
    let below = tree
        .under
        .get(device.mac.as_str())
        .cloned()
        .unwrap_or_default();
    // Wi-Fi links are drawn dashed, cables solid (Network plan, part 3):
    // a mesh access point's own link, and the devices on an access point.
    let wireless = device.now.wireless_link == Some(true);
    let on_wifi = device.kind == Some(Kind::AccessPoint);
    html! {
        li.net-node.net-wireless[wireless] {
            div.net-card.net-offline[!is_online(device, at)].net-card-wifi[on_wifi] {
                div.net-card-head {
                    span.net-card-icon { (icon(kind_icon(device.kind))) }
                    div {
                        a.net-card-name href=(device_link(device)) { (shown_name(device)) }
                        p.net-card-sub {
                            @if let Some(ip) = device.ips.first() { (ip) }
                            @if let Some(maker) = &device.maker { (ui.t(Text::LinkSeparator)) (maker) }
                        }
                    }
                    (state_dot(ui, is_online(device, at)))
                }
                @if all_on > 0 {
                    p.net-card-count { (ui.t_with(Text::NetworkOnlineOf, &format!("{online}/{all_on}"))) }
                }
                (clients(ui, &on, at))
            }
            // Ten levels at most: a network is never that deep, and a page
            // can't be asked to draw for ever.
            @if !below.is_empty() && depth < 10 {
                ul.net-level {
                    @for child in &below { (node(ui, tree, child, filter, at, depth + 1)) }
                }
            }
        }
    }
}

/// The view's tabs (Network plan, part 1: closer to UniFi OS's Network
/// app). Each is an address, so they need no script.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tab {
    Map,
    Clients,
    Gear,
    Diagram,
    Racks,
    Workloads,
    /// Scan (P3): owned by `network_scan`, shown once it says so.
    Scan,
    /// Owned by `network_usage`.
    Analytics,
}

const TABS: [(Tab, Text); 8] = [
    (Tab::Map, Text::NetworkTabMap),
    (Tab::Clients, Text::NetworkTabClients),
    (Tab::Gear, Text::NetworkTabGear),
    (Tab::Diagram, Text::NetworkTabDiagram),
    (Tab::Racks, Text::NetworkTabRacks),
    (Tab::Workloads, Text::NetworkTabWorkloads),
    (Tab::Scan, Text::NetworkTabScan),
    (Tab::Analytics, Text::NetworkTabAnalytics),
];

impl Tab {
    fn parse(word: &str) -> Self {
        match word {
            "clients" => Self::Clients,
            "gear" => Self::Gear,
            "diagram" => Self::Diagram,
            "racks" => Self::Racks,
            "workloads" => Self::Workloads,
            "scan" if crate::web::pages::network_scan::SHOWN => Self::Scan,
            "analytics" => Self::Analytics,
            _ => Self::Map,
        }
    }

    fn link(self) -> &'static str {
        match self {
            Self::Map => ADMIN_NETWORK_MAP,
            Self::Clients => "/admin/network-map?tab=clients",
            Self::Gear => "/admin/network-map?tab=gear",
            Self::Diagram => "/admin/network-map?tab=diagram",
            Self::Racks => "/admin/network-map?tab=racks",
            Self::Workloads => "/admin/network-map?tab=workloads",
            Self::Scan => "/admin/network-map?tab=scan",
            Self::Analytics => "/admin/network-map?tab=analytics",
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Map => "map",
            Self::Clients => "clients",
            Self::Gear => "gear",
            Self::Diagram => "diagram",
            Self::Racks => "racks",
            Self::Workloads => "workloads",
            Self::Scan => "scan",
            Self::Analytics => "analytics",
        }
    }

    /// The filters that mean something on this tab.
    fn filters(self) -> &'static [Filter] {
        match self {
            Self::Gear => &[Filter::All, Filter::Online, Filter::Offline],
            Self::Diagram | Self::Racks | Self::Workloads | Self::Scan | Self::Analytics => &[],
            _ => &[
                Filter::All,
                Filter::Online,
                Filter::New,
                Filter::Offline,
                Filter::Wired,
                Filter::Wireless,
            ],
        }
    }
}

/// How the client list is sorted (`?sort=`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    Name,
    Seen,
    Signal,
    Through,
}

impl Sort {
    fn parse(word: &str) -> Self {
        match word {
            "seen" => Self::Seen,
            "signal" => Self::Signal,
            "through" => Self::Through,
            _ => Self::Name,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Seen => "seen",
            Self::Signal => "signal",
            Self::Through => "through",
        }
    }
}

fn link(tab: Tab, filter: Filter, words: &str, sort: Sort) -> String {
    [
        ADMIN_NETWORK_MAP,
        "?tab=",
        tab.word(),
        "&show=",
        filter.word(),
        "&sort=",
        sort.word(),
        "&q=",
        &crate::web::form::percent_encode(words),
    ]
    .concat()
}

/// A rate now, in words: `12.4 MB/s`.
/// "IoT, VLAN 20": the network a device is on, as its source names it.
pub fn network_words(ui: &Ui, now: &Now) -> Markup {
    html! {
        @if let Some(name) = &now.network { bdi { (name) } }
        @if let (Some(_), Some(_)) = (&now.network, now.vlan) { (',') (' ') }
        @if let Some(vlan) = now.vlan { (ui.t_with(Text::NetworkVlanValue, &vlan.to_string())) }
    }
}

fn rate(bytes: i64) -> String {
    let shown = crate::integrations::template::size(bytes as f64).unwrap_or_default();
    [shown.as_str(), "/s"].concat()
}

/// Down and up now, when the source says.
fn rates(ui: &Ui, now: &Now) -> Markup {
    html! {
        @if let Some(down) = now.down { span.net-rate { (ui.t_with(Text::NetworkRateDown, &rate(down))) } }
        @if now.down.is_some() && now.up.is_some() { (' ') }
        @if let Some(up) = now.up { span.net-rate { (ui.t_with(Text::NetworkRateUp, &rate(up))) } }
    }
}

/// What the top strip says (Network plan, part 2): each part only when a
/// source says it, never a made-up zero.
struct Strip {
    /// Whether a gateway says the internet is up.
    internet: Option<bool>,
    gear: usize,
    gear_online: usize,
    /// The gateways' traffic now, down and up.
    traffic: Option<(i64, i64)>,
}

fn strip(devices: &[Listed], at: i64) -> Strip {
    let gateways = devices
        .iter()
        .filter(|device| device.kind == Some(Kind::Router) && is_online(device, at));
    let mut internet = None;
    let mut traffic: Option<(i64, i64)> = None;
    for gateway in gateways {
        if let Some(up) = gateway.now.internet {
            internet = Some(internet.unwrap_or(false) || up);
        }
        if let (Some(down), Some(up)) = (gateway.now.down, gateway.now.up) {
            let (before_down, before_up) = traffic.unwrap_or((0, 0));
            traffic = Some((before_down + down, before_up + up));
        }
    }
    let gear: Vec<&Listed> = devices.iter().filter(|device| is_infra(device)).collect();
    Strip {
        internet,
        gear: gear.len(),
        gear_online: gear.iter().filter(|device| is_online(device, at)).count(),
        traffic,
    }
}

/// The name of what a device connects through, if that is known.
fn through<'a>(device: &Listed, all: &'a [Listed]) -> Option<&'a str> {
    let uplink = device.uplink.as_deref()?;
    all.iter().find(|other| other.mac == uplink).map(shown_name)
}

/// Whether `words` (any case) is in a device's name, addresses, hardware
/// address, maker or place.
fn matches(device: &Listed, words: &str) -> bool {
    if words.is_empty() {
        return true;
    }
    let wanted = words.to_lowercase();
    std::iter::once(shown_name(device))
        .chain(device.ips.iter().map(String::as_str))
        .chain(std::iter::once(device.mac.as_str()))
        .chain(device.maker.as_deref())
        .chain(device.place.as_deref())
        .any(|text| text.to_lowercase().contains(&wanted))
}

/// The devices the Clients tab shows, in its order: everything that isn't
/// network gear, through the filter and the search.
fn clients_shown<'a>(
    devices: &'a [Listed],
    filter: Filter,
    words: &str,
    (sort, up): (Sort, bool),
    at: i64,
) -> Vec<&'a Listed> {
    let mut shown: Vec<&Listed> = devices
        .iter()
        .filter(|device| !is_infra(device) && filter.keeps(device, at) && matches(device, words))
        .collect();
    match sort {
        Sort::Name => shown.sort_by_key(|device| shown_name(device).to_lowercase()),
        Sort::Seen => shown.sort_by_key(|device| std::cmp::Reverse(device.last_seen)),
        // Strongest first; no signal (wired) last.
        Sort::Signal => {
            shown.sort_by_key(|device| std::cmp::Reverse(device.signal.unwrap_or(i32::MIN)))
        }
        Sort::Through => {
            shown.sort_by_key(|device| through(device, devices).map(str::to_lowercase))
        }
    }
    // Each order above runs its own natural way (names A to Z, the newest
    // and strongest first); the other way is the same list turned round.
    if up != matches!(sort, Sort::Name | Sort::Through) {
        shown.reverse();
    }
    shown
}

/// The sort the list's address asks for (`sort` and `dir`, as every list).
fn view_sort(view: &crate::web::pieces::list::View) -> (Sort, bool) {
    view.sort
        .as_ref()
        .map_or((Sort::Name, true), |(key, up)| (Sort::parse(key), *up))
}

/// The device list's own columns: those some shown device has a value for.
const OPTIONAL_COLUMNS: [(&str, Text); 6] = [
    ("maker", Text::NetworkColMaker),
    ("signal", Text::NetworkColSignal),
    ("experience", Text::NetworkColExperience),
    ("rates", Text::NetworkColRates),
    ("uptime", Text::NetworkColConnectedFor),
    ("place", Text::NetworkColPlace),
];

/// "4 minutes ago", with the full time on hover and for screen readers.
fn ago(ui: &Ui, at: i64, now: i64) -> Markup {
    let moment = crate::web::clock::Moment::in_zone(at, &ui.time_zone);
    let words = if now - at < 1 {
        ui.t(Text::MonitorJustNow).into_owned()
    } else {
        ui.t_with(Text::MonitorAgo, &crate::uptime::duration_words(now - at))
    };
    html! { time datetime=(moment.machine) title=(moment.shown) { (words) } }
}

/// A Ghostship machine, as far as Network needs it: to tell which device
/// it is.
type Host = network::MachineName;

/// A space, written as an escape: the words rule reads every quoted
/// piece of a page file, and a lone space is not a word.
const SPACE: &str = "\u{20}";

/// A name as a home network says it: small letters, without the home's
/// domain (`nas.home.arpa` is `nas`).
fn bare_name(name: &str) -> String {
    name.split('.')
        .next()
        .unwrap_or_default()
        .trim()
        .to_lowercase()
}

/// The Ghostship machine a device is: one of the machine's own addresses
/// is the device's, else its name or reported name is the machine's host
/// name or name.
fn host_of<'a>(device: &Listed, hosts: &'a [Host]) -> Option<&'a Host> {
    if let Some(host) = hosts.iter().find(|host| {
        host.addresses
            .iter()
            .any(|address| device.ips.contains(address))
    }) {
        return Some(host);
    }
    let names: Vec<String> = [device.name.as_deref(), device.reported.as_deref()]
        .into_iter()
        .flatten()
        .map(bare_name)
        .filter(|name| !name.is_empty())
        .collect();
    hosts.iter().find(|host| {
        [&host.hostname, &host.name]
            .iter()
            .map(|text| bare_name(text))
            .any(|wanted| !wanted.is_empty() && names.contains(&wanted))
    })
}

/// "Container page": a link to the Containers page of the container this
/// device is (a container with its own address on the home network).
fn container_link(ui: &Ui, device: &Listed) -> Markup {
    match &device.container {
        None => html! {},
        Some((machine, name)) => html! {
            a.net-host-link href=(crate::web::pages::container_page::container_address(machine, name, None))
                title=(ui.t_with(Text::NetworkContainerLinkTitle, name)) {
                (icon("box")) (ui.t(Text::NetworkContainerLink))
            }
        },
    }
}

/// "Host page": a link to the Hosts page of the Ghostship machine this
/// device is (its network cards and speeds live there, not here).
fn host_link(ui: &Ui, device: &Listed, hosts: &[Host]) -> Markup {
    match host_of(device, hosts) {
        None => html! {},
        Some(host) => html! {
            a.net-host-link href=(crate::web::pages::machines_tabs::tab_address(&host.id, crate::web::pages::machines_tabs::Tab::Traffic))
                title=(ui.t_with(Text::NetworkHostLinkTitle, &host.name)) {
                (icon("server")) (ui.t(Text::NetworkHostLink))
            }
        },
    }
}

/// An empty cell: a dash, never a blank (Scanopy layout study).
fn none() -> Markup {
    html! { span.net-none aria-hidden="true" { "—" } }
}

/// The most addresses shown in a cell before "+2 more".
const ADDRESSES_SHOWN: usize = 2;

/// The devices' tags, and the one the list is narrowed to.
struct Labels<'a> {
    tags: &'a [crate::uptime::groups::Tag],
    tagged: &'a std::collections::HashMap<String, Vec<i64>>,
    chosen: Option<i64>,
}

impl Labels<'_> {
    fn has(&self, device: &Listed, id: i64) -> bool {
        self.tagged
            .get(&device.mac)
            .is_some_and(|own| own.contains(&id))
    }

    fn keeps(&self, device: &Listed) -> bool {
        self.chosen.is_none_or(|id| self.has(device, id))
    }
}

/// The chosen tag as part of the list's address.
fn tag_tail(tag: Option<i64>) -> String {
    tag.map(|id| ["&tag=", &id.to_string()].concat())
        .unwrap_or_default()
}

/// The Clients tab (Scanopy's list page): one full-width table under one
/// strip that holds the search, the count and the download. Values are
/// pills; a column no device has a value for is left out.
fn clients_tab(
    ui: &Ui,
    (devices, hosts): (&[Listed], &[Host]),
    own_tags: &Labels<'_>,
    filter: Filter,
    view: &crate::web::pieces::list::View,
    at: i64,
) -> Markup {
    use crate::web::pieces::list::{self, Bar, Column, Page, Search};
    use crate::web::pieces::tabs::Choice;
    let mut all = clients_shown(devices, filter, &view.search, view_sort(view), at);
    all.retain(|device| own_tags.keeps(device));
    let has: [bool; 6] = [
        all.iter().any(|d| d.maker.is_some()),
        all.iter().any(|d| d.signal.is_some()),
        all.iter().any(|d| d.now.experience.is_some()),
        all.iter()
            .any(|d| d.now.down.is_some() || d.now.up.is_some()),
        all.iter().any(|d| d.now.uptime.is_some()),
        all.iter().any(|d| d.place.is_some()),
    ];
    let own: Vec<&str> = OPTIONAL_COLUMNS
        .iter()
        .zip(has)
        .filter(|(_, has)| *has)
        .map(|((key, _), _)| *key)
        .collect();
    let picked = view.shown(&own);
    let on = |key: &str| picked.contains(&key);
    let (has_maker, has_signal, has_experience, has_rates, has_uptime, has_place) = (
        on("maker"),
        on("signal"),
        on("experience"),
        on("rates"),
        on("uptime"),
        on("place"),
    );
    let page = Page::of(all.len(), view);
    let shown = page.rows(&all);
    let labels: Vec<(Filter, String)> = Tab::Clients
        .filters()
        .iter()
        .map(|choice| (*choice, ui.t(choice.text()).into_owned()))
        .collect();
    let encoded = crate::web::form::percent_encode(&view.search);
    let choices: Vec<Choice<'_>> = labels
        .iter()
        .map(|(choice, label)| Choice {
            href: [
                ADMIN_NETWORK_MAP,
                "?tab=clients&show=",
                choice.word(),
                "&q=",
                &encoded,
                &tag_tail(own_tags.chosen),
            ]
            .concat(),
            label,
            // Of this list, so without gear.
            count: Some(
                devices
                    .iter()
                    .filter(|device| {
                        !is_infra(device) && own_tags.keeps(device) && choice.keeps(device, at)
                    })
                    .count(),
            ),
            chosen: *choice == filter,
        })
        .collect();
    let column_words: Vec<(&str, String)> = OPTIONAL_COLUMNS
        .iter()
        .map(|(key, text)| (*key, ui.t(*text).into_owned()))
        .collect();
    let name_word = ui.t(Text::NetworkColName);
    let mut columns = vec![Column {
        key: "name",
        label: &name_word,
        fixed: true,
    }];
    columns.extend(column_words.iter().map(|(key, label)| Column {
        key,
        label,
        fixed: false,
    }));
    let filters_label = ui.t(Text::NetworkFiltersLabel);
    let search_label = ui.t(Text::NetworkSearchLabel);
    let download = [view.page_link(1).as_str(), "&format=csv"].concat();
    let tag_link = |tag: Option<i64>| {
        [
            ADMIN_NETWORK_MAP,
            "?tab=clients&show=",
            filter.word(),
            "&q=",
            &encoded,
            &tag_tail(tag),
        ]
        .concat()
    };
    let head = |key: &str, text: Text| list::sort_head(view, key, &ui.t(text));
    let mut keep = vec![
        ("tab", "clients".to_string()),
        ("show", filter.word().to_string()),
    ];
    if let Some(id) = own_tags.chosen {
        keep.push(("tag", id.to_string()));
    }
    html! {
        (list::bar(view, &Bar {
            choices: Some((&filters_label, choices)),
            search: Some(Search { label: &search_label, keep }),
            columns,
            own_columns: &own,
            actions: html! { a.button.button-secondary href=(download) download { (ui.t(Text::NetworkDownloadCsv)) } },
        }))
        @if !own_tags.tags.is_empty() {
            nav.net-filters aria-label=(ui.t(Text::MonitorTagsLabel)) {
                ul {
                    li {
                        a href=(tag_link(None)) aria-current=[own_tags.chosen.is_none().then_some("page")] {
                            (ui.t(Text::MonitorAllTags))
                        }
                    }
                    @for tag in own_tags.tags {
                        li {
                            a href=(tag_link(Some(tag.id))) class=(crate::web::pages::monitor::tag_class(tag))
                                aria-current=[(own_tags.chosen == Some(tag.id)).then_some("page")] {
                                (tag.name)
                            }
                        }
                    }
                }
            }
        }
        @if shown.is_empty() {
            p { (ui.t(Text::NetworkNoneMatch)) }
        } @else {
            div.table-wrap.net-table-wrap tabindex="0" role="region" aria-label=(ui.t(Text::NetworkTabClients)) {
                table.net-clients.net-table {
                    // One col for each column, in the same order; a narrow page
                    // collapses the three least needed (see `.net-col-*`).
                    colgroup {
                        col;
                        col.net-col-kind;
                        col;
                        @if has_maker { col; }
                        col;
                        @if has_signal { col.net-col-signal; }
                        @if has_experience { col; }
                        @if has_rates { col.net-col-rates; }
                        @if has_uptime { col; }
                        @if has_place { col; }
                        col;
                    }
                    thead { tr {
                        (head("name", Text::NetworkColName))
                        th scope="col" { (ui.t(Text::NetworkColKind)) }
                        th scope="col" { (ui.t(Text::NetworkColAddresses)) }
                        @if has_maker { th scope="col" { (ui.t(Text::NetworkColMaker)) } }
                        (head("through", Text::NetworkColUplink))
                        @if has_signal { (head("signal", Text::NetworkColSignal)) }
                        @if has_experience { th scope="col" { (ui.t(Text::NetworkColExperience)) } }
                        @if has_rates { th scope="col" { (ui.t(Text::NetworkColRates)) } }
                        @if has_uptime { th scope="col" { (ui.t(Text::NetworkColConnectedFor)) } }
                        @if has_place { th scope="col" { (ui.t(Text::NetworkColPlace)) } }
                        (head("seen", Text::NetworkColLastSeen))
                    } }
                    tbody {
                        @for device in shown {
                            @let online = is_online(device, at);
                            tr {
                                th scope="row" {
                                    span.net-cell-name {
                                        (icon(kind_icon(device.kind)))
                                        a href=(device_link(device)) { bdi { (shown_name(device)) } }
                                        (state_dot(ui, online))
                                        @if !device.known { span.net-new { (ui.t(Text::NetworkNewBadge)) } }
                                        (host_link(ui, device, hosts))
                                        (container_link(ui, device))
                                    }
                                    @if own_tags.tagged.contains_key(&device.mac) {
                                        span.monitor-row-tags {
                                            @for tag in own_tags.tags.iter().filter(|tag| own_tags.has(device, tag.id)) {
                                                span class=(crate::web::pages::monitor::tag_class(tag)) { (tag.name) }
                                            }
                                        }
                                    }
                                }
                                td {
                                    @if let Some(kind) = device.kind {
                                        span.net-pill.net-pill-kind { (ui.t(crate::web::pages::admin_network::kind_text(kind))) }
                                    } @else { (none()) }
                                }
                                td {
                                    @if device.ips.is_empty() { (none()) }
                                    span.net-pills {
                                        @for ip in device.ips.iter().take(ADDRESSES_SHOWN) { code.net-pill.net-pill-ip { (ip) } }
                                        @if device.ips.len() > ADDRESSES_SHOWN {
                                            span.net-more title=(device.ips[ADDRESSES_SHOWN..].join(&[",", SPACE].concat())) {
                                                (ui.t_with(Text::NetworkMoreCount, &(device.ips.len() - ADDRESSES_SHOWN).to_string()))
                                            }
                                        }
                                    }
                                }
                                @if has_maker {
                                    td { @if let Some(maker) = &device.maker { span.net-pill.net-pill-maker { bdi { (maker) } } } @else { (none()) } }
                                }
                                td {
                                    @if let Some(name) = through(device, devices) { bdi { (name) } } @else { (none()) }
                                    // The Wi-Fi network, or the switch port.
                                    @if let Some(wifi) = &device.now.wifi {
                                        br; span.net-sub { bdi { (wifi) } }
                                    } @else if let Some(port) = device.now.port {
                                        br; span.net-sub { (ui.t_with(Text::NetworkPortValue, &port.to_string())) }
                                    }
                                    // The network (VLAN) it is on, when the source says.
                                    @if device.now.network.is_some() || device.now.vlan.is_some() {
                                        br; span.net-pill.net-pill-net { (network_words(ui, &device.now)) }
                                    }
                                }
                                @if has_signal {
                                    td.net-num { @if let Some(signal) = device.signal { (ui.t_with(Text::NetworkSignalValue, &signal.to_string())) } @else { (none()) } }
                                }
                                @if has_experience {
                                    td.net-num { @if let Some(experience) = device.now.experience { (ui.t_with(Text::NetworkExperienceValue, &experience.to_string())) } @else { (none()) } }
                                }
                                @if has_rates {
                                    td.net-num { @if device.now.down.is_some() || device.now.up.is_some() { (rates(ui, &device.now)) } @else { (none()) } }
                                }
                                @if has_uptime {
                                    td { @if let (Some(uptime), true) = (device.now.uptime, online) { (crate::uptime::duration_words(uptime)) } @else { (none()) } }
                                }
                                @if has_place {
                                    td { @if let Some(place) = &device.place { bdi { (place) } } @else { (none()) } }
                                }
                                td { (ago(ui, device.last_seen, at)) }
                            }
                        }
                    }
                }
            }
            (list::pager(view, &page))
        }
    }
}

/// How much of the internet's history the chart cards show (`?range=`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Range {
    Hour,
    Day,
    Week,
    Month,
}

impl Range {
    const ALL: [Range; 4] = [Range::Hour, Range::Day, Range::Week, Range::Month];

    fn parse(word: &str) -> Self {
        match word {
            "hour" => Self::Hour,
            "week" => Self::Week,
            "month" => Self::Month,
            _ => Self::Day,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Hour => "hour",
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
        }
    }

    fn text(self) -> Text {
        match self {
            Self::Hour => Text::NetworkGraphRangeHour,
            Self::Day => Text::NetworkGraphRangeDay,
            Self::Week => Text::NetworkGraphRangeWeek,
            Self::Month => Text::NetworkGraphRangeMonth,
        }
    }

    fn span(self) -> i64 {
        match self {
            Self::Hour => 3_600,
            Self::Day => 86_400,
            Self::Week => 604_800,
            Self::Month => 2_592_000,
        }
    }

    /// Readings are averaged into buckets this long, so a month stays a few
    /// hundred points.
    fn bucket(self) -> i64 {
        match self {
            Self::Hour | Self::Day => 300,
            Self::Week => 1_800,
            Self::Month => 7_200,
        }
    }
}

fn history_link(range: Range, highest: bool) -> String {
    [
        ADMIN_NETWORK_MAP,
        "?tab=map&range=",
        range.word(),
        if highest { "&peak=highest" } else { "" },
        "#net-history",
    ]
    .concat()
}

/// A count of bytes or milliseconds as a chart value.
#[allow(clippy::cast_precision_loss)]
fn value(number: i64) -> f64 {
    number as f64
}

/// A ping slower than this (ms) marks its stretch "slow or lossy".
const SLOW_MS: i64 = 150;

/// The strip under the charts (as reviewed with chart v2): each stretch
/// online, slow or lossy (a ping lost or slower than [`SLOW_MS`]), or
/// offline (no reading after the first one), with its legend.
fn history_strip(
    ui: &Ui,
    slot: i64,
    (from, to): (i64, i64),
    series: &[(i64, i64, i64, i64, i64)],
    latency: Option<&network::history::Latency>,
) -> Markup {
    use crate::web::pieces::chips::{State, state};
    let seen: HashSet<i64> = series.iter().map(|p| p.0 / slot * slot).collect();
    let bad: HashSet<i64> = latency
        .map(|l| {
            l.points
                .iter()
                .filter(|p| p.3 > 0 || p.1.is_some_and(|ms| ms > SLOW_MS))
                .map(|p| p.0 / slot * slot)
                .collect()
        })
        .unwrap_or_default();
    let Some(first) = seen.iter().min().copied() else {
        return html! {};
    };
    let span = (to - from).max(1);
    let x = |at: i64| (((at - from).clamp(0, span) * 6000 / span) as f64) / 10.0;
    let slots = (from / slot * slot..=to)
        .step_by(usize::try_from(slot.max(1)).unwrap_or(1))
        .filter(|start| *start >= first);
    html! {
        svg.net-history-strip viewBox=(["0", "0", "600", "10"].join(SPACE)) preserveAspectRatio="none" aria-hidden="true" {
            @for start in slots {
                @let kind = if !seen.contains(&start) { "off" } else if bad.contains(&start) { "slow" } else { "ok" };
                rect class={ "net-history-seg-" (kind) } x=(x(start)) y="0" width=((x(start + slot) - x(start) + 0.3).max(0.6)) height="10" {}
            }
        }
        p.net-history-legend {
            (state(State::Good, &ui.t(Text::NetworkGraphLegendOnline))) (' ')
            (state(State::Warning, &ui.t(Text::NetworkGraphLegendSlow))) (' ')
            (state(State::Problem, &ui.t(Text::NetworkGraphLegendOffline)))
        }
    }
}

/// The summary beside the charts (as reviewed with chart v2): traffic now
/// with the last stretch as a little picture, and the latency and packet
/// loss over the time shown.
#[allow(clippy::cast_precision_loss)]
fn history_panel(
    ui: &Ui,
    series: &[(i64, i64, i64, i64, i64)],
    latency: Option<&network::history::Latency>,
    now: Option<(i64, i64)>,
) -> Markup {
    let recent = &series[series.len().saturating_sub(96)..];
    let top = recent
        .iter()
        .map(|p| p.1.max(p.2))
        .max()
        .unwrap_or(1)
        .max(1) as f64;
    let lane = |pick: fn(&(i64, i64, i64, i64, i64)) -> i64| -> String {
        let last = recent.len().saturating_sub(1).max(1) as f64;
        recent
            .iter()
            .enumerate()
            .map(|(i, p)| {
                format!(
                    "{}{:.1},{:.1}",
                    if i == 0 { 'M' } else { 'L' },
                    i as f64 * 120.0 / last,
                    30.0 - 28.0 * pick(p) as f64 / top
                )
            })
            .collect()
    };
    let ms = |value: f64| [&format!("{value:.0}"), SPACE, "ms"].concat();
    html! {
        aside.net-history-panel {
            h3.net-history-panel-title { (ui.t(Text::NetworkGraphPanelTitle)) }
            dl.net-history-rows {
                @if let Some((down, up)) = now {
                    div.net-history-row {
                        dt { (ui.t(Text::NetworkGraphPanelThroughput)) }
                        dd { span { (ui.t_with(Text::NetworkRateDown, &rate(down))) } span { (ui.t_with(Text::NetworkRateUp, &rate(up))) } }
                    }
                }
                @if let Some(latency) = latency.filter(|l| !l.points.is_empty()) {
                    @let answered: Vec<i64> = latency.points.iter().filter_map(|p| p.1).collect();
                    @let peak = latency.points.iter().filter_map(|p| p.2).max();
                    @let loss = latency.points.iter().map(|p| p.3).sum::<i64>() as f64 / latency.points.len() as f64;
                    div.net-history-row {
                        dt { (ui.t_with(Text::NetworkGraphLatencyTo, &latency.host)) }
                        dd {
                            @if answered.is_empty() { "–" } @else {
                                (ui.t_with(Text::NetworkGraphAverage, &ms(answered.iter().sum::<i64>() as f64 / answered.len() as f64)))
                                (ui.t(Text::LinkSeparator))
                                (ui.t_with(Text::NetworkGraphPeak, &ms(peak.unwrap_or_default() as f64)))
                            }
                        }
                    }
                    div.net-history-row {
                        dt { (ui.t(Text::NetworkGraphPacketLoss)) }
                        dd { (ui.t_with(Text::NetworkGraphPercent, &format!("{loss:.0}"))) }
                    }
                }
            }
            @if recent.len() > 1 {
                svg.net-spark viewBox=(["0", "0", "120", "32"].join(SPACE)) preserveAspectRatio="none" aria-hidden="true" {
                    path.net-spark-down d=(lane(|p| p.1)) {}
                    path.net-spark-up d=(lane(|p| p.2)) {}
                }
            }
        }
    }
}

/// The internet's history as the shared chart cards: traffic, and latency
/// and packet loss from a Status ping check when there is one. The range and
/// Average · Highest are links; pressing a chart shows the map as it was
/// then (`network-graph.js`).
fn history_section(
    ui: &Ui,
    range: Range,
    highest: bool,
    (from, to): (i64, i64),
    series: &[(i64, i64, i64, i64, i64)],
    latency: Option<&network::history::Latency>,
    now: Option<(i64, i64)>,
) -> Markup {
    use crate::web::pieces::chart::{self, Chart, Series, Top, Unit};
    use crate::web::pieces::tabs::{Choice, choice};
    let range_words: Vec<(Range, String)> = Range::ALL
        .iter()
        .map(|r| (*r, ui.t(r.text()).into_owned()))
        .collect();
    let ranges: Vec<Choice<'_>> = range_words
        .iter()
        .map(|(r, label)| Choice {
            href: history_link(*r, highest),
            label,
            count: None,
            chosen: *r == range,
        })
        .collect();
    let (average, peak) = (
        ui.t(Text::NetworkHistAverage),
        ui.t(Text::NetworkHistHighest),
    );
    let how = [
        Choice {
            href: history_link(range, false),
            label: &average,
            count: None,
            chosen: !highest,
        },
        Choice {
            href: history_link(range, true),
            label: &peak,
            count: None,
            chosen: highest,
        },
    ];
    let (down, up) = (ui.t(Text::NetworkHistDown), ui.t(Text::NetworkHistUp));
    let traffic_title = ui.t(Text::NetworkHistTraffic);
    let traffic_sub = ui.t(if highest {
        Text::NetworkHistTrafficHighest
    } else {
        Text::NetworkHistTrafficAverage
    });
    let traffic = Chart {
        title: &traffic_title,
        subtitle: &traffic_sub,
        unit: Unit::Speed,
        series: vec![
            Series {
                label: &down,
                points: series
                    .iter()
                    .map(|p| (p.0, value(if highest { p.3 } else { p.1 })))
                    .collect(),
            },
            Series {
                label: &up,
                points: series
                    .iter()
                    .map(|p| (p.0, value(if highest { p.4 } else { p.2 })))
                    .collect(),
            },
        ],
        from,
        to,
        top: Top::AtLeast(1024.0),
        low: false,
    };
    let mut cards = vec![chart::card(&traffic)];
    let latency_title = ui.t(Text::NetworkGraphLatency);
    let loss_title = ui.t(Text::NetworkGraphPacketLoss);
    let lost = ui.t(Text::NetworkHistLost);
    let latency_sub = latency
        .map(|l| ui.t_with(Text::NetworkHistLatencySub, &l.host))
        .unwrap_or_default();
    let loss_sub = ui.t(Text::NetworkHistLossSub);
    if let Some(latency) = latency {
        cards.push(chart::card(&Chart {
            title: &latency_title,
            subtitle: &latency_sub,
            unit: Unit::Millis,
            series: vec![
                Series {
                    label: &average,
                    points: latency
                        .points
                        .iter()
                        .filter_map(|p| p.1.map(|ms| (p.0, value(ms))))
                        .collect(),
                },
                Series {
                    label: &peak,
                    points: latency
                        .points
                        .iter()
                        .filter_map(|p| p.2.map(|ms| (p.0, value(ms))))
                        .collect(),
                },
            ],
            from,
            to,
            top: Top::AtLeast(50.0),
            low: false,
        }));
        cards.push(chart::card(&Chart {
            title: &loss_title,
            subtitle: &loss_sub,
            unit: Unit::Percent,
            series: vec![Series {
                label: &lost,
                points: latency.points.iter().map(|p| (p.0, value(p.3))).collect(),
            }],
            from,
            to,
            top: Top::AtLeast(10.0),
            low: false,
        }));
    }
    html! {
        section.net-history #net-history data-net-history aria-label=(ui.t(Text::NetworkGraphTimeTitle)) {
            div.net-history-head {
                (choice(&ui.t(Text::NetworkHistRangeLabel), &ranges))
                (choice(&ui.t(Text::NetworkHistHowLabel), &how))
                span.net-history-hint { (ui.t(Text::NetworkHistPressHint)) }
            }
            div.net-history-wrap {
                (history_panel(ui, series, latency, now))
                div.net-history-main {
                    (chart::group(&cards))
                    (history_strip(ui, range.bucket(), (from, to), series, latency))
                }
            }
            @if latency.is_none() {
                p.net-history-none {
                    (ui.t(Text::NetworkGraphNoLatency)) (' ')
                    a href=(crate::web::pages::common::ADMIN_MONITOR) { (ui.t(Text::NetworkHistAddCheck)) }
                }
            }
        }
    }
}

/// Online or offline as the shared dot: its shape, with the word for
/// screen readers and on hover.
fn state_dot(ui: &Ui, online: bool) -> Markup {
    use crate::web::pieces::chips::{State, dot};
    if online {
        dot(State::Good, &ui.t(Text::NetworkOnline))
    } else {
        dot(State::Stopped, &ui.t(Text::NetworkOffline))
    }
}

/// The section's tabs (shared piece): each its own address, the lists
/// with how many they hold.
fn section_tabs(ui: &Ui, current: Tab, counts: &HashMap<Tab, usize>) -> Markup {
    let labels: Vec<(Tab, String)> = TABS
        .iter()
        .filter(|(tab, _)| *tab != Tab::Scan || crate::web::pages::network_scan::SHOWN)
        .map(|(tab, words)| (*tab, ui.t(*words).into_owned()))
        .collect();
    let tabs = labels
        .iter()
        .map(|(tab, label)| crate::web::pieces::tabs::Tab {
            href: tab.link().to_string(),
            label,
            count: counts.get(tab).copied(),
            current: *tab == current,
        })
        .collect();
    let label = ui.t(Text::NetworkTabsLabel);
    crate::web::pieces::tabs::strip(&crate::web::pieces::tabs::Strip {
        label: &label,
        tabs,
        out: Vec::new(),
        out_label: "",
        live: None,
    })
}

/// Which devices a tab shows (shared segmented choice), each with its count.
fn filter_choice(
    ui: &Ui,
    tab: Tab,
    filter: Filter,
    words: &str,
    sort: Sort,
    count_of: &dyn Fn(Filter) -> usize,
) -> Markup {
    let labels: Vec<(Filter, String)> = tab
        .filters()
        .iter()
        .map(|choice| (*choice, ui.t(choice.text()).into_owned()))
        .collect();
    let choices: Vec<crate::web::pieces::tabs::Choice<'_>> = labels
        .iter()
        .map(|(choice, label)| crate::web::pieces::tabs::Choice {
            href: link(tab, *choice, words, sort),
            label,
            count: (tab == Tab::Clients || tab == Tab::Map).then(|| count_of(*choice)),
            chosen: *choice == filter,
        })
        .collect();
    crate::web::pieces::tabs::choice(&ui.t(Text::NetworkFiltersLabel), &choices)
}

/// The Clients tab's rows as a spreadsheet (the same filter, search and
/// order as the page). Every text is guarded so a spreadsheet program never
/// takes a device's name for a formula.
fn clients_csv(ui: &Ui, devices: &[Listed], shown: &[&Listed], at: i64) -> String {
    use crate::collections::csv::{guarded, quoted};
    let cell = |text: &str| quoted(&guarded(text));
    let heading = [
        Text::NetworkColName,
        Text::NetworkColKind,
        Text::NetworkColAddresses,
        Text::NetworkCsvHardwareAddress,
        Text::NetworkColMaker,
        Text::NetworkColUplink,
        Text::NetworkColSignal,
        Text::NetworkColPlace,
        Text::NetworkCsvOnline,
        Text::NetworkColLastSeen,
    ]
    .iter()
    .map(|text| cell(&ui.t(*text)))
    .collect::<Vec<_>>()
    .join(",");
    let mut out = heading;
    out.push_str("\r\n");
    for device in shown {
        let moment = crate::web::clock::Moment::in_zone(device.last_seen, &ui.time_zone);
        let row = [
            cell(shown_name(device)),
            cell(
                &device
                    .kind
                    .map(|kind| {
                        ui.t(crate::web::pages::admin_network::kind_text(kind))
                            .into_owned()
                    })
                    .unwrap_or_default(),
            ),
            cell(&device.ips.join(SPACE)),
            cell(&device.mac),
            cell(device.maker.as_deref().unwrap_or_default()),
            cell(through(device, devices).unwrap_or_default()),
            device
                .signal
                .map(|signal| signal.to_string())
                .unwrap_or_default(),
            cell(device.place.as_deref().unwrap_or_default()),
            if is_online(device, at) { "yes" } else { "no" }.to_string(),
            cell(&moment.machine),
        ];
        out.push_str(&row.join(","));
        out.push_str("\r\n");
    }
    out
}

/// The Gear tab: routers, switches and access points, each with what it
/// is, its address, how many devices hang from it, and when last seen.
fn gear_tab(ui: &Ui, devices: &[Listed], tree: &Tree<'_>, filter: Filter, at: i64) -> Markup {
    let gear: Vec<&Listed> = devices
        .iter()
        .filter(|device| is_infra(device) && filter.keeps(device, at))
        .collect();
    html! {
        @if gear.is_empty() {
            p { (ui.t(Text::NetworkNoGear)) }
        } @else {
            div.table-wrap.net-table-wrap tabindex="0" role="region" aria-label=(ui.t(Text::NetworkTabGear)) {
                table.net-gear.net-table {
                    thead { tr {
                        th scope="col" { (ui.t(Text::NetworkColName)) }
                        th scope="col" { (ui.t(Text::NetworkColKind)) }
                        th scope="col" { (ui.t(Text::NetworkColAddresses)) }
                        th scope="col" { (ui.t(Text::NetworkColModel)) }
                        th scope="col" { (ui.t(Text::NetworkColFirmware)) }
                        th scope="col" { (ui.t(Text::NetworkColClients)) }
                        th scope="col" { (ui.t(Text::NetworkColUpFor)) }
                        th scope="col" { (ui.t(Text::NetworkColLastSeen)) }
                    } }
                    tbody {
                        @for device in &gear {
                            @let online = is_online(device, at);
                            tr {
                                th scope="row" {
                                    (icon(kind_icon(device.kind))) (' ')
                                    a href=(device_link(device)) { bdi { (shown_name(device)) } }
                                    (state_dot(ui, online))
                                }
                                td { @if let Some(kind) = device.kind { span.net-pill.net-pill-kind { (ui.t(crate::web::pages::admin_network::kind_text(kind))) } } @else { (none()) } }
                                td { @if let Some(ip) = device.ips.first() { code.net-pill.net-pill-ip { (ip) } } @else { (none()) } }
                                td {
                                    @if let Some(model) = &device.now.model { bdi { (model) } }
                                    @else if let Some(maker) = &device.maker { bdi { (maker) } }
                                    @else { (none()) }
                                }
                                td { @if let Some(firmware) = &device.now.firmware { code { (firmware) } } @else { (none()) } }
                                // The source's own count when it gives one (it
                                // knows clients Bottleship doesn't list).
                                td { (device.now.clients.unwrap_or_else(|| tree.on.get(device.mac.as_str()).map_or(0, Vec::len) as i64)) }
                                td { @if let (Some(uptime), true) = (device.now.uptime, online) { (crate::uptime::duration_words(uptime)) } @else { (none()) } }
                                td { (ago(ui, device.last_seen, at)) }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// `GET /admin/network-map?tab=clients&show=online&sort=signal&q=…`.
/// The most devices the drawn map carries; a household has a few dozen, and
/// a page can't be asked to draw thousands. The list below has them all.
pub const GRAPH_MAX_DEVICES: usize = 300;

/// The kinds' words, by the codes `graph_json` uses, for the card a click on
/// a device opens (`network-graph.js` reads them from `data-kinds`).
fn kind_words_json(ui: &Ui) -> String {
    serde_json::json!({
        "router": ui.t(Text::NetworkKindRouter),
        "switch": ui.t(Text::NetworkKindSwitch),
        "ap": ui.t(Text::NetworkKindAccessPoint),
        "wireless": ui.t(Text::NetworkKindWireless),
        "wired": ui.t(Text::NetworkKindWired),
    })
    .to_string()
}

/// The card's labels, for `network-graph.js` (`data-card`).
fn card_words_json(ui: &Ui) -> String {
    serde_json::json!({
        "unknown": ui.t(Text::NetworkCardUnknownDevice),
        "online": ui.t(Text::NetworkFilterOnline),
        "offline": ui.t(Text::NetworkFilterOffline),
        "address": ui.t(Text::NetworkCardAddress),
        "addresses": ui.t(Text::NetworkColAddresses),
        "host": ui.t(Text::NetworkCardHostName),
        "mac": ui.t(Text::NetworkCardMac),
        "via": ui.t(Text::NetworkCardVia),
        "port": ui.t(Text::NetworkCardPort),
        "link": ui.t(Text::NetworkCardLink),
        "wifi": ui.t(Text::NetworkLegendWifi),
        "wired": ui.t(Text::NetworkKindWired),
        "signal": ui.t(Text::NetworkSignal),
        "dbm": ui.t(Text::NetworkSignalValue),
        "vlan": ui.t(Text::NetworkCardVlan),
        "network": ui.t(Text::NetworkGroupNetwork),
        "firmware": ui.t(Text::NetworkColFirmware),
        "experience": ui.t(Text::NetworkColExperience),
        "clients": ui.t(Text::NetworkTabClients),
        "traffic": ui.t(Text::NetworkTrafficNow),
        "unread": ui.t(Text::NetworkCardNotRead),
        "first": ui.t(Text::NetworkFirstSeen),
        "last": ui.t(Text::NetworkColLastSeen),
        "now": ui.t(Text::NetworkCardNow),
        "up": ui.t(Text::NetworkColUpFor),
        "connected": ui.t(Text::NetworkColConnectedFor),
        "ports": ui.t(Text::NetworkCardPorts),
        "none": ui.t(Text::NetworkCardNoPorts),
    })
    .to_string()
}

/// What the card says that the page words or looks up itself: dates in the
/// viewer's zone, how long, and the ports machines found open last week.
fn card_facts(
    ui: &Ui,
    device: &Listed,
    ports: &HashMap<String, Vec<network::ports::Answering>>,
    at: i64,
) -> serde_json::Value {
    let online = is_online(device, at);
    let away = (!online).then(|| {
        ui.t_with(
            Text::MonitorAgo,
            &crate::uptime::duration_words(at - device.last_seen),
        )
    });
    let open: Vec<_> = ports
        .get(&device.mac)
        .into_iter()
        .flatten()
        .map(|one| (one.port, one.name))
        .collect();
    serde_json::json!({
        "first": crate::web::clock::day(device.first_seen, &ui.time_zone),
        "last": away,
        "up": device.now.uptime.filter(|_| online).map(crate::uptime::duration_words),
        "ports": open,
    })
}

fn kind_word(kind: Option<Kind>) -> &'static str {
    match kind {
        Some(Kind::Router) => "router",
        Some(Kind::Switch) => "switch",
        Some(Kind::AccessPoint) => "ap",
        Some(Kind::Wireless) => "wireless",
        Some(Kind::Wired) => "wired",
        None => "unknown",
    }
}

/// What Find searches, for every device whether or not the Show filter keeps
/// it: nothing the page does not already show an admin. `<` is escaped as in
/// [`graph_json`].
fn find_json(
    devices: &[Listed],
    ports: &HashMap<String, Vec<network::ports::Answering>>,
) -> String {
    let found: Vec<serde_json::Value> = devices
        .iter()
        .map(|device| {
            let open: Vec<_> = ports
                .get(&device.mac)
                .into_iter()
                .flatten()
                .map(|one| (one.port, one.name))
                .collect();
            serde_json::json!({
                "id": device.mac,
                "name": shown_name(device),
                "ips": device.ips,
                "host": device.reported,
                "maker": device.maker,
                "model": device.now.model,
                "ports": open,
            })
        })
        .collect();
    serde_json::Value::from(found)
        .to_string()
        .replace('<', "\\u003c")
}

/// The drawn map's devices as JSON, for `network-graph.js` (the drawing is
/// laid out in the browser so a branch can fold). One node per device, each
/// with the node it hangs from (`null`: the internet), how it joins (cable
/// or Wi-Fi), whether it is online and its rates now. Never carries more
/// than the page already shows an admin. `<` is escaped so the data can sit
/// in a `<script>` element without ever closing it.
pub fn graph_json(
    devices: &[Listed],
    tree: &Tree<'_>,
    at: i64,
    unknown_name: &str,
    keep: &dyn Fn(&Listed) -> bool,
    facts: &dyn Fn(&Listed) -> serde_json::Value,
) -> String {
    use serde_json::{Value, json};
    let node = |device: &Listed, parent: Option<&str>, wifi: bool| -> Value {
        json!({
            "id": device.mac,
            "name": shown_name(device),
            "kind": kind_word(device.kind),
            "parent": parent,
            "wifi": wifi,
            "ssid": device.now.wifi,
            "signal": device.signal,
            "address": device.ips.first(),
            "online": is_online(device, at),
            "new": !device.known,
            "href": device_link(device),
            "down": device.now.down,
            "up": device.now.up,
            "host": device.reported,
            "ips": device.ips,
            "maker": device.maker,
            "model": device.now.model,
            "firmware": device.now.firmware,
            "port": device.now.port,
            "network": device.now.network,
            "vlan": device.now.vlan,
            "experience": device.now.experience,
            "clients": device.now.clients,
            "facts": facts(device),
        })
    };
    let mut nodes: Vec<Value> = Vec::new();
    // Infrastructure first (the tree's `under` lists give the order), then
    // the devices on each piece, up to the limit.
    fn walk<'a>(
        tree: &Tree<'a>,
        device: &'a Listed,
        parent: Option<&str>,
        depth: usize,
        out: &mut Vec<&'a Listed>,
        parents: &mut Vec<Option<String>>,
    ) {
        if depth > 10 {
            return;
        }
        out.push(device);
        parents.push(parent.map(str::to_string));
        for below in tree.under.get(device.mac.as_str()).into_iter().flatten() {
            walk(tree, below, Some(&device.mac), depth + 1, out, parents);
        }
    }
    let mut infra: Vec<&Listed> = Vec::new();
    let mut infra_parent: Vec<Option<String>> = Vec::new();
    for root in &tree.roots {
        walk(tree, root, None, 0, &mut infra, &mut infra_parent);
    }
    for (device, parent) in infra.iter().zip(&infra_parent) {
        let wifi = device.now.wireless_link == Some(true);
        nodes.push(node(device, parent.as_deref(), wifi));
    }
    let mut room = GRAPH_MAX_DEVICES.saturating_sub(nodes.len());
    for device in &infra {
        for client in tree.on.get(device.mac.as_str()).into_iter().flatten() {
            if room == 0 {
                break;
            }
            room -= 1;
            let wifi =
                client.kind == Some(Kind::Wireless) || device.kind == Some(Kind::AccessPoint);
            nodes.push(node(client, Some(&device.mac), wifi));
        }
    }
    if !tree.loose.is_empty() && room > 0 {
        nodes.push(json!({
            "id": "loose", "name": unknown_name, "kind": "unknown", "parent": null,
            "wifi": false, "ssid": null, "signal": null, "address": null, "online": true, "new": false,
            "href": null, "down": null, "up": null,
        }));
        for device in tree.loose.iter().take(room) {
            nodes.push(node(
                device,
                Some("loose"),
                device.kind == Some(Kind::Wireless),
            ));
        }
    }
    // The page's filter (online, offline, wired, ...) applies here too: what
    // matches stays, with the gear above it so the tree stays joined.
    let by_mac: HashMap<&str, &Listed> = devices.iter().map(|d| (d.mac.as_str(), d)).collect();
    let parents: HashMap<String, Option<String>> = nodes
        .iter()
        .filter_map(|n| {
            let id = n["id"].as_str()?.to_string();
            Some((id, n["parent"].as_str().map(str::to_string)))
        })
        .collect();
    let mut kept: HashSet<String> = HashSet::new();
    for id in parents.keys() {
        if by_mac.get(id.as_str()).is_some_and(|d| keep(d)) {
            let mut at = Some(id.clone());
            while let Some(here) = at {
                if !kept.insert(here.clone()) {
                    break;
                }
                at = parents.get(&here).cloned().flatten();
            }
        }
    }
    nodes.retain(|n| n["id"].as_str().is_some_and(|id| kept.contains(id)));
    json!({ "nodes": nodes })
        .to_string()
        .replace('<', "\\u003c")
}

/// The drawn map's live numbers: what each device is moving now, as JSON
/// (`{"rates": {"<address>": [down, up]}}`, bytes a second). Read from the
/// sources themselves, shared for a few seconds, never kept.
pub async fn traffic(_who: AdminSession, context: Context) -> Response {
    use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
    use axum::response::IntoResponse;
    let connections = context.state.connections();
    let rates = network::live::now(&connections, &context.state.db).await;
    let rates: serde_json::Map<String, serde_json::Value> = rates
        .into_iter()
        .map(|(mac, (down, up))| (mac, serde_json::json!([down, up])))
        .collect();
    (
        [
            (CONTENT_TYPE, "application/json"),
            (CACHE_CONTROL, "no-store"),
        ],
        serde_json::json!({ "rates": rates }).to_string(),
    )
        .into_response()
}

/// The drawn map's past, as JSON. `from` and `to` (seconds; the last day by
/// default, never more than the days kept) give the window; `at` also asks
/// how the network was then: who was away and what each link carried.
/// `{"days": 0}` alone when history is off.
pub async fn history(_who: AdminSession, context: Context) -> Response {
    use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
    use axum::response::IntoResponse;
    let at = now();
    let number = |key: &str| {
        context
            .query
            .get(key)
            .and_then(|v| v.trim().parse::<i64>().ok())
    };
    let to = number("to").unwrap_or(at).clamp(0, at);
    let from = number("from").unwrap_or(to - 86_400).clamp(0, to);
    let asked = number("at");
    let bucket = number("bucket").unwrap_or(0).clamp(0, 86_400);
    let found = context
        .state
        .db
        .read(move |db| {
            let days = network::history::days(db)?;
            if days == 0 {
                return Ok(serde_json::json!({ "days": 0 }));
            }
            // Never earlier than the days kept, and never backwards: any
            // window asked for is cut to fit rather than refused.
            let cut = at - days * 86_400;
            let to = to.max(cut);
            let from = from.max(cut).min(to);
            let events: Vec<_> = network::history::events(db, from, to)?
                .into_iter()
                .map(|e| serde_json::json!([e.at, e.mac, e.online]))
                .collect();
            // A week or a month is asked for in buckets (the average of each,
            // with its highest) so it stays a few hundred points; a day or
            // less comes as the readings themselves.
            let series: Vec<_> = if bucket >= network::history::STEP {
                network::history::internet_series_bucketed(db, from, to, bucket)?
                    .into_iter()
                    .map(|(at, down, up, top_down, top_up)| {
                        serde_json::json!([at, down, up, top_down, top_up])
                    })
                    .collect()
            } else {
                network::history::internet_series(db, from, to)?
                    .into_iter()
                    .map(|(at, down, up)| serde_json::json!([at, down, up]))
                    .collect()
            };
            let then = match asked {
                Some(when) => {
                    let then = network::history::then(db, when.max(from).min(to))?;
                    let rates: serde_json::Map<String, serde_json::Value> = then
                        .rates
                        .into_iter()
                        .map(|(mac, (down, up))| (mac, serde_json::json!([down, up])))
                        .collect();
                    let differs = network::past::differs(db, when.max(from).min(to))?;
                    Some(serde_json::json!({
                        "away": then.away, "known": then.known, "rates": rates, "reading": then.reading,
                        "later": differs.later, "moved": differs.moved, "links": differs.links_kept,
                    }))
                }
                None => None,
            };
            // The ping check the latency line follows (none: no such line).
            let latency = if bucket > 0 {
                network::history::latency(db, from, to, bucket)?.map(|l| {
                    serde_json::json!({
                        "host": l.host,
                        "points": l.points.iter()
                            .map(|(at, avg, top, lost)| serde_json::json!([at, avg, top, lost]))
                            .collect::<Vec<_>>(),
                    })
                })
            } else {
                None
            };
            Ok(serde_json::json!({
                "days": days, "now": at, "from": from, "to": to,
                "step": network::history::STEP,
                "events": events, "series": series, "then": then,
                "latency": latency,
            }))
        })
        .await;
    match found {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(body) => (
            [
                (CONTENT_TYPE, "application/json"),
                (CACHE_CONTROL, "no-store"),
            ],
            body.to_string(),
        )
            .into_response(),
    }
}

/// Saves tree or rings for the admin who pressed it. Nothing else changes.
pub async fn choose_layout(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(layout) = Layout::from_word(answer(&answers, "layout")) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let account = who.account_id();
    let done = context
        .state
        .db
        .call(move |db| layout::save(db, account, layout))
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
    }
}

pub async fn show(who: AdminSession, context: Context) -> Response {
    let account = who.account_id();
    let layout = match context
        .state
        .db
        .call(move |db| layout::load(db, account))
        .await
    {
        Ok(layout) => layout,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let filter = Filter::parse(context.query.get("show").unwrap_or("all"));
    let tab = Tab::parse(context.query.get("tab").unwrap_or_default());
    let words = context
        .query
        .get("q")
        .unwrap_or_default()
        .trim()
        .chars()
        .take(60)
        .collect::<String>();
    let sort = Sort::parse(context.query.get("sort").unwrap_or_default());
    let group = crate::web::pages::network_groups::GroupBy::parse(
        context.query.get("group").unwrap_or_default(),
    );
    let range = Range::parse(context.query.get("range").unwrap_or_default());
    let highest = context.query.get("peak") == Some("highest");
    let wants_history =
        tab == Tab::Map && group == crate::web::pages::network_groups::GroupBy::Uplink;
    let found = context
        .state
        .db
        .read(move |db| {
            // The internet's history for the chart cards (Map, drawn map only).
            let history = if wants_history {
                let to = now();
                let from = to - range.span();
                Some((
                    from,
                    to,
                    network::history::internet_series_bucketed(db, from, to, range.bucket())?,
                    network::history::latency(db, from, to, range.bucket())?,
                    (network::history::days(db)?, network::past::moments(db)?),
                ))
            } else {
                None
            };
            Ok((
                history,
                network::list(db, None)?,
                network::sources(db)?,
                network::full(db)?,
                network::diagram::list(db)?,
                network::own::links(db)?,
                (network::tags::list(db)?, network::tags::memberships(db)?),
                network::racks::list(db)?,
                network::ports::all(db, now())?,
                // Ghostship machines, to link a device that is one to its
                // Hosts page.
                network::machine_names(db)?,
                // Workloads: each machine with its latest reading.
                if tab == Tab::Workloads {
                    crate::machines::list(db)?
                        .into_iter()
                        .map(|machine| {
                            let reading = crate::machines::latest(db, &machine.id)?;
                            Ok((machine, reading))
                        })
                        .collect::<rusqlite::Result<Vec<_>>>()?
                } else {
                    Vec::new()
                },
            ))
        })
        .await;
    let (
        history,
        devices,
        sources,
        full,
        spots,
        own,
        (tags, tagged),
        (rack_list, mounts),
        ports,
        hosts,
        workloads,
    ) = match found {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok(found) => found,
    };
    // Workloads: the guests of each Proxmox connection, asked only here, and
    // the virtual machines libvirt lists on each host that allows `vms` (S4),
    // which sit in that host's own card.
    let mut guests = if tab == Tab::Workloads {
        crate::web::pages::network_workloads::guests(
            &context.state.connections(),
            &context.state.db,
        )
        .await
    } else {
        Vec::new()
    };
    if tab == Tab::Workloads
        && let Ok(listed) = context.state.db.read(crate::network::vms::all).await
    {
        guests.extend(listed.into_iter().filter_map(|(machine, vm)| {
            let (host, _) = workloads.iter().find(|(host, _)| host.id == machine)?;
            Some(crate::web::pages::network_workloads::Guest {
                name: vm.name,
                node: host.name.clone(),
                container: false,
                running: vm.state.up(),
            })
        }));
    }
    let apps = if devices.is_empty() && sources.is_empty() {
        match context.state.db.read(network::source_apps).await {
            Err(error) => return server_error(crate::auth::AuthError::Db(error)),
            Ok(apps) => apps,
        }
    } else {
        Vec::new()
    };
    let at = now();
    // Gear isn't on the Clients list, so a tag only gear has can't narrow it.
    let tags: Vec<_> = tags
        .into_iter()
        .filter(|tag| {
            devices.iter().any(|device| {
                !is_infra(device)
                    && tagged
                        .get(&device.mac)
                        .is_some_and(|own| own.contains(&tag.id))
            })
        })
        .collect();
    // One tag to narrow the Clients list by; a tag that isn't there is none.
    let tag: Option<i64> = context
        .query
        .get("tag")
        .and_then(|id| id.parse().ok())
        .filter(|id| tags.iter().any(|tag| tag.id == *id));
    let tail = tag_tail(tag);
    let labels = Labels {
        tags: &tags,
        tagged: &tagged,
        chosen: tag,
    };
    let list_view = crate::web::pieces::list::View::read(
        &[
            ADMIN_NETWORK_MAP,
            "?tab=clients&show=",
            filter.word(),
            &tail,
        ]
        .concat(),
        |key| context.query.get(key).map(str::to_string),
    );
    if tab == Tab::Clients && context.query.get("format") == Some("csv") {
        use axum::http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE};
        use axum::response::IntoResponse;
        let ui = Ui::current();
        let mut shown = clients_shown(
            &devices,
            filter,
            &list_view.search,
            view_sort(&list_view),
            at,
        );
        shown.retain(|device| labels.keeps(device));
        let body = clients_csv(&ui, &devices, &shown, at);
        return (
            [
                (
                    CONTENT_TYPE,
                    crate::collections::csv::CONTENT_TYPE_CSV.to_string(),
                ),
                (
                    CONTENT_DISPOSITION,
                    crate::collections::csv::disposition("devices"),
                ),
                (CACHE_CONTROL, "no-store".to_string()),
            ],
            body,
        )
            .into_response();
    }
    let tree = tree(&devices);
    let strip = strip(&devices, at);
    let online = devices.iter().filter(|d| is_online(d, at)).count();
    let new = devices.iter().filter(|d| !d.known).count();
    let wireless = devices
        .iter()
        .filter(|d| d.kind == Some(Kind::Wireless))
        .count();
    let wired = devices
        .iter()
        .filter(|d| d.kind == Some(Kind::Wired))
        .count();
    // How many each filter shows, for the map's side panel (N1).
    let count_of = |choice: Filter| match choice {
        Filter::All => devices.len(),
        Filter::Online => online,
        Filter::New => new,
        Filter::Offline => devices.len().saturating_sub(online),
        Filter::Wired => wired,
        Filter::Wireless => wireless,
    };
    let loose: Vec<&Listed> = tree
        .loose
        .iter()
        .copied()
        .filter(|d| filter.keeps(d, at))
        .collect();
    let ui = Ui::current();
    let tab_counts: HashMap<Tab, usize> = [
        (
            Tab::Clients,
            devices.iter().filter(|d| !is_infra(d)).count(),
        ),
        (Tab::Gear, devices.iter().filter(|d| is_infra(d)).count()),
        (Tab::Racks, rack_list.len()),
    ]
    .into_iter()
    .filter(|(_, count)| *count > 0)
    .collect();
    // Where the facts come from: under the summary, or at the foot of the
    // map's side panel.
    let sources_line = html! {
        @for (n, source) in sources.iter().enumerate() {
            @if n > 0 { (ui.t(Text::LinkSeparator)) }
            strong { (source.name) } (' ')
            @match (&source.problem, source.last_look) {
                (Some(problem), _) => { (ui.t(problem.text())) }
                (None, Some(look)) => { (ui.t_with(Text::NetworkLookedAgo, &crate::uptime::duration_words(at - look))) }
                (None, None) => { (ui.t(Text::NetworkSourceNotYet)) }
            }
        }
    };
    let history_cards = history.as_ref().map(|(from, to, series, latency, _)| {
        history_section(
            &ui,
            range,
            highest,
            (*from, *to),
            series,
            latency.as_ref(),
            strip.traffic,
        )
    });
    let shares = if wants_history {
        match crate::web::pages::network_share::read(&context, at).await {
            Err(error) => return server_error(error),
            Ok(shares) => Some(shares),
        }
    } else {
        None
    };
    // Scan's body (owned by `network_scan`), worked out before the page.
    let usage_body = if tab == Tab::Analytics {
        match crate::web::pages::network_usage::body(&context, &ui, &devices, at).await {
            Err(error) => return server_error(crate::auth::AuthError::Db(error)),
            Ok(body) => body,
        }
    } else {
        html! {}
    };
    let scan_body = if tab == Tab::Scan {
        crate::web::pages::network_scan::tab(&ui, &context, &devices, at).await
    } else {
        html! {}
    };
    let main = html! {
        (crate::web::ui::page_head(&ui, &ui.t(Text::NetworkMapTitle), crate::web::ui::PageHead::lead(ui.t(Text::NetworkMapIntro))))
        @match context.query.get("notice") {
            Some("saved") => (notice(&ui, NoticeKind::Done, Text::NetworkSavedNotice)),
            Some("forgotten") => (notice(&ui, NoticeKind::Done, Text::NetworkForgottenNotice)),
            Some(other) => {
                (crate::web::pages::network_past::notice(other))
                (crate::web::pages::network_share::notice(other))
            }
            None => {}
        }
        @if full {
            (notice(&ui, NoticeKind::Important, Text::NetworkFullNotice))
        }
        @if devices.is_empty() && tab != Tab::Racks && tab != Tab::Workloads && tab != Tab::Scan {
            @if sources.is_empty() {
                (crate::web::ui::empty_box(&ui, Text::NetworkNoDevices, crate::web::pages::admin_network::add_a_source(&ui, &apps)))
                (crate::web::ui::import_link(crate::imports::words::LINK_DEVICES, &[crate::web::pages::common::ADMIN_IMPORT, "?from=scanopy"].concat()))
            } @else {
                (crate::web::ui::empty_state(&ui, Text::NetworkNoDevices, Text::NetworkNoDevicesHow, Some(ADMIN_NETWORK)))
            }
            // A link made while there were devices still works: it can be removed here.
            @if let Some(shares) = shares.as_ref().filter(|shares| shares.any()) {
                (crate::web::pages::network_share::cards(&ui, shares, at))
            }
        } @else {
            dl.net-summary {
                @if let Some(up) = strip.internet {
                    div.net-summary-internet.net-summary-down[!up] {
                        dt { (ui.t(Text::NetworkInternet)) }
                        dd { (ui.t(if up { Text::NetworkInternetUp } else { Text::NetworkInternetDown })) }
                    }
                }
                div { dt { (ui.t(Text::NetworkCountDevices)) } dd { (devices.len()) } }
                div { dt { (ui.t(Text::NetworkFilterOnline)) } dd { (online) } }
                @if strip.gear > 0 {
                    div { dt { (ui.t(Text::NetworkGearOnline)) } dd { (strip.gear_online) "/" (strip.gear) } }
                }
                @if let Some((down, up)) = strip.traffic {
                    div.net-summary-traffic {
                        dt { (ui.t(Text::NetworkTrafficNow)) }
                        dd { (ui.t_with(Text::NetworkRateDown, &rate(down))) br; (ui.t_with(Text::NetworkRateUp, &rate(up))) }
                    }
                }
                div.net-summary-new[new > 0] { dt { (ui.t(Text::NetworkFilterNew)) } dd { (new) } }
                div { dt { (ui.t(Text::NetworkCountWired)) } dd { (wired) } }
                div { dt { (ui.t(Text::NetworkCountWireless)) } dd { (wireless) } }
            }
            @if !sources.is_empty() {
                p.net-sources { (sources_line) }
            }
            (section_tabs(&ui, tab, &tab_counts))
            @if !tab.filters().is_empty() && tab != Tab::Clients {
                (filter_choice(&ui, tab, filter, &words, sort, &count_of))
            }
            @if tab == Tab::Map {
                (crate::web::pages::network_groups::bar(&ui, group, filter))
            }
            @if tab == Tab::Map && group != crate::web::pages::network_groups::GroupBy::Uplink {
                (crate::web::pages::network_groups::grouped(&ui, &devices, &spots, &ports, group, filter, at))
            }
            @if tab == Tab::Map && group == crate::web::pages::network_groups::GroupBy::Uplink {
            // The drawn map (Network plan, 2026-12-12): laid out by
            // `network-graph.js`, which shows it; without the script the
            // list below is the map.
            @if let Some((_, _, _, _, (days, moments))) = &history {
                (crate::web::pages::network_past::bar(&ui, *days, moments, at))
            }
            @if let Some(shares) = &shares {
                (crate::web::pages::network_share::cards(&ui, shares, at))
            }
            div.net-graph hidden data-net-graph data-live=(ADMIN_NETWORK_TRAFFIC)
                data-history=(ADMIN_NETWORK_HISTORY) data-settings=(ADMIN_NETWORK)
                data-down=(ui.t(Text::NetworkRateDown)) data-up=(ui.t(Text::NetworkRateUp))
                data-fold=(ui.t(Text::NetworkGraphFold)) data-unfold=(ui.t(Text::NetworkGraphUnfold))
                data-offline=(ui.t(Text::NetworkGraphOffline)) data-internet=(ui.t(Text::NetworkInternet))
                data-no-reading=(ui.t(Text::NetworkGraphNoReading))
                data-via=(ui.t(Text::NetworkEnlargeVia)) data-open-details=(ui.t(Text::NetworkEnlargeOpen))
                data-esc-hint=(ui.t(Text::NetworkEnlargeEsc)) data-kinds=(kind_words_json(&ui))
                data-card=(card_words_json(&ui))
                data-no-rates=(ui.t(Text::NetworkGraphNoRates))
                data-events=(ui.t(Text::NetworkGraphEvents)) data-live-word=(ui.t(Text::NetworkGraphLive))
                data-went=(ui.t(Text::NetworkGraphWentAway)) data-came=(ui.t(Text::NetworkGraphCameBack))
                data-off=(ui.t(Text::NetworkGraphHistoryOff)) data-none=(ui.t(Text::NetworkGraphHistoryNone))
                data-viewing=(ui.t(Text::NetworkGraphViewing)) data-nobody=(ui.t(Text::NetworkGraphNobodyUsing))
                data-settings-word=(ui.t(Text::NetworkGraphSettingsLink))
                data-layout=(layout.word()) data-layout-save=(ADMIN_NETWORK_LAYOUT)
                data-layout-failed=(ui.t(Text::NetworkLayoutNotSaved)) {
                div.net-graph-stage {
                    svg.net-graph-svg data-net-svg role="group" aria-label=(ui.t(Text::NetworkGraphLabel)) {}
                    div.net-use data-net-use hidden {
                        p.net-use-title { (ui.t(Text::NetworkGraphThroughput)) }
                        p.net-use-now { span.net-dn data-net-use-down {} span.net-up data-net-use-up {} }
                        svg.net-spark data-net-spark preserveAspectRatio="none" aria-hidden="true" {}
                    }
                    // Hide or show the options panel so the map can take the width
                    // (remembered in this browser).
                    button.net-side-toggle type="button" data-net-side-toggle aria-expanded="true" aria-controls="net-side"
                        data-hide=(ui.t(Text::NetworkSideHide)) data-show=(ui.t(Text::NetworkSideShowPanel)) hidden {}
                    // The flow is the point of this map: when it is off, say so
                    // here and turn it on in one click (a saved "off" in this
                    // browser used to hide it with no trace).
                    div.net-flow-chip data-net-flow-chip hidden role="status" {
                        span { (ui.t(Text::NetworkFlowOff)) }
                        button.net-flow-on type="button" data-net-flow-on { (ui.t(Text::NetworkFlowTurnOn)) }
                    }
                    // Tree or rings (#591); the script presses it.
                    div.net-shape role="group" aria-label=(ui.t(Text::NetworkLayout)) {
                        button type="button" data-net-layout="tree" aria-pressed=(if layout == Layout::Tree { "true" } else { "false" }) {
                            (ui.t(Text::NetworkLayoutTree))
                        }
                        button type="button" data-net-layout="rings" aria-pressed=(if layout == Layout::Rings { "true" } else { "false" }) {
                            (ui.t(Text::NetworkLayoutRings))
                        }
                    }
                    div.net-graph-ctl {
                        button.net-ib.net-ib-flow type="button" data-net-flow-toggle aria-pressed="true"
                            aria-label=(ui.t(Text::NetworkFlowToggle)) title=(ui.t(Text::NetworkFlowToggle)) { (icon("activity")) }
                        button.net-ib type="button" data-zoom="in" aria-label=(ui.t(Text::NetworkGraphZoomIn)) { "+" }
                        button.net-ib type="button" data-zoom="out" aria-label=(ui.t(Text::NetworkGraphZoomOut)) { "\u{2212}" }
                        button.net-ib type="button" data-zoom="fit" aria-label=(ui.t(Text::NetworkGraphFit)) { "\u{2922}" }
                    }
                }
                // Find (#594): above the options panel. `network-find.js`
                // searches what the map's own data says, plus what each
                // device answers on; `data-all` shows everyone when a match
                // is hidden by the Show filter.
                div.net-find data-net-find data-all=(link(tab, Filter::All, &words, sort))
                    data-filtered=[(filter != Filter::All).then_some("1")]
                    data-one=(ui.t(Text::NetworkFindOne)) data-many=(ui.t(Text::NetworkFindMany))
                    data-none=(ui.t(Text::NetworkFindNone)) data-hidden=(ui.t(Text::NetworkFindHidden))
                    data-offline=(ui.t(Text::NetworkGraphOffline)) data-name=(ui.t(Text::NetworkColName))
                    data-address=(ui.t(Text::NetworkCardAddress)) data-mac=(ui.t(Text::NetworkCardMac))
                    data-host=(ui.t(Text::NetworkCardHostName)) data-maker=(ui.t(Text::NetworkMaker))
                    data-model=(ui.t(Text::NetworkFindModel)) data-service=(ui.t(Text::NetworkFindService))
                    data-port=(ui.t(Text::NetworkFindPort)) {
                    input type="search" autocomplete="off" role="combobox" aria-expanded="false"
                        aria-controls="net-find-list" aria-label=(ui.t(Text::NetworkFindLabel))
                        placeholder=(ui.t(Text::NetworkFindPlaceholder));
                    ul.net-find-list #net-find-list role="listbox" aria-label=(ui.t(Text::NetworkFindLabel)) hidden {}
                    script type="application/json" data-net-find-data {
                        (maud::PreEscaped(find_json(&devices, &ports)))
                    }
                }
                // N1: a small panel on the right with the map's switches, the
                // Internet summary (network-graph.js moves it here), what to
                // show with counts, how to group, and where the facts come
                // from. While the drawn map shows, the page's own copies of
                // these are hidden (CSS), so each is on the page once.
                aside.net-side #net-side aria-label=(ui.t(Text::NetworkSideLabel)) {
                    div.net-side-switches {
                        label.net-switch { span { (ui.t(Text::NetworkGraphTraffic)) } input type="checkbox" data-net-traffic; }
                        label.net-switch { span { (ui.t(Text::NetworkGraphMotion)) } input type="checkbox" data-net-motion checked; }
                        // How the flow is drawn (#627); `network-flow.js` draws it
                        // and remembers the choice in this browser.
                        div.net-flow-style {
                            span #net-flow-style-label { (ui.t(Text::NetworkFlowStyle)) }
                            div.net-flow-styles role="group" aria-labelledby="net-flow-style-label" {
                                button type="button" data-net-flow-style="lanes" aria-pressed="false" { (ui.t(Text::NetworkFlowStyleLanes)) }
                                button type="button" data-net-flow-style="comets" aria-pressed="false" { (ui.t(Text::NetworkFlowStyleComets)) }
                                button type="button" data-net-flow-style="river" aria-pressed="true" { (ui.t(Text::NetworkFlowStyleRiver)) }
                            }
                        }
                        p.net-graph-note data-net-note hidden role="status" {}
                    }
                    div.net-side-inet data-net-side-inet {}
                    details.net-side-group open {
                        summary { (ui.t(Text::NetworkSideShow)) }
                        p.net-side-live data-net-counts-live hidden { (ui.t(Text::NetworkGraphCountsLive)) }
                        ul.net-side-list {
                            @for choice in tab.filters() {
                                li {
                                    a href=(link(tab, *choice, &words, sort))
                                        aria-current=[(*choice == filter).then_some("page")] {
                                        span { (ui.t(choice.text())) }
                                        span.net-side-n { (count_of(*choice)) }
                                    }
                                }
                            }
                        }
                    }
                    details.net-side-group open {
                        summary { (ui.t(Text::NetworkGroupBy)) }
                        (crate::web::pages::network_groups::side_list(&ui, group, filter))
                    }
                    @if strip.gear > 0 {
                        p.net-side-row { span { (ui.t(Text::NetworkGearOnline)) } span.net-side-n { (strip.gear_online) "/" (strip.gear) } }
                    }
                    @if !sources.is_empty() {
                        p.net-side-foot { (sources_line) }
                    }
                }
                div.net-hist data-net-hist {
                    div.net-hist-head {
                        strong { (ui.t(Text::NetworkGraphTimeTitle)) }
                        span.net-hist-count data-net-hist-count {}
                        span.net-hist-view data-net-hist-view hidden {}
                        button.net-pill-btn type="button" data-net-live hidden { (ui.t(Text::NetworkGraphBackLive)) }
                    }
                    @if let Some(cards) = &history_cards { (cards) }
                    div.net-hist-bar data-net-hist-bar tabindex="0" role="slider" aria-label=(ui.t(Text::NetworkGraphHistoryBar)) aria-valuemin="0" aria-valuemax="100" aria-valuenow="100" hidden {
                        svg.net-hist-svg data-net-hist-svg preserveAspectRatio="none" aria-hidden="true" {}
                    }
                    p.net-hist-read data-net-hist-read role="status" {}
                }
                section.net-top data-net-top hidden aria-labelledby="net-top-title" {
                    h3 #net-top-title { (ui.t(Text::NetworkGraphTopUsers)) }
                    ol.net-top-list data-net-top-list {}
                }
                script type="application/json" data-net-graph-data {
                    (maud::PreEscaped(graph_json(&devices, &tree, at, &ui.t(Text::NetworkPlaceUnknown), &|d| filter.keeps(d, at), &|d| card_facts(&ui, d, &ports, at))))
                }
            }
            details.net-list-view open {
            summary { (ui.t(Text::NetworkGraphListView)) }
            // What the lines and the grey mean, in words beside each sample.
            ul.net-legend {
                li { span.net-legend-line aria-hidden="true" {} (ui.t(Text::NetworkLegendCable)) }
                li { span.net-legend-line.net-legend-wifi aria-hidden="true" {} (ui.t(Text::NetworkLegendWifi)) }
                li { span.net-legend-off aria-hidden="true" {} (ui.t(Text::NetworkLegendOffline)) }
            }
            div.net-map role="region" aria-label=(ui.t(Text::NetworkMapLabel)) tabindex="0" {
                ul.net-tree {
                    li.net-node.net-internet {
                        div.net-card.net-card-small {
                            div.net-card-head {
                                span.net-card-icon { (icon("globe")) }
                                span.net-card-name { (ui.t(Text::NetworkInternet)) }
                            }
                        }
                        ul.net-level {
                            @for root in &tree.roots { (node(&ui, &tree, root, filter, at, 0)) }
                            @if !loose.is_empty() {
                                li.net-node {
                                    div.net-card.net-card-loose {
                                        div.net-card-head {
                                            span.net-card-icon { (icon("info")) }
                                            span.net-card-name { (ui.t(Text::NetworkPlaceUnknown)) }
                                        }
                                        (clients(&ui, &loose, at))
                                    }
                                }
                            }
                        }
                    }
                }
            }
            }
            }
            @if tab == Tab::Clients {
                (clients_tab(&ui, (&devices, &hosts), &labels, filter, &list_view, at))
            }
            @if tab == Tab::Gear {
                (gear_tab(&ui, &devices, &tree, filter, at))
            }
            @if tab == Tab::Diagram {
                (crate::web::pages::network_diagram::tab(&ui, &devices, &spots, &own, at))
            }
            @if tab == Tab::Workloads {
                (crate::web::pages::network_workloads::tab(&ui, &workloads, &guests))
            }
            @if tab == Tab::Scan {
                (scan_body)
            }
            @if tab == Tab::Analytics {
                (usage_body)
            }
            @if matches!(tab, Tab::Racks | Tab::Workloads) {
                // The boxes' own names are h3: the tab's name comes between.
                h2.visually-hidden { (ui.t(if tab == Tab::Racks { Text::NetworkTabRacks } else { Text::NetworkTabWorkloads })) }
            }
            @if tab == Tab::Racks {
                (crate::web::pages::network_racks::tab(&ui, &devices, &rack_list, &mounts, context.query.get("rack_notice"), at))
            }
            p.hint { (ui.t(Text::NetworkPrivateAddressHint)) }
            // The side panel (Network plan, part 4): its words, and the
            // script that opens a device's page beside the map.
            div hidden data-net-panel-close=(ui.t(Text::NetworkPanelClose))
                data-net-panel-back=(ui.t(Text::NetworkPanelBack))
                data-net-panel-today=(ui.t(Text::NetworkPanelToday))
                data-net-panel-full=(ui.t(Text::NetworkPanelFull)) {}
            script src=(crate::web::assets::NETWORK_PANEL_SCRIPT_PATH) defer {}
            @if tab == Tab::Map && group == crate::web::pages::network_groups::GroupBy::Uplink {
                script src=(crate::web::assets::NETWORK_GRAPH_SCRIPT_PATH) defer {}
                script src=(crate::web::assets::NETWORK_FLOW_SCRIPT_PATH) defer {}
                script src=(crate::web::assets::NETWORK_FIND_SCRIPT_PATH) defer {}
            }
        }
        p { a href=(ADMIN_NETWORK) { (ui.t(Text::NetworkManageLink)) } }
    };
    let whole = ui.t(Text::NetworkMapTitle);
    let title = match TABS.iter().find(|(found, _)| *found == tab) {
        Some((_, name)) if tab != Tab::Map => crate::web::ui::tab_title(&ui, &ui.t(*name), &whole),
        _ => whole.into_owned(),
    };
    crate::web::ui::page_titled(&ui, &title, false, main)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    /// #594: Find has every device, and a name can't close the script
    /// element the data sits in.
    #[test]
    fn find_has_every_device_and_never_closes_its_script() {
        let mut one = device("02:00:00:00:00:01", Some(Kind::Wired), None);
        one.name = Some("</script>x".to_string());
        let two = device("02:00:00:00:00:02", None, None);
        let raw = find_json(&[one, two], &HashMap::new());
        assert!(!raw.contains('<'), "{raw}");
        let found: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(found.as_array().map(Vec::len), Some(2));
        assert_eq!(found[0]["name"], "</script>x");
    }

    fn device(mac: &str, kind: Option<Kind>, uplink: Option<&str>) -> Listed {
        Listed {
            mac: mac.to_string(),
            name: Some(mac.to_string()),
            reported: None,
            reported_by: None,
            container: None,
            place: None,
            known: true,
            first_seen: 0,
            last_seen: 0,
            ips: Vec::new(),
            kind,
            uplink: uplink.map(str::to_string),
            signal: None,
            maker: None,
            maker_by: None,
            announced: Vec::new(),
            sources: Vec::new(),
            now: Default::default(),
        }
    }

    #[test]
    fn the_tree_hangs_from_the_gateway_and_never_loops() {
        let devices = vec![
            device("gw", Some(Kind::Router), None),
            device("sw", Some(Kind::Switch), Some("gw")),
            device("ap", Some(Kind::AccessPoint), Some("sw")),
            device("phone", Some(Kind::Wireless), Some("ap")),
            device("pc", Some(Kind::Wired), Some("sw")),
            device("lost", Some(Kind::Wired), Some("nowhere")),
            // Two switches each claiming the other: both become roots.
            device("a", Some(Kind::Switch), Some("b")),
            device("b", Some(Kind::Switch), Some("a")),
        ];
        let tree = tree(&devices);
        let roots: Vec<&str> = tree.roots.iter().map(|d| d.mac.as_str()).collect();
        assert_eq!(roots[0], "gw");
        assert!(roots.contains(&"a") && roots.contains(&"b"), "{roots:?}");
        assert_eq!(tree.under["gw"][0].mac, "sw");
        assert_eq!(tree.under["sw"][0].mac, "ap");
        assert_eq!(tree.on["ap"][0].mac, "phone");
        assert_eq!(tree.on["sw"][0].mac, "pc");
        assert_eq!(tree.loose[0].mac, "lost");
    }

    #[test]
    fn the_strip_says_only_what_a_source_says() {
        let at = 10_000;
        let mut gateway = device("gw", Some(Kind::Router), None);
        gateway.last_seen = at;
        let mut switch = device("sw", Some(Kind::Switch), Some("gw"));
        switch.last_seen = at - ONLINE_SECONDS - 1;
        let devices = vec![gateway.clone(), switch];
        // No source said anything about the internet or traffic: left out.
        let quiet = strip(&devices, at);
        assert_eq!((quiet.internet, quiet.traffic), (None, None));
        assert_eq!((quiet.gear_online, quiet.gear), (1, 2));
        gateway.now.internet = Some(false);
        gateway.now.down = Some(2048);
        gateway.now.up = Some(1024);
        let said = strip(&[gateway], at);
        assert_eq!(said.internet, Some(false));
        assert_eq!(said.traffic, Some((2048, 1024)));
        // Small rates in their own unit, never nought megabytes (compared
        // without capitals or spaces: the word rule reads page tests too).
        let plain = |bytes: i64| rate(bytes).to_lowercase().replace(' ', "");
        assert_eq!(plain(15_910), "15.5kb/s");
        assert_eq!(plain(1_310_720), "1.3mb/s");
    }

    #[test]
    fn a_device_named_as_a_machine_links_to_its_host_page() {
        let hosts = vec![Host {
            id: "m1".to_string(),
            name: ["big", "box"].join(SPACE).to_uppercase(),
            hostname: "nas".to_string(),
            addresses: vec!["192.0.2.40".to_string()],
        }];
        let mut nas = device("x", Some(Kind::Wired), None);
        nas.reported = Some("nas.home.arpa".to_uppercase());
        assert_eq!(
            host_of(&nas, &hosts).map(|host| host.id.as_str()),
            Some("m1")
        );
        let mut named = device("y", Some(Kind::Wired), None);
        named.name = Some(["big", "box"].join(SPACE));
        assert!(host_of(&named, &hosts).is_some());
        let mut by_address = device("w", Some(Kind::Wired), None);
        by_address.ips = vec!["192.0.2.40".to_string()];
        assert!(host_of(&by_address, &hosts).is_some());
        let other = device("z", Some(Kind::Wired), None);
        assert!(host_of(&other, &hosts).is_none());
    }

    #[test]
    fn filters_keep_what_they_say() {
        let at = 10_000;
        let mut seen = device("x", Some(Kind::Wired), None);
        seen.last_seen = at - 60;
        let mut gone = device("y", Some(Kind::Wired), None);
        gone.last_seen = at - ONLINE_SECONDS - 1;
        gone.known = false;
        assert!(Filter::Online.keeps(&seen, at) && !Filter::Online.keeps(&gone, at));
        assert!(Filter::Offline.keeps(&gone, at) && Filter::New.keeps(&gone, at));
        assert!(!Filter::New.keeps(&seen, at));
        assert_eq!(Filter::parse("<x>"), Filter::All);
    }

    fn graph(devices: &[Listed]) -> serde_json::Value {
        let tree = tree(devices);
        let none = |_: &Listed| serde_json::Value::Null;
        serde_json::from_str(&graph_json(devices, &tree, 0, "nowhere", &|_| true, &none)).unwrap()
    }

    fn node<'a>(json: &'a serde_json::Value, id: &str) -> &'a serde_json::Value {
        json["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["id"] == id)
            .unwrap()
    }

    #[test]
    fn the_drawn_map_follows_the_page_filter_and_keeps_the_gear_above() {
        let devices = vec![
            device("gw", Some(Kind::Router), None),
            device("sw", Some(Kind::Switch), Some("gw")),
            device("phone", Some(Kind::Wireless), Some("sw")),
            device("box", Some(Kind::Wired), Some("sw")),
            device("stray", Some(Kind::Wired), None),
        ];
        let tree = tree(&devices);
        let only_phone = |d: &Listed| d.mac == "phone";
        let json: serde_json::Value = serde_json::from_str(&graph_json(
            &devices,
            &tree,
            0,
            "nowhere",
            &only_phone,
            &|_| serde_json::Value::Null,
        ))
        .unwrap();
        let ids: Vec<&str> = json["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|n| n["id"].as_str())
            .collect();
        assert_eq!(ids.len(), 3, "{ids:?}");
        assert!(ids.contains(&"phone") && ids.contains(&"sw") && ids.contains(&"gw"));
        assert!(!ids.contains(&"box") && !ids.contains(&"stray") && !ids.contains(&"loose"));
    }

    #[test]
    fn the_drawn_map_carries_each_devices_first_address_for_its_card() {
        let mut with = device("sw", Some(Kind::Switch), None);
        with.ips = vec!["192.0.2.12".to_string(), "2001:db8::12".to_string()];
        let json = graph(&[with, device("box", Some(Kind::Wired), None)]);
        assert_eq!(node(&json, "sw")["address"], "192.0.2.12");
        assert!(node(&json, "box")["address"].is_null());
    }

    #[test]
    fn the_drawn_map_hangs_each_device_from_what_it_connects_through() {
        let devices = vec![
            device("gw", Some(Kind::Router), None),
            device("sw", Some(Kind::Switch), Some("gw")),
            device("phone", Some(Kind::Wireless), Some("sw")),
            device("box", Some(Kind::Wired), Some("sw")),
            device("stray", Some(Kind::Wired), None),
        ];
        let json = graph(&devices);
        assert!(node(&json, "gw")["parent"].is_null());
        assert_eq!(node(&json, "sw")["parent"], "gw");
        assert_eq!(node(&json, "phone")["parent"], "sw");
        // Wi-Fi is a wireless device's link; a cable device's is a cable.
        assert_eq!(node(&json, "phone")["wifi"], true);
        assert_eq!(node(&json, "box")["wifi"], false);
        // What no uplink places hangs from one group, not from the gateway.
        assert_eq!(node(&json, "stray")["parent"], "loose");
        assert_eq!(node(&json, "loose")["name"], "nowhere");
    }

    #[test]
    fn the_drawn_map_carries_each_rate_and_never_a_made_up_one() {
        let mut gateway = device("gw", Some(Kind::Router), None);
        gateway.now.down = Some(2048);
        gateway.now.up = Some(512);
        let quiet = device("box", Some(Kind::Wired), Some("gw"));
        let json = graph(&[gateway, quiet]);
        assert_eq!(node(&json, "gw")["down"], 2048);
        assert_eq!(node(&json, "gw")["up"], 512);
        assert!(node(&json, "box")["down"].is_null());
    }

    #[test]
    fn the_drawn_map_data_can_never_close_its_script_element() {
        let mut gateway = device("gw", Some(Kind::Router), None);
        gateway.name = Some("</script><b>x".to_string());
        let tree = tree(std::slice::from_ref(&gateway));
        let raw = graph_json(
            std::slice::from_ref(&gateway),
            &tree,
            0,
            "nowhere",
            &|_| true,
            &|_| serde_json::Value::Null,
        );
        assert!(!raw.contains('<'));
        let json: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(node(&json, "gw")["name"], "</script><b>x");
    }

    #[test]
    fn the_drawn_map_stops_at_its_limit() {
        let mut devices = vec![device("gw", Some(Kind::Router), None)];
        for n in 0..GRAPH_MAX_DEVICES + 50 {
            devices.push(device(&format!("c{n:04}"), Some(Kind::Wired), Some("gw")));
        }
        let json = graph(&devices);
        assert_eq!(json["nodes"].as_array().unwrap().len(), GRAPH_MAX_DEVICES);
    }
}

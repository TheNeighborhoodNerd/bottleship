//! The network page (2026-11-25: "Network needs a complete redesign and
//! it need to be in the side bar as one of the main pages"): the home
//! network as UniFi draws it, a tree from the internet down. The gateway
//! first, then each switch and access point as a card with the devices on
//! it, each with its kind, whether it is online and whether it is new. A
//! summary across the top, filters (all, online, new, offline), and the same
//! devices as a table for screen readers and for sorting by eye.
//!
//! Admins only: names and addresses are household members' data. Naming,
//! placing and forgetting devices stays in Settings → Network
//! ([`super::admin_network`]). Drawn by the server as nested lists, so it is
//! a real tree without JavaScript, and reads as one.

use std::collections::{HashMap, HashSet};

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::AdminSession;
use crate::integrations::devices::{Kind, Now};
use crate::network::{self, Listed};
use crate::web::pages::common::{
    ADMIN_CONNECTIONS, ADMIN_NETWORK, ADMIN_NETWORK_DEVICE, ADMIN_NETWORK_HISTORY,
    ADMIN_NETWORK_MAP, ADMIN_NETWORK_TRAFFIC, server_error,
};
use crate::web::shell::icon;
use crate::web::text::Text;
use crate::web::ui::{NoticeKind, Ui, notice, page};
use crate::web::{Context, now};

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
    // Gateways first, then switches, then access points, then by name.
    ordered.sort_by_key(|device| {
        (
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
            span.net-dot.net-dot-on[online] {
                span.visually-hidden { (ui.t(if online { Text::NetworkOnline } else { Text::NetworkOffline })) }
            }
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
                    span.net-dot.net-dot-on[is_online(device, at)] {
                        span.visually-hidden { (ui.t(if is_online(device, at) { Text::NetworkOnline } else { Text::NetworkOffline })) }
                    }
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Map,
    /// Reserved beside Map (UI overhaul N4): not set up yet, and says so.
    Analytics,
    Clients,
    Gear,
    Diagram,
    Racks,
    Workloads,
}

const TABS: [(Tab, Text); 7] = [
    (Tab::Map, Text::NetworkTabMap),
    (Tab::Analytics, Text::NetworkTabAnalytics),
    (Tab::Clients, Text::NetworkTabClients),
    (Tab::Gear, Text::NetworkTabGear),
    (Tab::Diagram, Text::NetworkTabDiagram),
    (Tab::Racks, Text::NetworkTabRacks),
    (Tab::Workloads, Text::NetworkTabWorkloads),
];

impl Tab {
    fn parse(word: &str) -> Self {
        match word {
            "analytics" => Self::Analytics,
            "clients" => Self::Clients,
            "gear" => Self::Gear,
            "diagram" => Self::Diagram,
            "racks" => Self::Racks,
            "workloads" => Self::Workloads,
            _ => Self::Map,
        }
    }

    fn link(self) -> &'static str {
        match self {
            Self::Map => ADMIN_NETWORK_MAP,
            Self::Analytics => "/admin/network-map?tab=analytics",
            Self::Clients => "/admin/network-map?tab=clients",
            Self::Gear => "/admin/network-map?tab=gear",
            Self::Diagram => "/admin/network-map?tab=diagram",
            Self::Racks => "/admin/network-map?tab=racks",
            Self::Workloads => "/admin/network-map?tab=workloads",
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Map => "map",
            Self::Analytics => "analytics",
            Self::Clients => "clients",
            Self::Gear => "gear",
            Self::Diagram => "diagram",
            Self::Racks => "racks",
            Self::Workloads => "workloads",
        }
    }

    /// The filters that mean something on this tab.
    fn filters(self) -> &'static [Filter] {
        match self {
            Self::Gear => &[Filter::All, Filter::Online, Filter::Offline],
            Self::Analytics | Self::Diagram | Self::Racks | Self::Workloads => &[],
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

/// The Clients tab: everything that isn't network gear, searchable,
/// filtered and sorted by the column links.
fn clients_tab(
    ui: &Ui,
    devices: &[Listed],
    filter: Filter,
    words: &str,
    sort: Sort,
    at: i64,
) -> Markup {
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
    let heading = |column: Sort, text: Text| {
        html! {
            th scope="col" aria-sort=[(column == sort).then_some(if column == Sort::Seen || column == Sort::Signal { "descending" } else { "ascending" })] {
                a href=(link(Tab::Clients, filter, words, column)) { (ui.t(text)) }
            }
        }
    };
    html! {
        form.net-search method="get" action=(ADMIN_NETWORK_MAP) role="search" {
            input type="hidden" name="tab" value="clients";
            input type="hidden" name="show" value=(filter.word());
            input type="hidden" name="sort" value=(sort.word());
            div.field {
                label.label for="net-q" { (ui.t(Text::NetworkSearchLabel)) }
                input.text-input type="search" #net-q name="q" value=(words) maxlength="60";
            }
            (crate::web::ui::submit_button(ui, Text::NetworkSearchButton))
        }
        @if shown.is_empty() {
            p { (ui.t(Text::NetworkNoneMatch)) }
        } @else {
            div.table-wrap tabindex="0" role="region" aria-label=(ui.t(Text::NetworkTabClients)) {
                table.net-clients {
                    thead { tr {
                        (heading(Sort::Name, Text::NetworkColName))
                        th scope="col" { (ui.t(Text::NetworkColAddresses)) }
                        (heading(Sort::Through, Text::NetworkColUplink))
                        (heading(Sort::Signal, Text::NetworkColSignal))
                        th scope="col" { (ui.t(Text::NetworkColExperience)) }
                        th scope="col" { (ui.t(Text::NetworkColRates)) }
                        th scope="col" { (ui.t(Text::NetworkColConnectedFor)) }
                        th scope="col" { (ui.t(Text::NetworkColPlace)) }
                        (heading(Sort::Seen, Text::NetworkColLastSeen))
                    } }
                    tbody {
                        @for device in &shown {
                            @let online = is_online(device, at);
                            tr {
                                th scope="row" {
                                    (icon(kind_icon(device.kind)))
                                    (' ')
                                    a href=(device_link(device)) { bdi { (shown_name(device)) } }
                                    span.net-dot.net-dot-on[online] {
                                        span.visually-hidden { (ui.t(if online { Text::NetworkOnline } else { Text::NetworkOffline })) }
                                    }
                                    @if !device.known { (' ') span.net-new { (ui.t(Text::NetworkNewBadge)) } }
                                }
                                td { @for (index, ip) in device.ips.iter().enumerate() { @if index > 0 { br; } code { (ip) } } }
                                td {
                                    @if let Some(name) = through(device, devices) { bdi { (name) } }
                                    // The Wi-Fi network, or the switch port.
                                    @if let Some(wifi) = &device.now.wifi {
                                        br; span.net-sub { bdi { (wifi) } }
                                    } @else if let Some(port) = device.now.port {
                                        br; span.net-sub { (ui.t_with(Text::NetworkPortValue, &port.to_string())) }
                                    }
                                    // The network (VLAN) it is on, when the source says (Scanopy L3).
                                    @if device.now.network.is_some() || device.now.vlan.is_some() {
                                        br; span.net-sub { (network_words(ui, &device.now)) }
                                    }
                                }
                                td { @if let Some(signal) = device.signal { (ui.t_with(Text::NetworkSignalValue, &signal.to_string())) } }
                                td { @if let Some(experience) = device.now.experience { (ui.t_with(Text::NetworkExperienceValue, &experience.to_string())) } }
                                td { (rates(ui, &device.now)) }
                                td { @if let (Some(uptime), true) = (device.now.uptime, online) { (crate::uptime::duration_words(uptime)) } }
                                td { @if let Some(place) = &device.place { bdi { (place) } } }
                                td { (crate::web::pages::admin_network::when(ui, device.last_seen)) }
                            }
                        }
                    }
                }
            }
        }
    }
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
            div.table-wrap tabindex="0" role="region" aria-label=(ui.t(Text::NetworkTabGear)) {
                table.net-gear {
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
                                    span.net-dot.net-dot-on[online] {
                                        span.visually-hidden { (ui.t(if online { Text::NetworkOnline } else { Text::NetworkOffline })) }
                                    }
                                }
                                td { @if let Some(kind) = device.kind { (ui.t(crate::web::pages::admin_network::kind_text(kind))) } }
                                td { @if let Some(ip) = device.ips.first() { code { (ip) } } }
                                td {
                                    @if let Some(model) = &device.now.model { bdi { (model) } }
                                    @else if let Some(maker) = &device.maker { bdi { (maker) } }
                                }
                                td { @if let Some(firmware) = &device.now.firmware { code { (firmware) } } }
                                // The source's own count when it gives one (it
                                // knows clients Bottleship doesn't list).
                                td { (device.now.clients.unwrap_or_else(|| tree.on.get(device.mac.as_str()).map_or(0, Vec::len) as i64)) }
                                td { @if let (Some(uptime), true) = (device.now.uptime, online) { (crate::uptime::duration_words(uptime)) } }
                                td { (crate::web::pages::admin_network::when(ui, device.last_seen)) }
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
            "online": is_online(device, at),
            "new": !device.known,
            "href": device_link(device),
            "down": device.now.down,
            "up": device.now.up,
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
            "wifi": false, "ssid": null, "signal": null, "online": true, "new": false,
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
                    Some(serde_json::json!({ "away": then.away, "rates": rates, "reading": then.reading }))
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

pub async fn show(_who: AdminSession, context: Context) -> Response {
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
    let found = context
        .state
        .db
        .read(move |db| {
            Ok((
                network::list(db, None)?,
                network::sources(db)?,
                network::full(db)?,
                network::diagram::list(db)?,
                network::racks::list(db)?,
                network::ports::all(db, now())?,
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
    let (devices, sources, full, spots, (rack_list, mounts), ports, workloads) = match found {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok(found) => found,
    };
    // Workloads: the guests of each Proxmox connection, asked only here.
    let guests = if tab == Tab::Workloads {
        crate::web::pages::network_workloads::guests(
            &context.state.connections(),
            &context.state.db,
        )
        .await
    } else {
        Vec::new()
    };
    let at = now();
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
    let main = html! {
        (crate::web::ui::page_head(&ui, &ui.t(Text::NetworkMapTitle), crate::web::ui::PageHead::lead(ui.t(Text::NetworkMapIntro))))
        @match context.query.get("notice") {
            Some("saved") => (notice(&ui, NoticeKind::Done, Text::NetworkSavedNotice)),
            Some("forgotten") => (notice(&ui, NoticeKind::Done, Text::NetworkForgottenNotice)),
            _ => {}
        }
        @if full {
            (notice(&ui, NoticeKind::Important, Text::NetworkFullNotice))
        }
        @if tab == Tab::Analytics {
            (crate::web::ui::tabs(&ui, Text::NetworkTabsLabel, &TABS.map(|(tab, words)| (tab.link(), words)), tab.link()))
            (crate::web::ui::empty_state(&ui, Text::NetworkAnalyticsNone, Text::NetworkAnalyticsHow, Some(ADMIN_NETWORK)))
        } @else if devices.is_empty() && tab != Tab::Racks && tab != Tab::Workloads {
            @if sources.is_empty() {
                (crate::web::ui::empty_state(&ui, Text::NetworkNoDevices, Text::NetworkNoDevicesHow, Some(ADMIN_CONNECTIONS)))
            } @else {
                (crate::web::ui::empty_state(&ui, Text::NetworkNoDevices, Text::NetworkNoDevicesHow, Some(ADMIN_NETWORK)))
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
            (crate::web::ui::tabs(&ui, Text::NetworkTabsLabel, &TABS.map(|(tab, words)| (tab.link(), words)), tab.link()))
            nav.net-filters aria-label=(ui.t(Text::NetworkFiltersLabel)) {
                ul {
                    @for choice in tab.filters() {
                        li {
                            a href=(link(tab, *choice, &words, sort))
                                aria-current=[(*choice == filter).then_some("page")] {
                                (ui.t(choice.text()))
                            }
                        }
                    }
                }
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
            div.net-graph hidden data-net-graph data-live=(ADMIN_NETWORK_TRAFFIC)
                data-history=(ADMIN_NETWORK_HISTORY) data-settings=(ADMIN_NETWORK)
                data-down=(ui.t(Text::NetworkRateDown)) data-up=(ui.t(Text::NetworkRateUp))
                data-fold=(ui.t(Text::NetworkGraphFold)) data-unfold=(ui.t(Text::NetworkGraphUnfold))
                data-offline=(ui.t(Text::NetworkGraphOffline)) data-internet=(ui.t(Text::NetworkInternet))
                data-no-rates=(ui.t(Text::NetworkGraphNoRates))
                data-events=(ui.t(Text::NetworkGraphEvents)) data-live-word=(ui.t(Text::NetworkGraphLive))
                data-went=(ui.t(Text::NetworkGraphWentAway)) data-came=(ui.t(Text::NetworkGraphCameBack))
                data-off=(ui.t(Text::NetworkGraphHistoryOff)) data-none=(ui.t(Text::NetworkGraphHistoryNone))
                data-viewing=(ui.t(Text::NetworkGraphViewing)) data-nobody=(ui.t(Text::NetworkGraphNobodyUsing))
                data-settings-word=(ui.t(Text::NetworkGraphSettingsLink)) {
                div.net-graph-stage {
                    svg.net-graph-svg data-net-svg role="group" aria-label=(ui.t(Text::NetworkGraphLabel)) {}
                    div.net-use data-net-use hidden {
                        p.net-use-title { (ui.t(Text::NetworkGraphThroughput)) }
                        p.net-use-now { span.net-dn data-net-use-down {} span.net-up data-net-use-up {} }
                        svg.net-spark data-net-spark preserveAspectRatio="none" aria-hidden="true" {}
                    }
                    div.net-graph-ctl {
                        button.net-ib type="button" data-zoom="in" aria-label=(ui.t(Text::NetworkGraphZoomIn)) { "+" }
                        button.net-ib type="button" data-zoom="out" aria-label=(ui.t(Text::NetworkGraphZoomOut)) { "\u{2212}" }
                        button.net-ib type="button" data-zoom="fit" aria-label=(ui.t(Text::NetworkGraphFit)) { "\u{2922}" }
                    }
                }
                // N1: a small panel on the right with the map's switches, the
                // Internet summary (network-graph.js moves it here), what to
                // show with counts, how to group, and where the facts come
                // from. While the drawn map shows, the page's own copies of
                // these are hidden (CSS), so each is on the page once.
                aside.net-side aria-label=(ui.t(Text::NetworkSideLabel)) {
                    div.net-side-switches {
                        label.net-switch { span { (ui.t(Text::NetworkGraphTraffic)) } input type="checkbox" data-net-traffic; }
                        label.net-switch { span { (ui.t(Text::NetworkGraphMotion)) } input type="checkbox" data-net-motion checked; }
                        p.net-graph-note data-net-note hidden role="status" {}
                    }
                    div.net-side-inet data-net-side-inet {}
                    details.net-side-group open {
                        summary { (ui.t(Text::NetworkSideShow)) }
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
                    div.net-chart data-net-chart hidden
                        data-label=(ui.t(Text::NetworkGraphChartLabel))
                        data-r1=(ui.t(Text::NetworkGraphRangeHour)) data-r2=(ui.t(Text::NetworkGraphRangeDay))
                        data-r3=(ui.t(Text::NetworkGraphRangeWeek)) data-r4=(ui.t(Text::NetworkGraphRangeMonth))
                        data-avg=(ui.t(Text::NetworkGraphAverage)) data-peak=(ui.t(Text::NetworkGraphPeak))
                        data-panel=(ui.t(Text::NetworkGraphPanelTitle)) data-through=(ui.t(Text::NetworkGraphPanelThroughput))
                        data-latency=(ui.t(Text::NetworkGraphLatency)) data-latency-to=(ui.t(Text::NetworkGraphLatencyTo))
                        data-loss=(ui.t(Text::NetworkGraphPacketLoss)) data-no-latency=(ui.t(Text::NetworkGraphNoLatency))
                        data-ok=(ui.t(Text::NetworkGraphLegendOnline)) data-slow=(ui.t(Text::NetworkGraphLegendSlow))
                        data-off=(ui.t(Text::NetworkGraphLegendOffline)) data-percent=(ui.t(Text::NetworkGraphPercent)) {}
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
                    (maud::PreEscaped(graph_json(&devices, &tree, at, &ui.t(Text::NetworkPlaceUnknown), &|d| filter.keeps(d, at))))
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
                (clients_tab(&ui, &devices, filter, &words, sort, at))
            }
            @if tab == Tab::Gear {
                (gear_tab(&ui, &devices, &tree, filter, at))
            }
            @if tab == Tab::Diagram {
                (crate::web::pages::network_diagram::tab(&ui, &devices, &spots, at))
            }
            @if tab == Tab::Workloads {
                (crate::web::pages::network_workloads::tab(&ui, &workloads, &guests))
            }
            @if tab == Tab::Racks {
                (crate::web::pages::network_racks::tab(&ui, &devices, &rack_list, &mounts, context.query.get("rack_notice"), at))
            }
            p.hint { (ui.t(Text::NetworkPrivateAddressHint)) }
            // The side panel (Network plan, part 4): its words, and the
            // script that opens a device's page beside the map.
            div hidden data-net-panel-close=(ui.t(Text::NetworkPanelClose))
                data-net-panel-full=(ui.t(Text::NetworkPanelFull)) {}
            script src=(crate::web::assets::NETWORK_PANEL_SCRIPT_PATH) defer {}
            @if tab == Tab::Map && group == crate::web::pages::network_groups::GroupBy::Uplink {
                script src=(crate::web::assets::NETWORK_GRAPH_SCRIPT_PATH) defer {}
            }
        }
        p { a href=(ADMIN_NETWORK) { (ui.t(Text::NetworkManageLink)) } }
    };
    page(&ui, Text::NetworkMapTitle, false, main)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn device(mac: &str, kind: Option<Kind>, uplink: Option<&str>) -> Listed {
        Listed {
            mac: mac.to_string(),
            name: Some(mac.to_string()),
            reported: None,
            reported_by: None,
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
        serde_json::from_str(&graph_json(devices, &tree, 0, "nowhere", &|_| true)).unwrap()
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
        let json: serde_json::Value =
            serde_json::from_str(&graph_json(&devices, &tree, 0, "nowhere", &only_phone)).unwrap();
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
        let raw = graph_json(std::slice::from_ref(&gateway), &tree, 0, "nowhere", &|_| {
            true
        });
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

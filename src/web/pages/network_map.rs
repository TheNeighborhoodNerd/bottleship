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
    ADMIN_CONNECTIONS, ADMIN_NETWORK, ADMIN_NETWORK_DEVICE, ADMIN_NETWORK_MAP, server_error,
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

    fn word(self) -> &'static str {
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

    fn keeps(self, device: &Listed, at: i64) -> bool {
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

fn kind_icon(kind: Option<Kind>) -> &'static str {
    match kind {
        Some(Kind::Router) => "router",
        Some(Kind::Switch) => "network",
        Some(Kind::AccessPoint) => "wifi",
        Some(Kind::Wireless) => "smartphone",
        Some(Kind::Wired) | None => "monitor",
    }
}

fn device_link(device: &Listed) -> String {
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
    Clients,
    Gear,
}

const TABS: [(Tab, Text); 3] = [
    (Tab::Map, Text::NetworkTabMap),
    (Tab::Clients, Text::NetworkTabClients),
    (Tab::Gear, Text::NetworkTabGear),
];

impl Tab {
    fn parse(word: &str) -> Self {
        match word {
            "clients" => Self::Clients,
            "gear" => Self::Gear,
            _ => Self::Map,
        }
    }

    fn link(self) -> &'static str {
        match self {
            Self::Map => ADMIN_NETWORK_MAP,
            Self::Clients => "/admin/network-map?tab=clients",
            Self::Gear => "/admin/network-map?tab=gear",
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Map => "map",
            Self::Clients => "clients",
            Self::Gear => "gear",
        }
    }

    /// The filters that mean something on this tab.
    fn filters(self) -> &'static [Filter] {
        match self {
            Self::Gear => &[Filter::All, Filter::Online, Filter::Offline],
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
    let found = context
        .state
        .db
        .read(move |db| {
            Ok((
                network::list(db, None)?,
                network::sources(db)?,
                network::full(db)?,
            ))
        })
        .await;
    let (devices, sources, full) = match found {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok(found) => found,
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
    let loose: Vec<&Listed> = tree
        .loose
        .iter()
        .copied()
        .filter(|d| filter.keeps(d, at))
        .collect();
    let ui = Ui::current();
    let main = html! {
        (crate::web::ui::page_head(&ui, &ui.t(Text::NetworkMapTitle), crate::web::ui::PageHead::lead(ui.t(Text::NetworkMapIntro))))
        @if full {
            (notice(&ui, NoticeKind::Important, Text::NetworkFullNotice))
        }
        @if devices.is_empty() {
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
                p.net-sources {
                    @for (n, source) in sources.iter().enumerate() {
                        @if n > 0 { (ui.t(Text::LinkSeparator)) }
                        strong { (source.name) } (' ')
                        @match (&source.problem, source.last_look) {
                            (Some(problem), _) => { (ui.t(problem.text())) }
                            (None, Some(look)) => { (ui.t_with(Text::NetworkLookedAgo, &crate::uptime::duration_words(at - look))) }
                            (None, None) => { (ui.t(Text::NetworkSourceNotYet)) }
                        }
                    }
                }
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
            @if tab == Tab::Clients {
                (clients_tab(&ui, &devices, filter, &words, sort, at))
            }
            @if tab == Tab::Gear {
                (gear_tab(&ui, &devices, &tree, filter, at))
            }
            p.hint { (ui.t(Text::NetworkPrivateAddressHint)) }
            // The side panel (Network plan, part 4): its words, and the
            // script that opens a device's page beside the map.
            div hidden data-net-panel-close=(ui.t(Text::NetworkPanelClose))
                data-net-panel-full=(ui.t(Text::NetworkPanelFull)) {}
            script src=(crate::web::assets::NETWORK_PANEL_SCRIPT_PATH) defer {}
        }
        p { a href=(ADMIN_NETWORK) { (ui.t(Text::NetworkManageLink)) } }
    };
    page(&ui, Text::NetworkMapTitle, false, main)
}

#[cfg(test)]
mod tests {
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
}

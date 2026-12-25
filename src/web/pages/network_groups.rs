//! The network map grouped by network, kind or place, with the devices in
//! each group sorted into roles (Scanopy port: its "L3 logical" view, laid
//! out as approved in mockup A, 2026-12-13). Drawn by the server, so it
//! needs no script: groups sit side by side across the width, roles fold,
//! and each device is a `details` card that grows across its group when
//! opened (the rest dim, in CSS).

use std::collections::{BTreeMap, HashMap};

use maud::{Markup, html};

use crate::network::Listed;
use crate::network::diagram::{NodeType, Spot, address_line, node_type};
use crate::web::pages::admin_network::{announced_text, app_link, kind_text};
use crate::web::pages::common::ADMIN_NETWORK_MAP;
use crate::web::pages::network_map::{Filter, device_link, is_online, network_words, shown_name};
use crate::web::shell::icon;
use crate::web::text::Text;
use crate::web::ui::Ui;

/// How the Map tab is drawn: the uplink map, or grouped (`?group=`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupBy {
    Uplink,
    Network,
    Kind,
    Place,
}

const CHOICES: [(GroupBy, Text); 4] = [
    (GroupBy::Uplink, Text::NetworkGroupUplink),
    (GroupBy::Network, Text::NetworkGroupNetwork),
    (GroupBy::Kind, Text::NetworkGroupKind),
    (GroupBy::Place, Text::NetworkGroupPlace),
];

impl GroupBy {
    pub fn parse(word: &str) -> Self {
        match word {
            "network" => Self::Network,
            "kind" => Self::Kind,
            "place" => Self::Place,
            _ => Self::Uplink,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Self::Uplink => "uplink",
            Self::Network => "network",
            Self::Kind => "kind",
            Self::Place => "place",
        }
    }
}

/// The roles inside a group, in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Role {
    Gear,
    Servers,
    Computers,
    Media,
    Printers,
    Phones,
    Other,
}

fn role(kind: NodeType) -> Role {
    match kind {
        NodeType::Router | NodeType::Switch | NodeType::AccessPoint => Role::Gear,
        NodeType::Server | NodeType::Storage => Role::Servers,
        NodeType::Computer => Role::Computers,
        NodeType::Tv => Role::Media,
        NodeType::Printer => Role::Printers,
        NodeType::Phone => Role::Phones,
        NodeType::Other => Role::Other,
    }
}

fn role_text(role: Role) -> Text {
    match role {
        Role::Gear => Text::NetworkRoleGear,
        Role::Servers => Text::NetworkRoleServers,
        Role::Computers => Text::NetworkRoleComputers,
        Role::Media => Text::NetworkRoleMedia,
        Role::Printers => Text::NetworkRolePrinters,
        Role::Phones => Text::NetworkRolePhones,
        Role::Other => Text::NetworkRoleOther,
    }
}

/// A group's heading: a name (with its VLAN, for a network), or words.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Heading {
    Named(String, Option<u16>),
    Words(Text),
}

/// The group a device falls in: a sort key and its heading. Named groups
/// sort first by name (any case); "not known" last.
fn group_of(device: &Listed, by: GroupBy) -> (String, Heading) {
    match by {
        GroupBy::Network => {
            if device.now.network.is_some() || device.now.vlan.is_some() {
                let name = device.now.network.clone().unwrap_or_default();
                let key = [
                    "0",
                    &name.to_lowercase(),
                    ":",
                    &device.now.vlan.unwrap_or(0).to_string(),
                ]
                .concat();
                (key, Heading::Named(name, device.now.vlan))
            } else if let Some(range) = address_line(&device.ips).and_then(ipv4_range) {
                (["1", &range].concat(), Heading::Named(range, None))
            } else {
                ("2".to_string(), Heading::Words(Text::NetworkGroupNoAddress))
            }
        }
        GroupBy::Kind => match device.kind {
            Some(kind) => (["0", kind.key()].concat(), Heading::Words(kind_text(kind))),
            None => ("1".to_string(), Heading::Words(Text::NetworkGroupNoKind)),
        },
        GroupBy::Place | GroupBy::Uplink => match &device.place {
            Some(place) => (
                ["0", &place.to_lowercase()].concat(),
                Heading::Named(place.clone(), None),
            ),
            None => ("1".to_string(), Heading::Words(Text::NetworkGroupNoPlace)),
        },
    }
}

/// `192.168.1.x` for an IPv4 address: the group when no source names the
/// network (a home's subnets are almost always /24).
fn ipv4_range(address: &str) -> Option<String> {
    let ip: std::net::Ipv4Addr = address.parse().ok()?;
    let [a, b, c, _] = ip.octets();
    Some(format!("{a}.{b}.{c}.x"))
}

fn link(by: GroupBy, filter: Filter) -> String {
    [
        ADMIN_NETWORK_MAP,
        "?tab=map&show=",
        filter.word(),
        "&group=",
        by.word(),
    ]
    .concat()
}

/// The "Group by" choice above the map.
pub fn bar(ui: &Ui, by: GroupBy, filter: Filter) -> Markup {
    html! {
        nav.net-groupby aria-label=(ui.t(Text::NetworkGroupBy)) {
            span.net-groupby-label { (ui.t(Text::NetworkGroupBy)) }
            ul {
                @for (choice, words) in CHOICES {
                    li {
                        a href=(link(choice, filter)) aria-current=[(choice == by).then_some("page")] {
                            (ui.t(words))
                        }
                    }
                }
            }
        }
    }
}

/// The same choices as [`bar`], as a list for the map's side panel (UI
/// overhaul N1); the chosen one is marked.
pub fn side_list(ui: &Ui, by: GroupBy, filter: Filter) -> Markup {
    html! {
        ul.net-side-list.net-side-choose {
            @for (choice, words) in CHOICES {
                li {
                    a href=(link(choice, filter)) aria-current=[(choice == by).then_some("page")] {
                        span { (ui.t(words)) }
                    }
                }
            }
        }
    }
}

type Roles<'a> = BTreeMap<Role, Vec<(&'a Listed, NodeType)>>;

/// The grouped map. `ports`: each device's open ports and whether each
/// answered as its app.
pub fn grouped(
    ui: &Ui,
    devices: &[Listed],
    spots: &[Spot],
    ports: &HashMap<String, Vec<(u16, bool)>>,
    by: GroupBy,
    filter: Filter,
    at: i64,
) -> Markup {
    let chosen: HashMap<&str, NodeType> = spots
        .iter()
        .filter_map(|spot| spot.kind.map(|kind| (spot.mac.as_str(), kind)))
        .collect();
    let mut groups: BTreeMap<String, (Heading, Roles<'_>)> = BTreeMap::new();
    for device in devices.iter().filter(|device| filter.keeps(device, at)) {
        let (key, heading) = group_of(device, by);
        let kind = node_type(
            chosen.get(device.mac.as_str()).copied(),
            device.kind,
            &device.announced,
        );
        groups
            .entry(key)
            .or_insert_with(|| (heading, BTreeMap::new()))
            .1
            .entry(role(kind))
            .or_default()
            .push((device, kind));
    }
    html! {
        div.net-groups {
            @for (heading, roles) in groups.values() {
                @let count: usize = roles.values().map(Vec::len).sum();
                section.net-group {
                    h3 {
                        @match heading {
                            Heading::Named(name, vlan) => {
                                @if !name.is_empty() { bdi { (name) } }
                                @if let Some(vlan) = vlan {
                                    (' ') span.net-vlan { (ui.t_with(Text::NetworkVlanValue, &vlan.to_string())) }
                                }
                            }
                            Heading::Words(words) => { (ui.t(*words)) }
                        }
                    }
                    p.net-group-meta { (ui.t_with(Text::NetworkGroupCount, &count.to_string())) }
                    @for (role, members) in roles {
                        details.net-role open {
                            summary {
                                span { (ui.t(role_text(*role))) }
                                span.net-role-count { (members.len()) }
                            }
                            div.net-role-cards {
                                @for (device, kind) in members {
                                    (card(ui, device, *kind, ports.get(&device.mac).map(Vec::as_slice).unwrap_or_default(), at))
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// One device: its icon, name and address; opened, its details.
fn card(ui: &Ui, device: &Listed, kind: NodeType, ports: &[(u16, bool)], at: i64) -> Markup {
    let address = address_line(&device.ips);
    let suggest = crate::network::ports::suggest_address(&device.ips);
    html! {
        details.net-gcard.net-gcard-off[!is_online(device, at)] {
            summary {
                span.net-gcard-icon { (icon(kind.icon())) }
                span.net-gcard-name { bdi { (shown_name(device)) } }
                @if let Some(address) = address { code.net-gcard-ip { (address) } }
            }
            div.net-gcard-body {
                dl {
                    dt { (ui.t(Text::NetworkHardwareAddress)) }
                    dd { code { (device.mac) } }
                    @if device.ips.len() > 1 {
                        dt { (ui.t(Text::NetworkColAddresses)) }
                        dd { @for ip in &device.ips { code { (ip) } (' ') } }
                    }
                    @if device.now.network.is_some() || device.now.vlan.is_some() {
                        dt { (ui.t(Text::NetworkOnNetwork)) }
                        dd { (network_words(ui, &device.now)) }
                    }
                    @if !device.announced.is_empty() {
                        dt { (ui.t(Text::NetworkAnnounced)) }
                        dd {
                            ul.kind-pills {
                                @for word in device.announced.iter().filter_map(|word| announced_text(word)) {
                                    li { (ui.t(word)) }
                                }
                            }
                        }
                    }
                    @if !ports.is_empty() {
                        dt { (ui.t(Text::NetworkAnswersOn)) }
                        dd {
                            @for (port, recognised) in ports {
                                span.net-gcard-port {
                                    (crate::network::ports::port_name(*port).unwrap_or_default()) (' ') code { (port) }
                                    @if *recognised {
                                        (' ') span.port-recognised { (ui.t(Text::NetworkRecognised)) }
                                    }
                                }
                                (' ')
                            }
                        }
                    }
                }
                p.net-gcard-actions {
                    a.button.button-secondary href=(device_link(device)) { (ui.t(Text::NetworkOpenDevice)) }
                    @if let Some(ip) = suggest {
                        @for (port, _) in ports.iter().filter(|(_, recognised)| *recognised) {
                            @if let Some(app) = crate::network::ports::app_kind(*port) {
                                (' ') a.button.button-secondary href=(app_link(app, ip, *port, Some(shown_name(device)))) { (ui.t(Text::NetworkSuggestApp)) }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn the_choice_reads_back_and_defaults_to_the_uplink_map() {
        for (choice, _) in CHOICES {
            assert_eq!(GroupBy::parse(choice.word()), choice);
        }
        assert_eq!(GroupBy::parse("nonsense"), GroupBy::Uplink);
    }

    #[test]
    fn a_network_without_a_name_is_its_address_range() {
        assert_eq!(ipv4_range("192.168.20.7").as_deref(), Some("192.168.20.x"));
        assert_eq!(ipv4_range("fe80::1"), None);
    }

    #[test]
    fn gear_comes_first_and_unknown_last() {
        assert!(role(NodeType::Router) < role(NodeType::Server));
        assert!(role(NodeType::Phone) < role(NodeType::Other));
        assert_eq!(role(NodeType::Storage), Role::Servers);
    }
}

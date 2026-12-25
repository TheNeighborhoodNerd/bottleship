//! The host's network settings (0.0.6), as NetworkManager on the host says.

use std::collections::HashMap;

use ghostship_proto::host_sheets::{CardKind, CardState, NetworkCard, NetworkSheet, clean_network};
use zbus::{Connection, OwnedVariant};

use crate::bus::{self, Objects};

pub const SERVICE: &str = "org.freedesktop.NetworkManager";
const DEVICE: &str = "org.freedesktop.NetworkManager.Device";
const WIRED: &str = "org.freedesktop.NetworkManager.Device.Wired";
const WIRELESS: &str = "org.freedesktop.NetworkManager.Device.Wireless";
const IP4: &str = "org.freedesktop.NetworkManager.IP4Config";
const IP6: &str = "org.freedesktop.NetworkManager.IP6Config";
const ACTIVE: &str = "org.freedesktop.NetworkManager.Connection.Active";
const PROFILE: &str = "org.freedesktop.NetworkManager.Settings.Connection";
pub const MISSING: &str = "this machine doesn't use NetworkManager, which Ghostship reads network settings with (see the guide)";

/// A connection's settings, by section.
pub type Profile = HashMap<String, HashMap<String, OwnedVariant>>;

/// NetworkManager's number for what a card is.
fn kind_of(number: u32, name: &str) -> Option<CardKind> {
    let container = [
        "br-", "docker", "podman", "cni", "virbr", "veth", "vnet", "lxc", "lxd",
    ]
    .iter()
    .any(|made| name.starts_with(made));
    match number {
        // Loopback, and one end of a container's cable.
        32 | 20 => None,
        1 if !container => Some(CardKind::Cable),
        2 => Some(CardKind::Wifi),
        29 => Some(CardKind::Vpn),
        16 if !container => Some(CardKind::Vpn),
        _ if container => Some(CardKind::Containers),
        _ => Some(CardKind::Other),
    }
}

fn state_of(number: u32) -> CardState {
    match number {
        10 => CardState::NotManaged,
        40..=90 => CardState::Connecting,
        100 => CardState::Connected,
        120 => CardState::Failed,
        _ => CardState::Off,
    }
}

/// `[{address, prefix}]` as `address/prefix`.
fn addresses(config: Option<&HashMap<String, OwnedVariant>>) -> Vec<String> {
    let Some(config) = config else {
        return Vec::new();
    };
    bus::list::<HashMap<String, OwnedVariant>>(config, "AddressData")
        .iter()
        .filter_map(|one| {
            let prefix: u32 = bus::get(one, "prefix")?;
            let address = bus::text(one, "address");
            // Link-local IPv6 says nothing anyone needs.
            (!address.is_empty() && !address.starts_with("fe80:"))
                .then(|| format!("{address}/{prefix}"))
        })
        .collect()
}

/// The page's lists. `methods` says, by profile path, how its IPv4 address
/// is set (`auto`, `manual`...).
pub fn sheet(objects: &Objects, methods: &HashMap<String, String>) -> NetworkSheet {
    let interface = |path: &str, name: &str| {
        objects
            .iter()
            .find(|(at, _)| at.as_str() == path)
            .and_then(|(_, object)| object.get(name))
    };
    let mut search_names: Vec<String> = Vec::new();
    let mut cards: Vec<NetworkCard> = objects
        .values()
        .filter_map(|object| {
            let device = object.get(DEVICE)?;
            let name = bus::text(device, "Interface");
            let kind = kind_of(bus::get(device, "DeviceType")?, &name)?;
            let four = interface(&bus::path(device, "Ip4Config"), IP4);
            let six = interface(&bus::path(device, "Ip6Config"), IP6);
            let mut all = addresses(four);
            all.extend(addresses(six));
            for config in [four, six].into_iter().flatten() {
                for domain in bus::list::<String>(config, "Domains")
                    .into_iter()
                    .chain(bus::list::<String>(config, "Searches"))
                {
                    if !search_names.contains(&domain) {
                        search_names.push(domain);
                    }
                }
            }
            let speed = object
                .get(WIRED)
                .and_then(|wired| bus::get::<u32>(wired, "Speed"))
                .or_else(|| {
                    // Wi-Fi says kilobits.
                    object
                        .get(WIRELESS)
                        .and_then(|wifi| bus::get::<u32>(wifi, "Bitrate"))
                        .map(|speed| speed / 1000)
                })
                .unwrap_or(0);
            let profile = interface(&bus::path(device, "ActiveConnection"), ACTIVE)
                .map(|active| bus::path(active, "Connection"));
            Some(NetworkCard {
                kind,
                state: state_of(bus::get(device, "State").unwrap_or(0)),
                speed,
                addresses: all,
                router: four
                    .map(|config| bus::text(config, "Gateway"))
                    .unwrap_or_default(),
                name_servers: [four, six]
                    .into_iter()
                    .flatten()
                    .flat_map(|config| {
                        bus::list::<HashMap<String, OwnedVariant>>(config, "NameserverData")
                    })
                    .map(|server| bus::text(&server, "address"))
                    .filter(|server| !server.is_empty())
                    .collect(),
                automatic: profile
                    .and_then(|profile| methods.get(&profile))
                    .and_then(|method| match method.as_str() {
                        "auto" => Some(true),
                        "manual" => Some(false),
                        _ => None,
                    }),
                name,
            })
        })
        .collect();
    let place = |card: &NetworkCard| {
        let kind = match card.kind {
            CardKind::Cable => 0,
            CardKind::Wifi => 1,
            CardKind::Vpn => 2,
            CardKind::Other => 3,
            CardKind::Containers => 4,
        };
        (kind, card.state != CardState::Connected, card.name.clone())
    };
    cards.sort_by_key(place);
    clean_network(&NetworkSheet {
        cards,
        host_name: String::new(),
        search_names,
        ..NetworkSheet::default()
    })
}

pub async fn objects(bus: &Connection) -> Result<Objects, String> {
    bus::objects(bus, SERVICE, "/org/freedesktop")
        .await
        .map_err(|e| bus::said(&e, "NetworkManager", MISSING))
}

/// A connection's settings (never its secrets: those have a call of their
/// own, which Ghostship doesn't make).
pub async fn profile(bus: &Connection, path: &str) -> zbus::Result<Profile> {
    bus::proxy(bus, SERVICE, path, PROFILE)
        .await?
        .call("GetSettings", &())
        .await
}

/// A card's device, and the profile it uses now.
pub fn place_of(objects: &Objects, card: &str) -> Option<(String, String)> {
    let (at, device) = objects.iter().find_map(|(at, object)| {
        let device = object.get(DEVICE)?;
        (bus::text(device, "Interface") == card).then_some((at, device))
    })?;
    let active = bus::path(device, "ActiveConnection");
    let profile = objects
        .iter()
        .find(|(at, _)| at.as_str() == active)
        .and_then(|(_, object)| object.get(ACTIVE))
        .map(|active| bus::path(active, "Connection"))
        .filter(|profile| profile.len() > 1)?;
    Some((at.as_str().to_string(), profile))
}

/// A row of systemd's `ListUnitsByNames`: name, words, load, active, sub,
/// follows, path, and its job.
type UnitRow = (
    String,
    String,
    String,
    String,
    String,
    String,
    zbus::OwnedObjectPath,
    u32,
    String,
    zbus::OwnedObjectPath,
);

/// The firewall service that is on. `ufw` isn't asked for: its service is on
/// even while the firewall itself is off.
async fn firewall(bus: &Connection) -> zbus::Result<String> {
    let units: Vec<UnitRow> = bus::proxy(
        bus,
        "org.freedesktop.systemd1",
        "/org/freedesktop/systemd1",
        "org.freedesktop.systemd1.Manager",
    )
    .await?
    .call(
        "ListUnitsByNames",
        &(vec!["firewalld.service", "nftables.service"],),
    )
    .await?;
    Ok(units
        .iter()
        .find(|unit| unit.3 == "active")
        .map(|unit| unit.0.trim_end_matches(".service").to_string())
        .unwrap_or_default())
}

pub async fn read(bus: &Connection) -> Result<NetworkSheet, String> {
    let objects = objects(bus).await?;
    let mut methods = HashMap::new();
    for active in objects.values().filter_map(|object| object.get(ACTIVE)) {
        let path = bus::path(active, "Connection");
        if path.len() > 1
            && !methods.contains_key(&path)
            && let Ok(settings) = profile(bus, &path).await
            && let Some(four) = settings.get("ipv4")
        {
            methods.insert(path, bus::text(four, "method"));
        }
    }
    let mut sheet = sheet(&objects, &methods);
    if let Ok(settings) = bus::properties(
        bus,
        SERVICE,
        "/org/freedesktop/NetworkManager/Settings",
        "org.freedesktop.NetworkManager.Settings",
    )
    .await
    {
        sheet.host_name = bus::text(&settings, "Hostname");
    }
    sheet.firewall = firewall(bus).await.unwrap_or_default();
    (sheet.trial, sheet.trial_failed) = crate::host_trial::now();
    Ok(clean_network(&sheet))
}

#[cfg(test)]
#[path = "host_network_tests.rs"]
mod tests;

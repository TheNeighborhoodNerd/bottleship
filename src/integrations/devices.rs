//! Device records (step 44, network map): what a router or controller says
//! is on the home network. A read maps fields of each row to a record; every
//! record is checked as it arrives, because the answer is untrusted.

use std::collections::BTreeMap;
use std::net::IpAddr;

use serde::Deserialize;
use serde_json::Value;

use super::template;

/// The most devices one read makes.
pub const MAX_DEVICES: usize = 1000;
/// The longest name kept, in characters.
pub const MAX_NAME_CHARS: usize = 64;
/// The most addresses kept for one device.
pub const MAX_IPS: usize = 8;
/// The most IP fields a shape may name, and the most entries in `kinds`.
const MAX_IP_FIELDS: usize = 4;
const MAX_KINDS: usize = 16;

/// What sort of thing a device is, as far as its source knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Router,
    Switch,
    AccessPoint,
    Wired,
    Wireless,
}

impl Kind {
    pub fn key(self) -> &'static str {
        match self {
            Kind::Router => "router",
            Kind::Switch => "switch",
            Kind::AccessPoint => "access_point",
            Kind::Wired => "wired",
            Kind::Wireless => "wireless",
        }
    }
}

/// How a read's rows become device records. Every value is a path into the
/// row (`macaddr`, `uplink.mac`).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceShape {
    /// The hardware address. A row without a good one makes no record.
    /// Left out only with `of_router`.
    #[serde(default)]
    pub mac: String,
    /// The rows say more about the app's own router and have no hardware
    /// address (OpenWrt: its name and model in one answer, its internet
    /// line in another). What they say is added to the device another read
    /// of the same file calls a router; without one it is dropped.
    #[serde(default)]
    pub of_router: bool,
    /// The rows are the app's own ports (OpenWrt lists itself among the
    /// hosts, once for each of its ports). The one row given a kind stays,
    /// as the router; the others' hardware addresses are taken off the
    /// list, wherever a read found them.
    #[serde(default)]
    pub own_ports: bool,
    /// The rows may be the app's own ports, or devices that only look the
    /// same (OPNsense: an ARP entry that never runs out is the firewall's
    /// own port, or a device somebody gave a fixed entry). Only when exactly
    /// one row is given a kind is that one the router; with more, none is.
    /// Rows without a kind say nothing, and nothing is taken off the list:
    /// better a port too many on it than a device missing.
    #[serde(default)]
    pub maybe_own_ports: bool,
    /// Every device of this read hangs off the app's own router (OpenWrt:
    /// the devices on its Wi-Fi), unless the row names an uplink.
    #[serde(default)]
    pub on_router: bool,
    /// The name, or a list holding names (see `name_in`).
    #[serde(default)]
    pub name: Option<String>,
    /// When `name` is a list of objects (Pi-hole: `ips`, each with its own
    /// `name`), the field in each that holds a name: the first good one is
    /// the device's. Pi-hole sorts the list by last seen, so `ips.0.name`
    /// would come and go with an unnamed address (step 52d review).
    #[serde(default)]
    pub name_in: Option<String>,
    /// Fields holding an address, or a list of them.
    #[serde(default)]
    pub ips: Vec<String>,
    /// The same kind for every row of this read...
    #[serde(default)]
    pub kind: Option<Kind>,
    /// ...or the kind read from a field, through `kinds` (`"uap"` →
    /// access point). Values not listed fall back to `kind`.
    #[serde(default)]
    pub kind_from: Option<String>,
    #[serde(default)]
    pub kinds: BTreeMap<String, Kind>,
    /// The hardware address of the device this one hangs off...
    #[serde(default)]
    pub uplink: Option<String>,
    /// ...or, when that field is empty, this one (UniFi: an access point's
    /// address for wireless clients, a switch's for wired ones).
    #[serde(default)]
    pub uplink_or: Option<String>,
    /// ...or then this one (Omada: a client wired to the gateway).
    #[serde(default)]
    pub uplink_last: Option<String>,
    /// Signal strength in dBm.
    #[serde(default)]
    pub signal: Option<String>,
    /// When an `ips` field is a list of objects (Pi-hole: `[{"ip": …,
    /// "name": …}]`), the field in each that holds the address (step 52).
    #[serde(default)]
    pub ip_in: Option<String>,
    /// Who made the device, as the source names it (Pi-hole's `macVendor`,
    /// from the hardware address; step 52, f150).
    #[serde(default)]
    pub maker: Option<String>,
    /// This read lists what the source remembers (DHCP leases), not what is
    /// there now, and says nothing of when it last heard a device. Such a
    /// row alone never moves a listed device's last seen.
    #[serde(default)]
    pub remembered: bool,
    /// How long ago the source last heard from the device, as RouterOS
    /// writes it (`1h2m3s`). A row without a readable one says nothing of
    /// when the device was there, like a remembered one.
    #[serde(default)]
    pub last_heard: Option<String>,
    /// What a source says about a device right now (Network plan, part 2):
    /// the newest report only, overwritten each look, never a history.
    #[serde(default)]
    pub now: NowShape,
}

/// Where a row says how a device is doing now. Every value is a path.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NowShape {
    /// The Wi-Fi network's name (UniFi: `essid`).
    #[serde(default)]
    pub wifi: Option<String>,
    /// The switch port it is plugged into.
    #[serde(default)]
    pub port: Option<String>,
    /// Seconds since it connected (a client) or started (gear).
    #[serde(default)]
    pub uptime: Option<String>,
    /// Bytes a second to it and from it, right now.
    #[serde(default)]
    pub down: Option<String>,
    #[serde(default)]
    pub up: Option<String>,
    /// Bytes to it and from it so far, for a source that only counts
    /// (OpenWrt, #590): the rate is worked out from two readings, see
    /// [`crate::network::counters`].
    #[serde(default)]
    pub down_total: Option<String>,
    #[serde(default)]
    pub up_total: Option<String>,
    /// How well it is served, 0 to 100 (UniFi's "experience").
    #[serde(default)]
    pub experience: Option<String>,
    /// Gear: the model, the firmware, how many devices are on it, and (a
    /// gateway) whether the internet is up.
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub firmware: Option<String>,
    #[serde(default)]
    pub clients: Option<String>,
    #[serde(default)]
    pub internet: Option<String>,
    /// Gear: how it reaches what it hangs from, `wire` or `wireless`
    /// (UniFi: `uplink.type`; a mesh access point is `wireless`).
    #[serde(default)]
    pub link: Option<String>,
    /// The network it is on, by the source's own name (UniFi: `network`,
    /// "Default", "IoT") and its VLAN number (UniFi: `vlan`), Scanopy L3.
    #[serde(default)]
    pub network: Option<String>,
    #[serde(default)]
    pub vlan: Option<String>,
}

impl NowShape {
    fn paths(&self) -> impl Iterator<Item = &String> {
        [
            &self.wifi,
            &self.port,
            &self.uptime,
            &self.down,
            &self.up,
            &self.down_total,
            &self.up_total,
            &self.experience,
            &self.model,
            &self.firmware,
            &self.clients,
            &self.internet,
            &self.link,
            &self.network,
            &self.vlan,
        ]
        .into_iter()
        .flatten()
    }
}

/// What a device is doing now, as one source says. Every part is checked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Now {
    pub wifi: Option<String>,
    /// 1 to [`MAX_PORT`].
    pub port: Option<u16>,
    /// Seconds, at most [`MAX_UPTIME`].
    pub uptime: Option<i64>,
    /// Bytes a second, at most [`MAX_RATE`].
    pub down: Option<i64>,
    pub up: Option<i64>,
    /// Bytes so far, at most [`MAX_TOTAL`]: a counter, never kept or
    /// shown, only turned into a rate.
    pub down_total: Option<i64>,
    pub up_total: Option<i64>,
    /// The source counts this device's line (it gave a counter), whether
    /// or not there is a rate yet: kept, so the choice of the gateway
    /// doesn't change in a look that has no rate (the first after a
    /// start, or after a counter began again).
    pub counts_line: Option<bool>,
    /// 0 to 100.
    pub experience: Option<u8>,
    pub model: Option<String>,
    pub firmware: Option<String>,
    /// At most [`MAX_DEVICES`].
    pub clients: Option<i64>,
    pub internet: Option<bool>,
    /// Gear: `Some(true)` when it reaches its uplink over Wi-Fi.
    pub wireless_link: Option<bool>,
    /// The network's name, and its VLAN, 1 to [`MAX_VLAN`].
    pub network: Option<String>,
    pub vlan: Option<u16>,
}

impl Now {
    /// This, with what it lacks taken from `other`.
    pub fn or(self, other: Now) -> Now {
        Now {
            wifi: self.wifi.or(other.wifi),
            port: self.port.or(other.port),
            uptime: self.uptime.or(other.uptime),
            down: self.down.or(other.down),
            up: self.up.or(other.up),
            down_total: self.down_total.or(other.down_total),
            up_total: self.up_total.or(other.up_total),
            counts_line: self.counts_line.or(other.counts_line),
            experience: self.experience.or(other.experience),
            model: self.model.or(other.model),
            firmware: self.firmware.or(other.firmware),
            clients: self.clients.or(other.clients),
            internet: self.internet.or(other.internet),
            wireless_link: self.wireless_link.or(other.wireless_link),
            network: self.network.or(other.network),
            vlan: self.vlan.or(other.vlan),
        }
    }
}

impl Now {
    /// As kept in `network_seen.now`: `None` when there is nothing.
    pub fn to_stored(&self) -> Option<String> {
        let mut map = serde_json::Map::new();
        let mut put = |key: &str, value: Option<Value>| {
            if let Some(value) = value {
                map.insert(key.to_string(), value);
            }
        };
        put("wifi", self.wifi.clone().map(Value::from));
        put("port", self.port.map(Value::from));
        put("uptime", self.uptime.map(Value::from));
        put("down", self.down.map(Value::from));
        put("up", self.up.map(Value::from));
        put("experience", self.experience.map(Value::from));
        put("model", self.model.clone().map(Value::from));
        put("firmware", self.firmware.clone().map(Value::from));
        put("clients", self.clients.map(Value::from));
        put("internet", self.internet.map(Value::from));
        put(
            "link",
            self.wireless_link
                .map(|wireless| Value::from(if wireless { "wireless" } else { "wire" })),
        );
        put("network", self.network.clone().map(Value::from));
        put("vlan", self.vlan.map(Value::from));
        // Counters are not kept: only the rate worked out from them is,
        // and that there are counters.
        put(
            "line",
            self.counts_line.filter(|counts| *counts).map(Value::from),
        );
        if map.is_empty() {
            return None;
        }
        Some(Value::Object(map).to_string())
    }

    /// Back from `network_seen.now`, checked again as it is read.
    pub fn from_stored(stored: &str) -> Now {
        let Ok(row) = serde_json::from_str::<Value>(stored) else {
            return Now::default();
        };
        let path = |key: &str| Some(key.to_string());
        let counts_line = (row.get("line") == Some(&Value::Bool(true))).then_some(true);
        let mut kept = now(
            &NowShape {
                wifi: path("wifi"),
                port: path("port"),
                uptime: path("uptime"),
                down: path("down"),
                up: path("up"),
                down_total: None,
                up_total: None,
                experience: path("experience"),
                model: path("model"),
                firmware: path("firmware"),
                clients: path("clients"),
                internet: path("internet"),
                link: path("link"),
                network: path("network"),
                vlan: path("vlan"),
            },
            &row,
        );
        kept.counts_line = counts_line;
        kept
    }
}

/// The highest switch port kept.
pub const MAX_PORT: u16 = 1024;
/// The highest VLAN number (IEEE 802.1Q: 4095 is reserved, 0 means none).
pub const MAX_VLAN: u16 = 4094;
/// Ten years, in seconds: anything longer is a wrong clock.
pub const MAX_UPTIME: i64 = 10 * 366 * 24 * 3600;
/// A terabyte a second: anything faster is a wrong number.
pub const MAX_RATE: i64 = 1_000_000_000_000;
/// The biggest counter read: every whole number a JSON number holds exactly.
pub const MAX_TOTAL: i64 = 1 << 53;

impl DeviceShape {
    pub fn check(&self) -> Result<(), &'static str> {
        // Only a router's extra rows go without a hardware address, and
        // those are never a device of their own.
        if self.mac.is_empty() != self.of_router {
            return Err("a device's hardware address");
        }
        if self.own_ports && self.maybe_own_ports {
            return Err("own ports that are both sure and a guess");
        }
        if self.of_router && (self.own_ports || self.maybe_own_ports || self.on_router) {
            return Err("a router's extra rows that are devices too");
        }
        let fields = [
            (!self.of_router).then_some(&self.mac),
            self.name.as_ref(),
            self.kind_from.as_ref(),
        ]
        .into_iter()
        .chain([
            self.uplink.as_ref(),
            self.uplink_or.as_ref(),
            self.uplink_last.as_ref(),
            self.signal.as_ref(),
            self.ip_in.as_ref(),
            self.maker.as_ref(),
            self.name_in.as_ref(),
        ])
        .flatten()
        .chain(self.ips.iter())
        .chain(self.now.paths());
        for field in fields {
            // OPNsense names its counters in words ("bytes received").
            let counter = [&self.now.down_total, &self.now.up_total]
                .into_iter()
                .flatten()
                .any(|total| std::ptr::eq(total, field));
            let plain = if counter {
                field.replace(' ', "_")
            } else {
                field.clone()
            };
            if field.is_empty() || field.contains("  ") || !template::path_ok(&plain) {
                return Err("a device field");
            }
        }
        if self.ips.len() > MAX_IP_FIELDS || self.kinds.len() > MAX_KINDS {
            return Err("too many device fields");
        }
        if self
            .kinds
            .keys()
            .any(|value| value.is_empty() || value.len() > 32)
        {
            return Err("a device kind");
        }
        if self.kind_from.is_none() && !self.kinds.is_empty() {
            return Err("device kinds without the field they are read from");
        }
        Ok(())
    }
}

/// One device, as one source sees it. Everything in it has been checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    /// Lower case, colons: `3c:22:fb:12:34:56`.
    pub mac: String,
    /// Plain text, at most [`MAX_NAME_CHARS`] characters, never empty.
    pub name: Option<String>,
    pub ips: Vec<IpAddr>,
    pub kind: Option<Kind>,
    pub uplink: Option<String>,
    /// dBm, between -120 and 0.
    pub signal: Option<i32>,
    /// Who made it, as plain text like a name (step 52).
    pub maker: Option<String>,
    /// How a machine's Ghostship learned `name` (step 52, f150). `None` for
    /// a source's own record (a router's, a controller's, Pi-hole's).
    pub name_from: Option<NameFrom>,
    /// What it says it is over multicast DNS, as a machine's Ghostship
    /// heard ([`ghostship_proto::kinds::KINDS`] words, checked). Empty for
    /// a source's own record.
    pub announced: Vec<String>,
    /// How it is doing now (Network plan, part 2).
    pub now: Now,
    /// Seconds since the source saw it: 0 is there now, `None` that only
    /// remembered reads named it (see [`DeviceShape::remembered`]).
    pub seen_ago: Option<i64>,
}

/// How Ghostship learned a device's name, lowest priority last: a name the
/// device gives for itself over multicast DNS beats the home DNS server's
/// reverse name, and both give way to a router's, a controller's or
/// Pi-hole's own record (and the admin's name beats them all).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum NameFrom {
    Mdns,
    Ptr,
}

impl NameFrom {
    pub fn key(self) -> &'static str {
        match self {
            NameFrom::Mdns => "mdns",
            NameFrom::Ptr => "ptr",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        [NameFrom::Mdns, NameFrom::Ptr]
            .into_iter()
            .find(|from| from.key() == key)
    }
}

/// A hardware address in the usual form, or `None` if it isn't one. Takes
/// `3C:22:FB:12:34:56`, `3c-22-fb-12-34-56` and `3c22.fb12.3456`. The
/// all-zero and group (multicast, broadcast) addresses aren't devices.
pub fn mac(text: &str) -> Option<String> {
    let hex: String = text
        .chars()
        .filter(|c| !matches!(c, ':' | '-' | '.'))
        .collect();
    if hex.len() != 12 || !hex.chars().all(|c| c.is_ascii_hexdigit()) || text.len() > 17 {
        return None;
    }
    let hex = hex.to_ascii_lowercase();
    // A group (multicast or broadcast) address is never one device.
    let first = u8::from_str_radix(hex.get(..2)?, 16).ok()?;
    if hex == "000000000000" || first & 1 == 1 {
        return None;
    }
    let pairs: Vec<&str> = (0..6).filter_map(|i| hex.get(i * 2..i * 2 + 2)).collect();
    Some(pairs.join(":"))
}

/// Characters that change how text around them looks without showing
/// themselves: direction overrides, zero-width marks, soft hyphens, line and
/// paragraph separators, tag characters (review, 2026-11-19).
pub(crate) fn invisible(c: char) -> bool {
    matches!(c,
        '\u{00AD}' | '\u{061C}' | '\u{180E}' | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}'
        | '\u{2060}'..='\u{2069}' | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}' | '\u{E0000}'..='\u{E007F}')
}

/// A name as plain text: control and invisible characters gone, spaces
/// trimmed, at most [`MAX_NAME_CHARS`] characters. `None` when nothing is
/// left.
pub fn plain_name(text: &str) -> Option<String> {
    let cleaned: String = text
        .chars()
        .filter(|c| !invisible(*c))
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let name: String = cleaned.trim().chars().take(MAX_NAME_CHARS).collect();
    let name = name.trim_end().to_string();
    (!name.is_empty()).then_some(name)
}

/// An address a device on the network can have: `::ffff:a.b.c.d` written as
/// IPv4; unspecified, loopback, multicast and broadcast addresses aren't
/// one device's.
fn device_ip(text: &str) -> Option<IpAddr> {
    let ip = text.trim().parse::<IpAddr>().ok()?.to_canonical();
    let odd = ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_multicast()
        || matches!(ip, IpAddr::V4(v4) if v4.is_broadcast());
    (!odd).then_some(ip)
}

fn text_at<'a>(row: &'a Value, path: &str) -> Option<&'a str> {
    template::lookup(row, path).and_then(Value::as_str)
}

/// The device a row describes, if it has a good hardware address.
pub fn device(shape: &DeviceShape, row: &Value) -> Option<Device> {
    // A router's extra rows have no address: [`OwnRouter::settle`] gives
    // them the router's.
    let mac = if shape.of_router {
        String::new()
    } else {
        mac(text_at(row, &shape.mac)?)?
    };
    // dnsmasq's leases (Pi-hole, step 52d) write `*` for "no host name".
    let named = |text: &str| plain_name(text).filter(|name| name != "*");
    let name = match shape
        .name
        .as_deref()
        .and_then(|path| template::lookup(row, path))
    {
        Some(Value::String(one)) => named(one),
        Some(Value::Array(many)) => many.iter().find_map(|item| {
            match (item, shape.name_in.as_deref()) {
                (Value::Object(_), Some(inner)) => text_at(item, inner),
                _ => item.as_str(),
            }
            .and_then(named)
        }),
        _ => None,
    };
    // A hardware address is no name (Omada names an unnamed client by it).
    let name = name.filter(|name| self::mac(name).as_deref() != Some(mac.as_str()));
    let mut ips: Vec<IpAddr> = Vec::new();
    for path in &shape.ips {
        let found: Vec<&str> = match template::lookup(row, path) {
            Some(Value::String(one)) => vec![one.as_str()],
            Some(Value::Array(many)) => many
                .iter()
                .filter_map(|item| match (item, shape.ip_in.as_deref()) {
                    (Value::Object(_), Some(inner)) => text_at(item, inner),
                    _ => item.as_str(),
                })
                .collect(),
            _ => Vec::new(),
        };
        for text in found {
            if ips.len() >= MAX_IPS {
                break;
            }
            if let Some(ip) = device_ip(text)
                && !ips.contains(&ip)
            {
                ips.push(ip);
            }
        }
    }
    // A kind from text, or from a yes/no field ("true", "false").
    let kind = shape
        .kind_from
        .as_deref()
        .and_then(|path| template::lookup(row, path))
        .and_then(|value| match value {
            Value::String(text) => shape.kinds.get(text.as_str()).copied(),
            Value::Bool(yes) => shape
                .kinds
                .get(if *yes { "true" } else { "false" })
                .copied(),
            _ => None,
        })
        .or(shape.kind);
    let uplink = [
        shape.uplink.as_deref(),
        shape.uplink_or.as_deref(),
        shape.uplink_last.as_deref(),
    ]
    .into_iter()
    .flatten()
    .find_map(|path| {
        text_at(row, path)
            .and_then(self::mac)
            .filter(|uplink| *uplink != mac)
    });
    let signal = shape
        .signal
        .as_deref()
        .and_then(|path| template::lookup(row, path))
        .and_then(Value::as_f64)
        .filter(|dbm| (-120.0..=0.0).contains(dbm))
        .map(|dbm| dbm.round() as i32);
    let maker = shape
        .maker
        .as_deref()
        .and_then(|path| text_at(row, path))
        .and_then(plain_name);
    let now = now(&shape.now, row);
    Some(Device {
        mac,
        name,
        ips,
        kind,
        uplink,
        signal,
        maker,
        name_from: None,
        announced: Vec::new(),
        now,
        seen_ago: match &shape.last_heard {
            Some(path) => text_at(row, path).and_then(elapsed),
            None => (!shape.remembered).then_some(0),
        },
    })
}

/// Seconds in a RouterOS length of time (`1w2d3h4m5s`, `230ms`). `None`
/// for anything else, `never` included.
fn elapsed(text: &str) -> Option<i64> {
    let mut rest = text;
    let mut total = 0_i64;
    loop {
        let digits = rest.find(|c: char| !c.is_ascii_digit())?;
        let number: i64 = rest.get(..digits)?.parse().ok()?;
        rest = rest.get(digits..)?;
        let letters = rest
            .find(|c: char| c.is_ascii_digit())
            .unwrap_or(rest.len());
        let each = match rest.get(..letters)? {
            "w" => 604_800,
            "d" => 86_400,
            "h" => 3_600,
            "m" => 60,
            "s" => 1,
            "ms" | "us" => 0,
            _ => return None,
        };
        total = total.checked_add(number.checked_mul(each)?)?;
        rest = rest.get(letters..)?;
        if rest.is_empty() {
            return Some(total);
        }
    }
}

/// What a row says about a device now; anything odd is left out.
fn now(shape: &NowShape, row: &Value) -> Now {
    let value =
        |path: &Option<String>| path.as_deref().and_then(|path| template::lookup(row, path));
    let number = |path: &Option<String>, most: f64| {
        value(path)
            .and_then(Value::as_f64)
            .filter(|number| number.is_finite() && (0.0..=most).contains(number))
            .map(|number| number.round() as i64)
    };
    let text = |path: &Option<String>| value(path).and_then(Value::as_str).and_then(plain_name);
    // A counter may be written as text (OPNsense: "8214944").
    let count = |path: &Option<String>| {
        value(path)
            .and_then(|value| match value {
                Value::String(digits) if digits.bytes().all(|byte| byte.is_ascii_digit()) => {
                    digits.parse::<f64>().ok()
                }
                other => other.as_f64(),
            })
            .filter(|number| number.is_finite() && (0.0..=MAX_TOTAL as f64).contains(number))
            .map(|number| number.round() as i64)
    };
    let (down_total, up_total) = (count(&shape.down_total), count(&shape.up_total));
    Now {
        wifi: text(&shape.wifi),
        port: number(&shape.port, f64::from(MAX_PORT))
            .filter(|port| *port >= 1)
            .and_then(|port| u16::try_from(port).ok()),
        uptime: number(&shape.uptime, MAX_UPTIME as f64),
        down: number(&shape.down, MAX_RATE as f64),
        up: number(&shape.up, MAX_RATE as f64),
        down_total,
        up_total,
        counts_line: (down_total.is_some() || up_total.is_some()).then_some(true),
        experience: number(&shape.experience, 100.0).and_then(|value| u8::try_from(value).ok()),
        model: text(&shape.model),
        firmware: text(&shape.firmware),
        clients: number(&shape.clients, MAX_DEVICES as f64),
        // RouterOS writes its yes and no as text.
        internet: value(&shape.internet).and_then(|value| match value.as_str() {
            Some("true") => Some(true),
            Some("false") => Some(false),
            _ => value.as_bool(),
        }),
        wireless_link: match value(&shape.link).and_then(Value::as_str) {
            Some("wireless") => Some(true),
            Some("wire") => Some(false),
            _ => None,
        },
        network: text(&shape.network),
        vlan: number(&shape.vlan, f64::from(MAX_VLAN))
            .filter(|vlan| *vlan >= 1)
            .and_then(|vlan| u16::try_from(vlan).ok()),
    }
}

/// The devices in some rows: at most [`MAX_DEVICES`], one per hardware
/// address (the first row wins; later rows only add addresses it lacks).
pub fn devices<'a>(shape: &DeviceShape, rows: impl IntoIterator<Item = &'a Value>) -> Vec<Device> {
    let mut found: Vec<Device> = Vec::new();
    for row in rows {
        if let Some(device) = device(shape, row) {
            merge(&mut found, device);
        }
    }
    found
}

/// Adds a device to a list, one per hardware address: a device already
/// there keeps what it has and gains only what it lacks (a name, a kind,
/// more addresses). Past [`MAX_DEVICES`], new ones are left out.
pub fn merge(found: &mut Vec<Device>, device: Device) {
    if let Some(known) = found.iter_mut().find(|known| known.mac == device.mac) {
        for ip in device.ips {
            if known.ips.len() < MAX_IPS && !known.ips.contains(&ip) {
                known.ips.push(ip);
            }
        }
        known.name = known.name.take().or(device.name);
        known.kind = known.kind.or(device.kind);
        known.uplink = known.uplink.take().or(device.uplink);
        known.signal = known.signal.or(device.signal);
        known.maker = known.maker.take().or(device.maker);
        if known.announced.is_empty() {
            known.announced = device.announced;
        }
        known.now = std::mem::take(&mut known.now).or(device.now);
        // The most recent sighting any read has.
        known.seen_ago = match (known.seen_ago, device.seen_ago) {
            (Some(one), Some(other)) => Some(one.min(other)),
            (one, other) => one.or(other),
        };
    } else if found.len() < MAX_DEVICES {
        found.push(device);
    }
}

/// What the reads of one run say about the app's own router, gathered as
/// they come and settled once all are in.
#[derive(Debug, Default)]
pub struct OwnRouter {
    /// Hardware addresses of its own ports.
    ports: Vec<String>,
    /// Hardware addresses of the devices that hang off it.
    on: Vec<String>,
}

impl OwnRouter {
    /// Notes what a read's shape says of its devices, and hands back the
    /// ones that go on the list.
    pub fn take(&mut self, shape: &DeviceShape, found: Vec<Device>) -> Vec<Device> {
        if shape.on_router {
            self.on
                .extend(found.iter().map(|device| device.mac.clone()));
        }
        if shape.maybe_own_ports {
            let mut routers: Vec<Device> = found
                .into_iter()
                .filter(|device| device.kind.is_some())
                .collect();
            routers.dedup_by(|a, b| a.mac == b.mac);
            return if routers.len() == 1 {
                routers
            } else {
                Vec::new()
            };
        }
        if !shape.own_ports {
            return found;
        }
        let (kept, ports): (Vec<Device>, Vec<Device>) =
            found.into_iter().partition(|device| device.kind.is_some());
        self.ports
            .extend(ports.into_iter().map(|device| device.mac));
        kept
    }

    /// Gives what a file's `of_router` reads found to the device its other
    /// reads call a router, and takes it off the list either way. The
    /// router's own word for itself is its name, whatever a lease or a host
    /// list calls it. Its other ports are no devices, and what hangs off it
    /// says so.
    pub fn settle(self, found: &mut Vec<Device>) {
        let more = found
            .iter()
            .position(|device| device.mac.is_empty())
            .map(|at| found.remove(at));
        let router = found
            .iter()
            .position(|device| device.kind == Some(Kind::Router));
        let Some(router) = router else {
            return;
        };
        if let Some(mut more) = more {
            let router = &mut found[router];
            // What it says of itself may be that it is no router at all
            // (an OpenWrt box that only passes its home network on reaches
            // the internet through that network): then it is what it says,
            // and has no line to the internet to count.
            if let Some(kind) = more.kind.filter(|kind| *kind != Kind::Router) {
                router.kind = Some(kind);
                more.now.internet = None;
                more.now.down_total = None;
                more.now.up_total = None;
                more.now.counts_line = None;
            }
            router.name = more.name.or(router.name.take());
            router.maker = router.maker.take().or(more.maker);
            router.now = std::mem::take(&mut router.now).or(more.now);
        }
        let address = found[router].mac.clone();
        found.retain(|device| device.mac == address || !self.ports.contains(&device.mac));
        for device in found.iter_mut() {
            if device.uplink.is_none() && device.mac != address && self.on.contains(&device.mac) {
                device.uplink = Some(address.clone());
            }
        }
    }
}

/// Drops devices whose name shows any of `secrets` (the key, a session's
/// token), as lines are.
/// A name cut to [`MAX_NAME_CHARS`] may hold only the start of a long
/// secret, so a name a secret contains is dropped too (review, 2026-11-19).
pub fn keep_secrets_off(devices: &mut Vec<Device>, secrets: &[&str]) {
    let shows = |text: &str| {
        secrets
            .iter()
            .any(|secret| text.contains(secret) || (text.len() >= 8 && secret.contains(text)))
    };
    devices.retain(|device| device.name.as_deref().is_none_or(|name| !shows(name)));
    // A maker that shows one is only left out.
    for device in devices.iter_mut() {
        for text in [
            &mut device.maker,
            &mut device.now.wifi,
            &mut device.now.model,
            &mut device.now.firmware,
            &mut device.now.network,
        ] {
            if text.as_deref().is_some_and(shows) {
                *text = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    use serde_json::json;

    #[test]
    fn what_a_device_is_doing_now_is_kept_and_read_back_the_same() {
        let now = Now {
            wifi: Some("HomeNet".to_string()),
            port: Some(4),
            uptime: Some(3600),
            down: Some(1_048_576),
            up: Some(2048),
            down_total: None,
            up_total: None,
            counts_line: None,
            experience: Some(97),
            model: Some("U6LR".to_string()),
            firmware: Some("6.7.1".to_string()),
            clients: Some(12),
            internet: Some(true),
            wireless_link: Some(true),
            network: Some("IoT".to_string()),
            vlan: Some(20),
        };
        let stored = now.to_stored().unwrap();
        assert!(stored.chars().count() <= 1000);
        // The longest there can be: every text at its most, all quotes
        // (each escaped to two), and the biggest numbers, still fits the
        // column's limit (migration 104).
        let quotes = "\"".repeat(MAX_NAME_CHARS);
        let longest = Now {
            wifi: Some(quotes.clone()),
            port: Some(MAX_PORT),
            uptime: Some(MAX_UPTIME),
            down: Some(MAX_RATE),
            up: Some(MAX_RATE),
            down_total: None,
            up_total: None,
            counts_line: None,
            experience: Some(100),
            model: Some(quotes.clone()),
            firmware: Some(quotes.clone()),
            clients: Some(MAX_DEVICES as i64),
            internet: Some(false),
            wireless_link: Some(false),
            network: Some(quotes),
            vlan: Some(MAX_VLAN),
        };
        assert!(longest.to_stored().unwrap().chars().count() <= 1000);
        assert_eq!(Now::from_stored(&stored), now);
        assert_eq!(Now::default().to_stored(), None);
        assert_eq!(Now::from_stored("not json"), Now::default());
        // What is kept is checked again as it is read.
        assert_eq!(
            Now::from_stored(r#"{"port": 99999, "experience": 101, "vlan": 4095}"#),
            Now::default()
        );
    }

    #[test]
    fn a_secret_in_a_wifi_name_model_or_firmware_is_left_out() {
        let mut devices = vec![Device {
            mac: "02:00:00:00:00:01".to_string(),
            name: Some("phone".to_string()),
            ips: Vec::new(),
            kind: None,
            uplink: None,
            signal: None,
            maker: None,
            name_from: None,
            seen_ago: Some(0),
            announced: Vec::new(),
            now: Now {
                wifi: Some("net-sekrit-key".to_string()),
                model: Some("plain".to_string()),
                ..Now::default()
            },
        }];
        keep_secrets_off(&mut devices, &["sekrit-key"]);
        assert_eq!(devices[0].now.wifi, None);
        assert_eq!(devices[0].now.model.as_deref(), Some("plain"));
    }

    #[test]
    fn pihole_devices_bring_addresses_from_objects_and_a_maker() {
        let shape: DeviceShape = serde_json::from_value(json!({
            "mac": "hwaddr", "name": "ips.0.name", "ips": ["ips"], "ip_in": "ip",
            "maker": "macVendor"
        }))
        .unwrap();
        shape.check().unwrap();
        let row = json!({
            "hwaddr": "B8:27:EB:12:34:56", "macVendor": "Raspberry Pi\u{202e} Foundation",
            "ips": [
                {"ip": "192.168.104.5", "name": "octopi.lan"},
                {"ip": "fd00::5", "name": null},
                {"ip": "not an address"},
                "192.168.104.9"
            ]
        });
        let device = device(&shape, &row).unwrap();
        assert_eq!(device.mac, "b8:27:eb:12:34:56");
        assert_eq!(device.name.as_deref(), Some("octopi.lan"));
        assert_eq!(
            device.ips,
            [
                "192.168.104.5".parse::<IpAddr>().unwrap(),
                "fd00::5".parse().unwrap(),
                "192.168.104.9".parse().unwrap()
            ]
        );
        assert_eq!(device.maker.as_deref(), Some("Raspberry Pi Foundation"));
        // Pi-hole's stand-ins for devices it knows only by address aren't devices.
        assert!(device_from_stand_in(&shape).is_none());
        // A maker showing a secret is left out, the device kept.
        let mut found = vec![device];
        keep_secrets_off(&mut found, &["Raspberry Pi Foundation"]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].maker, None);
    }

    fn device_from_stand_in(shape: &DeviceShape) -> Option<Device> {
        device(
            shape,
            &json!({"hwaddr": "ip-192.168.104.7", "ips": [{"ip": "192.168.104.7"}]}),
        )
    }

    fn shape() -> DeviceShape {
        serde_json::from_value(json!({
            "mac": "macaddr", "name": "hostname", "ips": ["ipaddr", "ipaddrs"],
            "kind_from": "type", "kinds": {"uap": "access_point"}, "kind": "wired",
            "uplink": "up", "signal": "rssi"
        }))
        .unwrap()
    }

    #[test]
    fn a_second_uplink_field_and_yes_no_kinds_are_read() {
        let shape: DeviceShape = serde_json::from_value(json!({
            "mac": "mac", "uplink": "ap_mac", "uplink_or": "sw_mac",
            "kind_from": "is_wired", "kinds": {"true": "wired", "false": "wireless"}
        }))
        .unwrap();
        let wired = device(
            &shape,
            &json!({"mac": "02:00:00:00:00:01", "is_wired": true,
            "sw_mac": "02:00:00:00:00:aa"}),
        )
        .unwrap();
        assert_eq!(wired.kind, Some(Kind::Wired));
        assert_eq!(wired.uplink.as_deref(), Some("02:00:00:00:00:aa"));
        let wireless = device(
            &shape,
            &json!({"mac": "02:00:00:00:00:02", "is_wired": false,
            "ap_mac": "02:00:00:00:00:bb", "sw_mac": "02:00:00:00:00:aa"}),
        )
        .unwrap();
        assert_eq!(wireless.kind, Some(Kind::Wireless));
        assert_eq!(wireless.uplink.as_deref(), Some("02:00:00:00:00:bb"));
    }

    #[test]
    fn hardware_addresses_are_checked_and_written_one_way() {
        assert_eq!(
            mac("3C:22:FB:12:34:56").as_deref(),
            Some("3c:22:fb:12:34:56")
        );
        assert_eq!(
            mac("3c-22-fb-12-34-56").as_deref(),
            Some("3c:22:fb:12:34:56")
        );
        assert_eq!(mac("3c22.fb12.3456").as_deref(), Some("3c:22:fb:12:34:56"));
        for bad in [
            "",
            "3C:22:FB:12:34",
            "zz:22:fb:12:34:56",
            "00:00:00:00:00:00",
            "ff:ff:ff:ff:ff:ff",
            "3c:22:fb:12:34:56:78",
            "3c::22:fb:12:34:56::::",
        ] {
            assert_eq!(mac(bad), None, "{bad}");
        }
    }

    #[test]
    fn odd_addresses_are_left_out() {
        assert_eq!(mac("01:00:5e:00:00:fb"), None, "multicast");
        let row = json!({"macaddr": "02:00:00:00:00:01",
            "ipaddrs": ["0.0.0.0", "127.0.0.1", "::1", "224.0.0.251", "255.255.255.255",
                        "::ffff:192.168.1.5", "192.168.1.5"]});
        let found = device(&shape(), &row).unwrap();
        assert_eq!(found.ips, vec!["192.168.1.5".parse::<IpAddr>().unwrap()]);
    }

    #[test]
    fn invisible_characters_are_taken_out_of_names() {
        assert_eq!(
            plain_name("tv\u{202E}gnp.exe").as_deref(),
            Some("tvgnp.exe")
        );
        assert_eq!(
            plain_name("lap\u{200B}top\u{FEFF}").as_deref(),
            Some("laptop")
        );
        assert_eq!(plain_name("\u{200B}\u{2066}"), None);
    }

    #[test]
    fn the_start_of_a_long_secret_is_caught() {
        let secret = "x".repeat(100);
        let mut found = devices(
            &shape(),
            &[json!({"macaddr": "02:00:00:00:00:01", "hostname": secret.clone()})],
        );
        assert_eq!(
            found[0].name.as_ref().map(String::len),
            Some(MAX_NAME_CHARS)
        );
        keep_secrets_off(&mut found, &[secret.as_str()]);
        assert!(found.is_empty());
    }

    #[test]
    fn names_are_plain_and_short() {
        assert_eq!(
            plain_name("  robin\n's\tphone  ").as_deref(),
            Some("robin 's phone")
        );
        assert_eq!(plain_name("\u{7}\n "), None);
        let long = "é".repeat(100);
        assert_eq!(
            plain_name(&long).map(|n| n.chars().count()),
            Some(MAX_NAME_CHARS)
        );
        // Markup stays text; the page escapes it.
        assert_eq!(
            plain_name("<script>x</script>").as_deref(),
            Some("<script>x</script>")
        );
    }

    #[test]
    fn a_row_becomes_a_checked_device() {
        let row = json!({"macaddr": "AA:BB:CC:00:11:22", "hostname": "tv",
            "ipaddr": "192.168.1.40", "ipaddrs": ["192.168.1.40", "fe80::1", "not an ip"],
            "type": "uap", "up": "AA-BB-CC-00-11-99", "rssi": -61.4});
        let device = device(&shape(), &row).unwrap();
        assert_eq!(device.mac, "aa:bb:cc:00:11:22");
        assert_eq!(device.name.as_deref(), Some("tv"));
        assert_eq!(device.ips.len(), 2);
        assert_eq!(device.kind, Some(Kind::AccessPoint));
        assert_eq!(device.uplink.as_deref(), Some("aa:bb:cc:00:11:99"));
        assert_eq!(device.signal, Some(-61));
        // Unknown kinds fall back; a signal out of range and an uplink to
        // itself are dropped.
        let row = json!({"macaddr": "aa:bb:cc:00:11:22", "type": "other",
            "up": "aa:bb:cc:00:11:22", "rssi": 40});
        let device = super::device(&shape(), &row).unwrap();
        assert_eq!(
            (device.kind, device.uplink, device.signal),
            (Some(Kind::Wired), None, None)
        );
        assert!(super::device(&shape(), &json!({"macaddr": "nope"})).is_none());
    }

    #[test]
    fn a_flood_stops_at_the_limit_and_repeats_merge() {
        let rows: Vec<Value> = (0..100_000u32)
            .map(|n| {
                json!({"macaddr": format!("02:00:{:02x}:{:02x}:{:02x}:01",
                (n >> 16) & 0xff, (n >> 8) & 0xff, n & 0xff)})
            })
            .collect();
        assert_eq!(devices(&shape(), &rows).len(), MAX_DEVICES);
        let twice = [
            json!({"macaddr": "02:00:00:00:00:01", "hostname": "first", "ipaddr": "192.168.104.1"}),
            json!({"macaddr": "02:00:00:00:00:01", "hostname": "second", "ipaddr": "192.168.104.2"}),
        ];
        let merged = devices(&shape(), &twice);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].name.as_deref(), Some("first"));
        assert_eq!(merged[0].ips.len(), 2);
    }

    #[test]
    fn shapes_are_checked() {
        assert!(shape().check().is_ok());
        let bad: DeviceShape =
            serde_json::from_value(json!({"mac": "a", "kinds": {"x": "wired"}})).unwrap();
        assert!(bad.check().is_err());
        let bad: DeviceShape = serde_json::from_value(json!({"mac": ""})).unwrap();
        assert!(bad.check().is_err());
        assert!(
            serde_json::from_value::<DeviceShape>(json!({"mac": "a", "kind": "toaster"})).is_err()
        );
    }

    #[test]
    fn a_name_showing_a_secret_is_dropped() {
        let mut found = devices(
            &shape(),
            &[json!({"macaddr": "02:00:00:00:00:01",
            "hostname": "s3cret-session-id"})],
        );
        keep_secrets_off(&mut found, &["s3cret-session-id"]);
        assert!(found.is_empty());
    }
}

//! The network map (step 44d): the device list as a tree, drawn by the
//! server as SVG. The internet at the top, then home's router, then
//! switches and access points by what they hang off, then devices.
//!
//! Decided by Claude, 2026-11-19: an outline tree (one device per row,
//! indented under its parent, joined by lines) rather than a wide chart. It
//! fits a phone, stays readable with hundreds of devices, and reads in order.
//! Big groups fold to one row ("14 wireless devices") that opens with a
//! link, so it all works without JavaScript.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::Listed;
use crate::integrations::devices::Kind;

/// How the devices under the router are grouped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Layout {
    /// By what each device hangs off (its uplink).
    #[default]
    Uplink,
    /// By kind: wired, wireless, access points…
    Kind,
    /// By the admin's places ("Living room").
    Place,
}

impl Layout {
    pub fn key(self) -> &'static str {
        match self {
            Layout::Uplink => "uplink",
            Layout::Kind => "kind",
            Layout::Place => "place",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [Layout::Uplink, Layout::Kind, Layout::Place]
            .into_iter()
            .find(|layout| layout.key() == text)
    }
}

/// The layout an admin chose last (uplink if none).
pub fn chosen(db: &rusqlite::Connection, account: i64) -> rusqlite::Result<Layout> {
    use rusqlite::OptionalExtension;
    let layout: Option<String> = db
        .query_row(
            "SELECT layout FROM network_layouts WHERE account = ?1",
            [account],
            |row| row.get(0),
        )
        .optional()?;
    Ok(layout
        .as_deref()
        .and_then(Layout::parse)
        .unwrap_or_default())
}

/// Remembers an admin's layout.
pub fn choose(db: &rusqlite::Connection, account: i64, layout: Layout) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO network_layouts (account, layout) VALUES (?1, ?2)
         ON CONFLICT (account) DO UPDATE SET layout = excluded.layout",
        (account, layout.key()),
    )?;
    Ok(())
}

/// More children than this under one row fold into one row.
pub const FOLD_OVER: usize = 12;

/// One row of the map.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    /// The internet, at the top.
    Internet,
    /// Home's router: a device the sources call a router, or (none known)
    /// home's network itself.
    Router(Option<String>),
    /// A group heading (a kind or a place; `None`: no place given).
    Group(GroupName),
    /// A device, by hardware address.
    Device(String),
    /// Folded children: how many, and the row to open (a group key or a
    /// device's hardware address).
    Folded { count: usize, open: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GroupName {
    Kind(Option<Kind>),
    Place(Option<String>),
}

impl GroupName {
    /// What `?open=` names it by.
    pub fn key(&self) -> String {
        match self {
            GroupName::Kind(Some(kind)) => ["kind:", kind.key()].concat(),
            GroupName::Kind(None) => "kind:".to_string(),
            // Hex, so a place's commas and spaces can't break a link.
            GroupName::Place(Some(place)) => {
                let hex = crate::auth::hex(place.as_bytes());
                ["place:", &hex].concat()
            }
            GroupName::Place(None) => "place:".to_string(),
        }
    }
}

/// A row and how deep it sits (0: the internet).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placed {
    pub depth: usize,
    pub row: Row,
}

/// The deepest chain of uplinks drawn; anything deeper hangs off the router
/// (review, 2026-11-19: a router reporting a 4,000-long chain mustn't cost
/// seconds or a stack).
pub const MAX_DEPTH: usize = 16;

/// The gateway: the router whose line leads to the internet. Of several
/// routers nothing is above, the one that says its internet is up or
/// counts what moves on its line comes first (a second router behind a
/// firewall says neither), then the first by address. With none of those,
/// any router.
pub fn gateway(devices: &[Listed]) -> Option<&Listed> {
    let routers = || {
        devices
            .iter()
            .filter(|device| device.kind == Some(Kind::Router))
    };
    routers()
        .filter(|device| device.uplink.is_none())
        .min_by_key(|device| {
            let knows = device.now.internet == Some(true)
                || device.now.counts_line == Some(true)
                || device.now.down.is_some()
                || device.now.up.is_some();
            (!knows, device.mac.as_str())
        })
        .or_else(|| routers().next())
}

/// The map's rows, top to bottom. `open` names groups or devices whose
/// folded children are shown in full.
pub fn rows(devices: &[Listed], layout: Layout, open: &HashSet<String>) -> Vec<Placed> {
    let router = gateway(devices).map(|device| device.mac.clone());
    let mut out = vec![
        Placed {
            depth: 0,
            row: Row::Internet,
        },
        Placed {
            depth: 1,
            row: Row::Router(router.clone()),
        },
    ];
    let others: Vec<&Listed> = devices
        .iter()
        .filter(|device| Some(&device.mac) != router.as_ref())
        .collect();
    match layout {
        Layout::Uplink => uplink_tree(&others, router.as_deref(), open, &mut out),
        Layout::Kind | Layout::Place => {
            let mut groups: BTreeMap<String, (GroupName, Vec<&Listed>)> = BTreeMap::new();
            for device in &others {
                let name = match layout {
                    Layout::Place => GroupName::Place(device.place.clone()),
                    _ => GroupName::Kind(device.kind),
                };
                // By name, ignoring case; no place / no kind last.
                let sort = match &name {
                    GroupName::Kind(None) | GroupName::Place(None) => "\u{10FFFF}".to_string(),
                    GroupName::Kind(Some(kind)) => kind.key().to_string(),
                    GroupName::Place(Some(place)) => place.to_lowercase(),
                };
                groups
                    .entry(sort)
                    .or_insert_with(|| (name.clone(), Vec::new()))
                    .1
                    .push(device);
            }
            for (_, (name, members)) in groups {
                let key = name.key();
                out.push(Placed {
                    depth: 2,
                    row: Row::Group(name),
                });
                children(&members, &key, 3, open, &mut out, &|_| Vec::new());
            }
        }
    }
    out
}

/// Rows for some devices under one parent, each followed by its own
/// children (`below`). Devices with something under them always show; when
/// the rest are too many they fold to one row (review, 2026-11-19: switches
/// and access points stay visible). Depth is at most [`MAX_DEPTH`] levels
/// below the router, so this never recurses far.
fn children<'a>(
    members: &[&'a Listed],
    parent_key: &str,
    depth: usize,
    open: &HashSet<String>,
    out: &mut Vec<Placed>,
    below: &dyn Fn(&str) -> Vec<&'a Listed>,
) {
    let (branches, leaves): (Vec<&&Listed>, Vec<&&Listed>) = members
        .iter()
        .partition(|device| !below(&device.mac).is_empty());
    for device in branches {
        out.push(Placed {
            depth,
            row: Row::Device(device.mac.clone()),
        });
        children(
            &below(&device.mac),
            &device.mac,
            depth + 1,
            open,
            out,
            below,
        );
    }
    if leaves.len() > FOLD_OVER && !open.contains(parent_key) {
        out.push(Placed {
            depth,
            row: Row::Folded {
                count: leaves.len(),
                open: parent_key.to_string(),
            },
        });
        return;
    }
    for device in leaves {
        out.push(Placed {
            depth,
            row: Row::Device(device.mac.clone()),
        });
    }
}

/// The tree by uplink. A device's parent is its uplink if that device is
/// on the list and the chain reaches the router without a loop; otherwise
/// it hangs off the router.
fn uplink_tree<'a>(
    devices: &[&'a Listed],
    router: Option<&str>,
    open: &HashSet<String>,
    out: &mut Vec<Placed>,
) {
    let by_mac: HashMap<&str, &Listed> = devices
        .iter()
        .map(|device| (device.mac.as_str(), *device))
        .collect();
    // How deep each device sits under the router (0: right under it),
    // worked out once each: a missing uplink, a loop or a chain deeper than
    // MAX_DEPTH puts it right under the router.
    let mut depth_of: HashMap<&str, usize> = HashMap::new();
    for device in devices {
        let mut path: Vec<&str> = Vec::new();
        let mut on_path: HashSet<&str> = HashSet::new();
        let mut here = device.mac.as_str();
        let base = loop {
            if let Some(known) = depth_of.get(here) {
                break Some(*known);
            }
            if !on_path.insert(here) {
                // A loop: everything on it hangs off the router.
                break None;
            }
            path.push(here);
            match by_mac.get(here).and_then(|found| found.uplink.as_deref()) {
                Some(up) if Some(up) != router && by_mac.contains_key(up) => here = up,
                _ => break Some(usize::MAX),
            }
        };
        // Back down the path: each one level below the next.
        let mut level = match base {
            None => {
                for mac in path {
                    depth_of.insert(mac, 0);
                }
                continue;
            }
            Some(usize::MAX) => None,
            Some(known) => Some(known),
        };
        for mac in path.into_iter().rev() {
            let next = match level {
                None => 0,
                Some(above) if above + 1 > MAX_DEPTH => 0,
                Some(above) => above + 1,
            };
            depth_of.insert(mac, next);
            level = Some(next);
        }
    }
    let mut under: HashMap<String, Vec<&'a Listed>> = HashMap::new();
    let mut top: Vec<&'a Listed> = Vec::new();
    for device in devices {
        let parent = device
            .uplink
            .as_deref()
            .filter(|_| depth_of.get(device.mac.as_str()).copied().unwrap_or(0) > 0);
        match parent {
            Some(parent) => under.entry(parent.to_string()).or_default().push(device),
            None => top.push(device),
        }
    }
    // Switches and access points first, then the rest.
    let rank = |device: &&Listed| match device.kind {
        Some(Kind::Switch) => 0,
        Some(Kind::AccessPoint) => 1,
        _ => 2,
    };
    top.sort_by_key(rank);
    for list in under.values_mut() {
        list.sort_by_key(rank);
    }
    let below = |mac: &str| under.get(mac).cloned().unwrap_or_default();
    children(&top, "router", 2, open, out, &below);
}

/// The most groups or devices `?open=` names at once, and the longest key.
const MAX_OPEN: usize = 20;
const MAX_KEY: usize = 400;

/// `?open=` as a set: comma-separated keys (each plain: letters, digits,
/// `:` and `-`).
pub fn opened(query: &str) -> HashSet<String> {
    query
        .split(',')
        .filter(|key| {
            !key.is_empty()
                && key.len() <= MAX_KEY
                && key
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b':' || b == b'-' || b == b'_')
        })
        .take(MAX_OPEN)
        .map(str::to_string)
        .collect()
}

/// The page's address with one more group or device opened.
/// The new key goes first, so the limit never drops it; `#map` keeps the
/// map open on a phone.
pub fn open_link(page: &str, layout: Layout, open: &HashSet<String>, more: &str) -> String {
    let mut others: Vec<&str> = open
        .iter()
        .map(String::as_str)
        .filter(|key| *key != more)
        .collect();
    others.sort_unstable();
    let mut keys = vec![more];
    keys.extend(others.into_iter().take(MAX_OPEN - 1));
    [
        page,
        "?layout=",
        layout.key(),
        "&open=",
        &keys.join(","),
        "#map",
    ]
    .concat()
}

/// The page's address in another layout.
pub fn layout_link(page: &str, layout: Layout) -> String {
    [page, "?layout=", layout.key(), "#map"].concat()
}

/// The drawing is the shared outline (`src/outline.rs`).
pub use crate::outline::{Drawn, INDENT, WIDTH};

/// The drawing's `viewBox`.
pub fn view_box(rows: &[Placed]) -> String {
    crate::outline::view_box(rows.len())
}

/// Where each row goes (see [`crate::outline::geometry`]).
pub fn geometry(rows: &[Placed]) -> Vec<Drawn> {
    let depths: Vec<usize> = rows.iter().map(|placed| placed.depth).collect();
    crate::outline::geometry(&depths)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn device(mac: &str, kind: Option<Kind>, uplink: Option<&str>) -> Listed {
        Listed {
            mac: mac.to_string(),
            name: None,
            reported: None,
            reported_by: None,
            container: None,
            place: None,
            known: false,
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

    fn shape(rows: &[Placed]) -> Vec<(usize, String)> {
        rows.iter()
            .map(|placed| {
                let what = match &placed.row {
                    Row::Internet => "internet".to_string(),
                    Row::Router(_) => "router".to_string(),
                    Row::Group(name) => name.key(),
                    Row::Device(mac) => mac.clone(),
                    Row::Folded { count, .. } => format!("{count} folded"),
                };
                (placed.depth, what)
            })
            .collect()
    }

    #[test]
    fn the_gateway_is_the_router_that_knows_the_line_to_the_internet() {
        // A firewall that counts its line and a second router behind it
        // that says nothing of the internet: the firewall, whichever
        // address sorts first.
        let mut firewall = device("52:54:00:cc:00:01", Some(Kind::Router), None);
        firewall.now.down = Some(206_000);
        let second = device("02:00:00:00:00:01", Some(Kind::Router), None);
        let phone = device("02:00:00:00:00:09", Some(Kind::Wireless), None);
        let devices = vec![second.clone(), phone.clone(), firewall.clone()];
        assert_eq!(gateway(&devices).unwrap().mac, firewall.mac);
        let placed = rows(&devices, Layout::Uplink, &HashSet::new());
        assert!(matches!(&placed[1].row, Row::Router(Some(mac)) if *mac == firewall.mac));
        // A look without a rate (the first after a start) changes nothing:
        // it still counts its line.
        firewall.now.down = None;
        firewall.now.counts_line = Some(true);
        assert_eq!(
            gateway(&[second.clone(), firewall.clone()]).unwrap().mac,
            firewall.mac
        );
        // One that says its internet is up counts as much.
        let mut says = second.clone();
        says.now.internet = Some(true);
        let plain = device("02:00:00:00:00:00", Some(Kind::Router), None);
        assert_eq!(
            gateway(&[plain.clone(), says.clone()]).unwrap().mac,
            says.mac
        );
        // Neither knows: the first by address. A router under another is
        // only the gateway when there is no other.
        assert_eq!(
            gateway(&[second.clone(), plain.clone()]).unwrap().mac,
            plain.mac
        );
        let under = device("02:00:00:00:00:02", Some(Kind::Router), Some(&second.mac));
        assert_eq!(
            gateway(&[under.clone(), second.clone()]).unwrap().mac,
            second.mac
        );
        assert_eq!(
            gateway(std::slice::from_ref(&under)).unwrap().mac,
            under.mac
        );
        assert!(gateway(&[phone]).is_none());
    }

    #[test]
    fn devices_hang_off_their_uplink_and_loops_go_to_the_router() {
        let devices = vec![
            device("r", Some(Kind::Router), None),
            device("ap", Some(Kind::AccessPoint), Some("r")),
            device("phone", Some(Kind::Wireless), Some("ap")),
            device("tv", Some(Kind::Wired), None),
            device("a", None, Some("b")),
            device("b", None, Some("a")),
            device("lost", None, Some("not-on-the-list")),
        ];
        let rows = rows(&devices, Layout::Uplink, &HashSet::new());
        assert_eq!(
            shape(&rows),
            vec![
                (0, "internet".into()),
                (1, "router".into()),
                (2, "ap".into()),
                (3, "phone".into()),
                (2, "tv".into()),
                (2, "a".into()),
                (2, "b".into()),
                (2, "lost".into()),
            ]
        );
        assert_eq!(rows[1].row, Row::Router(Some("r".into())));
    }

    #[test]
    fn each_row_is_drawn_below_and_inside_its_parent() {
        let devices = vec![
            device("ap", Some(Kind::AccessPoint), None),
            device("phone", Some(Kind::Wireless), Some("ap")),
        ];
        let rows = rows(&devices, Layout::Uplink, &HashSet::new());
        let drawn = geometry(&rows);
        assert_eq!(drawn.len(), 4);
        assert!(drawn[0].line.is_none());
        assert!(drawn.windows(2).all(|pair| pair[1].dot_y > pair[0].dot_y));
        assert_eq!(drawn[3].dot_x, drawn[2].dot_x + INDENT);
        assert_eq!(drawn[3].line.as_deref(), Some("M60 94V123H78"));
        assert_eq!(view_box(&rows), "0 0 720 144");
    }

    #[test]
    fn a_long_chain_is_cheap_and_shallow() {
        let mut devices = vec![device("r", Some(Kind::Router), None)];
        for n in 0..4000 {
            let up = if n == 0 {
                "r".to_string()
            } else {
                format!("d{}", n - 1)
            };
            devices.push(device(&format!("d{n}"), None, Some(&up)));
        }
        let started = std::time::Instant::now();
        let rows = rows(&devices, Layout::Uplink, &HashSet::new());
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
        assert!(rows.iter().all(|placed| placed.depth <= 2 + MAX_DEPTH));
        let devices_shown = rows
            .iter()
            .filter(|placed| matches!(placed.row, Row::Device(_)))
            .count();
        assert_eq!(devices_shown, 4000, "every device still shows once");
    }

    #[test]
    fn switches_stay_visible_when_their_neighbours_fold() {
        let mut devices = vec![
            device("sw", Some(Kind::Switch), None),
            device("pc", Some(Kind::Wired), Some("sw")),
        ];
        for n in 0..20 {
            devices.push(device(&format!("w{n:02}"), Some(Kind::Wireless), None));
        }
        let shown = shape(&rows(&devices, Layout::Uplink, &HashSet::new()));
        assert!(shown.contains(&(2, "sw".into())));
        assert!(shown.contains(&(3, "pc".into())));
        assert!(shown.contains(&(2, "20 folded".into())));
        let link = open_link("/n", Layout::Uplink, &HashSet::new(), "router");
        assert_eq!(link, "/n?layout=uplink&open=router#map");
    }

    #[test]
    fn big_groups_fold_until_opened() {
        let mut devices: Vec<Listed> = (0..20)
            .map(|n| device(&format!("w{n:02}"), Some(Kind::Wireless), None))
            .collect();
        devices.push(device("pc", Some(Kind::Wired), None));
        let folded = rows(&devices, Layout::Kind, &HashSet::new());
        assert_eq!(
            shape(&folded),
            vec![
                (0, "internet".into()),
                (1, "router".into()),
                (2, "kind:wired".into()),
                (3, "pc".into()),
                (2, "kind:wireless".into()),
                (3, "20 folded".into()),
            ]
        );
        let open: HashSet<String> = ["kind:wireless".to_string()].into();
        assert_eq!(rows(&devices, Layout::Kind, &open).len(), 4 + 1 + 20);
        assert!(Layout::parse("place").is_some() && Layout::parse("x").is_none());
    }
}

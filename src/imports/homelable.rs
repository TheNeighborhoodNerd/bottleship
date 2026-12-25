//! Homelable's map, for Network and "My diagram": its database (`homelab.db`,
//! copied from its host or uploaded) or its YAML export. Only the columns
//! named here are read; accounts and scan settings never are. Only what is
//! unset here is filled: a name, type, place on the diagram, line label,
//! note or link someone gave in Bottleship stays.

use std::collections::{HashMap, HashSet};
use std::net::IpAddr;

use rusqlite::Connection;
use rusqlite::types::ValueRef;
use yaml_rust2::Yaml;

use super::words;
use crate::integrations::devices::{mac, plain_name};
use crate::network::Listed;
use crate::network::diagram::{self, HEIGHT, LABEL_LETTERS, NodeType, Spot, WIDTH};
use crate::network::own::{self, MAX_NOTES_CHARS, OwnLink};

/// The biggest file read.
pub const MAX_BYTES: usize = 16 * 1024 * 1024;
/// The most nodes and links read.
const MAX_NODES: usize = 2_000;
const MAX_LINKS: usize = 4_000;
/// The most devices offered at once, so the form stays within a form's limit.
pub const MOST: usize = 120;
/// The most their answers take in that form together, written as a form
/// sends them (a letter outside ASCII takes six bytes or more). Room is left
/// for the form's own fields.
const MOST_SENT: usize = MAX_CONFIRM_BYTES - 8 * 1024;
/// The most the preview's form may send: notes are far longer than a
/// Bottleship form's usual answers.
pub const MAX_CONFIRM_BYTES: usize = 256 * 1024;
/// Room left around the diagram's edge: a device is drawn around its place,
/// so half a box must fit.
const EDGE: (f64, f64) = (90.0, 50.0);
/// How deep a node's groups are followed.
const DEPTH: usize = 8;

/// One device of the file.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Node {
    pub mac: Option<String>,
    pub ips: Vec<String>,
    pub name: Option<String>,
    pub kind: Option<NodeType>,
    /// Where Homelable drew it; the YAML export doesn't say.
    pub at: Option<(f64, f64)>,
    pub notes: Option<String>,
}

/// A line between two of [`Map::nodes`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub a: usize,
    pub b: usize,
    pub label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Map {
    pub nodes: Vec<Node>,
    pub links: Vec<Link>,
    /// Canvases besides the one read.
    pub other_canvases: usize,
}

/// What one device would be given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub mac: String,
    /// What the device is called now, if anything.
    pub now: Option<String>,
    pub name: Option<String>,
    pub kind: Option<NodeType>,
    pub at: Option<(i64, i64)>,
    pub label: Option<String>,
    pub notes: Option<String>,
}

/// A link of the file to draw on the Hardware Map as the admin's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drawn {
    pub link: OwnLink,
    /// What its two ends will be called.
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Matched {
    pub changes: Vec<Change>,
    /// Devices whose own name, type or diagram place stays.
    pub names_kept: usize,
    pub types_kept: usize,
    pub places_kept: usize,
    /// Devices of the file that are no device on Network.
    pub missing: usize,
    /// Devices whose own notes stay.
    pub notes_kept: usize,
    /// Links to bring over as the admin's own.
    pub links: Vec<Drawn>,
    /// Links that have an end that is no device here.
    pub links_left: usize,
    /// Labels too long for a line.
    pub long_labels: usize,
    pub other_canvases: usize,
    /// More than [`MOST`] were found.
    pub more: bool,
}

/// Homelable's kinds as ours. What has no close match gets none.
fn kind(word: &str) -> Option<NodeType> {
    Some(match word {
        "router" | "firewall" | "isp" => NodeType::Router,
        "switch" | "cpl" => NodeType::Switch,
        "ap" => NodeType::AccessPoint,
        "server" | "proxmox" | "vm" | "lxc" | "kvm" | "ai_server" | "docker_host"
        | "docker_container" => NodeType::Server,
        "nas" => NodeType::Storage,
        "computer" | "laptop" => NodeType::Computer,
        "mobile" => NodeType::Phone,
        "printer" => NodeType::Printer,
        _ => return None,
    })
}

/// Notes as Bottleship keeps them, cut at its limit.
fn note(text: &str) -> Option<String> {
    own::clean_notes(text).map(|notes| notes.chars().take(MAX_NOTES_CHARS).collect())
}

fn name(text: &str) -> Option<String> {
    plain_name(text).map(|name| name.chars().take(crate::network::MAX_NAME_CHARS).collect())
}

/// Homelable may keep several addresses in one box, split by commas.
fn addresses(text: &str) -> Vec<String> {
    text.split([',', ' ', ';'])
        .filter_map(|part| part.trim().parse::<IpAddr>().ok())
        .take(8)
        .map(|ip| ip.to_string())
        .collect()
}

/// A database or a YAML export, told apart by how it starts.
pub fn read(bytes: &[u8]) -> Result<Map, &'static str> {
    if bytes.len() > MAX_BYTES {
        return Err(words::HOMELABLE_NOT_READ);
    }
    if bytes.starts_with(b"SQLite format 3\0") {
        read_database(bytes)
    } else {
        std::str::from_utf8(bytes)
            .map_err(|_| words::HOMELABLE_NOT_READ)
            .and_then(read_yaml)
    }
}

/// A column as short text: anything else, or too long, is nothing.
fn text(row: &rusqlite::Row<'_>, column: usize) -> rusqlite::Result<String> {
    text_up_to(row, column, 2048)
}

fn text_up_to(row: &rusqlite::Row<'_>, column: usize, most: usize) -> rusqlite::Result<String> {
    Ok(match row.get_ref(column)? {
        ValueRef::Text(bytes) if bytes.len() <= most => {
            std::str::from_utf8(bytes).unwrap_or("").to_string()
        }
        _ => String::new(),
    })
}

fn coordinate(row: &rusqlite::Row<'_>, column: usize) -> rusqlite::Result<f64> {
    #[allow(clippy::cast_precision_loss)]
    let value = match row.get_ref(column)? {
        ValueRef::Real(value) => value,
        ValueRef::Integer(value) => value as f64,
        _ => 0.0,
    };
    Ok(if value.is_finite() {
        value.clamp(-1e6, 1e6)
    } else {
        0.0
    })
}

/// At most `most` rows; more refuses the file.
fn rows<T>(
    db: &Connection,
    sql: &str,
    most: usize,
    mut one: impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>, &'static str> {
    let fail = |_| words::HOMELABLE_NOT_READ;
    let mut statement = db.prepare(sql).map_err(fail)?;
    let mut rows = statement.query([]).map_err(fail)?;
    let mut found = Vec::new();
    while let Some(row) = rows.next().map_err(fail)? {
        if found.len() == most {
            return Err(words::HOMELABLE_NOT_READ);
        }
        found.push(one(row).map_err(fail)?);
    }
    Ok(found)
}

struct Placed {
    id: String,
    canvas: String,
    parent: String,
    at: (f64, f64),
    /// `None` for a group or a text box, which is no device.
    node: Option<Node>,
}

fn read_database(bytes: &[u8]) -> Result<Map, &'static str> {
    let fail = |_| words::HOMELABLE_NOT_READ;
    let db = crate::homepage::homarr_db::open(bytes).map_err(fail)?;
    for table in ["nodes", "edges", "device_inventory"] {
        let ordinary = crate::homepage::homarr_db::ordinary_table(&db, table)
            .map_err(|_| words::HOMELABLE_NOT_READ)?;
        if ordinary != Some(true) {
            return Err(words::HOMELABLE_NOT_READ);
        }
    }
    // The first network canvas; a rack's drawing is not the map.
    let canvases = if crate::homepage::homarr_db::ordinary_table(&db, "designs")
        .map_err(|_| words::HOMELABLE_NOT_READ)?
        == Some(true)
    {
        rows(
            &db,
            "SELECT id FROM designs WHERE design_type = 'network' ORDER BY position, created_at",
            200,
            |row| text(row, 0),
        )?
    } else {
        Vec::new()
    };
    let canvas = canvases.first().cloned().unwrap_or_default();
    let ours = |of: &str| canvas.is_empty() || of.is_empty() || of == canvas;
    let drawn = rows(
        &db,
        "SELECT n.id, n.design_id, n.parent_id, n.pos_x, n.pos_y, n.type, n.label,
                d.id IS NOT NULL, d.mac, d.ip, d.hostname, substr(d.notes, 1, 4000)
           FROM nodes n LEFT JOIN device_inventory d ON d.id = n.device_id",
        MAX_NODES,
        |row| {
            let device: bool = row.get(7)?;
            Ok(Placed {
                id: text(row, 0)?,
                canvas: text(row, 1)?,
                parent: text(row, 2)?,
                at: (coordinate(row, 3)?, coordinate(row, 4)?),
                node: if device {
                    Some(Node {
                        mac: mac(&text(row, 8)?),
                        ips: addresses(&text(row, 9)?),
                        name: name(&text(row, 6)?).or(name(&text(row, 10)?)),
                        kind: kind(&text(row, 5)?),
                        at: None,
                        notes: note(&text_up_to(row, 11, 16 * 1024)?),
                    })
                } else {
                    None
                },
            })
        },
    )?;
    let by_id: HashMap<&str, &Placed> = drawn.iter().map(|one| (one.id.as_str(), one)).collect();
    let mut map = Map {
        other_canvases: canvases.len().saturating_sub(1),
        ..Map::default()
    };
    let mut index: HashMap<&str, usize> = HashMap::new();
    for one in drawn.iter().filter(|one| ours(&one.canvas)) {
        let Some(node) = &one.node else { continue };
        // A node in a group is placed from the group's corner.
        let (mut x, mut y) = one.at;
        let mut parent = by_id.get(one.parent.as_str());
        for _ in 0..DEPTH {
            let Some(group) = parent else { break };
            x += group.at.0;
            y += group.at.1;
            parent = by_id.get(group.parent.as_str());
        }
        index.insert(&one.id, map.nodes.len());
        map.nodes.push(Node {
            at: Some((x, y)),
            ..node.clone()
        });
    }
    let edges = rows(
        &db,
        "SELECT source, target, label, design_id FROM edges",
        MAX_LINKS,
        |row| Ok((text(row, 0)?, text(row, 1)?, text(row, 2)?, text(row, 3)?)),
    )?;
    for (from, to, label, of) in edges {
        if !ours(&of) {
            continue;
        }
        if let (Some(&a), Some(&b)) = (index.get(from.as_str()), index.get(to.as_str())) {
            map.links.push(Link {
                a,
                b,
                label: plain_name(&label),
            });
        }
    }
    Ok(map)
}

/// The export: a list of nodes, each naming the others it links to by label.
fn read_yaml(source: &str) -> Result<Map, &'static str> {
    let file = super::yaml(source).map_err(|_| words::HOMELABLE_NOT_READ)?;
    let entries = file.as_vec().ok_or(words::HOMELABLE_NOT_READ)?;
    if entries.len() > MAX_NODES
        || entries
            .iter()
            .any(|entry| entry["nodeType"].as_str().is_none() || entry["label"].as_str().is_none())
    {
        return Err(words::HOMELABLE_NOT_READ);
    }
    let mut map = Map::default();
    let mut index: HashMap<&str, usize> = HashMap::new();
    for entry in entries {
        let (Some(word), Some(label)) = (entry["nodeType"].as_str(), entry["label"].as_str())
        else {
            continue;
        };
        if matches!(word, "group" | "groupRect" | "text" | "legend" | "grid") {
            continue;
        }
        index.insert(label, map.nodes.len());
        map.nodes.push(Node {
            mac: None,
            ips: entry["ipAddress"]
                .as_str()
                .map(addresses)
                .unwrap_or_default(),
            name: name(label),
            kind: kind(word),
            at: None,
            notes: entry["notes"].as_str().and_then(note),
        });
    }
    for entry in entries {
        let Some(&a) = entry["label"].as_str().and_then(|label| index.get(label)) else {
            continue;
        };
        let listed = entry["links"].as_vec().into_iter().flatten();
        let single = ["parent", "clusterR", "clusterL"]
            .into_iter()
            .map(|key| &entry[key])
            .filter(|link| !matches!(link, Yaml::BadValue));
        for link in listed.chain(single) {
            let Some(&b) = link["label"].as_str().and_then(|label| index.get(label)) else {
                continue;
            };
            if map.links.len() == MAX_LINKS {
                return Err(words::HOMELABLE_NOT_READ);
            }
            map.links.push(Link {
                a,
                b,
                label: link["linkLabel"].as_str().and_then(plain_name),
            });
        }
    }
    Ok(map)
}

/// The file's drawing, shrunk or stretched to fill the diagram.
fn placer(nodes: &[Node]) -> impl Fn((f64, f64)) -> (i64, i64) + use<> {
    let spread = |pick: fn((f64, f64)) -> f64| {
        nodes
            .iter()
            .filter_map(|node| node.at.map(pick))
            .fold(None, |range: Option<(f64, f64)>, value| {
                let (low, high) = range.unwrap_or((value, value));
                Some((low.min(value), high.max(value)))
            })
            .unwrap_or((0.0, 0.0))
    };
    let (across, down) = (spread(|at| at.0), spread(|at| at.1));
    move |at| {
        #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
        let fit = |value: f64, (low, high): (f64, f64), size: i64, edge: f64| {
            let size = size as f64;
            let along = if high > low {
                (value - low) / (high - low)
            } else {
                0.5
            };
            (edge + along * (size - 2.0 * edge)).round() as i64
        };
        (
            fit(at.0, across, WIDTH, EDGE.0),
            fit(at.1, down, HEIGHT, EDGE.1),
        )
    }
}

/// What the file would add to `devices` and their diagram.
pub fn matched(
    map: &Map,
    devices: &[Listed],
    spots: &[Spot],
    notes: &HashMap<String, String>,
    own: &[OwnLink],
) -> Matched {
    let mut out = Matched {
        other_canvases: map.other_canvases,
        ..Matched::default()
    };
    let place = placer(&map.nodes);
    let mut used: HashSet<&str> = HashSet::new();
    // Each node of the file that is a device here.
    let found: Vec<Option<&Listed>> = map
        .nodes
        .iter()
        .map(|node| {
            let device = devices
                .iter()
                .find(|device| node.mac.as_deref() == Some(device.mac.as_str()))
                .or_else(|| {
                    node.mac.is_none().then(|| {
                        devices
                            .iter()
                            .find(|device| device.ips.iter().any(|ip| node.ips.contains(ip)))
                    })?
                })?;
            used.insert(&device.mac).then_some(device)
        })
        .collect();
    // Homelable's lines that are one Bottleship already draws: the label
    // belongs to the device below.
    let mut labels: HashMap<&str, &str> = HashMap::new();
    for link in &map.links {
        let ends = (
            found.get(link.a).copied().flatten(),
            found.get(link.b).copied().flatten(),
        );
        let below = match ends {
            (Some(a), Some(b)) if a.uplink.as_deref() == Some(&b.mac) => Some(a),
            (Some(a), Some(b)) if b.uplink.as_deref() == Some(&a.mac) => Some(b),
            _ => None,
        };
        match (below, link.label.as_deref()) {
            // No cable Bottleship draws: it becomes one of the admin's links.
            (None, label) => {
                let (Some(a), Some(b)) = ends else {
                    out.links_left += 1;
                    continue;
                };
                let (first, second) = own::pair(&a.mac, &b.mac);
                let known = |drawn: &OwnLink| drawn.a == first && drawn.b == second;
                if a.mac == b.mac
                    || own.iter().any(known)
                    || out.links.iter().any(|drawn| known(&drawn.link))
                    || out.links.len() == MOST
                {
                    continue;
                }
                let short = label.filter(|label| label.chars().count() <= LABEL_LETTERS);
                if short.is_none() && label.is_some() {
                    out.long_labels += 1;
                }
                out.links.push(Drawn {
                    link: OwnLink {
                        a: first.to_string(),
                        b: second.to_string(),
                        label: short.map(str::to_string),
                    },
                    from: called(a, map.nodes.get(link.a)),
                    to: called(b, map.nodes.get(link.b)),
                });
            }
            (Some(_), Some(label)) if label.chars().count() > LABEL_LETTERS => {
                out.long_labels += 1;
            }
            (Some(below), Some(label)) => {
                labels.insert(&below.mac, label);
            }
            (Some(_), None) => {}
        }
    }
    // The links' answers share the form with the devices'.
    let mut sent: usize = out
        .links
        .iter()
        .map(|drawn| "&link=".len() + crate::web::form::percent_encode(&drawn.sent()).len())
        .sum();
    for (node, device) in map.nodes.iter().zip(&found) {
        let Some(device) = *device else {
            out.missing += 1;
            continue;
        };
        let spot = spots.iter().find(|spot| spot.mac == device.mac);
        let mut change = Change {
            mac: device.mac.clone(),
            now: device.name.clone().or_else(|| device.reported.clone()),
            name: None,
            kind: None,
            at: None,
            label: None,
            notes: None,
        };
        match (notes.get(&device.mac), &node.notes) {
            (None, there) => change.notes.clone_from(there),
            (Some(here), Some(there)) if here != there => out.notes_kept += 1,
            _ => {}
        }
        match (&device.name, &node.name) {
            (None, Some(name)) => change.name = Some(name.clone()),
            (Some(here), Some(there)) if here != there => out.names_kept += 1,
            _ => {}
        }
        match (spot.and_then(|spot| spot.kind), node.kind) {
            (None, kind) => change.kind = kind,
            (Some(here), Some(there)) if here != there => out.types_kept += 1,
            _ => {}
        }
        match (spot, node.at) {
            (None, Some(at)) => change.at = Some(place(at)),
            (Some(_), Some(_)) => out.places_kept += 1,
            _ => {}
        }
        // A type and a label sit on the diagram: without a place there, none.
        if spot.is_none() && change.at.is_none() {
            change.kind = None;
        } else if spot.is_none_or(|spot| spot.link_label.is_none()) {
            change.label = labels.get(device.mac.as_str()).map(ToString::to_string);
        }
        if change.name.is_none()
            && change.kind.is_none()
            && change.at.is_none()
            && change.label.is_none()
            && change.notes.is_none()
        {
            continue;
        }
        let size = "&device=".len()
            + crate::web::form::percent_encode(&change.sent()).len()
            + change.sent_notes().map_or(0, |notes| {
                "&notes=".len() + crate::web::form::percent_encode(&notes).len()
            });
        if out.more || out.changes.len() == MOST || sent + size > MOST_SENT {
            out.more = true;
        } else {
            sent += size;
            out.changes.push(change);
        }
    }
    out
}

/// What a device of the file will be called: its name here, else the one the
/// file gives it.
fn called(device: &Listed, node: Option<&Node>) -> String {
    device
        .name
        .clone()
        .or_else(|| node.and_then(|node| node.name.clone()))
        .or_else(|| device.reported.clone())
        .unwrap_or_else(|| device.mac.clone())
}

/// Draws the ticked links that aren't there yet. Gives how many were added.
pub fn save_links(db: &Connection, links: &[OwnLink]) -> rusqlite::Result<usize> {
    let mut count = 0;
    for link in links {
        let there = own::links(db)?
            .iter()
            .any(|kept| kept.a == link.a && kept.b == link.b);
        let label = link.label.as_deref().unwrap_or_default();
        if !there && own::add_link(db, &link.a, &link.b, label)? == Ok(true) {
            count += 1;
        }
    }
    Ok(count)
}

impl Drawn {
    /// As one answer of the preview's form.
    pub fn sent(&self) -> String {
        let label = self.link.label.as_deref().unwrap_or_default();
        [self.link.a.as_str(), &self.link.b, label].join("|")
    }
}

/// A link back from the form, checked as if it were typed by hand.
pub fn link_from_sent(value: &str) -> Option<OwnLink> {
    let mut parts = value.splitn(3, '|');
    let (one, other) = (mac(parts.next()?)?, mac(parts.next()?)?);
    let (a, b) = own::pair(&one, &other);
    Some(OwnLink {
        a: a.to_string(),
        b: b.to_string(),
        label: parts.next().and_then(plain_name),
    })
}

/// A device's notes back from the form: its address, then the notes.
pub fn notes_from_sent(value: &str) -> Option<(String, String)> {
    let (device, text) = value.split_once('|')?;
    Some((mac(device)?, note(text)?))
}

/// Fills what is still unset for each change, checked again as it is saved.
/// Gives how many devices got something.
pub fn save(db: &Connection, changes: &[Change]) -> rusqlite::Result<usize> {
    let mut count = 0;
    for change in changes {
        let Some(device) = crate::network::list(db, Some(&change.mac))?
            .into_iter()
            .next()
        else {
            continue;
        };
        let mut changed = false;
        if let Some(name) = &change.name
            && device.name.is_none()
        {
            let place = device.place.as_deref().unwrap_or_default();
            changed |= crate::network::save(db, &change.mac, name, place, device.known)?;
        }
        let spot = |db: &Connection| {
            Ok::<_, rusqlite::Error>(
                diagram::list(db)?
                    .into_iter()
                    .find(|spot| spot.mac == change.mac),
            )
        };
        if let Some(notes) = &change.notes
            && own::notes(db, &change.mac)?.is_none()
        {
            changed |= own::set_notes(db, &change.mac, notes)?;
        }
        if let Some((x, y)) = change.at
            && spot(db)?.is_none()
        {
            changed |= diagram::put(db, &change.mac, x, y, None)?;
        }
        if let Some(there) = spot(db)? {
            if let Some(kind) = change.kind
                && there.kind.is_none()
            {
                changed |= diagram::set_type(db, &change.mac, Some(kind))?;
            }
            if let Some(label) = &change.label
                && there.link_label.is_none()
            {
                changed |= diagram::set_link_label(db, &change.mac, Some(label))? == Ok(true);
            }
        }
        count += usize::from(changed);
    }
    Ok(count)
}

impl Change {
    /// The notes' own answer of the preview's form.
    pub fn sent_notes(&self) -> Option<String> {
        self.notes
            .as_deref()
            .map(|notes| [self.mac.as_str(), notes].join("|"))
    }

    /// As one answer of the preview's form.
    pub fn sent(&self) -> String {
        let (x, y) = self
            .at
            .map(|(x, y)| (x.to_string(), y.to_string()))
            .unwrap_or_default();
        [
            self.mac.as_str(),
            &x,
            &y,
            self.kind.map_or("", NodeType::key),
            &self.label.as_deref().unwrap_or("").replace('|', "/"),
            self.name.as_deref().unwrap_or(""),
        ]
        .join("|")
    }

    /// Back from the form, checked as if it were typed by hand.
    pub fn from_sent(value: &str) -> Option<Self> {
        let mut parts = value.splitn(6, '|');
        let mac = mac(parts.next()?)?;
        let (x, y) = (parts.next()?, parts.next()?);
        let at = x.parse().ok().zip(y.parse().ok());
        let kind = NodeType::parse(parts.next()?);
        let label = Some(parts.next()?.to_string()).filter(|label| !label.is_empty());
        let name = name(parts.next()?);
        Some(Self {
            mac,
            now: None,
            name,
            kind,
            at,
            label,
            notes: None,
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn device(mac: &str, ip: &str, name: Option<&str>, uplink: Option<&str>) -> Listed {
        Listed {
            mac: mac.to_string(),
            name: name.map(str::to_string),
            reported: None,
            reported_by: None,
            container: None,
            place: None,
            known: false,
            first_seen: 1,
            last_seen: 1,
            ips: vec![ip.to_string()],
            kind: None,
            uplink: uplink.map(str::to_string),
            signal: None,
            maker: None,
            maker_by: None,
            announced: Vec::new(),
            sources: Vec::new(),
            now: Default::default(),
        }
    }

    const EXPORT: &str = "
- nodeType: router
  label: Gate Router
  ipAddress: 192.0.2.1
- nodeType: nas
  label: Attic NAS
  ipAddress: 192.0.2.10
  notes: made up
  parent: { label: Gate Router, linkType: ethernet, linkLabel: 10 GbE }
  links:
    - { label: Printer, linkType: virtual, linkLabel: backup }
- nodeType: printer
  label: Printer
  ipAddress: 192.0.2.20
- nodeType: groupRect
  label: Cupboard
";

    #[test]
    fn an_export_is_matched_by_address_and_only_fills_what_is_unset() {
        let map = read(EXPORT.as_bytes()).unwrap();
        assert_eq!((map.nodes.len(), map.links.len()), (3, 2));
        let devices = [
            device("02:00:00:00:00:01", "192.0.2.1", Some("Mine"), None),
            device(
                "02:00:00:00:00:02",
                "192.0.2.10",
                None,
                Some("02:00:00:00:00:01"),
            ),
        ];
        let spots = [Spot {
            mac: "02:00:00:00:00:02".into(),
            x: 1,
            y: 2,
            style: Default::default(),
            kind: None,
            link_label: None,
        }];
        let found = matched(&map, &devices, &spots, &HashMap::new(), &[]);
        // The printer is no device here, so its link is left out.
        assert_eq!(
            (found.missing, found.links_left, found.names_kept),
            (1, 1, 1)
        );
        assert_eq!(found.changes[0].notes.as_deref(), Some("made up"));
        // The router has no place on the diagram and the export gives none.
        assert_eq!(found.changes.len(), 1);
        let nas = &found.changes[0];
        assert_eq!(nas.name.as_deref(), Some("Attic NAS"));
        assert_eq!(nas.kind, Some(NodeType::Storage));
        assert_eq!(nas.label.as_deref(), Some("10 GbE"));
        assert_eq!(nas.at, None);
        let back = Change::from_sent(&nas.sent()).unwrap();
        assert_eq!(
            back,
            Change {
                now: None,
                notes: None,
                ..nas.clone()
            }
        );
        assert_eq!(
            notes_from_sent(&nas.sent_notes().unwrap()),
            Some((nas.mac.clone(), "made up".into()))
        );
    }

    #[test]
    fn a_link_with_no_cable_is_offered_and_own_notes_stay() {
        let map = read(EXPORT.as_bytes()).unwrap();
        let devices = [
            device("02:00:00:00:00:02", "192.0.2.10", None, None),
            device("02:00:00:00:00:03", "192.0.2.20", None, None),
        ];
        let notes = HashMap::from([("02:00:00:00:00:02".to_string(), "mine".to_string())]);
        let found = matched(&map, &devices, &[], &notes, &[]);
        assert_eq!((found.notes_kept, found.links.len()), (1, 1));
        let drawn = &found.links[0];
        assert_eq!(
            (drawn.from.as_str(), drawn.to.as_str()),
            ("Attic NAS", "Printer")
        );
        assert_eq!(link_from_sent(&drawn.sent()), Some(drawn.link.clone()));
        let again = matched(
            &map,
            &devices,
            &[],
            &notes,
            std::slice::from_ref(&drawn.link),
        );
        assert!(again.links.is_empty());
    }

    #[test]
    fn the_preview_never_offers_more_than_its_form_can_send() {
        let map = Map {
            nodes: (0..MOST)
                .map(|at| Node {
                    ips: vec![format!("192.0.2.{at}")],
                    name: Some("\u{5ba2}".repeat(64)),
                    notes: Some("\u{5ba2}".repeat(MAX_NOTES_CHARS)),
                    ..Node::default()
                })
                .collect(),
            ..Map::default()
        };
        let devices: Vec<Listed> = (0..MOST)
            .map(|at| {
                let (mac, ip) = (format!("02:00:00:00:00:{at:02x}"), format!("192.0.2.{at}"));
                device(&mac, &ip, None, None)
            })
            .collect();
        let found = matched(&map, &devices, &[], &HashMap::new(), &[]);
        assert!(!found.changes.is_empty());
        let form: usize = found
            .changes
            .iter()
            .flat_map(|one| [Some(one.sent()), one.sent_notes()])
            .flatten()
            .map(|sent| 8 + crate::web::form::percent_encode(&sent).len())
            .sum();
        assert!(form < MAX_CONFIRM_BYTES, "{form}");
        assert!(found.more);
    }

    /// A database with the tables and columns read, as Homelable 3 has them.
    fn database() -> Vec<u8> {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("homelab.db");
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE designs (id TEXT, design_type TEXT, position INTEGER, created_at TEXT);
             CREATE TABLE device_inventory (id TEXT, ip TEXT, mac TEXT, hostname TEXT, notes TEXT);
             CREATE TABLE nodes (id TEXT, design_id TEXT, device_id TEXT, parent_id TEXT,
                                 type TEXT, label TEXT, pos_x REAL, pos_y REAL);
             CREATE TABLE edges (source TEXT, target TEXT, label TEXT, design_id TEXT);
             INSERT INTO designs VALUES ('main', 'network', 0, '1'), ('attic', 'network', 1, '2');
             INSERT INTO device_inventory VALUES
               ('r', '192.0.2.1', '02:00:00:00:00:01', 'gate', 'made up'),
               ('n', '192.0.2.10, 192.0.2.11', '02:00:00:00:00:02', 'nas', NULL);
             INSERT INTO nodes VALUES
               ('g', 'main', NULL, NULL, 'groupRect', 'Cupboard', 100, 100),
               ('1', 'main', 'r', NULL, 'router', 'Gate Router', 0, 0),
               ('2', 'main', 'n', 'g', 'nas', 'Attic NAS', 100, 100),
               ('3', 'attic', 'n', NULL, 'nas', 'Elsewhere', 900, 900);
             INSERT INTO edges VALUES ('1', '2', '10 GbE', 'main');",
        )
        .unwrap();
        drop(db);
        std::fs::read(path).unwrap()
    }

    #[test]
    fn a_database_gives_the_first_canvas_with_addresses_and_places() {
        let map = read(&database()).unwrap();
        assert_eq!(
            (map.nodes.len(), map.links.len(), map.other_canvases),
            (2, 1, 1)
        );
        let nas = &map.nodes[1];
        assert_eq!(nas.mac.as_deref(), Some("02:00:00:00:00:02"));
        assert_eq!(nas.ips, ["192.0.2.10", "192.0.2.11"]);
        // Inside a group: from the group's corner.
        assert_eq!(nas.at, Some((200.0, 200.0)));
        assert_eq!(map.nodes[0].notes.as_deref(), Some("made up"));
        assert_eq!(nas.notes, None);
    }

    #[test]
    fn other_files_are_refused() {
        for file in [
            "services: []",
            "- name: x",
            "not yaml: [",
            "SQLite format 3\0junk",
        ] {
            assert!(read(file.as_bytes()).is_err(), "{file}");
        }
    }
}

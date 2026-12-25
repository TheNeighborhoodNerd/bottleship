//! Which device is on which port of a switch, read over SNMP (the Scanopy
//! port, S2; see `ghostship/proto/src/snmp.rs`).
//!
//! With `snmp` in the host's own `GHOSTSHIP_ALLOW` (Bottleship can't turn it
//! on) and the switches in the host's own `GHOSTSHIP_SNMP`, Ghostship asks
//! each one, over SNMP v2c, for: its name, its port names, its bridge table
//! (which hardware address was learned on which port) and the LLDP
//! neighbours it heard. That is all: only GET-BULK requests are ever sent
//! (never a set), only to the addresses the host listed (which must be
//! private addresses), at most one walk at a time per switch, each walk
//! bounded in rows and time. The community, SNMP's read password, stays in
//! this file's [`Target`] and is never sent to Bottleship, never shown in an
//! error and never printed. (v2c sends it unencrypted to the switch: use it
//! on a home network only.)
//!
//! The tables read are the standard ones: `sysName`, `ifName` (else
//! `ifDescr`), `dot1dBasePortIfIndex`, the bridge table of `BRIDGE-MIB`
//! (`dot1dTpFdbPort`) and of `Q-BRIDGE-MIB` (`dot1qTpFdbPort`, for switches
//! with VLANs), and `lldpRemSysName` of the LLDP MIB, whose local port
//! number is taken to be the interface index (what almost every switch
//! does). The reading follows Scanopy's `integration/snmp/` in what it asks
//! for; the code is this crate's own. VLANs, spanning tree and vendor
//! quirks are not read yet.

use std::collections::BTreeMap;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use ghostship_proto::snmp::{
    EMPTY, ERROR, MAX_SWITCHES, NO_ANSWER, PortCounters, SLOW, Switch, SwitchCounters, SwitchPort,
    SwitchProblem, checked, checked_counters,
};

/// The most rows read from one table of one switch.
const MAX_ROWS: usize = 4096;
/// Rows asked for in one GET-BULK.
const BULK: u32 = 20;
/// One request's answer.
const REQUEST: Duration = Duration::from_secs(2);
/// Everything from one switch.
const SWITCH_LIMIT: Duration = Duration::from_secs(8);

const SYS_NAME: &[u64] = &[1, 3, 6, 1, 2, 1, 1, 5];
const IF_NAME: &[u64] = &[1, 3, 6, 1, 2, 1, 31, 1, 1, 1, 1];
const IF_DESCR: &[u64] = &[1, 3, 6, 1, 2, 1, 2, 2, 1, 2];
const BASE_PORT_IF: &[u64] = &[1, 3, 6, 1, 2, 1, 17, 1, 4, 1, 2];
const FDB_PORT: &[u64] = &[1, 3, 6, 1, 2, 1, 17, 4, 3, 1, 2];
const FDB_PORT_Q: &[u64] = &[1, 3, 6, 1, 2, 1, 17, 7, 1, 2, 2, 1, 2];
const LLDP_REM_NAME: &[u64] = &[1, 0, 8802, 1, 1, 2, 1, 4, 1, 1, 9];
/// The 64-bit byte counters and the speed of each interface (IF-MIB,
/// ifXTable): ifHCInOctets, ifHCOutOctets, ifHighSpeed.
const IF_HC_IN: &[u64] = &[1, 3, 6, 1, 2, 1, 31, 1, 1, 1, 6];
const IF_HC_OUT: &[u64] = &[1, 3, 6, 1, 2, 1, 31, 1, 1, 1, 10];
const IF_HIGH_SPEED: &[u64] = &[1, 3, 6, 1, 2, 1, 31, 1, 1, 1, 15];
/// The counters are read at most this often, whoever asks and however
/// often: the pace is this machine's, not Bottleship's.
pub const COUNT_EVERY: Duration = Duration::from_secs(10);
/// A switch gets this long for its counters.
const COUNT_LIMIT: Duration = Duration::from_secs(4);
/// The port names and speeds are read again this often; in between only
/// the two counter tables are.
const NAMES_FOR: Duration = Duration::from_secs(300);
/// A switch that gave no counters twice running is left alone this long.
const COUNT_PAUSE: Duration = Duration::from_secs(600);

/// One switch named in `GHOSTSHIP_SNMP`.
#[derive(Clone, PartialEq, Eq)]
pub struct Target {
    /// The name the host gave it, if any (else the switch's own).
    pub label: Option<String>,
    pub address: SocketAddrV4,
    community: Vec<u8>,
}

/// Never shows the community.
impl std::fmt::Debug for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Target")
            .field("label", &self.label)
            .field("address", &self.address)
            .field("community", &"(hidden)")
            .finish()
    }
}

/// `GHOSTSHIP_SNMP`: a comma list of `[name=]address[:port]@community`, like
/// `core=192.168.1.2@public`. At most [`MAX_SWITCHES`]; every address a
/// private one; the name letters, digits, spaces and `- _ .`; the community
/// 1 to 64 plain characters with no space and no comma (and no `=`, which
/// would start a name). An error never repeats a community.
pub fn parse_list(text: &str) -> Result<Vec<Target>, String> {
    let entries: Vec<&str> = text
        .split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .collect();
    if entries.len() > MAX_SWITCHES {
        return Err(format!(
            "GHOSTSHIP_SNMP names {} switches; at most {MAX_SWITCHES} are read",
            entries.len()
        ));
    }
    let mut found: Vec<Target> = Vec::new();
    for (number, entry) in entries.iter().enumerate() {
        let number = number + 1;
        let bad = |why: &str| {
            format!("GHOSTSHIP_SNMP entry {number} {why}; write it like core=192.168.1.2@community")
        };
        let (label, rest) = match entry.split_once('=') {
            Some((label, rest)) => (Some(label.trim()), rest),
            None => (None, *entry),
        };
        let label = match label {
            Some(label) => Some(
                ghostship_proto::lldp::plain(label)
                    .filter(|label| {
                        label
                            .bytes()
                            .all(|byte| byte.is_ascii_alphanumeric() || b" -_.".contains(&byte))
                    })
                    .ok_or_else(|| {
                        bad("has a name with more than letters, digits, spaces, - _ .")
                    })?,
            ),
            None => None,
        };
        let (address, community) = rest
            .split_once('@')
            .ok_or_else(|| bad("has no @ before the community"))?;
        let address = address.trim();
        let (ip, port) = match address.split_once(':') {
            Some((ip, port)) => (
                ip,
                port.parse::<u16>()
                    .ok()
                    .filter(|port| *port != 0)
                    .ok_or_else(|| bad("has a port that isn't a number"))?,
            ),
            None => (address, 161),
        };
        let ip: Ipv4Addr = ip
            .parse()
            .map_err(|_| bad("has an address that isn't an IPv4 address"))?;
        if !(ip.is_private() || ip.is_link_local()) {
            return Err(bad("has an address that isn't a private home address"));
        }
        if community.is_empty()
            || community.len() > 64
            || !community.bytes().all(|byte| (0x21..0x7f).contains(&byte))
        {
            return Err(bad(
                "has a community that isn't 1 to 64 plain characters without spaces",
            ));
        }
        let address = SocketAddrV4::new(ip, port);
        if found.iter().any(|target| target.address == address) {
            return Err(bad("repeats an address"));
        }
        found.push(Target {
            label,
            address,
            community: community.as_bytes().to_vec(),
        });
    }
    Ok(found)
}

/// One value from a table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cell {
    Int(i64),
    Bytes(Vec<u8>),
}

/// A table's rows: what follows the table's own number, and the value.
pub type Rows = Vec<(Vec<u64>, Cell)>;

/// Everything read from one switch.
#[derive(Debug, Default, Clone)]
pub struct Tables {
    pub sys_name: Rows,
    pub if_name: Rows,
    pub if_descr: Rows,
    pub base_port_if: Rows,
    pub fdb: Rows,
    pub fdb_q: Rows,
    pub lldp_name: Rows,
}

fn text(cell: &Cell) -> Option<String> {
    match cell {
        Cell::Bytes(bytes) => String::from_utf8(bytes.clone()).ok(),
        Cell::Int(_) => None,
    }
}

fn number(cell: &Cell) -> Option<u64> {
    match cell {
        Cell::Int(n) => u64::try_from(*n).ok(),
        Cell::Bytes(_) => None,
    }
}

/// A hardware address from the last six parts of a table index.
fn mac_of(index: &[u64]) -> Option<String> {
    let parts = index.get(index.len().checked_sub(6)?..)?;
    let bytes: Vec<String> = parts
        .iter()
        .map(|part| u8::try_from(*part).ok().map(|byte| format!("{byte:02x}")))
        .collect::<Option<_>>()?;
    Some(bytes.join(":"))
}

/// The port for an interface, made the first time it is named.
fn port_entry<'a>(
    ports: &'a mut BTreeMap<u64, SwitchPort>,
    names: &BTreeMap<u64, String>,
    interface: u64,
) -> &'a mut SwitchPort {
    ports.entry(interface).or_insert_with(|| SwitchPort {
        name: names
            .get(&interface)
            .cloned()
            .unwrap_or_else(|| format!("Port {interface}")),
        neighbour: None,
        macs: Vec::new(),
    })
}

/// The switch these tables describe: which hardware addresses were learned
/// on which port, and which ports lead to another switch. `label` is the
/// host's name for it, if it gave one. Checked before it is returned.
pub fn assemble(label: Option<&str>, tables: &Tables) -> Option<Switch> {
    let name = match label {
        Some(label) => label.to_string(),
        None => tables
            .sys_name
            .iter()
            .find(|(index, _)| index.as_slice() == [0])
            .and_then(|(_, cell)| text(cell))?,
    };
    // Interface names, by interface index: ifName, else ifDescr.
    let mut names: BTreeMap<u64, String> = BTreeMap::new();
    for rows in [&tables.if_descr, &tables.if_name] {
        for (index, cell) in rows {
            if let ([interface], Some(name)) = (index.as_slice(), text(cell)) {
                names.insert(*interface, name);
            }
        }
    }
    // The bridge's port numbers are interface indexes on most switches, and
    // dot1dBasePortIfIndex says so on the others.
    let to_interface: BTreeMap<u64, u64> = tables
        .base_port_if
        .iter()
        .filter_map(|(index, cell)| match (index.as_slice(), number(cell)) {
            ([port], Some(interface)) => Some((*port, interface)),
            _ => None,
        })
        .collect();
    let mut ports: BTreeMap<u64, SwitchPort> = BTreeMap::new();
    for (rows, index_len) in [(&tables.fdb, 6), (&tables.fdb_q, 7)] {
        for (index, cell) in rows {
            if index.len() != index_len {
                continue;
            }
            let (Some(mac), Some(bridge_port)) = (mac_of(index), number(cell)) else {
                continue;
            };
            // Port 0 is the switch's own address or a static entry.
            if bridge_port == 0 {
                continue;
            }
            let interface = to_interface
                .get(&bridge_port)
                .copied()
                .unwrap_or(bridge_port);
            port_entry(&mut ports, &names, interface).macs.push(mac);
        }
    }
    for (index, cell) in &tables.lldp_name {
        // timeMark, local port number, remote index.
        if let ([_, local, _], Some(neighbour)) = (index.as_slice(), text(cell)) {
            port_entry(&mut ports, &names, *local).neighbour = Some(neighbour);
        }
    }
    checked(&Switch {
        name,
        ports: ports.into_values().collect(),
    })
}

/// What every switch the host listed gave: those that answered, and why
/// the others did not (S6).
#[derive(Debug, Default)]
pub struct Readout {
    pub switches: Vec<Switch>,
    pub problems: Vec<SwitchProblem>,
}

/// The name a problem is told by: the host's name for the switch, else its
/// address (never the community).
fn told_as(target: &Target) -> String {
    target
        .label
        .clone()
        .unwrap_or_else(|| target.address.ip().to_string())
}

/// Reads every switch the host listed, at the same time (each is asked by one
/// walk only): those that answered, sorted by name and checked, and for each
/// that didn't, why not.
pub async fn read_all(targets: &[Target]) -> Readout {
    let mut set = tokio::task::JoinSet::new();
    for target in targets.iter().take(MAX_SWITCHES) {
        let target = target.clone();
        set.spawn(async move {
            let told = told_as(&target);
            let read = tokio::time::timeout(SWITCH_LIMIT, read_one(&target))
                .await
                .unwrap_or(Err(SLOW));
            (told, read)
        });
    }
    let mut out = Readout::default();
    while let Some(done) = set.join_next().await {
        let Ok((told, read)) = done else { continue };
        match read {
            Ok(switch) if !out.switches.iter().any(|seen| seen.name == switch.name) => {
                out.switches.push(switch);
            }
            Ok(_) => {}
            Err(reason) => out.problems.push(SwitchProblem {
                switch: told,
                reason: reason.to_string(),
            }),
        }
    }
    out.switches.sort_by(|a, b| a.name.cmp(&b.name));
    out.problems.sort_by(|a, b| a.switch.cmp(&b.switch));
    out
}

/// One switch, or the reason it can't be used.
async fn read_one(target: &Target) -> Result<Switch, &'static str> {
    let mut session = snmp2::AsyncSession::new_v2c(target.address, &target.community, 0)
        .await
        .map_err(|_| NO_ANSWER)?;
    let tables = Tables {
        sys_name: walk(&mut session, SYS_NAME).await?,
        if_name: walk(&mut session, IF_NAME).await.unwrap_or_default(),
        if_descr: walk(&mut session, IF_DESCR).await.unwrap_or_default(),
        base_port_if: walk(&mut session, BASE_PORT_IF).await.unwrap_or_default(),
        fdb: walk(&mut session, FDB_PORT).await.unwrap_or_default(),
        fdb_q: walk(&mut session, FDB_PORT_Q).await.unwrap_or_default(),
        lldp_name: walk(&mut session, LLDP_REM_NAME).await.unwrap_or_default(),
    };
    // It answered, but says nothing of which address is on which port.
    if tables.fdb.is_empty() && tables.fdb_q.is_empty() {
        return Err(EMPTY);
    }
    assemble(target.label.as_deref(), &tables).ok_or(ERROR)
}

/// What is remembered of one switch between two readings of its counters.
#[derive(Default)]
struct Known {
    /// The name it is told by, as in the port walk.
    name: Option<String>,
    names: BTreeMap<u64, String>,
    /// Megabits a second, by interface.
    speeds: BTreeMap<u64, u32>,
    named: Option<Instant>,
    failed: u8,
    paused_until: Option<Instant>,
}

/// The pace of the counter readings, for the whole of Ghostship: one
/// reading at a time, [`COUNT_EVERY`] apart.
struct Counting {
    started: Instant,
    last: Option<Instant>,
    known: BTreeMap<SocketAddrV4, Known>,
}

static COUNTING: LazyLock<tokio::sync::Mutex<Counting>> = LazyLock::new(|| {
    tokio::sync::Mutex::new(Counting {
        started: Instant::now(),
        last: None,
        known: BTreeMap::new(),
    })
});

/// The bytes one switch's tables counted on each interface, under the names
/// the port walk gives them, checked. `None` without a name or a counter.
pub fn counters(
    name: &str,
    names: &BTreeMap<u64, String>,
    speeds: &BTreeMap<u64, u32>,
    ms: u64,
    received: &Rows,
    sent: &Rows,
) -> Option<SwitchCounters> {
    let by_interface = |rows: &Rows| -> BTreeMap<u64, u64> {
        rows.iter()
            .filter_map(|(index, cell)| match (index.as_slice(), number(cell)) {
                ([interface], Some(bytes)) => Some((*interface, bytes)),
                _ => None,
            })
            .collect()
    };
    let (received, sent) = (by_interface(received), by_interface(sent));
    let ports: Vec<PortCounters> = received
        .iter()
        .filter_map(|(interface, rx)| {
            Some(PortCounters {
                name: names
                    .get(interface)
                    .cloned()
                    .unwrap_or_else(|| format!("Port {interface}")),
                rx: *rx,
                tx: *sent.get(interface)?,
                speed: speeds.get(interface).copied().filter(|speed| *speed > 0),
            })
        })
        .collect();
    let checked = checked_counters(&SwitchCounters {
        name: name.to_string(),
        ms,
        ports,
    })?;
    (!checked.ports.is_empty()).then_some(checked)
}

/// One switch's counters. Its names and speeds are read at most every
/// [`NAMES_FOR`]; the two counter tables each time.
async fn count_one(target: &Target, known: &mut Known, started: Instant) -> Option<SwitchCounters> {
    let mut session = snmp2::AsyncSession::new_v2c(target.address, &target.community, 0)
        .await
        .ok()?;
    if known.named.is_none_or(|at| at.elapsed() >= NAMES_FOR) {
        let name = match &target.label {
            Some(label) => label.clone(),
            None => walk(&mut session, SYS_NAME)
                .await
                .ok()?
                .iter()
                .find(|(index, _)| index.as_slice() == [0])
                .and_then(|(_, cell)| text(cell))?,
        };
        let mut names = BTreeMap::new();
        for base in [IF_DESCR, IF_NAME] {
            for (index, cell) in walk(&mut session, base).await.unwrap_or_default() {
                if let ([interface], Some(name)) = (index.as_slice(), text(&cell)) {
                    names.insert(*interface, name);
                }
            }
        }
        known.speeds = walk(&mut session, IF_HIGH_SPEED)
            .await
            .unwrap_or_default()
            .iter()
            .filter_map(|(index, cell)| match (index.as_slice(), number(cell)) {
                ([interface], Some(speed)) => Some((*interface, u32::try_from(speed).ok()?)),
                _ => None,
            })
            .collect();
        known.name = Some(name);
        known.names = names;
        known.named = Some(Instant::now());
    }
    let received = walk(&mut session, IF_HC_IN).await.ok()?;
    let sent = walk(&mut session, IF_HC_OUT).await.ok()?;
    // When this switch answered, on this machine's steady clock.
    let ms = u64::try_from(started.elapsed().as_millis()).ok()?;
    counters(
        known.name.as_deref()?,
        &known.names,
        &known.speeds,
        ms,
        &received,
        &sent,
    )
}

/// The bytes every listed switch counted on its ports. `None` when it was
/// asked sooner than [`COUNT_EVERY`] after the last time or while a reading
/// is going on: nothing is sent to a switch then. A switch that gave no
/// counters twice running (it has no 64-bit counters, or doesn't answer)
/// is left alone for [`COUNT_PAUSE`].
pub async fn count_all(targets: &[Target]) -> Option<Vec<SwitchCounters>> {
    let mut counting = COUNTING.try_lock().ok()?;
    if counting.last.is_some_and(|at| at.elapsed() < COUNT_EVERY) {
        return None;
    }
    counting.last = Some(Instant::now());
    let started = counting.started;
    counting
        .known
        .retain(|address, _| targets.iter().any(|target| target.address == *address));
    let mut set = tokio::task::JoinSet::new();
    for target in targets.iter().take(MAX_SWITCHES) {
        let mut known = counting.known.remove(&target.address).unwrap_or_default();
        if known
            .paused_until
            .is_some_and(|until| Instant::now() < until)
        {
            counting.known.insert(target.address, known);
            continue;
        }
        let target = target.clone();
        set.spawn(async move {
            let read = tokio::time::timeout(COUNT_LIMIT, count_one(&target, &mut known, started))
                .await
                .ok()
                .flatten();
            (target.address, known, read)
        });
    }
    let mut out: Vec<SwitchCounters> = Vec::new();
    while let Some(done) = set.join_next().await {
        let Ok((address, mut known, read)) = done else {
            continue;
        };
        match read {
            Some(switch) => {
                known.failed = 0;
                if !out.iter().any(|seen| seen.name == switch.name) {
                    out.push(switch);
                }
            }
            None => {
                known.failed = known.failed.saturating_add(1);
                if known.failed >= 2 {
                    known.failed = 0;
                    known.paused_until = Some(Instant::now() + COUNT_PAUSE);
                }
            }
        }
        counting.known.insert(address, known);
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Some(out)
}

/// A table below `base`, by GET-BULK only: at most [`MAX_ROWS`] rows, and
/// stops at the first answer that isn't below `base` or doesn't move
/// forward (a switch that loops can't keep this going). The reason if the
/// switch didn't answer ([`NO_ANSWER`]) or said it had an error ([`ERROR`]).
async fn walk(session: &mut snmp2::AsyncSession, base: &[u64]) -> Result<Rows, &'static str> {
    let mut rows: Rows = Vec::new();
    let mut at: Vec<u64> = base.to_vec();
    loop {
        let oid = snmp2::Oid::from(&at).map_err(|_| ERROR)?;
        let answer = tokio::time::timeout(REQUEST, session.getbulk(&[&oid], 0, BULK))
            .await
            .map_err(|_| NO_ANSWER)?
            .map_err(|_| NO_ANSWER)?;
        if answer.error_status != 0 {
            return Err(ERROR);
        }
        let mut last: Option<Vec<u64>> = None;
        for (name, value) in answer.varbinds {
            let parts: Vec<u64> = name.iter().ok_or(ERROR)?.collect();
            if !parts.starts_with(base) {
                return Ok(rows);
            }
            let cell = match value {
                snmp2::Value::Integer(n) => Some(Cell::Int(n)),
                snmp2::Value::Unsigned32(n)
                | snmp2::Value::Counter32(n)
                | snmp2::Value::Timeticks(n) => Some(Cell::Int(i64::from(n))),
                // A counter past what fits is left out (nine million
                // terabytes).
                snmp2::Value::Counter64(n) => i64::try_from(n).ok().map(Cell::Int),
                snmp2::Value::OctetString(bytes) => Some(Cell::Bytes(bytes.to_vec())),
                snmp2::Value::EndOfMibView
                | snmp2::Value::NoSuchObject
                | snmp2::Value::NoSuchInstance => return Ok(rows),
                _ => None,
            };
            if let Some(cell) = cell {
                rows.push((parts[base.len()..].to_vec(), cell));
                if rows.len() >= MAX_ROWS {
                    return Ok(rows);
                }
            }
            last = Some(parts);
        }
        match last {
            Some(next) if next > at => at = next,
            _ => return Ok(rows),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn the_list_is_read_and_a_community_is_never_repeated() {
        let list = parse_list("core=192.168.1.2@s3cret, 10.0.0.9:1161@public").unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].label.as_deref(), Some("core"));
        assert_eq!(list[0].address, "192.168.1.2:161".parse().unwrap());
        assert_eq!(list[1].address, "10.0.0.9:1161".parse().unwrap());
        assert!(!format!("{:?}", list[0]).contains("s3cret"));
        assert!(parse_list("").unwrap().is_empty());
        for bad in [
            "192.168.1.2",
            "core=192.168.1.2@",
            "8.8.8.8@secretword",
            "192.168.1.2:0@secretword",
            "switch.local@secretword",
            "192.168.1.2@two words",
            "192.168.1.2@secretword,192.168.1.2:161@other",
            "<b>=192.168.1.2@secretword",
        ] {
            let error = parse_list(bad).unwrap_err();
            assert!(error.starts_with("GHOSTSHIP_SNMP"), "{bad}: {error}");
            assert!(!error.contains("secretword"), "{error}");
        }
        let many: Vec<String> = (1..=9).map(|n| format!("192.168.1.{n}@public")).collect();
        assert!(parse_list(&many.join(",")).is_err());
    }

    /// A made-up switch's tables as an agent keeps them, and what a walk of
    /// one table below `base` returns from it.
    type Mib = BTreeMap<Vec<u64>, Cell>;

    fn below(mib: &Mib, base: &[u64]) -> Rows {
        mib.range(base.to_vec()..)
            .take_while(|(oid, _)| oid.starts_with(base))
            .map(|(oid, cell)| (oid[base.len()..].to_vec(), cell.clone()))
            .collect()
    }

    fn tables(mib: &Mib) -> Tables {
        Tables {
            sys_name: below(mib, SYS_NAME),
            if_name: below(mib, IF_NAME),
            if_descr: below(mib, IF_DESCR),
            base_port_if: below(mib, BASE_PORT_IF),
            fdb: below(mib, FDB_PORT),
            fdb_q: below(mib, FDB_PORT_Q),
            lldp_name: below(mib, LLDP_REM_NAME),
        }
    }

    fn put(mib: &mut Mib, base: &[u64], index: &[u64], cell: Cell) {
        mib.insert([base, index].concat(), cell);
    }

    fn bytes(text: &str) -> Cell {
        Cell::Bytes(text.as_bytes().to_vec())
    }

    /// 8 ports. Bridge port n is interface 100 + n (so the mapping table
    /// matters). Ports 3 and 5 have one device each; port 8 leads to another
    /// switch and many devices are behind it.
    fn core_switch() -> Mib {
        let mut mib = Mib::new();
        put(&mut mib, SYS_NAME, &[0], bytes("core-switch"));
        for n in 1..=8u64 {
            put(&mut mib, IF_NAME, &[100 + n], bytes(&format!("Gi1/0/{n}")));
            put(
                &mut mib,
                IF_DESCR,
                &[100 + n],
                bytes(&format!("GigabitEthernet{n}")),
            );
            put(
                &mut mib,
                BASE_PORT_IF,
                &[n],
                Cell::Int(i64::try_from(100 + n).unwrap()),
            );
        }
        // The old bridge table (6 parts of index): a device on port 3, one on
        // 5, three behind 8, and the switch's own address on port 0.
        let learned: [([u8; 6], i64); 6] = [
            ([0x02, 0, 0, 0, 0, 0x03], 3),
            ([0x02, 0, 0, 0, 0, 0x05], 5),
            ([0x02, 0, 0, 0, 0, 0x81], 8),
            ([0x02, 0, 0, 0, 0, 0x82], 8),
            ([0x02, 0, 0, 0, 0, 0x83], 8),
            ([0x02, 0, 0, 0, 0, 0xaa], 0),
        ];
        for (mac, port) in learned {
            let index: Vec<u64> = mac.iter().map(|byte| u64::from(*byte)).collect();
            put(&mut mib, FDB_PORT, &index, Cell::Int(port));
        }
        // LLDP: port 8 hears another switch (time mark, port, remote index).
        put(&mut mib, LLDP_REM_NAME, &[0, 108, 1], bytes("attic-switch"));
        mib
    }

    #[test]
    fn a_switch_is_read_into_devices_on_ports_and_a_port_that_leads_on() {
        let switch = assemble(None, &tables(&core_switch())).unwrap();
        assert_eq!(switch.name, "core-switch");
        let by_name = |name: &str| switch.ports.iter().find(|port| port.name == name).unwrap();
        assert_eq!(by_name("Gi1/0/3").macs, ["02:00:00:00:00:03"]);
        assert_eq!(by_name("Gi1/0/5").macs, ["02:00:00:00:00:05"]);
        let uplink = by_name("Gi1/0/8");
        assert_eq!(uplink.neighbour.as_deref(), Some("attic-switch"));
        assert_eq!(uplink.macs.len(), 3);
        // Empty ports and the switch's own address (port 0) aren't kept.
        assert_eq!(switch.ports.len(), 3);
        assert!(
            !switch
                .ports
                .iter()
                .any(|port| port.macs.iter().any(|mac| mac.ends_with(":aa")))
        );
    }

    #[test]
    fn the_counters_go_by_the_port_names_of_the_walk() {
        let mut mib = Mib::new();
        put(&mut mib, IF_HC_IN, &[1], Cell::Int(20_000));
        put(&mut mib, IF_HC_OUT, &[1], Cell::Int(2_000_000));
        put(&mut mib, IF_HC_IN, &[2], Cell::Int(7));
        put(&mut mib, IF_HC_OUT, &[2], Cell::Int(9));
        // Received but no sent counter: left out.
        put(&mut mib, IF_HC_IN, &[3], Cell::Int(1));
        let names: BTreeMap<u64, String> = [(1, "Gi1".to_string())].into();
        let speeds: BTreeMap<u64, u32> = [(1, 1000), (2, 0)].into();
        let read = counters(
            "core",
            &names,
            &speeds,
            61_000,
            &below(&mib, IF_HC_IN),
            &below(&mib, IF_HC_OUT),
        )
        .unwrap();
        assert_eq!(read.name, "core");
        assert_eq!(read.ms, 61_000);
        assert_eq!(read.ports.len(), 2);
        // What the switch received and what it sent, not swapped.
        assert_eq!(
            read.ports[0],
            PortCounters {
                name: "Gi1".into(),
                rx: 20_000,
                tx: 2_000_000,
                speed: Some(1000),
            }
        );
        // Without a name, the name the port walk makes; a speed of nought
        // is no speed.
        assert_eq!(read.ports[1].name, "Port 2");
        assert_eq!(read.ports[1].speed, None);
        // No counters at all (a switch without the 64-bit ones): nothing.
        assert!(counters("core", &names, &speeds, 1, &Vec::new(), &Vec::new()).is_none());
    }

    #[test]
    fn the_hosts_name_wins_and_a_vlan_switch_and_missing_names_work() {
        let mut mib = Mib::new();
        put(&mut mib, SYS_NAME, &[0], bytes("sw"));
        // No ifName or mapping tables: ports are named by number. The VLAN
        // table has the VLAN first, then the six parts of the address.
        put(
            &mut mib,
            FDB_PORT_Q,
            &[1, 2, 0, 0, 0, 0, 0x10],
            Cell::Int(4),
        );
        put(
            &mut mib,
            FDB_PORT_Q,
            &[20, 2, 0, 0, 0, 0, 0x11],
            Cell::Int(4),
        );
        // An index of the wrong length is skipped, not guessed at.
        put(&mut mib, FDB_PORT_Q, &[2, 0, 0, 0, 0, 0x12], Cell::Int(4));
        let switch = assemble(Some("attic"), &tables(&mib)).unwrap();
        assert_eq!(switch.name, "attic");
        assert_eq!(switch.ports.len(), 1);
        assert_eq!(switch.ports[0].name, "Port 4");
        assert_eq!(
            switch.ports[0].macs,
            ["02:00:00:00:00:10", "02:00:00:00:00:11"]
        );
        // Without a label or a sysName there is no name to give.
        assert!(assemble(None, &Tables::default()).is_none());
        // Parts that can't be a byte are not an address.
        let mut odd = Mib::new();
        put(&mut odd, FDB_PORT, &[2, 0, 0, 0, 0, 999], Cell::Int(1));
        assert!(assemble(Some("x"), &tables(&odd)).unwrap().ports.is_empty());
    }

    #[test]
    fn a_problem_names_the_switch_by_the_hosts_name_else_its_address_never_the_community() {
        let list = parse_list("core=192.168.1.2@s3cret,10.0.0.9@s3cret2").unwrap();
        assert_eq!(told_as(&list[0]), "core");
        assert_eq!(told_as(&list[1]), "10.0.0.9");
        assert!(!told_as(&list[1]).contains("s3cret"));
    }

    #[test]
    fn only_get_bulk_requests_are_ever_sent() {
        // No write is ever made: this file calls the session for GET-BULK
        // only (the pieces are joined so this test doesn't match itself).
        let source = include_str!("snmp.rs");
        for write in [
            concat!(".se", "t("),
            concat!(".se", "t_many("),
            concat!(".get", "next("),
        ] {
            assert!(!source.contains(write), "{write}");
        }
        assert!(source.contains(concat!(".get", "bulk(")));
    }
}

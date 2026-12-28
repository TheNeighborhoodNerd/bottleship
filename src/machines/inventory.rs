//! What each machine runs, in detail, for the container map (step 51, f147):
//! asked of a Ghostship that says it understands (its Hello lists
//! `inventory`), put together from pages, cleaned, and kept in
//! `machine_inventory`.
//!
//! Everything in an answer is untrusted: pages are only taken for the id
//! this connection asked for, every text is cleaned and cut again here, and
//! lists are cut to the same limits Ghostship keeps to.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use ghostship_proto::inventory::{
    ContainerDetail, ContainerNetwork, FEATURE_INVENTORY, ImageDetail, InventoryPage,
    InventoryPart, InventoryRequest, MAX_CONTAINER_NETWORKS, MAX_CONTAINERS, MAX_DEPENDS,
    MAX_DIGESTS, MAX_IMAGES, MAX_KEY_VALUES, MAX_MOUNTS, MAX_NETWORKS, MAX_PAGES, MAX_QUADLETS,
    MAX_SUBNETS, MAX_TAGS, MAX_TEXT, Mount, NetworkDetail, QUADLET_KEYS, QUADLET_KINDS,
    QuadletFile, VerifiedUnit,
};
use ghostship_proto::{FromGhostship, KEY_LEN, ToGhostship};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use super::clean;

/// Asked this often while connected.
pub const ASK_EVERY_SECONDS: u64 = 600;
/// An answer older than this is asked again when an admin opens the map.
pub const FRESH_SECONDS: i64 = 60;
/// Every page of one answer must arrive within this.
const ANSWER_WITHIN: Duration = Duration::from_secs(60);
/// At most one request this often a machine (the map page asking again
/// and again can't make Ghostship gather again and again).
const ASK_GAP: Duration = Duration::from_secs(60);
/// The most JSON kept for each list.
const MOST_JSON: usize = 400_000;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// A new request.
pub fn request(now: i64) -> ToGhostship {
    ToGhostship::Inventory(InventoryRequest {
        id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
        at: now,
    })
}

/// Whether a Hello says its Ghostship understands inventory requests.
pub fn understood(hello: &FromGhostship) -> bool {
    matches!(hello, FromGhostship::Hello { features, .. }
        if features.iter().take(crate::machines::MAX_FEATURES).any(|word| word == FEATURE_INVENTORY))
}

/// What the machine runs, cleaned, as kept and shown.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Inventory {
    pub at: i64,
    pub containers: Vec<ContainerDetail>,
    pub images: Vec<ImageDetail>,
    pub networks: Vec<NetworkDetail>,
    pub quadlets: Vec<QuadletFile>,
    pub truncated: bool,
}

/// One connection's inventory requests and the answer being put together.
#[derive(Debug, Default)]
pub struct Session {
    understood: bool,
    asked: Option<(u64, Instant)>,
    pages: Option<u32>,
    at: i64,
    truncated: bool,
    got: BTreeMap<u32, InventoryPart>,
    last_asked: Option<Instant>,
}

impl Session {
    pub fn new(hello: &FromGhostship) -> Self {
        Self {
            understood: understood(hello),
            ..Self::default()
        }
    }

    fn in_flight(&self) -> bool {
        self.asked
            .is_some_and(|(_, at)| at.elapsed() < ANSWER_WITHIN)
    }

    /// Whether `request` may go to this Ghostship now; an inventory request
    /// is noted as the one being answered. Other requests always may.
    pub fn admit(&mut self, request: &ToGhostship) -> bool {
        let ToGhostship::Inventory(asked) = request else {
            return true;
        };
        if !self.understood
            || self.in_flight()
            || self.last_asked.is_some_and(|at| at.elapsed() < ASK_GAP)
        {
            return false;
        }
        self.asked = Some((asked.id, Instant::now()));
        self.last_asked = Some(Instant::now());
        self.pages = None;
        self.truncated = false;
        self.got.clear();
        true
    }

    /// Takes one page; the whole answer once its last page is in, dated
    /// `now` (Bottleship's clock, not the machine's). Pages for another id,
    /// out of range, repeated, or disagreeing about how many there are, are
    /// dropped (and a disagreeing one drops the answer).
    pub fn take(&mut self, page: InventoryPage, now: i64) -> Option<Inventory> {
        let (id, asked_at) = self.asked?;
        if page.id != id || asked_at.elapsed() >= ANSWER_WITHIN {
            return None;
        }
        if page.pages == 0 || page.pages > MAX_PAGES || page.page >= page.pages {
            return None;
        }
        match self.pages {
            Some(pages) if pages != page.pages => {
                self.asked = None;
                self.got.clear();
                return None;
            }
            Some(_) => {}
            None => {
                self.pages = Some(page.pages);
                self.at = now;
            }
        }
        self.truncated |= page.truncated;
        self.got.entry(page.page).or_insert(page.part);
        let pages = usize::try_from(page.pages).unwrap_or(usize::MAX);
        if self.got.len() < pages {
            return None;
        }
        self.asked = None;
        let mut answer = Inventory {
            at: self.at,
            truncated: self.truncated,
            ..Inventory::default()
        };
        for part in std::mem::take(&mut self.got).into_values() {
            match part {
                InventoryPart::Containers(items) => answer.containers.extend(items),
                InventoryPart::Images(items) => answer.images.extend(items),
                InventoryPart::Networks(items) => answer.networks.extend(items),
                InventoryPart::Quadlets(items) => answer.quadlets.extend(items),
            }
        }
        Some(cleaned(answer))
    }
}

fn text(s: &str) -> String {
    clean(s, MAX_TEXT)
}

fn texts(list: &[String], most: usize) -> Vec<String> {
    list.iter().take(most).map(|s| text(s)).collect()
}

/// Only hex digits (and `:`), at most `most` of them.
fn hex_ok(s: &str, most: usize) -> String {
    s.chars()
        .filter(|c| c.is_ascii_hexdigit() || *c == ':')
        .take(most)
        .collect()
}

fn container(c: &ContainerDetail) -> ContainerDetail {
    ContainerDetail {
        name: clean(&c.name, 100),
        id: hex_ok(&c.id, 12),
        image: text(&c.image),
        image_id: clean(&c.image_id, 80),
        created: c.created,
        project: c.project.as_deref().map(text),
        service: c.service.as_deref().map(text),
        depends_on: texts(&c.depends_on, MAX_DEPENDS),
        unit_claimed: c.unit_claimed.as_deref().map(text),
        unit_verified: c.unit_verified.as_ref().map(|unit| VerifiedUnit {
            unit: text(&unit.unit),
            source_path: text(&unit.source_path),
        }),
        auto_update: c.auto_update.as_deref().map(|s| clean(s, 20)),
        network_mode: text(&c.network_mode),
        networks: c
            .networks
            .iter()
            .take(MAX_CONTAINER_NETWORKS)
            .map(|n| ContainerNetwork {
                name: text(&n.name),
                ipv4: n.ipv4.as_deref().map(|s| clean(s, 45)),
                ipv6: n.ipv6.as_deref().map(|s| clean(s, 45)),
            })
            .collect(),
        mounts: c
            .mounts
            .iter()
            .take(MAX_MOUNTS)
            .map(|m| Mount {
                kind: clean(&m.kind, 20),
                source: text(&m.source),
                target: text(&m.target),
                read_only: m.read_only,
                socket: m.socket,
            })
            .collect(),
    }
}

fn image(i: &ImageDetail) -> ImageDetail {
    ImageDetail {
        id: clean(&i.id, 80),
        tags: texts(&i.tags, MAX_TAGS),
        digests: texts(&i.digests, MAX_DIGESTS),
        size: i.size,
        created: i.created,
        newer: i.newer,
    }
}

fn network(n: &NetworkDetail) -> NetworkDetail {
    NetworkDetail {
        name: text(&n.name),
        driver: clean(&n.driver, 40),
        subnets: n
            .subnets
            .iter()
            .take(MAX_SUBNETS)
            .map(|s| clean(s, 50))
            .collect(),
        internal: n.internal,
    }
}

/// A quadlet file, if its kind is one Ghostship may send, with only the keys
/// Ghostship may send (a different Ghostship is never trusted to have
/// filtered them).
fn quadlet(q: &QuadletFile) -> Option<QuadletFile> {
    if !QUADLET_KINDS.contains(&q.kind.as_str()) {
        return None;
    }
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    let keys = q
        .keys
        .iter()
        .filter_map(|(key, value)| {
            let known = QUADLET_KEYS.iter().find(|k| **k == key.as_str())?;
            let count = counts.entry(known).or_insert(0);
            *count += 1;
            (*count <= MAX_KEY_VALUES).then(|| ((*known).to_string(), text(value)))
        })
        .collect();
    Some(QuadletFile {
        name: text(&q.name),
        folder: q.folder.min(3),
        kind: q.kind.clone(),
        hmac: hex_ok(&q.hmac, 64),
        keys,
    })
}

/// Cut a list until its JSON fits.
fn fitted<T: Serialize>(mut items: Vec<T>) -> (String, bool) {
    let mut cut = false;
    loop {
        let json = serde_json::to_string(&items).unwrap_or_else(|_| "[]".into());
        if json.len() <= MOST_JSON || items.is_empty() {
            return (json, cut);
        }
        items.truncate(items.len() / 2);
        cut = true;
    }
}

fn cleaned(answer: Inventory) -> Inventory {
    let quadlets: Vec<QuadletFile> = answer
        .quadlets
        .iter()
        .filter_map(quadlet)
        .take(MAX_QUADLETS)
        .collect();
    let truncated = answer.truncated
        || answer.containers.len() > MAX_CONTAINERS
        || answer.images.len() > MAX_IMAGES
        || answer.networks.len() > MAX_NETWORKS
        || answer.quadlets.len() > MAX_QUADLETS;
    Inventory {
        at: answer.at,
        containers: answer
            .containers
            .iter()
            .take(MAX_CONTAINERS)
            .map(container)
            .collect(),
        images: answer.images.iter().take(MAX_IMAGES).map(image).collect(),
        networks: answer
            .networks
            .iter()
            .take(MAX_NETWORKS)
            .map(network)
            .collect(),
        quadlets,
        truncated,
    }
}

/// Keeps a machine's answer, if it is still the machine this connection
/// proved and it still allows `containers`; otherwise any kept one is
/// forgotten. False if the machine is gone or paired again.
pub fn store(
    db: &Connection,
    machine: &str,
    key: &[u8; KEY_LEN],
    answer: Inventory,
) -> rusqlite::Result<bool> {
    let allowed: Option<String> = db
        .query_row(
            "SELECT allowed FROM machines WHERE id = ?1 AND ghostship_key = ?2",
            (machine, key.as_slice()),
            |row| row.get(0),
        )
        .optional()?;
    let Some(allowed) = allowed else {
        return Ok(false);
    };
    if !allowed.split(',').any(|word| word == "containers") {
        forget(db, machine)?;
        return Ok(true);
    }
    let (containers, cut_c) = fitted(answer.containers);
    let (images, cut_i) = fitted(answer.images);
    let (networks, cut_n) = fitted(answer.networks);
    let (quadlets, cut_q) = fitted(answer.quadlets);
    let truncated = answer.truncated || cut_c || cut_i || cut_n || cut_q;
    db.execute(
        "INSERT INTO machine_inventory (machine, at, containers, images, networks, quadlets, truncated)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT (machine) DO UPDATE SET at = excluded.at, containers = excluded.containers,
           images = excluded.images, networks = excluded.networks, quadlets = excluded.quadlets,
           truncated = excluded.truncated",
        (
            machine,
            answer.at,
            containers,
            images,
            networks,
            quadlets,
            i64::from(truncated),
        ),
    )?;
    Ok(true)
}

/// Forgets a machine's answer (it no longer allows `containers`).
pub fn forget(db: &Connection, machine: &str) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM machine_inventory WHERE machine = ?1",
        [machine],
    )?;
    Ok(())
}

/// A machine's last answer, if one is kept.
pub fn get(db: &Connection, machine: &str) -> rusqlite::Result<Option<Inventory>> {
    db.query_row(
        "SELECT at, containers, images, networks, quadlets, truncated FROM machine_inventory WHERE machine = ?1",
        [machine],
        |row| {
            let parse = |index: usize| -> rusqlite::Result<String> { row.get(index) };
            Ok(Inventory {
                at: row.get(0)?,
                containers: serde_json::from_str(&parse(1)?).unwrap_or_default(),
                images: serde_json::from_str(&parse(2)?).unwrap_or_default(),
                networks: serde_json::from_str(&parse(3)?).unwrap_or_default(),
                quadlets: serde_json::from_str(&parse(4)?).unwrap_or_default(),
                truncated: row.get::<_, i64>(5)? == 1,
            })
        },
    )
    .optional()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    use ghostship_proto::inventory::pages;

    fn hello(features: &[&str]) -> FromGhostship {
        FromGhostship::Hello {
            version: "0.1.0".into(),
            hostname: "box".into(),
            os: "Linux".into(),
            arch: "x86_64".into(),
            allowed: vec!["containers".into()],
            features: features.iter().map(|s| (*s).to_string()).collect(),
            seat: None,
            details: None,
        }
    }

    fn asked(session: &mut Session) -> u64 {
        let request = request(1);
        assert!(session.admit(&request));
        match request {
            ToGhostship::Inventory(r) => r.id,
            _ => unreachable!(),
        }
    }

    fn some_parts() -> Vec<InventoryPart> {
        vec![
            InventoryPart::Containers(vec![ContainerDetail {
                name: "jelly\u{202e}fin".into(),
                ..ContainerDetail::default()
            }]),
            InventoryPart::Images(Vec::new()),
            InventoryPart::Networks(Vec::new()),
            InventoryPart::Quadlets(vec![QuadletFile {
                name: "a.container".into(),
                folder: 9,
                kind: "container".into(),
                hmac: "zz00ff".into(),
                keys: vec![
                    ("Pod".into(), "media.pod".into()),
                    ("Environment".into(), "PASSWORD=x".into()),
                ],
            }]),
        ]
    }

    #[test]
    fn an_older_ghostship_is_never_asked() {
        let mut session = Session::new(&hello(&[]));
        assert!(!session.admit(&request(1)));
        // Other requests still go.
        assert!(session.admit(&ToGhostship::Ping(ghostship_proto::Ping { at: 1 })));
        assert!(Session::new(&hello(&["inventory"])).admit(&request(1)));
    }

    #[test]
    fn one_request_at_a_time() {
        let mut session = Session::new(&hello(&["inventory"]));
        asked(&mut session);
        assert!(!session.admit(&request(1)));
    }

    #[test]
    fn a_full_answer_is_cleaned() {
        let mut session = Session::new(&hello(&["inventory"]));
        let id = asked(&mut session);
        let all = pages(id, 5, some_parts(), false);
        let mut done = None;
        for page in all {
            done = session.take(page, 5);
        }
        let done = done.unwrap();
        assert_eq!(done.containers[0].name, "jellyfin");
        let q = &done.quadlets[0];
        assert_eq!(q.keys, vec![("Pod".to_string(), "media.pod".to_string())]);
        assert_eq!(q.folder, 3);
        assert_eq!(q.hmac, "00ff");
        assert_eq!(done.at, 5);
    }

    #[test]
    fn pages_for_another_id_or_out_of_range_are_dropped() {
        let mut session = Session::new(&hello(&["inventory"]));
        let id = asked(&mut session);
        let mut all = pages(id + 1, 5, some_parts(), false);
        assert!(all.drain(..).all(|page| session.take(page, 5).is_none()));
        let mut bad = pages(id, 5, some_parts(), false).remove(0);
        bad.page = bad.pages;
        assert!(session.take(bad, 5).is_none());
        let mut huge = pages(id, 5, some_parts(), false).remove(0);
        huge.pages = MAX_PAGES + 1;
        assert!(session.take(huge, 5).is_none());
    }

    #[test]
    fn a_missing_page_keeps_nothing_and_a_changing_count_drops_the_answer() {
        let mut session = Session::new(&hello(&["inventory"]));
        let id = asked(&mut session);
        let mut all = pages(id, 5, some_parts(), false);
        all.pop();
        assert!(all.into_iter().all(|page| session.take(page, 5).is_none()));

        let mut session = Session::new(&hello(&["inventory"]));
        let id = asked(&mut session);
        let mut all = pages(id, 5, some_parts(), false);
        let first = all.remove(0);
        assert!(session.take(first, 5).is_none());
        let mut second = all.remove(0);
        second.pages += 1;
        assert!(session.take(second, 5).is_none());
        // The rest no longer completes anything.
        assert!(all.into_iter().all(|page| session.take(page, 5).is_none()));
    }

    #[test]
    fn asking_again_soon_after_an_answer_is_refused() {
        let mut session = Session::new(&hello(&["inventory"]));
        let id = asked(&mut session);
        let mut done = None;
        for page in pages(id, 5, some_parts(), false) {
            done = session.take(page, 5);
        }
        assert!(done.is_some());
        // Answered, but within a minute of the last ask: not again.
        assert!(!session.admit(&request(2)));
    }

    #[test]
    fn a_repeated_page_or_one_after_the_answer_adds_nothing() {
        let mut session = Session::new(&hello(&["inventory"]));
        let id = asked(&mut session);
        let all = pages(id, 5, some_parts(), false);
        assert!(all.len() > 1);
        // The first page three times still leaves the answer unfinished.
        for _ in 0..3 {
            assert!(session.take(all[0].clone(), 5).is_none());
        }
        let mut done = None;
        for page in all.iter().skip(1) {
            done = session.take(page.clone(), 5);
        }
        assert!(done.is_some());
        // Late pages for the finished answer are dropped.
        assert!(session.take(all[0].clone(), 5).is_none());
    }

    #[test]
    fn the_answer_is_dated_by_bottleship() {
        let mut session = Session::new(&hello(&["inventory"]));
        let id = asked(&mut session);
        let mut done = None;
        // The machine says the far future; Bottleship's time is kept.
        for page in pages(id, i64::MAX, some_parts(), false) {
            done = session.take(page, 77);
        }
        assert_eq!(done.unwrap().at, 77);
    }

    #[test]
    fn a_quadlet_of_an_unknown_kind_is_dropped() {
        let q = QuadletFile {
            kind: "service".into(),
            ..QuadletFile::default()
        };
        assert!(quadlet(&q).is_none());
    }
}

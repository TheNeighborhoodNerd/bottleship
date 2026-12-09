//! What a machine runs, in more detail than the container list (step 51,
//! the container map): containers' groups, networks and mounts, images,
//! networks, and quadlet files.
//!
//! Sent only in answer to [`InventoryRequest`], which Bottleship sends only
//! to a Ghostship whose Hello lists [`FEATURE_INVENTORY`]: an unknown
//! message, either way, ends an older side's connection.
//!
//! Never in here: a container's environment, its command, labels outside
//! [`LABELS`], or a quadlet file's keys outside [`QUADLET_KEYS`]. Files are
//! represented by a keyed hash, never their contents.

use serde::{Deserialize, Serialize};

/// The feature words a Ghostship lists in its Hello.
pub const FEATURE_INVENTORY: &str = "inventory";
pub const FEATURE_HOSTWATCH: &str = "hostwatch";

/// The most JSON in one page; [`crate::MAX_MESSAGE`] is 60 KiB, the rest is
/// the envelope's.
pub const PAGE_BUDGET: usize = 48 * 1024;
/// The most pages in one answer.
pub const MAX_PAGES: u32 = 16;

pub const MAX_CONTAINERS: usize = 200;
pub const MAX_IMAGES: usize = 300;
pub const MAX_NETWORKS: usize = 64;
pub const MAX_QUADLETS: usize = 200;
pub const MAX_CONTAINER_NETWORKS: usize = 8;
pub const MAX_MOUNTS: usize = 16;
pub const MAX_TAGS: usize = 8;
pub const MAX_DIGESTS: usize = 4;
pub const MAX_SUBNETS: usize = 4;
pub const MAX_DEPENDS: usize = 16;
pub const MAX_KEY_VALUES: usize = 8;
/// The longest text kept in any field.
pub const MAX_TEXT: usize = 200;

/// The only labels sent, so a secret in another label never leaves.
pub const LABELS: [&str; 5] = [
    "com.docker.compose.project",
    "com.docker.compose.service",
    "com.docker.compose.depends_on",
    "PODMAN_SYSTEMD_UNIT",
    "io.containers.autoupdate",
];

/// The only keys read from a quadlet file (never `Environment`, `Secret`,
/// `Exec`, `PodmanArgs` and the like).
pub const QUADLET_KEYS: [&str; 11] = [
    "ContainerName",
    "ServiceName",
    "Image",
    "Pod",
    "PodName",
    "Network",
    "AutoUpdate",
    "Requires",
    "After",
    "Wants",
    "PublishPort",
];

/// The quadlet file kinds, by their ending.
pub const QUADLET_KINDS: [&str; 7] = [
    "container",
    "pod",
    "network",
    "volume",
    "kube",
    "image",
    "build",
];

/// Bottleship asks for the inventory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InventoryRequest {
    pub id: u64,
    pub at: i64,
}

/// One page of an answer. `pages` is the same on every page of one `id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InventoryPage {
    pub id: u64,
    pub at: i64,
    pub page: u32,
    pub pages: u32,
    /// Something was left out to fit [`MAX_PAGES`].
    #[serde(default)]
    pub truncated: bool,
    pub part: InventoryPart,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "of", content = "items", rename_all = "snake_case")]
pub enum InventoryPart {
    Containers(Vec<ContainerDetail>),
    Images(Vec<ImageDetail>),
    Networks(Vec<NetworkDetail>),
    Quadlets(Vec<QuadletFile>),
}

impl InventoryPart {
    fn empty_like(&self) -> Self {
        match self {
            Self::Containers(_) => Self::Containers(Vec::new()),
            Self::Images(_) => Self::Images(Vec::new()),
            Self::Networks(_) => Self::Networks(Vec::new()),
            Self::Quadlets(_) => Self::Quadlets(Vec::new()),
        }
    }

    pub fn len(&self) -> usize {
        match self {
            Self::Containers(items) => items.len(),
            Self::Images(items) => items.len(),
            Self::Networks(items) => items.len(),
            Self::Quadlets(items) => items.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The part with only items `from..to`.
    fn slice(&self, from: usize, to: usize) -> Self {
        fn cut<T: Clone>(items: &[T], from: usize, to: usize) -> Vec<T> {
            items.get(from..to).unwrap_or(&[]).to_vec()
        }
        match self {
            Self::Containers(items) => Self::Containers(cut(items, from, to)),
            Self::Images(items) => Self::Images(cut(items, from, to)),
            Self::Networks(items) => Self::Networks(cut(items, from, to)),
            Self::Quadlets(items) => Self::Quadlets(cut(items, from, to)),
        }
    }
}

/// A container, from the container list only (no `inspect`, so no
/// environment).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ContainerDetail {
    pub name: String,
    /// The first 12 hex characters.
    pub id: String,
    pub image: String,
    pub image_id: String,
    pub created: i64,
    pub project: Option<String>,
    pub service: Option<String>,
    /// Compose's `depends_on` services.
    pub depends_on: Vec<String>,
    /// `PODMAN_SYSTEMD_UNIT`, as the label says: not trusted alone.
    pub unit_claimed: Option<String>,
    /// The unit and quadlet file systemd says run it, checked as for actions.
    pub unit_verified: Option<VerifiedUnit>,
    pub auto_update: Option<String>,
    pub network_mode: String,
    pub networks: Vec<ContainerNetwork>,
    pub mounts: Vec<Mount>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifiedUnit {
    pub unit: String,
    pub source_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ContainerNetwork {
    pub name: String,
    pub ipv4: Option<String>,
    pub ipv6: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Mount {
    /// bind, volume, tmpfs…
    pub kind: String,
    /// A volume's name, or the host folder.
    pub source: String,
    pub target: String,
    pub read_only: bool,
    /// The container socket (Docker's or Podman's) is mounted.
    pub socket: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ImageDetail {
    pub id: String,
    pub tags: Vec<String>,
    pub digests: Vec<String>,
    pub size: u64,
    pub created: i64,
    /// A newer image for one of its tags at the registry (#71); `None`: not
    /// known (not checked, built here, or the registry didn't say).
    #[serde(default)]
    pub newer: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct NetworkDetail {
    pub name: String,
    pub driver: String,
    pub subnets: Vec<String>,
    pub internal: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct QuadletFile {
    /// The file name, like `jellyfin.container` (or `media/jellyfin.container`
    /// one folder down).
    pub name: String,
    /// Which of the host's quadlet folders (0 to 3).
    pub folder: u8,
    /// One of [`QUADLET_KINDS`].
    pub kind: String,
    /// HMAC-SHA256 of the contents, hex, keyed by a secret only Ghostship
    /// holds: it shows a change without letting anyone guess the contents.
    pub hmac: String,
    /// Only [`QUADLET_KEYS`], in file order.
    pub keys: Vec<(String, String)>,
}

/// `s` cut to at most `most` characters, with control characters dropped.
pub fn text(s: &str, most: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(most).collect()
}

/// Compose's `depends_on` label (`db:service_started:false,cache:…`) as
/// service names.
pub fn depends_on(label: &str) -> Vec<String> {
    label
        .split(',')
        .filter_map(|entry| entry.split(':').next())
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(|name| text(name, MAX_TEXT))
        .take(MAX_DEPENDS)
        .collect()
}

fn page_len(page: &InventoryPage) -> usize {
    serde_json::to_vec(page).map_or(usize::MAX, |json| json.len())
}

/// Every page of one answer, each at most [`PAGE_BUDGET`] of JSON. Each part
/// has at least one page (an empty one if it has no items). An item too big
/// for a page on its own is dropped. Past [`MAX_PAGES`], the rest is left out
/// and every page says `truncated`, as it does when `cut` says a list was
/// already cut to its limit.
pub fn pages(id: u64, at: i64, parts: Vec<InventoryPart>, cut: bool) -> Vec<InventoryPage> {
    let mut out: Vec<InventoryPage> = Vec::new();
    let mut truncated = cut;
    let page_of = |part: InventoryPart| InventoryPage {
        id,
        at,
        page: 0,
        pages: 0,
        truncated: false,
        part,
    };
    for part in parts {
        let total = part.len();
        if total == 0 {
            out.push(page_of(part.empty_like()));
            continue;
        }
        let mut from = 0;
        while from < total {
            // The most items from `from` that fit, found by growing one at a
            // time (parts are at most a few hundred items).
            let mut to = from;
            while to < total && page_len(&page_of(part.slice(from, to + 1))) <= PAGE_BUDGET {
                to += 1;
            }
            if to == from {
                // This one item alone is too big: dropped.
                truncated = true;
                from += 1;
                continue;
            }
            out.push(page_of(part.slice(from, to)));
            from = to;
        }
    }
    let most = usize::try_from(MAX_PAGES).unwrap_or(16);
    if out.len() > most {
        out.truncate(most);
        truncated = true;
    }
    let count = u32::try_from(out.len()).unwrap_or(MAX_PAGES);
    for (index, page) in out.iter_mut().enumerate() {
        page.page = u32::try_from(index).unwrap_or(0);
        page.pages = count;
        page.truncated = truncated;
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn image(n: usize, tag_len: usize) -> ImageDetail {
        ImageDetail {
            id: format!("sha256:{n:064x}"),
            tags: vec!["x".repeat(tag_len)],
            ..ImageDetail::default()
        }
    }

    #[test]
    fn every_part_has_a_page_and_pages_are_numbered() {
        let all = pages(
            7,
            100,
            vec![
                InventoryPart::Containers(Vec::new()),
                InventoryPart::Images(vec![image(1, 10)]),
                InventoryPart::Networks(Vec::new()),
                InventoryPart::Quadlets(Vec::new()),
            ],
            false,
        );
        assert_eq!(all.len(), 4);
        for (index, page) in all.iter().enumerate() {
            assert_eq!(page.page as usize, index);
            assert_eq!(page.pages, 4);
            assert_eq!(page.id, 7);
            assert!(!page.truncated);
        }
        assert_eq!(all[1].part.len(), 1);
    }

    #[test]
    fn big_parts_split_and_each_page_fits() {
        let images: Vec<ImageDetail> = (0..300).map(|n| image(n, MAX_TEXT)).collect();
        let all = pages(1, 1, vec![InventoryPart::Images(images)], false);
        assert!(all.len() > 1);
        let kept: usize = all.iter().map(|p| p.part.len()).sum();
        assert_eq!(kept, 300);
        for page in &all {
            assert!(page_len(page) <= PAGE_BUDGET);
            // And it seals in one message with room to spare.
            let message = crate::FromGhostship::Inventory(page.clone());
            assert!(serde_json::to_vec(&message).unwrap().len() < crate::MAX_MESSAGE);
        }
    }

    #[test]
    fn an_item_too_big_alone_is_dropped() {
        let all = pages(
            1,
            1,
            vec![InventoryPart::Images(vec![
                image(1, 10),
                image(2, PAGE_BUDGET),
                image(3, 10),
            ])],
            false,
        );
        let kept: usize = all.iter().map(|p| p.part.len()).sum();
        assert_eq!(kept, 2);
        assert!(all.iter().all(|p| p.truncated));
    }

    #[test]
    fn past_sixteen_pages_the_rest_is_left_out() {
        // Each image nearly fills a page.
        let images: Vec<ImageDetail> = (0..40).map(|n| image(n, PAGE_BUDGET - 400)).collect();
        let all = pages(1, 1, vec![InventoryPart::Images(images)], false);
        assert_eq!(all.len(), MAX_PAGES as usize);
        assert!(all.iter().all(|p| p.truncated && p.pages == MAX_PAGES));
    }

    #[test]
    fn a_cut_list_marks_every_page() {
        let all = pages(1, 1, vec![InventoryPart::Images(vec![image(1, 10)])], true);
        assert!(all.iter().all(|p| p.truncated));
    }

    #[test]
    fn compose_depends_on_gives_service_names() {
        assert_eq!(
            depends_on("db:service_started:false,cache:service_healthy:true"),
            vec!["db".to_string(), "cache".to_string()]
        );
        assert!(depends_on("").is_empty());
        assert_eq!(depends_on(",, x ,").len(), 1);
    }

    #[test]
    fn text_drops_control_characters_and_cuts() {
        assert_eq!(text("a\u{1b}[31mb\n", 10), "a[31mb");
        assert_eq!(text(&"y".repeat(500), MAX_TEXT).len(), MAX_TEXT);
    }

    #[test]
    fn an_answer_round_trips() {
        let page = &pages(
            3,
            9,
            vec![InventoryPart::Quadlets(vec![QuadletFile {
                name: "jellyfin.container".into(),
                folder: 0,
                kind: "container".into(),
                hmac: "ab".into(),
                keys: vec![("Pod".into(), "media.pod".into())],
            }])],
            false,
        )[0];
        let json = serde_json::to_string(&crate::FromGhostship::Inventory(page.clone())).unwrap();
        let back: crate::FromGhostship = serde_json::from_str(&json).unwrap();
        assert_eq!(back, crate::FromGhostship::Inventory(page.clone()));
    }
}

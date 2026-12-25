//! Images, volumes and networks with their disk use, and removing the unused
//! ones (C1, spec 3.4). Ghostship works out why it keeps an item
//! (`kept`); Bottleship only shows it.

use serde::{Deserialize, Serialize};

use crate::inventory::{MAX_PAGES, PAGE_BUDGET};

/// Ghostship answers [`StorageRequest`] (allowed by `containers`).
pub const FEATURE_STORAGE: &str = "storage";
/// Ghostship answers [`PruneRequest`] (allowed by `prune`, volumes by
/// `prune_volumes`).
pub const FEATURE_PRUNE: &str = "prune";
/// Ghostship reads [`StorageRequest::container_sizes`] and answers [`StoragePart::Containers`]
/// (C6 Task 10, Dozzle's disk column).
pub const FEATURE_CONTAINER_SIZES: &str = "container_sizes";
/// The most items of each kind listed.
pub const MAX_ITEMS: usize = 300;
/// The most names in each list of a prune answer.
pub const MAX_PRUNE_NAMES: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StorageRequest {
    pub id: u64,
    pub at: i64,
    /// Also each container's own writable layer. Only sent to a Ghostship with
    /// [`FEATURE_CONTAINER_SIZES`]; left out when false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub container_sizes: bool,
}

/// One container's own disk use: its writable layer (what it wrote over its image).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContainerSpace {
    pub name: String,
    pub size_rw: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageUse {
    pub id: String,
    pub tags: Vec<String>,
    pub size: u64,
    pub shared_size: Option<u64>,
    pub created: i64,
    /// Containers using it, running or stopped.
    pub containers: u32,
    /// Why Ghostship won't remove it, when it won't.
    pub kept: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VolumeUse {
    pub name: String,
    pub driver: String,
    pub mountpoint: String,
    /// `None`: the engine did not measure it.
    pub size: Option<u64>,
    pub created: i64,
    pub containers: u32,
    /// The compose project it belongs to.
    pub project: Option<String>,
    pub kept: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkUse {
    pub name: String,
    pub driver: String,
    pub scope: String,
    pub subnets: Vec<String>,
    pub containers: u32,
    pub kept: Option<String>,
    /// The gateway of each subnet, in the same order as `subnets`: empty text
    /// for a subnet with none. Empty from a Ghostship that does not send it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gateways: Vec<String>,
    /// Whether containers outside a swarm may join it. `None`: the engine did
    /// not say (or an older Ghostship).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attachable: Option<bool>,
    /// The address-management driver (`default`, say). Empty when not said.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ipam_driver: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskTotals {
    pub images: u64,
    pub containers: u64,
    pub volumes: u64,
    pub build_cache: u64,
    pub reclaimable_images: u64,
    pub reclaimable_volumes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum StoragePart {
    Images(Vec<ImageUse>),
    Volumes(Vec<VolumeUse>),
    Networks(Vec<NetworkUse>),
    Totals(DiskTotals),
    /// Only when [`StorageRequest::container_sizes`] asked (an older Bottleship never gets it).
    Containers(Vec<ContainerSpace>),
}

impl StoragePart {
    fn len(&self) -> usize {
        match self {
            Self::Images(items) => items.len(),
            Self::Volumes(items) => items.len(),
            Self::Networks(items) => items.len(),
            Self::Containers(items) => items.len(),
            Self::Totals(_) => 1,
        }
    }

    fn slice(&self, from: usize, to: usize) -> Self {
        fn cut<T: Clone>(items: &[T], from: usize, to: usize) -> Vec<T> {
            items.get(from..to).unwrap_or(&[]).to_vec()
        }
        match self {
            Self::Images(items) => Self::Images(cut(items, from, to)),
            Self::Volumes(items) => Self::Volumes(cut(items, from, to)),
            Self::Networks(items) => Self::Networks(cut(items, from, to)),
            Self::Containers(items) => Self::Containers(cut(items, from, to)),
            Self::Totals(totals) => Self::Totals(totals.clone()),
        }
    }

    fn empty_like(&self) -> Self {
        match self {
            Self::Images(_) => Self::Images(Vec::new()),
            Self::Volumes(_) => Self::Volumes(Vec::new()),
            Self::Networks(_) => Self::Networks(Vec::new()),
            Self::Containers(_) => Self::Containers(Vec::new()),
            Self::Totals(totals) => Self::Totals(totals.clone()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoragePage {
    pub id: u64,
    pub at: i64,
    pub page: u32,
    pub pages: u32,
    pub truncated: bool,
    pub part: StoragePart,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PruneWhat {
    UnusedImages { untagged_only: bool },
    UnusedNetworks,
    UnusedVolumes,
    Image { id: String },
    Network { name: String },
    Volume { name: String },
}

impl PruneWhat {
    /// The allow word this removal needs.
    pub fn word(&self) -> &'static str {
        match self {
            Self::UnusedVolumes | Self::Volume { .. } => "prune_volumes",
            _ => "prune",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PruneRequest {
    pub id: u64,
    pub at: i64,
    pub what: PruneWhat,
}

/// What a removal did: names removed, names kept with the reason, bytes freed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pruned {
    pub removed: Vec<String>,
    pub kept: Vec<(String, String)>,
    pub freed: u64,
}

fn page_len(page: &StoragePage) -> usize {
    serde_json::to_vec(page).map_or(usize::MAX, |json| json.len())
}

/// Every page of one answer, split as the inventory splits: each at most
/// [`PAGE_BUDGET`] of JSON, each part at least one page, an item too big
/// alone dropped, at most [`MAX_PAGES`]; `truncated` says something was left out.
pub fn pages(id: u64, at: i64, parts: Vec<StoragePart>, cut: bool) -> Vec<StoragePage> {
    let mut out: Vec<StoragePage> = Vec::new();
    let mut truncated = cut;
    let page_of = |part: StoragePart| StoragePage {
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
        if let StoragePart::Totals(_) = part {
            out.push(page_of(part));
            continue;
        }
        let mut from = 0;
        while from < total {
            let mut to = from;
            while to < total && page_len(&page_of(part.slice(from, to + 1))) <= PAGE_BUDGET {
                to += 1;
            }
            if to == from {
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
#[path = "storage_tests.rs"]
mod tests;

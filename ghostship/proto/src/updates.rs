//! Container updates (containers C2, spec 4.1): one report per machine of
//! which containers have a newer image, from Podman's own check
//! (`podman auto-update --dry-run`) and Ghostship's registry digest check.
//! Sent only with `update` allowed and only after
//! [`crate::ToGhostship::UpdatesWanted`] in the session (an older Bottleship
//! would end the connection on an unknown message).

use serde::{Deserialize, Serialize};

/// The feature word in a Ghostship's Hello.
pub const FEATURE_UPDATE_CHECK: &str = "update_check";
/// The most containers in one report.
pub const MAX_ITEMS: usize = 200;
/// "Check now" at most this often.
pub const CHECK_GAP_SECONDS: i64 = 600;
/// How many `Newer` items get `why_not` and `volumes` filled.
pub const MAX_EXPLAINED: usize = 50;
/// Named volumes kept per item, and the longest name kept.
pub const MAX_VOLUMES: usize = 8;
pub const MAX_VOLUME_NAME: usize = 64;
/// The longest Podman error, reason, container or image name kept.
pub const MAX_PODMAN_ERROR: usize = 300;
pub const MAX_WHY_NOT: usize = 200;
pub const MAX_NAME: usize = 256;
/// The characters kept of a newer image's digest.
pub const VERSION_CHARS: usize = 16;
/// The longest version label or build day, and project page, kept.
pub const MAX_LABEL: usize = 64;
pub const MAX_PROJECT: usize = 200;
/// What a sealed report may take (the channel adds its own bytes).
pub const REPORT_BUDGET: usize = crate::MAX_MESSAGE - 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateState {
    /// A newer image is waiting for its tag.
    Newer,
    Current,
    /// Not known (the registry wants a login, didn't answer, an image built
    /// here, a real update run's result).
    Unknown,
    /// Made from one exact image (a digest or an id): nothing is newer.
    Pinned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateSource {
    /// Ghostship asked the image's registry.
    Registry,
    /// Podman's own auto-update check.
    Podman,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateItem {
    pub container: String,
    pub image: String,
    pub state: UpdateState,
    pub source: UpdateSource,
    /// Whether Ghostship would update it now (checked only for the first
    /// [`MAX_EXPLAINED`] `Newer` items).
    pub can_update: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why_not: Option<String>,
    /// Run by systemd: updated by restarting its unit.
    #[serde(default, skip_serializing_if = "is_false")]
    pub quadlet: bool,
    /// The container's named volumes, for the Updates tab's data warning.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub volumes: Vec<String>,
    /// Which image is newer: the start of its digest, to tell one newer
    /// version from the next. Missing from an older Ghostship, and when only
    /// Podman's own check answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// What the images say about themselves, for the "What is changing"
    /// screen. Missing from an older Ghostship.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<Change>,
}

/// The labels of the image here and of the newer one. Every word of it is
/// the image maker's, so it is only ever shown, never acted on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    /// The version label of the image here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub have: Option<String>,
    /// The version label of the newer image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub will: Option<String>,
    /// The day the newer image was built (`YYYY-MM-DD`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub built: Option<String>,
    /// The newer image's project page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateReport {
    pub at: i64,
    /// When the newest of the checks behind it finished.
    pub checked_at: i64,
    pub items: Vec<UpdateItem>,
    /// Podman's own check failed as a whole: its words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub podman_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateCheckRequest {
    pub id: u64,
    pub at: i64,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
pub(crate) fn is_false(value: &bool) -> bool {
    !*value
}

/// The first `most` characters of `text`.
pub fn cut(text: &str, most: usize) -> String {
    text.chars().take(most).collect()
}

/// Whether "Check now" is asked again too soon after `last`.
pub fn too_soon(last: Option<i64>, now: i64) -> bool {
    last.is_some_and(|last| now.saturating_sub(last) < CHECK_GAP_SECONDS && now >= last)
}

fn size(report: &UpdateReport) -> usize {
    serde_json::to_vec(&crate::FromGhostship::UpdateReport(report.clone()))
        .map_or(usize::MAX, |json| json.len())
}

/// Makes the report fit one message: lengths cut, at most [`MAX_ITEMS`];
/// when still too big, volume names go from the last items first, then
/// reasons, then the last items themselves.
pub fn fit(mut report: UpdateReport) -> UpdateReport {
    report.items.truncate(MAX_ITEMS);
    report.podman_error = report
        .podman_error
        .map(|words| cut(&words, MAX_PODMAN_ERROR));
    for item in &mut report.items {
        item.container = cut(&item.container, MAX_NAME);
        item.image = cut(&item.image, MAX_NAME);
        item.why_not = item.why_not.take().map(|why| cut(&why, MAX_WHY_NOT));
        item.version = item.version.take().map(|one| cut(&one, VERSION_CHARS));
        if let Some(change) = &mut item.change {
            for label in [&mut change.have, &mut change.will, &mut change.built] {
                *label = label.take().map(|one| cut(&one, MAX_LABEL));
            }
            change.project = change.project.take().map(|one| cut(&one, MAX_PROJECT));
        }
        item.volumes.truncate(MAX_VOLUMES);
        for volume in &mut item.volumes {
            *volume = cut(volume, MAX_VOLUME_NAME);
        }
    }
    if size(&report) <= REPORT_BUDGET {
        return report;
    }
    // The labels go first: they only say more about an update.
    for at in (0..report.items.len()).rev() {
        report.items[at].change = None;
        if size(&report) <= REPORT_BUDGET {
            return report;
        }
    }
    for at in (0..report.items.len()).rev() {
        report.items[at].volumes.clear();
        if size(&report) <= REPORT_BUDGET {
            return report;
        }
    }
    for at in (0..report.items.len()).rev() {
        report.items[at].why_not = None;
        if size(&report) <= REPORT_BUDGET {
            return report;
        }
    }
    while size(&report) > REPORT_BUDGET && report.items.pop().is_some() {}
    report
}

#[cfg(test)]
#[path = "updates_tests.rs"]
mod tests;

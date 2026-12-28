//! What an update is doing while it runs (#686): the steps, and each part of
//! the image being downloaded, as the container engine tells them. Sent only
//! after [`crate::ToGhostship::ProgressAsk`] in the session (an older
//! Bottleship would end the connection on an unknown message). Every message
//! holds the whole state so far, so one that is lost or a new session costs
//! nothing.

use serde::{Deserialize, Serialize};

/// The feature word in a Ghostship's Hello.
pub const FEATURE_UPDATE_PROGRESS: &str = "update_progress";
/// The most image parts in one message: about 10 KiB.
pub const MAX_PARTS: usize = 128;
/// The characters of a part's id, as engines shorten it.
pub const PART_ID_CHARS: usize = 12;
/// The most steps an update names, and the longest container or stack name.
pub const MAX_STEPS: usize = 8;
pub const MAX_NAME: usize = 256;
/// At most one message in this time for an update, unless its step changed.
pub const GAP_MILLIS: u64 = 1000;

/// What an update is doing. A newer sender's steps are [`Step::Other`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", from = "String")]
pub enum Step {
    /// Looking at the container and its registry; nothing downloaded yet.
    #[default]
    Checking,
    Downloading,
    Stopping,
    /// Making the new container.
    Making,
    /// Starting it (for a quadlet or a stack, systemd or compose does).
    Starting,
    /// Watching that it stays up.
    Watching,
    /// The new one failed: the old one is being put back.
    PuttingBack,
    /// Ghostship's own update: it is about to stop.
    Restarting,
    /// And Bottleship waits for the one that comes back.
    Returning,
    Other,
}

impl From<String> for Step {
    fn from(word: String) -> Self {
        match word.as_str() {
            "checking" => Self::Checking,
            "downloading" => Self::Downloading,
            "stopping" => Self::Stopping,
            "making" => Self::Making,
            "starting" => Self::Starting,
            "watching" => Self::Watching,
            "putting_back" => Self::PuttingBack,
            "restarting" => Self::Restarting,
            "returning" => Self::Returning,
            _ => Self::Other,
        }
    }
}

/// Where one part of an image is. Docker says all of them; Podman never says
/// `Waiting` or `Unpacking`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", from = "String")]
pub enum PartState {
    /// The host has it already.
    Here,
    Waiting,
    /// Begun, with no bytes said yet.
    #[default]
    Started,
    Downloading,
    /// Downloaded, not yet unpacked.
    Downloaded,
    Unpacking,
    Done,
    Other,
}

impl From<String> for PartState {
    fn from(word: String) -> Self {
        match word.as_str() {
            "here" => Self::Here,
            "waiting" => Self::Waiting,
            "started" => Self::Started,
            "downloading" => Self::Downloading,
            "downloaded" => Self::Downloaded,
            "unpacking" => Self::Unpacking,
            "done" => Self::Done,
            _ => Self::Other,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Part {
    /// [`PART_ID_CHARS`] hexadecimal characters.
    pub id: String,
    pub state: PartState,
    /// Bytes downloaded (or unpacked) and in all; 0: not said.
    #[serde(default)]
    pub got: u64,
    #[serde(default)]
    pub total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct UpdateProgress {
    /// The container's name, or the stack's.
    pub of: String,
    #[serde(default)]
    pub stack: bool,
    /// What it is doing now.
    pub step: Step,
    /// The steps this update takes, in order.
    #[serde(default)]
    pub plan: Vec<Step>,
    #[serde(default)]
    pub parts: Vec<Part>,
    /// With [`Step::PuttingBack`]: the step that failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<Step>,
    /// Whether `parts` names every part: Docker says them all at once,
    /// Podman each as it reaches it.
    #[serde(default)]
    pub all_listed: bool,
}

/// Whether `id` is a part's id as sent here.
#[must_use]
pub fn part_id_ok(id: &str) -> bool {
    id.len() == PART_ID_CHARS
        && id
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

impl UpdateProgress {
    /// Why this message is refused, when it is: it comes from another
    /// machine, so nothing in it is taken on trust.
    #[must_use]
    pub fn problem(&self) -> Option<&'static str> {
        if self.of.is_empty() || self.of.len() > MAX_NAME || self.of.chars().any(char::is_control) {
            return Some("not a name");
        }
        if self.plan.len() > MAX_STEPS || self.parts.len() > MAX_PARTS {
            return Some("too long");
        }
        if !self.parts.iter().all(|part| part_id_ok(&part.id)) {
            return Some("not a part's id");
        }
        None
    }
}

#[cfg(test)]
#[path = "progress_tests.rs"]
mod tests;

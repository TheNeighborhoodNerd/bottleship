//! Ghostship updating itself, when an admin presses "Update Ghostship".
//! Bottleship only says "now": no image, tag or option goes with it.
//!
//! An older side ends the connection on a message it doesn't know, so
//! Bottleship asks ([`crate::ToGhostship::SelfUpdateAsk`]) only a Ghostship
//! whose Hello lists [`FEATURE_SELF_UPDATE`], once a session, and only then
//! does that Ghostship send [`Status`] (and again whenever it changes) and
//! the last run's [`Outcome`], until [`crate::ToGhostship::SelfUpdateKept`]
//! names it.
//!
//! While a run goes on, the old Ghostship says where it is with
//! [`crate::progress::UpdateProgress`] of [`PROGRESS_NAME`], to a Bottleship
//! that asked for progress: checking, downloading, restarting. After that it
//! is stopped, and Bottleship waits for the Ghostship that comes back.

use serde::{Deserialize, Serialize};

/// The feature word in a Ghostship's Hello.
pub const FEATURE_SELF_UPDATE: &str = "self_update";
/// The allow word the host gives it: one of [`crate::CODE_ONLY_WORDS`], so a
/// passkey can't turn it on.
pub const WORD_UPDATE_GHOSTSHIP: &str = "update_ghostship";
/// `of` in the progress of Ghostship's own update.
pub const PROGRESS_NAME: &str = "ghostship";
/// The longest version, unit or container name, and pin.
pub const MAX_VERSION: usize = 64;
pub const MAX_NAME: usize = 128;

/// Why this host can't be updated with the button, or why a press was
/// refused. A newer sender's reasons are [`Blocked::Other`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", from = "String")]
pub enum Blocked {
    /// The host didn't allow [`WORD_UPDATE_GHOSTSHIP`].
    NotAllowed,
    /// Its file names one version or digest.
    Pinned,
    /// The image was built or loaded on the host.
    BuiltHere,
    /// Its label says `update=off`.
    UpdateOff,
    /// `Pull=always` or `newer`: the next start would fetch whatever is there.
    PullAlways,
    /// The registry is on the host itself.
    LocalRegistry,
    /// Ghostship has no engine socket: readings only.
    NoSocket,
    /// Plain `podman run` with `podman-restart.service` off: a reboot midway
    /// would leave nothing running.
    NoRestartService,
    /// An update of Ghostship is going on.
    RunOpen,
    /// Another action is running.
    Busy,
    /// Ghostship can't reach systemd, which runs it.
    NoBus,
    /// One just ran: [`Status::until`] says when it may again.
    TooSoon,
    /// Plain `podman run` on a Podman before 5.1, which can't change a
    /// container's restart policy.
    OldPodman,
    /// Docker and `podman run`: the name the old one is set aside under is
    /// taken by a container that isn't an earlier update's.
    InTheWay,
    #[default]
    Other,
}

impl From<String> for Blocked {
    fn from(word: String) -> Self {
        match word.as_str() {
            "not_allowed" => Self::NotAllowed,
            "pinned" => Self::Pinned,
            "built_here" => Self::BuiltHere,
            "update_off" => Self::UpdateOff,
            "pull_always" => Self::PullAlways,
            "local_registry" => Self::LocalRegistry,
            "no_socket" => Self::NoSocket,
            "no_restart_service" => Self::NoRestartService,
            "run_open" => Self::RunOpen,
            "busy" => Self::Busy,
            "no_bus" => Self::NoBus,
            "too_soon" => Self::TooSoon,
            "old_podman" => Self::OldPodman,
            "in_the_way" => Self::InTheWay,
            _ => Self::Other,
        }
    }
}

/// How Ghostship is run on the host, for the commands a page shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", from = "String")]
pub enum RunsAs {
    /// A file in `/etc/containers/systemd`.
    RootQuadlet,
    /// A file in an account's `~/.config/containers/systemd`.
    UserQuadlet,
    Docker,
    /// `podman run`.
    Podman,
    /// Compose, with either engine.
    Compose,
    #[default]
    Other,
}

impl From<String> for RunsAs {
    fn from(word: String) -> Self {
        match word.as_str() {
            "root_quadlet" => Self::RootQuadlet,
            "user_quadlet" => Self::UserQuadlet,
            "docker" => Self::Docker,
            "podman" => Self::Podman,
            "compose" => Self::Compose,
            _ => Self::Other,
        }
    }
}

/// What the host says before anything is pressed.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Status {
    /// None: the button works here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked: Option<Blocked>,
    /// With [`Blocked::Pinned`]: the version or digest it names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned: Option<String>,
    /// With [`Blocked::TooSoon`]: when it may again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<i64>,
    #[serde(default)]
    pub runs_as: RunsAs,
    /// The unit (a quadlet) or the container, when it is named for
    /// Ghostship. None: the usual name goes in the commands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// `AutoUpdate=registry`: Podman updates it by itself too.
    #[serde(default)]
    pub auto_update: bool,
}

/// "Update now."
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub at: i64,
    pub id: u64,
    /// Bottleship's number for this run, which [`Outcome`] carries back.
    pub run: u64,
    /// Bottleship's version: nothing newer than it is taken.
    pub version: String,
}

/// Bottleship has stored this run's [`Outcome`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kept {
    pub at: i64,
    pub run: u64,
}

/// How a run ended. A newer sender's ends are [`Ended::Other`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", from = "String")]
pub enum Ended {
    Updated,
    /// Nothing newer under the tag.
    AlreadyNewest,
    /// The newest one is newer than Bottleship. Nothing changed.
    BottleshipOlder,
    /// Nothing changed.
    DownloadFailed,
    /// The one under the tag is older than what runs. Nothing changed.
    ImageOlder,
    /// Its version label can't be read. Nothing changed.
    NoVersion,
    /// The same image that was put back last time. Nothing changed.
    PutBackBefore,
    /// Put back: the new one didn't start.
    DidntStart,
    /// Put back: the new one didn't reach Bottleship.
    DidntReach,
    /// The old one couldn't be put back: someone has to on the host.
    Stuck,
    /// Given up after a few tries at carrying on.
    ByHand,
    /// Something else went wrong before anything changed.
    Failed,
    #[default]
    Other,
}

impl From<String> for Ended {
    fn from(word: String) -> Self {
        match word.as_str() {
            "updated" => Self::Updated,
            "already_newest" => Self::AlreadyNewest,
            "bottleship_older" => Self::BottleshipOlder,
            "download_failed" => Self::DownloadFailed,
            "image_older" => Self::ImageOlder,
            "no_version" => Self::NoVersion,
            "put_back_before" => Self::PutBackBefore,
            "didnt_start" => Self::DidntStart,
            "didnt_reach" => Self::DidntReach,
            "stuck" => Self::Stuck,
            "by_hand" => Self::ByHand,
            "failed" => Self::Failed,
            _ => Self::Other,
        }
    }
}

/// What a run did, from whichever Ghostship is there afterwards.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Outcome {
    pub run: u64,
    pub started: i64,
    pub ended: i64,
    /// The version that ran before.
    pub from: String,
    /// The newest one's version, where it was read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    pub result: Ended,
}

/// `text`, if it is short and has only letters, digits and `also`.
fn only(text: &str, also: &str, most: usize) -> Option<String> {
    let fits = !text.is_empty()
        && text.len() <= most
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || also.contains(c));
    fits.then(|| text.to_string())
}

impl Status {
    /// As Bottleship keeps it: it came from another machine, and the name
    /// goes into commands an admin copies.
    #[must_use]
    pub fn cleaned(mut self) -> Self {
        self.pinned = self.pinned.and_then(|pin| only(&pin, "_.:@+-/", MAX_NAME));
        self.name = self.name.and_then(|name| {
            only(&name, "_.@-", MAX_NAME).filter(|name| {
                name.starts_with(|c: char| c.is_ascii_alphanumeric())
                    && name.to_ascii_lowercase().contains("ghostship")
            })
        });
        self
    }
}

impl Outcome {
    /// As Bottleship keeps it.
    #[must_use]
    pub fn cleaned(mut self) -> Self {
        self.from = only(&self.from, "_.+-", MAX_VERSION).unwrap_or_default();
        self.to = self.to.and_then(|to| only(&to, "_.+-", MAX_VERSION));
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_text_is_kept_from_a_host() {
        let status = |name: &str| {
            Status {
                name: Some(name.to_string()),
                pinned: Some("sha256:0a1b".to_string()),
                ..Status::default()
            }
            .cleaned()
        };
        assert_eq!(
            status("ghostship.service").name.as_deref(),
            Some("ghostship.service")
        );
        for odd in [
            "",
            "ssh.service",
            "-ghostship",
            "ghostship; id",
            "a ghostship",
        ] {
            assert_eq!(status(odd).name, None, "{odd}");
        }
        assert_eq!(status("x").pinned.as_deref(), Some("sha256:0a1b"));
        let outcome = Outcome {
            from: "0.0.7".to_string(),
            to: Some("0.0.8 $(id)".to_string()),
            ..Outcome::default()
        }
        .cleaned();
        assert_eq!((outcome.from.as_str(), outcome.to), ("0.0.7", None));
    }

    #[test]
    fn a_newer_words_are_read_as_other() {
        // And every one of this version's own comes through as itself.
        for why in [
            Blocked::NotAllowed,
            Blocked::Pinned,
            Blocked::BuiltHere,
            Blocked::UpdateOff,
            Blocked::PullAlways,
            Blocked::LocalRegistry,
            Blocked::NoSocket,
            Blocked::NoRestartService,
            Blocked::RunOpen,
            Blocked::Busy,
            Blocked::NoBus,
            Blocked::TooSoon,
            Blocked::OldPodman,
            Blocked::InTheWay,
            Blocked::Other,
        ] {
            let read = serde_json::to_string(&why)
                .ok()
                .and_then(|sent| serde_json::from_str::<Blocked>(&sent).ok());
            assert_eq!(read, Some(why));
        }
        assert_eq!(Blocked::from("later".to_string()), Blocked::Other);
        assert_eq!(RunsAs::from("later".to_string()), RunsAs::Other);
        assert_eq!(Ended::from("later".to_string()), Ended::Other);
    }
}

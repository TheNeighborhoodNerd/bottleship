//! System services on bare metal (step 49d-2, f137): the state of systemd
//! units the host names, and starting, stopping or restarting them.
//!
//! Both ways are gated so an older peer is never sent a message it doesn't
//! know: Ghostship lists [`FEATURE_UNITS`] in its Hello; Bottleship answers
//! once a session with [`crate::ToGhostship::UnitsWanted`], and only then
//! does Ghostship send [`crate::FromGhostship::Units`].

use serde::{Deserialize, Serialize};

/// In a Hello: this Ghostship can read named units and act on them.
pub const FEATURE_UNITS: &str = "units";

/// The most units a host may name, and one report carries.
pub const MAX_UNITS: usize = 16;
/// The longest description kept, in characters.
pub const MAX_DESCRIPTION: usize = 80;

/// One unit's state, as systemd says it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unit {
    /// The name the host gave, like `jellyfin.service`.
    pub name: String,
    /// systemd's one-line description, cut to [`MAX_DESCRIPTION`].
    pub description: String,
    /// `loaded`, `not-found`, `masked`, ...
    pub load: String,
    /// `active`, `inactive`, `failed`, `activating`, `deactivating`, ...
    pub active: String,
    /// The finer state: `running`, `dead`, `exited`, ...
    pub sub: String,
    /// When the state last changed (seconds since 1970); 0 if never.
    pub since: i64,
}

/// What can be done to a unit: no update, enable or disable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnitAction {
    Start,
    Stop,
    Restart,
}

impl UnitAction {
    pub const ALL: [Self; 3] = [Self::Start, Self::Stop, Self::Restart];

    pub fn word(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Restart => "restart",
        }
    }

    pub fn from_word(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.word() == word)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnitActionRequest {
    pub id: u64,
    pub at: i64,
    pub action: UnitAction,
    pub unit: String,
}

/// A system service's name: letters, digits and `:_.-` (no `@`, so no
/// templates; no `/`; no `..`), ending in `.service`, at most 255 long.
pub fn service_name_ok(name: &str) -> bool {
    name.len() <= 255
        && name.len() > ".service".len()
        && name.ends_with(".service")
        && !name.contains("..")
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ":_.-".contains(c))
}

/// Names that are never read or acted on, even when named: stopping any of
/// them would stop Ghostship or lock the owner out. Compared lower-case.
///
/// Only the machine's own `GHOSTSHIP_UNITS` can name a unit at all, so this
/// list guards against a slip there, not against an attacker; polkit (see
/// docs/GHOSTSHIP.md) is the real limit. Stopping a unit also stops the
/// units that need it, which this list can't see.
const DENIED_PREFIXES: [&str; 30] = [
    "ssh",
    "sshd",
    "dbus",
    "systemd-",
    "polkit",
    "docker",
    "containerd",
    "podman",
    "ghostship",
    "bottleship",
    "iptables",
    // Stopping these cuts the machine (and so Ghostship) off the network,
    // or drops its firewall.
    "networkmanager",
    "network-manager",
    "networking",
    "wpa_supplicant",
    "dhcpcd",
    "connman",
    "hostapd",
    "openvpn",
    "wg-quick",
    "zerotier",
    "netbird",
    "tailscale",
    "cloudflared",
    "nftables",
    "ufw",
    "firewalld",
    // The local sign-in prompts, and the timer runner many backups use.
    "getty",
    "agetty",
    "cron",
];

/// Whether a unit name (or alias) is on the deny list: the prefixes above,
/// templates (`@`), and anything with `/` or `..`.
pub fn unit_denied(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains('@')
        || lower.contains('/')
        || lower.contains("..")
        || DENIED_PREFIXES
            .iter()
            .any(|prefix| lower.starts_with(prefix))
}

/// A name Ghostship may read and act on: well formed and not denied.
pub fn unit_allowed(name: &str) -> bool {
    service_name_ok(name) && !unit_denied(name)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn names_are_plain_services() {
        assert!(unit_allowed("jellyfin.service"));
        assert!(unit_allowed("plexmediaserver.service"));
        assert!(unit_allowed("caddy.service"));
        for bad in [
            "jellyfin.socket",
            ".service",
            "a b.service",
            "a/b.service",
            "../x.service",
            "app@1.service",
            "a..b.service",
            "back\\slash.service",
        ] {
            assert!(!unit_allowed(bad), "{bad}");
        }
    }

    #[test]
    fn the_deny_list_covers_what_would_lock_the_owner_out() {
        for denied in [
            "ssh.service",
            "sshd.service",
            "SSH.service",
            "dbus.service",
            "dbus-broker.service",
            "systemd-logind.service",
            "polkit.service",
            "polkitd.service",
            "docker.service",
            "containerd.service",
            "podman.service",
            "podman-restart.service",
            "ghostship.service",
            "bottleship.service",
            "NetworkManager.service",
            "networking.service",
            "wpa_supplicant.service",
            "tailscaled.service",
            "cloudflared.service",
            "nftables.service",
            "ufw.service",
            "firewalld.service",
            "iptables.service",
            "network-manager.service",
            "dhcpcd.service",
            "connman.service",
            "hostapd.service",
            "openvpn.service",
            "openvpn-server@home.service",
            "wg-quick@wg0.service",
            "zerotier-one.service",
            "netbird.service",
            "tailscale.service",
            "getty.service",
            "agetty.service",
            "cron.service",
            "crond.service",
        ] {
            assert!(unit_denied(denied), "{denied}");
            assert!(!unit_allowed(denied), "{denied}");
        }
        assert!(!unit_denied("jellyfin.service"));
    }

    #[test]
    fn actions_have_no_update() {
        assert_eq!(UnitAction::from_word("restart"), Some(UnitAction::Restart));
        assert_eq!(UnitAction::from_word("update"), None);
        assert_eq!(UnitAction::from_word("enable"), None);
    }
}

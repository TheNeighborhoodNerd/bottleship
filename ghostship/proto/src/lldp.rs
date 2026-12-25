//! Which switch port a machine is plugged into, from the LLDP neighbours a
//! local lldpd heard (the Scanopy port, P5).
//!
//! Asked for only of a Ghostship whose Hello lists [`FEATURE_LLDP`]: an
//! unknown message ends an older peer's connection. Follows Scanopy's
//! `daemon/discovery/service/lldpd.rs` (<https://github.com/scanopy/scanopy>,
//! AGPL-3.0-only, the same licence as this crate); unlike it, only short
//! plain names are sent, never the switch's free-text description or its
//! management addresses.

use serde::{Deserialize, Serialize};

pub const FEATURE_LLDP: &str = "lldp";
/// The most neighbours in one report (a machine has a few network ports).
pub const MAX_NEIGHBOURS: usize = 16;
/// The longest name or port kept.
pub const MAX_TEXT: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LldpAsk {
    pub id: u64,
    pub at: i64,
}

/// What lldpd heard, as of the ask.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LldpReport {
    pub id: u64,
    pub at: i64,
    pub neighbours: Vec<LldpNeighbour>,
}

/// One neighbour: the machine's own port it was heard on, and the other end.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LldpNeighbour {
    /// The machine's interface, like `eno1`.
    pub interface: String,
    /// The switch's system name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switch: Option<String>,
    /// The switch's hardware address, when its chassis id is one
    /// (lowercase, colon-separated).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switch_mac: Option<String>,
    /// The switch's port, like `ge-0/0/1` or `Port 7`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<String>,
    /// The switch's description of that port, if it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port_description: Option<String>,
}

/// Text fit to send and show: trimmed, printable ASCII, 1 to [`MAX_TEXT`]
/// long. Anything else is dropped, never cut.
pub fn plain(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty() && text.len() <= MAX_TEXT && text.bytes().all(|b| (0x20..0x7f).contains(&b)))
        .then(|| text.to_string())
}

/// A hardware address in any case, with `:` or `-`, as `aa:bb:cc:dd:ee:ff`.
pub fn mac(text: &str) -> Option<String> {
    let parts: Vec<&str> = text.trim().split([':', '-']).collect();
    (parts.len() == 6
        && parts
            .iter()
            .all(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_hexdigit())))
    .then(|| parts.join(":").to_ascii_lowercase())
}

/// A neighbour fit to send or keep: a plain interface name, and every
/// other field plain (or dropped).
pub fn checked(neighbour: &LldpNeighbour) -> Option<LldpNeighbour> {
    Some(LldpNeighbour {
        interface: plain(&neighbour.interface)?,
        switch: neighbour.switch.as_deref().and_then(plain),
        switch_mac: neighbour.switch_mac.as_deref().and_then(mac),
        port: neighbour.port.as_deref().and_then(plain),
        port_description: neighbour.port_description.as_deref().and_then(plain),
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn only_plain_short_text_and_real_addresses() {
        assert_eq!(plain("  swp1 ").as_deref(), Some("swp1"));
        assert_eq!(plain(" "), None);
        assert_eq!(plain("<b>\u{1b}"), None);
        assert_eq!(plain(&"x".repeat(65)), None);
        assert_eq!(
            mac("C0:C9:89:EF:20:D2").as_deref(),
            Some("c0:c9:89:ef:20:d2")
        );
        assert_eq!(
            mac("c0-c9-89-ef-20-d2").as_deref(),
            Some("c0:c9:89:ef:20:d2")
        );
        assert_eq!(mac("c0:c9:89:ef:20"), None);
        let odd = LldpNeighbour {
            interface: "eno1".into(),
            switch: Some("core\nswitch".into()),
            switch_mac: Some("not a mac".into()),
            port: Some("Port 7".into()),
            port_description: None,
        };
        let kept = checked(&odd).unwrap();
        assert_eq!((kept.switch, kept.switch_mac), (None, None));
        assert_eq!(kept.port.as_deref(), Some("Port 7"));
        assert!(checked(&LldpNeighbour::default()).is_none());
    }
}

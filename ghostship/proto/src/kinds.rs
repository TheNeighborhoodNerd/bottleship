//! What a device says it is over multicast DNS (DNS-SD service types), as a
//! short fixed word: "printer", "cast", "homekit"... Ghostship asks after
//! each sweep (with `sweep` allowed) and sends the words only after this
//! session's [`crate::ToGhostship::KindsWanted`]. Both sides keep only the
//! words in [`KINDS`], so a device can't put text of its own on the page.
//!
//! # Source
//!
//! The service types and what they mean follow Scanopy's DNS-SD browse
//! (`backend/src/daemon/discovery/service/network/mdns`), adapted.
//! Scanopy: <https://github.com/scanopy/scanopy>, 0.20.5, read at commit
//! `0b6e79d`; copyright (C) 2025 mayanayza (as its LICENSE.md names it); GNU
//! Affero General Public License v3, AGPL-3.0-only (its `backend/Cargo.toml`
//! says "AGPL-3.0-only OR LicenseRef-Scanopy-Commercial"; the commercial
//! licence is a separate one we do not use). The licence text is
//! `licenses/AGPL-3.0-scanopy.txt`; the credit is in THIRD-PARTY-NOTICES.md.
//! Changes from Scanopy: a service counts only for the address that answered
//! (Scanopy trusts addresses inside the answer); one service type per question
//! so answers fit 512 bytes; the question is never sent from port 5353; fixed
//! words in place of the device's own text; and it is off unless the machine
//! allows `sweep`.

/// In a Hello: this Ghostship can send device kinds once Bottleship asks
/// with [`crate::ToGhostship::KindsWanted`].
pub const FEATURE_KINDS: &str = "kinds";

/// The most kinds kept for one device.
pub const MAX_KINDS: usize = 8;

/// Each DNS-SD service type asked about (without `.local.`) and the word it
/// stands for. Several types may share a word.
pub const SERVICE_TYPES: [(&str, &str); 22] = [
    ("_ipp._tcp", "printer"),
    ("_ipps._tcp", "printer"),
    ("_printer._tcp", "printer"),
    ("_pdl-datastream._tcp", "printer"),
    ("_scanner._tcp", "scanner"),
    ("_uscan._tcp", "scanner"),
    ("_googlecast._tcp", "cast"),
    ("_airplay._tcp", "airplay"),
    ("_raop._tcp", "airplay"),
    ("_sonos._tcp", "speaker"),
    ("_spotify-connect._tcp", "speaker"),
    ("_hap._tcp", "homekit"),
    ("_hue._tcp", "hue"),
    ("_home-assistant._tcp", "home_assistant"),
    ("_matter._tcp", "matter"),
    ("_esphomelib._tcp", "esphome"),
    ("_workstation._tcp", "computer"),
    ("_companion-link._tcp", "apple"),
    ("_smb._tcp", "files"),
    ("_afpovertcp._tcp", "files"),
    ("_rfb._tcp", "screen_sharing"),
    ("_ssh._tcp", "ssh"),
];

/// Every word a kind may be, in the order the page lists them.
pub const KINDS: [&str; 15] = [
    "printer",
    "scanner",
    "cast",
    "airplay",
    "speaker",
    "homekit",
    "hue",
    "home_assistant",
    "matter",
    "esphome",
    "computer",
    "apple",
    "files",
    "screen_sharing",
    "ssh",
];

/// The word for a DNS-SD service type (`_ipp._tcp`, any case, with or
/// without `.local`), if it is one asked about.
pub fn kind_for_service(service_type: &str) -> Option<&'static str> {
    let service_type = service_type.trim_end_matches('.');
    let service_type = service_type.strip_suffix(".local").unwrap_or(service_type);
    SERVICE_TYPES
        .iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(service_type))
        .map(|(_, word)| *word)
}

/// `word` if it is one of [`KINDS`].
pub fn device_kind(word: &str) -> Option<&'static str> {
    KINDS.iter().find(|known| **known == word).copied()
}

/// The kinds in `words` that are known, each once, in [`KINDS`] order, at
/// most [`MAX_KINDS`].
pub fn clean_kinds<S: AsRef<str>>(words: &[S]) -> Vec<String> {
    KINDS
        .iter()
        .filter(|known| words.iter().any(|word| word.as_ref() == **known))
        .take(MAX_KINDS)
        .map(|known| (*known).to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_service_type_maps_to_a_known_kind() {
        for (_, word) in SERVICE_TYPES {
            assert_eq!(device_kind(word), Some(word));
        }
        assert_eq!(kind_for_service("_IPP._tcp.local."), Some("printer"));
        assert_eq!(kind_for_service("_googlecast._tcp"), Some("cast"));
        assert_eq!(kind_for_service("_unknown._tcp.local"), None);
    }

    #[test]
    fn only_known_words_survive_once_in_order() {
        let words = ["ssh", "<b>", "printer", "ssh", "cast"];
        assert_eq!(clean_kinds(&words), vec!["printer", "cast", "ssh"]);
        assert!(clean_kinds::<&str>(&[]).is_empty());
        assert_eq!(device_kind("PRINTER"), None);
    }
}

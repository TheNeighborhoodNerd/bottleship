//! Who made a device, from its hardware address (step 52, f150): the
//! IEEE's public list of address blocks (MA-L, the first three bytes),
//! shipped inside Bottleship (`oui.tsv`, made by `scripts/oui.py`), so a
//! lookup never goes out on the network. IEEE asserts no copyright in the
//! list and doesn't restrict passing it on.
//!
//! A private (locally administered) address, the kind phones make up for
//! each Wi-Fi network, has no maker: the second hex digit is 2, 6, A or E.

use std::sync::OnceLock;

/// Prefix (`3C22FB`), a tab, the maker's short name; `#` lines are notes.
const LIST: &str = include_str!("oui.tsv");

/// The list, sorted by prefix, read once.
fn table() -> &'static [(u32, &'static str)] {
    static TABLE: OnceLock<Vec<(u32, &'static str)>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut rows: Vec<(u32, &'static str)> = LIST
            .lines()
            .filter(|line| !line.starts_with('#'))
            .filter_map(|line| {
                let (prefix, name) = line.split_once('\t')?;
                let name = name.trim();
                (prefix.len() == 6 && !name.is_empty())
                    .then(|| u32::from_str_radix(prefix, 16).ok())
                    .flatten()
                    .map(|prefix| (prefix, name))
            })
            .collect();
        rows.sort_unstable_by_key(|(prefix, _)| *prefix);
        rows.dedup_by_key(|(prefix, _)| *prefix);
        rows
    })
}

/// The first three bytes of a hardware address in the usual form (`3c:22:…`).
fn first_three(mac: &str) -> Option<u32> {
    let hex: String = mac.split(':').take(3).collect();
    (hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| u32::from_str_radix(&hex, 16).ok())
        .flatten()
}

/// Whether `mac` is a private (locally administered) address. Anything
/// that isn't a hardware address counts as private: it names no maker.
pub fn private(mac: &str) -> bool {
    first_three(mac).is_none_or(|prefix| (prefix >> 16) & 0x02 != 0)
}

/// Who made the device with hardware address `mac` (as
/// [`crate::integrations::devices::mac`] writes it), if the list knows.
/// Never for a private address.
pub fn maker(mac: &str) -> Option<&'static str> {
    if private(mac) {
        return None;
    }
    let prefix = first_three(mac)?;
    let table = table();
    table
        .binary_search_by_key(&prefix, |(known, _)| *known)
        .ok()
        .and_then(|at| table.get(at))
        .map(|(_, name)| *name)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn makers_come_from_the_list() {
        assert_eq!(maker("b8:27:eb:12:34:56"), Some("Raspberry Pi Foundation"));
        assert_eq!(maker("3c:22:fb:12:34:56"), Some("Apple"));
        assert_eq!(maker("00:1a:11:00:00:01"), Some("Google"));
        assert!(table().len() > 30_000, "{}", table().len());
        assert!(table().windows(2).all(|pair| pair[0].0 < pair[1].0));
        assert!(
            table()
                .iter()
                .all(|(_, name)| name.chars().count() <= 48 && !name.chars().any(char::is_control))
        );
    }

    #[test]
    fn private_addresses_have_no_maker() {
        for second in ['2', '6', 'a', 'e'] {
            let mac = format!("b{second}:27:eb:12:34:56");
            assert!(private(&mac), "{mac}");
            assert_eq!(maker(&mac), None, "{mac}");
        }
        // Docker's made-up addresses too.
        assert!(private("02:42:ac:11:00:02"));
        for second in ['0', '4', '8', 'c'] {
            assert!(!private(&format!("b{second}:27:eb:12:34:56")));
        }
        for junk in ["", "b8:27", "zz:27:eb:12:34:56", "b827eb123456"] {
            assert!(private(junk), "{junk}");
            assert_eq!(maker(junk), None);
        }
    }
}

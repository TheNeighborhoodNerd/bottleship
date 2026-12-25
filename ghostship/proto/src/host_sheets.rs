//! What a host's own services say about it (0.0.6): its disks (UDisks2),
//! its network settings (NetworkManager) and its accounts
//! (AccountsService), for the System tab.

use serde::{Deserialize, Serialize};

pub const FEATURE_DISKS: &str = "system_disks";
pub const FEATURE_NETWORK: &str = "system_network";
pub const FEATURE_ACCOUNTS: &str = "system_accounts";
pub const WORD_DISKS: &str = "disks_read";
pub const WORD_NETWORK: &str = "network_read";
pub const WORD_ACCOUNTS: &str = "accounts_read";

/// The most of each thing sent.
pub const MAX_DISKS: usize = 64;
pub const MAX_VOLUMES: usize = 128;
pub const MAX_CARDS: usize = 96;
pub const MAX_PEOPLE: usize = 128;
const MAX_NAME: usize = 128;
/// The most addresses, mount places or names in one row.
const MAX_FEW: usize = 8;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiskKind {
    Nvme,
    Ssd,
    HardDrive,
    Usb,
    Virtual,
    #[default]
    Other,
}

/// One whole disk.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostDisk {
    /// Its device, like `sda`.
    pub device: String,
    pub model: String,
    pub size: u64,
    pub kind: DiskKind,
    pub parts: u32,
    /// Nothing can be written to it.
    #[serde(default)]
    pub read_only: bool,
    /// Its serial number (or worldwide name), so twins can be told apart;
    /// empty if it has none.
    #[serde(default)]
    pub serial: String,
    /// What tells this very disk from any other: device names swap. For a
    /// disk without a serial number, when the host first saw it.
    #[serde(default)]
    pub id: String,
    /// The virtual machine it belongs to, where the host's libvirt says so.
    #[serde(default)]
    pub machine: String,
}

/// Something a disk holds: a file system, swap, or part of a group.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Volume {
    /// Its device, like `sda1`.
    pub device: String,
    /// The disk it is on, like `sda`; empty for a group's own device.
    pub disk: String,
    pub label: String,
    /// `ext4`, `swap`, `linux_raid_member`...
    pub kind: String,
    /// Whether it is a file system that can be mounted.
    pub mountable: bool,
    pub size: u64,
    pub mounts: Vec<String>,
    /// Bytes used, where the host mounts it under `/disks` too.
    pub used: Option<u64>,
    /// The system runs from it (or its disk): never changed.
    pub system: bool,
}

/// Disks that work as one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskGroup {
    pub name: String,
    /// `raid1`, `btrfs`...
    pub kind: String,
    pub devices: Vec<String>,
    /// How many of them are missing.
    pub missing: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskSheet {
    pub disks: Vec<HostDisk>,
    pub volumes: Vec<Volume>,
    pub groups: Vec<DiskGroup>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardKind {
    Cable,
    Wifi,
    Vpn,
    /// Made by containers or virtual machines.
    Containers,
    #[default]
    Other,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardState {
    Connected,
    Connecting,
    #[default]
    Off,
    Failed,
    /// NetworkManager leaves it alone.
    NotManaged,
}

/// One network card.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkCard {
    pub name: String,
    pub kind: CardKind,
    pub state: CardState,
    /// Megabits a second, 0 if not known.
    pub speed: u32,
    /// `192.0.2.20/24`, IPv4 first.
    pub addresses: Vec<String>,
    pub router: String,
    pub name_servers: Vec<String>,
    /// Whether its IPv4 address comes from the router; `None` if not known.
    pub automatic: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkSheet {
    pub cards: Vec<NetworkCard>,
    pub host_name: String,
    pub search_names: Vec<String>,
    /// Seconds left of a change on trial, if one is.
    pub trial: Option<u32>,
    /// Why the last change on trial didn't start, if it didn't.
    #[serde(default)]
    pub trial_failed: Option<String>,
    /// The firewall that is on (`firewalld`, `nftables`), if one is known.
    #[serde(default)]
    pub firewall: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PasswordState {
    #[default]
    Set,
    /// Has to be changed at the next sign-in.
    ChangeNext,
    /// None is needed.
    None,
}

/// One person's account.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    pub name: String,
    pub full_name: String,
    pub admin: bool,
    pub locked: bool,
    pub password: PasswordState,
    /// Seconds since 1970, 0 for never.
    pub last_sign_in: i64,
    /// Kept on this machine (not a directory's account).
    pub local: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountSheet {
    pub people: Vec<Person>,
}

/// A word or name from the host: no control characters, cut.
fn tidy(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME)
        .collect()
}

fn few(list: &[String]) -> Vec<String> {
    list.iter().take(MAX_FEW).map(|text| tidy(text)).collect()
}

/// Cut to fit one message, with nothing in it that isn't plain text. Used
/// on the host and again in Bottleship.
pub fn clean_disks(sheet: &DiskSheet) -> DiskSheet {
    DiskSheet {
        disks: sheet
            .disks
            .iter()
            .take(MAX_DISKS)
            .map(|disk| HostDisk {
                device: tidy(&disk.device),
                model: tidy(&disk.model),
                serial: tidy(&disk.serial),
                machine: tidy(&disk.machine),
                ..disk.clone()
            })
            .collect(),
        volumes: sheet
            .volumes
            .iter()
            .take(MAX_VOLUMES)
            .map(|volume| Volume {
                device: tidy(&volume.device),
                disk: tidy(&volume.disk),
                label: tidy(&volume.label),
                kind: tidy(&volume.kind),
                mounts: few(&volume.mounts),
                ..volume.clone()
            })
            .collect(),
        groups: sheet
            .groups
            .iter()
            .take(MAX_DISKS)
            .map(|group| DiskGroup {
                name: tidy(&group.name),
                kind: tidy(&group.kind),
                devices: group
                    .devices
                    .iter()
                    .take(MAX_DISKS)
                    .map(|device| tidy(device))
                    .collect(),
                missing: group.missing,
            })
            .collect(),
    }
}

pub fn clean_network(sheet: &NetworkSheet) -> NetworkSheet {
    NetworkSheet {
        cards: sheet
            .cards
            .iter()
            .take(MAX_CARDS)
            .map(|card| NetworkCard {
                name: tidy(&card.name),
                addresses: few(&card.addresses),
                router: tidy(&card.router),
                name_servers: few(&card.name_servers),
                ..card.clone()
            })
            .collect(),
        host_name: tidy(&sheet.host_name),
        search_names: few(&sheet.search_names),
        trial: sheet.trial,
        trial_failed: sheet.trial_failed.as_deref().map(tidy),
        firewall: tidy(&sheet.firewall),
    }
}

pub fn clean_accounts(sheet: &AccountSheet) -> AccountSheet {
    AccountSheet {
        people: sheet
            .people
            .iter()
            .take(MAX_PEOPLE)
            .map(|person| Person {
                name: tidy(&person.name),
                full_name: tidy(&person.full_name),
                last_sign_in: crate::system::sane_time(person.last_sign_in),
                ..person.clone()
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_hosts_code_or_file_gives_the_words() {
        for word in [WORD_DISKS, WORD_NETWORK, WORD_ACCOUNTS] {
            assert!(crate::ALLOW_WORDS.contains(&word));
            assert!(crate::CODE_ONLY_WORDS.contains(&word));
        }
    }

    #[test]
    fn a_full_sheet_fits_one_message() {
        let long = "x".repeat(300);
        let cards = NetworkSheet {
            cards: vec![
                NetworkCard {
                    name: long.clone(),
                    addresses: vec!["2001:db8:1234:5678:9abc:def0:1234:5678/64".into(); 20],
                    ..NetworkCard::default()
                };
                500
            ],
            ..NetworkSheet::default()
        };
        let sent = serde_json::to_vec(&clean_network(&cards)).unwrap_or_default();
        assert!(sent.len() < crate::MAX_MESSAGE, "{}", sent.len());
        let volumes = DiskSheet {
            volumes: vec![
                Volume {
                    device: "nvme0n1p1".into(),
                    label: long,
                    mounts: vec!["/srv/a folder".into(); 3],
                    ..Volume::default()
                };
                500
            ],
            ..DiskSheet::default()
        };
        let sent = serde_json::to_vec(&clean_disks(&volumes)).unwrap_or_default();
        assert!(sent.len() < crate::MAX_MESSAGE, "{}", sent.len());
    }
}

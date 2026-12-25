//! Changes to the host itself from its System tab (0.0.6): mounting and
//! formatting disks, network settings, accounts.
//!
//! Each kind has its own word, set on the host only. Every change carries a
//! code from the host's authenticator, which Ghostship checks for that one
//! change. The rules here are used twice: by Bottleship to show or leave
//! out a button, and by Ghostship, on what the host says at that moment,
//! before anything is done.

use std::net::Ipv4Addr;

use serde::{Deserialize, Serialize};

use crate::host_sheets::{self, AccountSheet, CardKind, CardState, DiskSheet, NetworkCard, Volume};

pub const FEATURE_CHANGES: &str = "system_changes";
pub const WORD_DISKS: &str = "disks_change";
pub const WORD_NETWORK: &str = "network_change";
pub const WORD_ACCOUNTS: &str = "accounts_change";
pub const WORDS: [&str; 3] = [WORD_DISKS, WORD_NETWORK, WORD_ACCOUNTS];

/// How long new network settings are tried.
pub const TRIAL_SECONDS: u32 = 60;
/// How long the host may take over a change.
pub const CHANGE_SECONDS: u64 = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FormatKind {
    Ext4,
    Xfs,
    Btrfs,
    Exfat,
    Vfat,
}

impl FormatKind {
    pub const ALL: [Self; 5] = [Self::Ext4, Self::Xfs, Self::Btrfs, Self::Exfat, Self::Vfat];

    pub fn word(self) -> &'static str {
        match self {
            Self::Ext4 => "ext4",
            Self::Xfs => "xfs",
            Self::Btrfs => "btrfs",
            Self::Exfat => "exfat",
            Self::Vfat => "vfat",
        }
    }

    pub fn from_word(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.word() == word)
    }

    /// The longest name such a file system can have.
    pub fn longest_name(self) -> usize {
        match self {
            Self::Ext4 => 16,
            Self::Xfs => 12,
            Self::Btrfs => 64,
            Self::Exfat => 15,
            Self::Vfat => 11,
        }
    }
}

/// Erase a whole disk and make one file system on it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormatAsk {
    /// Its device, like `sdd`.
    pub device: String,
    /// Its size and model as the page showed them: a disk that was plugged
    /// in since under the same device name is another disk.
    pub size: u64,
    pub model: String,
    /// [`HostDisk::id`] as the page had it: twins have the same size and
    /// model, and a restart can swap their device names.
    pub id: String,
    pub kind: FormatKind,
    pub label: String,
    /// The device's name, typed by the admin.
    pub typed: String,
}

/// New IPv4 settings for one network card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardAsk {
    pub card: String,
    /// From the router; the address, prefix and router below aren't used.
    pub automatic: bool,
    pub address: String,
    pub prefix: u8,
    /// Empty for none.
    pub router: String,
    /// Empty: the router's (automatic only).
    pub name_servers: Vec<String>,
}

/// An account as it should be.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountAsk {
    pub name: String,
    pub full_name: String,
    pub admin: bool,
    /// The new password as a `$6$` hash, or `None` to leave it. The
    /// password itself never leaves Bottleship.
    pub password_hash: Option<String>,
}

impl std::fmt::Debug for AccountAsk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AccountAsk")
            .field("name", &self.name)
            .field("admin", &self.admin)
            .field(
                "password_hash",
                &self.password_hash.as_ref().map(|_| "hidden"),
            )
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SystemChange {
    Mount {
        device: String,
    },
    Unmount {
        device: String,
    },
    Format(FormatAsk),
    /// Tries new settings for [`TRIAL_SECONDS`].
    Card(CardAsk),
    /// Keeps the settings on trial.
    KeepCard,
    /// Goes back to the old ones now.
    UndoCard,
    AddAccount(AccountAsk),
    SaveAccount(AccountAsk),
    LockAccount {
        name: String,
    },
    UnlockAccount {
        name: String,
    },
    /// Its files stay.
    RemoveAccount {
        name: String,
    },
}

impl SystemChange {
    /// The words the host must have for it: seeing, and changing.
    pub fn words(&self) -> [&'static str; 2] {
        match self {
            Self::Mount { .. } | Self::Unmount { .. } | Self::Format(_) => {
                [host_sheets::WORD_DISKS, WORD_DISKS]
            }
            Self::Card(_) | Self::KeepCard | Self::UndoCard => {
                [host_sheets::WORD_NETWORK, WORD_NETWORK]
            }
            Self::AddAccount(_)
            | Self::SaveAccount(_)
            | Self::LockAccount { .. }
            | Self::UnlockAccount { .. }
            | Self::RemoveAccount { .. } => [host_sheets::WORD_ACCOUNTS, WORD_ACCOUNTS],
        }
    }

    /// Keeping or ending a trial needs no code: starting it did, and there
    /// is only a minute.
    pub fn needs_code(&self) -> bool {
        !matches!(self, Self::KeepCard | Self::UndoCard)
    }

    /// What it does, for the host's log and Bottleship's: never a password.
    pub fn log(&self) -> String {
        match self {
            Self::Mount { device } => format!("mount {device}"),
            Self::Unmount { device } => format!("unmount {device}"),
            Self::Format(ask) => format!("erase and format {} as {}", ask.device, ask.kind.word()),
            Self::Card(ask) if ask.automatic => {
                format!("try {} with its address from the router", ask.card)
            }
            Self::Card(ask) => {
                format!(
                    "try {} with the address {}/{}",
                    ask.card, ask.address, ask.prefix
                )
            }
            Self::KeepCard => "keep the new network settings".to_string(),
            Self::UndoCard => "go back to the old network settings".to_string(),
            Self::AddAccount(ask) => {
                let kind = if ask.admin {
                    "administrator"
                } else {
                    "account"
                };
                format!("add the {kind} {}", ask.name)
            }
            Self::SaveAccount(ask) => {
                let password = if ask.password_hash.is_some() {
                    ", with a new password"
                } else {
                    ""
                };
                let kind = if ask.admin { "administrator" } else { "normal" };
                format!("change the account {} ({kind}{password})", ask.name)
            }
            Self::LockAccount { name } => format!("lock the account {name}"),
            Self::UnlockAccount { name } => format!("unlock the account {name}"),
            Self::RemoveAccount { name } => format!("remove the account {name}"),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemChangeRequest {
    pub id: u64,
    pub at: i64,
    /// Six digits from the host's authenticator.
    pub code: String,
    pub change: SystemChange,
}

impl std::fmt::Debug for SystemChangeRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SystemChangeRequest")
            .field("id", &self.id)
            .field("change", &self.change)
            .finish_non_exhaustive()
    }
}

type Check = Result<(), &'static str>;

/// Whether a whole disk may be erased: nothing the system uses, nothing
/// mounted, and nothing on it that isn't an ordinary file system.
pub fn may_format(sheet: &DiskSheet, device: &str) -> Check {
    let Some(disk) = sheet.disks.iter().find(|disk| disk.device == device) else {
        return Err("this host has no such disk");
    };
    if disk.read_only {
        return Err("nothing can be written to this disk");
    }
    if !disk.machine.is_empty() {
        return Err("a virtual machine uses this disk");
    }
    let twin = sheet.disks.iter().any(|other| {
        other.device != disk.device
            && other.size == disk.size
            && other.model == disk.model
            && other.serial == disk.serial
    });
    if twin {
        return Err("another disk looks just the same, serial number too: format it on the host");
    }
    let on_it: Vec<&Volume> = sheet
        .volumes
        .iter()
        .filter(|volume| volume.disk == device)
        .collect();
    if on_it.iter().any(|volume| volume.system) {
        return Err("the system runs from this disk");
    }
    if on_it.iter().any(|volume| !volume.mounts.is_empty()) {
        return Err("it is in use: unmount what is on it first");
    }
    let grouped = |name: &str| {
        sheet
            .groups
            .iter()
            .any(|group| group.devices.iter().any(|member| member == name))
    };
    if grouped(device) || on_it.iter().any(|volume| grouped(&volume.device)) {
        return Err("it is part of a disk group");
    }
    if on_it.iter().any(|volume| !volume.mountable) {
        return Err("it holds something other than files (encryption, swap or part of a group)");
    }
    let parts = on_it
        .iter()
        .filter(|volume| volume.device != device)
        .count();
    if usize::try_from(disk.parts).unwrap_or(usize::MAX) > parts {
        return Err("it has a part Bottleship can't recognise: format it on the host");
    }
    Ok(())
}

pub fn format_ok(sheet: &DiskSheet, ask: &FormatAsk) -> Check {
    may_format(sheet, &ask.device)?;
    let same = sheet.disks.iter().any(|disk| {
        disk.device == ask.device
            && disk.size == ask.size
            && disk.model == ask.model
            && !disk.id.is_empty()
            && disk.id == ask.id
    });
    if !same {
        return Err("this isn't the disk the page showed any more: look again");
    }
    if ask.typed.trim() != ask.device {
        return Err("the disk's name wasn't typed as shown");
    }
    label_ok(ask.kind, &ask.label)
}

/// A name for a new file system: plain letters, so every kind takes it.
pub fn label_ok(kind: FormatKind, label: &str) -> Check {
    if label.len() > kind.longest_name() {
        return Err("that name is too long for this kind of disk");
    }
    if !label
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ' '))
        || label.trim() != label
    {
        return Err("a disk's name can have letters, digits, spaces, - and _");
    }
    Ok(())
}

/// Mounting what a virtual machine also writes to would ruin it.
fn of_a_machine(sheet: &DiskSheet, volume: &Volume) -> bool {
    sheet
        .disks
        .iter()
        .any(|disk| disk.device == volume.disk && !disk.machine.is_empty())
}

pub fn may_mount(sheet: &DiskSheet, device: &str) -> Check {
    match sheet.volumes.iter().find(|volume| volume.device == device) {
        None => Err("this host has no such place"),
        Some(volume) if volume.system => Err("the system uses this disk"),
        Some(volume) if !volume.mounts.is_empty() => Err("it is mounted already"),
        Some(volume) if !volume.mountable => Err("this can't be mounted"),
        Some(volume) if of_a_machine(sheet, volume) => Err("a virtual machine uses this disk"),
        Some(_) => Ok(()),
    }
}

pub fn may_unmount(sheet: &DiskSheet, device: &str) -> Check {
    match sheet.volumes.iter().find(|volume| volume.device == device) {
        None => Err("this host has no such place"),
        Some(volume) if volume.system => Err("the system uses this disk"),
        Some(volume) if volume.mounts.is_empty() => Err("it isn't mounted"),
        Some(_) => Ok(()),
    }
}

/// Whether a card's settings can be changed: a cable or Wi-Fi that is
/// connected and that NetworkManager looks after.
pub fn may_change_card(card: &NetworkCard) -> bool {
    matches!(card.kind, CardKind::Cable | CardKind::Wifi)
        && card.state == CardState::Connected
        && card.automatic.is_some()
}

/// An address a host can have.
fn host_address(text: &str) -> Option<Ipv4Addr> {
    text.parse::<Ipv4Addr>().ok().filter(|address| {
        !address.is_unspecified()
            && !address.is_loopback()
            && !address.is_multicast()
            && !address.is_broadcast()
    })
}

pub fn card_ok(ask: &CardAsk) -> Check {
    if ask.name_servers.len() > 4
        || !ask.name_servers.iter().all(|server| {
            server
                .parse::<Ipv4Addr>()
                .is_ok_and(|a| !a.is_unspecified())
        })
    {
        return Err("name servers are up to four IPv4 addresses, like 192.0.2.1");
    }
    if ask.automatic {
        return Ok(());
    }
    let Some(address) = host_address(&ask.address) else {
        return Err("the address should be an IPv4 address, like 192.0.2.20");
    };
    if !(1..=30).contains(&ask.prefix) {
        return Err("the size of the network should be 1 to 30, like 24");
    }
    let mask = u32::MAX << (32 - u32::from(ask.prefix));
    let (own, net) = (u32::from(address), u32::from(address) & mask);
    if own == net || own == net | !mask {
        return Err("that address stands for the whole network: choose another");
    }
    if !ask.router.is_empty() {
        let Some(router) = host_address(&ask.router) else {
            return Err("the router should be an IPv4 address, like 192.0.2.1");
        };
        if u32::from(router) & mask != net || router == address {
            return Err("the router should be another address in the same network");
        }
    }
    // A card without a router leads to its own network only: no names there.
    if !ask.router.is_empty() && ask.name_servers.is_empty() {
        return Err("a fixed address with a router needs at least one name server");
    }
    Ok(())
}

/// Names that are never touched, whatever the host says they are.
const NEVER: [&str; 3] = ["root", "ghostship", "bottleship"];

/// A name for an account, as Linux takes it everywhere.
pub fn account_name_ok(name: &str) -> bool {
    name.len() <= 32
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_'))
        && !NEVER.contains(&name)
}

fn full_name_ok(name: &str) -> bool {
    name.chars().count() <= 64
        && !name
            .chars()
            .any(|c| c.is_control() || matches!(c, ':' | ',' | '='))
}

/// `$6$rounds=…$salt$hash`, and nothing else.
pub fn hash_ok(hash: &str) -> bool {
    hash.len() <= 160
        && hash.starts_with("$6$")
        && hash.split('$').count() >= 4
        && hash
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '$' | '.' | '/' | '='))
}

/// Whether someone else could still administer the host.
fn another_admin(sheet: &AccountSheet, name: &str) -> bool {
    sheet
        .people
        .iter()
        .any(|person| person.admin && !person.locked && person.name != name)
}

const LAST: &str = "this is the last administrator who can sign in: make another one first";

/// Whether an account may be changed so, on these accounts.
pub fn account_ok(sheet: &AccountSheet, change: &SystemChange) -> Check {
    let known = |name: &str| {
        if !account_name_ok(name) {
            return Err("this account isn't changed from Bottleship");
        }
        sheet
            .people
            .iter()
            .find(|person| person.name == name)
            .filter(|person| person.local)
            .ok_or("this host has no such person's account")
    };
    let fields = |ask: &AccountAsk| {
        if !full_name_ok(&ask.full_name) {
            return Err("a full name is up to 64 letters, without : , or =");
        }
        if ask
            .password_hash
            .as_deref()
            .is_some_and(|hash| !hash_ok(hash))
        {
            return Err("the password didn't arrive whole");
        }
        Ok(())
    };
    match change {
        SystemChange::AddAccount(ask) => {
            if NEVER.contains(&ask.name.as_str()) {
                return Err("that name belongs to the system, not to a person");
            }
            if !account_name_ok(&ask.name) {
                return Err(
                    "an account's name has small letters, digits, - and _, and starts with a letter",
                );
            }
            if sheet.people.iter().any(|person| person.name == ask.name) {
                return Err("there is an account with that name");
            }
            if ask.password_hash.is_none() {
                return Err("a new account needs a password");
            }
            fields(ask)
        }
        SystemChange::SaveAccount(ask) => {
            let person = known(&ask.name)?;
            if person.admin && !ask.admin && !another_admin(sheet, &ask.name) {
                return Err(LAST);
            }
            fields(ask)
        }
        SystemChange::LockAccount { name } | SystemChange::RemoveAccount { name } => {
            let person = known(name)?;
            if person.admin && !another_admin(sheet, name) {
                return Err(LAST);
            }
            Ok(())
        }
        SystemChange::UnlockAccount { name } => known(name).map(|_| ()),
        _ => Err("this isn't about an account"),
    }
}

#[cfg(test)]
#[path = "host_changes_tests.rs"]
mod tests;

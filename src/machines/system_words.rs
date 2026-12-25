//! The words of a host's System tab (0.0.6).

pub const TAB: &str = "System";
pub const PARTS: &str = "Parts of System";
pub const LOGS: &str = "System logs";
pub const NEEDS_TWO_STEP: &str = "This part needs two-factor sign-in, because it can show private things. Set it up on your account page.";
pub const OWNER_ONLY: &str = "Only the Admin can open this part of a host the Admin added.";
/// What a host that allows the word but isn't set up shows is Ghostship's
/// own sentence; this one is for the host's own setting.
pub fn how_to_allow(word: &str) -> String {
    if ghostship_proto::CODE_ONLY_WORDS.contains(&word) {
        return format!(
            "This host doesn't allow it yet. Tick \"{}\" under What this host allows on its page in Host settings, with the host's own code. If it isn't there to tick, that page also has the file the host needs first.",
            super::words::allow_short(word)
        );
    }
    format!(
        "This host doesn't allow it yet. It can only be turned on there: add \"{word}\" to GHOSTSHIP_ALLOW and restart Ghostship. The guide lists what else each part needs."
    )
}

pub const SEARCH: &str = "Search the messages";
pub const SEARCH_EXAMPLE: &str = "for example: refused";
pub const LEAST: &str = "Show";
pub const LEAST_ALL: &str = "Everything";
pub const LEAST_WARNINGS: &str = "Warnings and errors";
pub const LEAST_ERRORS: &str = "Errors only";
pub const SERVICE: &str = "Service";
pub const SERVICE_ALL: &str = "All services";
pub const TIME: &str = "Time";
pub const APPLY: &str = "Search";
pub const FOLLOW: &str = "Follow live";
pub const FOLLOWING: &str = "Stop following";
pub const DOWNLOAD: &str = "Download";
pub const OLDER: &str = "Show older";
pub const NEWEST: &str = "Back to the newest";
pub const NONE: &str = "No messages match in this time.";
pub const FOLLOW_STOPPED: &str = "Following stopped: the host didn't answer.";
pub const BAD_SERVICE: &str = "That isn't the name of a service. Nothing was asked.";
pub const PRIVATE: &str = "Read from the host each time and not kept in Bottleship. Passwords and keys it recognises are hidden, but not every secret can be.";
pub const CHART_WAIT: &str = "Counting the messages…";
pub const CHART_FAILED: &str = "The messages couldn't be counted.";
pub const TITLE: &str = "System";

/// The times offered: the word in the address, the seconds, the label.
pub const RANGES: [(&str, i64, &str); 4] = [
    ("1h", 3600, "Last hour"),
    ("24h", 24 * 3600, "Last 24 hours"),
    ("7d", 7 * 24 * 3600, "Last 7 days"),
    ("30d", 30 * 24 * 3600, "Last 30 days"),
];

/// A message's level as a word.
pub fn level(level: u8) -> &'static str {
    match level {
        0..=3 => "Error",
        4 => "Warning",
        7 => "Debug",
        _ => "Info",
    }
}

fn counted(count: u64, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// "Last 24 hours: 5 errors, 3 warnings".
pub fn chart_title(range: &str, errors: u64, warnings: u64) -> String {
    format!(
        "{range}: {}, {}",
        counted(errors, "error", "errors"),
        counted(warnings, "warning", "warnings")
    )
}

pub const CHART_PROBLEMS_ONLY: &str =
    "This host has too many messages to count them all, so the bars show warnings and errors only.";
pub const CHART_CUT: &str =
    "Counting took too long, so these numbers are too low. Choose a shorter time.";

/// One bar's words: "21:00: 40 messages, 2 errors, 1 warning".
pub fn bar(from: &str, all: u32, warnings: u32, errors: u32) -> String {
    format!(
        "{from}: {}, {}, {}",
        counted(all.into(), "message", "messages"),
        counted(errors.into(), "error", "errors"),
        counted(warnings.into(), "warning", "warnings")
    )
}

/// The first line of a downloaded file.
pub fn file_head(host: &str, range: &str, lines: usize, more: bool) -> String {
    let rest = if more {
        " There are older ones that aren't in this file."
    } else {
        ""
    };
    format!(
        "# System logs of {host}, {}, newest first, {}.{rest} Secrets that were recognised are hidden.",
        range.to_lowercase(),
        counted(lines as u64, "message", "messages")
    )
}

// Disks.
pub const DISKS: &str = "Disks";
pub const PLACES: &str = "Where the space is";
pub const GROUPS: &str = "Disk groups";
pub const COL_DISK: &str = "Disk";
pub const COL_SIZE: &str = "Size";
pub const COL_KIND: &str = "Kind";
pub const COL_HEALTH: &str = "Health";
pub const COL_PARTS: &str = "Parts";
pub const COL_PLACE: &str = "Place";
pub const COL_ON: &str = "On";
pub const COL_USED: &str = "Used";
pub const COL_FREE: &str = "Free";
pub const COL_GROUP: &str = "Group";
pub const COL_DISKS: &str = "Disks";
pub const COL_STATE: &str = "State";
pub const COL_ACTIONS: &str = "Actions";
pub const OPEN_DRIVE: &str = "Open drive";
pub const NOT_READ: &str = "Not read";
pub const NOT_MOUNTED: &str = "Not mounted";
pub const SYSTEMS: &str = "In use by the system";
pub const NO_DISKS: &str = "This host lists no disks.";
pub const USED_HOW: &str = "How full a place is shows for the disks Ghostship can see: the system disk, and each other disk that has its own line in Ghostship's file or command.";
pub const ALL_WORKING: &str = "All working";

pub fn disk_kind(kind: ghostship_proto::host_sheets::DiskKind) -> &'static str {
    use ghostship_proto::host_sheets::DiskKind;
    match kind {
        DiskKind::Nvme => "NVMe",
        DiskKind::Ssd => "SSD",
        DiskKind::HardDrive => "Hard drive",
        DiskKind::Usb => "USB",
        DiskKind::Virtual => "Virtual disk",
        DiskKind::Other => "Disk",
    }
}

/// What a disk holds, in words where the technical name says little.
pub fn holds(kind: &str) -> &str {
    match kind {
        "linux_raid_member" => "Part of a group",
        "LVM2_member" => "Part of a volume group",
        "zfs_member" => "Part of a ZFS pool",
        "crypto_LUKS" => "Encrypted",
        "swap" => "Swap",
        other => other,
    }
}

pub fn missing_disks(count: u32) -> String {
    match count {
        1 => "1 disk missing".to_string(),
        count => format!("{count} disks missing"),
    }
}

// Network settings.
pub const NETWORK: &str = "Network settings";
pub const CARDS: &str = "Network cards";
pub const MADE_BY_CONTAINERS: &str = "Made by containers and virtual machines";
pub const COL_CARD: &str = "Card";
pub const COL_ADDRESS: &str = "Address";
pub const COL_ROUTER: &str = "Router";
pub const COL_SERVERS: &str = "Name servers";
pub const AUTOMATIC: &str = "from the router";
pub const FIXED: &str = "fixed";
pub const HOST_ITSELF: &str = "The host itself";
pub const HOST_NAME: &str = "Host name";
pub const SEARCH_NAMES: &str = "Search names";
pub const NO_CARDS: &str = "This host lists no network cards.";

pub fn card_kind(kind: ghostship_proto::host_sheets::CardKind) -> &'static str {
    use ghostship_proto::host_sheets::CardKind;
    match kind {
        CardKind::Cable => "Cable",
        CardKind::Wifi => "Wi-Fi",
        CardKind::Vpn => "VPN",
        CardKind::Containers => "Containers",
        CardKind::Other => "Other",
    }
}

pub fn card_state(state: ghostship_proto::host_sheets::CardState) -> &'static str {
    use ghostship_proto::host_sheets::CardState;
    match state {
        CardState::Connected => "Connected",
        CardState::Connecting => "Connecting",
        CardState::Off => "Off",
        CardState::Failed => "Failed",
        CardState::NotManaged => "Left alone by NetworkManager",
    }
}

/// "Cable, 1 Gbit/s".
pub fn card_about(kind: ghostship_proto::host_sheets::CardKind, speed: u32) -> String {
    let kind = card_kind(kind);
    match speed {
        0 => kind.to_string(),
        speed if speed >= 1000 && speed % 1000 == 0 => format!("{kind}, {} Gbit/s", speed / 1000),
        speed if speed >= 1000 => format!("{kind}, {:.1} Gbit/s", f64::from(speed) / 1000.0),
        speed => format!("{kind}, {speed} Mbit/s"),
    }
}

// Accounts.
pub const ACCOUNTS: &str = "Accounts";
pub const PEOPLE: &str = "People";
pub const COL_ACCOUNT: &str = "Account";
pub const COL_CAN: &str = "Can do";
pub const COL_LAST: &str = "Last sign-in";
pub const COL_PASSWORD: &str = "Password";
pub const ADMINISTRATOR: &str = "Administrator";
pub const NORMAL: &str = "Normal";
pub const NEVER: &str = "Never";
pub const LOCKED: &str = "Locked";
pub const NO_PEOPLE: &str = "This host lists no people, only accounts for services.";
pub const PEOPLE_NOTE: &str = "Accounts made for services aren't listed.";

pub fn password(state: ghostship_proto::host_sheets::PasswordState) -> &'static str {
    use ghostship_proto::host_sheets::PasswordState;
    match state {
        PasswordState::Set => "Set",
        PasswordState::ChangeNext => "To be changed at the next sign-in",
        PasswordState::None => "None needed",
    }
}

/// "a, b, c".
pub fn together(list: &[String]) -> String {
    list.join(", ")
}

// Changes.
pub const CHANGE: &str = "Change";
pub const CANCEL: &str = "Cancel";
pub const CODE: &str = "This host's Ghostship code";
pub const CODE_HOW: &str = "Six digits from this host's own entry in your authenticator app, not your Bottleship code. Each change needs a new one.";
pub const SHOWN_ONLY: &str = "Shown only";
pub const MOUNT: &str = "Mount";
pub const UNMOUNT: &str = "Unmount";
pub const MOUNT_HOW: &str =
    "The host chooses the place, or uses the one its own list (fstab) names.";
pub const UNMOUNT_HOW: &str = "The host refuses while something still uses it.";
pub const FORMAT: &str = "Format…";
pub const FORMAT_NOW: &str = "Erase and format";
pub const FORMAT_GONE: &str = "Everything on it is gone for good.";
pub const FORMAT_WHO: &str = "Disks the system runs from, or that have something mounted, never have this button. Bottleship can't always see that a virtual machine uses a disk: check that first.";
pub const FIELD_KIND: &str = "Kind";
pub const FIELD_LABEL: &str = "Name";
pub const TRY: &str = "Try for one minute";
pub const TRY_HOW: &str =
    "The host goes back to the old settings by itself after a minute, unless you press Keep.";
pub const FIELD_ADDRESS_FROM: &str = "Address";
pub const FROM_FIXED: &str = "Fixed";
pub const FROM_ROUTER: &str = "From the router (automatic)";
pub const FIELD_IP: &str = "IP address";
pub const FIELD_PREFIX: &str = "Size of the network";
pub const FIELD_ROUTER: &str = "Router";
pub const FIELD_SERVERS: &str = "Name servers";
pub const SERVERS_HOW: &str =
    "Separate them with commas. With an automatic address, leave it empty to use the router's.";
pub const KEEP: &str = "Keep them";
pub const UNDO: &str = "Go back now";
pub const TRIAL: &str = "New network settings are on trial";
pub const TRIAL_HOW: &str = "If you can still read this, press Keep. If nobody does, the host goes back to the old settings by itself.";
pub const TRIAL_WAITING: &str = "Waiting for the host to answer with its new settings";
pub const TRIAL_WAITING_HOW: &str = "This page looks again every few seconds. If the host can't be reached, it goes back to the old settings by itself after a minute.";
pub const TRIAL_FAILED: &str = "The new settings didn't start, so the host is on the old ones:";
pub const MANAGED_BY: &str = "Managed by";
pub const NETWORK_MANAGER: &str = "NetworkManager";
pub const FIREWALL: &str = "Firewall";
pub const ADD_ACCOUNT: &str = "Add an account";
pub const FIELD_ACCOUNT: &str = "Account name";
pub const FIELD_FULL_NAME: &str = "Full name";
pub const FIELD_PASSWORD: &str = "New password";
pub const FIELD_AGAIN: &str = "Again";
pub const FIELD_ADMIN: &str = "Administrator (may use sudo)";
pub const PASSWORD_LEAVE: &str = "At least 8 characters. Leave both empty to keep the password.";
pub const PASSWORD_NEW: &str = "At least 8 characters.";
pub const SAVE: &str = "Save";
pub const LOCK: &str = "Lock";
pub const UNLOCK: &str = "Unlock";
pub const REMOVE: &str = "Remove…";
pub const REMOVE_NOW: &str = "Remove the account";
pub const REMOVE_HOW: &str =
    "Its files stay on the host. The host refuses while the person is signed in.";
pub const LOCK_HOW: &str =
    "The password stops working. SSH keys the person has on the host still work.";
pub const UNLOCK_HOW: &str = "The old password works again.";
pub const NEVER_DOES: &str = "What it never does";
pub const NEVER_LIST: [&str; 4] = [
    "Lock, remove or demote the last administrator.",
    "Touch root, ghostship or accounts made for services.",
    "Delete a home folder. Removing an account leaves its files.",
    "Keep or log a password.",
];
pub const PASSWORDS_DIFFER: &str = "The two passwords aren't the same. Nothing was sent.";
pub const PASSWORD_BAD: &str =
    "A password needs at least 8 characters, all on one line. Nothing was sent.";
pub const PASSWORD_AGAIN: &str =
    "Type the new password once more: it isn't kept while you confirm it's you. Nothing was sent.";
pub const BAD_FORM: &str = "Something was missing from the form. Nothing was sent.";

pub fn how_to_change(word: &str) -> String {
    format!(
        "To change these from here, the host's own GHOSTSHIP_ALLOW also needs \"{word}\". The guide says what else."
    )
}

pub fn format_what(model: &str, size: &str, device: &str, serial: &str) -> String {
    let model = if model.is_empty() { "this disk" } else { model };
    if serial.is_empty() {
        format!("This erases {model} ({size}, {device}, no serial number).")
    } else {
        format!("This erases {model} ({size}, {device}, serial number {serial}).")
    }
}

/// Under a disk's name: "sdd, serial number S3Z1".
pub fn disk_names(device: &str, serial: &str) -> String {
    if serial.is_empty() {
        device.to_string()
    } else {
        format!("{device}, serial number {serial}")
    }
}

pub fn used_by_machine(name: &str) -> String {
    format!("Used by the virtual machine {name}")
}

pub fn type_to_confirm(device: &str) -> String {
    format!("Type {device} to confirm")
}

/// "Change enp3s0".
pub fn titled(what: &str, name: &str) -> String {
    format!("{} {name}", what.trim_end_matches('…'))
}

/// Why a part couldn't be read just now.
pub fn not_read(answer: &super::Answer) -> String {
    match answer {
        super::Answer::NotConnected => {
            "The host isn't connected right now. Look again in a moment.".to_string()
        }
        super::Answer::NoAnswer => {
            "The host didn't answer just now. Look again in a moment.".to_string()
        }
        other => super::words::answer(other).1,
    }
}

/// The answer never came: a network change can cut it off.
pub const NO_ANSWER: &str = "The connection to the host broke off before it answered. It may or may not have happened: this page shows what the host says now.";

/// A firewall that is on.
pub fn firewall(name: &str) -> String {
    format!("On ({name})")
}

/// Ghostship's reasons start small, to follow its own words.
pub fn refused(why: &str) -> String {
    let mut letters = why.chars();
    let first = letters.next().map(|c| c.to_uppercase().to_string());
    format!("{}{}.", first.unwrap_or_default(), letters.as_str())
}

/// Told to the Admin when a Co-Admin did it.
pub fn co_admin_did(co_admin: &str, machine: &str, what: &str) -> String {
    format!("{co_admin} changed {machine}: {what}")
}

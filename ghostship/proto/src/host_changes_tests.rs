#![allow(clippy::unwrap_used)]
use super::*;
use crate::host_sheets::{DiskGroup, HostDisk, Person};

fn disk(device: &str, parts: u32) -> HostDisk {
    HostDisk {
        device: device.into(),
        model: "Ultra".into(),
        size: 64,
        parts,
        serial: format!("serial-{device}"),
        id: format!("id-{device}"),
        ..HostDisk::default()
    }
}

fn volume(device: &str, disk: &str, mounts: &[&str]) -> Volume {
    Volume {
        device: device.into(),
        disk: disk.into(),
        kind: "ext4".into(),
        mountable: true,
        mounts: mounts.iter().map(ToString::to_string).collect(),
        ..Volume::default()
    }
}

fn sheet(volumes: Vec<Volume>, parts: u32) -> DiskSheet {
    DiskSheet {
        disks: vec![disk("sdd", parts)],
        volumes,
        groups: Vec::new(),
    }
}

#[test]
fn only_an_idle_disk_with_plain_files_can_be_erased() {
    assert!(may_format(&sheet(vec![], 0), "sdd").is_ok());
    assert!(may_format(&sheet(vec![volume("sdd1", "sdd", &[])], 1), "sdd").is_ok());
    assert!(may_format(&sheet(vec![], 0), "sde").is_err());
    // A part nobody recognises.
    assert!(may_format(&sheet(vec![volume("sdd1", "sdd", &[])], 2), "sdd").is_err());
    assert!(may_format(&sheet(vec![volume("sdd1", "sdd", &["/srv"])], 1), "sdd").is_err());
    let mut system = volume("sdd1", "sdd", &[]);
    system.system = true;
    assert!(may_format(&sheet(vec![system], 1), "sdd").is_err());
    let mut swap = volume("sdd1", "sdd", &[]);
    swap.mountable = false;
    assert!(may_format(&sheet(vec![swap], 1), "sdd").is_err());
    let mut grouped = sheet(vec![volume("sdd1", "sdd", &[])], 1);
    grouped.groups.push(DiskGroup {
        devices: vec!["sdd1".into(), "sde1".into()],
        ..DiskGroup::default()
    });
    assert!(may_format(&grouped, "sdd").is_err());
}

#[test]
fn another_disk_under_the_same_name_is_refused() {
    let ask = FormatAsk {
        device: "sdd".into(),
        size: 64,
        model: "Ultra".into(),
        id: "id-sdd".into(),
        kind: FormatKind::Ext4,
        label: "usb".into(),
        typed: "sdd".into(),
    };
    let here = sheet(vec![], 0);
    assert!(format_ok(&here, &ask).is_ok());
    let with = |change: fn(&mut FormatAsk)| {
        let mut ask = ask.clone();
        change(&mut ask);
        format_ok(&here, &ask)
    };
    assert!(with(|a| a.size = 65).is_err());
    assert!(with(|a| a.model = "Other".into()).is_err());
    assert!(with(|a| a.typed = "sda".into()).is_err());
    assert!(with(|a| a.label = "a;b".into()).is_err());
    assert!(with(|a| a.label = "x".repeat(17)).is_err());
}

#[test]
fn a_fixed_address_has_to_make_sense() {
    let ask = CardAsk {
        card: "enp3s0".into(),
        automatic: false,
        address: "192.0.2.20".into(),
        prefix: 24,
        router: "192.0.2.1".into(),
        name_servers: vec!["192.0.2.1".into()],
    };
    assert!(card_ok(&ask).is_ok());
    let with = |change: fn(&mut CardAsk)| {
        let mut ask = ask.clone();
        change(&mut ask);
        card_ok(&ask)
    };
    assert!(with(|a| a.router.clear()).is_ok());
    assert!(with(|a| a.address = "192.0.2.255".into()).is_err());
    assert!(with(|a| a.address = "192.0.2.0".into()).is_err());
    assert!(with(|a| a.address = "127.0.0.1".into()).is_err());
    assert!(with(|a| a.router = "198.51.100.1".into()).is_err());
    assert!(with(|a| a.router = "192.0.2.20".into()).is_err());
    assert!(with(|a| a.prefix = 0).is_err());
    assert!(with(|a| a.prefix = 33).is_err());
    assert!(with(|a| a.name_servers = vec!["dns".into()]).is_err());
    assert!(with(|a| a.name_servers.clear()).is_err());
    assert!(
        with(|a| {
            a.router.clear();
            a.name_servers.clear();
        })
        .is_ok()
    );
    assert!(
        with(|a| {
            a.automatic = true;
            a.address.clear();
            a.name_servers.clear();
        })
        .is_ok()
    );
}

fn people() -> AccountSheet {
    let person = |name: &str, admin, locked| Person {
        name: name.into(),
        admin,
        locked,
        local: true,
        ..Person::default()
    };
    AccountSheet {
        people: vec![
            person("sam", true, false),
            person("old", true, true),
            person("robin", false, false),
        ],
    }
}

fn save(name: &str, admin: bool) -> SystemChange {
    SystemChange::SaveAccount(AccountAsk {
        name: name.into(),
        full_name: String::new(),
        admin,
        password_hash: None,
    })
}

#[test]
fn the_last_administrator_stays() {
    let mut sheet = people();
    let lock = |name: &str| SystemChange::LockAccount { name: name.into() };
    let remove = |name: &str| SystemChange::RemoveAccount { name: name.into() };
    // A locked one can't sign in, so it doesn't count.
    assert_eq!(account_ok(&sheet, &lock("sam")), Err(LAST));
    assert_eq!(account_ok(&sheet, &remove("sam")), Err(LAST));
    assert_eq!(account_ok(&sheet, &save("sam", false)), Err(LAST));
    assert!(account_ok(&sheet, &save("sam", true)).is_ok());
    assert!(account_ok(&sheet, &lock("robin")).is_ok());
    sheet.people[1].locked = false;
    assert!(account_ok(&sheet, &lock("sam")).is_ok());
    for never in ["root", "ghostship", "bottleship", "nobody", "../x", ""] {
        assert!(account_ok(&sheet, &lock(never)).is_err(), "{never}");
    }
}

#[test]
fn a_new_account_needs_a_good_name_and_a_password() {
    let sheet = people();
    let add = |name: &str, hash: Option<&str>| {
        account_ok(
            &sheet,
            &SystemChange::AddAccount(AccountAsk {
                name: name.into(),
                full_name: "Kim".into(),
                admin: false,
                password_hash: hash.map(ToString::to_string),
            }),
        )
    };
    let hash = "$6$rounds=100000$abcdefgh$0123456789";
    assert!(add("kim", Some(hash)).is_ok());
    assert!(add("kim", None).is_err());
    assert!(add("kim", Some("plain")).is_err());
    assert!(add("sam", Some(hash)).is_err());
    assert!(add("Kim", Some(hash)).is_err());
    assert!(add("-kim", Some(hash)).is_err());
}

#[test]
fn nothing_secret_is_written_out() {
    let asked = SystemChangeRequest {
        id: 1,
        at: 2,
        code: "123456".into(),
        change: SystemChange::SaveAccount(AccountAsk {
            name: "sam".into(),
            full_name: String::new(),
            admin: true,
            password_hash: Some("$6$salt$secrethash".into()),
        }),
    };
    let shown = format!("{asked:?} {}", asked.change.log());
    assert!(!shown.contains("123456") && !shown.contains("secrethash"));
    for word in WORDS {
        assert!(crate::HOST_ONLY_WORDS.contains(&word));
    }
}

#[test]
fn a_disk_nothing_can_be_written_to_is_never_formatted() {
    let mut sheet = DiskSheet {
        disks: vec![disk("sdr", 0)],
        ..DiskSheet::default()
    };
    assert!(may_format(&sheet, "sdr").is_ok());
    sheet.disks[0].read_only = true;
    assert!(may_format(&sheet, "sdr").is_err());
}

fn ask_for(disk: &HostDisk) -> FormatAsk {
    FormatAsk {
        device: disk.device.clone(),
        size: disk.size,
        model: disk.model.clone(),
        id: disk.id.clone(),
        kind: FormatKind::Ext4,
        label: String::new(),
        typed: disk.device.clone(),
    }
}

#[test]
fn twins_that_swapped_names_are_never_mixed_up() {
    let mut here = DiskSheet {
        disks: vec![disk("sdd", 0), disk("sde", 0)],
        ..DiskSheet::default()
    };
    let ask = ask_for(&here.disks[0]);
    assert!(format_ok(&here, &ask).is_ok());
    // The host restarted: the same two disks, the other way round.
    here.disks[0].device = "sde".into();
    here.disks[1].device = "sdd".into();
    assert!(format_ok(&here, &ask).is_err());
}

#[test]
fn twins_nobody_can_tell_apart_are_never_formatted() {
    let mut here = DiskSheet {
        disks: vec![disk("sdd", 0), disk("sde", 0)],
        ..DiskSheet::default()
    };
    for one in &mut here.disks {
        one.serial.clear();
    }
    assert!(may_format(&here, "sdd").is_err());
    // Another size: no twin.
    here.disks[1].size = 65;
    assert!(may_format(&here, "sdd").is_ok());
    // The host has nothing that tells this disk from the next one there.
    here.disks[0].id.clear();
    assert!(format_ok(&here, &ask_for(&here.disks[0])).is_err());
}

#[test]
fn a_disk_a_virtual_machine_uses_is_left_alone() {
    let mut here = sheet(vec![volume("sdd1", "sdd", &[])], 1);
    assert!(may_mount(&here, "sdd1").is_ok());
    here.disks[0].machine = "nas".into();
    assert!(may_format(&here, "sdd").is_err());
    assert!(may_mount(&here, "sdd1").is_err());
}

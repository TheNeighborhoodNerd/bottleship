#![allow(clippy::unwrap_used)]
use super::*;
use crate::bus::made::{all, bytes, object, path};
use zbus::Variant;

const BLOCKS: &str = "/org/freedesktop/UDisks2/block_devices/";

fn drive(objects: &mut Objects, name: &str, model: &str, bus_name: &str, rotation: i32) {
    let about = all(vec![
        ("Model", Variant::from(model.to_string())),
        ("ConnectionBus", Variant::from(bus_name.to_string())),
        ("RotationRate", Variant::from(rotation)),
    ]);
    object(
        objects,
        &format!("{ROOT}/drives/{name}"),
        vec![(DRIVE, about)],
    );
}

fn block(
    objects: &mut Objects,
    (device, on, table): (&str, &str, Option<&str>),
    (kind, number): (&str, u64),
    mounts: Option<&[&str]>,
) {
    // As udisks writes them: "/" for no drive, and a dash spelled out.
    let on = if on.is_empty() {
        "/".to_string()
    } else {
        format!("{ROOT}/drives/{on}")
    };
    let at = format!("{BLOCKS}{}", device.replace('-', "_2d"));
    let own = all(vec![
        ("Device", Variant::from(bytes(&format!("/dev/{device}")))),
        ("Size", Variant::from(1_000_u64)),
        ("Drive", path(&on)),
        ("DeviceNumber", Variant::from(number)),
        ("IdType", Variant::from(kind.to_string())),
        ("IdUUID", Variant::from(format!("id-{kind}"))),
        (
            "IdUsage",
            Variant::from(if kind.is_empty() { "" } else { "filesystem" }.to_string()),
        ),
    ]);
    let mut interfaces = vec![(BLOCK, own)];
    if let Some(table) = table {
        let part = all(vec![("Table", path(&format!("{BLOCKS}{table}")))]);
        interfaces.push((PARTITION, part));
    }
    if let Some(mounts) = mounts {
        let places: Vec<Vec<u8>> = mounts.iter().map(|place| bytes(place)).collect();
        interfaces.push((
            FILESYSTEM,
            all(vec![("MountPoints", Variant::from(places))]),
        ));
    }
    object(objects, &at, interfaces);
}

#[test]
fn the_disk_the_system_runs_from_is_the_systems() {
    let mut objects = Objects::new();
    drive(&mut objects, "one", "Fast", "", 0);
    drive(&mut objects, "stick", "Ultra", "usb", 0);
    block(&mut objects, ("nvme0n1", "one", None), ("", 1), None);
    block(
        &mut objects,
        ("nvme0n1p1", "one", Some("nvme0n1")),
        ("ext4", 2),
        Some(&["/"]),
    );
    // Not mounted, but on the same disk.
    block(
        &mut objects,
        ("nvme0n1p2", "one", Some("nvme0n1")),
        ("xfs", 3),
        Some(&[]),
    );
    block(&mut objects, ("sdd", "stick", None), ("", 4), None);
    block(
        &mut objects,
        ("sdd1", "stick", Some("sdd")),
        ("vfat", 5),
        Some(&["/media/usb"]),
    );
    let sheet = sheet(&objects, &HashMap::from([(5, 400)]));
    assert_eq!(sheet.disks.len(), 2);
    assert_eq!(sheet.disks[0].kind, DiskKind::Nvme);
    assert_eq!(sheet.disks[0].parts, 2);
    assert_eq!(sheet.disks[1].kind, DiskKind::Usb);
    let volume = |name: &str| sheet.volumes.iter().find(|v| v.device == name).unwrap();
    assert!(volume("nvme0n1p1").system);
    assert!(volume("nvme0n1p2").system);
    assert!(!volume("sdd1").system);
    assert_eq!(volume("sdd1").used, Some(400));
    assert_eq!(volume("sdd1").mounts, vec!["/media/usb"]);
}

#[test]
fn a_btrfs_over_two_disks_is_one_group() {
    let mut objects = Objects::new();
    for (n, name) in ["sda", "sdb"].into_iter().enumerate() {
        drive(&mut objects, name, "Red", "", 5400);
        let mounts: &[&str] = if n == 0 { &["/srv/media"] } else { &[] };
        block(
            &mut objects,
            (name, name, None),
            ("btrfs", 10 + n as u64),
            Some(mounts),
        );
    }
    let sheet = sheet(&objects, &HashMap::new());
    assert_eq!(sheet.groups.len(), 1);
    assert_eq!(sheet.groups[0].devices, vec!["sda", "sdb"]);
    assert_eq!(sheet.disks[0].kind, DiskKind::HardDrive);
    // Both halves are in use, though the host mounts it through one.
    assert!(sheet.volumes.iter().all(|v| v.mounts == vec!["/srv/media"]));
}

#[test]
fn a_disk_under_an_encrypted_system_is_the_systems() {
    let mut objects = Objects::new();
    for name in ["sda", "sdb"] {
        drive(&mut objects, name, "Red", "", 0);
        block(&mut objects, (name, name, None), ("", 0), None);
    }
    block(
        &mut objects,
        ("sda1", "sda", Some("sda")),
        ("crypto_LUKS", 1),
        None,
    );
    block(
        &mut objects,
        ("sda2", "sda", Some("sda")),
        ("ext4", 2),
        Some(&[]),
    );
    block(
        &mut objects,
        ("sdb1", "sdb", Some("sdb")),
        ("ext4", 3),
        Some(&["/srv/media"]),
    );
    // What the encrypted part opens to is on no disk of its own.
    block(
        &mut objects,
        ("mapper/root", "none", None),
        ("ext4", 4),
        Some(&["/"]),
    );
    let sheet = sheet(&objects, &HashMap::new());
    let system = |name: &str| {
        sheet
            .volumes
            .iter()
            .find(|v| v.device == name)
            .unwrap()
            .system
    };
    assert!(system("mapper/root") && system("sda1") && system("sda2"));
    assert!(!system("sdb1"));
}

#[test]
fn a_disk_goes_by_its_serial_number_or_when_it_was_first_seen() {
    let about = |serial: &str, seen: u64| {
        all(vec![
            ("Serial", Variant::from(serial.to_string())),
            ("TimeDetected", Variant::from(seen)),
        ])
    };
    assert_eq!(id_of(&about("S1", 5)), id_of(&about("S1", 9)));
    assert_ne!(id_of(&about("S1", 5)), id_of(&about("S2", 5)));
    assert_ne!(id_of(&about("", 5)), id_of(&about("", 9)));
    assert_eq!(id_of(&about("", 0)), "");
}

#[test]
fn a_machines_disk_is_found_by_any_of_its_names() {
    let mut objects = Objects::new();
    drive(&mut objects, "one", "Fast", "", 0);
    block(&mut objects, ("sdd", "one", None), ("", 1), None);
    block(
        &mut objects,
        ("sdd1", "one", Some("sdd")),
        ("ext4", 2),
        Some(&[]),
    );
    let named = |device: &str, link: &str| {
        let mut objects = objects.clone();
        for object in objects.values_mut() {
            if let Some(own) = object.get_mut(BLOCK)
                && device_of(own) == device
            {
                own.extend(all(vec![("Symlinks", Variant::from(vec![bytes(link)]))]));
            }
        }
        let mut found = sheet(&objects, &HashMap::new());
        let uses = [("nas".to_string(), "/dev/disk/by-id/ata-ONE".to_string())];
        mark_machines(&mut found, &objects, &uses);
        found.disks[0].machine.clone()
    };
    assert_eq!(named("sdd", "/dev/disk/by-id/ata-ONE"), "nas");
    // Only a part of it: still that disk.
    assert_eq!(named("sdd1", "/dev/disk/by-id/ata-ONE"), "nas");
    assert_eq!(named("sdd", "/dev/disk/by-id/ata-TWO"), "");
}

#[test]
fn a_logical_volume_a_machine_uses_is_known_by_itself() {
    let mut objects = Objects::new();
    block(&mut objects, ("dm-3", "", None), ("ext4", 1), Some(&[]));
    for own in objects.values_mut().filter_map(|o| o.get_mut(BLOCK)) {
        own.extend(all(vec![(
            "Symlinks",
            Variant::from(vec![bytes("/dev/pool/nas")]),
        )]));
    }
    let device = objects
        .values()
        .filter_map(|o| o.get(BLOCK))
        .map(device_of)
        .next()
        .unwrap();
    let uses = |named: &str| [("nas".to_string(), named.to_string())];
    assert!(used_itself(&objects, &uses("/dev/pool/nas"), &device));
    assert!(!used_itself(&objects, &uses("/dev/pool/other"), &device));
    assert!(!used_itself(&objects, &uses("/dev/pool/nas"), "sda1"));
}

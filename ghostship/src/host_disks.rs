//! The host's disks, what is on them and where it is mounted (0.0.6), as
//! UDisks2 on the host says.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use ghostship_proto::host_sheets::{DiskGroup, DiskKind, DiskSheet, HostDisk, Volume, clean_disks};
use zbus::{Connection, OwnedVariant};

use crate::bus::{self, Interfaces, Objects};

pub const SERVICE: &str = "org.freedesktop.UDisks2";
const ROOT: &str = "/org/freedesktop/UDisks2";
const BLOCK: &str = "org.freedesktop.UDisks2.Block";
const DRIVE: &str = "org.freedesktop.UDisks2.Drive";
const PARTITION: &str = "org.freedesktop.UDisks2.Partition";
const FILESYSTEM: &str = "org.freedesktop.UDisks2.Filesystem";
const SWAP: &str = "org.freedesktop.UDisks2.Swapspace";
const RAID: &str = "org.freedesktop.UDisks2.MDRaid";
pub const MISSING: &str = "this machine doesn't run UDisks2, which Ghostship reads disks with: install udisks2 (see the guide)";

/// Folders the system itself lives in: what is mounted there is never
/// changed from Bottleship, and neither is anything on the same disk.
const SYSTEM_PLACES: [&str; 8] = [
    "/", "/boot", "/usr", "/var", "/home", "/etc", "/opt", "/nix",
];

fn system_place(place: &str) -> bool {
    SYSTEM_PLACES.contains(&place) || place.starts_with("/boot/") || place.starts_with("/var/")
}

/// What only holds a piece of something larger.
fn part_of_more(kind: &str) -> bool {
    kind.ends_with("_member") || kind.starts_with("crypto_")
}

/// `/dev/sda1` as `sda1`; `/dev/mapper/x` as `mapper/x`.
fn short(device: &str) -> String {
    device.strip_prefix("/dev/").unwrap_or(device).to_string()
}

fn device_of(block: &HashMap<String, OwnedVariant>) -> String {
    short(&bus::bytes_text(&bus::list::<u8>(block, "Device")))
}

fn mounts_of(object: &Interfaces) -> Vec<String> {
    object
        .get(FILESYSTEM)
        .map(|fs| {
            bus::list::<Vec<u8>>(fs, "MountPoints")
                .iter()
                .map(|place| bus::bytes_text(place))
                .collect()
        })
        .unwrap_or_default()
}

fn kind_of(drive: &HashMap<String, OwnedVariant>, device: &str) -> DiskKind {
    let words = format!(
        "{} {}",
        bus::text(drive, "Vendor"),
        bus::text(drive, "Model")
    );
    let rotation: i32 = bus::get(drive, "RotationRate").unwrap_or(-1);
    if device.starts_with("nvme") {
        DiskKind::Nvme
    } else if device.starts_with("vd")
        || ["virtio", "qemu", "vmware", "vbox"]
            .iter()
            .any(|maker| words.to_ascii_lowercase().contains(maker))
    {
        DiskKind::Virtual
    } else if bus::text(drive, "ConnectionBus") == "usb" {
        DiskKind::Usb
    } else if rotation == 0 {
        DiskKind::Ssd
    } else if rotation > 0 {
        DiskKind::HardDrive
    } else {
        // -1: it turns, at a speed it doesn't say (or UDisks can't tell).
        DiskKind::Other
    }
}

fn serial_of(drive: &HashMap<String, OwnedVariant>) -> String {
    let serial = bus::text(drive, "Serial").trim().to_string();
    if serial.is_empty() {
        bus::text(drive, "WWN").trim().to_string()
    } else {
        serial
    }
}

/// A disk without a serial number goes by when UDisks2 first saw it: that is
/// another time after a restart, or once another disk is in its place.
fn id_of(drive: &HashMap<String, OwnedVariant>) -> String {
    let serial = serial_of(drive);
    if serial.is_empty() {
        let seen: u64 = bus::get(drive, "TimeDetected").unwrap_or(0);
        if seen == 0 {
            String::new()
        } else {
            format!("seen {seen}")
        }
    } else {
        let more = [bus::text(drive, "WWN"), bus::text(drive, "Id")].join(" ");
        format!("{serial} {more}").chars().take(200).collect()
    }
}

/// Whether a machine's settings mean this device: by its own name, or by a
/// link to it.
fn is_named(own: &HashMap<String, OwnedVariant>, named: &str) -> bool {
    bus::bytes_text(&bus::list::<u8>(own, "Device")) == named
        || bus::list::<Vec<u8>>(own, "Symlinks")
            .iter()
            .any(|link| bus::bytes_text(link) == named)
}

/// Whether a machine uses this very device. A logical volume belongs to no
/// one disk, so [`mark_machines`] can't mark it.
pub fn used_itself(objects: &Objects, uses: &[(String, String)], device: &str) -> bool {
    objects
        .values()
        .filter_map(|object| object.get(BLOCK))
        .filter(|own| device_of(own) == device)
        .any(|own| uses.iter().any(|(_, named)| is_named(own, named)))
}

/// Marks the disks virtual machines use: `(machine, the device as its
/// settings name it)`, which may be a link like `/dev/disk/by-id/…`.
pub fn mark_machines(sheet: &mut DiskSheet, objects: &Objects, uses: &[(String, String)]) {
    for (machine, named) in uses {
        for object in objects.values() {
            let Some(own) = object.get(BLOCK) else {
                continue;
            };
            if !is_named(own, named) {
                continue;
            }
            let device = device_of(own);
            // A part of a disk stands for the whole disk.
            let on = object
                .get(PARTITION)
                .and_then(|part| {
                    let table = bus::path(part, "Table");
                    objects.iter().find(|(at, _)| at.as_str() == table)
                })
                .and_then(|(_, table)| table.get(BLOCK).map(device_of))
                .unwrap_or(device);
            for disk in &mut sheet.disks {
                if disk.device == on {
                    disk.machine.clone_from(machine);
                }
            }
        }
    }
}

/// What the machines use, asked only where the host allows `vms`. `Err`:
/// libvirt is there, but didn't say.
pub async fn machine_disks(
    settings: &crate::config::Settings,
) -> Result<Vec<(String, String)>, String> {
    if !crate::vms::allowed(settings) {
        return Ok(Vec::new());
    }
    tokio::task::spawn_blocking(crate::vms::disks)
        .await
        .ok()
        .flatten()
        .ok_or_else(|| {
            "libvirt didn't say which disks its virtual machines use, so nothing was done"
                .to_string()
        })
}

/// The page's lists, cut to fit one message.
#[cfg(test)]
pub fn sheet(objects: &Objects, used: &HashMap<u64, u64>) -> DiskSheet {
    clean_disks(&whole(objects, used))
}

/// The object of a device, like `sda1`.
pub fn path_of(objects: &Objects, device: &str) -> Option<String> {
    objects
        .iter()
        .find(|(_, object)| {
            object
                .get(BLOCK)
                .is_some_and(|own| device_of(own) == device)
        })
        .map(|(at, _)| at.as_str().to_string())
}

/// The device a place is really mounted through: itself, or another of the
/// same group.
pub fn holder(objects: &Objects, sheet: &DiskSheet, device: &str) -> String {
    let own = [device.to_string()];
    let group = sheet
        .groups
        .iter()
        .find(|group| group.devices.iter().any(|member| member == device))
        .map_or(own.as_slice(), |group| group.devices.as_slice());
    objects
        .values()
        .filter(|object| !mounts_of(object).is_empty())
        .filter_map(|object| object.get(BLOCK).map(device_of))
        .find(|holds| group.contains(holds))
        .unwrap_or_else(|| device.to_string())
}

/// All the disks, from what UDisks2 has: what may be changed is decided on
/// this. `used` says how full a device is, by its number.
pub fn whole(objects: &Objects, used: &HashMap<u64, u64>) -> DiskSheet {
    let block = |path: &str| {
        objects
            .iter()
            .find(|(at, _)| at.as_str() == path)
            .and_then(|(_, object)| object.get(BLOCK))
    };
    let mut disks: BTreeMap<String, HostDisk> = BTreeMap::new();
    let mut parts: HashMap<String, u32> = HashMap::new();
    let mut volumes: Vec<Volume> = Vec::new();
    // btrfs over several devices: the same file system on each.
    let mut shared: BTreeMap<String, (String, Vec<String>)> = BTreeMap::new();
    // The devices of each md group, by its object's path.
    let mut members: HashMap<String, Vec<String>> = HashMap::new();
    for object in objects.values() {
        let Some(own) = object.get(BLOCK) else {
            continue;
        };
        let device = device_of(own);
        let size: u64 = bus::get(own, "Size").unwrap_or(0);
        if device.is_empty()
            || size == 0
            || ["loop", "ram", "zram", "sr"]
                .iter()
                .any(|made| device.starts_with(made))
        {
            continue;
        }
        let drive = objects
            .iter()
            .find(|(at, _)| at.as_str() == bus::path(own, "Drive"))
            .and_then(|(_, object)| object.get(DRIVE));
        let table = object
            .get(PARTITION)
            .map(|part| bus::path(part, "Table"))
            .and_then(|table| block(&table).map(device_of));
        if let Some(on) = &table {
            *parts.entry(on.clone()).or_default() += 1;
        } else if let Some(drive) = drive {
            let words = [bus::text(drive, "Vendor"), bus::text(drive, "Model")];
            disks.insert(
                device.clone(),
                HostDisk {
                    device: device.clone(),
                    model: words.join(" ").trim().to_string(),
                    size,
                    kind: kind_of(drive, &device),
                    parts: 0,
                    read_only: bus::get(own, "ReadOnly").unwrap_or(false),
                    serial: serial_of(drive),
                    id: id_of(drive),
                    machine: String::new(),
                },
            );
        }
        let raid = bus::path(own, "MDRaidMember");
        if raid.len() > 1 {
            members.entry(raid).or_default().push(device.clone());
        }
        let kind = bus::text(own, "IdType");
        let usage = bus::text(own, "IdUsage");
        if usage.is_empty() || usage == "crypto" && kind.is_empty() {
            continue;
        }
        if kind == "btrfs" {
            let label = bus::text(own, "IdLabel");
            let entry = shared
                .entry(bus::text(own, "IdUUID"))
                .or_insert_with(|| (label, Vec::new()));
            entry.1.push(device.clone());
        }
        let mut mounts = mounts_of(object);
        mounts.sort();
        let swapping = object
            .get(SWAP)
            .and_then(|swap| bus::get::<bool>(swap, "Active"))
            .unwrap_or(false);
        volumes.push(Volume {
            disk: table.unwrap_or_else(|| {
                if drive.is_some() {
                    device.clone()
                } else {
                    String::new()
                }
            }),
            label: bus::text(own, "IdLabel"),
            mountable: object.contains_key(FILESYSTEM),
            size,
            used: bus::get::<u64>(own, "DeviceNumber")
                .and_then(|number| used.get(&number).copied()),
            system: swapping || mounts.iter().any(|place| system_place(place)),
            mounts,
            kind,
            device,
        });
    }
    for (device, count) in parts {
        if let Some(disk) = disks.get_mut(&device) {
            disk.parts = count;
        }
    }
    let mut groups: Vec<DiskGroup> = objects
        .iter()
        .filter_map(|(at, object)| {
            let raid = object.get(RAID)?;
            let mut devices = members.remove(at.as_str()).unwrap_or_default();
            devices.sort();
            let name = bus::text(raid, "Name");
            Some(DiskGroup {
                name: name.rsplit(':').next().unwrap_or_default().to_string(),
                kind: bus::text(raid, "Level"),
                missing: bus::get(raid, "Degraded").unwrap_or(0),
                devices,
            })
        })
        .collect();
    for (label, mut devices) in shared.into_values() {
        if devices.len() > 1 {
            devices.sort();
            // The host mounts such a group through one of its devices.
            let places: BTreeSet<String> = volumes
                .iter()
                .filter(|volume| devices.contains(&volume.device))
                .flat_map(|volume| volume.mounts.clone())
                .collect();
            let system = places.iter().any(|place| system_place(place));
            for volume in &mut volumes {
                if devices.contains(&volume.device) {
                    volume.mounts = places.iter().cloned().collect();
                    volume.system |= system;
                }
            }
            groups.push(DiskGroup {
                name: label,
                kind: "btrfs".to_string(),
                devices,
                missing: 0,
            });
        }
    }
    // Everything on the disk the system runs from is the system's. When no
    // disk is seen to hold "/" itself (LVM, encryption, RAID, ZFS), any disk
    // that is part of such a thing may be the one.
    let plain = volumes
        .iter()
        .any(|volume| !volume.disk.is_empty() && volume.mounts.iter().any(|place| place == "/"));
    let own: BTreeSet<String> = volumes
        .iter()
        .filter(|volume| !volume.disk.is_empty())
        .filter(|volume| volume.system || (!plain && part_of_more(&volume.kind)))
        .map(|volume| volume.disk.clone())
        .collect();
    for volume in &mut volumes {
        volume.system |= own.contains(&volume.disk);
    }
    volumes.sort_by(|a, b| {
        (a.mounts.is_empty(), &a.mounts, &a.device).cmp(&(
            b.mounts.is_empty(),
            &b.mounts,
            &b.device,
        ))
    });
    groups.sort_by(|a, b| a.name.cmp(&b.name));
    DiskSheet {
        disks: disks.into_values().collect(),
        volumes,
        groups,
    }
}

/// How full each device Ghostship can see is, by its number.
fn fullness(disks: &Path) -> HashMap<u64, u64> {
    use std::os::unix::fs::MetadataExt;
    let mut found = HashMap::new();
    let places = crate::stats::disk_places(disks, &crate::stats::own_mounts());
    for (_, path) in places.into_iter().take(64) {
        if let (Ok(about), Ok(space)) = (std::fs::metadata(&path), rustix::fs::statvfs(&path)) {
            let used = space
                .f_blocks
                .saturating_sub(space.f_bfree)
                .saturating_mul(space.f_frsize);
            found.insert(about.dev(), used);
        }
    }
    found
}

pub async fn objects(bus: &Connection) -> Result<Objects, String> {
    bus::objects(bus, SERVICE, ROOT)
        .await
        .map_err(|e| bus::said(&e, "UDisks2", MISSING))
}

pub async fn read(
    bus: &Connection,
    settings: &crate::config::Settings,
) -> Result<DiskSheet, String> {
    let objects = objects(bus).await?;
    let mut sheet = whole(&objects, &fullness(&settings.disks_dir));
    // Only shown here; a change asks again and stops if there is no answer.
    let uses = machine_disks(settings).await.unwrap_or_default();
    mark_machines(&mut sheet, &objects, &uses);
    Ok(clean_disks(&sheet))
}

#[cfg(test)]
#[path = "host_disks_tests.rs"]
mod tests;

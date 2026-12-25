//! Readings straight from `/proc` and `/sys` (and `statvfs` for disks): a few
//! small files, read-only. Every reader takes its folder, so tests use made-up
//! ones.
//!
//! `procfs-core` reads what it can here. Its readers for `stat`, `meminfo` and
//! `net/dev` (and `net/tcp` and `net/arp`, read in `hostwatch` and
//! `neighbours`) refuse the whole file for one line they can't read, or
//! one they expect and don't find (checked in 0.18.0), which would hide a
//! machine's processor, memory or network for a single odd line. Those are read
//! by hand, skipping such a line.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use procfs_core::{DiskStat, FromRead, LoadAverage, Uptime};

use ghostship_proto::{
    Battery, Disk, DiskRate, Fan, MAX_CORES, MAX_FANS, MAX_POOLS, MAX_RATES, NetworkRate, Pool,
    Stats, Temperature,
};

/// CPU counters from `/proc/stat`'s first line: busy and total ticks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CpuTicks {
    pub busy: u64,
    pub total: u64,
}

/// `cpu  user nice system idle iowait irq softirq steal ...`
pub fn cpu_ticks(proc_dir: &Path) -> Option<CpuTicks> {
    let text = std::fs::read_to_string(proc_dir.join("stat")).ok()?;
    let line = text.lines().find(|line| line.starts_with("cpu "))?;
    let numbers: Vec<u64> = line
        .split_whitespace()
        .skip(1)
        .filter_map(|n| n.parse().ok())
        .collect();
    let total: u64 = numbers.iter().take(8).sum();
    let idle = numbers.get(3).copied().unwrap_or(0) + numbers.get(4).copied().unwrap_or(0);
    Some(CpuTicks {
        busy: total.saturating_sub(idle),
        total,
    })
}

/// Every core's counters, in order, from `/proc/stat`'s `cpuN` lines.
pub fn core_ticks(proc_dir: &Path) -> Vec<CpuTicks> {
    let Ok(text) = std::fs::read_to_string(proc_dir.join("stat")) else {
        return Vec::new();
    };
    text.lines()
        .filter(|line| {
            line.strip_prefix("cpu")
                .and_then(|rest| rest.chars().next())
                .is_some_and(|c| c.is_ascii_digit())
        })
        .take(MAX_CORES)
        .map(|line| {
            let numbers: Vec<u64> = line
                .split_whitespace()
                .skip(1)
                .filter_map(|n| n.parse().ok())
                .collect();
            let total: u64 = numbers.iter().take(8).sum();
            let idle = numbers.get(3).copied().unwrap_or(0) + numbers.get(4).copied().unwrap_or(0);
            CpuTicks {
                busy: total.saturating_sub(idle),
                total,
            }
        })
        .collect()
}

/// Cores, from `/proc/stat`'s `cpuN` lines.
pub fn cores(proc_dir: &Path) -> u32 {
    std::fs::read_to_string(proc_dir.join("stat"))
        .map(|text| {
            let count = text
                .lines()
                .filter(|line| {
                    line.strip_prefix("cpu")
                        .and_then(|rest| rest.chars().next())
                        .is_some_and(|c| c.is_ascii_digit())
                })
                .count();
            u32::try_from(count).unwrap_or(0)
        })
        .unwrap_or(0)
}

/// Busy share between two readings, 0 to 100.
pub fn cpu_percent(before: CpuTicks, now: CpuTicks) -> f32 {
    let total = now.total.saturating_sub(before.total);
    if total == 0 {
        return 0.0;
    }
    let busy = now.busy.saturating_sub(before.busy).min(total);
    // Ticks between two readings are small: no precision lost that matters.
    #[allow(clippy::cast_precision_loss)]
    let share = busy as f32 / total as f32;
    (share * 100.0).clamp(0.0, 100.0)
}

/// Used and total memory in bytes, from `/proc/meminfo` (used is total minus
/// what is available).
pub fn memory(proc_dir: &Path) -> (u64, u64) {
    let text = std::fs::read_to_string(proc_dir.join("meminfo")).unwrap_or_default();
    let field = |name: &str| -> u64 {
        text.lines()
            .find_map(|line| line.strip_prefix(name))
            .and_then(|rest| {
                rest.trim()
                    .trim_end_matches("kB")
                    .trim()
                    .parse::<u64>()
                    .ok()
            })
            .unwrap_or(0)
            .saturating_mul(1024)
    };
    let total = field("MemTotal:");
    (total.saturating_sub(field("MemAvailable:")), total)
}

/// File cache and buffers in bytes, as `free` counts them (`Buffers` plus
/// `Cached` plus `SReclaimable`), from `/proc/meminfo`. `None` when the file
/// has no `Cached` line.
pub fn memory_cache(proc_dir: &Path) -> Option<u64> {
    let text = std::fs::read_to_string(proc_dir.join("meminfo")).unwrap_or_default();
    let field = |name: &str| -> Option<u64> {
        text.lines()
            .find_map(|line| line.strip_prefix(name))
            .and_then(|rest| {
                rest.trim()
                    .trim_end_matches("kB")
                    .trim()
                    .parse::<u64>()
                    .ok()
            })
            .map(|kilobytes| kilobytes.saturating_mul(1024))
    };
    let cached = field("Cached:")?;
    Some(
        cached
            .saturating_add(field("Buffers:").unwrap_or(0))
            .saturating_add(field("SReclaimable:").unwrap_or(0)),
    )
}

/// The three load averages.
pub fn load(proc_dir: &Path) -> [f32; 3] {
    LoadAverage::from_file(proc_dir.join("loadavg"))
        .map(|load| [load.one, load.five, load.fifteen])
        .unwrap_or_default()
}

pub fn uptime(proc_dir: &Path) -> u64 {
    Uptime::from_file(proc_dir.join("uptime"))
        .map(|up| up.uptime_duration().as_secs())
        .unwrap_or(0)
}

/// The most temperature sensors reported.
const MAX_SENSORS: usize = 32;

/// Temperatures from `/sys/class/hwmon/*/temp*_input` (named by the chip and
/// its label) and `/sys/class/thermal/thermal_zone*/temp` (a Raspberry Pi's
/// CPU). Millidegrees in the files.
/// Fans' speeds, from hwmon's `fanN_input` (turns a minute); a fan that
/// reads 0 is stopped, and still shown.
pub fn fans(sys_dir: &Path) -> Vec<Fan> {
    let mut found = Vec::new();
    for chip in sorted_entries(&sys_dir.join("class/hwmon")) {
        let chip_name = std::fs::read_to_string(chip.join("name"))
            .map(|t| t.trim().to_string())
            .unwrap_or_else(|_| "fan".to_string());
        for input in sorted_entries(&chip) {
            let Some(stem) = input
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_prefix("fan"))
                .and_then(|r| r.strip_suffix("_input"))
            else {
                continue;
            };
            let Some(rpm) = std::fs::read_to_string(&input)
                .ok()
                .and_then(|t| t.trim().parse::<u32>().ok())
                .filter(|rpm| *rpm <= 100_000)
            else {
                continue;
            };
            let label = std::fs::read_to_string(chip.join(format!("fan{stem}_label")))
                .map(|t| t.trim().to_string())
                .ok()
                .filter(|label| !label.is_empty());
            let name = match label {
                Some(label) => format!("{chip_name} {label}"),
                None => format!("{chip_name} {stem}"),
            };
            found.push(Fan { name, rpm });
        }
    }
    found.truncate(MAX_FANS);
    found
}

/// Batteries, from `power_supply/BAT*`: charge and what it is doing. Mains
/// adapters and USB supplies are not batteries.
pub fn batteries(sys_dir: &Path) -> Vec<Battery> {
    let mut found = Vec::new();
    for supply in sorted_entries(&sys_dir.join("class/power_supply")) {
        let text = |file: &str| {
            std::fs::read_to_string(supply.join(file))
                .map(|t| t.trim().to_string())
                .ok()
        };
        if text("type").as_deref() != Some("Battery") {
            continue;
        }
        let Some(percent) = text("capacity").and_then(|t| t.parse::<f32>().ok()) else {
            continue;
        };
        let name = supply
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("battery")
            .to_string();
        found.push(Battery {
            name,
            percent: percent.clamp(0.0, 100.0),
            state: text("status").unwrap_or_default(),
        });
    }
    found.truncate(MAX_FANS);
    found
}

/// ZFS pools (from `/proc/spl/kstat/zfs/*/state`) and btrfs filesystems (from
/// `/sys/fs/btrfs/*`), read as files: nothing is run.
pub fn pools(proc_dir: &Path, sys_dir: &Path) -> Vec<Pool> {
    let text = |path: std::path::PathBuf| {
        std::fs::read_to_string(path)
            .map(|t| t.trim().to_string())
            .ok()
    };
    let number = |path: std::path::PathBuf| text(path).and_then(|t| t.parse::<u64>().ok());
    let mut found = Vec::new();
    for pool in sorted_entries(&proc_dir.join("spl/kstat/zfs")) {
        let Some(health) = text(pool.join("state")) else {
            continue;
        };
        let name = pool
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("pool")
            .to_string();
        found.push(Pool {
            name,
            kind: "zfs".into(),
            health: health.to_uppercase(),
            used: 0,
            total: 0,
            errors: 0,
        });
    }
    // Linux software RAID, from /proc/mdstat: "md0 : active raid1 sdb1[1] sda1[0]"
    // and a line below it ending "[2/1] [U_]" (an underscore is a missing disk).
    let mdstat = text(proc_dir.join("mdstat")).unwrap_or_default();
    let mut lines = mdstat.lines().peekable();
    while let Some(line) = lines.next() {
        let Some((name, rest)) = line.split_once(" : ") else {
            continue;
        };
        if !name.starts_with("md") || name.contains(' ') {
            continue;
        }
        let mut detail = String::new();
        while let Some(next) = lines.peek() {
            if next.starts_with(char::is_whitespace) {
                detail.push_str(next);
                detail.push('\n');
                lines.next();
            } else {
                break;
            }
        }
        let status = detail
            .split_whitespace()
            .rev()
            .find(|word| word.starts_with('[') && word.ends_with(']') && word.contains(['U', '_']))
            .unwrap_or("");
        let health = if !rest.starts_with("active") {
            "INACTIVE"
        } else if status.contains('_') {
            "DEGRADED"
        } else {
            "ONLINE"
        };
        let blocks: u64 = detail
            .split_whitespace()
            .next()
            .and_then(|n| n.parse().ok())
            .unwrap_or(0);
        found.push(Pool {
            name: name.to_string(),
            kind: "md".into(),
            health: health.into(),
            used: 0,
            total: blocks.saturating_mul(1024),
            errors: 0,
        });
    }
    for filesystem in sorted_entries(&sys_dir.join("fs/btrfs")) {
        // The folder's name is the filesystem's id; `features` is not one.
        let Some(label) = text(filesystem.join("label")) else {
            continue;
        };
        let id = filesystem
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("btrfs")
            .to_string();
        let name = if label.is_empty() {
            id.chars().take(8).collect()
        } else {
            label
        };
        let mut missing = false;
        let mut errors: u64 = 0;
        for device in sorted_entries(&filesystem.join("devinfo")) {
            missing |= text(device.join("missing")).as_deref() == Some("1");
            for line in text(device.join("error_stats")).unwrap_or_default().lines() {
                errors = errors.saturating_add(
                    line.split_whitespace()
                        .nth(1)
                        .and_then(|n| n.parse::<u64>().ok())
                        .unwrap_or(0),
                );
            }
        }
        let health = if missing {
            "DEGRADED"
        } else if errors > 0 {
            "ERRORS"
        } else {
            "ONLINE"
        };
        found.push(Pool {
            name,
            kind: "btrfs".into(),
            health: health.into(),
            used: number(filesystem.join("allocation/data/bytes_used")).unwrap_or(0),
            total: number(filesystem.join("allocation/data/total_bytes")).unwrap_or(0),
            errors,
        });
    }
    found.truncate(MAX_POOLS);
    found
}

pub fn temperatures(sys_dir: &Path) -> Vec<Temperature> {
    let mut found = Vec::new();
    let read_milli = |path: &Path| -> Option<f32> {
        let milli: i64 = std::fs::read_to_string(path).ok()?.trim().parse().ok()?;
        // A sensor's reading is a few thousand at most: f32 holds it exactly.
        #[allow(clippy::cast_precision_loss)]
        let celsius = milli as f32 / 1000.0;
        (-50.0..=200.0).contains(&celsius).then_some(celsius)
    };
    let text = |path: &Path| {
        std::fs::read_to_string(path)
            .map(|t| t.trim().to_string())
            .ok()
    };
    for chip in sorted_entries(&sys_dir.join("class/hwmon")) {
        let chip_name = text(&chip.join("name")).unwrap_or_else(|| "sensor".to_string());
        for input in sorted_entries(&chip) {
            let Some(file) = input.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let Some(stem) = file
                .strip_prefix("temp")
                .and_then(|r| r.strip_suffix("_input"))
            else {
                continue;
            };
            if let Some(celsius) = read_milli(&input) {
                let label = text(&chip.join(format!("temp{stem}_label")));
                let name = match label {
                    Some(label) => format!("{chip_name} {label}"),
                    None => format!("{chip_name} {stem}"),
                };
                found.push(Temperature { name, celsius });
            }
        }
    }
    for zone in sorted_entries(&sys_dir.join("class/thermal")) {
        let is_zone = zone
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("thermal_zone"));
        if !is_zone {
            continue;
        }
        if let Some(celsius) = read_milli(&zone.join("temp")) {
            let name = text(&zone.join("type")).unwrap_or_else(|| "thermal".to_string());
            found.push(Temperature { name, celsius });
        }
    }
    found.truncate(MAX_SENSORS);
    found
}

fn sorted_entries(folder: &Path) -> Vec<std::path::PathBuf> {
    let mut entries: Vec<_> = std::fs::read_dir(folder)
        .map(|read| {
            read.filter_map(|entry| entry.ok().map(|e| e.path()))
                .collect()
        })
        .unwrap_or_default();
    entries.sort();
    entries
}

/// The most disks reported.
const MAX_DISKS: usize = 32;

/// One mount, from a line of `/proc/self/mountinfo`.
struct Mount {
    place: PathBuf,
    read_only: bool,
    kind: String,
    source: String,
}

/// `36 35 98:0 /root /place options optional... - kind source options`
fn mount_of(line: &str) -> Option<Mount> {
    let (first, last) = line.split_once(" - ")?;
    let mut last = last.split(' ');
    let mut first = first.split(' ').skip(4);
    Some(Mount {
        place: PathBuf::from(unescape(first.next()?)),
        read_only: first.next()?.split(',').any(|option| option == "ro"),
        kind: last.next()?.to_string(),
        source: unescape(last.next()?),
    })
}

/// The kernel writes a space, tab, new line and backslash in a path as three
/// octal digits.
fn unescape(text: &str) -> String {
    text.replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\012", "\n")
        .replace("\\134", "\\")
}

/// A disk of the machine's own with room to fill. Not a network share (asking
/// one that is gone can hang), an image, or a ZFS dataset (it doesn't say how
/// full its pool is).
fn own_disk(mount: &Mount) -> bool {
    mount.source.starts_with("/dev/")
        && !mount.source.starts_with("/dev/loop")
        && !matches!(
            mount.kind.as_str(),
            "squashfs" | "iso9660" | "udf" | "erofs" | "devtmpfs"
        )
}

/// The disks' names and where to ask about each: every folder under
/// `disks_dir` (the owner mounts one folder of each, read-only), then the
/// machine's other disks that can be seen inside one of those, each once and
/// named after its place on the machine (only with an older file).
///
/// The `system` folder isn't a mount: it holds a few of the host's own files, and the disk they are on is asked through one of them.
pub fn disk_places(disks_dir: &Path, mountinfo: &str) -> Vec<(String, PathBuf)> {
    let folders = sorted_entries(disks_dir);
    let mut mounts: Vec<Mount> = mountinfo.lines().filter_map(mount_of).collect();
    let system = disks_dir.join("system");
    let mut system_file = None;
    if folders.contains(&system) && !mounts.iter().any(|mount| mount.place == system) {
        // Else what they are on is no `/dev` disk, like a ZFS root. A
        // machine id can be in memory only.
        system_file = mounts
            .iter()
            .filter(|mount| mount.place.starts_with(&system))
            .min_by_key(|mount| (!own_disk(mount), mount.kind == "tmpfs"))
            .map(|mount| mount.place.clone());
        mounts.retain(|mount| !mount.place.starts_with(&system));
    }
    let mut known: HashSet<&str> = mounts
        .iter()
        .filter(|mount| folders.contains(&mount.place))
        .map(|mount| mount.source.as_str())
        .collect();
    let mut others: Vec<(String, PathBuf)> = Vec::new();
    // The shortest place first: a disk mounted twice goes by that one.
    let mut inside: Vec<&Mount> = mounts.iter().filter(|mount| own_disk(mount)).collect();
    inside.sort_by_key(|mount| (mount.place.components().count(), &mount.place));
    for mount in inside {
        let Some(place) = folders
            .iter()
            .find_map(|folder| mount.place.strip_prefix(folder).ok())
            .and_then(Path::to_str)
        else {
            continue;
        };
        // The small parts the machine starts from aren't storage.
        let start = ["boot", "efi"]
            .iter()
            .any(|part| Path::new(place).starts_with(part));
        if place.is_empty() || start || !known.insert(&mount.source) {
            continue;
        }
        others.push((format!("/{place}"), mount.place.clone()));
    }
    others.sort();
    folders
        .into_iter()
        .filter_map(|folder| {
            let name = folder.file_name()?.to_str()?.to_string();
            let asked = system_file.take_if(|_| folder == system);
            Some((name, asked.unwrap_or(folder)))
        })
        .chain(others)
        .collect()
}

/// Whether this Ghostship runs with an older file: the present ones mount
/// everything under `disks_dir` read-only, and the `system` folder isn't a
/// mount itself.
pub fn old_file(disks_dir: &Path, mountinfo: &str) -> bool {
    let system = disks_dir.join("system");
    mountinfo.lines().filter_map(mount_of).any(|mount| {
        mount.place.starts_with(disks_dir) && (!mount.read_only || mount.place == system)
    })
}

/// The same for this Ghostship, as it was when it started.
pub fn started_with_old_file(disks_dir: &Path) -> bool {
    static OLD: OnceLock<bool> = OnceLock::new();
    *OLD.get_or_init(|| old_file(disks_dir, &own_mounts()))
}

/// What this process has mounted, as the kernel says it.
pub fn own_mounts() -> String {
    std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default()
}

/// Each disk's size and use, from `statvfs` ([`disk_places`]).
pub fn disks(disks_dir: &Path, mountinfo: &str) -> Vec<Disk> {
    let mut found = Vec::new();
    for (name, folder) in disk_places(disks_dir, mountinfo) {
        let Ok(disk) = rustix::fs::statvfs(&folder) else {
            continue;
        };
        let block = disk.f_frsize;
        let total = disk.f_blocks.saturating_mul(block);
        let free = disk.f_bfree.saturating_mul(block);
        if total > 0 {
            found.push(Disk {
                name,
                used: total.saturating_sub(free),
                total,
            });
        }
        if found.len() >= MAX_DISKS {
            break;
        }
    }
    found
}

/// Swap in use and in all, in bytes, from `/proc/meminfo`.
pub fn swap(proc_dir: &Path) -> (u64, u64) {
    let text = std::fs::read_to_string(proc_dir.join("meminfo")).unwrap_or_default();
    let field = |name: &str| -> u64 {
        text.lines()
            .find_map(|line| line.strip_prefix(name))
            .and_then(|rest| {
                rest.trim()
                    .trim_end_matches("kB")
                    .trim()
                    .parse::<u64>()
                    .ok()
            })
            .unwrap_or(0)
            .saturating_mul(1024)
    };
    let total = field("SwapTotal:");
    (total.saturating_sub(field("SwapFree:")), total)
}

/// Bytes counted so far, per name: network interfaces (received, sent) or
/// disks (read, written).
pub type Counters = Vec<(String, u64, u64)>;

/// Interfaces that carry no traffic anyone asked about: the loopback, and
/// the virtual ones containers and virtual machines make.
fn quiet_interface(name: &str) -> bool {
    name == "lo"
        || [
            "veth", "docker", "br-", "virbr", "cni", "podman", "flannel", "cali", "tap",
        ]
        .iter()
        .any(|prefix| name.starts_with(prefix))
}

/// `/proc/net/dev`: bytes received and sent by each real interface.
pub fn network_counters(proc_dir: &Path) -> Counters {
    let text = std::fs::read_to_string(proc_dir.join("net/dev")).unwrap_or_default();
    text.lines()
        .filter_map(|line| {
            let (name, rest) = line.split_once(':')?;
            let name = name.trim();
            if name.is_empty() || quiet_interface(name) {
                return None;
            }
            let fields: Vec<u64> = rest
                .split_whitespace()
                .map(|n| n.parse().unwrap_or(0))
                .collect();
            Some((name.to_string(), *fields.first()?, *fields.get(8)?))
        })
        .take(MAX_RATES)
        .collect()
}

/// `/proc/diskstats`: bytes read and written by each whole physical disk
/// (a name under `/sys/block`, so no partitions; not loop, ram, zram, floppy
/// or optical devices). Sectors count 512 bytes here.
pub fn disk_counters(proc_dir: &Path, sys_dir: &Path) -> Counters {
    let text = std::fs::read_to_string(proc_dir.join("diskstats")).unwrap_or_default();
    text.lines()
        .filter_map(|line| {
            let disk = DiskStat::from_line(line).ok()?;
            if ["loop", "ram", "zram", "fd", "sr"]
                .iter()
                .any(|prefix| disk.name.starts_with(prefix))
                || !sys_dir.join("block").join(&disk.name).exists()
            {
                return None;
            }
            Some((
                disk.name,
                disk.sectors_read.saturating_mul(512),
                disk.sectors_written.saturating_mul(512),
            ))
        })
        .take(MAX_RATES)
        .collect()
}

/// What `/proc/diskstats` says a disk spent its time on, in milliseconds
/// and counts, since boot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskTicks {
    /// Time with work in progress.
    pub busy: u64,
    /// Time reads and writes took, summed over each one.
    pub waited: u64,
    /// Reads and writes finished.
    pub done: u64,
}

/// The disks [`disk_counters`] counts, with their time figures.
pub fn disk_ticks(proc_dir: &Path, sys_dir: &Path) -> Vec<(String, DiskTicks)> {
    let text = std::fs::read_to_string(proc_dir.join("diskstats")).unwrap_or_default();
    text.lines()
        .filter_map(|line| {
            let disk = DiskStat::from_line(line).ok()?;
            if ["loop", "ram", "zram", "fd", "sr"]
                .iter()
                .any(|prefix| disk.name.starts_with(prefix))
                || !sys_dir.join("block").join(&disk.name).exists()
            {
                return None;
            }
            Some((
                disk.name,
                DiskTicks {
                    busy: disk.time_in_progress,
                    waited: disk.time_reading.saturating_add(disk.time_writing),
                    done: disk.reads.saturating_add(disk.writes),
                },
            ))
        })
        .take(MAX_RATES)
        .collect()
}

/// For each disk present in both counts: the share of `seconds` it was busy
/// (0 to 100) and the average wait of a read or write in milliseconds. A
/// counter that went backwards counts as nothing.
pub fn disk_load(
    before: &[(String, DiskTicks)],
    now: &[(String, DiskTicks)],
    milliseconds: i64,
) -> Vec<(String, f32, f32)> {
    let milliseconds = u64::try_from(milliseconds).unwrap_or(0).max(1);
    now.iter()
        .filter_map(|(name, later)| {
            let (_, earlier) = before.iter().find(|(had, _)| had == name)?;
            let busy = later.busy.saturating_sub(earlier.busy).min(milliseconds);
            let waited = later.waited.saturating_sub(earlier.waited);
            let done = later.done.saturating_sub(earlier.done);
            #[allow(clippy::cast_precision_loss)]
            let share = (busy as f32 / milliseconds as f32 * 100.0).clamp(0.0, 100.0);
            #[allow(clippy::cast_precision_loss)]
            let wait = if done == 0 {
                0.0
            } else {
                waited as f32 / done as f32
            };
            Some((name.clone(), share, wait))
        })
        .collect()
}

/// Bytes a second for each name present in both counts. A counter that went
/// backwards (an interface reset) counts as no traffic.
fn rates(before: &Counters, now: &Counters, milliseconds: i64) -> Vec<(String, u64, u64)> {
    let milliseconds = u128::try_from(milliseconds).unwrap_or(0).max(1);
    let per_second =
        |count: u64| u64::try_from(u128::from(count) * 1000 / milliseconds).unwrap_or(u64::MAX);
    now.iter()
        .filter_map(|(name, first, second)| {
            let (_, was_first, was_second) = before.iter().find(|(had, _, _)| had == name)?;
            Some((
                name.clone(),
                per_second(first.saturating_sub(*was_first)),
                per_second(second.saturating_sub(*was_second)),
            ))
        })
        .collect()
}

/// The counters at one reading: when (milliseconds), the network's, the disks'
/// bytes, and the disks' time figures.
type Counted = (i64, Counters, Counters, Vec<(String, DiskTicks)>);

/// What the last reading saw, so the next can say how fast things changed.
#[derive(Debug, Default)]
pub struct Before {
    pub cpu: Option<CpuTicks>,
    /// Each core's counters at the last reading.
    cores: Vec<CpuTicks>,
    /// When the counters were read (milliseconds), and what they said.
    counted: Option<Counted>,
}

/// What the processor, memory, load, network and disks are doing right now,
/// into `stats`. `at` is the time in milliseconds; speeds are counted from
/// the last reading kept in `before`, over the real time between them.
/// Returns whether there was such an earlier reading.
fn fill_now(
    settings: &crate::config::Settings,
    before: &mut Before,
    at: i64,
    stats: &mut Stats,
) -> bool {
    let now = cpu_ticks(&settings.proc_dir);
    if let (Some(before), Some(now)) = (before.cpu, now) {
        stats.cpu_percent = cpu_percent(before, now);
    }
    before.cpu = now;
    let cores_now = core_ticks(&settings.proc_dir);
    // Only when the same cores were there both times.
    if cores_now.len() == before.cores.len() {
        stats.cpu_cores = before
            .cores
            .iter()
            .zip(&cores_now)
            .map(|(was, now)| cpu_percent(*was, *now))
            .collect();
    }
    before.cores = cores_now;
    (stats.swap_used, stats.swap_total) = swap(&settings.proc_dir);
    let network = network_counters(&settings.proc_dir);
    let disk_io = disk_counters(&settings.proc_dir, &settings.sys_dir);
    let disk_time = disk_ticks(&settings.proc_dir, &settings.sys_dir);
    let mut had_before = false;
    if let Some((was_at, was_network, was_disk, was_time)) = &before.counted
        && at > *was_at
    {
        had_before = true;
        stats.network = rates(was_network, &network, at - was_at)
            .into_iter()
            .map(|(name, receive, send)| NetworkRate {
                name,
                receive,
                send,
                signal: None,
            })
            .collect();
        stats.disk_io = rates(was_disk, &disk_io, at - was_at)
            .into_iter()
            .map(|(name, read, write)| DiskRate {
                name,
                read,
                write,
                busy: None,
                wait: None,
            })
            .collect();
        for (name, busy, wait) in disk_load(was_time, &disk_time, at - was_at) {
            if let Some(rate) = stats.disk_io.iter_mut().find(|rate| rate.name == name) {
                rate.busy = Some(busy);
                rate.wait = Some(wait);
            }
        }
    }
    before.counted = Some((at, network, disk_io, disk_time));
    stats.cores = cores(&settings.proc_dir);
    (stats.memory_used, stats.memory_total) = memory(&settings.proc_dir);
    stats.memory_cache = memory_cache(&settings.proc_dir);
    stats.load = load(&settings.proc_dir);
    stats.uptime_seconds = uptime(&settings.proc_dir);
    had_before
}

/// One full set of readings, as allowed. `before` is the last CPU reading.
pub fn read(settings: &crate::config::Settings, before: &mut Before, at: i64) -> Stats {
    let mut stats = Stats {
        at,
        ..Stats::default()
    };
    if settings.allows("stats") {
        fill_now(settings, before, at.saturating_mul(1000), &mut stats);
    }
    if settings.allows("temperatures") {
        stats.temperatures = temperatures(&settings.sys_dir);
        stats.fans = fans(&settings.sys_dir);
        stats.batteries = batteries(&settings.sys_dir);
    }
    if settings.allows("disks") {
        stats.disks = disks(&settings.disks_dir, &own_mounts());
        stats.pools = pools(&settings.proc_dir, &settings.sys_dir);
    }
    stats.checks = crate::checks::latest();
    stats
}

/// The quick figures for the 1 minute view, as allowed: what the system says
/// about itself in files that take microseconds to read. Nothing here runs a
/// program or opens a drive, and the stored readings never see `before`
/// (keep a `Before` of its own for this). `at_ms` is the time in milliseconds.
/// The second part is whether speeds could be counted (an earlier reading in `before`).
pub fn read_live(
    settings: &crate::config::Settings,
    before: &mut Before,
    at_ms: i64,
) -> (Stats, bool) {
    let mut stats = Stats {
        at: at_ms / 1000,
        ..Stats::default()
    };
    let ready = settings.allows("stats") && fill_now(settings, before, at_ms, &mut stats);
    if settings.allows("temperatures") {
        stats.temperatures = temperatures(&settings.sys_dir);
        stats.fans = fans(&settings.sys_dir);
        stats.batteries = batteries(&settings.sys_dir);
    }
    if settings.allows("gpus") {
        stats.gpus = crate::gpus::amd(&settings.sys_dir);
    }
    (stats, ready)
}

/// Settings that allow only `stats` and read `proc` and `sys` under `dir`.
#[cfg(test)]
pub(crate) fn test_settings(dir: &std::path::Path) -> crate::config::Settings {
    crate::config::Settings {
        stack_bind_roots: Vec::new(),
        stacks_host: Vec::new(),
        bottleship: String::new(),
        allowed: vec!["stats".to_string()],
        data: std::path::PathBuf::new(),
        proc_dir: dir.join("proc"),
        sys_dir: dir.join("sys"),
        disks_dir: std::path::PathBuf::new(),
        journal: std::path::PathBuf::new(),
        system_bus: String::new(),
        socket: String::new(),
        systemd: None,
        subnets: Vec::new(),
        sweep_every: crate::neighbours::SWEEP_SECONDS,
        suricata_eve: None,
        quadlets: Vec::new(),
        compose: Vec::new(),
        ssh_file: None,
        drives_file: None,
        updates_file: None,
        autoupdate_file: None,
        registry_auth: Vec::new(),
        registry_hosts: Vec::new(),
        heartbeat: None,
        units: Vec::new(),
        snmp: Vec::new(),
        checks: Vec::new(),
        stacks: Vec::new(),
        compose_stacks: None,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn file_cache_is_counted_as_free_counts_it() {
        let root = tempfile::tempdir().unwrap();
        write(
            &root.path().join("meminfo"),
            "MemTotal: 1000 kB\nBuffers: 10 kB\nCached: 200 kB\nSReclaimable: 30 kB\nMemAvailable: 400 kB\n",
        );
        assert_eq!(memory_cache(root.path()), Some(240 * 1024));
        // Without the Buffers and SReclaimable lines, Cached stands alone.
        write(
            &root.path().join("meminfo"),
            "MemTotal: 1000 kB\nCached: 200 kB\n",
        );
        assert_eq!(memory_cache(root.path()), Some(200 * 1024));
        // A file without a Cached line says nothing, rather than zero.
        write(&root.path().join("meminfo"), "MemTotal: 1000 kB\n");
        assert_eq!(memory_cache(root.path()), None);
        assert_eq!(memory_cache(&root.path().join("missing")), None);
    }

    #[test]
    fn disk_busy_and_wait_come_from_the_time_counters() {
        let ticks = |busy, waited, done| DiskTicks { busy, waited, done };
        let before = vec![
            ("sda".to_string(), ticks(1_000, 4_000, 100)),
            ("sdb".to_string(), ticks(500, 500, 10)),
        ];
        let now = vec![
            // 2 s busy in a 10 s stretch; 50 more I/Os that waited 400 ms in all.
            ("sda".to_string(), ticks(3_000, 4_400, 150)),
            // Nothing finished: wait is 0, not a division by zero.
            ("sdb".to_string(), ticks(500, 500, 10)),
            // New since the last reading: left out.
            ("sdc".to_string(), ticks(9, 9, 9)),
        ];
        let found = disk_load(&before, &now, 10_000);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0], ("sda".to_string(), 20.0, 8.0));
        assert_eq!(found[1], ("sdb".to_string(), 0.0, 0.0));
        // Busy time cannot be more than the stretch, and a counter that went
        // backwards counts as nothing.
        let long = vec![("sda".to_string(), ticks(1_000_000, 0, 0))];
        assert_eq!(disk_load(&before, &long, 10_000)[0].1, 100.0);
        let back = vec![("sda".to_string(), ticks(1, 1, 1))];
        assert_eq!(
            disk_load(&before, &back, 10_000)[0],
            ("sda".to_string(), 0.0, 0.0)
        );
    }

    #[test]
    fn proc_files_are_read() {
        let root = tempfile::tempdir().unwrap();
        let proc_dir = root.path();
        write(
            &proc_dir.join("stat"),
            "cpu  100 0 100 700 100 0 0 0 0 0\ncpu0 1 2 3 4\ncpu1 1 2 3 4\nintr 5\n",
        );
        write(
            &proc_dir.join("meminfo"),
            "MemTotal:  1000 kB\nMemFree: 100 kB\nMemAvailable:  400 kB\n",
        );
        write(&proc_dir.join("loadavg"), "0.50 1.25 2.00 1/200 300\n");
        write(&proc_dir.join("uptime"), "12345.67 999.0\n");
        let ticks = cpu_ticks(proc_dir).unwrap();
        assert_eq!(
            ticks,
            CpuTicks {
                busy: 200,
                total: 1000
            }
        );
        assert_eq!(cores(proc_dir), 2);
        assert_eq!(memory(proc_dir), (600 * 1024, 1000 * 1024));
        assert_eq!(load(proc_dir), [0.5, 1.25, 2.0]);
        assert_eq!(uptime(proc_dir), 12345);
        let later = CpuTicks {
            busy: 250,
            total: 1100,
        };
        assert!((cpu_percent(ticks, later) - 50.0).abs() < 0.01);
        assert_eq!(cpu_percent(later, later), 0.0);
        // Missing files read as nothing, never a failure.
        let empty = tempfile::tempdir().unwrap();
        assert_eq!(cpu_ticks(empty.path()), None);
        assert_eq!(memory(empty.path()), (0, 0));
    }

    #[test]
    fn swap_is_read_from_meminfo() {
        let dir = tempfile::tempdir().unwrap();
        write(
            &dir.path().join("meminfo"),
            "MemTotal: 100 kB\nSwapTotal:  2048 kB\nSwapFree:  512 kB\n",
        );
        assert_eq!(swap(dir.path()), (1536 * 1024, 2048 * 1024));
        // No swap at all.
        write(
            &dir.path().join("meminfo"),
            "MemTotal: 100 kB\nSwapTotal: 0 kB\nSwapFree: 0 kB\n",
        );
        assert_eq!(swap(dir.path()), (0, 0));
    }

    #[test]
    fn network_counters_skip_the_loopback_and_virtual_interfaces() {
        let dir = tempfile::tempdir().unwrap();
        write(
            &dir.path().join("net/dev"),
            "Inter-|   Receive                                                |  Transmit
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed
    lo: 999 1 0 0 0 0 0 0 999 1 0 0 0 0 0 0
  eth0: 1000 10 0 0 0 0 0 0 500 5 0 0 0 0 0 0
vethab12: 5 1 0 0 0 0 0 0 5 1 0 0 0 0 0 0
docker0: 7 1 0 0 0 0 0 0 7 1 0 0 0 0 0 0
",
        );
        assert_eq!(
            network_counters(dir.path()),
            vec![("eth0".to_string(), 1000, 500)]
        );
    }

    #[test]
    fn disk_counters_count_whole_disks_only() {
        let proc = tempfile::tempdir().unwrap();
        let sys = tempfile::tempdir().unwrap();
        write(
            &proc.path().join("diskstats"),
            "   8  0 sda 1 0 100 1 1 0 200 1 0 1 1
   8  1 sda1 1 0 90 1 1 0 190 1 0 1 1
   7  0 loop0 1 0 5 1 1 0 5 1 0 1 1
an odd line
 259  0 nvme0n1 1 0 10 1 1 0 20 1 0 1 1
",
        );
        for disk in ["sda", "loop0", "nvme0n1"] {
            std::fs::create_dir_all(sys.path().join("block").join(disk)).unwrap();
        }
        assert_eq!(
            disk_counters(proc.path(), sys.path()),
            vec![
                ("sda".to_string(), 100 * 512, 200 * 512),
                ("nvme0n1".to_string(), 10 * 512, 20 * 512),
            ]
        );
    }

    #[test]
    fn speeds_are_what_changed_over_the_seconds_between_readings() {
        let before = vec![("eth0".to_string(), 1000, 500), ("gone".to_string(), 1, 1)];
        let now = vec![("eth0".to_string(), 3000, 600), ("new".to_string(), 9, 9)];
        // Only a name in both; 2000 more received and 100 more sent in 10 s.
        assert_eq!(
            rates(&before, &now, 10_000),
            vec![("eth0".to_string(), 200, 10)]
        );
        // A counter that went backwards is no traffic, not a huge number.
        let reset = vec![("eth0".to_string(), 5, 5)];
        assert_eq!(
            rates(&before, &reset, 10_000),
            vec![("eth0".to_string(), 0, 0)]
        );
    }

    #[test]
    fn the_second_reading_carries_speeds_and_the_first_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let settings = test_settings(dir.path());
        write(
            &dir.path().join("proc/net/dev"),
            "h\nh\n eth0: 1000 1 0 0 0 0 0 0 100 1 0 0 0 0 0 0\n",
        );
        let mut before = Before::default();
        let first = read(&settings, &mut before, 100);
        assert!(first.network.is_empty());
        write(
            &dir.path().join("proc/net/dev"),
            "h\nh\n eth0: 2000 1 0 0 0 0 0 0 300 1 0 0 0 0 0 0\n",
        );
        let second = read(&settings, &mut before, 110);
        assert_eq!(second.network.len(), 1);
        assert_eq!(
            (second.network[0].receive, second.network[0].send),
            (100, 20)
        );
    }

    #[test]
    fn each_core_has_its_own_share_from_the_second_reading() {
        let dir = tempfile::tempdir().unwrap();
        let proc_dir = dir.path();
        // user nice system idle: core 0 busy 50 of 100 ticks, core 1 busy 0.
        write(
            &proc_dir.join("stat"),
            "cpu  100 0 0 300 0 0 0 0\ncpu0 50 0 0 50 0 0 0 0\ncpu1 50 0 0 250 0 0 0 0\nintr 1\n",
        );
        let first = core_ticks(proc_dir);
        assert_eq!(first.len(), 2, "cpu and intr lines are not cores");
        write(
            &proc_dir.join("stat"),
            "cpu  150 0 0 400 0 0 0 0\ncpu0 100 0 0 100 0 0 0 0\ncpu1 50 0 0 350 0 0 0 0\nintr 2\n",
        );
        let second = core_ticks(proc_dir);
        let shares: Vec<f32> = first
            .iter()
            .zip(&second)
            .map(|(was, now)| cpu_percent(*was, *now))
            .collect();
        assert!((shares[0] - 50.0).abs() < 0.01, "{shares:?}");
        assert!(shares[1].abs() < 0.01, "{shares:?}");
    }

    #[test]
    fn fans_and_batteries_are_read_and_mains_adapters_are_not_batteries() {
        let root = tempfile::tempdir().unwrap();
        let sys = root.path();
        write(&sys.join("class/hwmon/hwmon0/name"), "nct6798\n");
        write(&sys.join("class/hwmon/hwmon0/fan1_input"), "1200\n");
        write(&sys.join("class/hwmon/hwmon0/fan2_input"), "0\n");
        write(&sys.join("class/hwmon/hwmon0/fan2_label"), "Rear\n");
        write(&sys.join("class/hwmon/hwmon0/fan3_input"), "999999999\n");
        let found = fans(sys);
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!((found[0].name.as_str(), found[0].rpm), ("nct6798 1", 1200));
        assert_eq!((found[1].name.as_str(), found[1].rpm), ("nct6798 Rear", 0));
        write(&sys.join("class/power_supply/AC/type"), "Mains\n");
        write(&sys.join("class/power_supply/BAT0/type"), "Battery\n");
        write(&sys.join("class/power_supply/BAT0/capacity"), "81\n");
        write(&sys.join("class/power_supply/BAT0/status"), "Discharging\n");
        let found = batteries(sys);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].name, "BAT0");
        assert!((found[0].percent - 81.0).abs() < 0.01);
        assert_eq!(found[0].state, "Discharging");
    }

    #[test]
    fn zfs_pools_and_btrfs_filesystems_are_read_from_files() {
        let root = tempfile::tempdir().unwrap();
        let (proc, sys) = (root.path().join("proc"), root.path().join("sys"));
        write(&proc.join("spl/kstat/zfs/tank/state"), "ONLINE\n");
        write(&proc.join("spl/kstat/zfs/backup/state"), "degraded\n");
        write(&proc.join("spl/kstat/zfs/arcstats"), "not a pool\n");
        write(&sys.join("fs/btrfs/features/x"), "not a filesystem\n");
        write(
            &proc.join("mdstat"),
            "Personalities : [raid1]\nmd0 : active raid1 sdb1[1] sda1[0]\n      976630464 blocks super 1.2 [2/2] [UU]\n      bitmap: 0/8 pages\n\nmd1 : active raid1 sdd1[1](F) sdc1[0]\n      1000 blocks super 1.2 [2/1] [U_]\n\nunused devices: <none>\n",
        );
        let fs = sys.join("fs/btrfs/0a1b2c3d-0000");
        write(&fs.join("label"), "\n");
        write(&fs.join("allocation/data/bytes_used"), "500\n");
        write(&fs.join("allocation/data/total_bytes"), "1000\n");
        write(&fs.join("devinfo/1/missing"), "0\n");
        write(
            &fs.join("devinfo/1/error_stats"),
            "write_errs 0\nread_errs 2\nflush_errs 0\ncorruption_errs 1\n",
        );
        let found = pools(&proc, &sys);
        let names: Vec<_> = found
            .iter()
            .map(|p| (p.name.as_str(), p.kind.as_str(), p.health.as_str()))
            .collect();
        assert_eq!(
            names,
            [
                ("backup", "zfs", "DEGRADED"),
                ("tank", "zfs", "ONLINE"),
                ("md0", "md", "ONLINE"),
                ("md1", "md", "DEGRADED"),
                ("0a1b2c3d", "btrfs", "ERRORS")
            ]
        );
        assert_eq!(found[2].total, 976_630_464 * 1024);
        assert_eq!(
            (found[4].used, found[4].total, found[4].errors),
            (500, 1000, 3)
        );
        // A device that is gone means degraded, whatever else.
        write(&fs.join("devinfo/2/missing"), "1\n");
        assert_eq!(pools(&proc, &sys)[4].health, "DEGRADED");
    }

    #[test]
    fn temperatures_come_from_hwmon_and_thermal_zones() {
        let root = tempfile::tempdir().unwrap();
        let sys = root.path();
        write(&sys.join("class/hwmon/hwmon0/name"), "coretemp\n");
        write(&sys.join("class/hwmon/hwmon0/temp1_input"), "45000\n");
        write(
            &sys.join("class/hwmon/hwmon0/temp1_label"),
            "Package id 0\n",
        );
        write(&sys.join("class/hwmon/hwmon0/temp2_input"), "999999999\n");
        write(
            &sys.join("class/thermal/thermal_zone0/type"),
            "cpu-thermal\n",
        );
        write(&sys.join("class/thermal/thermal_zone0/temp"), "62500\n");
        let found = temperatures(sys);
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(found[0].name, "coretemp Package id 0");
        assert!((found[0].celsius - 45.0).abs() < 0.01);
        assert_eq!(found[1].name, "cpu-thermal");
        assert!((found[1].celsius - 62.5).abs() < 0.01);
    }

    #[test]
    fn each_folder_under_disks_is_a_disk() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("system")).unwrap();
        let found = disks(root.path(), "");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "system");
        assert!(found[0].total > 0 && found[0].used <= found[0].total);
    }

    #[test]
    fn other_disks_seen_inside_a_folder_are_listed_once_by_their_place() {
        let root = tempfile::tempdir().unwrap();
        for name in ["backup", "system"] {
            std::fs::create_dir(root.path().join(name)).unwrap();
        }
        let at = root.path().to_str().unwrap();
        let mountinfo = [
            ("/system", "ext4", "/dev/sda2"),
            ("/backup", "xfs", "/dev/sdd1"),
            // The same disk as a folder's, and one mounted twice.
            ("/system/mnt/backup", "xfs", "/dev/sdd1"),
            ("/system/srv/films/new", "btrfs", "/dev/sdb1"),
            ("/system/mnt/my\\040films", "btrfs", "/dev/sdb1"),
            ("/system/var/lib/containers", "ext4", "/dev/sda2"),
            // Not the machine's own storage.
            ("/system/boot/efi", "vfat", "/dev/sda1"),
            ("/system/snap/core/1", "squashfs", "/dev/loop3"),
            ("/system/mnt/nas", "nfs4", "nas.example.com:/films"),
            ("/system/run", "tmpfs", "tmpfs"),
            ("/system/tank", "zfs", "tank"),
        ]
        .map(|(place, kind, source)| {
            format!("36 35 98:0 / {at}{place} rw,relatime shared:1 - {kind} {source} rw\n")
        })
        .concat()
            + "36 35 98:0 / /elsewhere rw - ext4 /dev/sde1 rw\nnot a mount\n";
        let names: Vec<String> = disk_places(root.path(), &mountinfo)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert_eq!(names, ["backup", "system", "/mnt/my films"]);
        assert_eq!(disk_places(root.path(), "").len(), 2);
    }

    /// The system folder is no mount but holds a few files.
    #[test]
    fn the_system_disk_is_asked_through_one_of_its_files() {
        let root = tempfile::tempdir().unwrap();
        for name in ["films", "system"] {
            std::fs::create_dir(root.path().join(name)).unwrap();
        }
        let at = root.path().to_str().unwrap();
        let mountinfo = ["/system/etc/machine-id", "/system/etc/passwd"]
            .map(|place| format!("36 35 98:0 / {at}{place} ro,relatime - btrfs /dev/vda3 rw\n"))
            .concat()
            + &format!("36 35 98:0 / {at}/films ro,relatime - ext4 /dev/sdb1 rw\n");
        assert_eq!(
            disk_places(root.path(), &mountinfo),
            [
                ("films".to_string(), root.path().join("films")),
                (
                    "system".to_string(),
                    root.path().join("system/etc/machine-id")
                ),
            ]
        );
        assert!(!old_file(root.path(), &mountinfo));
        // A ZFS root, with the machine id in memory only.
        let zfs = [
            ("machine-id", "tmpfs", "tmpfs"),
            ("passwd", "zfs", "rpool/ROOT/debian"),
        ]
        .map(|(file, kind, source)| {
            format!("36 35 98:0 / {at}/system/etc/{file} ro,relatime - {kind} {source} rw\n")
        })
        .concat();
        assert_eq!(
            disk_places(root.path(), &zfs)[1].1,
            root.path().join("system/etc/passwd")
        );
    }

    #[test]
    fn an_older_file_is_noticed() {
        let disks = Path::new("/disks");
        let line = |place: &str, how: &str| {
            format!("36 35 98:0 / {place} {how},relatime shared:1 - ext4 /dev/sda1 rw\n")
        };
        let other = line("/data", "rw") + &line("/disksx", "rw");
        let old = line("/disks/system", "ro") + &line("/disks/films", "ro") + &other;
        assert!(old_file(disks, &old));
        let new = line("/disks/system/etc/passwd", "ro") + &line("/disks/films", "ro") + &other;
        assert!(!old_file(disks, &new));
        assert!(old_file(disks, &(new + &line("/disks/system/a", "rw"))));
        // A NAS with lines for its own disks and none for the system.
        assert!(!old_file(disks, &(line("/disks/tank", "ro") + &other)));
        assert!(!old_file(disks, ""));
    }
}

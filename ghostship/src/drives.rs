//! Drive health from SMART (step 49d-3).
//!
//! Reading SMART needs raw access to the disks, which needs root. Ghostship
//! stays unprivileged: a small timer on the host runs `smartctl -j -a` on
//! each drive as root and writes one file,
//! `{"at": <seconds>, "drives": [<each smartctl answer>]}` (see
//! docs/GHOSTSHIP.md). Ghostship only reads that file, the way it reads the
//! SSH count (`hostwatch.rs`): never through a symlink, only a regular file,
//! at most [`MAX_FILE_BYTES`], and only while it is fresh.
//!
//! Only the fields that say how a drive is doing are kept, and its attribute
//! table (an ATA drive's SMART attributes, an NVMe drive's health log, a SCSI
//! drive's error counters) with the caps in `ghostship_proto`. Never the serial number: it identifies the
//! drive and so its owner.
//!
//! smartctl needs root to read a drive, so the timer on the host runs it and
//! writes this file; Ghostship itself stays unprivileged. The attribute
//! table is in the same answer, so the timer's script needs no change.

use std::path::Path;

use ghostship_proto::drives::{DrivesRead, FileState, MAX_DRIVES, Status, status, tells};
use ghostship_proto::{Attribute, Drive, MAX_ATTRIBUTES, MAX_ATTRIBUTES_TOTAL, Stats};
use rustix::fs::{Mode, OFlags};
use serde_json::Value;

/// The file is at most this big ([`MAX_DRIVES`] drives' full answers fit).
pub const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;
/// Past this many drives their own readings need more of the message, so
/// fewer rows of attribute tables go along.
const MANY_DRIVES: usize = 32;
const ATTRIBUTES_OF_MANY: usize = 200;
/// How long the same drives' whole tables are sent, when they go in turns.
/// Bottleship keeps one table a drive an hour, so every drive has its turn
/// well within one.
const TURN_SECONDS: i64 = 60;
/// The host's timer runs hourly; an older file is not believed.
const FRESH_SECONDS: i64 = 3 * 60 * 60;
/// How far ahead of this clock a time in the file may be.
const AHEAD_SECONDS: i64 = 300;
/// Longest device or model name kept.
const MAX_NAME: usize = 100;

/// What the host's file says now.
#[derive(Debug, PartialEq)]
pub struct Found {
    pub read: DrivesRead,
    pub drives: Vec<Drive>,
}

impl Found {
    /// No drives, and why.
    fn nothing(state: FileState) -> Self {
        Self {
            read: DrivesRead { state, left_out: 0 },
            drives: Vec::new(),
        }
    }
}

/// The drives in the host's file, or how it failed. Never an error: drive
/// health is a nice extra.
pub fn read(path: &Path, now: i64) -> Found {
    if let Some(contents) = read_file(path) {
        return parse(&contents, now);
    }
    // Not there, or there and not to be read (a symlink, a folder, too big,
    // not allowed)?
    let missing = std::fs::symlink_metadata(path)
        .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound);
    Found::nothing(if missing {
        FileState::Missing
    } else {
        FileState::Unreadable
    })
}

pub(crate) fn read_file(path: &Path) -> Option<Vec<u8>> {
    let parent = path.parent()?;
    let name = std::ffi::CString::new(path.file_name()?.as_encoded_bytes()).ok()?;
    let dir = rustix::fs::open(
        parent,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .ok()?;
    let fd = crate::inventory::open_in(&dir, &name, false)?;
    crate::inventory::read_at_most(fd, MAX_FILE_BYTES)
}

/// Reads the host's file. Public for tests.
pub fn parse(contents: &[u8], now: i64) -> Found {
    if contents.len() as u64 > MAX_FILE_BYTES {
        return Found::nothing(FileState::Unreadable);
    }
    let Ok(file) = serde_json::from_slice::<Value>(contents) else {
        return Found::nothing(FileState::Unreadable);
    };
    let (Some(at), Some(answers)) = (
        file.get("at").and_then(Value::as_i64),
        file.get("drives").and_then(Value::as_array),
    ) else {
        return Found::nothing(FileState::Unreadable);
    };
    if at > now.saturating_add(AHEAD_SECONDS) {
        return Found::nothing(FileState::Unreadable);
    }
    if at < now.saturating_sub(FRESH_SECONDS) {
        return Found::nothing(FileState::Stale);
    }
    let mut drives: Vec<Drive> = answers
        .iter()
        .filter_map(|answer| {
            let mut drive = one(answer)?;
            // smartctl's own time of reading, which is older than the file's
            // for a drive that slept.
            let read = answer
                .pointer("/local_time/time_t")
                .and_then(Value::as_i64)
                .filter(|read| (1..=now.saturating_add(AHEAD_SECONDS)).contains(read))
                .unwrap_or(at);
            drive.age = Some(u64::try_from(now.saturating_sub(read)).unwrap_or(0));
            Some(drive)
        })
        .collect();
    let left_out = drives.len().saturating_sub(MAX_DRIVES);
    drives.truncate(MAX_DRIVES);
    share_tables(&mut drives, now);
    Found {
        read: DrivesRead {
            state: FileState::Read,
            left_out: u32::try_from(left_out).unwrap_or(u32::MAX),
        },
        drives,
    }
}

/// A report holds only so many rows of attribute tables. When all of them
/// together are more, the drives send their whole tables in turns, and every
/// other drive only the rows that say it is failing or one to watch, so no
/// reading ever makes a drive look better than it is.
fn share_tables(drives: &mut [Drive], now: i64) {
    let most = if drives.len() > MANY_DRIVES {
        ATTRIBUTES_OF_MANY
    } else {
        MAX_ATTRIBUTES_TOTAL
    };
    let all: usize = drives.iter().map(|drive| drive.attributes.len()).sum();
    if all <= most {
        return;
    }
    // Room for one whole table is always left.
    let mut room = most - MAX_ATTRIBUTES;
    let telling: Vec<Vec<Attribute>> = drives
        .iter()
        .map(|drive| {
            let mut rows: Vec<Attribute> = drive
                .attributes
                .iter()
                .filter(|row| tells(row))
                .cloned()
                .collect();
            rows.sort_by_key(|row| status(row) != Status::Failed);
            rows.truncate(room);
            room -= rows.len();
            rows
        })
        .collect();
    let whole = room + MAX_ATTRIBUTES;
    let (mut turn, mut used) = (0_i64, 0);
    let turns: Vec<i64> = drives
        .iter()
        .map(|drive| {
            if used + drive.attributes.len() > whole {
                turn += 1;
                used = 0;
            }
            used += drive.attributes.len();
            turn
        })
        .collect();
    let now_in_turn = now.div_euclid(TURN_SECONDS).rem_euclid(turn + 1);
    for ((drive, rows), its_turn) in drives.iter_mut().zip(telling).zip(turns) {
        if its_turn != now_in_turn {
            keep_rows(drive, rows);
        }
    }
}

fn keep_rows(drive: &mut Drive, rows: Vec<Attribute>) {
    drive.partial = rows.len() < drive.attributes.len();
    drive.attributes = rows;
}

/// Cuts a reading that is too big for one message (`most` bytes) until it
/// fits: attribute tables first, then the last drives. Left as it is, it
/// could not be sent at all, and the link would end.
pub fn fit(stats: &mut Stats, most: usize) {
    let too_big =
        |stats: &Stats| serde_json::to_vec(stats).is_ok_and(|written| written.len() > most);
    while too_big(stats) {
        if let Some(drive) = stats
            .drives
            .iter_mut()
            .rev()
            .find(|drive| !drive.attributes.iter().all(tells))
        {
            let rows = drive
                .attributes
                .iter()
                .filter(|row| tells(row))
                .cloned()
                .collect();
            keep_rows(drive, rows);
        } else if stats.drives.pop().is_some() {
            if let Some(read) = &mut stats.drives_read {
                read.left_out = read.left_out.saturating_add(1);
            }
        } else {
            return;
        }
    }
}

/// eMMC and SD flash (the little storage on a Pi or a board), from the files
/// the kernel keeps for it: no SMART, but eMMC says how much of its life is
/// used (`life_time`, in tenths) and how near its end it is (`pre_eol_info`).
/// Nothing is run and no root is needed.
pub fn emmc(sys_dir: &Path) -> Vec<Drive> {
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir(sys_dir.join("block")) else {
        return found;
    };
    let mut names: Vec<String> = entries
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.starts_with("mmcblk") && !name.contains("boot") && !name.contains('p'))
        .collect();
    names.sort();
    for name in names {
        let device = sys_dir.join("block").join(&name).join("device");
        let read = |file: &str| {
            std::fs::read_to_string(device.join(file))
                .map(|t| t.trim().to_string())
                .ok()
        };
        // "0x01 0x01": the life used of two kinds of cell, each in tenths
        // (0x01 is 0 to 10 %, 0x0b is over 100 %). Nothing here means an SD
        // card, which says nothing about itself.
        let life = read("life_time").and_then(|text| {
            text.split_whitespace()
                .filter_map(|word| u8::from_str_radix(word.trim_start_matches("0x"), 16).ok())
                .max()
        });
        let end_of_life = read("pre_eol_info")
            .and_then(|text| u8::from_str_radix(text.trim_start_matches("0x"), 16).ok());
        let Some(life) = life else {
            continue;
        };
        found.push(Drive {
            device: format!("/dev/{name}"),
            model: read("name")
                .map(|model| {
                    model
                        .chars()
                        .filter(|c| !c.is_control())
                        .take(MAX_NAME)
                        .collect()
                })
                .unwrap_or_default(),
            // 0x01 is 0 to 10 % used: shown as the top of that tenth.
            wear_percent: Some(life.saturating_mul(10).min(110)),
            // 0x02 is "warning" and 0x03 "urgent": the card says it is nearly spent.
            critical_warning: end_of_life.filter(|eol| *eol >= 2).map(|_| 1),
            ..Drive::default()
        });
    }
    found.truncate(MAX_DRIVES);
    found
}

fn text(value: Option<&Value>) -> Option<String> {
    let text: String = value?
        .as_str()?
        .chars()
        .filter(|character| !character.is_control())
        .take(MAX_NAME)
        .collect();
    let text = text.trim().to_string();
    (!text.is_empty()).then_some(text)
}

fn number(value: Option<&Value>) -> Option<u64> {
    value?.as_u64()
}

/// The NVMe health log's numbers kept, in the order shown. The spare
/// threshold rides on the spare itself.
const NVME_LOG: [&str; 15] = [
    "critical_warning",
    "temperature",
    "available_spare",
    "percentage_used",
    "data_units_read",
    "data_units_written",
    "host_reads",
    "host_writes",
    "controller_busy_time",
    "power_cycles",
    "power_on_hours",
    "unsafe_shutdowns",
    "media_errors",
    "num_err_log_entries",
    "warning_temp_time",
];

/// The counters of a SCSI drive's log kept for each kind of work: smartctl's
/// key and what it is called here. Only the uncorrected errors are judged.
const SCSI_COUNTERS: [(&str, &str); 6] = [
    ("total_uncorrected_errors", "uncorrected"),
    ("total_errors_corrected", "corrected"),
    ("errors_corrected_by_eccfast", "corrected_fast"),
    ("errors_corrected_by_eccdelayed", "corrected_delayed"),
    ("errors_corrected_by_rereads_rewrites", "corrected_retries"),
    ("correction_algorithm_invocations", "correction_runs"),
];

/// A SCSI or SAS drive's counters: the sectors that went bad since it was
/// made (its grown defect list), how worn it is (flash), and the errors it
/// met reading, writing and verifying.
fn scsi_counters(answer: &Value) -> Vec<Attribute> {
    let row = |name: String, raw: u64| Attribute {
        name,
        raw,
        ..Attribute::default()
    };
    let mut found = Vec::new();
    if let Some(count) = number(answer.get("scsi_grown_defect_list")) {
        found.push(row("grown_defects".into(), count));
    }
    if let Some(worn) = number(answer.get(SCSI_WORN)) {
        found.push(row("percentage_used".into(), worn));
    }
    for work in ["read", "write", "verify"] {
        let Some(log) = answer
            .get("scsi_error_counter_log")
            .and_then(|log| log.get(work))
        else {
            continue;
        };
        for (key, name) in SCSI_COUNTERS {
            if let Some(count) = number(log.get(key)) {
                found.push(row(format!("{work}_{name}"), count));
            }
        }
        // Written as text, "4631.206", in units of 10^9 bytes.
        if let Some(gigabytes) = log
            .get("gigabytes_processed")
            .and_then(Value::as_str)
            .and_then(|text| text.split('.').next()?.trim().parse().ok())
        {
            found.push(row(format!("{work}_gigabytes"), gigabytes));
        }
    }
    found
}

/// How much of its rated life a SAS flash drive has used, in percent.
const SCSI_WORN: &str = "scsi_percentage_used_endurance_indicator";

/// The attribute table: an ATA drive's rows, an NVMe drive's log, or a SCSI
/// drive's counters.
fn attributes(answer: &Value) -> Vec<Attribute> {
    let mut found = Vec::new();
    if let Some(rows) = answer
        .pointer("/ata_smart_attributes/table")
        .and_then(Value::as_array)
    {
        for row in rows {
            let (Some(id), Some(name)) = (
                number(row.get("id")).and_then(|id| u32::try_from(id).ok()),
                text(row.get("name")),
            ) else {
                continue;
            };
            let word =
                |value: Option<&Value>| number(value).map(|n| u32::try_from(n).unwrap_or(u32::MAX));
            found.push(Attribute {
                id,
                name,
                value: word(row.get("value")),
                worst: word(row.get("worst")),
                threshold: word(row.get("thresh")),
                raw: number(row.pointer("/raw/value")).unwrap_or(0),
                raw_text: text(row.pointer("/raw/string")).filter(|shown| {
                    number(row.pointer("/raw/value"))
                        .map(|n| n.to_string())
                        .as_ref()
                        != Some(shown)
                }),
                failed: row
                    .get("when_failed")
                    .and_then(Value::as_str)
                    .is_some_and(|when| !when.is_empty() && when != "-"),
            });
        }
    } else if let Some(log) = answer.get("nvme_smart_health_information_log") {
        for key in NVME_LOG {
            let Some(raw) = number(log.get(key)) else {
                continue;
            };
            found.push(Attribute {
                id: 0,
                name: key.to_string(),
                value: None,
                worst: None,
                threshold: (key == "available_spare")
                    .then(|| number(log.get("available_spare_threshold")))
                    .flatten()
                    .map(|n| u32::try_from(n).unwrap_or(u32::MAX)),
                raw,
                raw_text: None,
                failed: false,
            });
        }
    } else {
        found = scsi_counters(answer);
    }
    found.truncate(MAX_ATTRIBUTES);
    found
}

fn small(value: Option<&Value>) -> Option<u8> {
    number(value).map(|value| u8::try_from(value).unwrap_or(u8::MAX))
}

/// One drive from one `smartctl -j -a` answer.
fn one(answer: &Value) -> Option<Drive> {
    let device = text(answer.pointer("/device/name"))?;
    let model = text(answer.get("model_name"))
        .or_else(|| text(answer.get("scsi_model_name")))
        .or_else(|| text(answer.get("model_family")))
        .unwrap_or_default();
    let attribute = |id: u64| -> Option<u64> {
        answer
            .pointer("/ata_smart_attributes/table")?
            .as_array()?
            .iter()
            .find(|row| row.get("id").and_then(Value::as_u64) == Some(id))
            .and_then(|row| number(row.pointer("/raw/value")))
    };
    let nvme = answer.get("nvme_smart_health_information_log");
    // smartctl's own figure first. Some SAS drives (SPC-5) leave it out and
    // give the SCSI environmental report instead (`temperature_1`), as
    // Scrutiny 0.11 reads it. A figure that is there but silly is not
    // replaced by the other.
    let temperature = answer
        .pointer("/temperature/current")
        .and_then(Value::as_f64)
        .or_else(|| {
            answer
                .pointer("/scsi_environmental_reports/temperature_1/current")
                .and_then(Value::as_f64)
        })
        .filter(|celsius| (-50.0..=200.0).contains(celsius))
        .map(|celsius| celsius as f32);
    let sas = text(answer.pointer("/scsi_transport_protocol/name"))
        .is_some_and(|name| name.starts_with("SAS"));
    Some(Drive {
        firmware: ["firmware_version", "scsi_revision", "revision"]
            .iter()
            .find_map(|key| text(answer.get(*key))),
        rotation: number(answer.get("rotation_rate")).and_then(|turns| u32::try_from(turns).ok()),
        form_factor: text(answer.pointer("/form_factor/name")),
        protocol: if sas {
            Some("SAS".to_string())
        } else {
            text(answer.pointer("/device/protocol"))
        },
        link: text(answer.pointer("/interface_speed/current/string")),
        link_most: text(answer.pointer("/interface_speed/max/string")),
        // Both are the caller's: the file's time, and the other drives.
        age: None,
        partial: false,
        attributes: attributes(answer),
        device,
        model,
        passed: answer
            .pointer("/smart_status/passed")
            .and_then(Value::as_bool),
        temperature,
        power_on_hours: number(answer.pointer("/power_on_time/hours")),
        capacity_bytes: number(answer.pointer("/user_capacity/bytes")),
        reallocated: attribute(5),
        pending: attribute(197),
        uncorrectable: attribute(198),
        critical_warning: nvme.and_then(|log| small(log.get("critical_warning"))),
        wear_percent: nvme
            .and_then(|log| small(log.get("percentage_used")))
            .or_else(|| small(answer.get(SCSI_WORN))),
        available_spare: nvme.and_then(|log| small(log.get("available_spare"))),
        media_errors: nvme.and_then(|log| number(log.get("media_errors"))),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn emmc_reports_its_wear_and_a_card_that_says_nothing_is_left_out() {
        let root = tempfile::tempdir().unwrap();
        let write = |path: &str, text: &str| {
            let path = root.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write("block/mmcblk0/device/life_time", "0x02 0x01\n");
        write("block/mmcblk0/device/pre_eol_info", "0x03\n");
        write("block/mmcblk0/device/name", "DG4064\n");
        write("block/mmcblk0boot0/device/life_time", "0x01 0x01\n");
        write("block/mmcblk0p1/device/life_time", "0x01 0x01\n");
        write("block/mmcblk1/device/name", "SD card\n");
        let found = emmc(root.path());
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].device, "/dev/mmcblk0");
        assert_eq!(found[0].model, "DG4064");
        assert_eq!(found[0].wear_percent, Some(20));
        assert_eq!(found[0].critical_warning, Some(1));
    }

    /// Cut from `smartctl -j -a /dev/sda` (smartmontools 7.4, an ATA disk),
    /// keeping the fields Ghostship reads and a few it must ignore.
    const ATA: &str = r#"{
        "json_format_version": [1, 0],
        "device": {"name": "/dev/sda", "info_name": "/dev/sda [SAT]", "type": "sat", "protocol": "ATA"},
        "model_family": "Western Digital Red",
        "model_name": "WDC WD40EFRX-68N32N0",
        "serial_number": "WD-WCC7K0123456",
        "user_capacity": {"blocks": 7814037168, "bytes": 4000787030016},
        "smart_status": {"passed": true},
        "ata_smart_attributes": {"revision": 16, "table": [
            {"id": 5, "name": "Reallocated_Sector_Ct", "value": 200, "raw": {"value": 3, "string": "3"}},
            {"id": 188, "name": "Command_Timeout", "value": 100, "raw": {"value": 4295032833, "string": "1 1 1"}},
            {"id": 9, "name": "Power_On_Hours", "value": 52, "raw": {"value": 35120, "string": "35120"}},
            {"id": 197, "name": "Current_Pending_Sector", "value": 200, "raw": {"value": 0, "string": "0"}},
            {"id": 198, "name": "Offline_Uncorrectable", "value": 100, "raw": {"value": 0, "string": "0"}}
        ]},
        "power_on_time": {"hours": 35120},
        "temperature": {"current": 34}
    }"#;

    /// Cut from `smartctl -j -a /dev/nvme0` (an NVMe drive).
    const NVME: &str = r#"{
        "device": {"name": "/dev/nvme0", "info_name": "/dev/nvme0", "type": "nvme", "protocol": "NVMe"},
        "model_name": "Samsung SSD 980 PRO 1TB",
        "serial_number": "S5GXNX0R123456",
        "user_capacity": {"blocks": 1953525168, "bytes": 1000204886016},
        "smart_status": {"passed": true, "nvme": {"value": 0}},
        "nvme_smart_health_information_log": {
            "critical_warning": 0, "temperature": 41, "available_spare": 100,
            "available_spare_threshold": 10, "percentage_used": 7,
            "data_units_written": 41234567, "power_on_hours": 8123, "media_errors": 0
        },
        "power_on_time": {"hours": 8123},
        "temperature": {"current": 41}
    }"#;

    /// A SAS drive whose smartctl answer has no `temperature` object, only the
    /// SCSI environmental report (a cut of smartmontools 7.4 output).
    const SAS: &str = r#"{
        "device": {"name": "/dev/sdb", "type": "scsi", "protocol": "SCSI"},
        "product": "ST4000NM0035", "model_name": "SEAGATE ST4000NM0035",
        "user_capacity": {"blocks": 7814037168, "bytes": 4000787030016},
        "smart_status": {"passed": true},
        "scsi_environmental_reports": {
            "temperature_1": {"parameter_code": 0, "current": 38, "lifetime_max": 52},
            "relative_humidity_1": {"parameter_code": 256, "current": 21}
        }
    }"#;

    fn drives_in(contents: &[u8], now: i64) -> Vec<Drive> {
        parse(contents, now).drives
    }

    fn file(at: i64, drives: &[&str]) -> Vec<u8> {
        format!(r#"{{"at": {at}, "drives": [{}]}}"#, drives.join(",")).into_bytes()
    }

    #[test]
    fn a_sas_drive_without_a_temperature_uses_the_scsi_environmental_report() {
        let drives = drives_in(&file(1000, &[SAS]), 1000);
        assert_eq!(drives.len(), 1);
        assert_eq!(drives[0].temperature, Some(38.0));
        // A null temperature object counts as missing.
        let null = SAS.replace(
            r#""smart_status""#,
            r#""temperature": null, "smart_status""#,
        );
        assert_eq!(
            drives_in(&file(1000, &[&null]), 1000)[0].temperature,
            Some(38.0)
        );
        // smartctl's own figure wins when it is there, even next to a report.
        let both = SAS.replace(
            r#""smart_status""#,
            r#""temperature": {"current": 41}, "smart_status""#,
        );
        assert_eq!(
            drives_in(&file(1000, &[&both]), 1000)[0].temperature,
            Some(41.0)
        );
        // A silly figure is not swapped for the report, and neither is a report
        // that is silly or missing a value.
        let silly = SAS.replace(
            r#""smart_status""#,
            r#""temperature": {"current": 9000}, "smart_status""#,
        );
        assert_eq!(drives_in(&file(1000, &[&silly]), 1000)[0].temperature, None);
        let bad = SAS.replace(r#""current": 38"#, r#""current": 9000"#);
        assert_eq!(drives_in(&file(1000, &[&bad]), 1000)[0].temperature, None);
        let empty = SAS.replace(r#""current": 38, "#, "");
        assert_eq!(drives_in(&file(1000, &[&empty]), 1000)[0].temperature, None);
    }

    #[test]
    fn an_ata_disk_and_an_nvme_drive_are_read() {
        let drives = drives_in(&file(1000, &[ATA, NVME]), 1000);
        assert_eq!(drives.len(), 2);
        let disk = &drives[0];
        assert_eq!(disk.device, "/dev/sda");
        assert_eq!(disk.model, "WDC WD40EFRX-68N32N0");
        assert_eq!(disk.passed, Some(true));
        assert_eq!(disk.temperature, Some(34.0));
        assert_eq!(disk.power_on_hours, Some(35120));
        assert_eq!(disk.capacity_bytes, Some(4_000_787_030_016));
        assert_eq!(
            (disk.reallocated, disk.pending, disk.uncorrectable),
            (Some(3), Some(0), Some(0))
        );
        assert_eq!(disk.wear_percent, None);
        let flash = &drives[1];
        assert_eq!(flash.device, "/dev/nvme0");
        assert_eq!(flash.wear_percent, Some(7));
        assert_eq!(flash.available_spare, Some(100));
        assert_eq!(flash.critical_warning, Some(0));
        assert_eq!(flash.media_errors, Some(0));
        assert_eq!(flash.reallocated, None);
    }

    #[test]
    fn the_serial_number_is_never_kept() {
        let drives = drives_in(&file(1000, &[ATA, NVME]), 1000);
        let said = serde_json::to_string(&drives).unwrap();
        assert!(!said.contains("WD-WCC7K0123456"));
        assert!(!said.contains("S5GXNX0R123456"));
    }

    #[test]
    fn a_failing_drive_says_so() {
        let failing = ATA
            .replace(r#""passed": true"#, r#""passed": false"#)
            .replace(
                r#""value": 0, "string": "0"}},
            {"id": 198"#,
                r#""value": 12, "string": "12"}},
            {"id": 198"#,
            );
        let drives = drives_in(&file(1000, &[&failing]), 1000);
        assert_eq!(drives[0].passed, Some(false));
        assert_eq!(drives[0].pending, Some(12));
    }

    #[test]
    fn a_stale_or_odd_file_gives_nothing() {
        assert_eq!(
            parse(&file(1000, &[ATA]), 1000 + FRESH_SECONDS + 1),
            Found::nothing(FileState::Stale)
        );
        // Dated in the future: not a time to trust.
        assert_eq!(
            parse(&file(5000, &[ATA]), 1000),
            Found::nothing(FileState::Unreadable)
        );
        for odd in [
            &b""[..],
            b"not json",
            b"[]",
            br#"{"drives": []}"#,
            br#"{"at": "soon", "drives": []}"#,
            br#"{"at": 1000, "drives": "all"}"#,
        ] {
            assert_eq!(
                parse(odd, 1000),
                Found::nothing(FileState::Unreadable),
                "{}",
                String::from_utf8_lossy(odd)
            );
        }
        // A drive with wrong types keeps what it can; one with no device is
        // left out.
        let wrong = r#"{"device": {"name": "/dev/sdb"}, "model_name": 7, "temperature": {"current": "hot"}, "power_on_time": {"hours": -4}}"#;
        let drives = drives_in(&file(1000, &[wrong, r#"{"model_name": "x"}"#]), 1000);
        assert_eq!(drives.len(), 1);
        assert_eq!(drives[0].device, "/dev/sdb");
        assert_eq!(drives[0].model, "");
        assert_eq!(drives[0].temperature, None);
        assert_eq!(drives[0].power_on_hours, None);
    }

    #[test]
    fn a_huge_file_or_too_many_drives_are_cut() {
        let huge = vec![b' '; MAX_FILE_BYTES as usize + 1];
        assert_eq!(parse(&huge, 1000), Found::nothing(FileState::Unreadable));
        let many: Vec<&str> = std::iter::repeat_n(ATA, MAX_DRIVES + 5).collect();
        assert_eq!(drives_in(&file(1000, &many), 1000).len(), MAX_DRIVES);
        let silly = r#"{"device": {"name": "/dev/sdc"}, "nvme_smart_health_information_log": {"percentage_used": 9999}, "temperature": {"current": 9000}}"#;
        let drives = drives_in(&file(1000, &[silly]), 1000);
        assert_eq!(drives[0].wear_percent, Some(u8::MAX));
        assert_eq!(drives[0].temperature, None);
    }

    #[test]
    fn an_ata_drives_attribute_table_is_kept_with_its_threshold_and_failure() {
        let drives = drives_in(&file(1000, &[ATA, NVME]), 1000);
        let table = &drives[0].attributes;
        assert_eq!(table.len(), 5);
        // Packed counters are shown as smartctl writes them; a plain number is not repeated.
        assert_eq!(table[1].raw_text.as_deref(), Some("1 1 1"));
        assert_eq!(table[0].raw_text, None);
        assert_eq!(table[0].id, 5);
        assert_eq!(table[0].name, "Reallocated_Sector_Ct");
        assert_eq!((table[0].value, table[0].raw), (Some(200), 3));
        assert_eq!((table[0].worst, table[0].threshold), (None, None));
        assert!(table.iter().all(|row| !row.failed));
        let failed = r#"{"device": {"name": "/dev/sdb"}, "ata_smart_attributes": {"table": [
            {"id": 187, "name": "Reported_Uncorrect", "value": 90, "worst": 80, "thresh": 95,
             "when_failed": "now", "raw": {"value": 14}},
            {"id": 9, "name": "Power_On_Hours", "value": 50, "worst": 50, "thresh": 0,
             "when_failed": "", "raw": {"value": 40000}}]}}"#;
        let row = &drives_in(&file(1000, &[failed]), 1000)[0].attributes;
        assert_eq!(
            (row[0].value, row[0].worst, row[0].threshold, row[0].raw),
            (Some(90), Some(80), Some(95), 14)
        );
        assert!(row[0].failed);
        assert!(!row[1].failed);
    }

    #[test]
    fn an_nvme_drives_health_log_is_kept_and_the_spare_carries_its_threshold() {
        let flash = &drives_in(&file(1000, &[NVME]), 1000)[0].attributes;
        let find = |name: &str| flash.iter().find(|row| row.name == name).unwrap();
        assert_eq!(find("percentage_used").raw, 7);
        assert_eq!(find("available_spare").raw, 100);
        assert_eq!(find("available_spare").threshold, Some(10));
        assert!(
            flash
                .iter()
                .all(|row| row.name != "available_spare_threshold")
        );
        assert!(flash.iter().all(|row| row.id == 0 && !row.failed));
    }

    #[test]
    fn attributes_are_capped_per_drive_and_in_total() {
        let rows: Vec<String> = (1..=100)
            .map(|id| format!(r#"{{"id": {id}, "name": "A{id}", "raw": {{"value": {id}}}}}"#))
            .collect();
        let big = format!(
            r#"{{"device": {{"name": "/dev/sdx"}}, "ata_smart_attributes": {{"table": [{}]}}}}"#,
            rows.join(",")
        );
        assert_eq!(
            drives_in(&file(1000, &[&big]), 1000)[0].attributes.len(),
            MAX_ATTRIBUTES
        );
        let many: Vec<&str> = std::iter::repeat_n(big.as_str(), 10).collect();
        let total: usize = drives_in(&file(1000, &many), 1000)
            .iter()
            .map(|drive| drive.attributes.len())
            .sum();
        // Four whole tables, and what the other six say is wrong (two rows).
        assert_eq!(total, 4 * MAX_ATTRIBUTES + 6 * 2);
        assert!(total <= MAX_ATTRIBUTES_TOTAL);
    }

    #[test]
    fn the_file_is_never_read_through_a_symlink_or_as_a_folder() {
        let folder = tempfile::tempdir().unwrap();
        let real = folder.path().join("drives.json");
        std::fs::write(&real, file(1000, &[ATA])).unwrap();
        assert_eq!(read(&real, 1000).drives.len(), 1);
        assert_eq!(read(&real, 1000).read.state, FileState::Read);
        let link = folder.path().join("link.json");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let inner = folder.path().join("inner");
        std::fs::create_dir(&inner).unwrap();
        for odd in [&link, &inner] {
            assert_eq!(read(odd, 1000), Found::nothing(FileState::Unreadable));
        }
        // Not there at all, nor its folder.
        for gone in ["missing.json", "no-folder/drives.json"] {
            assert_eq!(
                read(&folder.path().join(gone), 1000),
                Found::nothing(FileState::Missing)
            );
        }
    }

    #[test]
    fn a_file_that_names_no_drives_is_read_and_not_in_trouble() {
        assert_eq!(
            parse(&file(1000, &[]), 1000),
            Found::nothing(FileState::Read)
        );
    }

    #[test]
    fn each_drive_says_how_long_ago_it_was_read() {
        // A sleeping drive's answer is from before; a time ahead is not believed.
        let answer = |time: &str| {
            format!(r#"{{"device": {{"name": "/dev/sda"}}, "local_time": {{"time_t": {time}}}}}"#)
        };
        let (slept, wrong) = (answer("400000"), answer("9000000"));
        let drives = drives_in(&file(999_000, &[&slept, &wrong, ATA]), 1_000_000);
        let ages: Vec<_> = drives.iter().map(|drive| drive.age).collect();
        assert_eq!(ages, [Some(600_000), Some(1000), Some(1000)]);
    }

    /// Cut from `smartctl -j -a` of a SAS disk, keeping its counters.
    const SAS_COUNTERS: &str = r#"{
        "device": {"name": "/dev/sdc", "type": "scsi", "protocol": "SCSI"},
        "scsi_vendor": "SEAGATE", "scsi_model_name": "SEAGATE ST8000NM0075", "scsi_revision": "E004",
        "rotation_rate": 7200, "form_factor": {"scsi_value": 2, "name": "3.5 inches"},
        "scsi_transport_protocol": {"name": "SAS (SPL-4)", "value": 6},
        "smart_status": {"passed": true},
        "scsi_grown_defect_list": 3,
        "scsi_error_counter_log": {
            "read": {"errors_corrected_by_eccfast": 210, "errors_corrected_by_eccdelayed": 4,
                "errors_corrected_by_rereads_rewrites": 0, "total_errors_corrected": 214,
                "correction_algorithm_invocations": 214, "gigabytes_processed": "4631.206",
                "total_uncorrected_errors": 2},
            "write": {"total_errors_corrected": 0, "gigabytes_processed": "88.9",
                "total_uncorrected_errors": 0}
        }
    }"#;

    #[test]
    fn a_sas_drives_error_counters_are_kept_by_name() {
        let drive = &drives_in(&file(1000, &[SAS_COUNTERS]), 1000)[0];
        assert_eq!(drive.model, "SEAGATE ST8000NM0075");
        let raw = |name: &str| {
            drive
                .attributes
                .iter()
                .find(|row| row.name == name)
                .map(|row| row.raw)
        };
        assert_eq!(raw("grown_defects"), Some(3));
        assert_eq!(raw("read_uncorrected"), Some(2));
        assert_eq!(raw("write_uncorrected"), Some(0));
        assert_eq!(raw("read_corrected"), Some(214));
        assert_eq!(raw("read_gigabytes"), Some(4631));
        assert_eq!(raw("verify_uncorrected"), None, "it has no such log");
        assert!(
            drive
                .attributes
                .iter()
                .all(|row| row.id == 0 && !row.failed)
        );
        // A SAS flash drive says how worn it is.
        let flash = SAS_COUNTERS.replace(
            r#""scsi_grown_defect_list""#,
            r#""scsi_percentage_used_endurance_indicator": 81, "scsi_grown_defect_list""#,
        );
        let flash = &drives_in(&file(1000, &[&flash]), 1000)[0];
        assert_eq!(flash.wear_percent, Some(81));
        assert!(
            flash
                .attributes
                .iter()
                .any(|row| row.name == "percentage_used" && tells(row))
        );
    }

    #[test]
    fn a_drive_says_its_firmware_its_turns_its_size_and_its_connection() {
        let sas = &drives_in(&file(1000, &[SAS_COUNTERS]), 1000)[0];
        assert_eq!(sas.firmware.as_deref(), Some("E004"));
        assert_eq!(sas.rotation, Some(7200));
        assert_eq!(sas.form_factor.as_deref(), Some("3.5 inches"));
        assert_eq!(sas.protocol.as_deref(), Some("SAS"));
        assert_eq!(sas.link, None);
        let ssd = r#"{"device": {"name": "/dev/sdd", "protocol": "ATA"}, "firmware_version": "RVT04B6Q",
            "rotation_rate": 0, "form_factor": {"ata_value": 3, "name": "2.5 inches"},
            "interface_speed": {"max": {"string": "6.0 Gb/s"}, "current": {"string": "3.0 Gb/s"}}}"#;
        let ssd = &drives_in(&file(1000, &[ssd]), 1000)[0];
        assert_eq!(ssd.firmware.as_deref(), Some("RVT04B6Q"));
        assert_eq!(
            (ssd.rotation, ssd.protocol.as_deref()),
            (Some(0), Some("ATA"))
        );
        assert_eq!(
            (ssd.link.as_deref(), ssd.link_most.as_deref()),
            (Some("3.0 Gb/s"), Some("6.0 Gb/s"))
        );
    }

    /// `count` ATA drives with 20 rows each; every tenth has a bad sector.
    fn shelf(count: usize) -> Vec<String> {
        (0..count)
            .map(|n| {
                let rows: Vec<String> = (1..=20)
                    .map(|id| {
                        let raw = if id == 5 && n % 10 == 0 { 8 } else { 0 };
                        format!(
                            r#"{{"id": {id}, "name": "A{id}", "value": 100, "worst": 100, "thresh": 10, "raw": {{"value": {raw}, "string": "{raw}"}}}}"#
                        )
                    })
                    .collect();
                format!(
                    r#"{{"device": {{"name": "/dev/disk{n}", "protocol": "ATA"}}, "model_name": "WDC WD180EDGZ-11B2DA0",
                        "smart_status": {{"passed": true}}, "ata_smart_attributes": {{"table": [{}]}}}}"#,
                    rows.join(",")
                )
            })
            .collect()
    }

    #[test]
    fn many_drives_send_their_tables_in_turns_and_always_what_is_wrong() {
        let shelf = shelf(60);
        let shelf: Vec<&str> = shelf.iter().map(String::as_str).collect();
        let mut whole = std::collections::HashSet::new();
        for minute in 0..30 {
            let now = 100_000 + minute * TURN_SECONDS;
            let drives = drives_in(&file(now, &shelf), now);
            assert_eq!(drives.len(), 60);
            let rows: usize = drives.iter().map(|drive| drive.attributes.len()).sum();
            assert!(rows <= ATTRIBUTES_OF_MANY, "{rows}");
            for (n, drive) in drives.iter().enumerate() {
                assert_eq!(drive.partial, drive.attributes.len() < 20);
                assert_eq!(
                    drive.attributes.iter().filter(|row| tells(row)).count(),
                    usize::from(n % 10 == 0),
                    "drive {n} always says what is wrong with it"
                );
                if !drive.partial {
                    whole.insert(n);
                }
            }
        }
        assert_eq!(whole.len(), 60, "each had its turn within half an hour");
    }

    #[test]
    fn a_reading_too_big_for_a_message_is_cut_until_it_fits() {
        let shelf = shelf(MAX_DRIVES + 6);
        let shelf: Vec<&str> = shelf.iter().map(String::as_str).collect();
        let found = parse(&file(1000, &shelf), 1000);
        assert_eq!((found.drives.len(), found.read.left_out), (MAX_DRIVES, 6));
        let full = Stats {
            drives: found.drives,
            drives_read: Some(found.read),
            ..Stats::default()
        };
        let size = |stats: &Stats| serde_json::to_vec(stats).unwrap().len();
        // As it comes, it leaves room for the rest of a reading.
        assert!(size(&full) < 45_000, "{}", size(&full));
        let mut same = full.clone();
        fit(&mut same, ghostship_proto::MAX_MESSAGE);
        assert_eq!(same, full);
        // Less room: the tables go first, and what is wrong stays.
        let mut cut = full.clone();
        fit(&mut cut, size(&full) - 5_000);
        assert_eq!(cut.drives.len(), MAX_DRIVES);
        assert!(cut.drives[0].attributes.iter().any(tells));
        // Far less: drives too, and it is said how many.
        fit(&mut cut, 4_000);
        assert!(size(&cut) <= 4_000 && !cut.drives.is_empty());
        let left_out = cut.drives_read.unwrap().left_out as usize;
        assert_eq!(cut.drives.len() + left_out, MAX_DRIVES + 6);
    }
}

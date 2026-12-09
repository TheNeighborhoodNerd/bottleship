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
//! Only the fields that say how a drive is doing are kept. Never the serial
//! number: it identifies the drive and so its owner.

use std::path::Path;

use ghostship_proto::Drive;
use rustix::fs::{Mode, OFlags};
use serde_json::Value;

/// The file is at most this big (32 drives' full answers fit easily).
pub const MAX_FILE_BYTES: u64 = 1024 * 1024;
/// At most this many drives are kept.
pub const MAX_DRIVES: usize = 32;
/// The host's timer runs hourly; an older file is not believed.
const FRESH_SECONDS: i64 = 3 * 60 * 60;
/// Longest device or model name kept.
const MAX_NAME: usize = 100;

/// The drives in the host's file, or none (missing, too big, stale, not
/// the expected shape). Never an error: drive health is a nice extra.
pub fn read(path: &Path, now: i64) -> Vec<Drive> {
    read_file(path)
        .map(|contents| parse(&contents, now))
        .unwrap_or_default()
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
pub fn parse(contents: &[u8], now: i64) -> Vec<Drive> {
    if contents.len() as u64 > MAX_FILE_BYTES {
        return Vec::new();
    }
    let Ok(file) = serde_json::from_slice::<Value>(contents) else {
        return Vec::new();
    };
    let Some(at) = file.get("at").and_then(Value::as_i64) else {
        return Vec::new();
    };
    let fresh = now.saturating_sub(FRESH_SECONDS)..=now.saturating_add(300);
    if !fresh.contains(&at) {
        return Vec::new();
    }
    file.get("drives")
        .and_then(Value::as_array)
        .map(|drives| drives.iter().filter_map(one).take(MAX_DRIVES).collect())
        .unwrap_or_default()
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

fn small(value: Option<&Value>) -> Option<u8> {
    number(value).map(|value| u8::try_from(value).unwrap_or(u8::MAX))
}

/// One drive from one `smartctl -j -a` answer.
fn one(answer: &Value) -> Option<Drive> {
    let device = text(answer.pointer("/device/name"))?;
    let model = text(answer.get("model_name"))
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
    let temperature = answer
        .pointer("/temperature/current")
        .and_then(Value::as_f64)
        .filter(|celsius| (-50.0..=200.0).contains(celsius))
        .map(|celsius| celsius as f32);
    Some(Drive {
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
        wear_percent: nvme.and_then(|log| small(log.get("percentage_used"))),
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

    fn file(at: i64, drives: &[&str]) -> Vec<u8> {
        format!(r#"{{"at": {at}, "drives": [{}]}}"#, drives.join(",")).into_bytes()
    }

    #[test]
    fn an_ata_disk_and_an_nvme_drive_are_read() {
        let drives = parse(&file(1000, &[ATA, NVME]), 1000);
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
        let drives = parse(&file(1000, &[ATA, NVME]), 1000);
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
        let drives = parse(&file(1000, &[&failing]), 1000);
        assert_eq!(drives[0].passed, Some(false));
        assert_eq!(drives[0].pending, Some(12));
    }

    #[test]
    fn a_stale_or_odd_file_gives_nothing() {
        assert!(parse(&file(1000, &[ATA]), 1000 + FRESH_SECONDS + 1).is_empty());
        assert!(parse(&file(5000, &[ATA]), 1000).is_empty());
        for odd in [
            &b""[..],
            b"not json",
            b"[]",
            br#"{"drives": []}"#,
            br#"{"at": "soon", "drives": []}"#,
            br#"{"at": 1000, "drives": "all"}"#,
        ] {
            assert!(
                parse(odd, 1000).is_empty(),
                "{}",
                String::from_utf8_lossy(odd)
            );
        }
        // A drive with wrong types keeps what it can; one with no device is
        // left out.
        let wrong = r#"{"device": {"name": "/dev/sdb"}, "model_name": 7, "temperature": {"current": "hot"}, "power_on_time": {"hours": -4}}"#;
        let drives = parse(&file(1000, &[wrong, r#"{"model_name": "x"}"#]), 1000);
        assert_eq!(drives.len(), 1);
        assert_eq!(drives[0].device, "/dev/sdb");
        assert_eq!(drives[0].model, "");
        assert_eq!(drives[0].temperature, None);
        assert_eq!(drives[0].power_on_hours, None);
    }

    #[test]
    fn a_huge_file_or_too_many_drives_are_cut() {
        let huge = vec![b' '; MAX_FILE_BYTES as usize + 1];
        assert!(parse(&huge, 1000).is_empty());
        let many: Vec<&str> = std::iter::repeat_n(ATA, MAX_DRIVES + 5).collect();
        assert_eq!(parse(&file(1000, &many), 1000).len(), MAX_DRIVES);
        let silly = r#"{"device": {"name": "/dev/sdc"}, "nvme_smart_health_information_log": {"percentage_used": 9999}, "temperature": {"current": 9000}}"#;
        let drives = parse(&file(1000, &[silly]), 1000);
        assert_eq!(drives[0].wear_percent, Some(u8::MAX));
        assert_eq!(drives[0].temperature, None);
    }

    #[test]
    fn the_file_is_never_read_through_a_symlink_or_as_a_folder() {
        let folder = tempfile::tempdir().unwrap();
        let real = folder.path().join("drives.json");
        std::fs::write(&real, file(1000, &[ATA])).unwrap();
        assert_eq!(read(&real, 1000).len(), 1);
        let link = folder.path().join("link.json");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(read(&link, 1000).is_empty());
        let inner = folder.path().join("inner");
        std::fs::create_dir(&inner).unwrap();
        assert!(read(&inner, 1000).is_empty());
        assert!(read(&folder.path().join("missing.json"), 1000).is_empty());
    }
}

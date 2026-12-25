//! What a drive's readings mean, shared: Bottleship judges a drive by these
//! rules, and Ghostship uses the same ones to choose which readings go along
//! when there are too many for one message. Also the state of the file the
//! host's SMART timer writes.

use serde::{Deserialize, Serialize};

use crate::Attribute;

/// The most drives one reading carries.
pub const MAX_DRIVES: usize = 64;

/// How the file with the host's drive health is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum FileState {
    /// Read, and fresh. Its drives are in the same reading (or it names none).
    Read,
    /// The host's timer has not written it for hours.
    Stale,
    /// There is no such file.
    Missing,
    /// It can't be opened, is too big, or is not in the form expected.
    Unreadable,
}

impl FileState {
    /// The word it goes by in a message.
    pub fn word(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Stale => "stale",
            Self::Missing => "missing",
            Self::Unreadable => "unreadable",
        }
    }
}

impl From<FileState> for String {
    fn from(state: FileState) -> Self {
        state.word().to_string()
    }
}

/// A word this version doesn't know is some new kind of trouble, never a
/// broken message.
impl From<String> for FileState {
    fn from(word: String) -> Self {
        [Self::Read, Self::Stale, Self::Missing]
            .into_iter()
            .find(|state| state.word() == word)
            .unwrap_or(Self::Unreadable)
    }
}

/// What became of the host's file in this reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrivesRead {
    pub state: FileState,
    /// Drives past [`MAX_DRIVES`], which are not in the reading.
    #[serde(default, skip_serializing_if = "none")]
    pub left_out: u32,
}

fn none(count: &u32) -> bool {
    *count == 0
}

/// How an attribute stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// The drive says it failed, or its normalised value fell to its
    /// threshold (an NVMe or SCSI drive: a rule below).
    Failed,
    /// Worth a look.
    Watch,
    Passed,
    /// Only shown, never judged.
    Shown,
}

/// Bottleship's own list of the ATA attributes that predict a disk failing
/// (the ones most often found counting up before a failure).
pub const CRITICAL_ATA: [u32; 10] = [5, 10, 184, 187, 188, 196, 197, 198, 199, 201];
/// The same for an NVMe drive's health log, by name.
pub const CRITICAL_NVME: [&str; 5] = [
    "critical_warning",
    "available_spare",
    "percentage_used",
    "media_errors",
    "num_err_log_entries",
];
/// The same for a SCSI or SAS drive's counters, by name, each with the count
/// above which the drive is failing: sectors that went bad since it was
/// made, and errors it could not correct. Above 0 it is one to watch.
pub const CRITICAL_SCSI: [(&str, u64); 4] = [
    ("grown_defects", 40),
    ("read_uncorrected", 10),
    ("write_uncorrected", 10),
    ("verify_uncorrected", 10),
];

/// The count above which this SCSI counter means a failing drive; `None` for
/// any other attribute.
pub fn scsi_most(attribute: &Attribute) -> Option<u64> {
    CRITICAL_SCSI
        .iter()
        .find(|(name, _)| attribute.id == 0 && attribute.name == *name)
        .map(|(_, most)| *most)
}

/// Whether this attribute is on Bottleship's critical list.
pub fn is_critical(attribute: &Attribute) -> bool {
    if attribute.id > 0 {
        CRITICAL_ATA.contains(&attribute.id)
    } else {
        CRITICAL_NVME.contains(&attribute.name.as_str()) || scsi_most(attribute).is_some()
    }
}

/// An attribute's count: its raw number, except that some drives pack three
/// counters into attribute 188, where only the low 16 bits count timeouts.
pub fn counted(attribute: &Attribute) -> u64 {
    if attribute.id == 188 {
        attribute.raw & 0xFFFF
    } else {
        attribute.raw
    }
}

/// How an attribute stands. ATA: failed by the drive's own flag or when its
/// value reaches its threshold; a critical one counting up is a Watch.
/// NVMe and SCSI: by what each number means (error log entries count
/// harmless ones too, so they are only shown, like errors a drive corrected).
pub fn status(attribute: &Attribute) -> Status {
    if attribute.id > 0 {
        let below = matches!(
            (attribute.value, attribute.threshold),
            (Some(value), Some(threshold)) if threshold > 0 && value <= threshold
        );
        if attribute.failed || below {
            return Status::Failed;
        }
        return if CRITICAL_ATA.contains(&attribute.id) && counted(attribute) > 0 {
            Status::Watch
        } else {
            Status::Passed
        };
    }
    let raw = attribute.raw;
    if let Some(most) = scsi_most(attribute) {
        return match raw {
            0 => Status::Passed,
            _ if raw > most => Status::Failed,
            _ => Status::Watch,
        };
    }
    match attribute.name.as_str() {
        "critical_warning" => {
            if raw > 0 {
                Status::Failed
            } else {
                Status::Passed
            }
        }
        "available_spare" => match attribute.threshold {
            Some(threshold) if raw <= u64::from(threshold) => Status::Failed,
            Some(_) if raw < 20 => Status::Watch,
            _ => Status::Passed,
        },
        "percentage_used" => {
            if raw >= 100 {
                Status::Failed
            } else if raw >= 80 {
                Status::Watch
            } else {
                Status::Passed
            }
        }
        "media_errors" => {
            if raw > 0 {
                Status::Watch
            } else {
                Status::Passed
            }
        }
        _ => Status::Shown,
    }
}

/// Whether this attribute is a reason to call the drive failing or one to
/// watch: these rows go along in every reading.
pub fn tells(attribute: &Attribute) -> bool {
    matches!(status(attribute), Status::Failed | Status::Watch)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn counter(name: &str, raw: u64) -> Attribute {
        Attribute {
            name: name.into(),
            raw,
            ..Attribute::default()
        }
    }

    #[test]
    fn a_scsi_drives_counters_are_judged_and_its_corrected_errors_only_shown() {
        assert_eq!(status(&counter("grown_defects", 0)), Status::Passed);
        assert_eq!(status(&counter("grown_defects", 1)), Status::Watch);
        assert_eq!(status(&counter("grown_defects", 40)), Status::Watch);
        assert_eq!(status(&counter("grown_defects", 41)), Status::Failed);
        assert_eq!(status(&counter("read_uncorrected", 10)), Status::Watch);
        assert_eq!(status(&counter("write_uncorrected", 11)), Status::Failed);
        assert_eq!(status(&counter("read_corrected", 9_000_000)), Status::Shown);
        assert!(is_critical(&counter("grown_defects", 0)));
        assert!(!is_critical(&counter("read_corrected", 5)));
        // Only by name where there is no number: an ATA row that borrows the
        // name keeps its own rules.
        let ata = Attribute {
            id: 9,
            ..counter("grown_defects", 99)
        };
        assert_eq!(status(&ata), Status::Passed);
    }

    #[test]
    fn a_state_from_a_newer_ghostship_is_trouble_and_not_a_broken_message() {
        let read = |json: &str| serde_json::from_str::<DrivesRead>(json).unwrap();
        for state in [
            FileState::Read,
            FileState::Stale,
            FileState::Missing,
            FileState::Unreadable,
        ] {
            let sent = DrivesRead { state, left_out: 0 };
            let json = serde_json::to_string(&sent).unwrap();
            assert_eq!(json, format!(r#"{{"state":"{}"}}"#, state.word()));
            assert_eq!(read(&json), sent);
        }
        assert_eq!(
            read(r#"{"state":"on fire","left_out":3}"#),
            DrivesRead {
                state: FileState::Unreadable,
                left_out: 3
            }
        );
    }

    #[test]
    fn a_drive_leaves_out_what_it_does_not_know_and_reads_an_older_one() {
        let short = crate::Drive {
            device: "/dev/sda".into(),
            passed: Some(true),
            ..crate::Drive::default()
        };
        let json = serde_json::to_string(&short).unwrap();
        assert_eq!(json, r#"{"device":"/dev/sda","model":"","passed":true}"#);
        assert_eq!(serde_json::from_str::<crate::Drive>(&json).unwrap(), short);
        // An older Ghostship writes every field, empty ones as null.
        let older = r#"{"device":"/dev/sda","model":"","passed":true,"temperature":null,
            "power_on_hours":null,"capacity_bytes":null,"reallocated":null,"pending":null,
            "uncorrectable":null,"critical_warning":null,"wear_percent":null,
            "available_spare":null,"media_errors":null}"#;
        assert_eq!(serde_json::from_str::<crate::Drive>(older).unwrap(), short);
    }
}

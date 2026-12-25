//! What a drive's SMART answer says, in the page's own words (#519, task 6).
//! This is only the Drives tab's verdict; the alerts keep using their own
//! `drive_trouble`.

use ghostship_proto::Drive;

use super::Reading;
use super::drive_attributes::Status;

/// How a drive is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Verdict {
    Failing,
    Watch,
    Unknown,
    Healthy,
}

/// The wear at which a drive is worth watching (percent of rated life).
const WORN: u8 = 90;
/// The spare capacity at or below which a drive is worth watching.
const LOW_SPARE: u8 = 10;

/// Failing if the drive says so; Watch if any counter of trouble is above
/// zero or it is worn or low on spare; Unknown if it said nothing either
/// way; otherwise Healthy.
pub fn verdict(drive: &Drive) -> Verdict {
    if drive.passed == Some(false) || drive.critical_warning.is_some_and(|bits| bits != 0) {
        return Verdict::Failing;
    }
    // The attribute table: a reading keeps only its failed and watched rows.
    match super::drive_attributes::worst(&drive.attributes) {
        Some((_, Status::Failed)) => return Verdict::Failing,
        Some((_, _)) => return Verdict::Watch,
        None => {}
    }
    let counted = |value: Option<u64>| value.is_some_and(|count| count > 0);
    if counted(drive.pending)
        || counted(drive.uncorrectable)
        || counted(drive.media_errors)
        || counted(drive.reallocated)
        || drive.wear_percent.is_some_and(|wear| wear >= WORN)
        || drive
            .available_spare
            .is_some_and(|spare| spare <= LOW_SPARE)
    {
        return Verdict::Watch;
    }
    if drive.passed.is_none() {
        return Verdict::Unknown;
    }
    Verdict::Healthy
}

/// The bad sectors (reallocated, pending and unreadable together) a drive
/// has now.
pub fn bad_sectors(drive: &Drive) -> Option<u64> {
    let parts = [drive.reallocated, drive.pending, drive.uncorrectable];
    if parts.iter().all(Option::is_none) {
        return None;
    }
    Some(parts.iter().flatten().sum())
}

/// How many bad sectors the drive has grown since the oldest of these
/// readings (oldest first) that had the same device **and model**, so a
/// swapped drive never shows growth. `None` when there is no earlier
/// reading of it, or it never counted them.
pub fn grown(earlier: &[Reading], drive: &Drive) -> Option<i64> {
    let now = bad_sectors(drive)?;
    let first = earlier.iter().find_map(|reading| {
        reading
            .drives
            .iter()
            .find(|then| then.device == drive.device && then.model == drive.model)
            .and_then(bad_sectors)
    })?;
    Some(i64::try_from(now).unwrap_or(i64::MAX) - i64::try_from(first).unwrap_or(i64::MAX))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn good() -> Drive {
        Drive {
            device: "/dev/sda".into(),
            model: "WD Red".into(),
            passed: Some(true),
            ..Drive::default()
        }
    }

    fn reading_with(drive: Drive) -> Reading {
        Reading {
            at: 0,
            cpu: 0.0,
            memory_used: 0,
            memory_total: 0,
            load1: 0.0,
            load5: None,
            load15: None,
            memory_cache: None,
            uptime: 0,
            disks: Vec::new(),
            temperatures: Vec::new(),
            gpus: Vec::new(),
            drives: vec![drive],
            drives_read: None,
            swap_used: 0,
            swap_total: 0,
            network: Vec::new(),
            disk_io: Vec::new(),
            container_usage: Vec::new(),
            cpu_cores: Vec::new(),
            fans: Vec::new(),
            batteries: Vec::new(),
            pools: Vec::new(),
            checks: Vec::new(),
            updates: None,
            totals: None,
        }
    }

    #[test]
    fn a_failing_drive_is_failing_whatever_else_it_says() {
        let mut drive = good();
        drive.passed = Some(false);
        drive.wear_percent = Some(1);
        assert_eq!(verdict(&drive), Verdict::Failing);
        let mut warned = good();
        warned.critical_warning = Some(4);
        assert_eq!(verdict(&warned), Verdict::Failing);
    }

    #[test]
    fn one_bad_sector_is_watch() {
        let mut drive = good();
        drive.reallocated = Some(1);
        assert_eq!(verdict(&drive), Verdict::Watch);
        let mut worn = good();
        worn.wear_percent = Some(90);
        assert_eq!(verdict(&worn), Verdict::Watch);
        let mut spare = good();
        spare.available_spare = Some(10);
        assert_eq!(verdict(&spare), Verdict::Watch);
        assert_eq!(verdict(&good()), Verdict::Healthy);
    }

    #[test]
    fn a_silent_drive_is_unknown() {
        let mut drive = good();
        drive.passed = None;
        assert_eq!(verdict(&drive), Verdict::Unknown);
    }

    #[test]
    fn worst_drive_first() {
        let mut order = [
            Verdict::Healthy,
            Verdict::Failing,
            Verdict::Unknown,
            Verdict::Watch,
        ];
        order.sort();
        assert_eq!(order[0], Verdict::Failing);
        assert_eq!(order[3], Verdict::Healthy);
    }

    #[test]
    fn growth_ignores_a_swapped_drive() {
        let mut before = good();
        before.reallocated = Some(5);
        let mut now = good();
        now.reallocated = Some(8);
        assert_eq!(grown(&[reading_with(before.clone())], &now), Some(3));
        now.model = "Another model".into();
        assert_eq!(grown(&[reading_with(before)], &now), None);
    }

    #[test]
    fn no_earlier_reading_shows_no_growth() {
        let mut now = good();
        now.reallocated = Some(2);
        assert_eq!(grown(&[], &now), None);
        // A drive that never counted bad sectors has nothing to grow.
        assert_eq!(grown(&[reading_with(good())], &good()), None);
    }
}

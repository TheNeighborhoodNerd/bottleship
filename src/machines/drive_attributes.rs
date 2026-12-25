//! A drive's SMART attributes over time: one snapshot a drive an hour (the
//! host's file only changes hourly), kept as long as the daily summaries.

use ghostship_proto::{Attribute, Drive};
use rusqlite::Connection;

pub use ghostship_proto::drives::{
    CRITICAL_ATA, Status, counted, is_critical, scsi_most, status, tells,
};

/// Keeps this hour's snapshot of a drive's attributes. The first report of
/// an hour wins: the host's file is only rewritten hourly, so later reports
/// in the hour carry the same numbers. A table with rows left out is not kept.
pub fn keep(db: &Connection, machine: &str, drive: &Drive, now: i64) -> rusqlite::Result<()> {
    // Not a table with rows left out: a later report of the hour has it all.
    if drive.attributes.is_empty() || drive.partial {
        return Ok(());
    }
    db.execute(
        "INSERT OR IGNORE INTO machine_drive_attributes (machine_id, device, model, hour, attributes)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        (
            machine,
            &drive.device,
            &drive.model,
            now.div_euclid(3600),
            serde_json::to_string(&drive.attributes).unwrap_or_else(|_| "[]".into()),
        ),
    )?;
    Ok(())
}

/// One snapshot: the hour it was taken in (unix hours) and its attributes.
pub type Snapshot = (i64, Vec<Attribute>);

/// A drive's snapshots from `since` on, oldest first.
pub fn history(
    db: &Connection,
    machine: &str,
    device: &str,
    model: &str,
    since: i64,
) -> rusqlite::Result<Vec<Snapshot>> {
    db.prepare(
        "SELECT hour, attributes FROM machine_drive_attributes
          WHERE machine_id = ?1 AND device = ?2 AND model = ?3 AND hour >= ?4 ORDER BY hour",
    )?
    .query_map((machine, device, model, since.div_euclid(3600)), |row| {
        let json: String = row.get(1)?;
        Ok((row.get(0)?, serde_json::from_str(&json).unwrap_or_default()))
    })?
    .collect()
}

/// Snapshots older than `before` (unix seconds) are dropped.
pub fn tidy(db: &Connection, before: i64) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM machine_drive_attributes WHERE hour < ?1",
        [before.div_euclid(3600)],
    )?;
    Ok(())
}

/// A critical count (an ATA attribute's or a SCSI counter's) that is higher now than in the oldest
/// snapshot of the last day: (the attribute now, its count before). A
/// growing count is the real sign of a drive getting worse; a steady one is
/// not. One that `skip` picks (within an admin's own limit) is passed over.
pub fn grew(
    db: &Connection,
    machine: &str,
    drive: &Drive,
    now: i64,
    skip: impl Fn(&Attribute) -> bool,
) -> rusqlite::Result<Option<(Attribute, u64)>> {
    let before = history(db, machine, &drive.device, &drive.model, now - 24 * 3600)?;
    let (Some((_, then)), Some(latest)) = (before.first(), before.last().map(|(_, rows)| rows))
    else {
        return Ok(None);
    };
    Ok(latest
        .iter()
        .filter(|row| CRITICAL_ATA.contains(&row.id) || scsi_most(row).is_some())
        .filter(|row| !skip(row))
        .find_map(|row| {
            let was = then
                .iter()
                .find(|old| old.id == row.id && (row.id > 0 || old.name == row.name))
                .map(counted)?;
            (counted(row) > was).then(|| (row.clone(), was))
        }))
}

/// The first failed attribute, else the first one to watch, as the reason a
/// drive is failing or worth watching.
pub fn worst(attributes: &[Attribute]) -> Option<(&Attribute, Status)> {
    [Status::Failed, Status::Watch]
        .into_iter()
        .find_map(|wanted| {
            attributes
                .iter()
                .find(|row| status(row) == wanted)
                .map(|row| (row, wanted))
        })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn ata(id: u32, value: u32, threshold: u32, raw: u64, failed: bool) -> Attribute {
        Attribute {
            id,
            name: format!("A{id}"),
            value: Some(value),
            worst: Some(value),
            threshold: Some(threshold),
            raw,
            raw_text: None,
            failed,
        }
    }

    fn nvme(name: &str, raw: u64, threshold: Option<u32>) -> Attribute {
        Attribute {
            id: 0,
            name: name.into(),
            value: None,
            worst: None,
            threshold,
            raw,
            raw_text: None,
            failed: false,
        }
    }

    #[test]
    fn a_packed_command_timeout_counts_only_its_low_16_bits() {
        // 1 1 1 packed: 0x0001_0001_0001, low 16 bits 1.
        assert_eq!(
            status(&ata(188, 100, 0, 0x0001_0001_0001, false)),
            Status::Watch
        );
        // Only high counters set: no timeouts of the kind that counts.
        assert_eq!(
            status(&ata(188, 100, 0, 0x0001_0000_0000, false)),
            Status::Passed
        );
        assert_eq!(status(&ata(188, 100, 0, 0, false)), Status::Passed);
    }

    #[test]
    fn the_worst_attribute_is_failed_before_watch() {
        let rows = [
            ata(5, 100, 10, 3, false),
            ata(187, 5, 10, 9, false),
            ata(9, 90, 0, 1, false),
        ];
        let (row, status) = worst(&rows).unwrap();
        assert_eq!((row.id, status), (187, Status::Failed));
        assert_eq!(worst(&rows[2..]), None);
        assert_eq!(
            worst(&rows[..1]).map(|(r, s)| (r.id, s)),
            Some((5, Status::Watch))
        );
    }

    #[test]
    fn an_ata_attribute_fails_by_the_drives_flag_or_its_threshold() {
        assert_eq!(status(&ata(9, 90, 0, 40_000, false)), Status::Passed);
        assert_eq!(status(&ata(9, 90, 0, 40_000, true)), Status::Failed);
        assert_eq!(status(&ata(187, 10, 10, 0, false)), Status::Failed);
        assert_eq!(status(&ata(187, 90, 10, 0, false)), Status::Passed);
        // A threshold of 0 is "none".
        assert_eq!(status(&ata(1, 0, 0, 0, false)), Status::Passed);
    }

    #[test]
    fn only_a_critical_ata_attribute_counting_up_is_a_watch() {
        assert_eq!(status(&ata(5, 100, 10, 3, false)), Status::Watch);
        assert_eq!(status(&ata(5, 100, 10, 0, false)), Status::Passed);
        // Power-on hours always count up and are not critical.
        assert_eq!(status(&ata(9, 90, 0, 40_000, false)), Status::Passed);
    }

    #[test]
    fn an_nvme_drive_is_judged_by_what_each_number_means() {
        assert_eq!(status(&nvme("critical_warning", 1, None)), Status::Failed);
        assert_eq!(status(&nvme("critical_warning", 0, None)), Status::Passed);
        // Spare is normally 100 and is fine; low spare is a watch; at its threshold, failed.
        assert_eq!(
            status(&nvme("available_spare", 100, Some(10))),
            Status::Passed
        );
        assert_eq!(
            status(&nvme("available_spare", 15, Some(10))),
            Status::Watch
        );
        assert_eq!(
            status(&nvme("available_spare", 10, Some(10))),
            Status::Failed
        );
        assert_eq!(status(&nvme("percentage_used", 79, None)), Status::Passed);
        assert_eq!(status(&nvme("percentage_used", 80, None)), Status::Watch);
        assert_eq!(status(&nvme("percentage_used", 100, None)), Status::Failed);
        assert_eq!(status(&nvme("media_errors", 2, None)), Status::Watch);
        assert_eq!(
            status(&nvme("num_err_log_entries", 900, None)),
            Status::Shown
        );
        assert_eq!(status(&nvme("power_cycles", 50, None)), Status::Shown);
    }

    #[test]
    fn the_critical_list_is_ours() {
        assert!(is_critical(&ata(197, 100, 0, 0, false)));
        assert!(!is_critical(&ata(9, 100, 0, 0, false)));
        assert!(is_critical(&nvme("media_errors", 0, None)));
        assert!(!is_critical(&nvme("power_cycles", 0, None)));
    }
}

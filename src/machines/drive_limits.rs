//! An admin's own limit for one SMART reading of one drive (#593), so a
//! known and stable fault stops asking for attention.
//!
//! What a limit can never do: hide the drive's own verdict, its critical
//! warning or a failed attribute. And it holds only while the drive is
//! provably the one it was set for. Bottleship keeps no serial numbers, so a
//! twin of the same model in the same place is told apart by its running
//! hours and its count; in doubt the limit is set aside and the drive is
//! judged as if it had none.

use ghostship_proto::{Attribute, Drive};
use rusqlite::Connection;

use super::drive_attributes::{self, Status};
use super::drives::{self, Verdict};

/// The longest reason kept.
pub const MAX_REASON: usize = 200;
/// How far a drive's running hours may be ahead of the clock since the limit
/// was set. A sleeping drive is not read, so its hours can catch up by days.
const HOURS_SLACK: u64 = 7 * 24;
/// The most a wear limit may be: at 100 the drive is past its rated life,
/// which is a failure and not a limit's business.
const MOST_WORN: u64 = 99;

/// Which reading a limit is for: an ATA attribute's number (and no name), or
/// 0 and the name of an NVMe or SCSI drive's reading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    pub id: u32,
    pub name: String,
}

impl Key {
    /// The key of this attribute, if it is one a limit can be set for.
    pub fn of(attribute: &Attribute) -> Option<Key> {
        let key = Key {
            id: attribute.id,
            name: if attribute.id > 0 {
                String::new()
            } else {
                attribute.name.clone()
            },
        };
        key.allowed().then_some(key)
    }

    /// Only the counts that make a drive one to watch. Not an NVMe drive's
    /// critical warning, which is its own verdict, nor its spare, where less
    /// is worse.
    pub fn allowed(&self) -> bool {
        if self.id > 0 {
            self.name.is_empty() && drive_attributes::CRITICAL_ATA.contains(&self.id)
        } else {
            matches!(self.name.as_str(), "media_errors" | "percentage_used")
                || self.scsi_most().is_some()
        }
    }

    /// The count above which a SCSI drive's counter is a failure.
    fn scsi_most(&self) -> Option<u64> {
        drive_attributes::scsi_most(&Attribute {
            id: self.id,
            name: self.name.clone(),
            ..Attribute::default()
        })
    }

    /// Whether this is the key of that attribute.
    pub fn is(&self, attribute: &Attribute) -> bool {
        self.id == attribute.id && (self.id > 0 || self.name == attribute.name)
    }

    /// Whether this count can go down again on a healthy drive: sectors that
    /// wait to be moved, or that a scan could not read, may be cleared.
    fn can_fall(&self) -> bool {
        matches!(self.id, 197 | 198)
    }

    /// The same number where a drive's summary has it too.
    fn summary(&self, drive: &Drive) -> Option<u64> {
        match (self.id, self.name.as_str()) {
            (5, _) => drive.reallocated,
            (197, _) => drive.pending,
            (198, _) => drive.uncorrectable,
            (0, "media_errors") => drive.media_errors,
            (0, "percentage_used") => drive.wear_percent.map(u64::from),
            _ => None,
        }
    }

    /// What the drive says it is now; `None` when it does not say, or has
    /// nothing to watch there (a reading keeps only such rows).
    pub fn count(&self, drive: &Drive) -> Option<u64> {
        drive
            .attributes
            .iter()
            .find(|row| self.is(row))
            .map(drive_attributes::counted)
            .or_else(|| self.summary(drive))
            .filter(|count| *count > 0)
    }

    /// The drive without this reading, so nothing judges it.
    fn leave_out(&self, drive: &mut Drive) {
        drive.attributes.retain(|row| !self.is(row));
        match (self.id, self.name.as_str()) {
            (5, _) => drive.reallocated = None,
            (197, _) => drive.pending = None,
            (198, _) => drive.uncorrectable = None,
            (0, "media_errors") => drive.media_errors = None,
            (0, "percentage_used") => drive.wear_percent = None,
            _ => {}
        }
    }
}

/// One limit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limit {
    pub device: String,
    pub model: String,
    pub key: Key,
    /// Up to and including this count, the drive is left alone for it.
    pub most: u64,
    /// What the drive counted, and the hours it had run, when it was set.
    pub count_then: u64,
    pub hours_then: u64,
    pub reason: String,
    /// The username of who set it, while that account exists.
    pub set_by: Option<String>,
    pub set_at: i64,
}

impl Limit {
    /// Whether the drive in this place is still the one the limit was set
    /// for: its hours only go up, no faster than the clock, and a count that
    /// can't fall has not fallen. One that doesn't say its hours isn't.
    fn same_drive(&self, drive: &Drive, count: u64, at: i64) -> bool {
        let passed = u64::try_from(at.saturating_sub(self.set_at)).unwrap_or(0) / 3600;
        let latest = self
            .hours_then
            .saturating_add(passed)
            .saturating_add(HOURS_SLACK);
        drive
            .power_on_hours
            .is_some_and(|hours| (self.hours_then..=latest).contains(&hours))
            && (self.key.can_fall() || count >= self.count_then)
    }
}

/// A drive with its limits taken into account.
#[derive(Debug, Clone, PartialEq)]
pub struct Judged<'a> {
    /// The drive without the readings that are within their limit. Judge
    /// this one; show the real one.
    pub drive: Drive,
    /// The limits that hold back a reading now, with what the drive counts.
    pub within: Vec<(&'a Limit, u64)>,
    /// The limits the drive has passed, with what it counts now.
    pub passed: Vec<(&'a Limit, u64)>,
    /// The limits not used, because this may be another drive.
    pub set_aside: Vec<&'a Limit>,
}

impl Judged<'_> {
    /// How the drive is doing. When it is healthy only because of a limit,
    /// `within` is not empty: a page has to say so.
    pub fn verdict(&self) -> Verdict {
        drives::verdict(&self.drive)
    }

    /// Whether a limit holds back this attribute now.
    pub fn holds_back(&self, attribute: &Attribute) -> bool {
        self.within.iter().any(|(limit, _)| limit.key.is(attribute))
    }
}

/// The drive as these limits (of its machine) leave it, at this time.
pub fn judge<'a>(drive: &Drive, limits: &'a [Limit], at: i64) -> Judged<'a> {
    let mut judged = Judged {
        drive: drive.clone(),
        within: Vec::new(),
        passed: Vec::new(),
        set_aside: Vec::new(),
    };
    for limit in limits
        .iter()
        .filter(|limit| limit.device == drive.device && limit.model == drive.model)
    {
        // Nothing to hold back, or a failure, which no limit touches.
        let Some(count) = limit.key.count(drive) else {
            continue;
        };
        if drive
            .attributes
            .iter()
            .any(|row| limit.key.is(row) && drive_attributes::status(row) == Status::Failed)
        {
            continue;
        }
        if !limit.same_drive(drive, count, at) {
            judged.set_aside.push(limit);
        } else if count <= limit.most {
            limit.key.leave_out(&mut judged.drive);
            judged.within.push((limit, count));
        } else {
            judged.passed.push((limit, count));
        }
    }
    judged
}

/// Every limit of one machine.
pub fn all(db: &Connection, machine: &str) -> rusqlite::Result<Vec<Limit>> {
    let number = |n: i64| u64::try_from(n).unwrap_or(0);
    db.prepare(
        "SELECT l.device, l.model, l.attribute_id, l.name, l.most, l.count_then, l.hours_then,
                l.reason, a.username, l.set_at
           FROM machine_drive_limits l LEFT JOIN accounts a ON a.id = l.set_by
          WHERE l.machine_id = ?1
          ORDER BY l.device, l.model, l.attribute_id, l.name",
    )?
    .query_map([machine], |row| {
        Ok(Limit {
            device: row.get(0)?,
            model: row.get(1)?,
            key: Key {
                id: row.get(2)?,
                name: row.get(3)?,
            },
            most: number(row.get(4)?),
            count_then: number(row.get(5)?),
            hours_then: number(row.get(6)?),
            reason: row.get(7)?,
            set_by: row.get(8)?,
            set_at: row.get(9)?,
        })
    })?
    .collect()
}

/// Why a limit was not kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// The drive has nothing to watch there: no such count, or it failed.
    NothingToWatch,
    /// The drive doesn't say how long it has run, so a swapped one could
    /// not be told apart.
    NoHours,
    /// Below what the drive counts now (this many).
    TooLow(u64),
    /// Above the most this reading can have (this many).
    TooHigh(u64),
    NoReason,
}

impl Refused {
    /// The word a page's address carries, and the number after it.
    pub fn to_word(self) -> String {
        match self {
            Refused::NothingToWatch => "nothing".into(),
            Refused::NoHours => "hours".into(),
            Refused::TooLow(count) => format!("low-{count}"),
            Refused::TooHigh(most) => format!("high-{most}"),
            Refused::NoReason => "reason".into(),
        }
    }

    /// Back from [`Refused::to_word`]; anything else is `None`.
    pub fn from_word(word: &str) -> Option<Refused> {
        match word {
            "nothing" => Some(Refused::NothingToWatch),
            "hours" => Some(Refused::NoHours),
            "reason" => Some(Refused::NoReason),
            _ => match word.split_once('-')? {
                ("low", count) => count.parse().ok().map(Refused::TooLow),
                ("high", most) => most.parse().ok().map(Refused::TooHigh),
                _ => None,
            },
        }
    }
}

/// Sets a limit, or changes the one there is, for a drive as its newest
/// reading has it.
#[allow(clippy::too_many_arguments)]
pub fn set(
    db: &Connection,
    machine: &str,
    drive: &Drive,
    key: &Key,
    most: u64,
    reason: &str,
    account: i64,
    now: i64,
) -> rusqlite::Result<Result<(), Refused>> {
    let row = drive.attributes.iter().find(|row| key.is(row));
    let (Some(row), true) = (row, key.allowed()) else {
        return Ok(Err(Refused::NothingToWatch));
    };
    if drive_attributes::status(row) != Status::Watch {
        return Ok(Err(Refused::NothingToWatch));
    }
    let Some(hours) = drive.power_on_hours else {
        return Ok(Err(Refused::NoHours));
    };
    let count = drive_attributes::counted(row);
    if most < count {
        return Ok(Err(Refused::TooLow(count)));
    }
    // Past these it is a failure, which no limit holds back.
    let highest = if key.name == "percentage_used" {
        MOST_WORN
    } else {
        key.scsi_most().unwrap_or(i64::MAX.unsigned_abs())
    };
    if most > highest {
        return Ok(Err(Refused::TooHigh(highest)));
    }
    let reason: String = reason
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(MAX_REASON)
        .collect();
    if reason.is_empty() {
        return Ok(Err(Refused::NoReason));
    }
    let number = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
    db.execute(
        "INSERT INTO machine_drive_limits (machine_id, device, model, attribute_id, name, most,
                                           count_then, hours_then, reason, set_by, set_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
         ON CONFLICT (machine_id, device, model, attribute_id, name)
         DO UPDATE SET most = excluded.most, count_then = excluded.count_then,
                       hours_then = excluded.hours_then, reason = excluded.reason,
                       set_by = excluded.set_by, set_at = excluded.set_at",
        (
            machine,
            &drive.device,
            &drive.model,
            key.id,
            &key.name,
            number(most),
            number(count),
            number(hours),
            reason,
            account,
            now,
        ),
    )?;
    Ok(Ok(()))
}

/// Takes a limit away; `false` when there was none.
pub fn remove(
    db: &Connection,
    machine: &str,
    device: &str,
    model: &str,
    key: &Key,
) -> rusqlite::Result<bool> {
    let gone = db.execute(
        "DELETE FROM machine_drive_limits
          WHERE machine_id = ?1 AND device = ?2 AND model = ?3 AND attribute_id = ?4 AND name = ?5",
        (machine, device, model, key.id, &key.name),
    )?;
    Ok(gone > 0)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    const DAY: i64 = 24 * 3600;

    fn row(id: u32, name: &str, raw: u64) -> Attribute {
        Attribute {
            id,
            name: name.into(),
            raw,
            ..Attribute::default()
        }
    }

    /// A drive with 8 moved sectors that has run 1000 hours.
    fn moved(count: u64, hours: u64) -> Drive {
        Drive {
            device: "/dev/sda".into(),
            model: "WD Red".into(),
            passed: Some(true),
            power_on_hours: Some(hours),
            reallocated: Some(count),
            attributes: vec![row(5, "Reallocated_Sector_Ct", count)],
            ..Drive::default()
        }
    }

    fn limit(id: u32, name: &str, most: u64, count_then: u64) -> Limit {
        Limit {
            device: "/dev/sda".into(),
            model: "WD Red".into(),
            key: Key {
                id,
                name: name.into(),
            },
            most,
            count_then,
            hours_then: 1000,
            reason: "Known".into(),
            set_by: None,
            set_at: 0,
        }
    }

    #[test]
    fn a_count_within_its_limit_is_left_alone_and_one_past_it_is_not() {
        let limits = [limit(5, "", 10, 8)];
        assert_eq!(drives::verdict(&moved(8, 1024)), Verdict::Watch);
        let within = judge(&moved(10, 1024), &limits, DAY);
        assert_eq!(within.verdict(), Verdict::Healthy);
        assert_eq!(within.within.len(), 1, "the page can say a limit is set");
        let over = judge(&moved(11, 1024), &limits, DAY);
        assert_eq!(over.verdict(), Verdict::Watch);
        assert_eq!(over.passed, [(&limits[0], 11)]);
    }

    #[test]
    fn a_limit_covers_only_its_own_reading() {
        let limits = [limit(5, "", 10, 8)];
        let mut drive = moved(8, 1024);
        drive.pending = Some(1);
        assert_eq!(judge(&drive, &limits, DAY).verdict(), Verdict::Watch);
        drive.device = "/dev/sdb".into();
        assert!(judge(&drive, &limits, DAY).within.is_empty());
    }

    #[test]
    fn what_the_drive_says_itself_always_wins() {
        let limits = [limit(5, "", 100, 8)];
        let mut failing = moved(8, 1024);
        failing.passed = Some(false);
        assert_eq!(judge(&failing, &limits, DAY).verdict(), Verdict::Failing);
        // The attribute itself fell to the drive's own threshold.
        let mut worn_out = moved(8, 1024);
        worn_out.attributes[0].value = Some(10);
        worn_out.attributes[0].threshold = Some(10);
        assert_eq!(judge(&worn_out, &limits, DAY).verdict(), Verdict::Failing);
    }

    #[test]
    fn a_swapped_twin_does_not_get_the_limit() {
        let limits = [limit(5, "", 100, 8)];
        let aside = |drive: Drive| {
            let judged = judge(&drive, &limits, DAY);
            assert_eq!(judged.verdict(), Verdict::Watch);
            judged.set_aside.len()
        };
        // Newer, much older, or fewer moved sectors than there were.
        assert_eq!(aside(moved(8, 999)), 1);
        assert_eq!(aside(moved(8, 1000 + 24 + HOURS_SLACK + 1)), 1);
        assert_eq!(aside(moved(7, 1024)), 1);
        // One that says nothing about its hours.
        let mut silent = moved(8, 0);
        silent.power_on_hours = None;
        assert_eq!(aside(silent), 1);
        // Asleep for days and caught up at once: still the same drive.
        let woken = judge(&moved(8, 1000 + 24 + HOURS_SLACK), &limits, DAY);
        assert_eq!(woken.within.len(), 1);
    }

    #[test]
    fn a_refusal_survives_the_address() {
        for why in [
            Refused::NothingToWatch,
            Refused::NoHours,
            Refused::TooLow(8),
            Refused::TooHigh(99),
            Refused::NoReason,
        ] {
            assert_eq!(Refused::from_word(&why.to_word()), Some(why));
        }
        assert_eq!(Refused::from_word("low-many"), None);
        assert_eq!(Refused::from_word("saved"), None);
    }

    #[test]
    fn waiting_sectors_may_go_down_and_keep_their_limit() {
        let limits = [limit(197, "", 4, 4)];
        let mut drive = moved(0, 1024);
        drive.pending = Some(2);
        drive.attributes = vec![row(197, "Current_Pending_Sector", 2)];
        assert_eq!(judge(&drive, &limits, DAY).within.len(), 1);
    }

    #[test]
    fn an_nvme_drives_wear_and_errors_can_have_a_limit_but_not_its_warnings() {
        let limits = [limit(0, "percentage_used", 95, 91)];
        let mut drive = moved(0, 1024);
        drive.wear_percent = Some(92);
        drive.attributes = vec![row(0, "percentage_used", 92)];
        assert_eq!(judge(&drive, &limits, DAY).verdict(), Verdict::Healthy);
        assert!(Key::of(&row(0, "media_errors", 1)).is_some());
        assert!(Key::of(&row(0, "grown_defects", 1)).is_some());
        assert!(Key::of(&row(0, "read_corrected", 1)).is_none());
        assert!(Key::of(&row(0, "critical_warning", 1)).is_none());
        assert!(Key::of(&row(0, "available_spare", 5)).is_none());
        assert!(Key::of(&row(9, "Power_On_Hours", 5)).is_none());
    }
}

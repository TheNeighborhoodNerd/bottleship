//! A name and an archive mark for a drive a host reports. A drive is its
//! host, device and model together, so a swapped drive starts fresh.

use ghostship_proto::Drive;
use rusqlite::Connection;

/// The longest name kept.
pub const MAX_LABEL: usize = 60;

/// One drive's note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub device: String,
    pub model: String,
    pub label: String,
    pub archived: bool,
}

/// Every note of one machine.
pub fn all(db: &Connection, machine: &str) -> rusqlite::Result<Vec<Note>> {
    db.prepare(
        "SELECT device, model, label, archived FROM machine_drive_notes WHERE machine_id = ?1",
    )?
    .query_map([machine], |row| {
        Ok(Note {
            device: row.get(0)?,
            model: row.get(1)?,
            label: row.get(2)?,
            archived: row.get::<_, i64>(3)? == 1,
        })
    })?
    .collect()
}

/// The note that belongs to this drive, if there is one.
pub fn of<'a>(notes: &'a [Note], drive: &Drive) -> Option<&'a Note> {
    notes
        .iter()
        .find(|note| note.device == drive.device && note.model == drive.model)
}

/// Whether the drive is archived.
pub fn archived(notes: &[Note], drive: &Drive) -> bool {
    of(notes, drive).is_some_and(|note| note.archived)
}

/// The name to show: the person's label, else the model, else the device.
pub fn title<'a>(notes: &'a [Note], drive: &'a Drive) -> &'a str {
    of(notes, drive)
        .map(|note| note.label.as_str())
        .filter(|label| !label.is_empty())
        .unwrap_or(if drive.model.is_empty() {
            &drive.device
        } else {
            &drive.model
        })
}

/// A label with its edges and line breaks cleaned off, cut to [`MAX_LABEL`].
pub fn tidy(label: &str) -> String {
    label
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(MAX_LABEL)
        .collect()
}

/// Keeps a name and the archive mark; a note with neither is removed.
pub fn set(
    db: &Connection,
    machine: &str,
    device: &str,
    model: &str,
    label: &str,
    archived: bool,
) -> rusqlite::Result<()> {
    let label = tidy(label);
    if label.is_empty() && !archived {
        db.execute(
            "DELETE FROM machine_drive_notes WHERE machine_id = ?1 AND device = ?2 AND model = ?3",
            (machine, device, model),
        )?;
        return Ok(());
    }
    db.execute(
        "INSERT INTO machine_drive_notes (machine_id, device, model, label, archived)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (machine_id, device, model)
         DO UPDATE SET label = excluded.label, archived = excluded.archived",
        (machine, device, model, label, i64::from(archived)),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drive(device: &str, model: &str) -> Drive {
        Drive {
            device: device.into(),
            model: model.into(),
            ..Drive::default()
        }
    }

    fn note(device: &str, model: &str, label: &str, archived: bool) -> Note {
        Note {
            device: device.into(),
            model: model.into(),
            label: label.into(),
            archived,
        }
    }

    #[test]
    fn a_name_wins_then_the_model_then_the_device() {
        let notes = [note("sda", "Ironwolf", "Media shelf", false)];
        assert_eq!(title(&notes, &drive("sda", "Ironwolf")), "Media shelf");
        assert_eq!(title(&notes, &drive("sdb", "Red")), "Red");
        assert_eq!(title(&notes, &drive("sdc", "")), "sdc");
    }

    #[test]
    fn a_swapped_drive_is_not_archived() {
        let notes = [note("sda", "Old", "", true)];
        assert!(archived(&notes, &drive("sda", "Old")));
        assert!(!archived(&notes, &drive("sda", "New")));
    }

    #[test]
    fn names_are_cleaned_and_cut() {
        assert_eq!(tidy("  Shelf\n 1 "), "Shelf 1");
        assert_eq!(tidy(&"x".repeat(100)).chars().count(), MAX_LABEL);
    }
}

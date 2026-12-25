//! What an admin adds to the device list by hand: notes about a device, and
//! links between two devices on the Hardware Map. Only admin pages read
//! them; [`super::Listed`] doesn't carry them, so nothing built from the
//! device list can show them by accident.

use rusqlite::{Connection, OptionalExtension};

use super::diagram::{LABEL_LETTERS, LabelRefused};

/// The longest notes about one device.
pub const MAX_NOTES_CHARS: usize = 1000;
/// The most links kept.
pub const MAX_LINKS: i64 = 500;

/// Notes as they are kept: plain lines, no blank start or end. `None` when
/// there is nothing to keep.
pub fn clean_notes(text: &str) -> Option<String> {
    let lines = text.replace("\r\n", "\n").replace('\r', "\n");
    let kept: String = lines
        .chars()
        .filter(|&c| c == '\n' || c == '\t' || !c.is_control())
        .filter(|&c| !crate::integrations::devices::invisible(c))
        .collect();
    let kept = kept.trim();
    (!kept.is_empty()).then(|| kept.to_string())
}

pub fn notes(db: &Connection, mac: &str) -> rusqlite::Result<Option<String>> {
    Ok(db
        .query_row(
            "SELECT notes FROM network_devices WHERE mac = ?1",
            [mac],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten())
}

/// Sets, or with nothing clears, a device's notes. Notes too long are
/// refused (`false`), as is a device that isn't on the list.
pub fn set_notes(db: &Connection, mac: &str, text: &str) -> rusqlite::Result<bool> {
    let notes = clean_notes(text);
    if notes
        .as_deref()
        .is_some_and(|notes| notes.chars().count() > MAX_NOTES_CHARS)
    {
        return Ok(false);
    }
    let changed = db.execute(
        "UPDATE network_devices SET notes = ?2 WHERE mac = ?1",
        (mac, notes),
    )?;
    Ok(changed == 1)
}

/// A link an admin drew, lower hardware address first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnLink {
    pub a: String,
    pub b: String,
    pub label: Option<String>,
}

/// A pair in the order it is kept.
pub fn pair<'a>(one: &'a str, other: &'a str) -> (&'a str, &'a str) {
    if one <= other {
        (one, other)
    } else {
        (other, one)
    }
}

pub fn links(db: &Connection) -> rusqlite::Result<Vec<OwnLink>> {
    let mut statement = db.prepare("SELECT a, b, label FROM network_links ORDER BY a, b")?;
    let rows = statement.query_map([], |row| {
        Ok(OwnLink {
            a: row.get(0)?,
            b: row.get(1)?,
            label: row.get(2)?,
        })
    })?;
    rows.collect()
}

/// Draws a link between two devices, or gives an existing one this label.
/// Gives whether it was saved: both must be devices, and not the same one.
pub fn add_link(
    db: &Connection,
    one: &str,
    other: &str,
    label: &str,
) -> rusqlite::Result<Result<bool, LabelRefused>> {
    let label = Some(label.trim()).filter(|text| !text.is_empty());
    if let Some(text) = label {
        if text.chars().any(char::is_control) {
            return Ok(Err(LabelRefused::NotPlainText));
        }
        if text.chars().count() > LABEL_LETTERS {
            return Ok(Err(LabelRefused::TooLong));
        }
    }
    let (a, b) = pair(one, other);
    if a == b {
        return Ok(Ok(false));
    }
    let changed = db.execute(
        "INSERT INTO network_links (a, b, label)
         SELECT ?1, ?2, ?3
          WHERE (SELECT COUNT(*) FROM network_devices WHERE mac IN (?1, ?2)) = 2
            AND (SELECT COUNT(*) FROM network_links) < ?4
         ON CONFLICT (a, b) DO UPDATE SET label = ?3",
        (a, b, label, MAX_LINKS),
    )?;
    Ok(Ok(changed > 0))
}

pub fn remove_link(db: &Connection, one: &str, other: &str) -> rusqlite::Result<()> {
    let (a, b) = pair(one, other);
    db.execute("DELETE FROM network_links WHERE a = ?1 AND b = ?2", (a, b))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    const A: &str = "02:00:00:00:00:01";
    const B: &str = "02:00:00:00:00:02";

    fn db() -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        db.execute_batch("PRAGMA foreign_keys = ON").unwrap();
        for mac in [A, B] {
            db.execute(
                "INSERT INTO network_devices (mac, known, first_seen, last_seen) VALUES (?1, 0, 1, 1)",
                [mac],
            )
            .unwrap();
        }
        db
    }

    #[test]
    fn notes_are_kept_cleaned_and_limited() {
        let db = db();
        assert!(set_notes(&db, A, " Upstairs\r\nshelf\u{202e} ").unwrap());
        assert_eq!(notes(&db, A).unwrap().as_deref(), Some("Upstairs\nshelf"));
        assert!(!set_notes(&db, A, &"x".repeat(MAX_NOTES_CHARS + 1)).unwrap());
        assert!(set_notes(&db, A, "  ").unwrap());
        assert_eq!(notes(&db, A).unwrap(), None);
    }

    #[test]
    fn a_link_is_one_for_each_pair_and_goes_with_its_device() {
        let db = db();
        assert_eq!(add_link(&db, B, A, "backup").unwrap(), Ok(true));
        assert_eq!(add_link(&db, A, B, "").unwrap(), Ok(true));
        assert_eq!(
            links(&db).unwrap(),
            [OwnLink {
                a: A.into(),
                b: B.into(),
                label: None
            }]
        );
        assert_eq!(add_link(&db, A, A, "").unwrap(), Ok(false));
        assert_eq!(
            add_link(&db, A, "02:00:00:00:00:09", "").unwrap(),
            Ok(false)
        );
        assert_eq!(
            add_link(&db, A, B, "seventeen letters").unwrap(),
            Err(LabelRefused::TooLong)
        );
        crate::network::forget(&db, B).unwrap();
        assert!(links(&db).unwrap().is_empty());
    }
}

//! A board's background picture (step s64, 64d): a PNG, JPEG or WebP, kept in
//! the database and served only to whoever may see the board.

use rusqlite::{Connection, OptionalExtension, params};

/// Where a board's picture is served (`?id=` and `&v=`).
pub const ADDRESS: &str = "/dashboard/picture";
/// The biggest picture, in bytes: 8 MB.
pub const MAX_BYTES: usize = 8 * 1024 * 1024;

/// How it is drawn; the first of each is the default.
pub const ATTACHMENTS: &[&str] = &["fixed", "scroll"];
pub const REPEATS: &[&str] = &["no-repeat", "repeat", "repeat-x", "repeat-y"];
pub const SIZES: &[&str] = &["cover", "contain"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub content_type: &'static str,
    pub data: Vec<u8>,
}

/// What kind of picture these bytes are, by what is in them, if it is one a
/// board can have.
pub fn kind(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() > MAX_BYTES {
        return None;
    }
    crate::content::picture_kind(bytes)
        .filter(|kind| matches!(*kind, "image/png" | "image/jpeg" | "image/webp"))
}

/// Keeps a picture as the board's, instead of any it had. `false`: not one a
/// board can have, or the board is gone.
pub fn write(db: &Connection, dashboard: i64, bytes: &[u8]) -> rusqlite::Result<bool> {
    let Some(kind) = kind(bytes) else {
        return Ok(false);
    };
    let there = db
        .query_row(
            "SELECT 1 FROM dashboards WHERE id = ?1",
            [dashboard],
            |_| Ok(()),
        )
        .optional()?;
    if there.is_none() {
        return Ok(false);
    }
    db.execute(
        "INSERT INTO board_pictures (dashboard_id, content_type, data, version)
         SELECT ?1, ?2, ?3, changes + 1 FROM dashboards WHERE id = ?1
         ON CONFLICT (dashboard_id) DO UPDATE SET
             content_type = excluded.content_type, data = excluded.data,
             version = max(excluded.version, board_pictures.version + 1)",
        params![dashboard, kind, bytes],
    )?;
    db.execute(
        "UPDATE dashboards SET changes = changes + 1 WHERE id = ?1",
        [dashboard],
    )?;
    Ok(true)
}

/// Removes the board's picture; `false` when it had none.
pub fn remove(db: &Connection, dashboard: i64) -> rusqlite::Result<bool> {
    let removed = db.execute(
        "DELETE FROM board_pictures WHERE dashboard_id = ?1",
        [dashboard],
    )? == 1;
    if removed {
        db.execute(
            "UPDATE dashboards SET changes = changes + 1 WHERE id = ?1",
            [dashboard],
        )?;
    }
    Ok(removed)
}

pub fn read(db: &Connection, dashboard: i64) -> rusqlite::Result<Option<Picture>> {
    let row: Option<(String, Vec<u8>)> = db
        .query_row(
            "SELECT content_type, data FROM board_pictures WHERE dashboard_id = ?1",
            [dashboard],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(row.and_then(|(content_type, data)| {
        let content_type = match content_type.as_str() {
            "image/png" => "image/png",
            "image/jpeg" => "image/jpeg",
            "image/webp" => "image/webp",
            _ => return None,
        };
        Some(Picture { content_type, data })
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_board_keeps_one_picture_and_only_a_picture() -> Result<(), Box<dyn std::error::Error>> {
        let mut db = Connection::open_in_memory()?;
        crate::db::migrate(&mut db)?;
        db.execute_batch(
            "PRAGMA foreign_keys = ON;
             INSERT INTO dashboards (id, name, position, created_at) VALUES (1, 'Home', 0, 0);",
        )?;
        let png = b"\x89PNG\r\n\x1a\nrest".to_vec();
        for bad in [
            b"<svg onload=alert(1)>".to_vec(),
            b"GIF89a".to_vec(),
            Vec::new(),
            [png.clone(), vec![0; MAX_BYTES]].concat(),
        ] {
            assert!(!write(&db, 1, &bad)?);
        }
        assert!(!write(&db, 9, &png)?, "no such board");
        let version = |db: &Connection| -> rusqlite::Result<i64> {
            db.query_row("SELECT version FROM board_pictures", [], |row| row.get(0))
        };
        assert!(write(&db, 1, &png)?);
        let first = version(&db)?;
        let jpeg = b"\xFF\xD8\xFFrest".to_vec();
        assert!(write(&db, 1, &jpeg)?);
        assert!(version(&db)? > first, "a new address");
        assert_eq!(
            read(&db, 1)?,
            Some(Picture {
                content_type: "image/jpeg",
                data: jpeg
            })
        );
        assert!(remove(&db, 1)? && !remove(&db, 1)?);
        assert_eq!(read(&db, 1)?, None);
        assert!(write(&db, 1, &png)?);
        db.execute("DELETE FROM dashboards", [])?;
        assert_eq!(read(&db, 1)?, None, "goes with its board");
        Ok(())
    }
}

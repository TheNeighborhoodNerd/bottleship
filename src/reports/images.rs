//! Pictures sent with a report (#518 task 6).
//!
//! - Up to three a report, 5 MB each as sent, PNG, JPEG or WebP, and 200 MB
//!   in all.
//! - Each is **decoded and drawn again** as a new PNG before it is saved, so
//!   hidden details (where a photo was taken, who made it) are gone, and a
//!   file that only has a picture's name is refused. The size in pixels is
//!   read from the header first, so a huge picture is refused before any of
//!   it is decoded.
//! - Seen only by the sender and admins. Never sent to Forgejo or by email.
//!   Deleted with the report (the table cascades).

use std::io::Cursor;

use image::{ImageFormat, ImageReader, Limits};
use rusqlite::{Connection, OptionalExtension, params};

use super::Viewer;

/// How a picture is sent: the kind, and never kept by a shared cache.
pub const SERVED_AS: &str = "image/png";
pub const SERVED_CACHE: &str = "private, no-store";

pub const MAX_PER_REPORT: usize = 3;
/// As sent.
pub const MAX_BYTES: usize = 5 * 1024 * 1024;
/// Everything kept, all reports together.
pub const MAX_TOTAL: i64 = 200 * 1024 * 1024;
/// What one member's own reports may keep, so one person can't use up
/// [`MAX_TOTAL`] for everyone (security review, 2026-12-14). Admins
/// adding to a report aren't counted against it.
pub const MAX_PER_MEMBER: i64 = 25 * 1024 * 1024;
/// Refused above this many pixels, before decoding (a 30-megapixel photo is fine).
pub const MAX_PIXELS: u64 = 40_000_000;
/// The long side is shrunk to this when larger.
pub const MAX_SIDE: u32 = 2400;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// Not a PNG, JPEG or WebP picture (whatever its name says).
    NotAPicture,
    /// Over 5 MB as sent.
    TooBig,
    /// More pixels than anyone needs.
    TooLarge,
    /// Three already.
    TooMany,
    /// The 200 MB kept for all pictures, or the member's own 25 MB, is used.
    NoRoom,
    /// Not their report.
    NotFound,
    /// Other pictures are being drawn and no place came free in time.
    Busy,
}

/// How many pictures may be drawn at the same moment, site wide.
const DRAWN_AT_ONCE: usize = 2;
/// How long an upload waits for a place before it is refused.
const WAIT_FOR_PLACE: std::time::Duration = std::time::Duration::from_secs(5);

/// Limits how many pictures are decoded at once, so several members sending
/// large pictures together cannot use up the memory. A place is given back
/// when its permit is dropped, also after an error or a panic.
#[derive(Clone, Debug)]
pub struct PictureGate {
    places: std::sync::Arc<tokio::sync::Semaphore>,
    wait: std::time::Duration,
}

impl Default for PictureGate {
    fn default() -> Self {
        Self {
            places: std::sync::Arc::new(tokio::sync::Semaphore::new(DRAWN_AT_ONCE)),
            wait: WAIT_FOR_PLACE,
        }
    }
}

impl PictureGate {
    /// Waits a short while for a free place; `None` when there is none.
    pub async fn hold(&self) -> Option<tokio::sync::OwnedSemaphorePermit> {
        let asking = std::sync::Arc::clone(&self.places).acquire_owned();
        tokio::time::timeout(self.wait, asking).await.ok()?.ok()
    }

    /// A free place right now, without waiting.
    pub fn try_hold(&self) -> Option<tokio::sync::OwnedSemaphorePermit> {
        std::sync::Arc::clone(&self.places).try_acquire_owned().ok()
    }
}

/// Draws a picture afresh: gives the new PNG and its size.
pub fn clean(bytes: &[u8]) -> Result<(Vec<u8>, u32, u32), Refused> {
    if bytes.len() > MAX_BYTES {
        return Err(Refused::TooBig);
    }
    let reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| Refused::NotAPicture)?;
    if !matches!(
        reader.format(),
        Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP)
    ) {
        return Err(Refused::NotAPicture);
    }
    let (width, height) = reader.into_dimensions().map_err(|_| Refused::NotAPicture)?;
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(Refused::TooLarge);
    }
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| Refused::NotAPicture)?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(width);
    limits.max_image_height = Some(height);
    // A 40-megapixel picture needs 160 MB as RGBA; with two drawn at once
    // this keeps the worst case near 512 MB on small machines.
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let mut picture = reader.decode().map_err(|_| Refused::NotAPicture)?;
    if picture.width().max(picture.height()) > MAX_SIDE {
        picture = picture.resize(MAX_SIDE, MAX_SIDE, image::imageops::FilterType::Triangle);
    }
    let (width, height) = (picture.width(), picture.height());
    let mut out = Cursor::new(Vec::new());
    picture
        .write_to(&mut out, ImageFormat::Png)
        .map_err(|_| Refused::NotAPicture)?;
    Ok((out.into_inner(), width, height))
}

fn may_see(db: &Connection, report: i64, viewer: Viewer) -> rusqlite::Result<bool> {
    let owner: Option<i64> = db
        .query_row(
            "SELECT account_id FROM reports WHERE id = ?1",
            [report],
            |row| row.get(0),
        )
        .optional()?;
    Ok(match (owner, viewer) {
        (Some(owner), Viewer::Member(account)) => owner == account,
        (Some(_), Viewer::Admin(_)) => true,
        (None, _) => false,
    })
}

/// Whether the viewer may add another picture to this report: it is theirs
/// (or they are an admin) and it has fewer than [`MAX_PER_REPORT`]. Cheap,
/// so it can run before the picture is decoded.
pub fn may_add(
    db: &Connection,
    report: i64,
    viewer: Viewer,
) -> rusqlite::Result<Result<(), Refused>> {
    if !may_see(db, report, viewer)? {
        return Ok(Err(Refused::NotFound));
    }
    let count: i64 = db.query_row(
        "SELECT COUNT(*) FROM report_images WHERE report_id = ?1",
        [report],
        |row| row.get(0),
    )?;
    if usize::try_from(count).unwrap_or(usize::MAX) >= MAX_PER_REPORT {
        return Ok(Err(Refused::TooMany));
    }
    Ok(Ok(()))
}

/// Keeps a picture that [`clean`] already drew again. The rules are checked
/// again here, because the database was free in between. Decoding is slow,
/// so callers run [`clean`] on their own thread and never inside the one
/// database call that writes for the whole site.
pub fn store(
    db: &Connection,
    report: i64,
    viewer: Viewer,
    drawn: &(Vec<u8>, u32, u32),
    now: i64,
) -> rusqlite::Result<Result<i64, Refused>> {
    if let Err(refused) = may_add(db, report, viewer)? {
        return Ok(Err(refused));
    }
    let (png, width, height) = drawn;
    let used: i64 = db.query_row(
        "SELECT COALESCE(SUM(length(png)), 0) FROM report_images",
        [],
        |row| row.get(0),
    )?;
    let size = i64::try_from(png.len()).unwrap_or(i64::MAX);
    if used.saturating_add(size) > MAX_TOTAL {
        return Ok(Err(Refused::NoRoom));
    }
    if let Viewer::Member(account) = viewer {
        let theirs: i64 = db.query_row(
            "SELECT COALESCE(SUM(length(i.png)), 0) FROM report_images i
             JOIN reports r ON r.id = i.report_id WHERE r.account_id = ?1",
            [account],
            |row| row.get(0),
        )?;
        if theirs.saturating_add(size) > MAX_PER_MEMBER {
            return Ok(Err(Refused::NoRoom));
        }
    }
    db.execute(
        "INSERT INTO report_images (report_id, png, width, height, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![report, png, width, height, now],
    )?;
    Ok(Ok(db.last_insert_rowid()))
}

/// Adds a picture to a report the viewer can see (a member: their own):
/// [`may_add`], [`clean`], [`store`] in one go.
pub fn add(
    db: &Connection,
    report: i64,
    viewer: Viewer,
    sent: &[u8],
    now: i64,
) -> rusqlite::Result<Result<i64, Refused>> {
    if let Err(refused) = may_add(db, report, viewer)? {
        return Ok(Err(refused));
    }
    let drawn = match clean(sent) {
        Ok(done) => done,
        Err(refused) => return Ok(Err(refused)),
    };
    store(db, report, viewer, &drawn, now)
}

/// The picture's PNG, if the viewer may see its report.
pub fn get(db: &Connection, id: i64, viewer: Viewer) -> rusqlite::Result<Option<Vec<u8>>> {
    let found: Option<(i64, Vec<u8>)> = db
        .query_row(
            "SELECT report_id, png FROM report_images WHERE id = ?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    match found {
        Some((report, png)) if may_see(db, report, viewer)? => Ok(Some(png)),
        _ => Ok(None),
    }
}

/// The ids of a report's pictures, in the order they were added.
pub fn ids(db: &Connection, report: i64) -> rusqlite::Result<Vec<i64>> {
    db.prepare("SELECT id FROM report_images WHERE report_id = ?1 ORDER BY id")?
        .query_map([report], |row| row.get(0))?
        .collect()
}

/// Every report's picture ids (for the admin inbox).
pub fn all_ids(db: &Connection) -> rusqlite::Result<std::collections::HashMap<i64, Vec<i64>>> {
    let mut map: std::collections::HashMap<i64, Vec<i64>> = std::collections::HashMap::new();
    let mut statement = db.prepare("SELECT report_id, id FROM report_images ORDER BY id")?;
    for row in statement.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)))? {
        let (report, id) = row?;
        map.entry(report).or_default().push(id);
    }
    Ok(map)
}

#[cfg(test)]
#[path = "images_tests.rs"]
mod tests;

//! Homarr-style boards (roadmap step 48, `s64`: f157 to f162).
//!
//! A board is a dashboard drawn on a grid of square cells. It has layouts
//! (one per screen size: Mobile from 0 px, Base, and any custom ones), tabs
//! (up to [`MAX_TABS`]) and containers inside them, and items: every item has
//! a place in every layout. What Homarr does, and so what this follows, is in
//! docs/plans/reference/2026-11-21-homarr-2.14-dissection.md; the plan is
//! an unpublished planning note.
//!
//! The tables are step 9's, grown (migration 0076): a board is a row of
//! `dashboards` and an item a row of `tiles`, with the same ids, so widget
//! results, sealed keys, number history and icons carry on as they were.
//!
//! This first part (64a) has the grid rules ([`grid`]) and turns step 9's
//! dashboards into boards ([`convert_dashboards`]).

pub mod acts;
pub mod apps;
pub mod card_height;
pub mod columns;
pub mod edits;
pub mod faces;
pub mod grid;
pub mod line_pictures;
pub mod look;
pub mod notes;
pub mod pictures;
pub mod reads;
pub mod save;
pub mod shape;
pub mod store;
pub mod widgets;
pub mod world_map;

use rusqlite::{Connection, OptionalExtension, Transaction, params};

use grid::Rect;

/// Most tabs a board has (Homarr's limit too).
pub const MAX_TABS: usize = 5;
/// Columns of the Mobile layout every board has.
pub const MOBILE_COLUMNS: u16 = 3;
/// Columns of a new board's Base layout. Twice the ten a kind's usual size is
/// given in, so a card can be sized in halves of what it was.
pub const BASE_COLUMNS: u16 = 20;
/// Where Base starts, in CSS pixels: below this the Mobile layout is used.
pub const BASE_BREAKPOINT: u16 = 768;
/// Longest board address (`/dashboards/<slug>`), in characters.
pub const MAX_SLUG_CHARS: usize = 60;

/// Step 9's grid had four columns of rectangles about twice as wide as tall.
/// A converted board's Base has twice as many square columns, and a tile is
/// twice as wide as it was, so it keeps its shape and its share of the row.
const CONVERTED_BASE_COLUMNS: u16 = 8;
const CONVERTED_WIDTH_FACTOR: u16 = 2;

/// Tiles made on step 9's admin form are twice as wide here, like converted ones.
pub const OLD_FORM_WIDTH_FACTOR: u16 = CONVERTED_WIDTH_FACTOR;

/// A board address made from its name: `Media & More` → `media-more`.
/// Falls back to `board-<id>` for a name with no plain letters.
fn slug_for(name: &str, id: i64) -> String {
    // Leaves room for a "-<n>" that makes it unique.
    let slug: String = crate::content::slugify(name)
        .chars()
        .take(MAX_SLUG_CHARS - 6)
        .collect();
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() {
        format!("board-{id}")
    } else {
        slug.to_string()
    }
}

/// Turns step 9's dashboards into boards, once, inside migration 0076's
/// transaction (see db.rs): each gets an address, a Mobile and a Base layout
/// and one tab, "Home", and each of its tiles a place in both layouts, in the
/// old order, at the first free cell. Tiles keep their kind and settings.
pub(crate) fn convert_dashboards(transaction: &Transaction<'_>) -> rusqlite::Result<()> {
    let dashboards: Vec<(i64, String)> = {
        let mut statement =
            transaction.prepare("SELECT id, name FROM dashboards ORDER BY position, id")?;
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?
    };
    for (dashboard, name) in dashboards {
        let tab = set_up(transaction, dashboard, &name, CONVERTED_BASE_COLUMNS)?;
        place_old_tiles(transaction, dashboard, tab)?;
    }
    apps::convert_app_tiles(transaction)?;
    Ok(())
}

/// The highest dashboard number ever given out, so far as it is kept.
const HIGHEST_NUMBER: &str = "dashboards.highest_number";

/// The number for a new dashboard: never one an earlier dashboard had, or a
/// saved link to the deleted one would open the new one.
pub fn next_number(db: &Connection) -> rusqlite::Result<i64> {
    db.query_row(
        "SELECT 1 + MAX(
             COALESCE((SELECT MAX(id) FROM dashboards), 0),
             COALESCE((SELECT CAST(value AS INTEGER) FROM settings WHERE key = ?1), 0))",
        [HIGHEST_NUMBER],
        |row| row.get(0),
    )
}

/// Keeps a number that was given out, or is about to be freed.
pub fn keep_number(db: &Connection, number: i64) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET value = excluded.value,
             updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         WHERE CAST(settings.value AS INTEGER) < CAST(excluded.value AS INTEGER)",
        (HIGHEST_NUMBER, number.to_string()),
    )?;
    Ok(())
}

/// Gives a new board (made on the admin pages) its address, its Mobile and
/// Base layouts and its first tab. Call it in the transaction that made the
/// `dashboards` row.
pub fn set_up_new_board(db: &Connection, dashboard: i64, name: &str) -> rusqlite::Result<()> {
    set_up(db, dashboard, name, BASE_COLUMNS).map(|_| ())
}

/// A free address for a board: its name's slug, else with `-2`, `-3`…
fn free_slug(db: &Connection, dashboard: i64, name: &str) -> rusqlite::Result<String> {
    let base = slug_for(name, dashboard);
    let mut slug = base.clone();
    let mut number = 2;
    while db
        .query_row(
            // Free on the board's own site (step 48b).
            "SELECT 1 FROM dashboards WHERE slug = ?1 AND id != ?2
                AND hub_site_id = (SELECT hub_site_id FROM dashboards WHERE id = ?2)",
            params![slug, dashboard],
            |_| Ok(()),
        )
        .optional()?
        .is_some()
    {
        slug = format!("{base}-{number}");
        number += 1;
    }
    Ok(slug)
}

/// The address, the two layouts every board has, and a "Home" tab, whose id
/// is returned.
fn set_up(db: &Connection, dashboard: i64, name: &str, base_columns: u16) -> rusqlite::Result<i64> {
    let slug = free_slug(db, dashboard, name)?;
    db.execute(
        "UPDATE dashboards SET slug = ?1, changes = changes + 1 WHERE id = ?2",
        params![slug, dashboard],
    )?;
    db.execute(
        "INSERT INTO board_layouts (dashboard_id, name, role, breakpoint, columns, from_base)
         VALUES (?1, 'Mobile', 'mobile', 0, ?2, 1)",
        params![dashboard, MOBILE_COLUMNS],
    )?;
    db.execute(
        "INSERT INTO board_layouts (dashboard_id, name, role, breakpoint, columns, from_base)
         VALUES (?1, 'Base', 'base', ?2, ?3, 0)",
        params![dashboard, BASE_BREAKPOINT, base_columns],
    )?;
    db.execute(
        "INSERT INTO board_sections (dashboard_id, kind, name, position) VALUES (?1, 'tab', 'Home', 0)",
        params![dashboard],
    )?;
    Ok(db.last_insert_rowid())
}

/// Places a converted board's tiles, in the old order, at the first free
/// cell of Base (twice as wide as they were), and Mobile made from Base.
fn place_old_tiles(db: &Connection, dashboard: i64, tab: i64) -> rusqlite::Result<()> {
    let layout = |role: &str| -> rusqlite::Result<i64> {
        db.query_row(
            "SELECT id FROM board_layouts WHERE dashboard_id = ?1 AND role = ?2",
            params![dashboard, role],
            |row| row.get(0),
        )
    };
    let (base, mobile) = (layout("base")?, layout("mobile")?);

    let tiles: Vec<(i64, u16, u16)> = {
        let mut statement = db.prepare(
            "SELECT id, width, height FROM tiles WHERE dashboard_id = ?1 ORDER BY position, id",
        )?;
        statement
            .query_map([dashboard], |row| {
                let width: i64 = row.get(1)?;
                let height: i64 = row.get(2)?;
                Ok((row.get(0)?, cells(width), cells(height)))
            })?
            .collect::<rusqlite::Result<_>>()?
    };

    let mut base_places: Vec<Rect> = Vec::with_capacity(tiles.len());
    for &(_, width, height) in &tiles {
        let w = (width * CONVERTED_WIDTH_FACTOR).min(CONVERTED_BASE_COLUMNS);
        let place = grid::first_free(&base_places, CONVERTED_BASE_COLUMNS, w, height, None)
            .unwrap_or(Rect::new(0, 0, 1, 1));
        base_places.push(place);
    }
    let mobile_places = grid::project(&base_places, MOBILE_COLUMNS);

    let mut insert = db.prepare(
        "INSERT INTO board_item_places (tile_id, layout_id, section_id, x, y, w, h)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?;
    for (index, &(tile, _, _)) in tiles.iter().enumerate() {
        for (layout, place) in [(base, base_places[index]), (mobile, mobile_places[index])] {
            insert.execute(params![
                tile, layout, tab, place.x, place.y, place.w, place.h
            ])?;
        }
    }
    Ok(())
}

/// A stored width or height as cells: 1 to [`grid::MAX_CELLS`].
fn cells(stored: i64) -> u16 {
    u16::try_from(stored.clamp(1, i64::from(grid::MAX_CELLS))).unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_come_from_names() -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(slug_for("Media & More", 3), "media-more");
        assert_eq!(slug_for("ÄÖÜ", 7), "board-7");
        assert_eq!(slug_for("", 1), "board-1");
        assert!(slug_for(&"a".repeat(200), 1).len() <= MAX_SLUG_CHARS - 6);
        Ok(())
    }

    /// A database from before step 48 with two dashboards (one named so
    /// that it has no plain letters, two with the same name) comes out with
    /// every tile placed, in both layouts, in its old order (gaps filled), overlapping
    /// nothing, and with its widget's data untouched.
    #[test]
    fn old_dashboards_become_boards() -> Result<(), Box<dyn std::error::Error>> {
        let mut connection = rusqlite::Connection::open_in_memory()?;
        crate::db::migrate_to(&mut connection, 85)?;
        connection.execute_batch(
            "INSERT INTO dashboards (id, name, position, created_at) VALUES
                 (1, 'Media', 0, 0), (2, 'Media', 1, 0), (3, '???', 2, 0);
             INSERT INTO tiles (id, dashboard_id, position, kind, title, width, height) VALUES
                 (10, 1, 0, 'app', 'Jellyfin', 1, 1),
                 (11, 1, 1, 'clock', 'Time', 4, 1),
                 (12, 1, 2, 'note', 'Hello', 2, 3),
                 (13, 1, 3, 'link', 'Docs', 3, 2),
                 (14, 1, 4, 'widget', 'Pi-hole', 1, 2),
                 (20, 2, 0, 'clock', 'Time', 1, 1);
             INSERT INTO widgets (tile_id, service, fetch_from, result) VALUES
                 (14, 'pihole', 'http://pi.hole', '{\"kept\":true}');",
        )?;
        crate::db::migrate(&mut connection)?;

        let slugs: Vec<String> = connection
            .prepare("SELECT slug FROM dashboards ORDER BY id")?
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        assert_eq!(slugs, ["media", "media-2", "board-3"]);

        let result: String =
            connection.query_row("SELECT result FROM widgets WHERE tile_id = 14", [], |row| {
                row.get(0)
            })?;
        assert_eq!(result, r#"{"kept":true}"#);

        for (role, columns) in [("base", CONVERTED_BASE_COLUMNS), ("mobile", MOBILE_COLUMNS)] {
            let places: Vec<(i64, Rect)> = connection
                .prepare(
                    "SELECT p.tile_id, p.x, p.y, p.w, p.h FROM board_item_places p
                     JOIN board_layouts l ON l.id = p.layout_id
                     JOIN board_sections s ON s.id = p.section_id AND s.kind = 'tab'
                     WHERE l.dashboard_id = 1 AND l.role = ?1 AND l.columns = ?2
                     ORDER BY p.tile_id",
                )?
                .query_map(params![role, columns], |row| {
                    Ok((
                        row.get(0)?,
                        Rect::new(row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?),
                    ))
                })?
                .collect::<rusqlite::Result<_>>()?;
            let ids: Vec<i64> = places.iter().map(|(id, _)| *id).collect();
            assert_eq!(ids, [10, 11, 12, 13, 14], "{role}");
            let rects: Vec<Rect> = places.iter().map(|(_, rect)| *rect).collect();
            assert_eq!(
                grid::check(&rects, columns, None),
                Ok(()),
                "{role}: {rects:?}"
            );
            // The old order is the placing order, so gaps get filled: on
            // Base the 1×2 Pi-hole tile goes beside the tall note, above
            // "Docs", and Mobile, made from Base in Base's reading order,
            // keeps that order.
            let expected: &[usize] = &[0, 1, 2, 4, 3];
            assert_eq!(grid::reading_order(&rects), expected, "{role}: {rects:?}");
        }
        // The first tile, 1 wide before, is 2 cells wide on Base.
        let first: (i64, i64) = connection.query_row(
            "SELECT p.w, p.h FROM board_item_places p JOIN board_layouts l ON l.id = p.layout_id
             WHERE p.tile_id = 10 AND l.role = 'base'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        assert_eq!(first, (2, 1));
        Ok(())
    }

    #[test]
    fn stored_sizes_become_cells() -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(cells(0), 1);
        assert_eq!(cells(3), 3);
        assert_eq!(cells(99), grid::MAX_CELLS);
        Ok(())
    }
}

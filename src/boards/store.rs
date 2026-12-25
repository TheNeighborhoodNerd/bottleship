//! Reading a board for an edit-mode save and writing a checked save
//! (step s64, 64b). Both run inside the save's one transaction, so the
//! "changed since the page was drawn" check can't race another save.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;

use super::grid;
use super::save::{Checked, Existing, ExistingLayout, Ref};
use crate::hub_site::HubSiteId;

/// The board as a save needs to know it, or `None` if it doesn't exist.
pub fn read_existing(db: &Connection, dashboard: i64) -> rusqlite::Result<Option<Existing>> {
    let Some(changes) = db
        .query_row(
            "SELECT changes FROM dashboards WHERE id = ?1",
            [dashboard],
            |row| row.get(0),
        )
        .optional()?
    else {
        return Ok(None);
    };
    let layouts = db
        .prepare("SELECT id, columns, role, from_base FROM board_layouts WHERE dashboard_id = ?1 ORDER BY breakpoint")?
        .query_map([dashboard], |row| {
            let role: String = row.get(2)?;
            let from_base: i64 = row.get(3)?;
            Ok(ExistingLayout {
                id: row.get(0)?,
                columns: row.get(1)?,
                is_base: role == "base",
                from_base: from_base == 1 && role != "base",
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut tabs = HashSet::new();
    let mut containers = HashSet::new();
    let mut statement =
        db.prepare("SELECT id, kind FROM board_sections WHERE dashboard_id = ?1")?;
    let mut rows = statement.query([dashboard])?;
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let kind: String = row.get(1)?;
        if kind == "tab" {
            tabs.insert(id);
        } else {
            containers.insert(id);
        }
    }
    let items = db
        .prepare("SELECT id, kind FROM tiles WHERE dashboard_id = ?1")?
        .query_map([dashboard], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<HashMap<i64, String>>>()?;
    Ok(Some(Existing {
        board: dashboard,
        changes,
        layouts,
        tabs,
        containers,
        items,
    }))
}

/// What an app or link card opens: address, picture, board app.
type Opens = (String, Option<String>, Option<i64>);

/// A notebook's words are its tile's body (as step 9's form keeps them), not
/// an option: takes them out of the options about to be stored.
fn take_content(options: &serde_json::Map<String, Value>) -> (String, Option<String>) {
    let mut options = options.clone();
    let content = match options.remove(super::notes::CONTENT) {
        Some(Value::String(words)) => Some(words),
        _ => None,
    };
    (Value::Object(options).to_string(), content)
}

/// Puts a notebook's words among its options, as its form shows them.
pub fn put_content(kind: &str, options: &mut serde_json::Map<String, Value>, body: &str) {
    if kind == "note" {
        options.insert(
            super::notes::CONTENT.to_string(),
            Value::String(body.to_string()),
        );
    }
}

/// Writes a checked save: tabs, containers and items as listed (new ones
/// made), the rest removed, every place replaced, and the board's change
/// counter moved on. Call inside the transaction that read [`Existing`].
/// Answers the number each item has now.
pub fn apply(
    db: &Connection,
    dashboard: i64,
    checked: &Checked,
) -> rusqlite::Result<HashMap<Ref, i64>> {
    // Sections (tabs and containers) and items are numbered in different
    // tables, so each has its own list.
    let mut ids: HashMap<Ref, i64> = HashMap::new();
    let mut item_ids: HashMap<Ref, i64> = HashMap::new();

    for (position, (id, name)) in checked.tabs.iter().enumerate() {
        let number = upsert_section(db, dashboard, id, "tab", name, position, "{}")?;
        ids.insert(id.clone(), number);
    }
    let tabs = checked.tabs.len();
    for (index, container) in checked.containers.iter().enumerate() {
        let options = Value::Object(container.options.clone()).to_string();
        let number = upsert_section(
            db,
            dashboard,
            &container.id,
            "container",
            &container.name,
            tabs + index,
            &options,
        )?;
        ids.insert(container.id.clone(), number);
    }
    for &section in &checked.removed_sections {
        db.execute(
            "DELETE FROM board_sections WHERE id = ?1 AND dashboard_id = ?2",
            params![section, dashboard],
        )?;
    }
    // Who may see each copy's original, before any original is removed.
    let mut access_of: HashMap<i64, (String, String, Vec<i64>)> = HashMap::new();
    // And what a copied app or link card opens, with its picture.
    let mut opens_of: HashMap<i64, Opens> = HashMap::new();
    for original in checked.items.iter().filter_map(|item| item.copy_of) {
        let (visibility, min_rank) = db.query_row(
            "SELECT visibility, min_rank FROM tiles WHERE id = ?1 AND dashboard_id = ?2",
            params![original, dashboard],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let groups = db
            .prepare("SELECT group_id FROM tile_groups WHERE tile_id = ?1")?
            .query_map([original], |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<i64>>>()?;
        access_of.insert(original, (visibility, min_rank, groups));
        opens_of.insert(
            original,
            db.query_row(
                "SELECT address, icon, board_app_id FROM tiles WHERE id = ?1",
                [original],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )?,
        );
    }
    for &tile in &checked.removed_items {
        db.execute(
            "DELETE FROM tiles WHERE id = ?1 AND dashboard_id = ?2",
            params![tile, dashboard],
        )?;
    }

    let base = db.query_row(
        "SELECT id FROM board_layouts WHERE dashboard_id = ?1 AND role = 'base'",
        [dashboard],
        |row| row.get::<_, i64>(0),
    )?;
    for item in &checked.items {
        let base_rect = item
            .places
            .iter()
            .find(|(layout, _)| *layout == base)
            .map_or(grid::Rect::new(0, 0, 1, 1), |(_, rect)| *rect);
        let number = match (&item.id, &item.content) {
            (Ref::Old(number), Some((_, title, options))) => {
                let (options, content) = take_content(options);
                db.execute(
                    "UPDATE tiles SET title = ?1, options = ?2, body = COALESCE(?5, body)
                         WHERE id = ?3 AND dashboard_id = ?4",
                    params![title, options, number, dashboard, content],
                )?;
                if let Some(address) = &item.address {
                    db.execute(
                        "UPDATE tiles SET address = ?1
                          WHERE id = ?2 AND dashboard_id = ?3 AND kind = 'link'",
                        params![address, number, dashboard],
                    )?;
                }
                *number
            }
            (Ref::Old(number), None) => *number,
            (Ref::New(_), Some((kind, title, options))) => {
                let (options, content) = take_content(options);
                db.execute(
                    "INSERT INTO tiles (dashboard_id, kind, title, options, width, height, body)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, COALESCE(?7, ''))",
                    params![
                        dashboard,
                        kind,
                        title,
                        options,
                        base_rect.w,
                        base_rect.h,
                        content
                    ],
                )?;
                let number = db.last_insert_rowid();
                if matches!(kind.as_str(), "app" | "link")
                    && let Some((address, icon, app)) =
                        item.copy_of.and_then(|original| opens_of.get(&original))
                {
                    db.execute(
                        "UPDATE tiles SET address = ?1, icon = ?2, board_app_id = ?3
                          WHERE id = ?4",
                        params![address, icon, app, number],
                    )?;
                }
                if let Some(address) = &item.address {
                    db.execute(
                        "UPDATE tiles SET address = ?1 WHERE id = ?2",
                        params![address, number],
                    )?;
                }
                // The app's own name, address and picture; [`missing_apps`]
                // has checked it is one of this site's.
                if let Some(app) = item.app {
                    db.execute(
                        "UPDATE tiles SET board_app_id = a.id, title = a.name,
                                address = a.address, icon = a.icon
                           FROM board_apps a WHERE a.id = ?1 AND tiles.id = ?2",
                        params![app, number],
                    )?;
                }
                if let Some((visibility, min_rank, groups)) =
                    item.copy_of.and_then(|original| access_of.get(&original))
                {
                    db.execute(
                        "UPDATE tiles SET visibility = ?1, min_rank = ?2 WHERE id = ?3",
                        params![visibility, min_rank, number],
                    )?;
                    for group in groups {
                        db.execute(
                            "INSERT INTO tile_groups (tile_id, group_id) VALUES (?1, ?2)",
                            params![number, group],
                        )?;
                    }
                }
                number
            }
            // The check refuses a new item without content.
            (Ref::New(_), None) => continue,
        };
        item_ids.insert(item.id.clone(), number);
    }

    // Places: all replaced. Parents are numbers now that new ones exist.
    for container in &checked.containers {
        let (Some(&section), Some(&parent)) = (ids.get(&container.id), ids.get(&container.parent))
        else {
            continue;
        };
        db.execute(
            "DELETE FROM board_section_places WHERE section_id = ?1",
            [section],
        )?;
        for (layout, rect) in &container.places {
            db.execute(
                "INSERT INTO board_section_places (section_id, layout_id, parent_id, x, y, w, h)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![section, layout, parent, rect.x, rect.y, rect.w, rect.h],
            )?;
        }
    }
    for item in &checked.items {
        let (Some(&tile), Some(&parent)) = (item_ids.get(&item.id), ids.get(&item.parent)) else {
            continue;
        };
        db.execute("DELETE FROM board_item_places WHERE tile_id = ?1", [tile])?;
        for (layout, rect) in &item.places {
            db.execute(
                "INSERT INTO board_item_places (tile_id, layout_id, section_id, x, y, w, h)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![tile, layout, parent, rect.x, rect.y, rect.w, rect.h],
            )?;
        }
    }

    // Step 9's pages still read `position`: keep it in Base's reading order.
    let rects: Vec<grid::Rect> = checked
        .items
        .iter()
        .map(|item| {
            item.places
                .iter()
                .find(|(layout, _)| *layout == base)
                .map_or(grid::Rect::new(0, 0, 1, 1), |(_, rect)| *rect)
        })
        .collect();
    for (position, index) in grid::reading_order(&rects).into_iter().enumerate() {
        if let Some(&tile) = item_ids.get(&checked.items[index].id) {
            db.execute(
                "UPDATE tiles SET position = ?1 WHERE id = ?2",
                params![i64::try_from(position).unwrap_or(i64::MAX), tile],
            )?;
        }
    }

    db.execute(
        "UPDATE dashboards SET changes = changes + 1 WHERE id = ?1",
        [dashboard],
    )?;
    Ok(item_ids)
}

/// The new app cards of a checked save whose app isn't one of the board
/// apps of this board's site.
pub fn missing_apps(
    db: &Connection,
    site: HubSiteId,
    checked: &Checked,
) -> rusqlite::Result<Vec<Ref>> {
    let mut missing = Vec::new();
    for item in &checked.items {
        let Some(app) = item.app else { continue };
        let there = db
            .query_row(
                "SELECT 1 FROM board_apps WHERE id = ?1 AND hub_site_id = ?2",
                (app, site),
                |_| Ok(()),
            )
            .optional()?;
        if there.is_none() {
            missing.push(item.id.clone());
        }
    }
    Ok(missing)
}

/// What checking the connections a save would newly show found.
#[derive(Debug, Default)]
pub struct NewConnections {
    pub refused: Vec<(Ref, super::widgets::OptionRefused)>,
    /// Items that now show something kept to admins unless an admin says
    /// otherwise.
    pub private: Vec<Ref>,
}

/// The items of a checked save that would show connections their stored
/// selves (or the items they copy) don't, checked exactly as an item's
/// settings page checks them: the admin needs two-factor, and each must be
/// an app this kind shows.
pub fn new_connections(
    db: &Connection,
    dashboard: i64,
    checked: &Checked,
    two_step: bool,
) -> rusqlite::Result<NewConnections> {
    use super::reads::NewChoice;
    let mut found = NewConnections::default();
    for item in &checked.items {
        let Some((kind, _, options)) = &item.content else {
            continue;
        };
        let chosen = super::reads::chosen(options);
        if chosen.is_empty() && crate::dashboards::graph::saved(options).is_empty() {
            // Bottleship's own items show what only admins should see: a
            // new one starts for admins only, and an admin can open it up.
            if super::reads::local_starts_private(kind) && matches!(item.id, Ref::New(_)) {
                found.private.push(item.id.clone());
            }
            continue;
        }
        let stored = match (&item.id, item.copy_of) {
            (Ref::Old(number), _) => Some(*number),
            (Ref::New(_), original) => original,
        };
        let before: Option<String> = match stored {
            None => None,
            Some(number) => db
                .query_row(
                    "SELECT options FROM tiles WHERE id = ?1 AND dashboard_id = ?2",
                    params![number, dashboard],
                    |row| row.get(0),
                )
                .optional()?,
        };
        let before = match before.as_deref().map(serde_json::from_str) {
            Some(Ok(Value::Object(options))) => options,
            _ => serde_json::Map::new(),
        };
        // The check knows every kind by now.
        let Some(definition) = super::widgets::definition(kind) else {
            continue;
        };
        let ids = super::reads::chosen(&before);
        for checked in [
            super::reads::check_new(db, definition, options, &ids, two_step)?,
            super::reads::check_new_graphs(definition, options, &before, two_step),
        ] {
            match checked {
                NewChoice::Refused(refused) => found.refused.push((item.id.clone(), refused)),
                NewChoice::Fine { private: true } => found.private.push(item.id.clone()),
                NewChoice::Fine { private: false } => {}
            }
        }
    }
    Ok(found)
}

/// One item's settings, for its settings page: its board, kind, title and
/// stored options. `None` when there is no such item, or its board is on
/// another site.
pub fn read_item(
    db: &Connection,
    site: HubSiteId,
    tile: i64,
) -> rusqlite::Result<Option<(i64, String, String, Value)>> {
    let row: Option<(i64, String, String, String, String)> = db
        .query_row(
            "SELECT t.dashboard_id, t.kind, t.title, t.options, t.body FROM tiles t
             JOIN dashboards d ON d.id = t.dashboard_id
             WHERE t.id = ?1 AND d.hub_site_id = ?2",
            (tile, site),
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .optional()?;
    Ok(row.map(|(board, kind, title, options, body)| {
        let mut options =
            serde_json::from_str(&options).unwrap_or(Value::Object(serde_json::Map::new()));
        if let Value::Object(options) = &mut options {
            put_content(&kind, options, &body);
        }
        (board, kind, title, options)
    }))
}

/// Saves an item's checked title and options, and moves its board's change
/// counter on (an open edit mode then knows the board changed).
pub fn write_item(
    db: &Connection,
    tile: i64,
    title: &str,
    options: &serde_json::Map<String, Value>,
) -> rusqlite::Result<bool> {
    let (options, content) = take_content(options);
    let changed = db.execute(
        "UPDATE tiles SET title = ?1, options = ?2, body = COALESCE(?4, body) WHERE id = ?3",
        params![title, options, tile, content],
    )?;
    if changed == 1 {
        db.execute(
            "UPDATE dashboards SET changes = changes + 1
             WHERE id = (SELECT dashboard_id FROM tiles WHERE id = ?1)",
            [tile],
        )?;
    }
    Ok(changed == 1)
}

/// Ticks one of a notebook's boxes, if its words are still the ones it was
/// drawn from and its settings allow it. `Ok(None)`: nothing was changed.
/// Returns the item's board and title.
pub fn tick_task(
    db: &Connection,
    site: HubSiteId,
    tile: i64,
    task: usize,
    seen: &str,
) -> rusqlite::Result<Option<(i64, String)>> {
    let Some((board, kind, title, Value::Object(options))) = read_item(db, site, tile)? else {
        return Ok(None);
    };
    let words = options
        .get(super::notes::CONTENT)
        .and_then(Value::as_str)
        .unwrap_or("");
    if kind != "note" || !super::faces::note_ticking(&options) || super::notes::seen(words) != seen
    {
        return Ok(None);
    }
    let Some(changed) = super::notes::tick(words, task) else {
        return Ok(None);
    };
    // The board's change counter stays: edit mode keeps an item's words
    // unless it sends new ones, so an open edit isn't turned away for this.
    db.execute(
        "UPDATE tiles SET body = ?1 WHERE id = ?2",
        params![changed, tile],
    )?;
    Ok(Some((board, title)))
}

fn upsert_section(
    db: &Connection,
    dashboard: i64,
    id: &Ref,
    kind: &str,
    name: &str,
    position: usize,
    options: &str,
) -> rusqlite::Result<i64> {
    let position = i64::try_from(position).unwrap_or(i64::MAX);
    match id {
        Ref::Old(number) => {
            db.execute(
                "UPDATE board_sections SET name = ?1, position = ?2, options = ?3
                 WHERE id = ?4 AND dashboard_id = ?5 AND kind = ?6",
                params![name, position, options, number, dashboard, kind],
            )?;
            Ok(*number)
        }
        Ref::New(_) => {
            db.execute(
                "INSERT INTO board_sections (dashboard_id, kind, name, position, options)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![dashboard, kind, name, position, options],
            )?;
            Ok(db.last_insert_rowid())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::save::{self, SaveBoard};
    use super::*;
    use serde_json::json;

    /// A converted board, saved through edit mode: a tab and a clock added,
    /// a tile moved, one removed; read back, the shape is as saved.
    #[test]
    fn a_checked_save_is_written_and_reads_back() -> Result<(), Box<dyn std::error::Error>> {
        let mut connection = Connection::open_in_memory()?;
        crate::db::migrate_to(&mut connection, 85)?;
        connection.execute_batch(
            "INSERT INTO dashboards (id, name, position, created_at) VALUES (1, 'Home', 0, 0);
             INSERT INTO tiles (id, dashboard_id, position, kind, title, width, height) VALUES
                 (10, 1, 0, 'note', 'Keep', 1, 1), (11, 1, 1, 'note', 'Drop', 1, 1);",
        )?;
        crate::db::migrate(&mut connection)?;
        let transaction = connection.transaction()?;
        let existing = read_existing(&transaction, 1)?.ok_or("no board")?;
        let tab = *existing.tabs.iter().next().ok_or("no tab")?;
        let (mobile, base) = (existing.layouts[0].id, existing.layouts[1].id);
        let place = |layout: i64, parent: Value, x: u16, w: u16| json!({"layout": layout, "parent": parent, "x": x, "y": 0, "w": w, "h": 1});
        let saved: SaveBoard = serde_json::from_value(json!({
            "board": 1, "changes": existing.changes,
            "tabs": [{"id": tab, "name": "Home"}, {"id": "n1", "name": "Clocks"}],
            "containers": [],
            "items": [
                {"id": 10, "places": [place(mobile, json!(tab), 1, 2), place(base, json!(tab), 6, 2)]},
                {"id": "n2", "kind": "clock", "title": "Tokyo", "options": {"timezone": "Asia/Tokyo", "useCustomTimezone": true},
                 "places": [place(mobile, json!("n1"), 0, 3), place(base, json!("n1"), 0, 2)]}
            ]
        }))?;
        let checked = save::check(&saved, &existing).map_err(|refused| format!("{refused:?}"))?;
        apply(&transaction, 1, &checked)?;
        transaction.commit()?;

        let shape = super::super::shape::read_shape(&connection, 1)?;
        assert_eq!(shape.tabs.len(), 2);
        assert_eq!(shape.tabs[1].name, "Clocks");
        // Removed (its id may be given to the new clock: SQLite reuses the
        // highest deleted row id, and the removed tile's data went with it).
        let dropped: i64 = connection.query_row(
            "SELECT COUNT(*) FROM tiles WHERE title = 'Drop'",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(dropped, 0, "removed");
        let kept = &shape.items[&10];
        assert!(
            kept.iter()
                .any(|place| place.layout == base && place.rect == grid::Rect::new(6, 0, 2, 1))
        );
        let (clock, kind, options): (i64, String, String) = connection.query_row(
            "SELECT id, kind, options FROM tiles WHERE title = 'Tokyo'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        assert_eq!(kind, "clock");
        let options: Value = serde_json::from_str(&options)?;
        assert_eq!(options["timezone"], json!("Asia/Tokyo"));
        assert_eq!(shape.tab_of_item(clock), Some(shape.tabs[1].id));
        // Step 9's reading order follows Base: the clock (x 0) comes before
        // the kept note (x 6).
        let position = |id: i64| -> rusqlite::Result<i64> {
            connection.query_row("SELECT position FROM tiles WHERE id = ?1", [id], |row| {
                row.get(0)
            })
        };
        assert_eq!(position(clock)?, 0, "the clock reads first");
        assert_eq!(position(10)?, 1, "the kept note reads second");
        // The counter moved: the same save again is from an old page.
        let changes: i64 =
            connection.query_row("SELECT changes FROM dashboards WHERE id = 1", [], |row| {
                row.get(0)
            })?;
        assert_eq!(changes, existing.changes + 1);
        Ok(())
    }
}

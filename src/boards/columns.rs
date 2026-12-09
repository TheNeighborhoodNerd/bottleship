//! Changing how many columns a board layout has (a real Homarr board, plan
//! an unpublished planning note, part 2):
//! every place in that layout is scaled to the new width and packed again,
//! so nothing overlaps and nothing falls off the side.
//!
//! The rule, in reading order (top to bottom, left to right):
//! - cells are square, so every number is scaled by new/old: column, row,
//!   width and height (at least one cell; at most the new width, and 24
//!   rows tall), and the board keeps its shape;
//! - a container's contents are scaled the same way by the container's own
//!   old and new width, and the container grows taller if they need it;
//! - a place that is taken goes to the first free place instead.

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params};

use super::grid::{self, MAX_CELLS, Rect};

/// The columns a layout may have: Mobile is narrow, Base and custom wide.
pub const MOBILE_RANGE: (u16, u16) = (2, 6);
pub const WIDE_RANGE: (u16, u16) = (4, MAX_CELLS);

/// One thing placed in a layout: an item (a tile) or a container (a
/// section), inside `parent` (a tab or a container).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placed {
    pub container: bool,
    pub id: i64,
    pub parent: i64,
    pub rect: Rect,
}

/// Why a change of columns was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// Outside the layout's range.
    OutOfRange,
    /// A container's contents would not fit in it, even taller.
    TooFull,
    /// No such layout on this board.
    NoLayout,
}

fn scaled(value: u16, old: u16, new: u16) -> u16 {
    let old = u32::from(old.max(1));
    let scaled = (u32::from(value) * u32::from(new) + old / 2) / old;
    u16::try_from(scaled).unwrap_or(u16::MAX)
}

/// The places of one layout, rescaled from `old` to `new` columns. `tabs`
/// are the top areas (they grow downwards); every other parent is a
/// container among `placed`. Refused if a container's contents can't fit.
pub fn rescale(
    placed: &[Placed],
    tabs: &[i64],
    old: u16,
    new: u16,
) -> Result<Vec<Placed>, Refused> {
    let mut out: Vec<Placed> = placed.to_vec();
    let mut children: HashMap<i64, Vec<usize>> = HashMap::new();
    for (index, one) in placed.iter().enumerate() {
        children.entry(one.parent).or_default().push(index);
    }
    for tab in tabs {
        fit(&mut out, &children, *tab, old, new, None)?;
    }
    Ok(out)
}

/// Packs `parent`'s children from `old` to `new` columns; `rows` is a
/// container's height (`None` for a tab, which grows). Returns the rows used.
fn fit(
    out: &mut [Placed],
    children: &HashMap<i64, Vec<usize>>,
    parent: i64,
    old: u16,
    new: u16,
    rows: Option<u16>,
) -> Result<u16, Refused> {
    let Some(mine) = children.get(&parent) else {
        return Ok(0);
    };
    let rects: Vec<Rect> = mine.iter().map(|index| out[*index].rect).collect();
    let mut taken: Vec<Rect> = Vec::with_capacity(mine.len());
    let mut used: u16 = 0;
    for order in grid::reading_order(&rects) {
        let index = mine[order];
        let was = out[index].rect;
        // Cells are square, so rows scale with columns: the board keeps
        // its shape instead of squashing flat.
        let w = scaled(was.w, old, new).clamp(1, new);
        let mut h = scaled(was.h, old, new).clamp(1, MAX_CELLS);
        if out[index].container {
            // Its contents first: they may make it taller.
            let inner = fit(out, children, out[index].id, was.w, w, None)?;
            h = h.max(inner);
            if h > MAX_CELLS {
                return Err(Refused::TooFull);
            }
        }
        let x = scaled(was.x, old, new).min(new.saturating_sub(w));
        let y = scaled(was.y, old, new);
        let wanted = Rect::new(x, y, w, h);
        let fits = rows.is_none_or(|rows| wanted.bottom() <= u32::from(rows));
        let place = if fits && !taken.iter().any(|other| other.overlaps(wanted)) {
            wanted
        } else {
            grid::first_free(&taken, new, w, h, rows).ok_or(Refused::TooFull)?
        };
        taken.push(place);
        used = used.max(u16::try_from(place.bottom()).unwrap_or(u16::MAX));
        out[index].rect = place;
    }
    Ok(used)
}

/// One layout of a board, for Board settings' Columns section.
pub struct LayoutRow {
    pub id: i64,
    pub name: String,
    pub role: String,
    pub columns: u16,
}

/// A board's layouts, narrowest first.
pub fn layouts(db: &Connection, board: i64) -> rusqlite::Result<Vec<LayoutRow>> {
    db.prepare(
        "SELECT id, name, role, columns FROM board_layouts
         WHERE dashboard_id = ?1 ORDER BY breakpoint",
    )?
    .query_map([board], |row| {
        Ok(LayoutRow {
            id: row.get(0)?,
            name: row.get(1)?,
            role: row.get(2)?,
            columns: row.get(3)?,
        })
    })?
    .collect()
}

/// The range for a layout's role.
pub fn range_of(role: &str) -> (u16, u16) {
    if role == "mobile" {
        MOBILE_RANGE
    } else {
        WIDE_RANGE
    }
}

/// Sets `layout`'s columns on `board`, rescaling its places, in one
/// transaction. `Ok(Ok(false))`: nothing changed.
pub fn set(
    db: &mut Connection,
    board: i64,
    layout: i64,
    columns: u16,
) -> rusqlite::Result<Result<bool, Refused>> {
    let transaction = db.transaction()?;
    let found: Option<(String, u16)> = transaction
        .query_row(
            "SELECT role, columns FROM board_layouts WHERE id = ?1 AND dashboard_id = ?2",
            params![layout, board],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((role, old)) = found else {
        return Ok(Err(Refused::NoLayout));
    };
    let (least, most) = range_of(&role);
    if !(least..=most).contains(&columns) {
        return Ok(Err(Refused::OutOfRange));
    }
    if columns == old {
        return Ok(Ok(false));
    }
    let tabs: Vec<i64> = transaction
        .prepare("SELECT id FROM board_sections WHERE dashboard_id = ?1 AND kind = 'tab'")?
        .query_map([board], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let mut placed: Vec<Placed> = Vec::new();
    let rect = |row: &rusqlite::Row<'_>, at: usize| -> rusqlite::Result<Rect> {
        Ok(Rect::new(
            row.get(at)?,
            row.get(at + 1)?,
            row.get(at + 2)?,
            row.get(at + 3)?,
        ))
    };
    {
        let mut containers = transaction.prepare(
            "SELECT p.section_id, p.parent_id, p.x, p.y, p.w, p.h
             FROM board_section_places p JOIN board_sections s ON s.id = p.section_id
             WHERE p.layout_id = ?1 AND s.dashboard_id = ?2",
        )?;
        for one in containers.query_map(params![layout, board], |row| {
            Ok(Placed {
                container: true,
                id: row.get(0)?,
                parent: row.get(1)?,
                rect: rect(row, 2)?,
            })
        })? {
            placed.push(one?);
        }
        let mut items = transaction.prepare(
            "SELECT p.tile_id, p.section_id, p.x, p.y, p.w, p.h
             FROM board_item_places p JOIN board_sections s ON s.id = p.section_id
             WHERE p.layout_id = ?1 AND s.dashboard_id = ?2",
        )?;
        for one in items.query_map(params![layout, board], |row| {
            Ok(Placed {
                container: false,
                id: row.get(0)?,
                parent: row.get(1)?,
                rect: rect(row, 2)?,
            })
        })? {
            placed.push(one?);
        }
    }
    let rescaled = match rescale(&placed, &tabs, old, columns) {
        Ok(rescaled) => rescaled,
        Err(refused) => return Ok(Err(refused)),
    };
    for one in &rescaled {
        let Rect { x, y, w, h } = one.rect;
        if one.container {
            transaction.execute(
                "UPDATE board_section_places SET x = ?1, y = ?2, w = ?3, h = ?4
                 WHERE section_id = ?5 AND layout_id = ?6",
                params![x, y, w, h, one.id, layout],
            )?;
        } else {
            transaction.execute(
                "UPDATE board_item_places SET x = ?1, y = ?2, w = ?3, h = ?4
                 WHERE tile_id = ?5 AND layout_id = ?6",
                params![x, y, w, h, one.id, layout],
            )?;
        }
    }
    transaction.execute(
        "UPDATE board_layouts SET columns = ?1 WHERE id = ?2",
        params![columns, layout],
    )?;
    transaction.commit()?;
    Ok(Ok(true))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn item(id: i64, parent: i64, x: u16, y: u16, w: u16, h: u16) -> Placed {
        Placed {
            container: false,
            id,
            parent,
            rect: Rect::new(x, y, w, h),
        }
    }

    fn no_overlaps(all: &[Placed]) {
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                assert!(
                    a.parent != b.parent || !a.rect.overlaps(b.rect),
                    "{a:?} {b:?}"
                );
            }
        }
    }

    #[test]
    fn doubling_the_columns_doubles_every_number() {
        let tab = 1;
        let before = [
            item(10, tab, 0, 0, 2, 1),
            item(11, tab, 2, 0, 3, 2),
            item(12, tab, 0, 1, 1, 1),
        ];
        let after = rescale(&before, &[tab], 10, 20).unwrap();
        assert_eq!(after[0].rect, Rect::new(0, 0, 4, 2));
        assert_eq!(after[1].rect, Rect::new(4, 0, 6, 4));
        assert_eq!(after[2].rect, Rect::new(0, 2, 2, 2));
        no_overlaps(&after);
    }

    #[test]
    fn halving_never_overlaps_or_falls_off_the_side() {
        let tab = 1;
        let before: Vec<Placed> = (0..10).map(|i| item(i, tab, i as u16, 0, 1, 1)).collect();
        let after = rescale(&before, &[tab], 10, 3).unwrap();
        no_overlaps(&after);
        assert!(
            after
                .iter()
                .all(|one| one.rect.right() <= 3 && one.rect.w >= 1)
        );
    }

    #[test]
    fn a_containers_contents_scale_with_it_and_it_grows_if_needed() {
        let tab = 1;
        let container = Placed {
            container: true,
            id: 50,
            parent: tab,
            rect: Rect::new(0, 0, 4, 1),
        };
        // Four one-cell items side by side in a 4-wide, 1-tall container.
        let mut before = vec![container];
        before.extend((0..4).map(|i| item(100 + i, 50, i as u16, 0, 1, 1)));
        // Down to 4 columns from 8: the container is 2 wide, so it needs 2 rows.
        let after = rescale(&before, &[tab], 8, 4).unwrap();
        let container = after[0];
        assert_eq!(container.rect.w, 2);
        assert!(container.rect.h >= 2, "{container:?}");
        let inside: Vec<Placed> = after[1..].to_vec();
        no_overlaps(&inside);
        assert!(inside.iter().all(|one| one.rect.right() <= 2));
    }
}

//! Where items sit on a board's grid (step s64, f157).
//!
//! A board is drawn as a grid of square cells, one grid per layout (Mobile,
//! Base and any custom ones). Every item and container has one place per
//! layout: a column and row (from 0) and a width and height in cells. These
//! functions are the one set of rules for those places. The conversion of old
//! dashboards, the edit-mode save and the forms without JavaScript all use
//! them, so a board can't be saved in a shape that one of them would refuse.
//!
//! The rules follow Homarr's board (see
//! docs/plans/reference/2026-11-21-homarr-2.14-dissection.md, section 1.2):
//! a new item goes in the first free cell, scanning rows from the top and
//! each row from the left; nothing overlaps; everything fits the columns; and
//! other layouts are made from Base in reading order.

/// Most columns a layout can have, and the widest or tallest an item can be.
pub const MAX_CELLS: u16 = 24;
/// Furthest down an item can sit (rows from 0).
pub const MAX_ROW: u16 = 32_767;

/// One place on the grid, in cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rect {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
}

impl Rect {
    pub const fn new(x: u16, y: u16, w: u16, h: u16) -> Self {
        Self { x, y, w, h }
    }

    /// The first column right of this place.
    pub fn right(self) -> u32 {
        u32::from(self.x) + u32::from(self.w)
    }

    /// The first row below this place.
    pub fn bottom(self) -> u32 {
        u32::from(self.y) + u32::from(self.h)
    }

    /// Whether two places share at least one cell.
    pub fn overlaps(self, other: Rect) -> bool {
        u32::from(self.x) < other.right()
            && u32::from(other.x) < self.right()
            && u32::from(self.y) < other.bottom()
            && u32::from(other.y) < self.bottom()
    }
}

/// Why a set of places was refused. `index` is the place's position in the
/// list that was checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// Zero, or wider or taller than [`MAX_CELLS`].
    BadSize { index: usize },
    /// Goes past the last column, or below [`MAX_ROW`] or the area's rows.
    OutOfBounds { index: usize },
    /// Shares cells with an earlier place.
    Overlaps { index: usize, other: usize },
    /// The area itself has no columns, or more than [`MAX_CELLS`].
    BadColumns,
}

/// Checks that every place has a size of 1 to [`MAX_CELLS`], fits within
/// `columns` (and within `rows`, for a container with a fixed height), and
/// shares no cell with another. Reports the first problem found.
pub fn check(places: &[Rect], columns: u16, rows: Option<u16>) -> Result<(), Refused> {
    if columns == 0 || columns > MAX_CELLS {
        return Err(Refused::BadColumns);
    }
    let last_row = rows.map_or(u32::from(MAX_ROW) + 1, u32::from);
    for (index, place) in places.iter().enumerate() {
        if place.w == 0 || place.h == 0 || place.w > MAX_CELLS || place.h > MAX_CELLS {
            return Err(Refused::BadSize { index });
        }
        if place.right() > u32::from(columns) || place.bottom() > last_row {
            return Err(Refused::OutOfBounds { index });
        }
        if let Some(other) = places[..index]
            .iter()
            .position(|done| done.overlaps(*place))
        {
            return Err(Refused::Overlaps { index, other });
        }
    }
    Ok(())
}

/// The first free place of `w` × `h` cells in an area of `columns` columns,
/// scanning rows from the top and each row from the left. With `rows` (a
/// container's fixed height) it can be `None`: the area is full. Without it
/// the area grows, so there is always a place (below everything else at
/// worst), unless `w` doesn't fit the columns at all.
pub fn first_free(taken: &[Rect], columns: u16, w: u16, h: u16, rows: Option<u16>) -> Option<Rect> {
    if w == 0 || h == 0 || w > columns || w > MAX_CELLS || h > MAX_CELLS {
        return None;
    }
    // Below the lowest item every row is free, so the scan never needs to go
    // further than that.
    let lowest = taken.iter().map(|place| place.bottom()).max().unwrap_or(0);
    let last_start = match rows {
        Some(rows) => u32::from(rows).checked_sub(u32::from(h))?,
        None => lowest.min(u32::from(MAX_ROW) + 1 - u32::from(h)),
    };
    for y in 0..=last_start {
        for x in 0..=(columns - w) {
            let place = Rect::new(x, y as u16, w, h);
            if !taken.iter().any(|done| done.overlaps(place)) {
                return Some(place);
            }
        }
    }
    None
}

/// The order a person reads a layout in: by row, then by column. Pages list
/// items in this order, so a screen reader, a phone without the stylesheet
/// and the Tab key all go through the board the way it looks.
pub fn reading_order(places: &[Rect]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..places.len()).collect();
    order.sort_by_key(|&index| (places[index].y, places[index].x, index));
    order
}

/// Makes the places for a layout of `columns` columns from Base's places:
/// in Base's reading order, each item keeps its height, is narrowed to fit,
/// and goes in the first free place. This is how a Mobile or custom layout
/// starts, and what "Reset from Base" puts back.
pub fn project(base: &[Rect], columns: u16) -> Vec<Rect> {
    let columns = columns.clamp(1, MAX_CELLS);
    let mut placed = vec![Rect::new(0, 0, 1, 1); base.len()];
    let mut taken = Vec::with_capacity(base.len());
    for index in reading_order(base) {
        let source = base[index];
        let w = source.w.clamp(1, columns);
        let h = source.h.clamp(1, MAX_CELLS);
        // An area that grows always has a place for an item that fits its
        // columns, and `w` was narrowed to fit.
        let place = first_free(&taken, columns, w, h, None).unwrap_or(Rect::new(0, 0, w, h));
        taken.push(place);
        placed[index] = place;
    }
    placed
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small, seeded number source, so the "any board" tests below are
    /// the same on every run (no new test library is needed for them).
    struct Seeded(u64);

    impl Seeded {
        fn next(&mut self, below: u16) -> u16 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((self.0 >> 33) % u64::from(below.max(1))) as u16
        }
    }

    #[test]
    fn places_that_touch_do_not_overlap() -> Result<(), Box<dyn std::error::Error>> {
        let left = Rect::new(0, 0, 2, 2);
        assert!(!left.overlaps(Rect::new(2, 0, 1, 1)));
        assert!(!left.overlaps(Rect::new(0, 2, 1, 1)));
        assert!(left.overlaps(Rect::new(1, 1, 3, 3)));
        assert!(Rect::new(1, 1, 3, 3).overlaps(left));
        Ok(())
    }

    #[test]
    fn check_refuses_each_kind_of_bad_place() -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(check(&[], 0, None), Err(Refused::BadColumns));
        assert_eq!(check(&[], 25, None), Err(Refused::BadColumns));
        assert_eq!(
            check(&[Rect::new(0, 0, 0, 1)], 4, None),
            Err(Refused::BadSize { index: 0 })
        );
        assert_eq!(
            check(&[Rect::new(0, 0, 1, 25)], 4, None),
            Err(Refused::BadSize { index: 0 })
        );
        assert_eq!(
            check(&[Rect::new(3, 0, 2, 1)], 4, None),
            Err(Refused::OutOfBounds { index: 0 })
        );
        assert_eq!(
            check(&[Rect::new(0, 2, 1, 2)], 4, Some(3)),
            Err(Refused::OutOfBounds { index: 0 })
        );
        assert_eq!(
            check(&[Rect::new(0, MAX_ROW, 1, 2)], 4, None),
            Err(Refused::OutOfBounds { index: 0 })
        );
        assert_eq!(
            check(&[Rect::new(0, 0, 2, 2), Rect::new(1, 1, 1, 1)], 4, None),
            Err(Refused::Overlaps { index: 1, other: 0 })
        );
        assert_eq!(
            check(&[Rect::new(0, 0, 2, 2), Rect::new(2, 0, 2, 2)], 4, Some(2)),
            Ok(())
        );
        Ok(())
    }

    #[test]
    fn first_free_scans_rows_then_columns() -> Result<(), Box<dyn std::error::Error>> {
        let taken = [Rect::new(0, 0, 2, 1), Rect::new(3, 0, 1, 1)];
        // Row 0 has one free cell (column 2): a 1×1 goes there, a 2×1 can't.
        assert_eq!(
            first_free(&taken, 4, 1, 1, None),
            Some(Rect::new(2, 0, 1, 1))
        );
        assert_eq!(
            first_free(&taken, 4, 2, 1, None),
            Some(Rect::new(0, 1, 2, 1))
        );
        assert_eq!(first_free(&[], 4, 5, 1, None), None);
        Ok(())
    }

    #[test]
    fn a_full_container_has_no_place_and_a_tab_always_does()
    -> Result<(), Box<dyn std::error::Error>> {
        let full = [Rect::new(0, 0, 2, 2)];
        assert_eq!(first_free(&full, 2, 1, 1, Some(2)), None);
        assert_eq!(
            first_free(&full, 2, 1, 1, None),
            Some(Rect::new(0, 2, 1, 1))
        );
        assert_eq!(first_free(&[], 2, 1, 3, Some(2)), None);
        Ok(())
    }

    #[test]
    fn reading_order_is_rows_then_columns() -> Result<(), Box<dyn std::error::Error>> {
        let places = [
            Rect::new(2, 1, 1, 1),
            Rect::new(0, 1, 1, 1),
            Rect::new(3, 0, 1, 1),
        ];
        assert_eq!(reading_order(&places), vec![2, 1, 0]);
        Ok(())
    }

    #[test]
    fn projecting_to_mobile_keeps_reading_order_and_narrows()
    -> Result<(), Box<dyn std::error::Error>> {
        let base = [
            Rect::new(0, 0, 4, 2),
            Rect::new(4, 0, 2, 1),
            Rect::new(0, 2, 1, 1),
        ];
        let mobile = project(&base, 3);
        assert_eq!(mobile[0], Rect::new(0, 0, 3, 2));
        assert_eq!(mobile[1], Rect::new(0, 2, 2, 1));
        assert_eq!(mobile[2], Rect::new(2, 2, 1, 1));
        assert_eq!(check(&mobile, 3, None), Ok(()));
        Ok(())
    }

    /// Any board: whatever is placed with `first_free` passes `check`, and
    /// so does any projection of it, for every column count.
    #[test]
    fn first_free_and_project_always_make_boards_that_pass_check()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut numbers = Seeded(0x5eed_b0a2d);
        for _ in 0..300 {
            let columns = 1 + numbers.next(MAX_CELLS);
            let mut taken = Vec::new();
            for _ in 0..(1 + numbers.next(30)) {
                let w = 1 + numbers.next(columns);
                let h = 1 + numbers.next(4);
                let place =
                    first_free(&taken, columns, w, h, None).ok_or("a tab always has room")?;
                taken.push(place);
            }
            assert_eq!(
                check(&taken, columns, None),
                Ok(()),
                "{columns} columns: {taken:?}"
            );
            for target in [1, 3, 6, 12, 24] {
                let projected = project(&taken, target);
                assert_eq!(check(&projected, target, None), Ok(()));
                assert_eq!(projected.len(), taken.len());
            }
        }
        Ok(())
    }

    /// `first_free` finds a gap whenever one exists: if it says a container
    /// is full, no place of that size fits anywhere in it.
    #[test]
    fn first_free_only_says_full_when_it_is() -> Result<(), Box<dyn std::error::Error>> {
        let mut numbers = Seeded(42);
        for _ in 0..300 {
            let columns = 1 + numbers.next(6);
            let rows = 1 + numbers.next(5);
            let mut taken = Vec::new();
            for _ in 0..numbers.next(12) {
                let w = 1 + numbers.next(columns);
                let h = 1 + numbers.next(rows);
                if let Some(place) = first_free(&taken, columns, w, h, Some(rows)) {
                    taken.push(place);
                }
            }
            let w = 1 + numbers.next(columns);
            let h = 1 + numbers.next(rows);
            if first_free(&taken, columns, w, h, Some(rows)).is_none() {
                for y in 0..=(rows - h) {
                    for x in 0..=(columns - w) {
                        let place = Rect::new(x, y, w, h);
                        assert!(
                            taken.iter().any(|done| done.overlaps(place)),
                            "{place:?} was free"
                        );
                    }
                }
            }
        }
        Ok(())
    }
}

//! How tall an app card starts when nobody has chosen a height (2026-12-25):
//! enough for what its app's reads draw, graphs counted. It is an estimate
//! made before the first answer, from the integration alone. A card made
//! smaller than this scrolls, as ever.

use crate::integrations::{Integration, LineShape, LookName, Read};

/// The usual app card, in Base's cells.
pub const LEAST: u16 = 4;
/// Past this a card scrolls.
pub const MOST: u16 = 13;

/// Rows counted for a list that names no limit.
const UNSTATED_ROWS: usize = 3;
/// A list's limit is its most, not its usual: past this it may scroll.
const MOST_ROWS: usize = 6;

// Heights in CSS pixels, measured on a desktop-wide board.
/// A cell and the gap under it.
const CELL: usize = 66;
/// The card's title, its Refresh button (admins) and edges, less the gap a
/// span of cells has spare.
const FRAME: usize = 95;
const LINE: usize = 40;
const LINE_WITH_DETAIL: usize = 53;
const LINE_WITH_GRAPH: usize = 105;
/// A large figure with its graph under it.
const NUMBER_WITH_GRAPH: usize = 130;
/// Figures without a graph sit two to a row.
const NUMBER_ROW: usize = 60;
const GRAPH_ALONE: usize = 52;
const HEADING: usize = 25;

/// In Base's cells ([`super::BASE_COLUMNS`] wide), [`LEAST`] to [`MOST`].
pub fn starting_cells(integration: &Integration) -> u16 {
    let mut numbers = 0;
    let lines: usize = integration
        .reads
        .iter()
        .map(|read| read_height(read, &mut numbers))
        .sum();
    let content = lines + numbers.div_ceil(2) * NUMBER_ROW;
    u16::try_from((content + FRAME).div_ceil(CELL))
        .unwrap_or(MOST)
        .clamp(LEAST, MOST)
}

/// The same card's rows on a phone, where a cell is nearly twice as tall.
pub fn phone_rows(cells: u16) -> u16 {
    (cells * 4 + 3) / 7
}

/// What one read draws, but for single figures without a graph, which are
/// counted into `numbers`.
fn read_height(read: &Read, numbers: &mut usize) -> usize {
    let list = read.rows.is_some() && !read.summary;
    let mut height = 0;
    if list {
        // One line a row: several are mostly this or that (online, offline).
        let rows = read.limit.unwrap_or(UNSTATED_ROWS).min(MOST_ROWS);
        height = rows * read.lines.iter().map(line_height).max().unwrap_or(0);
    } else {
        // A conditional line is often one of a pair, so it counts half.
        let mut conditional = 0;
        for line in &read.lines {
            if matches!(line.look, LookName::Number) && line.graph.is_none() {
                *numbers += 1;
            } else if line.require.is_empty() {
                height += line_height(line);
            } else {
                conditional += line_height(line);
            }
        }
        height += conditional / 2;
    }
    if read.graph_under_first.is_some() {
        height += GRAPH_ALONE;
    }
    if read.heading.is_some() {
        height += HEADING;
    }
    height
}

fn line_height(line: &LineShape) -> usize {
    match (line.look, line.graph.is_some()) {
        (LookName::Number, true) => NUMBER_WITH_GRAPH,
        (_, true) => LINE_WITH_GRAPH,
        _ if !line.detail.is_empty() || line.moment.is_some() => LINE_WITH_DETAIL,
        _ => LINE,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::integrations::built_in;

    fn app(reads: &str) -> Integration {
        let file = format!(
            r#"{{"format": 1, "key": "birds", "name": "Birds", "version": "1.0.0",
                 "reads": [{reads}], "words": {{"bird": "Bird"}}, "actions": []}}"#
        );
        crate::integrations::read_any(file.as_bytes()).unwrap()
    }

    fn read(path: &str, rows: &str, line: &str) -> String {
        format!(r#"{{"path": "/{path}", {rows} "lines": [{line}]}}"#)
    }

    const PLAIN: &str = r#"{"main": ["bird"]}"#;
    const DRAWN: &str = r#"{"main": ["bird"], "graph": "hours"}"#;
    const SIX: &str = r#""rows": "", "limit": 6,"#;

    #[test]
    fn graphs_make_a_card_start_taller() {
        assert_eq!(starting_cells(&app(&read("a", SIX, PLAIN))), 6);
        assert_eq!(starting_cells(&app(&read("a", SIX, DRAWN))), 11);
    }

    #[test]
    fn a_card_is_never_shorter_than_usual_or_taller_than_the_most() {
        assert_eq!(starting_cells(&app(&read("a", "", PLAIN))), LEAST);
        let both = [read("a", SIX, DRAWN), read("b", SIX, DRAWN)].join(",");
        assert_eq!(starting_cells(&app(&both)), MOST);
    }

    #[test]
    fn a_phone_takes_fewer_taller_rows() {
        assert_eq!((phone_rows(LEAST), phone_rows(MOST)), (2, 7));
    }

    #[test]
    fn a_long_list_is_counted_only_so_far() {
        let endless = read("a", r#""rows": "", "limit": 50,"#, DRAWN);
        assert_eq!(starting_cells(&app(&endless)), 11);
    }

    #[test]
    fn our_own_air_quality_card_counts_one_of_its_two_graphs() {
        let air = built_in("airquality").unwrap();
        assert_eq!(starting_cells(&air), LEAST);
    }
}

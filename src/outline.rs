//! An outline tree drawn by the server as SVG: one row per item, indented
//! under its parent and joined to it by a line. The network map (step 44)
//! and the container map (step 51) both draw this way, so it fits a phone,
//! reads top to bottom, and works without JavaScript.

/// One row's height, the indent per level, and the drawing's width.
pub const ROW: usize = 34;
pub const INDENT: usize = 24;
pub const WIDTH: usize = 720;

/// Where one row is drawn: its dot, its words, and the line from its
/// parent's dot (none at the top).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drawn {
    pub dot_x: usize,
    pub dot_y: usize,
    pub text_x: usize,
    pub text_y: usize,
    pub line: Option<String>,
}

/// The drawing's `viewBox` for `rows` rows.
pub fn view_box(rows: usize) -> String {
    format!("0 0 {WIDTH} {}", rows * ROW + 8)
}

/// Where each row goes, from each row's depth (0 at the top). A line runs
/// down from the nearest row above that is one level up, and across.
pub fn geometry(depths: &[usize]) -> Vec<Drawn> {
    let mut drawn: Vec<Drawn> = Vec::new();
    for (index, depth) in depths.iter().enumerate() {
        let dot_x = 12 + depth * INDENT;
        let dot_y = 4 + index * ROW + ROW / 2;
        let parent = depths
            .get(..index)
            .unwrap_or(&[])
            .iter()
            .rposition(|above| above + 1 == *depth)
            .and_then(|at| drawn.get(at));
        let line = parent.map(|parent| {
            format!(
                "M{} {}V{}H{}",
                parent.dot_x,
                parent.dot_y + 5,
                dot_y,
                dot_x.saturating_sub(6)
            )
        });
        drawn.push(Drawn {
            dot_x,
            dot_y,
            text_x: dot_x + 12,
            text_y: dot_y + 5,
            line,
        });
    }
    drawn
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn rows_hang_off_the_nearest_row_one_level_up() {
        let drawn = geometry(&[0, 1, 2, 1, 2]);
        assert!(drawn[0].line.is_none());
        assert_eq!(drawn[2].dot_x, drawn[1].dot_x + INDENT);
        // Row 4's line starts at row 3's dot, not row 1's.
        assert!(drawn[4].line.as_deref().unwrap().starts_with(&format!(
            "M{} {}",
            drawn[3].dot_x,
            drawn[3].dot_y + 5
        )));
        assert_eq!(view_box(5), format!("0 0 {WIDTH} {}", 5 * ROW + 8));
    }
}

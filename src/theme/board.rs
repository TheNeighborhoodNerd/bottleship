//! Cyberpunk's circuit board: how strongly each of its layers shows, set on
//! the Look page (2026-12-03: "these should be the default values, but all
//! of these options should be included in the theme's settings").
//!
//! The defaults are the Neighborhood Nerd site's own board, and they are
//! also written in `themes/cyberpunk/scene.css`, so a look with no choice
//! stored (`site_looks.board` is NULL) gets them without any rule from here.
//!
//! Stored as one short word, `14,16,lines,75,35`: lines, chips, the chips'
//! colour, glows and running traces. Only numbers in range and one of three
//! colour words are taken, and the stylesheet is written from the parsed
//! numbers, never from the stored text.

/// The theme these choices belong to.
pub const THEME: &str = "cyberpunk";

/// The colour the chips are drawn in: one of the colour set's own colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChipColour {
    /// The board's line colour (the set's border): the site's look.
    Lines,
    /// The set's neon.
    Neon,
    /// The set's electric colour: the board as it first was.
    Electric,
}

impl ChipColour {
    pub const ALL: [Self; 3] = [Self::Lines, Self::Neon, Self::Electric];

    /// The word stored and sent by the form.
    pub fn key(self) -> &'static str {
        match self {
            Self::Lines => "lines",
            Self::Neon => "neon",
            Self::Electric => "electric",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|colour| colour.key() == key)
    }

    fn css(self) -> &'static str {
        match self {
            Self::Lines => "var(--border)",
            Self::Neon => "var(--scene-neon)",
            Self::Electric => "var(--scene-electric)",
        }
    }
}

/// One layer's strength, in percent: what the form asks and what it allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Strength {
    /// The form's field name.
    pub field: &'static str,
    pub default: u8,
    pub max: u8,
    /// The custom property in `scene.css`.
    property: &'static str,
}

pub const LINES: Strength = Strength {
    field: "board_lines",
    default: 14,
    max: 40,
    property: "--cy-lines",
};
pub const CHIPS: Strength = Strength {
    field: "board_chips",
    default: 16,
    max: 50,
    property: "--cy-chips",
};
pub const GLOWS: Strength = Strength {
    field: "board_glows",
    default: 75,
    max: 100,
    property: "--cy-glows",
};
pub const RUNS: Strength = Strength {
    field: "board_runs",
    default: 35,
    max: 60,
    property: "--cy-runs",
};

impl Strength {
    /// A typed or stored number, when it is whole digits within range.
    pub fn read(self, text: &str) -> Option<u8> {
        let text = text.trim();
        let digits = text.bytes().all(|byte| byte.is_ascii_digit());
        if text.is_empty() || text.len() > 3 || !digits {
            return None;
        }
        text.parse::<u8>().ok().filter(|value| *value <= self.max)
    }
}

/// The owner's choices for the board.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Board {
    pub lines: u8,
    pub chips: u8,
    pub chip_colour: ChipColour,
    pub glows: u8,
    pub runs: u8,
}

impl Default for Board {
    fn default() -> Self {
        Self {
            lines: LINES.default,
            chips: CHIPS.default,
            chip_colour: ChipColour::Lines,
            glows: GLOWS.default,
            runs: RUNS.default,
        }
    }
}

impl Board {
    /// The stored word, or `None` when any part of it is wrong.
    pub fn parse(stored: &str) -> Option<Self> {
        let mut parts = stored.split(',');
        let board = Self {
            lines: LINES.read(parts.next()?)?,
            chips: CHIPS.read(parts.next()?)?,
            chip_colour: ChipColour::from_key(parts.next()?)?,
            glows: GLOWS.read(parts.next()?)?,
            runs: RUNS.read(parts.next()?)?,
        };
        parts.next().is_none().then_some(board)
    }

    /// The word to store: `None` for the defaults, so the column stays empty.
    pub fn stored(self) -> Option<String> {
        (self != Self::default()).then(|| {
            format!(
                "{},{},{},{},{}",
                self.lines,
                self.chips,
                self.chip_colour.key(),
                self.glows,
                self.runs
            )
        })
    }

    /// The rule that puts these choices over `scene.css`'s defaults. It
    /// comes after `scene.css` in the stylesheet, so it wins.
    pub fn css(self) -> String {
        let mut css = String::from(":root {\n");
        for (strength, value) in [
            (LINES, self.lines),
            (CHIPS, self.chips),
            (GLOWS, self.glows),
            (RUNS, self.runs),
        ] {
            css.push_str(&format!(
                "  {}: {}.{:02};\n",
                strength.property,
                value / 100,
                value % 100
            ));
        }
        css.push_str(&format!(
            "  --cy-chip-colour: {};\n}}\n",
            self.chip_colour.css()
        ));
        css
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn the_defaults_are_the_ones_in_scene_css() {
        let scene = include_str!("../../themes/cyberpunk/scene.css");
        let board = Board::default();
        for line in board.css().lines().filter(|line| line.contains("--cy-")) {
            assert!(
                scene.contains(line.trim()),
                "scene.css has no {}",
                line.trim()
            );
        }
        assert_eq!(board.stored(), None);
    }

    #[test]
    fn a_stored_board_reads_back_as_it_was() {
        let board = Board {
            lines: 0,
            chips: 50,
            chip_colour: ChipColour::Electric,
            glows: 100,
            runs: 7,
        };
        let stored = board.stored().unwrap();
        assert_eq!(stored, "0,50,electric,100,7");
        assert_eq!(Board::parse(&stored), Some(board));
        assert!(board.css().contains("--cy-glows: 1.00;"));
        assert!(board.css().contains("--cy-runs: 0.07;"));
        assert!(
            board
                .css()
                .contains("--cy-chip-colour: var(--scene-electric);")
        );
    }

    #[test]
    fn anything_out_of_range_or_odd_is_nothing() {
        for stored in [
            "",
            "14,16,lines,75",
            "14,16,lines,75,35,1",
            "41,16,lines,75,35",
            "14,16,red,75,35",
            "14,16,lines,75,-1",
            "14,16,lines,75,3.5",
            "14,16,lines,75,0035",
            "14,16,lines,75,35;}",
        ] {
            assert_eq!(Board::parse(stored), None, "{stored}");
        }
        assert_eq!(LINES.read(" 12 "), Some(12));
        assert_eq!(GLOWS.read("101"), None);
    }
}

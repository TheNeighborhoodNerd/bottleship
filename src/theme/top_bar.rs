//! How the top bar's strip of pages and subdomains shows each item
//! (2026-12-18: all three ways, picked by the admin on the Look page).
//!
//! - `Letter`: a first-letter icon for items with no picture of their own;
//!   the name slides out on hover or focus (and is the tooltip).
//! - `Name`: the name only, while there is room.
//! - `Both` (the default): the letter and the name.
//!
//! The page draws the strip the same way each time; a small script in
//! `static/shell.js` shortens long names, then moves the last items under
//! More, never the open page, and in `Both` falls back to letters when fewer
//! than four names would show.

/// The stored word for the letter-only way (`site_looks.top_bar`).
pub const LETTER: &str = "letter";
/// The stored word for the name-only way.
pub const NAME: &str = "name";
/// What the form sends for the default way (stored as NULL).
pub const BOTH: &str = "both";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TopBar {
    Letter,
    Name,
    #[default]
    Both,
}

impl TopBar {
    /// From the stored word; anything unknown (or none) is the default.
    pub fn from_stored(stored: Option<&str>) -> Self {
        match stored {
            Some(LETTER) => Self::Letter,
            Some(NAME) => Self::Name,
            _ => Self::Both,
        }
    }

    /// The word kept in the database: `None` for the default.
    pub fn stored(self) -> Option<&'static str> {
        match self {
            Self::Letter => Some(LETTER),
            Self::Name => Some(NAME),
            Self::Both => None,
        }
    }

    /// The word on the page (`data-style`) and in the form.
    pub fn key(self) -> &'static str {
        match self {
            Self::Letter => LETTER,
            Self::Name => NAME,
            Self::Both => BOTH,
        }
    }

    /// Whether each item gets a picture or letter beside its name.
    pub fn has_mark(self) -> bool {
        self != Self::Name
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_is_a_letter_and_the_name_and_unknown_words_mean_it() {
        assert_eq!(TopBar::default(), TopBar::Both);
        assert_eq!(TopBar::from_stored(None), TopBar::Both);
        assert_eq!(TopBar::from_stored(Some("both")), TopBar::Both);
        assert_eq!(TopBar::from_stored(Some("nonsense")), TopBar::Both);
    }

    #[test]
    fn each_way_round_trips_through_its_stored_word() {
        for way in [TopBar::Letter, TopBar::Name, TopBar::Both] {
            assert_eq!(TopBar::from_stored(way.stored()), way);
        }
        assert_eq!(TopBar::Both.stored(), None);
        assert!(TopBar::Letter.has_mark() && TopBar::Both.has_mark() && !TopBar::Name.has_mark());
    }
}

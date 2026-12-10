//! Readable colours: WCAG contrast ratios, and the rule every colour set must
//! meet before it may be used (built-in themes, packages and accents alike).

use super::manifest::Palette;

/// Words need 4.5 to 1 (WCAG 2.2 AA); the high-contrast palette needs 7 to 1 (AAA).
pub const WORDS_AA: f64 = 4.5;
pub const WORDS_AAA: f64 = 7.0;
/// Borders, and the ring round the thing that has keyboard focus.
pub const SHAPES: f64 = 3.0;
/// The dark words drawn on the focus colour when a link has focus.
pub const FOCUSED_LINK_WORDS: &str = "#0b0c0c";

/// What a colour is used for, in the words of [`Failure`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Text,
    Muted,
    Link,
    Problem,
    Done,
    Important,
    Border,
    ButtonWords,
    FocusRing,
    FocusedLink,
}

/// What a colour sits on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ground {
    Background,
    Surface,
    Button,
    FocusColour,
}

/// One pair of colours that is too faint.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Failure {
    pub part: Part,
    pub ground: Ground,
    pub ratio: f64,
    pub needed: f64,
}

impl Failure {
    /// The ratio and the need as whole tenths (3.14 is 31, 4.5 is 45). The
    /// ratio is rounded down, so a failing pair never looks as if it passes.
    pub fn tenths(self) -> (u32, u32) {
        let tenths = |value: f64| (value * 10.0 + 1e-9).floor().max(0.0) as u32;
        (tenths(self.ratio), tenths(self.needed))
    }
}

/// The contrast between two `#rrggbb` colours, from 1 (none) to 21
/// (black on white), as WCAG defines it. `None` for anything that is not a
/// `#rrggbb` colour.
pub fn contrast(first: &str, second: &str) -> Option<f64> {
    let (a, b) = (luminance(first)?, luminance(second)?);
    let (light, dark) = if a > b { (a, b) } else { (b, a) };
    Some((light + 0.05) / (dark + 0.05))
}

/// The relative luminance of a `#rrggbb` colour, from 0 (black) to 1 (white).
pub fn luminance(colour: &str) -> Option<f64> {
    let hex = colour.strip_prefix('#')?;
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    let channel = |at: usize| -> Option<f64> {
        let value = f64::from(u8::from_str_radix(hex.get(at..at + 2)?, 16).ok()?) / 255.0;
        Some(if value <= 0.040_45 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        })
    };
    Some(0.2126 * channel(0)? + 0.7152 * channel(2)? + 0.0722 * channel(4)?)
}

/// Whether a colour set is dark (so form controls and scroll bars match).
pub fn is_dark(palette: &Palette) -> bool {
    luminance(&palette.background).is_some_and(|light| light < 0.18)
}

/// Black or white, whichever reads better on `colour`.
pub fn words_on(colour: &str) -> &'static str {
    let black = contrast("#000000", colour).unwrap_or(1.0);
    let white = contrast("#ffffff", colour).unwrap_or(1.0);
    if black >= white { "#000000" } else { "#ffffff" }
}

/// Every pair of colours in `palette` that is too faint, with the ratio it
/// has and the one it needs. Empty means readable. `words` is [`WORDS_AA`] or
/// [`WORDS_AAA`].
pub fn check(palette: &Palette, words: f64) -> Vec<Failure> {
    let mut failures = Vec::new();
    let mut record = |part, ground, ratio: f64, needed: f64| {
        if ratio < needed {
            failures.push(Failure {
                part,
                ground,
                ratio,
                needed,
            });
        }
    };
    let ratio = |first: &str, second: &str| contrast(first, second).unwrap_or(1.0);
    for (ground, ground_colour) in [
        (Ground::Background, &palette.background),
        (Ground::Surface, &palette.surface),
    ] {
        for (part, colour) in [
            (Part::Text, &palette.text),
            (Part::Muted, &palette.muted),
            (Part::Link, &palette.link),
            (Part::Problem, &palette.problem),
            (Part::Done, &palette.done),
            (Part::Important, &palette.important),
        ] {
            record(part, ground, ratio(colour, ground_colour), words);
        }
        record(
            Part::Border,
            ground,
            ratio(&palette.border, ground_colour),
            SHAPES,
        );
    }
    record(
        Part::ButtonWords,
        Ground::Button,
        ratio(&palette.button_text, &palette.button),
        words,
    );
    // The focus ring is seen against the page: either of its two colours will do.
    let ring = ratio(&palette.focus_outline, &palette.background)
        .max(ratio(&palette.focus, &palette.background));
    record(Part::FocusRing, Ground::Background, ring, SHAPES);
    record(
        Part::FocusedLink,
        Ground::FocusColour,
        ratio(FOCUSED_LINK_WORDS, &palette.focus),
        WORDS_AA,
    );
    failures
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::theme::builtin;

    #[test]
    fn known_contrast_values() {
        assert!((contrast("#000000", "#ffffff").unwrap() - 21.0).abs() < 0.01);
        assert!((contrast("#777777", "#ffffff").unwrap() - 4.48).abs() < 0.01);
        assert_eq!(contrast("red", "#ffffff"), None);
        assert_eq!(contrast("#fff", "#ffffff"), None);
        assert_eq!(contrast("#12345é", "#ffffff"), None);
    }

    #[test]
    fn every_built_in_theme_is_readable() {
        for manifest in builtin::all() {
            for palette in std::iter::once(&manifest.light).chain(manifest.dark.as_ref()) {
                let failures = check(palette, WORDS_AA);
                assert!(failures.is_empty(), "{}: {failures:?}", manifest.key);
            }
        }
    }

    #[test]
    fn the_high_contrast_palette_reaches_aaa() {
        let failures = check(&builtin::high_contrast().light, WORDS_AAA);
        assert!(failures.is_empty(), "{failures:?}");
    }

    #[test]
    fn a_faint_pair_is_named_with_its_numbers() {
        let mut palette = builtin::get("paper").unwrap().light.clone();
        palette.link = "#9a9a9a".to_string();
        let failures = check(&palette, WORDS_AA);
        assert!(failures.iter().any(|failure| failure.part == Part::Link
            && failure.ground == Ground::Background
            && failure.tenths().0 < 45));
        assert_eq!(
            Failure {
                part: Part::Link,
                ground: Ground::Surface,
                ratio: 3.149,
                needed: 4.5
            }
            .tenths(),
            (31, 45)
        );
    }

    #[test]
    fn dark_palettes_are_told_apart_and_buttons_get_readable_words() {
        assert!(!is_dark(&builtin::get("paper").unwrap().light));
        assert!(is_dark(builtin::standard().dark.as_ref().unwrap()));
        assert!(!is_dark(&builtin::standard().light));
        assert!(is_dark(&builtin::get("midnight").unwrap().light));
        assert_eq!(words_on("#ffff00"), "#000000");
        assert_eq!(words_on("#1a1a8c"), "#ffffff");
    }
}

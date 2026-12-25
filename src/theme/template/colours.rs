//! Easy mode: an admin picks the page's background, its boxes and an accent,
//! and the other ten colours are worked out so that every pair passes
//! [`contrast::check`]. Two grounds no single word colour reads on (a black
//! page with white boxes) are refused, never patched up.

use crate::theme::contrast::{self, SHAPES, WORDS_AA};
use crate::theme::look::mix;
use crate::theme::manifest::{Palette, is_colour};

/// Ordinary words are softened toward the page only while they keep this
/// much; quiet words keep a little more than the least allowed.
const TEXT_KEEPS: f64 = 10.0;
const MUTED_KEEPS: f64 = 5.5;

/// What easy mode asks for, each `#rrggbb` in lower case.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Picks<'a> {
    pub background: &'a str,
    pub surface: &'a str,
    pub accent: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// One of the three is not `#rrggbb`.
    NotAColour,
    /// No word colour can be read on both the background and the boxes.
    TooFarApart,
}

/// The full colour set for three picks.
pub fn palette(picks: Picks<'_>) -> Result<Palette, Refused> {
    let Picks {
        background,
        surface,
        accent,
    } = picks;
    if ![background, surface, accent].into_iter().all(is_colour) {
        return Err(Refused::NotAColour);
    }
    let grounds = [background, surface];
    let black = least(BLACK.0, grounds);
    let white = least(WHITE.0, grounds);
    let (pole, reach) = if white > black {
        (WHITE, white)
    } else {
        (BLACK, black)
    };
    if reach < WORDS_AA {
        return Err(Refused::TooFarApart);
    }
    // Default's own side with the same kind of words: its "problem", "done"
    // and focus colours mean something, so they are moved as little as needed.
    let standard = crate::theme::builtin::standard();
    let like = if pole == WHITE {
        standard.dark.as_ref().unwrap_or(&standard.light)
    } else {
        &standard.light
    };
    let link = readable(accent, pole, grounds);
    Ok(Palette {
        text: softened(pole, grounds, TEXT_KEEPS),
        muted: softened(pole, grounds, MUTED_KEEPS),
        background: background.to_string(),
        surface: surface.to_string(),
        border: softened(pole, grounds, SHAPES),
        focus: like.focus.clone(),
        // The ring is seen when either of its two colours stands out.
        focus_outline: pole.0.to_string(),
        problem: readable(&like.problem, pole, grounds),
        done: readable(&like.done, pole, grounds),
        important: link.clone(),
        button_text: contrast::words_on(&link).to_string(),
        button: link.clone(),
        link,
    })
}

/// A colour as text and as its three parts.
type Pole = (&'static str, (u8, u8, u8));
const BLACK: Pole = ("#000000", (0, 0, 0));
const WHITE: Pole = ("#ffffff", (255, 255, 255));

/// The lower of `colour`'s two contrasts.
fn least(colour: &str, grounds: [&str; 2]) -> f64 {
    grounds
        .into_iter()
        .map(|ground| contrast::contrast(colour, ground).unwrap_or(1.0))
        .fold(f64::INFINITY, f64::min)
}

/// `colour`, or the nearest one toward `pole` that words can be written in.
/// The pole itself always can: [`palette`] checked it.
fn readable(colour: &str, pole: Pole, grounds: [&str; 2]) -> String {
    (0..=50)
        .map(|step| mix(colour, pole.1, step * 2))
        .find(|candidate| least(candidate, grounds) >= WORDS_AA)
        .unwrap_or_else(|| pole.0.to_string())
}

/// The nearest shade of `colour` words can be written in on both grounds, or
/// `None` when no word colour reads on both.
#[must_use]
pub fn nearest(colour: &str, grounds: [&str; 2]) -> Option<String> {
    let (black, white) = (least(BLACK.0, grounds), least(WHITE.0, grounds));
    let pole = if white > black { WHITE } else { BLACK };
    (is_colour(colour) && black.max(white) >= WORDS_AA).then(|| readable(colour, pole, grounds))
}

/// The pole mixed as far toward the background as it can go while keeping
/// `needed` to 1 on both grounds.
fn softened(pole: Pole, grounds: [&str; 2], needed: f64) -> String {
    (0..=50)
        .map(|step| mix(grounds[0], pole.1, step * 2))
        .find(|candidate| least(candidate, grounds) >= needed)
        .unwrap_or_else(|| pole.0.to_string())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Every mix of four strengths of red, green and blue.
    fn sample() -> Vec<String> {
        let steps = [0_u8, 85, 170, 255];
        let mut all = Vec::new();
        for red in steps {
            for green in steps {
                for blue in steps {
                    all.push(format!("#{red:02x}{green:02x}{blue:02x}"));
                }
            }
        }
        all
    }

    #[test]
    fn every_three_picks_give_a_readable_set_or_a_clear_refusal() {
        let colours = sample();
        let (mut made, mut refused) = (0, 0);
        for background in &colours {
            for surface in &colours {
                let grounds = [background.as_str(), surface.as_str()];
                let possible = least("#000000", grounds).max(least("#ffffff", grounds)) >= WORDS_AA;
                for accent in colours.iter().step_by(9) {
                    let picks = Picks {
                        background,
                        surface,
                        accent,
                    };
                    match palette(picks) {
                        Ok(set) => {
                            assert!(possible, "{picks:?}");
                            assert!(set.is_well_written(), "{picks:?}");
                            let failures = contrast::check(&set, WORDS_AA);
                            assert!(failures.is_empty(), "{picks:?}: {failures:?}");
                            made += 1;
                        }
                        Err(why) => {
                            assert_eq!(why, Refused::TooFarApart);
                            assert!(!possible, "{picks:?}");
                            refused += 1;
                        }
                    }
                }
            }
        }
        assert!(
            made > 1000 && refused > 1000,
            "{made} made, {refused} refused"
        );
    }

    #[test]
    fn what_was_picked_is_kept_and_an_accent_that_reads_is_not_moved() {
        let standard = crate::theme::builtin::standard();
        let dark = standard.dark.as_ref().unwrap();
        let set = palette(Picks {
            background: &dark.background,
            surface: &dark.surface,
            accent: &dark.link,
        })
        .unwrap();
        assert_eq!(set.background, dark.background);
        assert_eq!(set.surface, dark.surface);
        assert_eq!((&set.link, &set.button), (&dark.link, &dark.link));
        // Default's own warning colours already read there: unchanged.
        assert_eq!((&set.problem, &set.done), (&dark.problem, &dark.done));
    }

    #[test]
    fn a_faint_accent_is_moved_and_stays_its_own_hue() {
        let set = palette(Picks {
            background: "#ffffff",
            surface: "#f4f4f4",
            accent: "#ffcc00",
        })
        .unwrap();
        assert_ne!(set.link, "#ffcc00");
        assert_ne!(set.link, "#000000");
        // Still a yellow: no blue in it.
        assert!(set.link.ends_with("00"), "{}", set.link);
    }

    #[test]
    fn anything_but_a_colour_is_refused() {
        for bad in ["", "red", "#FFF", "#FFFFFF", "#12345", "#000000;}"] {
            for at in 0..3 {
                let mut three = ["#000000", "#111111", "#ffffff"];
                three[at] = bad;
                let picks = Picks {
                    background: three[0],
                    surface: three[1],
                    accent: three[2],
                };
                assert_eq!(palette(picks), Err(Refused::NotAColour), "{bad:?}");
            }
        }
    }
}

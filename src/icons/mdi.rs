//! The symbols Homepage calls `mdi-…` (#512): Material Design Icons by
//! Pictogrammers (Apache-2.0, see `THIRD-PARTY-NOTICES.md`), built into
//! Bottleship so that nothing is downloaded for them. They are one-colour
//! shapes, so each is drawn on a filled square and stays readable on a light
//! and on a dark page.
//!
//! `mdi.deflate` holds one `name path` line for each symbol, made by
//! `scripts/mdi_icons.py` from `@mdi/svg` 7.4.47.

use std::io::{BufRead, BufReader};

use super::{IconProblem, Icons};
use crate::auth::{AdminSession, AuthError};

const SYMBOLS: &[u8] = include_bytes!("mdi.deflate");
/// The square's colour when the file names none: a slate that white reads on.
const SLATE: [u8; 3] = [0x47, 0x55, 0x69];

/// One symbol a file asks for, and the colour it wants.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Symbol {
    name: String,
    colour: [u8; 3],
}

impl Symbol {
    /// Reads `mdi-home` or `mdi-home-#ff8800`, the way Homepage does.
    pub fn parse(icon: &str) -> Option<Self> {
        let icon = icon.trim().to_ascii_lowercase();
        let rest = icon.strip_prefix("mdi-")?;
        let (name, colour) = match rest.split_once("-#") {
            None => (rest, SLATE),
            Some((name, hex)) => {
                let all_hex = hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit());
                let number = u32::from_str_radix(hex, 16).ok().filter(|_| all_hex)?;
                let [_, red, green, blue] = number.to_be_bytes();
                (name, [red, green, blue])
            }
        };
        crate::sidebar::slug_ok(name).then(|| Self {
            name: name.to_string(),
            colour,
        })
    }

    /// The symbol's outline, on a 24 by 24 square.
    fn outline(&self) -> Option<String> {
        let lines = BufReader::new(flate2::read::DeflateDecoder::new(SYMBOLS)).lines();
        lines.map_while(Result::ok).find_map(|line| {
            let (name, outline) = line.split_once(' ')?;
            (name == self.name).then(|| outline.to_string())
        })
    }

    /// The picture, as a PNG. `None` if there is no symbol by that name.
    /// CPU work: call it off the request threads.
    pub fn png(&self) -> Option<Vec<u8>> {
        let outline = self.outline()?;
        let [red, green, blue] = self.colour;
        // Black on a light square, white on a dark one.
        let light = 299 * u32::from(red) + 587 * u32::from(green) + 114 * u32::from(blue) > 150_000;
        let ink = if light { "#111" } else { "#fff" };
        let drawing = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect width="24" height="24" rx="5" fill="#{red:02x}{green:02x}{blue:02x}"/><path transform="translate(4 4) scale(.6667)" fill="{ink}" d="{outline}"/></svg>"##
        );
        super::svg::to_png(drawing.as_bytes())
    }
}

impl Icons {
    /// Draws a built-in symbol and keeps it like an uploaded icon. Gives its
    /// number, or `None` if there is no such symbol. Downloads nothing.
    pub async fn from_symbol(
        &self,
        who: &AdminSession,
        symbol: Symbol,
        now: i64,
    ) -> Result<Option<i64>, AuthError> {
        let png = tokio::task::spawn_blocking(move || symbol.png())
            .await
            .map_err(|_| AuthError::Interrupted)?;
        let Some(png) = png else {
            return Ok(None);
        };
        let kept: Result<i64, IconProblem> = self.upload(who, png, now).await?;
        Ok(kept.ok())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn homepage_names_are_read_with_and_without_a_colour() {
        let plain = Symbol::parse(" mdi-Home ").unwrap();
        assert_eq!((plain.name.as_str(), plain.colour), ("home", SLATE));
        let orange = Symbol::parse("mdi-bell-ring-#FF8800").unwrap();
        assert_eq!(
            (orange.name.as_str(), orange.colour),
            ("bell-ring", [255, 136, 0])
        );
        for not in [
            "home",
            "si-plex",
            "mdi-",
            "mdi-../x",
            "mdi-home-#ff88",
            "mdi-home-#+f8800",
            "mdi-home-#ff8800-x",
        ] {
            assert_eq!(Symbol::parse(not), None, "{not}");
        }
    }

    #[test]
    fn a_symbol_is_drawn_so_it_reads_on_its_own_square() {
        for (icon, square, ink) in [
            ("mdi-square", SLATE, [255, 255, 255]),
            ("mdi-square-#ffee00", [255, 238, 0], [17, 17, 17]),
        ] {
            let png = Symbol::parse(icon).unwrap().png().unwrap();
            let picture = image::load_from_memory(&png).unwrap().to_rgba8();
            assert_eq!(picture.get_pixel(64, 6).0[..3], square, "{icon}");
            assert_eq!(picture.get_pixel(64, 64).0[..3], ink, "{icon}");
        }
        assert_eq!(Symbol::parse("mdi-no-such-symbol").unwrap().png(), None);
    }

    #[test]
    fn every_symbol_is_there_once_and_can_be_drawn() {
        let lines: Vec<String> = BufReader::new(flate2::read::DeflateDecoder::new(SYMBOLS))
            .lines()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(lines.len(), 7447);
        let mut names = std::collections::HashSet::new();
        for line in &lines {
            let (name, outline) = line.split_once(' ').unwrap();
            assert!(
                crate::sidebar::slug_ok(name) && names.insert(name),
                "{name}"
            );
            // Only drawing letters and numbers: it goes into the drawing as is.
            assert!(
                outline
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b" ,.-".contains(&b)),
                "{name}"
            );
        }
    }
}

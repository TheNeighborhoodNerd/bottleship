//! The bundled fonts (see `static/fonts/README.md`): every font ships inside
//! Bottleship, because the page policy keeps fonts from other sites out.
//!
//! Each font has a regular and a bold file, cut down to Latin, Latin-1 and
//! Latin Extended-A as WOFF2.

use super::manifest::FontChoice;

/// The first four bytes of every WOFF2 file.
pub const WOFF2_MAGIC: &[u8; 4] = b"wOF2";

/// The bundled file served as `/static/fonts/<file>`, by its file name
/// (`nunito-bold.woff2`). `None` for any other name.
pub fn bundled(file: &str) -> Option<&'static [u8]> {
    Some(match file {
        "atkinson-regular.woff2" => include_bytes!("../../static/fonts/atkinson-regular.woff2"),
        "atkinson-bold.woff2" => include_bytes!("../../static/fonts/atkinson-bold.woff2"),
        "literata-regular.woff2" => include_bytes!("../../static/fonts/literata-regular.woff2"),
        "literata-bold.woff2" => include_bytes!("../../static/fonts/literata-bold.woff2"),
        "nunito-regular.woff2" => include_bytes!("../../static/fonts/nunito-regular.woff2"),
        "nunito-bold.woff2" => include_bytes!("../../static/fonts/nunito-bold.woff2"),
        // The author's own files, unchanged: the name OpenDyslexic is
        // reserved, so a cut-down copy could not carry it.
        "opendyslexic-regular.woff2" => {
            include_bytes!("../../static/fonts/opendyslexic-regular.woff2")
        }
        "opendyslexic-bold.woff2" => include_bytes!("../../static/fonts/opendyslexic-bold.woff2"),
        "geist-regular.woff2" => include_bytes!("../../static/fonts/geist-regular.woff2"),
        "geist-bold.woff2" => include_bytes!("../../static/fonts/geist-bold.woff2"),
        "geist-mono-regular.woff2" => {
            include_bytes!("../../static/fonts/geist-mono-regular.woff2")
        }
        "geist-mono-semibold.woff2" => {
            include_bytes!("../../static/fonts/geist-mono-semibold.woff2")
        }
        // Jellyfin's and Plex's own fonts, for their buttons only (#479).
        "notosans-semibold.woff2" => include_bytes!("../../static/fonts/notosans-semibold.woff2"),
        "opensans-semibold.woff2" => include_bytes!("../../static/fonts/opensans-semibold.woff2"),
        // Bottleship's own name in the top bar, in every theme.
        "corsair-regular.woff2" => include_bytes!("../../static/fonts/corsair-regular.woff2"),
        // The fun themes' own fonts (step 26), named by their scenes.
        other => return super::scene::font(other),
    })
}

/// Whether the font is one of the bundled five (not System, and not a package's own).
pub fn is_bundled(font: FontChoice) -> bool {
    matches!(
        font,
        FontChoice::Atkinson
            | FontChoice::Literata
            | FontChoice::Nunito
            | FontChoice::Geist
            | FontChoice::OpenDyslexic
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_font_the_stylesheet_names_is_bundled_and_is_woff2() {
        for font in FontChoice::ALL.into_iter().filter(|font| is_bundled(*font)) {
            for weight in ["regular", "bold"] {
                let file = format!("{}-{weight}.woff2", font.key());
                let bytes = bundled(&file).unwrap_or_default();
                assert!(bytes.starts_with(WOFF2_MAGIC), "{file}");
                // OpenDyslexic ships whole (its name is reserved), so it is bigger.
                let most = if font == FontChoice::OpenDyslexic {
                    128
                } else {
                    64
                };
                assert!(bytes.len() < most * 1024, "{file} is {} bytes", bytes.len());
            }
        }
    }

    #[test]
    fn nothing_else_is_served_as_a_font() {
        for name in [
            "../Cargo.toml",
            "nunito.woff2",
            "own.woff2",
            "",
            "nunito-regular.ttf",
        ] {
            assert!(bundled(name).is_none(), "{name}");
        }
    }

    /// Every font the shared stylesheet names is served: a font once carried
    /// by a theme's scene (the name's lettering) goes missing with the theme.
    #[test]
    fn every_font_the_stylesheet_names_is_bundled() {
        let css = include_str!("../../static/bottleship.css");
        let mut named = 0;
        for part in css.split("url(/static/fonts/").skip(1) {
            let file = part.split(')').next().unwrap_or_default();
            if file == "own.woff2" {
                continue;
            }
            assert!(bundled(file).is_some(), "{file}");
            named += 1;
        }
        assert!(named > 0);
    }
}

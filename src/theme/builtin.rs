//! The built-in themes: `themes/<key>/theme.json`, read with `include_str!`.
//!
//! The high-contrast palette is not in the list: it is the palette of the
//! personal "High contrast" switch (see [`high_contrast`]).

use std::sync::OnceLock;

use super::manifest::Manifest;

const SOURCES: [&str; 1] = [include_str!("../../themes/standard/theme.json")];

/// Themes that are not built in, each now Default: a look saved with one
/// (an older install, a backup, a stored undo) shows Default, and no package
/// can take the names.
pub const RETIRED: [&str; 24] = [
    "paper",
    "plain",
    "slate",
    "meadow",
    "blossom",
    "lavender",
    "ember",
    "tide",
    "sunshine",
    "cherry",
    "kraken",
    "bloodtide",
    "harbour",
    "midnight",
    "gothic",
    "punk",
    "pirate",
    "cyberpunk",
    "glitter",
    "pride",
    "disability-pride",
    "autistic-pride",
    "starship",
    "futurism",
];

/// The theme a retired theme key now means, always with no colour set:
/// Default. `None` for any other key.
pub fn retired(key: &str) -> Option<&'static str> {
    RETIRED.contains(&key).then_some(STANDARD)
}

/// Whether built-in theme `key` is on the Look page's list for a site whose
/// current theme is `live`.
pub fn listed(_key: &str, _live: &str) -> bool {
    true
}
const HIGH_CONTRAST: &str = include_str!("../../themes/high-contrast/theme.json");

/// Where the built-in themes' skies are served: `/static/skies/<file>`.
pub const SKY_PATH: &str = "/static/skies";

/// A built-in theme's own sky: a picture behind every page, signed in or
/// not (Midnight's night sky). Unlike the owner's background picture it is
/// part of the theme, so it never needs a box behind the words: the theme's
/// word colours are checked against the brightest part of it (see the
/// tests), and the high-contrast switch takes it away.
#[derive(Debug, Clone, Copy)]
pub struct Sky {
    /// The theme it belongs to.
    pub theme: &'static str,
    /// The file name under [`SKY_PATH`]. A new picture gets a new name, so
    /// browsers may keep each one for a year.
    pub file: &'static str,
    /// WebP.
    pub bytes: &'static [u8],
    /// Where the picture sits on narrow screens (`82%`), so the moon stays
    /// in view when the sides are cut off. The moon is moonlit blue, not
    /// cream: the sky stays still while the page scrolls, so any line of
    /// words can pass over it.
    pub phone_x: &'static str,
    /// The brightest colour of the sky that words may sit on, averaged over
    /// 24-pixel squares, the moon included (single bright stars left out:
    /// the glow behind words covers those). Measured from
    /// the picture when it was painted.
    pub brightest: &'static str,
    /// The darkest colour of the sky: a soft glow of it sits behind words
    /// that are straight on the sky, so a bright star passing behind a
    /// line never washes it out.
    pub halo: &'static str,
}

const SKIES: [Sky; 0] = [];

/// The sky of the built-in theme `key`, if it has one.
pub fn sky(key: &str) -> Option<&'static Sky> {
    SKIES.iter().find(|sky| sky.theme == key)
}

/// A sky picture by its file name, for the route.
pub fn sky_file(file: &str) -> Option<&'static [u8]> {
    SKIES
        .iter()
        .find(|sky| sky.file == file)
        .map(|sky| sky.bytes)
}

/// The key of the theme a site starts with, and falls back to.
pub const STANDARD: &str = "standard";
/// A package may not use this key.
pub const HIGH_CONTRAST_KEY: &str = "high-contrast";

static ALL: OnceLock<Vec<Manifest>> = OnceLock::new();
static CONTRAST: OnceLock<Option<Manifest>> = OnceLock::new();

/// Every built-in theme, Default first. A theme file that fails the checks
/// is left out (a test makes sure none is).
pub fn all() -> &'static [Manifest] {
    ALL.get_or_init(|| {
        SOURCES
            .iter()
            .filter_map(|json| Manifest::parse(json.as_bytes()).ok())
            .collect()
    })
}

/// A built-in theme by key.
pub fn get(key: &str) -> Option<&'static Manifest> {
    all().iter().find(|manifest| manifest.key == key)
}

/// Whether `key` belongs to a built-in theme (or is the reserved
/// high-contrast key, or a retired one), so no package may take it.
pub fn is_reserved(key: &str) -> bool {
    key == HIGH_CONTRAST_KEY
        || get(key).is_some()
        || retired(key).is_some()
        || super::template::is_key(key)
}

/// Whether the theme is drawn on Default's layout: Default itself, or one
/// made from the theme template.
pub fn default_layout(key: &str) -> bool {
    key == STANDARD || super::template::is_key(key)
}

/// The Default theme. A test makes sure its file is valid; if it were not,
/// plain white-on-black colours are used rather than stopping the page.
pub fn standard() -> &'static Manifest {
    get(STANDARD).unwrap_or_else(|| emergency())
}

/// The palette of the personal "High contrast" switch.
pub fn high_contrast() -> &'static Manifest {
    CONTRAST
        .get_or_init(|| Manifest::parse(HIGH_CONTRAST.as_bytes()).ok())
        .as_ref()
        .unwrap_or_else(|| emergency())
}

fn emergency() -> &'static Manifest {
    static EMERGENCY: OnceLock<Manifest> = OnceLock::new();
    EMERGENCY.get_or_init(unreachable_manifest)
}

/// Colours that need no file: only used if a built-in theme file were broken.
fn unreachable_manifest() -> Manifest {
    use super::manifest::{Corners, FontChoice, Palette};
    let palette = Palette {
        text: "#ffffff".into(),
        muted: "#ffffff".into(),
        background: "#000000".into(),
        surface: "#000000".into(),
        border: "#ffffff".into(),
        link: "#ffff00".into(),
        focus: "#ffff00".into(),
        focus_outline: "#ffffff".into(),
        problem: "#ff9999".into(),
        done: "#7dff9a".into(),
        important: "#ffff00".into(),
        button: "#ffff00".into(),
        button_text: "#000000".into(),
    };
    Manifest {
        format: 1,
        key: "standard".into(),
        name: "Default".into(),
        description: String::new(),
        light: palette,
        dark: None,
        font: FontChoice::System,
        corners: Corners::Square,
        motion: Default::default(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn every_built_in_theme_file_is_valid_and_keyed_by_its_folder() {
        assert_eq!(all().len(), SOURCES.len());
        let keys: Vec<&str> = all().iter().map(|m| m.key.as_str()).collect();
        assert_eq!(keys, ["standard"]);
        assert_eq!(standard().key, "standard");
    }

    #[test]
    fn default_is_near_black_or_light_grey_never_white() {
        // 2026-11-29: the theme is dark with accents in many colours;
        // its dark side stays exactly that.
        let dark = standard().dark.as_ref().unwrap();
        assert!(super::super::contrast::is_dark(dark));
        for ground in [&dark.background, &dark.surface] {
            let share = super::super::contrast::luminance(ground).unwrap();
            assert!(share < 0.02, "{ground} is {share:.3}");
        }
        // #478 (2026-12-04): a light side again, light grey and not
        // blinding white: nothing brighter than #ececf0. Since 2026-12-23
        // Default's own look lays white cards on colour over these
        // (themes/standard/light.css); they still hold for the rest.
        let light = &standard().light;
        assert!(!super::super::contrast::is_dark(light));
        let brightest = super::super::contrast::luminance("#ececf0").unwrap();
        for ground in [&light.background, &light.surface] {
            let share = super::super::contrast::luminance(ground).unwrap();
            assert!(share <= brightest, "{ground} is {share:.3}");
        }
    }

    #[test]
    fn the_high_contrast_file_is_valid_and_reserved() {
        assert!(Manifest::parse(HIGH_CONTRAST.as_bytes()).is_ok());
        assert_eq!(high_contrast().key, HIGH_CONTRAST_KEY);
        assert!(is_reserved("high-contrast"));
        assert!(!is_reserved("lagoon"));
        // The themes that are not built in stay taken, and mean Default.
        for old in RETIRED {
            assert!(is_reserved(old) && get(old).is_none(), "{old}");
            assert_eq!(retired(old), Some(STANDARD));
        }
    }
}

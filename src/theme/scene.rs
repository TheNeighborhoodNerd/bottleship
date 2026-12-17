//! The fun themes' scenes (step 26, `s33`, f89): the look the owner approved in the
//! mockups, built into
//! Bottleship.
//!
//! A scene belongs to a built-in theme and is part of the binary: its CSS,
//! its pictures (SVG), its fonts and its colour sets. Nothing a person or a
//! theme package writes reaches it. The page holds one fixed layer
//! (`<div class="scene">` with `<i class="scene-1">` to `scene-10`) and the
//! scene's CSS gives those their art and motion, and the page's own boxes
//! their shapes.
//!
//! Turning it off is done once, for every scene, in [`super::look`]: high
//! contrast (the person's switch, the device asking for more, forced colours)
//! takes the layer and the shapes away; less motion (the switch or the
//! device) stops every animation.
//!
//! Decided by Claude, 2026-11-21, because the owner asked for the scenes built at once
//! and these are the plan's own recommendations: each colour set is light or
//! dark (so the person's light/dark switch is hidden for these themes); the
//! owner picks the site's default set and each person may pick their own; the
//! sign-in screen and public pages get the scene unless the owner set a
//! background picture; scenes move gently and "less motion" stops them.

use std::sync::OnceLock;

use serde::Deserialize;

use super::manifest::{Palette, is_colour};

/// Where the scenes' pictures are served: `/static/scenes/<file>`.
pub const SCENE_PATH: &str = "/static/scenes";

/// How many empty layer elements the page holds for a scene to draw on.
pub const LAYERS: usize = 10;

/// The biggest scene picture: 64 KB, like a bundled font.
pub const MAX_ART_BYTES: usize = 64 * 1024;

/// The biggest frame sheet (a WebP of a drawn animation's frames, such as
/// Rainbow Vomit's unicorn, #478): 512 KB. Only shell.js asks for one, and
/// only when the scene has room to show it.
pub const MAX_SHEET_BYTES: usize = 512 * 1024;

/// What a scene picture is served as, by its name: SVG, or a WebP frame
/// sheet. `None` for any other kind.
pub fn art_type(file: &str) -> Option<&'static str> {
    if file.ends_with(".svg") {
        Some("image/svg+xml")
    } else if file.ends_with(".webp") {
        Some("image/webp")
    } else {
        None
    }
}

/// Whether `bytes` start as a WebP file does (RIFF, a size, WEBP).
pub fn is_webp(bytes: &[u8]) -> bool {
    bytes.len() > 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP"
}

/// One of a scene's bundled fonts, served as `/static/fonts/<file>`.
#[derive(Debug, Clone, Copy)]
pub struct SceneFont {
    /// The name the scene's CSS uses (`"Bottleship Anton"`).
    pub family: &'static str,
    /// The file name (`anton-regular.woff2`).
    pub file: &'static str,
    /// 400 or 700.
    pub weight: u16,
    pub bytes: &'static [u8],
}

/// A built-in theme's scene.
#[derive(Debug, Clone, Copy)]
pub struct Scene {
    /// The theme it belongs to.
    pub theme: &'static str,
    /// The scene's CSS (`themes/<key>/scene.css`). It may name only its own
    /// pictures (`url(/static/scenes/...)`), its own fonts and the colour
    /// variables.
    pub css: &'static str,
    /// The pictures, by file name under [`SCENE_PATH`]. A changed picture
    /// gets a new name, so browsers may keep each one for a year.
    pub art: &'static [(&'static str, &'static [u8])],
    /// The fonts the scene's CSS names.
    pub fonts: &'static [SceneFont],
    /// The family list for headings and the site name (`--font-display`).
    pub display: &'static str,
    /// The family list for everything else (`--font-body`), unless the
    /// owner picked a font on the Look page.
    pub body: &'static str,
    /// `themes/<key>/sets.json`.
    pub sets: &'static str,
}

/// One named colour set of a scene: light or dark, the 13 colours, and the
/// scene's own colours (sea, sky, glow...).
#[derive(Debug, Clone, Deserialize)]
pub struct ColourSet {
    /// `a-z` and `-`, at most 24 letters (the database's rule).
    pub key: String,
    /// What people see ("Hot pink").
    pub name: String,
    /// `light` or `dark`. For a set with a [`dark`](Self::dark) pair, the
    /// mode of `colours`.
    pub mode: Mode,
    pub colours: Palette,
    /// Plain's sets (#470): the dark half of a light-and-dark pair. A set
    /// with one follows each person's light/dark choice like an ordinary
    /// theme; a scene's sets have none and are light or dark only.
    #[serde(default)]
    pub dark: Option<Palette>,
    /// The scene's own colours, each `--scene-<name>` in the stylesheet.
    #[serde(default)]
    pub scene: std::collections::BTreeMap<String, String>,
    /// The brightest (or, for a light set, darkest) part of the scene that
    /// words may sit on: the words must read on it too.
    pub brightest: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Light,
    Dark,
}

impl Mode {
    pub fn word(self) -> &'static str {
        match self {
            Mode::Light => "light",
            Mode::Dark => "dark",
        }
    }
}

#[derive(Deserialize)]
struct SetsFile {
    sets: Vec<ColourSet>,
}

/// Every scene. Each theme adds its own line.
const SCENES: &[Scene] = &[
    super::scenes::gothic::SCENE,
    super::scenes::punk::SCENE,
    super::scenes::pirate::SCENE,
    super::scenes::cyberpunk::SCENE,
    super::scenes::glitter::SCENE,
    super::scenes::pride::SCENE,
    super::scenes::disability_pride::SCENE,
    super::scenes::autistic_pride::SCENE,
    super::scenes::starship::SCENE,
];

/// The scene of built-in theme `key`, if it has one.
pub fn scene(key: &str) -> Option<&'static Scene> {
    SCENES.iter().find(|scene| scene.theme == key)
}

/// Every scene, for the tests and the Look page.
pub fn all() -> &'static [Scene] {
    SCENES
}

/// A scene picture by its file name, for the route. `None` for any other
/// name, so nothing else can be asked for.
pub fn art(file: &str) -> Option<&'static [u8]> {
    SCENES
        .iter()
        .flat_map(|scene| scene.art.iter())
        .find(|(name, _)| *name == file)
        .map(|(_, bytes)| *bytes)
}

/// A scene font by its file name, for the font route.
pub fn font(file: &str) -> Option<&'static [u8]> {
    SCENES
        .iter()
        .flat_map(|scene| scene.fonts.iter())
        .find(|font| font.file == file)
        .map(|font| font.bytes)
}

/// The theme whose colour sets are light-and-dark pairs and which has no
/// scene (#470): the eight old plain colour themes, folded into one.
pub const PLAIN: &str = "plain";

/// Plain's colour sets: one per old theme, each a light-and-dark pair.
const PLAIN_SETS: &str = include_str!("../../themes/plain/sets.json");

/// The colour sets of theme `key` (a scene's, or Plain's), in order: the
/// first is the theme's own. Empty for a theme without sets.
pub fn sets(key: &str) -> &'static [ColourSet] {
    static PARSED: OnceLock<Vec<(&'static str, Vec<ColourSet>)>> = OnceLock::new();
    let parsed = PARSED.get_or_init(|| {
        SCENES
            .iter()
            .map(|scene| (scene.theme, scene.sets))
            .chain(std::iter::once((PLAIN, PLAIN_SETS)))
            .map(|(theme, file)| {
                // The tests prove every file parses; a broken one would show
                // the theme with no sets rather than stop Bottleship.
                let sets = serde_json::from_str::<SetsFile>(file)
                    .map(|file| file.sets)
                    .unwrap_or_default();
                (theme, sets)
            })
            .collect()
    });
    parsed
        .iter()
        .find(|(theme, _)| *theme == key)
        .map_or(&[], |(_, sets)| sets.as_slice())
}

/// Whether the live scene of theme `key` cuts the site name on Home into
/// letters (Punk's ransom note). The whole name stays for screen readers.
pub fn cuts_letters(key: &str) -> bool {
    key == "punk" && scene(key).is_some()
}

/// Whether `key` could be a colour set's key: the database's own rule.
pub fn is_set_key(key: &str) -> bool {
    (1..=24).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')
}

/// The set to draw for theme `theme`: the person's choice if the theme has
/// it, else the site's, else the theme's own (the first). `None` for a
/// theme without colour sets.
pub fn chosen(theme: &str, person: Option<&str>, site: Option<&str>) -> Option<&'static ColourSet> {
    let sets = sets(theme);
    let find = |key: Option<&str>| key.and_then(|key| sets.iter().find(|set| set.key == key));
    find(person).or_else(|| find(site)).or_else(|| sets.first())
}

/// Whether every colour of `set` is `#rrggbb` (scene colour names are
/// `a-z` and `-` too), so it can go into the stylesheet.
pub fn is_clean(set: &ColourSet) -> bool {
    is_set_key(&set.key)
        && set
            .colours
            .entries()
            .iter()
            .all(|(_, colour)| is_colour(colour))
        && is_colour(&set.brightest)
        && set
            .dark
            .as_ref()
            .is_none_or(|dark| dark.entries().iter().all(|(_, colour)| is_colour(colour)))
        && set
            .scene
            .iter()
            .all(|(name, colour)| is_set_key(name) && is_colour(colour))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::theme::contrast::{self, WORDS_AA};

    #[test]
    fn every_scene_belongs_to_a_built_in_theme_and_its_sets_parse() {
        for scene in all() {
            assert!(
                crate::theme::builtin::get(scene.theme).is_some(),
                "{}",
                scene.theme
            );
            let file: SetsFile = serde_json::from_str(scene.sets).unwrap();
            assert!(!file.sets.is_empty(), "{}", scene.theme);
            assert_eq!(sets(scene.theme).len(), file.sets.len());
        }
    }

    #[test]
    fn every_colour_set_is_clean_unique_and_readable_on_its_scene() {
        for scene in all() {
            let mut keys = std::collections::BTreeSet::new();
            for set in sets(scene.theme) {
                let at = format!("{} {}", scene.theme, set.key);
                assert!(is_clean(set), "{at}");
                assert!(keys.insert(set.key.clone()), "{at}: key twice");
                assert!(
                    contrast::check(&set.colours, WORDS_AA).is_empty(),
                    "{at}: {:?}",
                    contrast::check(&set.colours, WORDS_AA)
                );
                // Words straight on the scene read on its brightest part too.
                for words in [&set.colours.text, &set.colours.muted, &set.colours.link] {
                    let ratio = contrast::contrast(words, &set.brightest).unwrap();
                    assert!(
                        ratio >= WORDS_AA,
                        "{at}: {words} on {} is {ratio:.2}",
                        set.brightest
                    );
                }
                let dark = contrast::is_dark(&set.colours);
                assert_eq!(dark, set.mode == Mode::Dark, "{at}: mode");
            }
        }
    }

    #[test]
    fn every_night_set_of_pride_gets_the_night_club() {
        // Pride's CSS names its night sets one by one: one left out would be
        // dark words over the day parade.
        let css = scene("pride").unwrap().css;
        for set in sets("pride") {
            let named = css.matches(&format!("[data-set=\"{}\"]", set.key)).count();
            let wanted = if set.mode == Mode::Dark { 3 } else { 0 };
            assert_eq!(named, wanted, "{}", set.key);
        }
    }

    #[test]
    fn autistic_prides_only_movement_is_the_lamp_glowing_slowly() {
        // #478: calm by default. The lamp's light fades up and down over
        // seven seconds; nothing else moves, and only its opacity changes.
        let css = scene("autistic-pride").unwrap().css;
        assert_eq!(css.matches("@keyframes").count(), 1);
        assert!(
            css.contains("@keyframes autistic-lamp { from { opacity: 0.72; } to { opacity: 1; } }")
        );
        assert!(!css.contains("transition"));
        for line in css.lines().filter(|line| line.contains("animation:")) {
            assert!(
                line.contains("autistic-lamp 7s ease-in-out infinite alternate"),
                "{line}"
            );
        }
        for (_, bytes) in scene("autistic-pride").unwrap().art {
            let text = std::str::from_utf8(bytes).unwrap();
            for moving in ["animat", "<style", "<set", "<script"] {
                assert!(!text.contains(moving), "{moving}");
            }
        }
    }

    #[test]
    fn starships_only_movement_is_a_slow_colour_drift() {
        // Red alert included, nothing flashes: one keyframe set, a hue
        // change of a few degrees over 90 seconds, no stepped timing.
        let css = scene("starship").unwrap().css;
        assert_eq!(css.matches("@keyframes").count(), 1);
        assert!(css.contains(
            "@keyframes starship-drift { from { filter: hue-rotate(0deg); } to { filter: hue-rotate(-9deg); } }"
        ));
        assert!(!css.contains("steps("));
        for line in css.lines().filter(|line| line.contains("animation:")) {
            assert!(
                line.contains("starship-drift 90s ease-in-out infinite"),
                "{line}"
            );
        }
        for (_, bytes) in scene("starship").unwrap().art {
            let text = std::str::from_utf8(bytes).unwrap();
            assert!(!text.contains("animat"));
        }
    }

    #[test]
    fn the_calm_themes_never_move() {
        for key in ["disability-pride"] {
            let scene = scene(key).unwrap();
            let art = scene
                .art
                .iter()
                .map(|(_, bytes)| std::str::from_utf8(bytes).unwrap());
            for text in art.chain(std::iter::once(scene.css)) {
                for moving in ["animat", "@keyframes", "transition", "<style", "<set"] {
                    assert!(!text.contains(moving), "{key}: {moving}");
                }
            }
        }
    }

    #[test]
    fn the_first_set_is_the_theme_s_own_colours() {
        for scene in all() {
            let theme = crate::theme::builtin::get(scene.theme).unwrap();
            let first = &sets(scene.theme)[0];
            assert_eq!(first.colours, theme.light, "{}", scene.theme);
        }
    }

    #[test]
    fn a_picture_is_served_by_its_kind() {
        assert_eq!(art_type("glitter-3-ball.svg"), Some("image/svg+xml"));
        assert_eq!(art_type("glitter-3-unicorn.webp"), Some("image/webp"));
        assert_eq!(art_type("glitter-3-unicorn.png"), None);
        assert_eq!(art_type("glitter-3-unicorn"), None);
        assert!(is_webp(art("glitter-3-unicorn.webp").unwrap()));
        assert!(!is_webp(b"RIFF\0\0\0\0WAVEfmt "));
        assert!(!is_webp(b"RIFF"));
    }

    #[test]
    fn every_picture_is_a_small_plain_svg() {
        for scene in all() {
            for (name, bytes) in scene.art {
                let at = format!("{} {name}", scene.theme);
                if name.ends_with(".webp") {
                    // A frame sheet: a real WebP, and small (no script can
                    // be in one; the route serves it as an image only).
                    assert!(is_webp(bytes), "{at}: not WebP");
                    assert!(
                        bytes.len() <= MAX_SHEET_BYTES,
                        "{at}: {} bytes",
                        bytes.len()
                    );
                    assert!(
                        is_set_key(
                            name.trim_end_matches(".webp")
                                .replace(|c: char| c.is_ascii_digit(), "a")
                                .as_str()
                        ),
                        "{at}: name"
                    );
                    continue;
                }
                assert!(
                    name.ends_with(".svg")
                        && is_set_key(
                            name.trim_end_matches(".svg")
                                .replace(|c: char| c.is_ascii_digit(), "a")
                                .as_str()
                        ),
                    "{at}: name"
                );
                assert!(bytes.len() <= MAX_ART_BYTES, "{at}: {} bytes", bytes.len());
                let text = std::str::from_utf8(bytes).unwrap().to_ascii_lowercase();
                assert!(text.contains("<svg"), "{at}: not SVG");
                for banned in [
                    "<script",
                    " on",
                    "<animate",
                    "@keyframes",
                    "href=\"http",
                    "href='http",
                    "<foreignobject",
                    "@import",
                ] {
                    if banned == " on" {
                        // No event handler attributes (onload=, onclick=...).
                        assert!(
                            !text
                                .split_whitespace()
                                .any(|word| word.starts_with("on") && word.contains('=')),
                            "{at}: an on...= attribute"
                        );
                        continue;
                    }
                    assert!(!text.contains(banned), "{at}: {banned}");
                }
            }
        }
    }

    #[test]
    fn every_scene_font_is_woff2_and_small_and_named_once() {
        let mut files = std::collections::BTreeSet::new();
        for scene in all() {
            for font in scene.fonts {
                assert!(files.insert(font.file), "{} twice", font.file);
                assert!(
                    font.bytes.starts_with(crate::theme::fonts::WOFF2_MAGIC),
                    "{}",
                    font.file
                );
                assert!(
                    font.bytes.len() <= 64 * 1024,
                    "{}: {} bytes",
                    font.file,
                    font.bytes.len()
                );
                assert!(font.family.starts_with("Bottleship "), "{}", font.family);
                assert!(
                    scene.css.contains(font.family)
                        || scene.display.contains(font.family)
                        || scene.body.contains(font.family),
                    "{} unused",
                    font.family
                );
            }
        }
    }

    /// Cyberpunk cut long app names off their cards ("Home…"): its letters
    /// are a third wider than other themes'. A theme headed in a font that
    /// wide sets app names smaller, and a card with room for two lines of
    /// name shows both. (Checked in a browser in every theme, 2026-12-09.)
    #[test]
    fn a_wide_heading_font_sets_app_names_smaller() {
        for scene in all() {
            let wide = ["Michroma", "Bungee"]
                .iter()
                .any(|font| scene.display.starts_with(&format!("\"Bottleship {font}\"")));
            assert_eq!(
                wide,
                scene.css.contains(":root { --app-name-scale: 0."),
                "{}",
                scene.theme
            );
        }
        let site = include_str!("../../static/bottleship.css");
        assert!(site.contains("var(--app-name-scale)"));
        // Every rule that cuts a name to one line is for a card too short for two.
        for before in site
            .split("-webkit-line-clamp: 1;")
            .collect::<Vec<_>>()
            .split_last()
            .unwrap()
            .1
        {
            let card = before.rsplit("@container ").next().unwrap();
            assert!(
                card.starts_with("(max-block-size: 3.7499rem) and (min-inline-size: 9.0001rem)")
                    || card.starts_with("(max-block-size: 2.125rem)"),
                "{}",
                card.lines().next().unwrap()
            );
        }
    }

    #[test]
    fn the_scene_css_names_only_its_own_pictures_and_no_outside_address() {
        for scene in all() {
            let css = scene.css.to_ascii_lowercase();
            for banned in [
                "@import",
                "http:",
                "https:",
                "expression(",
                "javascript:",
                "</style",
            ] {
                assert!(!css.contains(banned), "{}: {banned}", scene.theme);
            }
            for part in scene.css.split("url(").skip(1) {
                let address = part
                    .split(')')
                    .next()
                    .unwrap()
                    .trim_matches(['"', '\'', ' ']);
                let prefix = format!("{SCENE_PATH}/");
                assert!(
                    address.starts_with(&prefix),
                    "{}: url({address})",
                    scene.theme
                );
                let file = &address[prefix.len()..];
                assert!(
                    art(file).is_some(),
                    "{}: {file} isn't one of its pictures",
                    scene.theme
                );
            }
        }
    }

    #[test]
    fn plains_sets_are_the_eight_old_themes_light_and_dark_and_readable() {
        let plain = sets(PLAIN);
        let keys: Vec<&str> = plain.iter().map(|set| set.key.as_str()).collect();
        assert_eq!(keys, crate::theme::builtin::RETIRED);
        // Plain's own colours are its first set's, both halves.
        let theme = crate::theme::builtin::get(PLAIN).unwrap();
        assert_eq!(plain[0].colours, theme.light);
        assert_eq!(plain[0].dark.as_ref(), theme.dark.as_ref());
        assert!(scene(PLAIN).is_none());
        // All 16 palettes pass the checks the old themes passed.
        for set in plain {
            assert!(is_clean(set), "{}", set.key);
            assert_eq!(set.mode, Mode::Light, "{}", set.key);
            let dark = set.dark.as_ref().unwrap();
            for (half, palette) in [("light", &set.colours), ("dark", dark)] {
                let failures = contrast::check(palette, WORDS_AA);
                assert!(failures.is_empty(), "{} {half}: {failures:?}", set.key);
            }
            assert!(!contrast::is_dark(&set.colours), "{}", set.key);
            assert!(contrast::is_dark(dark), "{}", set.key);
        }
        // A scene's sets have no pair.
        assert!(
            all()
                .iter()
                .all(|scene| sets(scene.theme).iter().all(|set| set.dark.is_none()))
        );
    }

    #[test]
    fn unknown_pictures_fonts_and_set_keys_are_nothing() {
        assert!(art("../theme.json").is_none());
        assert!(art("nothing.svg").is_none());
        assert!(font("../../Cargo.toml").is_none());
        assert!(!is_set_key("Hot-Pink"));
        assert!(!is_set_key("a;b"));
        assert!(!is_set_key(""));
        assert!(is_set_key("hot-pink"));
        assert!(chosen("standard", Some("hot-pink"), None).is_none());
    }
}

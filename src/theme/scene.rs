//! The fun themes' scenes (step 26, `s33`, f89): the look the owner approved in the
//! mockups, built into
//! Bottleship.
//!
//! A scene belongs to a built-in theme and is part of the binary: its CSS,
//! its pictures (SVG), its fonts and its colour sets. Nothing a person or a
//! theme package writes reaches it. The page holds one fixed layer
//! (`<div class="scene">` with `<i class="scene-1">` to `scene-20`) and the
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
//!
//! Pirate is the exception (2026-12-20): one theme with a light and a dark
//! side, each with its own CSS ([`Scene::dark`]). It has no colour sets: its
//! colours are the light and dark ones in its `theme.json`, and the person's
//! light/dark switch, or their device, picks the side as it does for Default.

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use super::manifest::{Palette, is_colour};

/// Where the scenes' pictures are served: `/static/scenes/<file>`.
pub const SCENE_PATH: &str = "/static/scenes";

/// How many empty layer elements the page holds for a scene to draw on.
pub const LAYERS: usize = 20;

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
    /// The name the scene's CSS uses (`"Bottleship Example"`).
    pub family: &'static str,
    /// The file name (`example-regular.woff2`).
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
    /// The dark side of a scene with two (Pirate): `css`, `display` and
    /// `body` are then the light side. Every selector of both sides starts
    /// with `:root` or `:where(:root)`, so the stylesheet can give each rule
    /// its side. `None` for a scene whose colour sets are light or dark.
    pub dark: Option<Side>,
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

/// The dark side of a scene with two sides.
#[derive(Debug, Clone, Copy)]
pub struct Side {
    /// The side's CSS (`themes/<key>/dark.css`), with the rules of
    /// [`Scene::css`].
    pub css: &'static str,
    /// The side's `--font-display`.
    pub display: &'static str,
    /// The side's `--font-body`, unless the owner picked a font.
    pub body: &'static str,
}

impl Scene {
    /// The scene's stylesheets: one, or a light and a dark one.
    pub fn sheets(&self) -> impl Iterator<Item = &'static str> {
        std::iter::once(self.css).chain(self.dark.map(|side| side.css))
    }
}

/// A scene as the stylesheet needs it, built in or downloaded.
#[derive(Debug, Clone)]
pub struct Look<'a> {
    pub theme: &'a str,
    pub css: &'a str,
    pub display: &'a str,
    pub body: &'a str,
    /// The dark side's CSS, `--font-display` and `--font-body`.
    pub dark: Option<(&'a str, &'a str, &'a str)>,
    /// Family, address and weight.
    pub fonts: Vec<(&'a str, String, u16)>,
    pub sets: &'a [ColourSet],
}

impl Scene {
    /// This scene, in the shape the stylesheet is made from.
    pub fn look(&self) -> Look<'static> {
        Look {
            theme: self.theme,
            css: self.css,
            display: self.display,
            body: self.body,
            dark: self.dark.map(|side| (side.css, side.display, side.body)),
            fonts: self
                .fonts
                .iter()
                .map(|font| {
                    let address = format!("{}/{}", super::look::FONT_PATH, font.file);
                    (font.family, address, font.weight)
                })
                .collect(),
            sets: sets(self.theme),
        }
    }
}

/// One named colour set of a scene: light or dark, the 13 colours, and the
/// scene's own colours (sea, sky, glow...).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColourSet {
    /// `a-z` and `-`, at most 24 letters (the database's rule).
    pub key: String,
    /// What people see ("Hot pink").
    pub name: String,
    /// `light` or `dark`. For a set with a [`dark`](Self::dark) pair, the
    /// mode of `colours`.
    pub mode: Mode,
    pub colours: Palette,
    /// The dark half of a light-and-dark pair (Plain's sets had one until
    /// Plain was removed, 2026-12-20). A set with one follows each person's
    /// light/dark choice like an ordinary theme; a scene's sets have none and
    /// are light or dark only.
    #[serde(default)]
    pub dark: Option<Palette>,
    /// The scene's own colours, each `--scene-<name>` in the stylesheet.
    #[serde(default)]
    pub scene: std::collections::BTreeMap<String, String>,
    /// The brightest (or, for a light set, darkest) part of the scene that
    /// words may sit on: the words must read on it too.
    pub brightest: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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

/// Every scene. None is built in: Default draws no scene.
const SCENES: &[Scene] = &[];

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

/// The colour sets of scene theme `key`, in order: the first is the
/// theme's own. Empty for a theme without sets.
pub fn sets(key: &str) -> &'static [ColourSet] {
    static PARSED: OnceLock<Vec<(&'static str, Vec<ColourSet>)>> = OnceLock::new();
    let parsed = PARSED.get_or_init(|| {
        SCENES
            .iter()
            .map(|scene| (scene.theme, scene.sets))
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
    key == "punk"
}

/// Whether `key` could be a colour set's key: the database's own rule.
pub fn is_set_key(key: &str) -> bool {
    (1..=24).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')
}

/// The set to draw for theme `theme`: the person's choice if the theme has
/// it, else the site's, else the theme's own (the first). `None` for a
/// theme without colour sets.
pub fn chosen(theme: &str, person: Option<&str>, site: Option<&str>) -> Option<&'static ColourSet> {
    chosen_of(sets(theme), person, site)
}

/// [`chosen`] among `sets`.
pub fn chosen_of<'a>(
    sets: &'a [ColourSet],
    person: Option<&str>,
    site: Option<&str>,
) -> Option<&'a ColourSet> {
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

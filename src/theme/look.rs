//! The one generated stylesheet: a theme, plus the owner's choices on top of
//! it, plus the colours the personal accessibility switches use.
//!
//! Nothing but a few fixed pieces of text ever goes into the CSS:
//! colours only when they are exactly `#rrggbb` ([`manifest::is_colour`]),
//! corner sizes and font names from fixed lists, and picture addresses
//! that Bottleship builds itself from numbers.

use super::app_colours;
use super::board::{self, Board};
use super::builtin;
use super::contrast::{self, WORDS_AA};
use super::manifest::{self, Corners, FontChoice, Manifest, Palette};
use super::scene::{self, Scene};

/// Where the bundled fonts (and the live package's own font) are served.
pub const FONT_PATH: &str = "/static/fonts";
/// The biggest background picture: 4 MB.
pub const MAX_BACKGROUND_BYTES: usize = 4 * 1024 * 1024;
/// Where the background picture is served.
pub const BACKGROUND_PATH: &str = "/site-background";

const SYSTEM_FONTS: &str =
    "system-ui, -apple-system, \"Segoe UI\", Roboto, \"Noto Sans\", sans-serif";

/// What goes into a stylesheet.
#[derive(Debug, Clone, Copy)]
pub struct Spec<'a> {
    pub manifest: &'a Manifest,
    /// `#rrggbb`, or `None` for the theme's own. Anything else is ignored.
    pub accent: Option<&'a str>,
    /// `None`: the theme's own.
    pub font: Option<FontChoice>,
    /// `None`: the theme's own.
    pub corners: Option<Corners>,
    /// The theme is a package and has a `font.woff2`.
    pub has_own_font: bool,
    /// The version in the background picture's address, when there is a picture.
    pub background: Option<i64>,
    /// The version in the own-font's address.
    pub version: i64,
    /// Default's icons on one colour instead of many (2026-11-29).
    pub one_colour_icons: bool,
    /// Cyberpunk's board strengths, when the owner changed them
    /// (2026-12-03). `None`: scene.css's own defaults.
    pub board: Option<Board>,
}

impl<'a> Spec<'a> {
    /// A theme as it is, with none of the owner's choices on top.
    pub fn plain(manifest: &'a Manifest) -> Self {
        Self {
            manifest,
            accent: None,
            font: None,
            corners: None,
            has_own_font: false,
            background: None,
            version: 0,
            one_colour_icons: false,
            board: None,
        }
    }
}

/// Whether `accent` is readable as a link and as a button on `palette`.
/// Links and "important" words are drawn in it on the page and on boxes, so it
/// needs 4.5 to 1 on both; the words on a button are black or white, whichever
/// reads better, which always reaches 4.5 to 1.
pub fn accent_reads_on(accent: &str, palette: &Palette) -> bool {
    [&palette.background, &palette.surface]
        .into_iter()
        .all(|ground| contrast::contrast(accent, ground).is_some_and(|ratio| ratio >= WORDS_AA))
}

/// `accent`, or the nearest colour to it that [`accent_reads_on`] `palette`
/// (darker on a light page, lighter on a dark one), in 4% steps. `None` for
/// anything that is not a `#rrggbb` colour.
pub fn nearest_readable(accent: &str, palette: &Palette) -> Option<String> {
    if !manifest::is_colour(accent) {
        return None;
    }
    let toward = if contrast::is_dark(palette) {
        (255, 255, 255)
    } else {
        (0, 0, 0)
    };
    (0..=25)
        .map(|step| mix(accent, toward, step * 4))
        .find(|candidate| accent_reads_on(candidate, palette))
}

/// `accent` mixed `percent` of the way toward `to`.
pub(crate) fn mix(accent: &str, to: (u8, u8, u8), percent: u32) -> String {
    let channel = |at: usize, target: u8| -> u8 {
        let from = u32::from(
            accent
                .get(at..at + 2)
                .and_then(|hex| u8::from_str_radix(hex, 16).ok())
                .unwrap_or(0),
        );
        let target = u32::from(target);
        let mixed = (from * (100 - percent) + target * percent + 50) / 100;
        u8::try_from(mixed.min(255)).unwrap_or(255)
    };
    format!(
        "#{:02x}{:02x}{:02x}",
        channel(1, to.0),
        channel(3, to.1),
        channel(5, to.2)
    )
}

/// `palette` with the accent in the places that carry it: links, "important"
/// words and buttons. A palette the accent can't be read on gets the nearest
/// colour that can be.
pub fn with_accent(palette: &Palette, accent: &str) -> Palette {
    let Some(readable) = nearest_readable(accent, palette) else {
        return palette.clone();
    };
    Palette {
        link: readable.clone(),
        important: readable.clone(),
        button_text: contrast::words_on(&readable).to_string(),
        button: readable,
        ..palette.clone()
    }
}

/// Default's app and menu squares on its light grey side (#478): every hue
/// that would not stand out on the grey gets its darker shade from
/// [`app_colours::on_light`], only while the page is light (the person's
/// switch, or a light device when they have not chosen).
fn light_app_rules(light: &Palette) -> String {
    let grounds = [light.background.as_str(), light.surface.as_str()];
    let vars: String = app_colours::HUES
        .iter()
        .filter_map(|hue| {
            let (square, letter) = app_colours::on_light(hue, &grounds);
            (square != hue.square || letter != hue.letter).then(|| {
                format!(
                    "  --app-{key}: {square}; --app-{key}-ink: {letter};\n",
                    key = hue.key
                )
            })
        })
        .collect();
    if vars.is_empty() {
        return String::new();
    }
    let indented: String = vars.lines().map(|line| format!("  {line}\n")).collect();
    format!(
        "@media (prefers-color-scheme: light) {{\n  :root:not([data-mode=\"dark\"]) {{\n{indented}  }}\n}}\n:root[data-mode=\"light\"] {{\n{vars}}}\n"
    )
}

/// The colours, then `--on-dark`: 1 on a dark page and 0 on a light one, for
/// the few things a colour can't say (which copy of a dark logo is shown).
fn variables(palette: &Palette, indent: &str) -> String {
    let mut vars: String = palette
        .entries()
        .iter()
        .map(|(name, value)| format!("{indent}--{name}: {value};\n"))
        .collect();
    let on_dark = u8::from(contrast::is_dark(palette));
    vars.push_str(&format!("{indent}--on-dark: {on_dark};\n"));
    vars
}

/// The Default theme's own layout: the website's dashboard. Its colours
/// are the theme's, so an owner's accent and high contrast reach it too.
const STANDARD_CSS: &str = include_str!("../../themes/standard/look.css");

/// The stored word for Default's icons on one colour (`site_looks.icons`).
pub const ICONS_ONE: &str = "one";

/// Default with its icons on one colour, when the owner picks it.
const STANDARD_ONE_COLOUR_CSS: &str = include_str!("../../themes/standard/one-colour.css");

/// The look's colours, fonts and corners as CSS variables and nothing else
/// (#464): `/theme.css`, which a page's own HTML links to match the site.
/// No `data-mode` rules: a sandboxed page can't know the visitor's choice,
/// so it follows the device's light or dark.
pub fn variables_only(spec: &Spec<'_>) -> String {
    let (css, _, _) = base(spec);
    css
}

/// The font faces, the light set on `:root` and the dark set for a dark
/// device, with the light and dark palettes for the rest of [`build`].
fn base(spec: &Spec<'_>) -> (String, Palette, Option<Palette>) {
    let accent = spec.accent.filter(|accent| manifest::is_colour(accent));
    let dress = |palette: &Palette| match accent {
        Some(accent) => with_accent(palette, accent),
        None => palette.clone(),
    };
    let light = dress(&spec.manifest.light);
    let dark = spec.manifest.dark.as_ref().map(dress);

    let font = spec.font.unwrap_or(spec.manifest.font);
    let corners = spec.corners.unwrap_or(spec.manifest.corners);
    let (mut faces, family) = font_rules(font, spec);
    if font == FontChoice::OpenDyslexic {
        // Jellyfin's and Plex's buttons (#479) keep to a dyslexia-friendly look's font.
        faces.push_str(":root {\n  --brand-jellyfin-font: var(--font-body);\n  --brand-plex-font: var(--font-body);\n}\n");
    }

    let scheme = match (dark.is_some(), contrast::is_dark(&light)) {
        (true, _) => "light dark",
        (false, true) => "dark",
        (false, false) => "light",
    };
    let (radius, radius_sm, pill) = corners.sizes();
    let mut css = faces;
    css.push_str(&format!(
        ":root {{\n  color-scheme: {scheme};\n{}  --font-body: {family};\n  --font-display: {family};\n  --corner-radius: {radius};\n  --corner-radius-sm: {radius_sm};\n  --corner-pill: {pill};\n}}\n",
        variables(&light, "  "),
    ));
    if let Some(dark) = &dark {
        css.push_str(&format!(
            "@media (prefers-color-scheme: dark) {{\n  :root {{\n{}  }}\n}}\n",
            variables(dark, "    ")
        ));
    }
    (css, light, dark)
}

/// The stylesheet for `spec`.
pub fn build(spec: &Spec<'_>) -> String {
    let (mut css, light, dark) = base(spec);
    let accent = spec.accent.filter(|accent| manifest::is_colour(accent));
    let dress = |palette: &Palette| match accent {
        Some(accent) => with_accent(palette, accent),
        None => palette.clone(),
    };
    if let Some(dark) = &dark {
        // A person's own light/dark choice (`data-mode` on the page, see
        // `crate::web::shell`) wins over the device's. Only a theme with
        // both sets has anything to switch between.
        css.push_str(&format!(
            ":root[data-mode=\"light\"] {{\n  color-scheme: light;\n{}}}\n",
            variables(&light, "  ")
        ));
        css.push_str(&format!(
            ":root[data-mode=\"dark\"] {{\n  color-scheme: dark;\n{}}}\n",
            variables(dark, "  ")
        ));
    }
    if let Some(version) = spec.background {
        css.push_str(&format!(
            "body.public {{\n  background-image: url({BACKGROUND_PATH}?v={version});\n  background-size: cover;\n  background-position: center;\n  background-attachment: fixed;\n}}\nbody.public main {{\n  background: var(--surface);\n  border: 0.125rem solid var(--border);\n  border-radius: var(--radius, 0);\n}}\n"
        ));
    }
    if spec.manifest.key == builtin::STANDARD {
        css.push_str(STANDARD_CSS);
        if dark.is_some() {
            css.push_str(&light_app_rules(&light));
        }
        if spec.one_colour_icons {
            css.push_str(STANDARD_ONE_COLOUR_CSS);
        }
    }
    if let Some(sky) = builtin::sky(&spec.manifest.key) {
        css.push_str(&sky_rules(sky, spec.background.is_some()));
    }
    if let Some(scene) = scene::scene(&spec.manifest.key) {
        css.push_str(&scene_rules(scene, spec, &dress));
    } else {
        css.push_str(&paired_set_rules(&spec.manifest.key, &dress));
    }
    css.push_str(&high_contrast_rules());
    css
}

/// A fun theme's scene (step 26, [`scene`]): its fonts, one block per colour
/// set (picked by `data-set` on the page, so one cached stylesheet serves
/// everyone), the scene's own CSS, then the rules that turn it off.
///
/// Only fixed text reaches it: the scene's CSS and font names are part of
/// the binary, set keys and colours are checked ([`scene::is_clean`]) and a
/// set that isn't clean is left out.
fn scene_rules(scene: &Scene, spec: &Spec<'_>, dress: &dyn Fn(&Palette) -> Palette) -> String {
    let mut css = String::new();
    for font in scene.fonts {
        css.push_str(&format!(
            "@font-face {{\n  font-family: \"{}\";\n  src: url({FONT_PATH}/{}) format(\"woff2\");\n  font-weight: {};\n  font-display: swap;\n}}\n",
            font.family, font.file, font.weight
        ));
    }
    // The owner's font, when they picked one, still replaces the body face;
    // headings keep the theme's.
    let body = if spec.font.is_none() {
        format!("  --font-body: {}, {SYSTEM_FONTS};\n", scene.body)
    } else {
        String::new()
    };
    css.push_str(&format!(
        ":root {{\n  --font-display: {}, {SYSTEM_FONTS};\n{body}}}\n",
        scene.display
    ));
    // `:root[data-set]` is as specific as `:root[data-mode]` and comes after
    // it, so a set's own light or dark wins over the person's switch (which
    // the page hides for these themes).
    for set in scene::sets(scene.theme)
        .iter()
        .filter(|set| scene::is_clean(set))
    {
        let mut block = format!(
            ":root[data-set=\"{}\"] {{\n  color-scheme: {};\n{}",
            set.key,
            set.mode.word(),
            variables(&dress(&set.colours), "  ")
        );
        for (name, colour) in &set.scene {
            block.push_str(&format!("  --scene-{name}: {colour};\n"));
        }
        block.push_str("}\n");
        css.push_str(&block);
    }
    css.push_str(scene.css);
    css.push('\n');
    // Letters cut from posters (Punk's name, menu and headings, #478) are hard for readers
    // with dyslexia: with OpenDyslexic they are drawn plainly.
    if spec.font == Some(FontChoice::OpenDyslexic) {
        css.push_str(":root .ransom-letter:nth-child(n) { padding: 0; background: none; color: inherit; font: inherit; text-transform: inherit; rotate: none; translate: none; transform: none; box-shadow: none; clip-path: none; }\n:root :is(.home-intro h1, main h1, main h2):has(.ransom) { display: block; transform: none; }\n");
    }
    // After scene.css, so the owner's board choices win over its defaults.
    if scene.theme == board::THEME
        && let Some(board) = spec.board
    {
        css.push_str(&board.css());
    }
    css.push_str(SCENE_OFF);
    if spec.background.is_some() {
        css.push_str("body.public > .scene { display: none; }\n");
    }
    css
}

/// Plain's colour sets (#470): each a light-and-dark pair, picked by
/// `data-set` on the page like a scene's, that follows the device's light
/// or dark and then the person's own switch, as an ordinary theme does.
/// Nothing for a theme without such sets. Only checked keys and colours
/// reach it ([`scene::is_clean`]).
fn paired_set_rules(theme: &str, dress: &dyn Fn(&Palette) -> Palette) -> String {
    let mut css = String::new();
    for set in scene::sets(theme).iter().filter(|set| scene::is_clean(set)) {
        let Some(dark) = &set.dark else {
            continue;
        };
        let (key, light, dark) = (&set.key, dress(&set.colours), dress(dark));
        css.push_str(&format!(
            ":root[data-set=\"{key}\"] {{\n{}}}\n@media (prefers-color-scheme: dark) {{\n  :root[data-set=\"{key}\"] {{\n{}  }}\n}}\n",
            variables(&light, "  "),
            variables(&dark, "    ")
        ));
        // The person's own switch wins over the device, as for every theme.
        css.push_str(&format!(
            ":root[data-set=\"{key}\"][data-mode=\"light\"] {{\n  color-scheme: light;\n{}}}\n:root[data-set=\"{key}\"][data-mode=\"dark\"] {{\n  color-scheme: dark;\n{}}}\n",
            variables(&light, "  "),
            variables(&dark, "  ")
        ));
    }
    css
}

/// Every scene goes for high contrast (the person's switch, a device asking
/// for more contrast, forced colours): no layer, no shapes, no glow. Less
/// motion (the switch or the device) stops everything moving.
const SCENE_OFF: &str = "html.a11y-contrast .scene { display: none; }\nhtml.a11y-contrast { --font-display: var(--font-body); }\n@media (prefers-contrast: more), (forced-colors: active) {\n  :root { --font-display: var(--font-body); }\n}\nhtml.a11y-contrast *, html.a11y-contrast *::before, html.a11y-contrast *::after { mask-image: none !important; -webkit-mask-image: none !important; clip-path: none !important; text-shadow: none !important; filter: none !important; }\n@media (prefers-contrast: more), (forced-colors: active) {\n  .scene { display: none; }\n  *, *::before, *::after { mask-image: none !important; -webkit-mask-image: none !important; clip-path: none !important; text-shadow: none !important; filter: none !important; }\n}\nhtml.a11y-calm *, html.a11y-calm *::before, html.a11y-calm *::after { animation: none !important; transition: none !important; }\n@media (prefers-reduced-motion: reduce) {\n  *, *::before, *::after { animation: none !important; transition: none !important; }\n}\n";

/// A built-in theme's sky behind every page ([`builtin::Sky`]).
///
/// It is drawn on a fixed layer under the page rather than as the page's own
/// background, so it stays put while the page scrolls on phones too (they
/// ignore `background-attachment: fixed`). `:root body` outranks the page's
/// own `body` rule. Words straight on the sky get a soft glow of its darkest
/// colour behind them ([`builtin::Sky::halo`]); words in boxes, bars and
/// buttons, which have their own solid ground, don't. The sky and the
/// glow go for high contrast, for devices that ask for more
/// contrast or force their own colours, and on public pages that have the
/// owner's picture, which is shown instead.
fn sky_rules(sky: &builtin::Sky, owner_picture: bool) -> String {
    let path = builtin::SKY_PATH;
    let file = sky.file;
    let phone_x = sky.phone_x;
    let halo = sky.halo;
    let mut css = format!(
        ":root body::before {{\n  content: \"\";\n  position: fixed;\n  inset: 0;\n  z-index: -1;\n  pointer-events: none;\n  background: url({path}/{file}) 50% 0 / cover no-repeat, var(--background);\n}}\n@media (max-width: 37.5em) {{\n  :root body::before {{ background-position: {phone_x} 0, 0 0; }}\n}}\nhtml.a11y-contrast body::before {{ display: none; }}\n@media (prefers-contrast: more), (forced-colors: active) {{\n  :root body::before {{ display: none; }}\n}}\n:root body {{ text-shadow: 0 0 1px {halo}, 0 0 2px {halo}, 0 0 4px {halo}, 0 0 8px {halo}; }}\n:root body :is(.site-header, .sidebar, .notice, .banner, .tile, .home-tile, .admin-group, .empty-state, .account-menu, .local-badge, .key, .recovery-codes, .config-text, table, dl, details, .text-input, .button, .button-secondary, .button-danger, .skip-link, a:focus-visible, main > form, .table-wrap, .card, .settings-menu a[aria-current], main a[aria-current]) {{ text-shadow: none; }}\nhtml.a11y-contrast body {{ text-shadow: none; }}\n@media (prefers-contrast: more), (forced-colors: active) {{\n  :root body {{ text-shadow: none; }}\n}}\n"
    );
    if owner_picture {
        css.push_str("body.public::before { display: none; }\n");
    }
    css
}

/// The stylesheet for a theme as it is, and for the people who need it most:
/// what the rescue route serves.
pub fn build_plain(manifest: &Manifest) -> String {
    build(&Spec::plain(manifest))
}

/// The colours of the personal "High contrast" switch, and of devices that
/// ask for more contrast. They come last, and are at least as specific as
/// `:root[data-mode]`, so they win over a theme, an accent and a person's
/// light/dark choice.
fn high_contrast_rules() -> String {
    let palette = &builtin::high_contrast().light;
    format!(
        "html.a11y-contrast, html.a11y-contrast[data-mode], html.a11y-contrast[data-set], html.a11y-contrast[data-set][data-mode] {{\n  color-scheme: dark;\n{0}}}\n@media (prefers-contrast: more) {{\n  :root, :root[data-mode], :root[data-set], :root[data-set][data-mode] {{\n    color-scheme: dark;\n{1}  }}\n}}\n",
        variables(palette, "  "),
        variables(palette, "    ")
    )
}

/// The `@font-face` rules for `font`, and the `font-family` list to use.
fn font_rules(font: FontChoice, spec: &Spec<'_>) -> (String, String) {
    let plain = || (String::new(), SYSTEM_FONTS.to_string());
    match font {
        FontChoice::System => plain(),
        FontChoice::Own if !spec.has_own_font => plain(),
        FontChoice::Own => (
            format!(
                "@font-face {{\n  font-family: \"Bottleship Own\";\n  src: url({FONT_PATH}/own.woff2?v={}) format(\"woff2\");\n  font-weight: 400 700;\n  font-display: swap;\n}}\n",
                spec.version
            ),
            format!("\"Bottleship Own\", {SYSTEM_FONTS}"),
        ),
        bundled => {
            let key = bundled.key();
            let name = format!("Bottleship {key}");
            let face = |weight: u16, file: &str| {
                format!(
                    "@font-face {{\n  font-family: \"{name}\";\n  src: url({FONT_PATH}/{key}-{file}.woff2) format(\"woff2\");\n  font-weight: {weight};\n  font-display: swap;\n}}\n"
                )
            };
            (
                face(400, "regular") + &face(700, "bold"),
                format!("\"{name}\", {SYSTEM_FONTS}"),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn every_var_in_bottleship_css() -> Vec<String> {
        let site = include_str!("../../static/bottleship.css");
        let mut names = Vec::new();
        let mut rest = site;
        while let Some(at) = rest.find("var(--") {
            let start = at + "var(--".len();
            let end = rest[start..].find(')').unwrap() + start;
            let name = rest[start..end].split(',').next().unwrap().to_string();
            // Names the site stylesheet sets for itself (spacing, layers
            // worked out from the theme's colours) need nothing from a theme.
            if !site.contains(&format!("--{name}:")) {
                names.push(name);
            }
            rest = &rest[end..];
        }
        names.sort();
        names.dedup();
        names
    }

    #[test]
    fn every_colour_name_is_defined_for_every_combination_of_choices() {
        let names = every_var_in_bottleship_css();
        assert!(names.len() >= 13, "{names:?}");
        for manifest in builtin::all() {
            for accent in [None, Some("#1a4fbf"), Some("#ffe066"), Some("#102030")] {
                for font in std::iter::once(None).chain(FontChoice::ALL.map(Some)) {
                    for corners in std::iter::once(None).chain(Corners::ALL.map(Some)) {
                        let css = build(&Spec {
                            accent,
                            font,
                            corners,
                            has_own_font: true,
                            background: Some(3),
                            version: 7,
                            ..Spec::plain(manifest)
                        });
                        for name in &names {
                            assert!(
                                css.contains(&format!("--{name}:")),
                                "{} {accent:?} {font:?} {corners:?} lacks --{name}",
                                manifest.key
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_accent_is_readable_in_every_colour_set_it_ends_up_in() {
        // Pale yellow is unreadable on a white page: it is nudged darker.
        // On a dark page (Default, Midnight) a dark blue is nudged lighter.
        for accent in ["#ffe066", "#102030", "#777777", "#00ff00"] {
            for manifest in builtin::all() {
                let light = with_accent(&manifest.light, accent);
                assert!(accent_reads_on(&light.link, &manifest.light), "{accent}");
                assert_eq!(light.link, light.button);
                assert!(contrast::contrast(&light.button_text, &light.button).unwrap() >= WORDS_AA);
                assert!(contrast::check(&light, WORDS_AA).is_empty(), "{accent}");
                if let Some(dark) = &manifest.dark {
                    let dark = with_accent(dark, accent);
                    assert!(contrast::check(&dark, WORDS_AA).is_empty(), "{accent}");
                }
            }
            // Plain's colour sets, both halves (#470).
            for set in scene::sets(scene::PLAIN) {
                for palette in std::iter::once(&set.colours).chain(set.dark.as_ref()) {
                    let dressed = with_accent(palette, accent);
                    assert!(
                        contrast::check(&dressed, WORDS_AA).is_empty(),
                        "{accent} {}",
                        set.key
                    );
                }
            }
        }
    }

    #[test]
    fn plains_sets_follow_the_device_and_the_persons_switch_and_high_contrast_wins() {
        let plain = builtin::get(scene::PLAIN).unwrap();
        let css = build(&Spec::plain(plain));
        let meadow = &scene::sets(scene::PLAIN)[1];
        let dark = meadow.dark.as_ref().unwrap();
        let light_block = css.find(":root[data-set=\"meadow\"] {").unwrap();
        assert!(
            css[light_block..].contains(&format!("--background: {};", meadow.colours.background))
        );
        let device_dark = css
            .find("@media (prefers-color-scheme: dark) {\n  :root[data-set=\"meadow\"] {")
            .unwrap();
        assert!(css[device_dark..].contains(&format!("--background: {};", dark.background)));
        let switch_dark = css
            .find(":root[data-set=\"meadow\"][data-mode=\"dark\"] {")
            .unwrap();
        assert!(css[switch_dark..].contains(&format!("--background: {};", dark.background)));
        assert!(css.contains(":root[data-set=\"meadow\"][data-mode=\"light\"] {"));
        // High contrast comes later and is at least as specific.
        let contrast_rule = css.find("html.a11y-contrast[data-set][data-mode]").unwrap();
        assert!(contrast_rule > switch_dark);
        assert!(css.contains(":root[data-set][data-mode] {"));
        // No scene for Plain, and no set rules for a theme without sets.
        assert!(!css.contains("--scene-"));
        let paper = build(&Spec::plain(builtin::get("paper").unwrap()));
        assert!(!paper.contains(":root[data-set=\""));
    }

    #[test]
    fn defaults_light_grey_darkens_the_pale_app_squares() {
        let css = build(&Spec::plain(builtin::standard()));
        let light = css.find(":root[data-mode=\"light\"] {\n  --app-").unwrap();
        assert!(css[light..].contains("--app-amber:"));
        // Every square is checked; slate is darkened too since the grey got
        // darker ( 2026-12-06: "basically just white").
        assert!(css[light..].contains("--app-slate:"));
        assert!(css.contains(":root:not([data-mode=\"dark\"])"));
        // Not on a theme without a light grey side.
        let paper = build(&Spec::plain(builtin::get("paper").unwrap()));
        assert!(!paper.contains("--app-amber: #"));
    }

    #[test]
    fn a_readable_accent_is_kept_exactly() {
        // A light page (Default is dark since 2026-11-29).
        let standard = builtin::get("paper").unwrap();
        assert!(accent_reads_on("#1a4fbf", &standard.light));
        assert_eq!(
            nearest_readable("#1a4fbf", &standard.light).as_deref(),
            Some("#1a4fbf")
        );
        // Too pale for white: the suggestion is the same hue, darker.
        let suggestion = nearest_readable("#ffe066", &standard.light).unwrap();
        assert_ne!(suggestion, "#ffe066");
        assert!(accent_reads_on(&suggestion, &standard.light));
        assert_eq!(nearest_readable("red", &standard.light), None);
    }

    #[test]
    fn nothing_but_colours_and_fixed_words_reach_the_css() {
        let manifest = builtin::standard();
        let css = build(&Spec {
            accent: Some("#fff;}body{display:none"),
            ..Spec::plain(manifest)
        });
        assert!(!css.contains("display:none"));
        assert!(!css.contains("#fff;"));
        let css = build(&Spec {
            accent: Some("#ABCDEF"),
            ..Spec::plain(manifest)
        });
        assert!(!css.contains("#abcdef") && !css.contains("#ABCDEF"));
    }

    #[test]
    fn with_opendyslexic_punks_menu_letters_are_plain() {
        // #478: Punk cuts the menu's words into letters from different
        // posters; readers with dyslexia get them plainly.
        let punk = builtin::get("punk").unwrap();
        let plain_letters = ":root .ransom-letter:nth-child(n) { padding: 0;";
        let dyslexic = build(&Spec {
            font: Some(FontChoice::OpenDyslexic),
            ..Spec::plain(punk)
        });
        assert!(dyslexic.contains(plain_letters));
        assert!(!build(&Spec::plain(punk)).contains(plain_letters));
        // Larger text and high contrast get them plainly too.
        assert!(dyslexic.contains("html.a11y-large .ransom-letter:nth-child(n)"));
        assert!(dyslexic.contains("html.a11y-contrast .ransom-letter:nth-child(n)"));
    }

    #[test]
    fn fonts_corners_and_the_picture_land_where_they_should() {
        let manifest = builtin::standard();
        let css = build(&Spec {
            font: Some(FontChoice::Nunito),
            corners: Some(Corners::Round),
            background: Some(4),
            ..Spec::plain(manifest)
        });
        assert!(css.contains("/static/fonts/nunito-regular.woff2"));
        assert!(css.contains("/static/fonts/nunito-bold.woff2"));
        assert!(css.contains("--font-body: \"Bottleship nunito\", system-ui"));
        assert!(css.contains("--corner-radius: 0.875rem;"));
        assert!(css.contains("--corner-pill: 999px;"));
        assert!(css.contains("body.public {"));
        assert!(css.contains("/site-background?v=4)"));
        assert!(!css.contains("draft=1"));
        // Without a picture there is no picture rule.
        assert!(!build(&Spec::plain(manifest)).contains("site-background"));
        // "own" without a package font falls back to the system fonts.
        let own = build(&Spec {
            font: Some(FontChoice::Own),
            ..Spec::plain(manifest)
        });
        assert!(!own.contains("own.woff2") && !own.contains("Bottleship Own"));
        assert!(own.contains("--font-body: system-ui"));
        let own = build(&Spec {
            font: Some(FontChoice::Own),
            has_own_font: true,
            version: 9,
            ..Spec::plain(manifest)
        });
        assert!(own.contains("/static/fonts/own.woff2?v=9)"));
    }

    #[test]
    fn the_high_contrast_colours_come_last_and_for_devices_that_ask() {
        let css = build_plain(builtin::standard());
        let contrast_at = css.find("html.a11y-contrast").unwrap();
        assert!(contrast_at > css.find(":root").unwrap());
        assert!(css.contains("@media (prefers-contrast: more)"));
        assert!(css.contains("--link: #ffff00;"));
    }

    #[test]
    fn a_two_sided_theme_has_a_light_and_a_dark_override_for_a_persons_choice() {
        let manifest = builtin::get("paper").unwrap();
        let css = build(&Spec::plain(manifest));
        let dark = manifest.dark.as_ref().unwrap();
        let light_block = css.split(":root[data-mode=\"light\"]").nth(1).unwrap();
        assert!(light_block.contains(&format!("--background: {};", manifest.light.background)));
        let dark_block = css.split(":root[data-mode=\"dark\"]").nth(1).unwrap();
        assert!(dark_block.contains(&format!("--background: {};", dark.background)));
        assert!(dark_block.contains("color-scheme: dark;"));
        // The device's own switch is still there for people who chose Auto.
        assert!(css.contains("@media (prefers-color-scheme: dark)"));
        // The personal high-contrast switch still wins over a chosen mode.
        assert!(css.contains("html.a11y-contrast[data-mode]"));
        // It comes after the person's mode, so it wins.
        assert!(css.rfind("html.a11y-contrast").unwrap() > css.rfind(":root[data-mode=").unwrap());
    }

    #[test]
    fn midnight_has_its_sky_behind_every_page_and_the_others_have_none() {
        let css = build(&Spec::plain(builtin::get("midnight").unwrap()));
        assert!(css.contains(":root body::before {"));
        assert!(css.contains("url(/static/skies/midnight-1.webp)"));
        // Not only behind the sign-in screen and public pages.
        assert!(!css.contains("body.public::before"));
        // High contrast takes it away, and it comes before the
        // high-contrast colours.
        assert!(css.contains("html.a11y-contrast body::before { display: none; }"));
        // Words on the sky have a dark glow behind them; words in boxes don't.
        assert!(css.contains("text-shadow: 0 0 1px #030820"));
        assert!(css.contains(":is(.site-header, .sidebar,"));
        assert!(css.find("body::before").unwrap() < css.rfind("html.a11y-contrast").unwrap());
        // The fun themes have scenes instead (step 26), which draw on their
        // own layer, not on `body::before`.
        for key in ["standard", "paper", "harbour"] {
            let css = build(&Spec::plain(builtin::get(key).unwrap()));
            assert!(!css.contains("body::before"), "{key}");
        }
    }

    #[test]
    fn the_owners_picture_replaces_the_sky_on_public_pages() {
        let mut spec = Spec::plain(builtin::get("midnight").unwrap());
        spec.background = Some(4);
        let css = build(&spec);
        assert!(css.contains("body.public::before { display: none; }"));
        assert!(css.contains("/site-background?v=4"));
    }

    #[test]
    fn one_sided_themes_have_nothing_to_switch() {
        // Paper and Default (#478) have both sides; Midnight has only one.
        let css = build(&Spec::plain(builtin::get("midnight").unwrap()));
        assert!(!css.contains("[data-mode=\""));
        assert!(!css.contains("prefers-color-scheme"));
    }
}

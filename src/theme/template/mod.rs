//! The theme template (0.0.5, stage 1): a theme an admin makes in the
//! browser, always on Default's layout.
//!
//! - [`colours`]: the thirteen colours worked out from three.
//! - [`picture`]: a background picture drawn again without its hidden
//!   details, and how far it must be dimmed for words to stay readable.

pub mod colours;
pub mod picture;

use crate::theme::look::BACKGROUND_PATH;
use crate::theme::manifest::Palette;
use picture::Shades;

/// Every template's key starts with this. Keys are ours, never typed.
const KEY_START: &str = "tpl-";
const KEY_DIGITS: usize = 12;

/// Whether `key` is shaped like a template's. No package may take one.
#[must_use]
pub fn is_key(key: &str) -> bool {
    key.strip_prefix(KEY_START).is_some_and(|rest| {
        rest.len() == KEY_DIGITS
            && rest
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    })
}

/// A new key, or `None` when the system has no random numbers to give.
#[must_use]
pub fn new_key() -> Option<String> {
    let mut bytes = [0_u8; KEY_DIGITS / 2];
    getrandom::fill(&mut bytes).ok()?;
    let digits: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    Some([KEY_START, &digits].concat())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Light,
    Dark,
}

impl Side {
    pub const ALL: [Self; 2] = [Self::Light, Self::Dark];

    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|side| side.key() == key)
    }
}

/// What a template's stylesheet needs besides its colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pictures {
    pub light: Option<Shades>,
    pub dark: Option<Shades>,
    pub behind_pages: bool,
    pub dimming: u8,
    pub version: i64,
}

impl Pictures {
    /// The picture rules: the chosen dimming, or more where a side's words
    /// need it. `own_picture`: the admin's own background picture covers the
    /// public pages, as it does on any theme.
    #[must_use]
    pub fn css(&self, light: &Palette, dark: Option<&Palette>, own_picture: bool) -> String {
        let shown = |side: Side, shades: Option<Shades>, palette: &Palette| {
            let Some((shades, [red, green, blue])) =
                shades.zip(picture::parts(&palette.background))
            else {
                return "none".to_string();
            };
            let dimming = self.dimming.max(picture::least_dimming(palette, shades));
            let veil = format!("rgb({red} {green} {blue} / {dimming}%)");
            let (side, version) = (side.key(), self.version);
            format!(
                "linear-gradient({veil}, {veil}), url({BACKGROUND_PATH}?side={side}&v={version})"
            )
        };
        let for_light = shown(Side::Light, self.light, light);
        let for_dark = match dark {
            Some(dark) => shown(Side::Dark, self.dark, dark),
            None => for_light.clone(),
        };
        if for_light == "none" && for_dark == "none" {
            return String::new();
        }
        let pages = match (own_picture, self.behind_pages) {
            (false, true) => "body",
            (true, true) => "body:not(.public)",
            (false, false) => "body.public",
            (true, false) => return String::new(),
        };
        let mut css = format!(
            ":root {{ --template-picture: {for_light}; }}\n@media (prefers-color-scheme: dark) {{ :root {{ --template-picture: {for_dark}; }} }}\n:root[data-mode=\"light\"] {{ --template-picture: {for_light}; }}\n:root[data-mode=\"dark\"] {{ --template-picture: {for_dark}; }}\nhtml:root:not(.a11y-contrast) {pages} {{\n  background-image: var(--template-picture);\n  background-size: cover;\n  background-position: center;\n  background-attachment: fixed;\n}}\n@media (prefers-contrast: more) {{ html:root:not(.a11y-contrast) {pages} {{ background-image: none; }} }}\n"
        );
        if !own_picture {
            css.push_str("body.public main {\n  background: var(--surface);\n  border: 0.125rem solid var(--border);\n  border-radius: var(--radius, 0);\n}\n");
        }
        css
    }
}

/// The colours of one sample on the editor's page.
#[must_use]
pub fn sample_css(side: Side, palette: &Palette) -> String {
    let colours: String = palette
        .entries()
        .iter()
        .map(|(name, value)| format!("--{name}: {value}; "))
        .collect();
    format!("[data-sample=\"{}\"] {{ {colours}}}\n", side.key())
}

/// A template as a theme package: its file name (without `.zip`) and the
/// zip. The key inside is made from the name, as a template's own key means
/// nothing elsewhere.
pub fn exported(
    mut manifest: crate::theme::manifest::Manifest,
    pictures: &[(Side, Vec<u8>)],
) -> std::io::Result<(String, Vec<u8>)> {
    use std::io::Write;
    let key = key_from(&manifest.name);
    manifest.key.clone_from(&key);
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let mut put = |name: &str, bytes: &[u8]| -> std::io::Result<()> {
        writer
            .start_file(name, options)
            .map_err(std::io::Error::other)?;
        writer.write_all(bytes)
    };
    let json = serde_json::to_vec_pretty(&manifest).map_err(std::io::Error::other)?;
    put("theme.json", &json)?;
    for (side, jpeg) in pictures {
        put(
            match side {
                Side::Light => "background.jpg",
                Side::Dark => "background-dark.jpg",
            },
            jpeg,
        )?;
    }
    let zip = writer.finish().map_err(std::io::Error::other)?;
    Ok((key, zip.into_inner()))
}

/// How a saved template's file is named for the browser.
#[must_use]
pub fn disposition(name: &str) -> String {
    format!("attachment; filename=\"{name}.zip\"")
}

/// A picture in the editor: its address moves with every change.
pub const SHOWN_CACHE: &str = "private, max-age=86400";

/// A package key from a name: its letters and digits, with hyphens between.
fn key_from(name: &str) -> String {
    let mut key = String::new();
    for letter in name.to_lowercase().chars() {
        if letter.is_ascii_alphanumeric() {
            key.push(letter);
        } else if !key.is_empty() && !key.ends_with('-') {
            key.push('-');
        }
    }
    key.truncate(24);
    let key = key.trim_end_matches('-');
    if key.is_empty() {
        return "my-theme".to_string();
    }
    if crate::theme::builtin::is_reserved(key) {
        return ["my-", key].concat();
    }
    key.to_string()
}

/// What a template adds to Default's layout: its glints and round avatar
/// take the template's own button colour instead of Default's violet.
pub const LAYOUT_CSS: &str = ":root, :root[data-mode] {\n  --glint-a: var(--button); --glint-b: var(--button); --glint-c: var(--button);\n}\n@media (prefers-color-scheme: dark) { :root:not([data-mode=\"light\"]) { --glint-a: var(--button); --glint-b: var(--button); --glint-c: var(--button); } }\n@media (prefers-color-scheme: light) { :root:not([data-mode=\"dark\"]) { --glint-b: var(--button); } }\n:root .account-menu summary { color: var(--button-text); }\n";

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_ours_and_nothing_else_is_one() {
        let key = new_key().unwrap();
        assert!(
            is_key(&key) && crate::theme::manifest::is_key(&key),
            "{key}"
        );
        assert!(crate::theme::builtin::is_reserved(&key));
        for other in [
            "",
            "tpl-",
            "tpl-0123456789a",
            "tpl-0123456789AB",
            "my-lagoon",
            "standard",
        ] {
            assert!(!is_key(other), "{other}");
        }
    }

    #[test]
    fn an_exported_template_reads_back_as_a_package() {
        let mut manifest = crate::theme::builtin::standard().clone();
        manifest.name = "Paper".to_string();
        let jpeg = {
            let mut out = std::io::Cursor::new(Vec::new());
            image::DynamicImage::from(image::RgbImage::new(4, 4))
                .write_to(&mut out, image::ImageFormat::Jpeg)
                .unwrap();
            out.into_inner()
        };
        let pictures = [(Side::Light, jpeg.clone()), (Side::Dark, jpeg.clone())];
        let (name, zip) = exported(manifest.clone(), &pictures).unwrap();
        // Not a built-in theme's key.
        assert_eq!(name, "my-paper");
        let package = crate::theme::package::read(&zip).unwrap();
        assert_eq!(package.manifest.light, manifest.light);
        assert_eq!(package.manifest.dark, manifest.dark);
        assert_eq!(package.background, Some(("image/jpeg", jpeg.clone())));
        assert_eq!(package.background_dark, Some(("image/jpeg", jpeg)));
        for (name, key) in [
            ("", "my-theme"),
            ("\u{1f980}", "my-theme"),
            ("  Deep  Sea! ", "deep-sea"),
            ("tpl-0123456789ab", "my-tpl-0123456789ab"),
            (
                "A name that is far too long for a key",
                "a-name-that-is-far-too-l",
            ),
        ] {
            assert_eq!(key_from(name), key);
            assert!(crate::theme::manifest::is_key(&key_from(name)));
        }
    }

    #[test]
    fn a_picture_is_dimmed_at_least_as_far_as_its_words_need() {
        let set = colours::palette(colours::Picks {
            background: "#0b0c14",
            surface: "#13151f",
            accent: "#9aa1f2",
        })
        .unwrap();
        let white = Shades {
            darkest: [255; 3],
            brightest: [255; 3],
        };
        let least = picture::least_dimming(&set, white);
        let mut pictures = Pictures {
            light: Some(white),
            dark: None,
            behind_pages: false,
            dimming: 0,
            version: 7,
        };
        let css = pictures.css(&set, None, false);
        assert!(css.contains(&format!("rgb(11 12 20 / {least}%)")), "{css}");
        assert!(css.contains("/site-background?side=light&v=7"));
        assert!(css.contains("not(.a11y-contrast) body.public {"));
        // More than needed is kept as chosen.
        pictures.dimming = 95;
        assert!(pictures.css(&set, None, false).contains("/ 95%)"));
        // The admin's own picture wins on public pages.
        assert_eq!(pictures.css(&set, None, true), "");
        pictures.behind_pages = true;
        let css = pictures.css(&set, None, true);
        assert!(css.contains("body:not(.public) {") && !css.contains("body.public main"));
        pictures.light = None;
        assert_eq!(pictures.css(&set, None, false), "");
    }
}

//! `theme.json`: what a theme says about itself.
//!
//! The same file format is used by the built-in themes and by uploaded
//! packages. Everything is checked when it is read: colours must be exactly
//! `#rrggbb` (lower case), the font and the corners one of a fixed list, no
//! field may be missing or unknown. That is what keeps CSS from slipping in
//! through a value.

use serde::{Deserialize, Serialize};

use super::contrast::{self, Failure, WORDS_AA};

/// The only `format` there is so far.
pub const FORMAT: u32 = 1;
pub const KEY_MAX: usize = 32;
pub const NAME_MAX: usize = 40;
pub const DESCRIPTION_MAX: usize = 200;
/// A `theme.json` bigger than this is not one.
pub const MANIFEST_MAX_BYTES: usize = 16 * 1024;

/// The 13 colours a theme gives a name to. Every one is used by `bottleship.css`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Palette {
    pub text: String,
    pub muted: String,
    pub background: String,
    pub surface: String,
    pub border: String,
    pub link: String,
    pub focus: String,
    #[serde(rename = "focus-outline")]
    pub focus_outline: String,
    pub problem: String,
    pub done: String,
    pub important: String,
    pub button: String,
    #[serde(rename = "button-text")]
    pub button_text: String,
}

impl Palette {
    /// Each colour with the name it has in the stylesheet (`--name`).
    pub fn entries(&self) -> [(&'static str, &str); 13] {
        [
            ("text", &self.text),
            ("muted", &self.muted),
            ("background", &self.background),
            ("surface", &self.surface),
            ("border", &self.border),
            ("link", &self.link),
            ("focus", &self.focus),
            ("focus-outline", &self.focus_outline),
            ("problem", &self.problem),
            ("done", &self.done),
            ("important", &self.important),
            ("button", &self.button),
            ("button-text", &self.button_text),
        ]
    }

    /// Whether every colour is exactly `#rrggbb`, lower case.
    pub fn is_well_written(&self) -> bool {
        self.entries().iter().all(|(_, colour)| is_colour(colour))
    }
}

/// Exactly `#` and six lower-case hexadecimal digits: nothing else may
/// ever reach a stylesheet as a colour.
pub fn is_colour(text: &str) -> bool {
    text.len() == 7
        && text.starts_with('#')
        && text[1..]
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// The fonts a look may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FontChoice {
    System,
    Atkinson,
    Literata,
    Nunito,
    /// The Default theme's typeface.
    Geist,
    /// OpenDyslexic, for readers with dyslexia.
    OpenDyslexic,
    /// The `font.woff2` inside the theme's package.
    Own,
}

impl FontChoice {
    pub const ALL: [FontChoice; 7] = [
        FontChoice::System,
        FontChoice::Atkinson,
        FontChoice::Literata,
        FontChoice::Nunito,
        FontChoice::Geist,
        FontChoice::OpenDyslexic,
        FontChoice::Own,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Atkinson => "atkinson",
            Self::Literata => "literata",
            Self::Nunito => "nunito",
            Self::OpenDyslexic => "opendyslexic",
            Self::Geist => "geist",
            Self::Own => "own",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|font| font.key() == key)
    }
}

/// How round the corners of boxes and buttons are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Corners {
    Square,
    Small,
    Round,
}

impl Corners {
    pub const ALL: [Corners; 3] = [Corners::Square, Corners::Small, Corners::Round];

    pub fn key(self) -> &'static str {
        match self {
            Self::Square => "square",
            Self::Small => "small",
            Self::Round => "round",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|corners| corners.key() == key)
    }

    /// The corner sizes the stylesheet uses, as `(--corner-radius` for
    /// cards, `--corner-radius-sm` for inputs and menu items, `--corner-pill`
    /// for buttons and chips). `bottleship.css` turns them into `--radius`,
    /// `--radius-sm` and `--pill`. Round is the Default look (DESIGN.md).
    pub fn sizes(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Square => ("0", "0", "0"),
            // Buttons stay pills: a theme with small corners keeps the
            // layout's round buttons (2026-11-17).
            Self::Small => ("0.375rem", "0.25rem", "999px"),
            Self::Round => ("0.875rem", "0.5rem", "999px"),
        }
    }
}

/// How pages move (#547). A theme names the one it starts with; the owner can
/// pick another. Every one of them is still for a device or a person that
/// asks for less motion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Motion {
    /// Pages change at once. A theme that names none has this one.
    #[default]
    #[serde(rename = "none")]
    Still,
    Sharpen,
    Glide,
    Drift,
    Bounce,
    Fade,
    Sweep,
    Iris,
    Turn,
    Tide,
    Warp,
    Glitch,
    Stamp,
    Melt,
    Downpour,
    Crumble,
    Pixelate,
    Dissolve,
}

impl Motion {
    pub const ALL: [Motion; 18] = [
        Motion::Still,
        Motion::Sharpen,
        Motion::Glide,
        Motion::Drift,
        Motion::Bounce,
        Motion::Fade,
        Motion::Sweep,
        Motion::Iris,
        Motion::Turn,
        Motion::Tide,
        Motion::Warp,
        Motion::Glitch,
        Motion::Stamp,
        Motion::Melt,
        Motion::Downpour,
        Motion::Crumble,
        Motion::Pixelate,
        Motion::Dissolve,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Still => "none",
            Self::Sharpen => "sharpen",
            Self::Glide => "glide",
            Self::Drift => "drift",
            Self::Bounce => "bounce",
            Self::Fade => "fade",
            Self::Sweep => "sweep",
            Self::Iris => "iris",
            Self::Turn => "turn",
            Self::Tide => "tide",
            Self::Warp => "warp",
            Self::Glitch => "glitch",
            Self::Stamp => "stamp",
            Self::Melt => "melt",
            Self::Downpour => "downpour",
            Self::Crumble => "crumble",
            Self::Pixelate => "pixelate",
            Self::Dissolve => "dissolve",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|motion| motion.key() == key)
    }

    /// The motion's own small stylesheet, added to the theme's.
    pub fn css(self) -> &'static str {
        match self {
            Self::Still => "",
            Self::Sharpen => include_str!("../../themes/motion/sharpen.css"),
            Self::Glide => include_str!("../../themes/motion/glide.css"),
            Self::Drift => include_str!("../../themes/motion/drift.css"),
            Self::Bounce => include_str!("../../themes/motion/bounce.css"),
            Self::Fade => include_str!("../../themes/motion/fade.css"),
            Self::Sweep => include_str!("../../themes/motion/sweep.css"),
            Self::Iris => include_str!("../../themes/motion/iris.css"),
            Self::Turn => include_str!("../../themes/motion/turn.css"),
            Self::Tide => include_str!("../../themes/motion/tide.css"),
            Self::Warp => include_str!("../../themes/motion/warp.css"),
            Self::Glitch => include_str!("../../themes/motion/glitch.css"),
            Self::Stamp => include_str!("../../themes/motion/stamp.css"),
            Self::Melt => include_str!("../../themes/motion/melt.css"),
            Self::Downpour => include_str!("../../themes/motion/downpour.css"),
            Self::Crumble => include_str!("../../themes/motion/crumble.css"),
            Self::Pixelate => include_str!("../../themes/motion/pixelate.css"),
            Self::Dissolve => include_str!("../../themes/motion/dissolve.css"),
        }
    }

    /// Drawn by `static/motion.js`: the page needs the script for it.
    fn is_pixels(self) -> bool {
        matches!(
            self,
            Self::Melt | Self::Downpour | Self::Crumble | Self::Pixelate | Self::Dissolve
        )
    }

    /// Whether a page of this look needs `static/motion.js`: the owner's pick,
    /// or else the theme's own. An installed or home-made theme can name any
    /// motion, so it gets the script, which does nothing for the others.
    pub fn needs_script(picked: Option<&str>, theme: &str) -> bool {
        match picked.and_then(Self::from_key) {
            Some(motion) => motion.is_pixels(),
            None => crate::theme::builtin::get(theme).is_none_or(|m| m.motion.is_pixels()),
        }
    }

    fn is_still(&self) -> bool {
        *self == Self::Still
    }
}

/// A theme, as `theme.json` writes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub format: u32,
    pub key: String,
    pub name: String,
    pub description: String,
    pub light: Palette,
    /// With a second set, the device chooses between the two.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dark: Option<Palette>,
    pub font: FontChoice,
    pub corners: Corners,
    #[serde(default, skip_serializing_if = "Motion::is_still")]
    pub motion: Motion,
}

/// Why a `theme.json` was refused.
#[derive(Debug, Clone, PartialEq)]
pub enum ManifestRefused {
    /// Not JSON, a missing or unknown field, or a wrong kind of value.
    NotUnderstood,
    /// `format` is not 1.
    WrongFormat,
    BadKey,
    BadName,
    BadDescription,
    /// A colour that is not exactly `#rrggbb`.
    BadColour,
    /// Colours that are too faint to read.
    TooFaint(Vec<Failure>),
}

impl Manifest {
    /// Reads and checks a `theme.json`. `reserved` are keys a package may not
    /// take (the built-in themes').
    pub fn parse(json: &[u8]) -> Result<Self, ManifestRefused> {
        if json.len() > MANIFEST_MAX_BYTES {
            return Err(ManifestRefused::NotUnderstood);
        }
        let manifest: Manifest =
            serde_json::from_slice(json).map_err(|_| ManifestRefused::NotUnderstood)?;
        if manifest.format != FORMAT {
            return Err(ManifestRefused::WrongFormat);
        }
        if !is_key(&manifest.key) {
            return Err(ManifestRefused::BadKey);
        }
        let name = manifest.name.trim();
        if name.is_empty() || name.chars().count() > NAME_MAX || has_control(name) {
            return Err(ManifestRefused::BadName);
        }
        let description = manifest.description.trim();
        if description.chars().count() > DESCRIPTION_MAX || has_control(description) {
            return Err(ManifestRefused::BadDescription);
        }
        if !manifest.palettes().all(Palette::is_well_written) {
            return Err(ManifestRefused::BadColour);
        }
        let failures: Vec<Failure> = manifest
            .palettes()
            .flat_map(|palette| contrast::check(palette, WORDS_AA))
            .collect();
        if failures.is_empty() {
            Ok(manifest)
        } else {
            Err(ManifestRefused::TooFaint(failures))
        }
    }

    /// The light set, then the dark one when there is one.
    pub fn palettes(&self) -> impl Iterator<Item = &Palette> {
        std::iter::once(&self.light).chain(self.dark.as_ref())
    }
}

/// `a-z`, `0-9` and `-`, 1 to [`KEY_MAX`] characters, not starting or ending with `-`.
pub fn is_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= KEY_MAX
        && !key.starts_with('-')
        && !key.ends_with('-')
        && key
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

fn has_control(text: &str) -> bool {
    text.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]
    use super::*;

    fn json_with(change: impl FnOnce(&mut serde_json::Value)) -> Vec<u8> {
        let mut value: serde_json::Value =
            serde_json::from_str(include_str!("../../themes/standard/theme.json")).unwrap();
        value["key"] = "mine".into();
        change(&mut value);
        serde_json::to_vec(&value).unwrap()
    }

    #[test]
    fn a_good_manifest_is_read() {
        let manifest = Manifest::parse(&json_with(|_| {})).unwrap();
        assert_eq!(manifest.key, "mine");
        assert_eq!(manifest.corners, Corners::Round);
        assert_eq!(manifest.font, FontChoice::Geist);
    }

    #[test]
    fn bad_colours_are_refused() {
        for bad in [
            "red",
            "#fff",
            "#123456;}",
            "#ABCDEF",
            "#12345g",
            "rgb(0,0,0)",
            "",
        ] {
            let json = json_with(|value| value["light"]["link"] = bad.into());
            assert_eq!(
                Manifest::parse(&json),
                Err(ManifestRefused::BadColour),
                "{bad}"
            );
        }
    }

    #[test]
    fn unknown_missing_and_odd_fields_are_refused() {
        type Change = Box<dyn FnOnce(&mut serde_json::Value)>;
        let cases: Vec<Change> = vec![
            Box::new(|v| v["css"] = "body{display:none}".into()),
            Box::new(|v| v["light"]["extra"] = "#000000".into()),
            Box::new(|v| {
                v.as_object_mut().unwrap().remove("description");
            }),
            Box::new(|v| v["font"] = "comic".into()),
            Box::new(|v| v["corners"] = "pointy".into()),
            Box::new(|v| v["format"] = "one".into()),
        ];
        for case in cases {
            assert_eq!(
                Manifest::parse(&json_with(case)),
                Err(ManifestRefused::NotUnderstood)
            );
        }
        assert_eq!(
            Manifest::parse(b"not json"),
            Err(ManifestRefused::NotUnderstood)
        );
        assert_eq!(
            Manifest::parse(&json_with(|v| v["format"] = 2.into())),
            Err(ManifestRefused::WrongFormat)
        );
    }

    #[test]
    fn keys_names_and_descriptions_are_limited() {
        for key in [
            "",
            "Mine",
            "a b",
            "-a",
            "a-",
            "a_b",
            &"a".repeat(33),
            "../x",
        ] {
            assert_eq!(
                Manifest::parse(&json_with(|v| v["key"] = key.into())),
                Err(ManifestRefused::BadKey),
                "{key}"
            );
        }
        assert_eq!(
            Manifest::parse(&json_with(|v| v["name"] = "x".repeat(41).into())),
            Err(ManifestRefused::BadName)
        );
        assert_eq!(
            Manifest::parse(&json_with(|v| v["name"] = " ".into())),
            Err(ManifestRefused::BadName)
        );
        assert_eq!(
            Manifest::parse(&json_with(|v| v["description"] = "x".repeat(201).into())),
            Err(ManifestRefused::BadDescription)
        );
    }

    #[test]
    fn a_faint_pair_is_refused_and_named() {
        let json = json_with(|v| v["light"]["link"] = "#bbbbbb".into());
        let Err(ManifestRefused::TooFaint(failures)) = Manifest::parse(&json) else {
            panic!("expected a refusal for faint colours");
        };
        assert!(failures.iter().any(|f| f.part == contrast::Part::Link));
    }

    #[test]
    fn a_colour_is_exactly_seven_characters() {
        assert!(is_colour("#0a1b2c"));
        assert!(!is_colour("#0A1B2C"));
        assert!(!is_colour("#0a1b2c "));
        assert!(!is_colour("#é1b2c"));
    }
}

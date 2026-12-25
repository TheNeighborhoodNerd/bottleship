//! Full theme packages (0.0.6): a `.zip` that holds everything a theme such
//! as Gothic needs, its own CSS, pictures and fonts included, so that such a
//! theme can be a download instead of a part of Bottleship.
//!
//! An ordinary theme package ([`super::package`]) never holds CSS, and that
//! stays so for a file an admin uploads by hand. This kind is for the signed
//! list of downloads only. The checks here are the same for both sides of
//! that: Bottleship runs them before it installs one, and
//! `bottleship theme-check <file>` runs them for the person who made it.
//!
//! ```text
//! theme.json            colours, corners and motion, as in every theme
//! about.json            version, artist, licence, oldest Bottleship it needs
//! LICENSE.txt           the theme's licence in full
//! licences/<name>.txt   licences of parts by others (fonts, say)
//! scene.json            the fonts, and which ones headings and words use
//! scene.css             the theme's CSS (its light side, with a dark.css)
//! dark.css              the dark side, for a theme with two
//! sets.json             the colour sets
//! art/<name>            pictures: .svg or .webp
//! fonts/<name>.woff2
//! previews/<set>.webp   pictures for the list of themes; also dashboard.webp (or -light, -dark)
//! ```
//!
//! Any other file is refused. Nothing in a package is a program: no scripts,
//! no HTML. The CSS is read with a real CSS reader and may use only the
//! at-rules and functions listed here, and name only the package's own
//! pictures (`url(art/<name>)`). A picture may hold only plain drawing
//! elements. Every problem found is told, not only the first.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;

use cssparser::{ParseError, Parser, ParserInput, Token};
use serde::{Deserialize, Serialize};

use super::contrast::{self, WORDS_AA};
use super::fonts::WOFF2_MAGIC;
use super::manifest::{Manifest, ManifestRefused};
use super::package::PackageRefused;
use super::scene::{self, ColourSet, MAX_ART_BYTES, MAX_SHEET_BYTES, Mode};
use crate::sites::zip::{self, Limits};
use crate::web::text::Language;

/// The largest full theme package.
pub const MAX_BYTES: usize = 10 * 1024 * 1024;
/// The most it may unpack to, all files together.
pub const MAX_UNPACKED_BYTES: u64 = 16 * 1024 * 1024;
/// The most entries, folders included.
pub const MAX_FILES: usize = 160;
/// The longest artist's name, and licence's short name.
pub(crate) const MAX_CREDIT: usize = 80;
const MAX_TEXT_BYTES: usize = 64 * 1024;
const MAX_CSS_BYTES: usize = 256 * 1024;
const MAX_PREVIEW_BYTES: usize = 256 * 1024;
/// How deep blocks may sit inside blocks in a theme's CSS.
const MAX_DEPTH: usize = 24;
/// How deep a picture's parts may sit inside each other.
const MAX_SVG_DEPTH: usize = 32;
/// The most problems told at once.
const MAX_PROBLEMS: usize = 50;

/// `about.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct About {
    /// Always 1 so far.
    pub format: u32,
    /// Numbers with dots (`1.0.0`).
    pub version: String,
    /// Who made it, as they want to be named.
    pub artist: String,
    /// The licence's short name; the whole text is `LICENSE.txt`.
    pub licence: String,
    /// The oldest Bottleship it works with (`0.0.6`).
    pub needs: String,
}

/// One font of a package.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Font {
    /// The name its CSS uses; always `Bottleship …`, so it never takes the
    /// place of a font on somebody's computer.
    pub family: String,
    /// Its name in `fonts/`.
    pub file: String,
    /// 100 to 900.
    pub weight: u16,
}

/// Which fonts headings and everything else use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Families {
    pub display: String,
    pub body: String,
}

/// `scene.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneFile {
    pub format: u32,
    /// The light side's, or a one-sided theme's only ones.
    pub light: Families,
    /// The dark side's, with a `dark.css`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dark: Option<Families>,
    #[serde(default)]
    pub fonts: Vec<Font>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetsFile {
    sets: Vec<ColourSet>,
}

/// A full theme that passed every check.
#[derive(Debug, Clone)]
pub struct ScenePackage {
    pub manifest: Manifest,
    pub about: About,
    pub licence: String,
    pub scene: SceneFile,
    pub css: String,
    pub dark_css: Option<String>,
    pub sets: Vec<ColourSet>,
    /// By name in `art/`.
    pub art: BTreeMap<String, Vec<u8>>,
    /// By name in `fonts/`.
    pub fonts: BTreeMap<String, Vec<u8>>,
    /// By set, or `light` and `dark`.
    pub previews: BTreeMap<String, Vec<u8>>,
}

/// Everything wrong with a package, in plain words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problems(pub Vec<String>);

impl Problems {
    fn one(problem: impl Into<String>) -> Self {
        Self(vec![problem.into()])
    }
}

/// Collects problems while a package is read.
#[derive(Default)]
struct Told {
    problems: Vec<String>,
}

impl Told {
    fn add(&mut self, at: &str, problem: &str) {
        let line = format!("{at}: {problem}");
        if self.problems.len() < MAX_PROBLEMS && !self.problems.contains(&line) {
            self.problems.push(line);
        }
    }
}

/// The most a file may hold, by its path; `None` for one a package may not
/// hold.
fn limit(path: &str) -> Option<usize> {
    match path {
        "theme.json" => return Some(super::manifest::MANIFEST_MAX_BYTES),
        "about.json" | "scene.json" => return Some(16 * 1024),
        "sets.json" | "LICENSE.txt" => return Some(MAX_TEXT_BYTES),
        "scene.css" | "dark.css" => return Some(MAX_CSS_BYTES),
        _ => {}
    }
    let (folder, name) = path.split_once('/')?;
    let (stem, ending) = name.rsplit_once('.')?;
    let plain = (1..=64).contains(&stem.len())
        && stem
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
    if !plain {
        return None;
    }
    match (folder, ending) {
        ("art", "svg") => Some(MAX_ART_BYTES),
        ("art", "webp") => Some(MAX_SHEET_BYTES),
        ("fonts", "woff2") => Some(super::package::MAX_FONT_BYTES),
        ("previews", "webp") => Some(MAX_PREVIEW_BYTES),
        ("licences", "txt") => Some(MAX_TEXT_BYTES),
        _ => None,
    }
}

/// Reads and checks a full theme package.
pub fn read(bytes: &[u8]) -> Result<ScenePackage, Problems> {
    if bytes.len() > MAX_BYTES {
        return Err(Problems::one("The file is bigger than 10 MB."));
    }
    let damaged = || Problems::one("The zip file is damaged, or packed in an unusual way.");
    let mut opened = zip::open(
        Cursor::new(bytes),
        Limits {
            max_entries: MAX_FILES,
        },
    )
    .map_err(|refused| match refused {
        zip::ZipRefused::NotAZip => Problems::one("This isn't a zip file."),
        zip::ZipRefused::TooManyFiles => Problems::one("It holds more than 160 files."),
        zip::ZipRefused::BadName(_) | zip::ZipRefused::SameNameTwice => {
            Problems::one("A file in it has a name that isn't allowed.")
        }
        _ => damaged(),
    })?;
    let entries = opened.entries().to_vec();
    let claimed = entries
        .iter()
        .fold(0u64, |sum, entry| sum.saturating_add(entry.unpacked));
    if claimed > MAX_UNPACKED_BYTES {
        return Err(Problems::one("It unpacks to more than 16 MB."));
    }
    let mut told = Told::default();
    let mut files = BTreeMap::new();
    for entry in &entries {
        match limit(&entry.path) {
            None => told.add(&entry.path, "a theme can't hold a file like this."),
            Some(most) if entry.unpacked > most as u64 => {
                told.add(
                    &entry.path,
                    &format!("bigger than {} KB, the most.", most / 1024),
                );
            }
            Some(_) => {
                let mut data = Vec::new();
                opened
                    .unpack_into(entry, &mut data)
                    .map_err(|_| damaged())?;
                files.insert(entry.path.clone(), data);
            }
        }
    }
    check(files, told)
}

fn text(files: &mut BTreeMap<String, Vec<u8>>, path: &str, told: &mut Told) -> Option<String> {
    let Some(data) = files.remove(path) else {
        told.add(path, "this file is missing.");
        return None;
    };
    let text = String::from_utf8(data).ok();
    if text.is_none() {
        told.add(path, "not plain text (UTF-8).");
    }
    text
}

fn json<T: serde::de::DeserializeOwned>(path: &str, text: &str, told: &mut Told) -> Option<T> {
    serde_json::from_str(text)
        .map_err(|error| told.add(path, &format!("not understood: {error}.")))
        .ok()
}

fn folder(files: &mut BTreeMap<String, Vec<u8>>, folder: &str) -> BTreeMap<String, Vec<u8>> {
    let prefix = format!("{folder}/");
    let names: Vec<String> = files
        .keys()
        .filter(|path| path.starts_with(&prefix))
        .cloned()
        .collect();
    names
        .into_iter()
        .filter_map(|path| {
            let data = files.remove(&path)?;
            Some((path.trim_start_matches(&prefix).to_string(), data))
        })
        .collect()
}

/// Why `theme.json` was refused, in the words of the Plugins page. Every
/// pair of colours that is too faint is told, not only the first.
fn tell_manifest(refused: ManifestRefused, told: &mut Told) {
    use crate::web::pages::admin_look_packages::refusal_text;
    let each = match refused {
        ManifestRefused::TooFaint(failures) if !failures.is_empty() => failures
            .into_iter()
            .map(|failure| ManifestRefused::TooFaint(vec![failure]))
            .collect(),
        other => vec![other],
    };
    for refused in each {
        let words = refusal_text(&PackageRefused::Manifest(refused));
        told.add("theme.json", &words.say(Language::English));
    }
}

fn check(mut files: BTreeMap<String, Vec<u8>>, mut told: Told) -> Result<ScenePackage, Problems> {
    let told_of = &mut told;
    let manifest = text(&mut files, "theme.json", told_of).and_then(|found| {
        Manifest::parse(found.as_bytes())
            .map_err(|refused| tell_manifest(refused, told_of))
            .ok()
    });
    let about = text(&mut files, "about.json", told_of)
        .and_then(|found| json::<About>("about.json", &found, told_of));
    let licence = text(&mut files, "LICENSE.txt", told_of);
    let scene = text(&mut files, "scene.json", told_of)
        .and_then(|found| json::<SceneFile>("scene.json", &found, told_of));
    let sets = text(&mut files, "sets.json", told_of)
        .and_then(|found| json::<SetsFile>("sets.json", &found, told_of));
    let css = text(&mut files, "scene.css", told_of);
    let dark_css = if files.contains_key("dark.css") {
        text(&mut files, "dark.css", told_of)
    } else {
        None
    };
    let art = folder(&mut files, "art");
    let fonts = folder(&mut files, "fonts");
    let previews = folder(&mut files, "previews");
    for (name, data) in folder(&mut files, "licences") {
        if std::str::from_utf8(&data).is_err() {
            told_of.add(&format!("licences/{name}"), "not plain text (UTF-8).");
        }
    }

    if let Some(about) = &about {
        check_about(about, told_of);
    }
    if licence.as_ref().is_some_and(|text| text.trim().is_empty()) {
        told_of.add("LICENSE.txt", "empty.");
    }
    for (name, data) in &art {
        let at = format!("art/{name}");
        if name.ends_with(".webp") {
            if !scene::is_webp(data) {
                told_of.add(&at, "not a WebP picture.");
            }
        } else {
            check_svg(&at, data, told_of);
        }
    }
    for (name, data) in &previews {
        if !scene::is_webp(data) {
            told_of.add(&format!("previews/{name}"), "not a WebP picture.");
        }
    }
    let two_sided = dark_css.is_some();
    for (path, css) in [("scene.css", &css), ("dark.css", &dark_css)] {
        if let Some(css) = css {
            check_css(path, css, &art, two_sided, told_of);
        }
    }
    if let Some(scene) = &scene {
        check_fonts(scene, &fonts, two_sided, told_of);
    }
    if let (Some(manifest), Some(sets)) = (&manifest, &sets) {
        check_sets(manifest, &sets.sets, two_sided, told_of);
        check_previews(&sets.sets, &previews, two_sided, told_of);
    }

    match (manifest, about, licence, scene, sets, css) {
        (Some(manifest), Some(about), Some(licence), Some(scene), Some(sets), Some(css))
            if told.problems.is_empty() =>
        {
            Ok(ScenePackage {
                manifest,
                about,
                licence,
                scene,
                css,
                dark_css,
                sets: sets.sets,
                art,
                fonts,
                previews,
            })
        }
        _ => Err(Problems(told.problems)),
    }
}

/// `1.0` or `0.0.6`: two to four plain numbers.
pub(crate) fn is_version(text: &str) -> bool {
    let parts: Vec<&str> = text.split('.').collect();
    (2..=4).contains(&parts.len())
        && parts.iter().all(|part| {
            (1..=6).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_digit())
        })
}

fn check_about(about: &About, told: &mut Told) {
    let at = "about.json";
    if about.format != 1 {
        told.add(at, "\"format\" must be 1.");
    }
    if !is_version(&about.version) {
        told.add(at, "\"version\" must be numbers with dots, like 1.0.0.");
    }
    if !is_version(&about.needs) {
        told.add(at, "\"needs\" must be a Bottleship version, like 0.0.6.");
    }
    for (name, value) in [("artist", &about.artist), ("licence", &about.licence)] {
        if value.trim().is_empty()
            || value.chars().count() > MAX_CREDIT
            || value.chars().any(char::is_control)
        {
            told.add(at, &format!("\"{name}\" must be 1 to 80 characters."));
        }
    }
}

/// A `font-family` list: names in double quotes, or plain words.
fn is_family_list(list: &str) -> bool {
    let word = |name: &str| {
        !name.is_empty()
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b' ' | b'-'))
    };
    list.len() <= 200
        && list.split(',').map(str::trim).all(|name| {
            name.strip_prefix('"')
                .map_or(word(name), |rest| rest.strip_suffix('"').is_some_and(word))
        })
}

fn check_fonts(
    scene: &SceneFile,
    fonts: &BTreeMap<String, Vec<u8>>,
    two_sided: bool,
    told: &mut Told,
) {
    let at = "scene.json";
    if scene.format != 1 {
        told.add(at, "\"format\" must be 1.");
    }
    if scene.dark.is_some() != two_sided {
        told.add(at, "\"dark\" goes with a dark.css, and only with one.");
    }
    for families in std::iter::once(&scene.light).chain(&scene.dark) {
        if !is_family_list(&families.display) || !is_family_list(&families.body) {
            told.add(at, "a list of fonts isn't written as one.");
        }
    }
    let mut named = BTreeSet::new();
    for font in &scene.fonts {
        named.insert(font.file.as_str());
        if !font.family.starts_with("Bottleship ") || !is_family_list(&font.family) {
            told.add(at, "a font's \"family\" must start with \"Bottleship \".");
        }
        if !(100..=900).contains(&font.weight) {
            told.add(at, "a font's \"weight\" must be 100 to 900.");
        }
        if !fonts.contains_key(&font.file) {
            told.add(at, &format!("the font {} isn't in fonts/.", font.file));
        }
    }
    for (name, data) in fonts {
        let at = format!("fonts/{name}");
        if !data.starts_with(WOFF2_MAGIC) {
            told.add(&at, "not a WOFF2 font.");
        }
        if !named.contains(name.as_str()) {
            told.add(&at, "scene.json doesn't name this font.");
        }
    }
}

/// What pictures of a dashboard are called, in `previews/`: with colour sets
/// the first, with a light and a dark side the other two.
const DASHBOARDS: [&str; 3] = ["dashboard", "dashboard-light", "dashboard-dark"];

fn check_sets(manifest: &Manifest, sets: &[ColourSet], two_sided: bool, told: &mut Told) {
    let at = "sets.json";
    if manifest.dark.is_some() != two_sided {
        told.add(
            "theme.json",
            "\"dark\" goes with a dark.css, and only with one.",
        );
    }
    if sets.is_empty() != two_sided {
        told.add(
            at,
            "a theme has colour sets, or a light and a dark side: one of the two.",
        );
    }
    if sets
        .first()
        .is_some_and(|first| first.colours != manifest.light)
    {
        told.add(at, "the first set must have theme.json's own colours.");
    }
    let mut keys = BTreeSet::new();
    for set in sets {
        if !scene::is_clean(set) {
            told.add(at, "a set has a key or a colour that isn't written right.");
            continue;
        }
        let name = &set.key;
        if !keys.insert(name) {
            told.add(at, &format!("the set {name} is there twice."));
        }
        if DASHBOARDS.contains(&name.as_str()) {
            told.add(
                at,
                &format!("a set can't be called {name}: a picture of a dashboard has that name."),
            );
        }
        if set.name.trim().is_empty()
            || set.name.chars().count() > 40
            || set.name.chars().any(char::is_control)
        {
            told.add(at, &format!("{name}: its name must be 1 to 40 characters."));
        }
        if set.dark.is_some() {
            told.add(
                at,
                &format!("{name}: a set is light or dark, without a second half."),
            );
        }
        if contrast::is_dark(&set.colours) != (set.mode == Mode::Dark) {
            told.add(
                at,
                &format!("{name}: \"mode\" doesn't fit the set's colours."),
            );
        }
        if !contrast::check(&set.colours, WORDS_AA).is_empty() {
            told.add(at, &format!("{name}: some words are too faint to read."));
        }
        for (what, words) in [
            ("text", &set.colours.text),
            ("muted", &set.colours.muted),
            ("link", &set.colours.link),
        ] {
            let ratio = contrast::contrast(words, &set.brightest).unwrap_or(0.0);
            if ratio < WORDS_AA {
                told.add(
                    at,
                    &format!(
                        "{name}: {what} on the scene is {ratio:.1} to 1; it needs {WORDS_AA} to 1."
                    ),
                );
            }
        }
    }
}

fn check_previews(
    sets: &[ColourSet],
    previews: &BTreeMap<String, Vec<u8>>,
    two_sided: bool,
    told: &mut Told,
) {
    let wanted: BTreeSet<String> = if two_sided {
        ["light.webp", "dark.webp"].map(String::from).into()
    } else {
        sets.iter().map(|set| format!("{}.webp", set.key)).collect()
    };
    for name in &wanted {
        if !previews.contains_key(name) {
            told.add(&format!("previews/{name}"), "this picture is missing.");
        }
    }
    // A dashboard in the theme, for the page of downloads. Not required.
    let dashboards = if two_sided {
        &DASHBOARDS[1..]
    } else {
        &DASHBOARDS[..1]
    };
    for name in previews
        .keys()
        .filter(|name| !wanted.contains(*name))
        .filter(|name| !dashboards.contains(&name.trim_end_matches(".webp")))
    {
        told.add(
            &format!("previews/{name}"),
            "no colour set or side has this name.",
        );
    }
}

// ----- CSS ------------------------------------------------------------------

/// At-rules with a block a theme may use. `@import` and the other ones
/// without a block are never allowed, nor is `@font-face` (`scene.json`
/// names the fonts).
const AT_RULES: [&str; 6] = [
    "media",
    "supports",
    "container",
    "keyframes",
    "-webkit-keyframes",
    "property",
];

/// Functions a theme may use, in values and in selectors. None of them can
/// fetch anything; `url()` is looked at on its own. A function not listed is
/// refused, so one browsers learn later is refused too (`image-set()` and
/// `src()` take an address as plain words).
const FUNCTIONS: [&str; 86] = [
    // Values.
    "var",
    "calc",
    "min",
    "max",
    "clamp",
    "abs",
    "sign",
    "mod",
    "rem",
    "round",
    "sin",
    "cos",
    "tan",
    "env",
    "color-mix",
    "color",
    "light-dark",
    "rgb",
    "rgba",
    "hsl",
    "hsla",
    "hwb",
    "lab",
    "lch",
    "oklab",
    "oklch",
    // Pictures drawn by the browser.
    "linear-gradient",
    "radial-gradient",
    "conic-gradient",
    "repeating-linear-gradient",
    "repeating-radial-gradient",
    "repeating-conic-gradient",
    // Moving and turning.
    "translate",
    "translatex",
    "translatey",
    "translatez",
    "translate3d",
    "rotate",
    "rotatex",
    "rotatey",
    "rotatez",
    "rotate3d",
    "scale",
    "scalex",
    "scaley",
    "scale3d",
    "skew",
    "skewx",
    "skewy",
    "matrix",
    "matrix3d",
    "perspective",
    // Filters.
    "blur",
    "brightness",
    "contrast",
    "drop-shadow",
    "grayscale",
    "hue-rotate",
    "invert",
    "opacity",
    "saturate",
    "sepia",
    // Shapes, grids and timing.
    "circle",
    "ellipse",
    "inset",
    "polygon",
    "path",
    "minmax",
    "repeat",
    "fit-content",
    "steps",
    "cubic-bezier",
    "linear",
    "anchor",
    "-webkit-named-image",
    // Selectors.
    "is",
    "where",
    "not",
    "has",
    "lang",
    "nth-child",
    "nth-last-child",
    "nth-of-type",
    "nth-last-of-type",
    "view-transition-old",
    "view-transition-new",
];

/// What `url()` may name.
#[derive(Clone, Copy)]
enum Addresses<'a> {
    /// A theme's CSS: `art/<name>`, one of these.
    Art(&'a BTreeMap<String, Vec<u8>>),
    /// A picture's own parts: `#name`.
    Parts,
}

struct CssCheck<'a, 't> {
    at: &'a str,
    css: &'a str,
    addresses: Addresses<'a>,
    told: &'t mut Told,
}

/// After a theme's CSS, so that a bracket, a quote or a comment left open is
/// noticed: it would swallow this, and in the site's stylesheet it would
/// swallow the rules for high contrast that come after the theme's.
const END: &str = "bottleship-end";

fn check_css(
    at: &str,
    css: &str,
    art: &BTreeMap<String, Vec<u8>>,
    two_sided: bool,
    told: &mut Told,
) {
    let whole = format!("{css}\n@{END};");
    let mut input = ParserInput::new(&whole);
    let mut check = CssCheck {
        at,
        css: &whole,
        addresses: Addresses::Art(art),
        told,
    };
    if !check.rules(&mut Parser::new(&mut input), two_sided, 0) {
        check
            .told
            .add(at, "a bracket, a quote or a comment is never closed.");
    }
}

impl CssCheck<'_, '_> {
    /// Rules, up to the end of the block or file. Whether [`END`] was among
    /// them.
    fn rules<'i>(&mut self, input: &mut Parser<'i, '_>, two_sided: bool, depth: usize) -> bool {
        let mut ended = false;
        // Where the rule being read starts, and its name for an at-rule.
        let mut start: Option<usize> = None;
        let mut at_rule: Option<String> = None;
        loop {
            let place = input.position().byte_index();
            let Ok(token) = input.next_including_whitespace_and_comments().cloned() else {
                if start.is_some() {
                    self.refuse("a rule isn't finished.");
                }
                return ended;
            };
            match &token {
                Token::WhiteSpace(_) | Token::Comment(_) => {}
                Token::AtKeyword(name) if start.is_none() => {
                    start = Some(place);
                    at_rule = Some(name.to_ascii_lowercase());
                }
                Token::Semicolon => {
                    // Only the one added after the theme's CSS counts: a
                    // theme's own would hide what it leaves open afterwards.
                    let added = self.css.len() - END.len() - "@;".len();
                    match at_rule.take() {
                        Some(name) if name == END && start == Some(added) => ended = true,
                        Some(name) => self.refuse(&format!("@{name} isn't allowed.")),
                        None => self.refuse("a stray ; between rules."),
                    }
                    start = None;
                }
                Token::CurlyBracketBlock => {
                    let from = start.take().unwrap_or(place);
                    let head = self.css.get(from..place).unwrap_or_default().to_string();
                    match at_rule.take() {
                        Some(name) => {
                            if !AT_RULES.contains(&name.as_str()) || (two_sided && name != "media")
                            {
                                self.refuse(&format!("@{name} isn't allowed here."));
                            }
                            let holds_rules =
                                matches!(name.as_str(), "media" | "supports" | "container");
                            self.block(input, depth, |check, inner| {
                                if holds_rules {
                                    check.rules(inner, two_sided, depth + 1);
                                } else {
                                    check.values(inner, depth + 1);
                                }
                            });
                        }
                        None => {
                            if two_sided && !starts_at_the_root(&head) {
                                let short: String = head.trim().chars().take(60).collect();
                                self.refuse(&format!(
                                    "every rule of a theme with two sides starts with :root ({short})."
                                ));
                            }
                            self.block(input, depth, |check, inner| {
                                check.values(inner, depth + 1);
                            });
                        }
                    }
                }
                other => {
                    start = start.or(Some(place));
                    self.token(other, input, depth);
                }
            }
        }
    }

    /// What is inside a rule or a pair of brackets.
    fn values<'i>(&mut self, input: &mut Parser<'i, '_>, depth: usize) {
        while let Ok(token) = input.next_including_whitespace_and_comments().cloned() {
            self.token(&token, input, depth);
        }
    }

    fn token<'i>(&mut self, token: &Token<'i>, input: &mut Parser<'i, '_>, depth: usize) {
        match token {
            Token::AtKeyword(name) => {
                let name = name.to_ascii_lowercase();
                // [`END`] here means something before it was left open, which
                // is told once the file is read.
                if name != END && !AT_RULES.contains(&name.as_str()) {
                    self.refuse(&format!("@{name} isn't allowed."));
                }
            }
            Token::UnquotedUrl(address) => self.address(address),
            Token::Function(name) if name.eq_ignore_ascii_case("url") => {
                self.block(input, depth, |check, inner| match inner.next().cloned() {
                    Ok(Token::QuotedString(address)) if inner.is_exhausted() => {
                        check.address(&address);
                    }
                    _ => check.refuse("a url() isn't written right."),
                });
            }
            Token::Function(name) => {
                let name = name.to_ascii_lowercase();
                if !FUNCTIONS.contains(&name.as_str()) {
                    self.refuse(&format!("{name}() isn't allowed."));
                }
                self.block(input, depth, |check, inner| check.values(inner, depth + 1));
            }
            Token::CurlyBracketBlock | Token::ParenthesisBlock | Token::SquareBracketBlock => {
                self.block(input, depth, |check, inner| check.values(inner, depth + 1));
            }
            other if other.is_parse_error() => {
                self.refuse("a quote or a bracket is in the wrong place.");
            }
            _ => {}
        }
    }

    /// Reads the block that just opened, whatever is left in it.
    fn block<'i>(
        &mut self,
        input: &mut Parser<'i, '_>,
        depth: usize,
        read: impl FnOnce(&mut Self, &mut Parser<'i, '_>),
    ) {
        if depth >= MAX_DEPTH {
            self.refuse("too many brackets inside each other.");
            return;
        }
        let _: Result<(), ParseError<'i, ()>> = input.parse_nested_block(|inner| {
            read(self, inner);
            while inner.next().is_ok() {}
            Ok(())
        });
    }

    fn address(&mut self, address: &str) {
        let fine = match self.addresses {
            Addresses::Art(art) => address
                .strip_prefix("art/")
                .is_some_and(|name| art.contains_key(name)),
            Addresses::Parts => address.starts_with('#'),
        };
        if !fine {
            let short: String = address.chars().take(60).collect();
            self.refuse(&format!(
                "url({short}) isn't one of the theme's own pictures."
            ));
        }
    }

    fn refuse(&mut self, problem: &str) {
        self.told.add(self.at, problem);
    }
}

/// Whether each selector of a rule starts with `:root`, or `:where(:root) `:
/// how [`super::look`] gives the rule its side.
fn starts_at_the_root(head: &str) -> bool {
    let mut input = ParserInput::new(head);
    let mut input = Parser::new(&mut input);
    // Each selector: the text from its first real token.
    let mut starts = Vec::new();
    let mut fresh = true;
    loop {
        let place = input.position().byte_index();
        match input.next_including_whitespace_and_comments() {
            Err(_) => break,
            Ok(Token::WhiteSpace(_) | Token::Comment(_)) => {}
            Ok(Token::Comma) => fresh = true,
            Ok(_) if fresh => {
                starts.push(place);
                fresh = false;
            }
            Ok(_) => {}
        }
    }
    !starts.is_empty()
        && starts.iter().all(|at| {
            head.get(*at..).is_some_and(|rest| {
                rest.starts_with(":where(:root) ")
                    || rest.strip_prefix(":root").is_some_and(|after| {
                        !after.starts_with(|next: char| next.is_ascii_alphanumeric() || next == '-')
                    })
            })
        })
}

// ----- Pictures -------------------------------------------------------------

const SVG: &str = "http://www.w3.org/2000/svg";
const XLINK: &str = "http://www.w3.org/1999/xlink";

/// What a picture may be drawn with. No text (its font would differ), no
/// links, scripts, styles, animation or HTML.
const ELEMENTS: [&str; 34] = [
    "svg",
    "g",
    "defs",
    "symbol",
    "use",
    "title",
    "desc",
    "path",
    "rect",
    "circle",
    "ellipse",
    "line",
    "polyline",
    "polygon",
    "image",
    "linearGradient",
    "radialGradient",
    "stop",
    "pattern",
    "mask",
    "clipPath",
    "marker",
    "filter",
    "feTurbulence",
    "feColorMatrix",
    "feComponentTransfer",
    "feFuncA",
    "feGaussianBlur",
    "feOffset",
    "feBlend",
    "feComposite",
    "feDisplacementMap",
    "feMerge",
    "feMergeNode",
];

fn check_svg(at: &str, data: &[u8], told: &mut Told) {
    let Ok(text) = std::str::from_utf8(data) else {
        told.add(at, "not plain text (UTF-8).");
        return;
    };
    // roxmltree refuses a DOCTYPE, and with it entities.
    let document = match roxmltree::Document::parse(text) {
        Ok(document) => document,
        Err(error) => {
            told.add(at, &format!("not a readable SVG: {error}."));
            return;
        }
    };
    if !document.root_element().has_tag_name((SVG, "svg")) {
        told.add(at, "not an SVG picture.");
    }
    let mut depths = vec![(document.root(), 0)];
    while let Some((node, depth)) = depths.pop() {
        if depth > MAX_SVG_DEPTH {
            told.add(at, "too many parts inside each other.");
            return;
        }
        depths.extend(node.children().map(|child| (child, depth + 1)));
        if node.is_pi() {
            told.add(at, "<? … ?> isn't allowed.");
        }
        if !node.is_element() {
            continue;
        }
        let name = node.tag_name();
        if name.namespace() != Some(SVG) || !ELEMENTS.contains(&name.name()) {
            told.add(at, &format!("<{}> isn't allowed.", name.name()));
        }
        for attribute in node.attributes() {
            check_attribute(at, attribute, told);
        }
    }
}

fn check_attribute(at: &str, attribute: roxmltree::Attribute<'_, '_>, told: &mut Told) {
    let (name, value) = (attribute.name(), attribute.value());
    let known = matches!(
        attribute.namespace(),
        None | Some(XLINK) | Some("http://www.w3.org/XML/1998/namespace")
    );
    if !known || name.to_ascii_lowercase().starts_with("on") || name == "base" {
        told.add(at, &format!("the attribute {name} isn't allowed."));
        return;
    }
    if name == "href" {
        if !value.starts_with('#') && !is_picture_inside(value) {
            told.add(
                at,
                "an href may name only a part of the same picture, or hold a picture itself.",
            );
        }
        return;
    }
    // Values such as fill and style are CSS, escapes included.
    if value.contains(['(', '\\']) {
        let mut input = ParserInput::new(value);
        CssCheck {
            at,
            css: value,
            addresses: Addresses::Parts,
            told,
        }
        .values(&mut Parser::new(&mut input), 0);
    }
}

/// A PNG, JPEG or WebP written into the SVG itself.
fn is_picture_inside(value: &str) -> bool {
    use base64::Engine;
    let Some((kind, data)) = value
        .strip_prefix("data:")
        .and_then(|rest| rest.split_once(";base64,"))
    else {
        return false;
    };
    matches!(kind, "image/png" | "image/jpeg" | "image/webp")
        && base64::engine::general_purpose::STANDARD
            .decode(data)
            .is_ok_and(|data| crate::content::picture_kind(&data) == Some(kind))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::sites::zip::testing::{Item, zip as pack};

    const SVG_FILE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg"><defs><mask id="m"/></defs><path mask="url(#m)" transform="translate(1 2)" d="M0 0"/></svg>"##;
    const WEBP: &[u8] = b"RIFF\0\0\0\0WEBPVP8 pretend";

    /// A small good package, with Default's dark colours.
    fn good() -> BTreeMap<String, Vec<u8>> {
        let mut theme: serde_json::Value =
            serde_json::from_str(include_str!("../../themes/standard/theme.json")).unwrap();
        // Its dark side alone: a theme that is always dark.
        theme["light"] = theme["dark"].take();
        theme.as_object_mut().unwrap().remove("dark");
        theme["key"] = "lagoon".into();
        let colours = theme["light"].clone();
        let brightest = colours["background"].clone();
        let sets = serde_json::json!({ "sets": [{
            "key": "night", "name": "Night", "mode": "dark",
            "colours": colours, "brightest": brightest,
        }]});
        let about = serde_json::json!({ "format": 1, "version": "1.0.0", "artist": "Sam",
            "licence": "All rights reserved", "needs": "0.0.6" });
        let scene = serde_json::json!({ "format": 1,
            "light": { "display": "\"Bottleship Lagoon\", serif", "body": "Georgia" },
            "fonts": [{ "family": "Bottleship Lagoon", "file": "lagoon.woff2", "weight": 400 }] });
        [
            ("theme.json", theme.to_string().into_bytes()),
            ("sets.json", sets.to_string().into_bytes()),
            ("about.json", about.to_string().into_bytes()),
            ("scene.json", scene.to_string().into_bytes()),
            ("LICENSE.txt", b"Ask Sam.".to_vec()),
            (
                "scene.css",
                b".scene { background: url(art/sea.svg); }".to_vec(),
            ),
            ("art/sea.svg", SVG_FILE.as_bytes().to_vec()),
            ("fonts/lagoon.woff2", b"wOF2 pretend".to_vec()),
            ("previews/night.webp", WEBP.to_vec()),
        ]
        .map(|(path, data)| (path.to_string(), data))
        .into()
    }

    fn problems(files: BTreeMap<String, Vec<u8>>) -> Vec<String> {
        check(files, Told::default())
            .map(|_| Vec::new())
            .unwrap_or_else(|problems| problems.0)
    }

    fn with(path: &str, data: &str) -> Vec<String> {
        let mut files = good();
        files.insert(path.to_string(), data.as_bytes().to_vec());
        problems(files)
    }

    #[test]
    fn a_good_package_is_read_from_its_zip() {
        let files = good();
        let items: Vec<Item<'_>> = files
            .iter()
            .map(|(path, data)| Item::new(path, data))
            .collect();
        let theme = read(&pack(&items)).unwrap();
        assert_eq!(theme.manifest.key, "lagoon");
        assert_eq!(theme.about.artist, "Sam");
        assert!(theme.art.contains_key("sea.svg"));
    }

    #[test]
    fn a_dashboard_picture_is_allowed_but_not_required() {
        let mut files = good();
        files.insert("previews/dashboard.webp".to_string(), WEBP.to_vec());
        assert!(problems(files).is_empty());
        // The names for a theme with a light and a dark side.
        let mut files = good();
        files.insert("previews/dashboard-dark.webp".to_string(), WEBP.to_vec());
        assert_eq!(problems(files).len(), 1);
        // So no colour set may have one of these names.
        for name in DASHBOARDS {
            let mut files = good();
            let mut sets: serde_json::Value = serde_json::from_slice(&files["sets.json"]).unwrap();
            sets["sets"][0]["key"] = name.into();
            files.insert("sets.json".into(), sets.to_string().into_bytes());
            let picture = files.remove("previews/night.webp").unwrap();
            files.insert(format!("previews/{name}.webp"), picture);
            let told = problems(files);
            assert_eq!(told.len(), 1, "{told:?}");
            assert!(told[0].contains("can't be called"), "{told:?}");
        }
    }

    #[test]
    fn a_file_that_does_not_belong_is_refused_by_name() {
        for name in [
            "run.js",
            "art/a.html",
            "art/A.svg",
            "fonts/a.ttf",
            "art/b/c.svg",
        ] {
            assert_eq!(limit(name), None, "{name}");
        }
        let files = good();
        let mut items: Vec<Item<'_>> = files
            .iter()
            .map(|(path, data)| Item::new(path, data))
            .collect();
        items.push(Item::new("run.js", b"alert(1)"));
        let refused = read(&pack(&items)).unwrap_err();
        assert_eq!(refused.0, ["run.js: a theme can't hold a file like this."]);
    }

    #[test]
    fn every_missing_file_is_told_at_once() {
        let mut files = good();
        files.remove("LICENSE.txt");
        files.remove("about.json");
        assert_eq!(problems(files).len(), 2);
    }

    #[test]
    fn css_that_reaches_outside_is_refused() {
        for css in [
            "a { background: url(https://example.com/a.png); }",
            "a { background: url(\"//example.com/a.png\"); }",
            "a { background: u\\72l(https://example.com/a.png); }",
            "a { background: url(art/other.svg); }",
            "a { background: url(art/../sea.svg); }",
            "a { background: url(/admin); }",
            "a { background: image-set(\"https://example.com/a.png\" 1x); }",
            "a { background: src(\"https://example.com/a.png\"); }",
            "a { --b: url(https://example.com/a.png); }",
            "@import \"https://example.com/a.css\";",
            "@media screen { @import \"a.css\"; }",
            "@font-face { font-family: Geist; src: url(art/sea.svg); }",
            "a[href^=\"x\"] { cursor: url(data:image/png;base64,AAAA), auto; }",
        ] {
            assert!(!with("scene.css", css).is_empty(), "{css}");
        }
    }

    #[test]
    fn css_left_open_or_closed_too_often_is_refused() {
        for css in [
            "a { color: red;",
            "@media screen { a { color: red; }",
            "a { color: red; } /* never closed",
            "a { color: red; } }",
            "a { content: \"never closed; }",
            "a { background: url(art/sea.svg; }",
            "a { width: calc(1px; }",
            "@bottleship-end; /* never closed",
            "@bottleship-end; a { color: red }",
            "a",
        ] {
            assert!(!with("scene.css", css).is_empty(), "{css}");
        }
    }

    #[test]
    fn ordinary_css_is_accepted() {
        let css = "/* } */ :root:has(.a:not(.b)) > i::before { content: \"}\"; width: calc(100% - 1rem);\n background: url(\"art/sea.svg\"), linear-gradient(red, color-mix(in srgb, red 20%, blue)); }\n@media (max-width: 40em) { @supports (display: grid) { a { color: red } } }\n@keyframes sway { from { rotate: 0deg } to { rotate: 3deg } }";
        assert_eq!(with("scene.css", css), Vec::<String>::new());
    }

    #[test]
    fn a_side_s_rules_start_at_the_root() {
        for fine in [
            ":root a",
            ":root[data-x] a, :root",
            "/* x */ :where(:root) a",
        ] {
            assert!(starts_at_the_root(fine), "{fine}");
        }
        for bad in ["a", ":root a, b", ":rooty a", ":is(:root) a", ""] {
            assert!(!starts_at_the_root(bad), "{bad}");
        }
    }

    #[test]
    fn a_picture_that_does_more_than_draw_is_refused() {
        let svg = |inside: &str| {
            format!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\">{inside}</svg>"
            )
        };
        for inside in [
            "<script>alert(1)</script>",
            "<path onload=\"alert(1)\"/>",
            "<a href=\"#a\"><path/></a>",
            "<image href=\"https://example.com/a.png\"/>",
            "<image href=\"data:image/svg+xml;base64,AAAA\"/>",
            "<image href=\"data:image/png;base64,AAAA\"/>",
            "<use xlink:href=\"https://example.com/a.svg#b\"/>",
            "<path fill=\"url(https://example.com/a.svg#b)\"/>",
            // In two pieces: tests/screens.rs reads this folder for inline
            // styles of our own, and this one is a bad package's.
            &[
                "<path sty",
                "le=\"fill: u\\72l(https://example.com/a.svg#b)\"/>",
            ]
            .concat(),
            "<style>path { fill: red }</style>",
            "<animate/>",
            "<foreignObject/>",
            &format!("{}{}", "<g>".repeat(40), "</g>".repeat(40)),
            "<b xmlns=\"http://www.w3.org/1999/xhtml\"/>",
            "<?xml-stylesheet href=\"a.css\"?>",
        ] {
            assert!(!with("art/sea.svg", &svg(inside)).is_empty(), "{inside}");
        }
        let entity =
            "<!DOCTYPE svg [<!ENTITY a \"b\">]><svg xmlns=\"http://www.w3.org/2000/svg\"/>";
        assert!(!with("art/sea.svg", entity).is_empty());
    }

    #[test]
    fn colours_too_faint_are_told_in_plain_words() {
        let mut files = good();
        let mut theme: serde_json::Value = serde_json::from_slice(&files["theme.json"]).unwrap();
        theme["light"]["text"] = theme["light"]["background"].clone();
        files.insert("theme.json".into(), theme.to_string().into_bytes());
        let told = problems(files);
        assert!(
            told.iter().any(|line| line.contains("4.5 to 1")),
            "{told:?}"
        );
        assert!(
            !told.iter().any(|line| line.contains("Failure")),
            "{told:?}"
        );
    }

    #[test]
    fn words_too_faint_on_the_scene_are_refused() {
        let mut files = good();
        let mut sets: serde_json::Value = serde_json::from_slice(&files["sets.json"]).unwrap();
        sets["sets"][0]["brightest"] = sets["sets"][0]["colours"]["text"].clone();
        files.insert("sets.json".into(), sets.to_string().into_bytes());
        assert!(
            problems(files)
                .iter()
                .any(|told| told.contains("text on the scene"))
        );
    }
}

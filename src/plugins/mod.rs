//! Plugins, tier 1 (roadmap step 27, `s34`; f93): a `.zip` an admin installs
//! that brings themes, page templates, the pictures those templates use, and
//! a stylesheet. **Nothing in a plugin runs as code**, on the server or in the
//! browser: no scripts, no HTML, no SVG. Everything it brings is data that
//! Bottleship's own code reads and draws with its own escaping.
//!
//! ```text
//! plugin.json                      required
//! themes/<key>/theme.json          a theme, exactly as a theme package
//! themes/<key>/preview.png|.webp   (and font.woff2, background.*)
//! templates/<key>.json             a page template
//! collections/<key>.json           a collection shape and its block
//! integrations/<key>.json          an app integration (step 31)
//! log-help/<key>.json              explanations for log lines (#31)
//! pictures/<name>.png|.jpg|.webp   pictures the templates show
//! style.css                        optional, at most 64 KB
//! ```
//!
//! Any other file is refused, so a mistake is noticed. A theme package (a zip
//! with `theme.json` at the top) is still accepted: it is read as a plugin
//! with that one theme, under the theme's key.
//!
//! The zip is opened with the websites' reader ([`crate::sites::zip`]): the
//! same name checks, damage checks and zip-bomb guards.

use std::io::Cursor;

use serde::Deserialize;

use crate::sites::zip::{self, Limits, UnpackFailed, ZipRefused};
use crate::theme::manifest::is_key;
use crate::theme::package::{self, Package, PackageRefused};

/// The only `format` of `plugin.json` there is so far.
pub const FORMAT: u32 = 1;
/// The plugin interface this Bottleship knows. A plugin made for another is
/// refused (or, once installed, switched off), never half working.
pub const INTERFACE: u32 = 1;
/// The largest plugin upload.
pub const MAX_PLUGIN_BYTES: usize = 6 * 1024 * 1024;
/// The most entries a plugin may hold, folders included.
pub const MAX_PLUGIN_FILES: usize = 64;
/// The largest upload: a theme package may be bigger than a plugin.
pub const MAX_UPLOAD_BYTES: usize = package::MAX_PACKAGE_BYTES;
/// The most a plugin may unpack to, all files together.
pub const MAX_UNPACKED_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_CSS_BYTES: usize = 64 * 1024;
pub const MAX_PLUGIN_JSON_BYTES: usize = 8 * 1024;
pub const MAX_TEMPLATE_BYTES: usize = 64 * 1024;
pub const NAME_MAX: usize = 40;
pub const AUTHOR_MAX: usize = 60;
pub const DESCRIPTION_MAX: usize = 200;
pub const VERSION_MAX: usize = 20;
pub const TEMPLATE_NAME_MAX: usize = 60;

/// `plugin.json`, as checked.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub format: u32,
    pub interface: u32,
    pub key: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    /// A code plugin's `code` section (step 36): what its `plugin.wasm` is
    /// asked to do, and what it may ask Bottleship for.
    #[serde(default)]
    pub code: Option<CodeSection>,
}

/// `"code": {"hears": […], "blocks": […], "asks": […]}` in `plugin.json`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CodeSection {
    /// Event kinds it is told about (its `on_event`).
    #[serde(default)]
    pub hears: Vec<String>,
    /// Blocks it draws on pages (its `draw_block`), by key.
    #[serde(default)]
    pub blocks: Vec<String>,
    /// What else it may ask Bottleship for while it runs.
    #[serde(default)]
    pub asks: Vec<CodeAsk>,
}

/// One capability a code plugin asks for: reading or adding rows to its
/// own collections (`"own"`) or one by its address name.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CodeAsk {
    pub capability: String,
    pub target: String,
}

/// The largest `plugin.wasm`.
pub const MAX_CODE_BYTES: usize = 4 * 1024 * 1024;
/// The most blocks, event kinds and asks one code plugin may list.
pub const MAX_CODE_ITEMS: usize = 8;
/// The capabilities a code plugin may ask for while it runs (for now).
pub const CODE_ASKS: [crate::capabilities::Capability; 2] = [
    crate::capabilities::Capability::ReadCollection,
    crate::capabilities::Capability::WriteCollection,
];

/// `templates/<key>.json`: a page's starting text, in Bottleship's own page
/// format ([`crate::content::body`]). Making a page from it copies the text
/// (and the pictures it shows) in; after that the page is the owner's.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateFile {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    /// From the file's name (`events` for `templates/events.json`).
    pub key: String,
    pub file: TemplateFile,
    /// The file as it was in the plugin (it parses to `file`).
    pub json: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// Its name in `pictures/`, which is also its name in a page's text.
    pub name: String,
    pub content_type: &'static str,
    pub data: Vec<u8>,
}

/// The server command that switches every plugin off (the way out).
pub const OFF_ALL_COMMAND: &str = "bottleship plugin off all";

/// A plugin that passed every check, ready to store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plugin {
    pub manifest: Manifest,
    /// `plugin.json` as stored (written by Bottleship for a theme package).
    pub manifest_json: String,
    pub themes: Vec<Package>,
    pub templates: Vec<Template>,
    /// Collection shapes: key, the checked shape, and the file as it was.
    pub shapes: Vec<(String, crate::collections::Shape, String)>,
    /// App integrations (step 31): key, name, and the checked file as it was.
    pub integrations: Vec<(String, String, String)>,
    /// Log explanation packs (#31): key, how many it holds, and the checked
    /// file as it was.
    pub log_help: Vec<(String, usize, String)>,
    pub pictures: Vec<Picture>,
    pub css: Option<String>,
    /// `plugin.wasm` (step 36), checked to be WebAssembly; `manifest.code`
    /// says what it does.
    pub code: Option<Vec<u8>>,
}

impl Plugin {
    /// The capabilities it asks for (step 29). A plugin with collection
    /// shapes shows its own blocks and reads the collections made from its
    /// own shapes. Themes, templates, pictures and CSS need none: they are
    /// files Bottleship itself uses.
    pub fn capabilities(&self) -> Vec<crate::capabilities::Grant> {
        use crate::capabilities::{Capability, Grant, OWN};
        let mut grants = Vec::new();
        if !self.shapes.is_empty() {
            grants.push(Grant::new(Capability::DrawBlocks, ""));
            grants.push(Grant::new(Capability::ReadCollection, OWN));
        }
        // An integration asks apps of its kind (step 31), through the app
        // connections the admin set up.
        for (key, _, json) in &self.integrations {
            let target = crate::integrations::registry::kind_target(key);
            grants.push(Grant::new(Capability::AskApp, &target));
            // One that makes and removes members' accounts asks for that
            // too (step 37).
            let read = crate::integrations::read(json.as_bytes());
            if read
                .as_ref()
                .is_ok_and(|integration| integration.accounts.is_some())
            {
                grants.push(Grant::new(Capability::ManageAppAccounts, &target));
            }
            // One whose reads post asks for that, with every request shown
            // (#59).
            if read
                .as_ref()
                .is_ok_and(crate::integrations::Integration::posts)
            {
                grants.push(Grant::new(Capability::PostToApp, &target));
            }
        }
        // A code plugin (step 36): the events it hears, its blocks, and what
        // its code section asks for (checked when read).
        if let Some(code) = &self.manifest.code {
            for kind in &code.hears {
                grants.push(Grant::new(Capability::HearEvents, kind));
            }
            if !code.blocks.is_empty() {
                grants.push(Grant::new(Capability::DrawBlocks, ""));
            }
            for ask in &code.asks {
                if let Some(capability) = Capability::from_key(&ask.capability) {
                    grants.push(Grant::new(capability, &ask.target));
                }
            }
        }
        grants
            .sort_by(|a, b| (a.capability.key(), &a.target).cmp(&(b.capability.key(), &b.target)));
        grants.dedup();
        grants
    }

    /// Its themes' names, for the "This plugin wants to…" page.
    pub fn theme_names(&self) -> String {
        self.themes
            .iter()
            .map(|theme| theme.manifest.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// Why a plugin was turned down.
#[derive(Debug, Clone, PartialEq)]
pub enum PluginRefused {
    TooBig,
    NotAZip,
    Damaged,
    TooManyFiles,
    UnpackedTooBig,
    /// A name that climbs out of the folder, or other trickery.
    BadFileName,
    /// A file that isn't one a plugin may hold (a script, say). Holds its
    /// path, for the message.
    UnknownFile(String),
    /// No `plugin.json` (and no `theme.json`) at the top.
    NoPluginJson,
    ManifestNotUnderstood,
    WrongFormat,
    /// Made for a newer (or older) Bottleship.
    WrongInterface(u32),
    BadKey,
    BadName,
    BadVersion,
    BadAuthor,
    BadDescription,
    /// One of its themes was refused. Holds the theme's folder name.
    Theme(String, PackageRefused),
    /// `themes/<folder>/theme.json` says another key.
    ThemeFolderMismatch(String),
    TemplateNotUnderstood(String),
    /// A collection shape was refused (by its key).
    Shape(String, crate::collections::ShapeRefused),
    /// An integration file (its key) that isn't one Bottleship can use, and why.
    Integration(String, String),
    /// A log explanation pack (its key) that was refused, and why (#31).
    LogHelp(String, String),
    TemplateTooLong(String),
    /// A template shows more pictures than a page may hold.
    TemplateTooManyPictures(String),
    /// A template shows a picture the plugin doesn't hold.
    TemplatePictureMissing(String, String),
    /// A picture that isn't a PNG, JPEG or WebP, or whose name isn't one a
    /// page can use.
    PictureBad(String),
    PictureTooBig(String),
    CssNotText,
    CssTooBig,
    /// It brings nothing.
    Empty,
    /// `plugin.wasm` without a `code` section, or the other way round.
    CodeWithoutSection,
    SectionWithoutCode,
    /// `plugin.wasm` isn't WebAssembly.
    CodeNotWasm,
    /// `plugin.wasm` is WebAssembly Bottleship won't run (why, for the
    /// message): code of its own at load time, or too much memory.
    CodeUnsafe(String),
    /// The `code` section lists something Bottleship doesn't know or allow
    /// (the item, for the message).
    CodeSectionBad(String),
}

impl From<ZipRefused> for PluginRefused {
    fn from(refused: ZipRefused) -> Self {
        match refused {
            ZipRefused::NotAZip => Self::NotAZip,
            ZipRefused::TooManyFiles => Self::TooManyFiles,
            ZipRefused::BadName(_) | ZipRefused::SameNameTwice => Self::BadFileName,
            ZipRefused::Damaged
            | ZipRefused::Locked
            | ZipRefused::UnusualPacking
            | ZipRefused::UnusualLayout => Self::Damaged,
        }
    }
}

/// A theme's files, by their names inside its folder.
type ThemeFiles = Vec<(String, Vec<u8>)>;

/// What a file at this path inside a plugin is, and the most it may hold.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Place {
    PluginJson,
    /// `themes/<folder>/<file>`.
    Theme(String, String),
    Template(String),
    Shape(String),
    Integration(String),
    LogHelp(String),
    Picture(String),
    Css,
    /// `theme.json` and the rest at the top: a theme package.
    PackageFile(String),
    /// `plugin.wasm` (step 36).
    Code,
}

fn place(path: &str) -> Option<(Place, usize)> {
    if path == "plugin.json" {
        return Some((Place::PluginJson, MAX_PLUGIN_JSON_BYTES));
    }
    if path == "style.css" {
        return Some((Place::Css, MAX_CSS_BYTES));
    }
    if path == "plugin.wasm" {
        return Some((Place::Code, MAX_CODE_BYTES));
    }
    if let Some(limit) = package::file_limit(path) {
        return Some((Place::PackageFile(path.to_string()), limit));
    }
    let parts: Vec<&str> = path.split('/').collect();
    match parts.as_slice() {
        ["themes", folder, file] if is_key(folder) => {
            let limit = package::file_limit(file)?;
            Some((
                Place::Theme((*folder).to_string(), (*file).to_string()),
                limit,
            ))
        }
        ["templates", file] => {
            let key = file.strip_suffix(".json").filter(|key| is_key(key))?;
            Some((Place::Template(key.to_string()), MAX_TEMPLATE_BYTES))
        }
        ["collections", file] => {
            let key = file.strip_suffix(".json").filter(|key| is_key(key))?;
            Some((Place::Shape(key.to_string()), MAX_TEMPLATE_BYTES))
        }
        ["integrations", file] => {
            let key = file.strip_suffix(".json").filter(|key| is_key(key))?;
            Some((
                Place::Integration(key.to_string()),
                crate::integrations::MAX_FILE_BYTES,
            ))
        }
        ["log-help", file] => {
            let key = file.strip_suffix(".json").filter(|key| is_key(key))?;
            Some((
                Place::LogHelp(key.to_string()),
                crate::log_help::MAX_PACK_BYTES,
            ))
        }
        ["pictures", name] => {
            let lower = name.to_ascii_lowercase();
            let picture = [".png", ".jpg", ".jpeg", ".webp"]
                .iter()
                .any(|end| lower.ends_with(end));
            picture.then(|| {
                (
                    Place::Picture((*name).to_string()),
                    crate::content::MAX_PICTURE_BYTES,
                )
            })
        }
        _ => None,
    }
}

/// A plugin's files: each path and its bytes.
pub type PluginFiles = &'static [(&'static str, &'static [u8])];

/// Reads a plugin from its files (path and bytes), with the same checks as
/// an upload's. For the plugins that come with Bottleship.
pub fn read_files(files: &[(&str, &[u8])]) -> Result<Plugin, PluginRefused> {
    let mut placed = Vec::with_capacity(files.len());
    for (path, data) in files {
        let Some((place, limit)) = place(path) else {
            return Err(PluginRefused::UnknownFile((*path).to_string()));
        };
        if data.len() > limit {
            return Err(too_big(&place));
        }
        placed.push((place, data.to_vec()));
    }
    check(placed)
}

/// Reads and checks a plugin (or a theme package, with a package's own
/// limits, as on the Theme Template tab).
pub fn read(bytes: &[u8]) -> Result<Plugin, PluginRefused> {
    if bytes.len() > MAX_UPLOAD_BYTES {
        return Err(PluginRefused::TooBig);
    }
    if !bytes.starts_with(b"PK") {
        return Err(PluginRefused::NotAZip);
    }
    let mut opened = zip::open(
        Cursor::new(bytes),
        Limits {
            max_entries: MAX_PLUGIN_FILES,
        },
    )?;
    let entries = opened.entries().to_vec();
    let has = |path: &str| entries.iter().any(|entry| entry.path == path);
    let max_unpacked = if has("theme.json") && !has("plugin.json") {
        if entries.len() > package::MAX_PACKAGE_FILES {
            let refused = package::PackageRefused::TooManyFiles;
            return Err(PluginRefused::Theme(String::new(), refused));
        }
        package::MAX_UNPACKED_BYTES
    } else if bytes.len() > MAX_PLUGIN_BYTES {
        return Err(PluginRefused::TooBig);
    } else {
        MAX_UNPACKED_BYTES
    };
    let claimed = entries
        .iter()
        .fold(0u64, |sum, entry| sum.saturating_add(entry.unpacked));
    if claimed > max_unpacked {
        return Err(PluginRefused::UnpackedTooBig);
    }
    let mut files = Vec::with_capacity(entries.len());
    for entry in &entries {
        let Some((place, limit)) = place(&entry.path) else {
            return Err(PluginRefused::UnknownFile(entry.path.clone()));
        };
        if entry.unpacked > limit as u64 {
            return Err(too_big(&place));
        }
        let mut data = Vec::new();
        match opened.unpack_into(entry, &mut data) {
            Ok(()) => {}
            Err(UnpackFailed::Refused(refused)) => return Err(refused.into()),
            Err(UnpackFailed::Storage(_)) => return Err(PluginRefused::Damaged),
        }
        files.push((place, data));
    }
    check(files)
}

fn too_big(place: &Place) -> PluginRefused {
    match place {
        Place::PluginJson => PluginRefused::ManifestNotUnderstood,
        Place::Css => PluginRefused::CssTooBig,
        Place::Code => PluginRefused::TooBig,
        Place::Template(key) => PluginRefused::TemplateTooLong(key.clone()),
        Place::Shape(key) => {
            PluginRefused::Shape(key.clone(), crate::collections::ShapeRefused::NotUnderstood)
        }
        Place::Integration(key) => PluginRefused::Integration(key.clone(), "too big".to_string()),
        Place::LogHelp(key) => PluginRefused::LogHelp(key.clone(), "too big".to_string()),
        Place::Picture(name) => PluginRefused::PictureTooBig(name.clone()),
        Place::Theme(folder, file) => PluginRefused::Theme(folder.clone(), package::too_big(file)),
        Place::PackageFile(file) => PluginRefused::Theme(String::new(), package::too_big(file)),
    }
}

fn check(files: Vec<(Place, Vec<u8>)>) -> Result<Plugin, PluginRefused> {
    let has_plugin_json = files.iter().any(|(place, _)| *place == Place::PluginJson);
    if !has_plugin_json {
        return theme_package(files);
    }
    let mut manifest_json = None;
    let mut themes: Vec<(String, ThemeFiles)> = Vec::new();
    let mut templates = Vec::new();
    let mut shapes = Vec::new();
    let mut integrations = Vec::new();
    let mut log_help = Vec::new();
    let mut pictures = Vec::new();
    let mut css = None;
    let mut code = None;
    for (place, data) in files {
        match place {
            Place::PluginJson => manifest_json = Some(data),
            Place::Theme(folder, file) => match themes.iter_mut().find(|(key, _)| *key == folder) {
                Some((_, theme_files)) => theme_files.push((file, data)),
                None => themes.push((folder, vec![(file, data)])),
            },
            Place::Template(key) => templates.push(read_template(key, data)?),
            Place::Shape(key) => {
                let shape = crate::collections::Shape::parse(&data)
                    .map_err(|refused| PluginRefused::Shape(key.clone(), refused))?;
                let json = String::from_utf8(data).map_err(|_| {
                    PluginRefused::Shape(
                        key.clone(),
                        crate::collections::ShapeRefused::NotUnderstood,
                    )
                })?;
                shapes.push((key, shape, json));
            }
            Place::Integration(key) => {
                let integration = crate::integrations::read(&data)
                    .map_err(|refused| PluginRefused::Integration(key.clone(), refused.0))?;
                if integration.key != key {
                    return Err(PluginRefused::Integration(
                        key,
                        "the file's key differs from its name".to_string(),
                    ));
                }
                let json = String::from_utf8(data).map_err(|_| {
                    PluginRefused::Integration(key.clone(), "not UTF-8".to_string())
                })?;
                integrations.push((key, integration.name, json));
            }
            Place::LogHelp(key) => {
                let json = String::from_utf8(data)
                    .map_err(|_| PluginRefused::LogHelp(key.clone(), "not UTF-8".to_string()))?;
                let read = crate::log_help::read_pack(&json)
                    .map_err(|refused| PluginRefused::LogHelp(key.clone(), refused.words()))?;
                log_help.push((key, read.len(), json));
            }
            Place::Picture(name) => pictures.push(read_picture(name, data)?),
            Place::Css => css = Some(read_css(data)?),
            Place::Code => code = Some(read_code(data)?),
            // A theme package's files beside a plugin.json: in the wrong place.
            Place::PackageFile(path) => return Err(PluginRefused::UnknownFile(path)),
        }
    }
    let manifest_json = manifest_json.ok_or(PluginRefused::NoPluginJson)?;
    let manifest_json =
        String::from_utf8(manifest_json).map_err(|_| PluginRefused::ManifestNotUnderstood)?;
    let manifest = read_manifest(&manifest_json)?;
    let mut checked_themes = Vec::with_capacity(themes.len());
    for (folder, theme_files) in themes {
        let theme = package::check_files(theme_files)
            .map_err(|refused| PluginRefused::Theme(folder.clone(), refused))?;
        if theme.manifest.key != folder {
            return Err(PluginRefused::ThemeFolderMismatch(folder));
        }
        checked_themes.push(theme);
    }
    templates.sort_by(|a: &Template, b| a.key.cmp(&b.key));
    pictures.sort_by(|a: &Picture, b| a.name.cmp(&b.name));
    for template in &templates {
        let shown = crate::content::body::pictures(&template.file.body);
        let mut names: Vec<&str> = shown.iter().map(|(name, _)| name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        if names.len() > crate::content::MAX_PICTURES {
            return Err(PluginRefused::TemplateTooManyPictures(template.key.clone()));
        }
        for (name, _) in shown {
            if !pictures.iter().any(|picture| picture.name == name) {
                return Err(PluginRefused::TemplatePictureMissing(
                    template.key.clone(),
                    name,
                ));
            }
        }
    }
    shapes.sort_by(|a, b| a.0.cmp(&b.0));
    integrations.sort();
    let explanations: usize = log_help.iter().map(|(_, count, _)| count).sum();
    if explanations > crate::log_help::MAX_PER_PLUGIN {
        return Err(PluginRefused::LogHelp(
            String::new(),
            format!(
                "more than {} explanations in all",
                crate::log_help::MAX_PER_PLUGIN
            ),
        ));
    }
    match (&manifest.code, &code) {
        (Some(section), Some(_)) => check_code_section(section)?,
        (None, Some(_)) => return Err(PluginRefused::CodeWithoutSection),
        (Some(_), None) => return Err(PluginRefused::SectionWithoutCode),
        (None, None) => {}
    }
    if checked_themes.is_empty()
        && templates.is_empty()
        && shapes.is_empty()
        && integrations.is_empty()
        && log_help.is_empty()
        && css.is_none()
        && code.is_none()
    {
        return Err(PluginRefused::Empty);
    }
    Ok(Plugin {
        manifest,
        manifest_json,
        themes: checked_themes,
        templates,
        shapes,
        integrations,
        log_help,
        pictures,
        css,
        code,
    })
}

/// A zip with `theme.json` at the top: a theme package, read as a plugin
/// with that one theme under the theme's own key.
fn theme_package(files: Vec<(Place, Vec<u8>)>) -> Result<Plugin, PluginRefused> {
    let mut theme_files = Vec::with_capacity(files.len());
    for (place, data) in files {
        match place {
            Place::PackageFile(path) => theme_files.push((path, data)),
            Place::Theme(folder, file) => {
                return Err(PluginRefused::UnknownFile(format!(
                    "themes/{folder}/{file}"
                )));
            }
            _ => return Err(PluginRefused::NoPluginJson),
        }
    }
    if theme_files.is_empty() {
        return Err(PluginRefused::NoPluginJson);
    }
    let theme = package::check_files(theme_files)
        .map_err(|refused| PluginRefused::Theme(String::new(), refused))?;
    let manifest = Manifest {
        format: FORMAT,
        interface: INTERFACE,
        key: theme.manifest.key.clone(),
        name: theme.manifest.name.clone(),
        version: "1.0.0".to_string(),
        author: String::new(),
        description: theme.manifest.description.clone(),
        code: None,
    };
    let manifest_json = serde_json::json!({
        "format": manifest.format,
        "interface": manifest.interface,
        "key": manifest.key,
        "name": manifest.name,
        "version": manifest.version,
        "author": manifest.author,
        "description": manifest.description,
    })
    .to_string();
    Ok(Plugin {
        manifest,
        manifest_json,
        themes: vec![theme],
        templates: Vec::new(),
        shapes: Vec::new(),
        integrations: Vec::new(),
        log_help: Vec::new(),
        pictures: Vec::new(),
        css: None,
        code: None,
    })
}

/// `plugin.wasm`: WebAssembly's own first bytes (`\0asm`, version 1).
/// Whether it loads, and what it imports, is seen when it is compiled.
fn read_code(data: Vec<u8>) -> Result<Vec<u8>, PluginRefused> {
    if !data.starts_with(b"\0asm\x01\0\0\0") {
        return Err(PluginRefused::CodeNotWasm);
    }
    // No code of its own at load time, no oversized memory (review M2).
    crate::codeplugins::check_module(&data).map_err(PluginRefused::CodeUnsafe)?;
    Ok(data)
}

/// Event kinds a code plugin may not hear: they name admins, addresses or
/// security warnings, which a plugin could republish (review S6).
pub const PRIVATE_EVENTS: [crate::events::EventKind; 37] = [
    crate::events::EventKind::AdminSignIn,
    crate::events::EventKind::FailedSignIns,
    crate::events::EventKind::CoAdminAction,
    crate::events::EventKind::EdgeWarning,
    // Machines, their disks and containers (step 44e).
    crate::events::EventKind::MachineWarning,
    crate::events::EventKind::MachineCleared,
    crate::events::EventKind::UpdatePutBack,
    crate::events::EventKind::UpdateBroken,
    crate::events::EventKind::BottleshipDown,
    crate::events::EventKind::CloudflareProblem,
    crate::events::EventKind::CloudflareAddress,
    crate::events::EventKind::DeviceNew,
    crate::events::EventKind::DeviceChanged,
    crate::events::EventKind::DevicePortNew,
    crate::events::EventKind::DeviceGone,
    crate::events::EventKind::DeviceCertificate,
    crate::events::EventKind::DeviceExposed,
    // Widgets' numbers, which may be on admin-only tiles (step 49c).
    crate::events::EventKind::NumberAlert,
    crate::events::EventKind::NumberCleared,
    // Container alert rules (C6): their words can quote a log line.
    crate::events::EventKind::ContainerAlert,
    // Stacks from Git (C4): they name a machine's stacks.
    crate::events::EventKind::StackPutBack,
    crate::events::EventKind::StackWaiting,
    crate::events::EventKind::ContainerJobFailed,
    // Suricata's alerts and health (step 50b): admins only, everywhere.
    crate::events::EventKind::IntrusionAlert,
    crate::events::EventKind::SuricataStopped,
    crate::events::EventKind::SuricataBack,
    // What a camera saw (0.0.6): admins only, everywhere.
    crate::events::EventKind::CameraZone,
    // Which app is open to anyone (0.0.6): admins only.
    crate::events::EventKind::AppOpened,
    // A host's updates and restarts, and the home's switches (0.0.6).
    crate::events::EventKind::SecurityUpdates,
    crate::events::EventKind::HostRestarted,
    crate::events::EventKind::LinkSlowed,
    crate::events::EventKind::DiskFullSoon,
    crate::events::EventKind::AppUpdates,
    crate::events::EventKind::InternetOut,
    crate::events::EventKind::DeviceOffline,
    crate::events::EventKind::MediaRequest,
    crate::events::EventKind::WeeklySummary,
];

/// Every event kind known, every block key plain, every ask one a code
/// plugin may have, on its own collections or one named by address.
fn check_code_section(section: &CodeSection) -> Result<(), PluginRefused> {
    let bad = |item: &str| PluginRefused::CodeSectionBad(item.chars().take(40).collect());
    if section.hears.len() > MAX_CODE_ITEMS
        || section.blocks.len() > MAX_CODE_ITEMS
        || section.asks.len() > MAX_CODE_ITEMS
    {
        return Err(bad("too many"));
    }
    for kind in &section.hears {
        let hearable = crate::events::EventKind::from_key(kind)
            .is_some_and(|kind| !PRIVATE_EVENTS.contains(&kind));
        if !hearable {
            return Err(bad(kind));
        }
    }
    for block in &section.blocks {
        if !is_key(block) {
            return Err(bad(block));
        }
    }
    for ask in &section.asks {
        let known = crate::capabilities::Capability::from_key(&ask.capability)
            .is_some_and(|capability| CODE_ASKS.contains(&capability));
        let target_ok = ask.target == crate::capabilities::OWN || is_key(&ask.target);
        if !known {
            return Err(bad(&ask.capability));
        }
        if !target_ok {
            return Err(bad(&ask.target));
        }
    }
    Ok(())
}

fn plain(text: &str, max: usize) -> bool {
    text.chars().count() <= max && !text.chars().any(char::is_control)
}

/// Reads `plugin.json`: every field checked, none unknown.
pub fn read_manifest(json: &str) -> Result<Manifest, PluginRefused> {
    let manifest: Manifest =
        serde_json::from_str(json).map_err(|_| PluginRefused::ManifestNotUnderstood)?;
    if manifest.format != FORMAT {
        return Err(PluginRefused::WrongFormat);
    }
    if manifest.interface != INTERFACE {
        return Err(PluginRefused::WrongInterface(manifest.interface));
    }
    if !is_key(&manifest.key) {
        return Err(PluginRefused::BadKey);
    }
    if manifest.name.trim().is_empty() || !plain(&manifest.name, NAME_MAX) {
        return Err(PluginRefused::BadName);
    }
    let version_ok = !manifest.version.is_empty()
        && manifest.version.len() <= VERSION_MAX
        && manifest
            .version
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'+'));
    if !version_ok {
        return Err(PluginRefused::BadVersion);
    }
    if !plain(&manifest.author, AUTHOR_MAX) {
        return Err(PluginRefused::BadAuthor);
    }
    if !plain(&manifest.description, DESCRIPTION_MAX) {
        return Err(PluginRefused::BadDescription);
    }
    Ok(manifest)
}

fn read_template(key: String, data: Vec<u8>) -> Result<Template, PluginRefused> {
    let not_understood = || PluginRefused::TemplateNotUnderstood(key.clone());
    let json = String::from_utf8(data).map_err(|_| not_understood())?;
    let file: TemplateFile = serde_json::from_str(&json).map_err(|_| not_understood())?;
    if file.name.trim().is_empty()
        || !plain(&file.name, TEMPLATE_NAME_MAX)
        || !plain(&file.description, DESCRIPTION_MAX)
        || file.body.contains('\0')
    {
        return Err(not_understood());
    }
    if file.body.len() > crate::content::MAX_BODY_BYTES {
        return Err(PluginRefused::TemplateTooLong(key));
    }
    Ok(Template { key, file, json })
}

fn read_picture(name: String, data: Vec<u8>) -> Result<Picture, PluginRefused> {
    // Its name must be one a page's text can use as it is.
    if crate::content::picture_name(&name) != name {
        return Err(PluginRefused::PictureBad(name));
    }
    let lower = name.to_ascii_lowercase();
    let wanted = if lower.ends_with(".png") {
        "image/png"
    } else if lower.ends_with(".webp") {
        "image/webp"
    } else {
        "image/jpeg"
    };
    if crate::content::picture_kind(&data) != Some(wanted) {
        return Err(PluginRefused::PictureBad(name));
    }
    Ok(Picture {
        name,
        content_type: wanted,
        data,
    })
}

fn read_css(data: Vec<u8>) -> Result<String, PluginRefused> {
    let css = String::from_utf8(data).map_err(|_| PluginRefused::CssNotText)?;
    if css.contains('\0') {
        return Err(PluginRefused::CssNotText);
    }
    Ok(css)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]
    use super::*;
    use crate::sites::zip::testing::{Item, zip};

    fn test_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let items: Vec<Item<'_>> = files
            .iter()
            .map(|(name, data)| Item::new(name, data))
            .collect();
        zip(&items)
    }

    const PNG: &[u8] =
        b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89";

    fn plugin_json(change: impl FnOnce(&mut serde_json::Value)) -> Vec<u8> {
        let mut value = serde_json::json!({
            "format": 1, "interface": 1, "key": "club", "name": "Club pages",
            "version": "1.2.0", "author": "Sam", "description": "Pages for a club."
        });
        change(&mut value);
        serde_json::to_vec(&value).unwrap()
    }

    fn theme_json(key: &str) -> Vec<u8> {
        let mut value: serde_json::Value =
            serde_json::from_str(include_str!("../../themes/standard/theme.json")).unwrap();
        value["key"] = key.into();
        value["name"] = "Lagoon".into();
        serde_json::to_vec(&value).unwrap()
    }

    const TEMPLATE: &[u8] =
        br#"{"name": "Events", "description": "What's on.", "body": "Our events\n\n![The hall](hall.png)"}"#;

    #[test]
    fn a_plugin_is_read_with_everything_it_brings() {
        let json = plugin_json(|_| {});
        let theme = theme_json("lagoon");
        let zip = test_zip(&[
            ("plugin.json", &json),
            ("themes/lagoon/theme.json", &theme),
            ("themes/lagoon/preview.png", PNG),
            ("templates/events.json", TEMPLATE),
            ("pictures/hall.png", PNG),
            ("style.css", b".bs-plugin-club { color: red }"),
        ]);
        let plugin = read(&zip).unwrap();
        assert_eq!(plugin.manifest.key, "club");
        assert_eq!(plugin.manifest.version, "1.2.0");
        assert_eq!(plugin.themes.len(), 1);
        assert_eq!(plugin.themes[0].manifest.key, "lagoon");
        assert_eq!(plugin.templates[0].key, "events");
        assert_eq!(plugin.templates[0].file.name, "Events");
        assert_eq!(plugin.pictures[0].name, "hall.png");
        assert!(plugin.css.is_some());
    }

    #[test]
    fn the_librarys_goals_plugin_passes_every_check() {
        let plugin = read_files(&[
            (
                "plugin.json",
                include_bytes!("../../library/goals/plugin.json"),
            ),
            (
                "collections/goal.json",
                include_bytes!("../../library/goals/collections/goal.json"),
            ),
            ("style.css", include_bytes!("../../library/goals/style.css")),
        ])
        .unwrap();
        assert_eq!(plugin.manifest.key, "goals");
    }

    #[test]
    fn a_theme_package_has_a_packages_limits_and_a_plugin_its_own() {
        let theme = theme_json("lagoon");
        // Noise after the first bytes: a zip can't make it smaller.
        let mut picture = PNG.to_vec();
        let mut noise = 0x9e37_79b9_u32;
        while picture.len() + 4 <= package::MAX_BACKGROUND_BYTES {
            noise ^= noise << 13;
            noise ^= noise >> 17;
            noise ^= noise << 5;
            picture.extend(noise.to_le_bytes());
        }
        let files: [(&str, &[u8]); 3] = [
            ("theme.json", &theme),
            ("background.png", &picture),
            ("background-dark.png", &picture),
        ];
        let package = test_zip(&files);
        assert!(package.len() > MAX_PLUGIN_BYTES);
        assert!(read(&package).is_ok());
        let json = plugin_json(|_| {});
        let plugin = test_zip(&[
            ("plugin.json", &json),
            ("themes/lagoon/theme.json", &theme),
            ("themes/lagoon/background.png", &picture),
            ("themes/lagoon/background-dark.png", &picture),
        ]);
        assert_eq!(read(&plugin), Err(PluginRefused::TooBig));
    }

    #[test]
    fn a_theme_package_is_read_as_a_plugin_with_one_theme() {
        let theme = theme_json("lagoon");
        // Zipped as a folder, as people do.
        let zip = test_zip(&[("lagoon/theme.json", &theme), ("lagoon/preview.png", PNG)]);
        let plugin = read(&zip).unwrap();
        assert_eq!(plugin.manifest.key, "lagoon");
        assert_eq!(plugin.manifest.name, "Lagoon");
        assert_eq!(plugin.themes.len(), 1);
        assert_eq!(
            read_manifest(&plugin.manifest_json).unwrap(),
            plugin.manifest
        );
    }

    #[test]
    fn code_and_unknown_files_are_refused() {
        let json = plugin_json(|_| {});
        for path in [
            "script.js",
            "pictures/logo.svg",
            "templates/page.html",
            "widgets/sonarr.json",
            "collections/sub/goal.json",
            "themes/lagoon/extra.css",
            "module.wasm",
        ] {
            let zip = test_zip(&[("plugin.json", &json), ("style.css", b"a{}"), (path, b"x")]);
            assert_eq!(
                read(&zip),
                Err(PluginRefused::UnknownFile(path.to_string())),
                "{path}"
            );
        }
    }

    #[test]
    fn a_plugin_json_with_anything_odd_is_refused() {
        type Change = fn(&mut serde_json::Value);
        let cases: [(Change, PluginRefused); 9] = [
            (|v| v["format"] = 2.into(), PluginRefused::WrongFormat),
            (
                |v| v["interface"] = 2.into(),
                PluginRefused::WrongInterface(2),
            ),
            (|v| v["key"] = "Bad Key".into(), PluginRefused::BadKey),
            (|v| v["name"] = "".into(), PluginRefused::BadName),
            (
                |v| v["name"] = "x".repeat(41).into(),
                PluginRefused::BadName,
            ),
            (
                |v| v["version"] = "1.0 beta".into(),
                PluginRefused::BadVersion,
            ),
            (
                |v| v["author"] = "a\u{0007}".into(),
                PluginRefused::BadAuthor,
            ),
            (
                |v| v["description"] = "x".repeat(201).into(),
                PluginRefused::BadDescription,
            ),
            (
                |v| v["runs"] = "code.js".into(),
                PluginRefused::ManifestNotUnderstood,
            ),
        ];
        for (change, refused) in cases {
            let json = plugin_json(change);
            let zip = test_zip(&[("plugin.json", &json), ("style.css", b"a{}")]);
            assert_eq!(read(&zip), Err(refused));
        }
    }

    #[test]
    fn themes_templates_and_pictures_are_checked() {
        let json = plugin_json(|_| {});
        // A theme in a folder named for another key.
        let theme = theme_json("lagoon");
        let zip = test_zip(&[("plugin.json", &json), ("themes/other/theme.json", &theme)]);
        assert_eq!(
            read(&zip),
            Err(PluginRefused::ThemeFolderMismatch("other".into()))
        );
        // A built-in theme's key.
        let theme = theme_json("standard");
        let zip = test_zip(&[
            ("plugin.json", &json),
            ("themes/standard/theme.json", &theme),
        ]);
        assert_eq!(
            read(&zip),
            Err(PluginRefused::Theme(
                "standard".into(),
                PackageRefused::KeyReserved
            ))
        );
        // A template showing a picture the plugin doesn't hold.
        let zip = test_zip(&[("plugin.json", &json), ("templates/events.json", TEMPLATE)]);
        assert_eq!(
            read(&zip),
            Err(PluginRefused::TemplatePictureMissing(
                "events".into(),
                "hall.png".into()
            ))
        );
        // A template with fields Bottleship doesn't know.
        let zip = test_zip(&[
            ("plugin.json", &json),
            (
                "templates/x.json",
                br#"{"name": "X", "body": "", "script": "alert(1)"}"#,
            ),
        ]);
        assert_eq!(
            read(&zip),
            Err(PluginRefused::TemplateNotUnderstood("x".into()))
        );
        // A "picture" that isn't one.
        let zip = test_zip(&[
            ("plugin.json", &json),
            ("style.css", b"a{}"),
            ("pictures/hall.png", b"<svg onload=alert(1)>"),
        ]);
        assert_eq!(
            read(&zip),
            Err(PluginRefused::PictureBad("hall.png".into()))
        );
        // CSS that isn't text.
        let zip = test_zip(&[("plugin.json", &json), ("style.css", b"\xff\xfe")]);
        assert_eq!(read(&zip), Err(PluginRefused::CssNotText));
        // A template showing more pictures than a page may hold.
        let body: String = (0..51).map(|n| format!("![]({n}.png)\n")).collect();
        let template = serde_json::json!({"name": "Many", "body": body}).to_string();
        let mut files: Vec<(String, Vec<u8>)> = vec![
            ("plugin.json".into(), json.clone()),
            ("templates/many.json".into(), template.into_bytes()),
        ];
        files.extend((0..51).map(|n| (format!("pictures/{n}.png"), PNG.to_vec())));
        let named: Vec<(&str, &[u8])> = files
            .iter()
            .map(|(name, data)| (name.as_str(), data.as_slice()))
            .collect();
        assert_eq!(
            read(&test_zip(&named)),
            Err(PluginRefused::TemplateTooManyPictures("many".into()))
        );
        // Nothing at all.
        let zip = test_zip(&[("plugin.json", &json)]);
        assert_eq!(read(&zip), Err(PluginRefused::Empty));
    }

    #[test]
    fn too_big_or_not_a_zip_is_refused() {
        assert_eq!(read(b"not a zip"), Err(PluginRefused::NotAZip));
        let big = vec![0u8; MAX_UPLOAD_BYTES + 1];
        assert_eq!(read(&big), Err(PluginRefused::TooBig));
        let json = plugin_json(|_| {});
        let css = vec![b'a'; MAX_CSS_BYTES + 1];
        let zip = test_zip(&[("plugin.json", &json), ("style.css", &css)]);
        assert_eq!(read(&zip), Err(PluginRefused::CssTooBig));
    }
}

//! A full theme that was downloaded and is kept in the database (0.0.6), as
//! the rest of Bottleship uses it. It passed [`super::scene_package`]'s
//! checks before it was kept.

use super::manifest::Manifest;
use super::scene::{ColourSet, Look};
use super::scene_package::{About, SceneFile};

/// Where the live theme's pictures are served. Its CSS names them
/// `url(art/<name>)`, which browsers look up next to the stylesheet
/// (`/static/theme.css`), so the checked CSS is served as it is.
pub const ART_PATH: &str = "/static/art";

/// Where one downloaded theme's own files are, whichever theme is live.
pub const FILES_PATH: &str = "/static/themes";

/// A kept theme without its pictures and fonts.
#[derive(Debug, Clone)]
pub struct Downloaded {
    pub manifest: Manifest,
    pub about: About,
    pub scene: SceneFile,
    pub css: String,
    pub dark_css: Option<String>,
    pub sets: Vec<ColourSet>,
}

/// What a kept file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Art,
    Font,
    Preview,
}

impl FileKind {
    /// Its word in the database.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Art => "art",
            Self::Font => "font",
            Self::Preview => "preview",
        }
    }
}

impl Downloaded {
    /// Its scene, in the shape the stylesheet is made from.
    #[must_use]
    pub fn look(&self) -> Look<'_> {
        let key = &self.manifest.key;
        Look {
            theme: key,
            css: &self.css,
            display: &self.scene.light.display,
            body: &self.scene.light.body,
            dark: self
                .scene
                .dark
                .as_ref()
                .zip(self.dark_css.as_deref())
                .map(|(families, css)| (css, families.display.as_str(), families.body.as_str())),
            fonts: self
                .scene
                .fonts
                .iter()
                .map(|font| {
                    let address = format!("{FILES_PATH}/{key}/font/{}", font.file);
                    (font.family.as_str(), address, font.weight)
                })
                .collect(),
            sets: &self.sets,
        }
    }
}

//! Theme packages (roadmap step 24, task 9): a `.zip` an admin uploads on the
//! Look page, holding a theme.
//!
//! A package holds only these files (any other is refused, so a mistake is
//! noticed; there is never CSS in a package):
//!
//! | File | Rule |
//! |---|---|
//! | `theme.json` | required; checked by [`Manifest::parse`] (colours, contrast, fixed choices) |
//! | `preview.png` or `preview.webp` | optional, up to 1 MB |
//! | `font.woff2` | optional, up to 512 KB, a real WOFF2 file; only with `"font": "own"` |
//! | `background.png`, `.jpg` or `.webp` | optional, up to 4 MB |
//!
//! Every picture is checked by its first bytes, never by its name alone, and
//! is never SVG. The zip itself is opened with the websites' reader
//! ([`crate::sites::zip`]): the same name checks, damage checks and guard
//! against a zip that unpacks to more than it admits.

use std::io::Cursor;

use crate::sites::zip::{self, Limits, UnpackFailed, ZipRefused};
use crate::theme::builtin;
use crate::theme::manifest::{FontChoice, Manifest, ManifestRefused};
use crate::theme::template::Side;
use crate::theme::template::picture::{Drawn, KIND, Shades};

/// The largest package upload.
pub const MAX_PACKAGE_BYTES: usize = 10 * 1024 * 1024;
/// The most entries a package may hold, folders included.
pub const MAX_PACKAGE_FILES: usize = 8;
/// The most a package may unpack to, all files together.
pub const MAX_UNPACKED_BYTES: u64 = 10 * 1024 * 1024;
pub const MAX_PREVIEW_BYTES: usize = 1024 * 1024;
pub const MAX_FONT_BYTES: usize = 512 * 1024;
pub const MAX_BACKGROUND_BYTES: usize = crate::theme::look::MAX_BACKGROUND_BYTES;

/// A package that passed every check, ready to store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    pub manifest: Manifest,
    /// `theme.json` as it was in the package (it parses to `manifest`).
    pub manifest_json: String,
    pub preview: Option<(&'static str, Vec<u8>)>,
    pub font: Option<Vec<u8>>,
    pub background: Option<(&'static str, Vec<u8>)>,
    /// The dark side's own picture (0.0.5).
    pub background_dark: Option<(&'static str, Vec<u8>)>,
    /// Each picture's shades, light then dark, once it was drawn again
    /// ([`Self::keep_drawn`]).
    pub shades: [Option<Shades>; 2],
}

impl Package {
    /// The picture of one side.
    #[must_use]
    pub fn picture(&self, side: Side) -> Option<&[u8]> {
        let found = match side {
            Side::Light => &self.background,
            Side::Dark => &self.background_dark,
        };
        found.as_ref().map(|(_, data)| data.as_slice())
    }

    /// Puts the picture drawn again in place of the one that was sent.
    pub fn keep_drawn(&mut self, side: Side, drawn: Drawn) {
        let kept = Some((KIND, drawn.jpeg));
        let [light, dark] = &mut self.shades;
        match side {
            Side::Light => (self.background, *light) = (kept, Some(drawn.shades)),
            Side::Dark => (self.background_dark, *dark) = (kept, Some(drawn.shades)),
        }
    }
}

/// Why a package was turned down.
#[derive(Debug, Clone, PartialEq)]
pub enum PackageRefused {
    TooBig,
    NotAZip,
    Damaged,
    TooManyFiles,
    UnpackedTooBig,
    /// A name that climbs out of the folder, or other trickery.
    BadFileName,
    /// A file that isn't one of the package's files.
    UnknownFile,
    NoThemeJson,
    Manifest(ManifestRefused),
    /// The key of a built-in theme.
    KeyReserved,
    FontNotWoff2,
    FontTooBig,
    /// A `font.woff2`, but `theme.json` doesn't say `"font": "own"`.
    FontNotUsed,
    /// `"font": "own"`, but no `font.woff2`.
    FontMissing,
    /// A picture that isn't what its name says (or not an allowed kind).
    PictureBad,
    PictureTooBig,
    /// More pixels than anyone needs.
    PictureTooLarge,
    /// Too many pictures are being drawn right now.
    Busy,
}

impl From<ZipRefused> for PackageRefused {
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

/// Reads and checks a package.
pub fn read(bytes: &[u8]) -> Result<Package, PackageRefused> {
    if bytes.len() > MAX_PACKAGE_BYTES {
        return Err(PackageRefused::TooBig);
    }
    if !bytes.starts_with(b"PK") {
        return Err(PackageRefused::NotAZip);
    }
    let mut opened = zip::open(
        Cursor::new(bytes),
        Limits {
            max_entries: MAX_PACKAGE_FILES,
        },
    )?;
    let entries = opened.entries().to_vec();
    let claimed: u64 = entries.iter().map(|entry| entry.unpacked).sum();
    if claimed > MAX_UNPACKED_BYTES {
        return Err(PackageRefused::UnpackedTooBig);
    }
    let mut files = Vec::with_capacity(entries.len());
    for entry in &entries {
        let limit = file_limit(&entry.path).ok_or(PackageRefused::UnknownFile)?;
        if entry.unpacked > limit as u64 {
            return Err(too_big(&entry.path));
        }
        let mut data = Vec::new();
        match opened.unpack_into(entry, &mut data) {
            Ok(()) => {}
            Err(UnpackFailed::Refused(refused)) => return Err(refused.into()),
            Err(UnpackFailed::Storage(_)) => return Err(PackageRefused::Damaged),
        }
        files.push((entry.path.clone(), data));
    }
    check_files(files)
}

/// The largest a package's file may be, by its name inside the package, or
/// `None` for a name a package may not hold.
pub fn file_limit(path: &str) -> Option<usize> {
    Some(match path {
        "theme.json" => crate::theme::manifest::MANIFEST_MAX_BYTES,
        "preview.png" | "preview.webp" => MAX_PREVIEW_BYTES,
        "font.woff2" => MAX_FONT_BYTES,
        "background.png"
        | "background.jpg"
        | "background.jpeg"
        | "background.webp"
        | "background-dark.png"
        | "background-dark.jpg"
        | "background-dark.jpeg"
        | "background-dark.webp" => MAX_BACKGROUND_BYTES,
        _ => return None,
    })
}

/// Why a file over its [`file_limit`] is refused.
pub fn too_big(path: &str) -> PackageRefused {
    match path {
        "theme.json" => PackageRefused::Manifest(ManifestRefused::NotUnderstood),
        "font.woff2" => PackageRefused::FontTooBig,
        _ => PackageRefused::PictureTooBig,
    }
}

/// Checks a theme's files, already unpacked, by their names inside the
/// theme (`theme.json`, `preview.png`…). Also how a plugin's
/// `themes/<key>/` folder is checked (`crate::plugins`).
pub fn check_files(files: Vec<(String, Vec<u8>)>) -> Result<Package, PackageRefused> {
    let mut manifest_json = None;
    let mut preview = None;
    let mut font = None;
    let mut background = None;
    let mut background_dark = None;
    for (path, data) in files {
        let limit = file_limit(&path).ok_or(PackageRefused::UnknownFile)?;
        if data.len() > limit {
            return Err(too_big(&path));
        }
        let kind = crate::content::picture_kind(&data);
        match path.as_str() {
            "theme.json" => manifest_json = Some(data),
            "preview.png" | "preview.webp" => {
                let wanted = if path.ends_with(".png") {
                    "image/png"
                } else {
                    "image/webp"
                };
                if kind != Some(wanted) {
                    return Err(PackageRefused::PictureBad);
                }
                preview = Some((wanted, data));
            }
            "font.woff2" => {
                if !data.starts_with(b"wOF2") {
                    return Err(PackageRefused::FontNotWoff2);
                }
                font = Some(data);
            }
            _ => {
                let wanted = if path.ends_with(".png") {
                    "image/png"
                } else if path.ends_with(".webp") {
                    "image/webp"
                } else {
                    "image/jpeg"
                };
                if kind != Some(wanted) {
                    return Err(PackageRefused::PictureBad);
                }
                if path.starts_with("background-dark.") {
                    background_dark = Some((wanted, data));
                } else {
                    background = Some((wanted, data));
                }
            }
        }
    }
    let manifest_json = manifest_json.ok_or(PackageRefused::NoThemeJson)?;
    let manifest = Manifest::parse(&manifest_json).map_err(PackageRefused::Manifest)?;
    if builtin::is_reserved(&manifest.key) {
        return Err(PackageRefused::KeyReserved);
    }
    match (manifest.font == FontChoice::Own, font.is_some()) {
        (true, false) => return Err(PackageRefused::FontMissing),
        (false, true) => return Err(PackageRefused::FontNotUsed),
        _ => {}
    }
    let manifest_json = String::from_utf8(manifest_json)
        .map_err(|_| ManifestRefused::NotUnderstood)
        .map_err(PackageRefused::Manifest)?;
    Ok(Package {
        manifest,
        manifest_json,
        preview,
        font,
        background,
        background_dark,
        shades: [None; 2],
    })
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

    fn theme_json(change: impl FnOnce(&mut serde_json::Value)) -> Vec<u8> {
        let mut value: serde_json::Value =
            serde_json::from_str(include_str!("../../themes/standard/theme.json")).unwrap();
        value["key"] = "lagoon".into();
        value["name"] = "Lagoon".into();
        change(&mut value);
        serde_json::to_vec(&value).unwrap()
    }

    #[test]
    fn a_good_package_is_read_with_its_files() {
        let json = theme_json(|value| value["font"] = "own".into());
        let zip = test_zip(&[
            ("lagoon/theme.json", &json),
            ("lagoon/preview.png", PNG),
            ("lagoon/font.woff2", b"wOF2 pretend font"),
            ("lagoon/background.png", PNG),
        ]);
        let package = read(&zip).unwrap();
        assert_eq!(package.manifest.key, "lagoon");
        assert_eq!(
            package.preview.as_ref().map(|(kind, _)| *kind),
            Some("image/png")
        );
        assert!(package.font.is_some());
        assert_eq!(
            package.background.as_ref().map(|(kind, _)| *kind),
            Some("image/png")
        );
    }

    #[test]
    fn packages_with_anything_odd_are_refused() {
        let good = theme_json(|_| {});
        let cases: Vec<(Vec<u8>, PackageRefused)> = vec![
            (b"not a zip".to_vec(), PackageRefused::NotAZip),
            (
                test_zip(&[("theme.json", &good), ("style.css", b"body{}")]),
                PackageRefused::UnknownFile,
            ),
            (
                test_zip(&[("../theme.json", &good)]),
                PackageRefused::BadFileName,
            ),
            (
                test_zip(&[("preview.png", PNG)]),
                PackageRefused::NoThemeJson,
            ),
            (
                test_zip(&[("theme.json", &good), ("font.woff2", b"OTTO not woff2")]),
                PackageRefused::FontNotWoff2,
            ),
            (
                test_zip(&[("theme.json", &good), ("font.woff2", b"wOF2 font")]),
                PackageRefused::FontNotUsed,
            ),
            (
                test_zip(&[(
                    "theme.json",
                    &theme_json(|value| value["font"] = "own".into()),
                )]),
                PackageRefused::FontMissing,
            ),
            (
                test_zip(&[
                    ("theme.json", &good),
                    (
                        "background.png",
                        b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
                    ),
                ]),
                PackageRefused::PictureBad,
            ),
            (
                test_zip(&[("theme.json", &good), ("preview.webp", PNG)]),
                PackageRefused::PictureBad,
            ),
            (
                test_zip(&[(
                    "theme.json",
                    &theme_json(|value| value["key"] = "harbour".into()),
                )]),
                PackageRefused::KeyReserved,
            ),
            // A retired theme's old name stays taken (#470, 2026-12-20).
            (
                test_zip(&[(
                    "theme.json",
                    &theme_json(|value| value["key"] = "meadow".into()),
                )]),
                PackageRefused::KeyReserved,
            ),
            (
                test_zip(&[(
                    "theme.json",
                    &theme_json(|value| value["light"]["link"] = "red".into()),
                )]),
                PackageRefused::Manifest(ManifestRefused::BadColour),
            ),
            (
                test_zip(&[(
                    "theme.json",
                    &theme_json(|value| value["light"]["link"] = "#123456;}".into()),
                )]),
                PackageRefused::Manifest(ManifestRefused::BadColour),
            ),
            (
                test_zip(&[(
                    "theme.json",
                    &theme_json(|value| value["css"] = "body{}".into()),
                )]),
                PackageRefused::Manifest(ManifestRefused::NotUnderstood),
            ),
            (
                test_zip(&[
                    ("theme.json", &good),
                    ("a", b""),
                    ("b", b""),
                    ("c", b""),
                    ("d", b""),
                    ("e", b""),
                    ("f", b""),
                    ("g", b""),
                    ("h", b""),
                ]),
                PackageRefused::TooManyFiles,
            ),
        ];
        for (zip, wanted) in cases {
            assert_eq!(read(&zip).err(), Some(wanted.clone()), "{wanted:?}");
        }
        // Too faint to read: refused, naming the pair.
        let faint = test_zip(&[(
            "theme.json",
            &theme_json(|value| value["light"]["link"] = "#f0e6d8".into()),
        )]);
        assert!(matches!(
            read(&faint),
            Err(PackageRefused::Manifest(ManifestRefused::TooFaint(failures))) if !failures.is_empty()
        ));
        assert_eq!(
            read(&vec![b'P'; MAX_PACKAGE_BYTES + 1]).err(),
            Some(PackageRefused::TooBig)
        );
    }
}

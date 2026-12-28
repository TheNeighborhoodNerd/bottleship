//! Images (C5 Task 9): pull, tag, search Docker Hub (through the engine),
//! save a container as an image, and move an image as a `.tar` file to
//! and from the browser in pages. Needs `images`.
//!
//! - Pull is answered once it starts; its outcome follows as
//!   [`crate::FromGhostship::Updated`] for [`OUTCOME_NAME`], logged like
//!   an update (never an alert). It uses the machine's own registry login.
//! - Export: the machine saves the image to a file in its data folder and
//!   says how big it is; Bottleship then reads it in [`PAGE_BYTES`] pages
//!   and the file is removed at the end (or when nothing was read for
//!   [`MOVE_SECONDS`]).
//! - Import: the most it can be is said first (the browser's request
//!   size; refused over [`MAX_IMPORT_BYTES`] before anything is sent),
//!   then pages in order, then the engine loads it.

use serde::{Deserialize, Serialize};

pub const WORD: &str = "images";
pub const FEATURE_IMAGES: &str = "images";
/// The name pulls report their outcome under.
pub const OUTCOME_NAME: &str = "images";
/// Bytes in one page of a `.tar` (base64 then fits one message).
pub const PAGE_BYTES: usize = 40 * 1024;
/// The largest `.tar` taken (8 GiB).
pub const MAX_IMPORT_BYTES: u64 = 8 * 1024 * 1024 * 1024;
/// A move nothing happened to for this long is dropped (its file removed).
pub const MOVE_SECONDS: u64 = 30 * 60;
/// Most moves at once on one machine.
pub const MAX_MOVES: usize = 2;
pub const MAX_SEARCH: usize = 25;
const MAX_TEXT: usize = 300;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageAct {
    Pull {
        image: String,
    },
    Tag {
        source: String,
        target: String,
    },
    /// Save a container as an image.
    Commit {
        container: String,
        image: String,
        comment: String,
    },
    Search {
        term: String,
    },
    /// `export`: Bottleship's name for this download ([`move_ok`]).
    ExportStart {
        image: String,
        export: String,
    },
    ExportPage {
        export: String,
        offset: u64,
    },
    /// Drop a download's or upload's file (done, or given up).
    End {
        name: String,
    },
    ImportStart {
        size: u64,
        import: String,
    },
    ImportPage {
        import: String,
        offset: u64,
        data: String,
    },
    /// The last page was sent: load it.
    ImportEnd {
        import: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImagesRequest {
    pub id: u64,
    pub at: i64,
    pub act: ImageAct,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchHit {
    pub name: String,
    pub description: String,
    pub stars: u64,
    pub official: bool,
}

/// Answers other than plain words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImagesDone {
    Found(Vec<SearchHit>),
    Export { size: u64 },
    Page { data: String, last: bool },
}

/// An image reference: `nginx:1.27`, `ghcr.io/o/app@sha256:…`.
pub fn reference_ok(text: &str) -> bool {
    text.len() <= 255 && crate::stacks::powers::image_ok(text) && !text.starts_with("docker://")
}

/// A move's name: 32 lower-case hex characters.
pub fn move_ok(name: &str) -> bool {
    name.len() == 32
        && name
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// What's wrong with the request, if anything (checked at both ends).
pub fn problem(act: &ImageAct) -> Option<&'static str> {
    match act {
        ImageAct::Pull { image } => (!reference_ok(image)).then_some("that isn't an image's name"),
        ImageAct::ExportStart { image, export } => {
            if !reference_ok(image) {
                Some("that isn't an image's name")
            } else {
                (!move_ok(export)).then_some("that isn't a download")
            }
        }
        ImageAct::Tag { source, target } => {
            (!reference_ok(source) || !reference_ok(target) || target.contains('@'))
                .then_some("write the new name like registry/name:tag")
        }
        ImageAct::Commit {
            container,
            image,
            comment,
        } => {
            if !crate::terminal::container_ok(container) {
                Some("that isn't a container's name")
            } else if !reference_ok(image) || image.contains('@') {
                Some("write the image's name like name:tag")
            } else if comment.len() > MAX_TEXT || comment.chars().any(char::is_control) {
                Some("the note is one plain line")
            } else {
                None
            }
        }
        ImageAct::Search { term } => {
            (term.trim().is_empty() || term.len() > 100 || term.chars().any(char::is_control))
                .then_some("say what to search for")
        }
        ImageAct::ExportPage { export, .. } => {
            (!move_ok(export)).then_some("that isn't a download")
        }
        ImageAct::End { name } => (!move_ok(name)).then_some("that isn't a download or upload"),
        ImageAct::ImportStart { size, import } => {
            if *size == 0 || *size > MAX_IMPORT_BYTES {
                Some("that file is empty or too big")
            } else {
                (!move_ok(import)).then_some("that isn't an upload")
            }
        }
        ImageAct::ImportPage { import, data, .. } => (!move_ok(import)
            || data.len() > PAGE_BYTES.div_ceil(3) * 4)
            .then_some("that isn't an upload"),
        ImageAct::ImportEnd { import } => (!move_ok(import)).then_some("that isn't an upload"),
    }
}

/// Search hits cut to size, at both ends.
pub fn clean_hits(hits: &[SearchHit]) -> Vec<SearchHit> {
    let short = |text: &str| -> String {
        text.chars()
            .filter(|c| !c.is_control())
            .take(MAX_TEXT)
            .collect()
    };
    hits.iter()
        .take(MAX_SEARCH)
        .filter(|hit| reference_ok(&hit.name))
        .map(|hit| SearchHit {
            name: short(&hit.name),
            description: short(&hit.description),
            stars: hit.stars,
            official: hit.official,
        })
        .collect()
}

/// A file name for the browser: the image's name, plain.
pub fn file_name(image: &str) -> String {
    let plain: String = image
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .take(100)
        .collect();
    format!("{plain}.tar")
}

/// The download's `Content-Disposition`: an attachment with a plain name.
pub fn content_disposition(image: &str) -> String {
    format!("attachment; filename=\"{}\"", file_name(image))
}

#[cfg(test)]
#[path = "images_tests.rs"]
mod tests;

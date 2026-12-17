//! The Glitter scene (step 26): see `themes/glitter/` and the mockup
//! an unpublished planning note.
//!
//! Pacifico (script) is only for the site name and the big headings; Nunito,
//! already bundled for the owner's font list, is the body face. Its files are
//! reused here rather than added a second time.

use crate::theme::scene::{Scene, SceneFont};

pub const FONTS: &[SceneFont] = &[
    SceneFont {
        family: "Bottleship Pacifico",
        file: "pacifico-regular.woff2",
        weight: 400,
        bytes: include_bytes!("../../../static/fonts/pacifico-regular.woff2"),
    },
    SceneFont {
        family: "Bottleship nunito",
        file: "nunito-regular.woff2",
        weight: 400,
        bytes: include_bytes!("../../../static/fonts/nunito-regular.woff2"),
    },
    SceneFont {
        family: "Bottleship nunito",
        file: "nunito-bold.woff2",
        weight: 700,
        bytes: include_bytes!("../../../static/fonts/nunito-bold.woff2"),
    },
];

/// A picture from `themes/glitter/art/`, by file name.
macro_rules! art {
    ($file:literal) => {
        (
            $file,
            include_bytes!(concat!("../../../themes/glitter/art/", $file)),
        )
    };
}

pub const ART: &[(&str, &[u8])] = &[
    art!("glitter-1-flash-a.svg"),
    art!("glitter-1-flash-b.svg"),
    art!("glitter-1-flash-c.svg"),
    art!("glitter-1-sparkle.svg"),
    art!("glitter-1-specks.svg"),
    art!("glitter-3-ball.svg"),
    art!("glitter-3-wing.svg"),
    art!("glitter-3-swarm-a.svg"),
    art!("glitter-3-swarm-b.svg"),
    art!("glitter-3-swarm-c.svg"),
    art!("glitter-3-swarm-d.svg"),
    art!("glitter-4-bar-a.svg"),
    art!("glitter-4-bar-b.svg"),
    // The unicorn's frames, one WebP sheet (#478): see the scene's CSS.
    art!("glitter-3-unicorn.webp"),
];

pub const SCENE: Scene = Scene {
    theme: "glitter",
    css: include_str!("../../../themes/glitter/scene.css"),
    art: ART,
    fonts: FONTS,
    display: "\"Bottleship Pacifico\", cursive",
    body: "\"Bottleship nunito\"",
    sets: include_str!("../../../themes/glitter/sets.json"),
};

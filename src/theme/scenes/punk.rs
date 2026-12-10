//! The Punk scene (step 26): see `themes/punk/` and the mockup
//! an unpublished planning note.
//!
//! The scene is CSS on the layers; the pictures are only what CSS can't
//! draw: the photocopy grain, the scribble under the tagline (a mask, so it
//! takes the set's ink) and the safety pin.

use crate::theme::scene::{Scene, SceneFont};

pub const FONTS: &[SceneFont] = &[
    SceneFont {
        family: "Bottleship Anton",
        file: "anton-regular.woff2",
        weight: 400,
        bytes: include_bytes!("../../../static/fonts/anton-regular.woff2"),
    },
    SceneFont {
        family: "Bottleship Archivo",
        file: "archivo-regular.woff2",
        weight: 400,
        bytes: include_bytes!("../../../static/fonts/archivo-regular.woff2"),
    },
    SceneFont {
        family: "Bottleship Archivo",
        file: "archivo-bold.woff2",
        weight: 700,
        bytes: include_bytes!("../../../static/fonts/archivo-bold.woff2"),
    },
    // Stardos Stencil, renamed inside the file because its licence reserves
    // the name for unmodified copies (a subset is a modified copy).
    SceneFont {
        family: "Bottleship Stencil",
        file: "stencil-bold.woff2",
        weight: 700,
        bytes: include_bytes!("../../../static/fonts/stencil-bold.woff2"),
    },
    SceneFont {
        family: "Bottleship Special Elite",
        file: "special-elite-regular.woff2",
        weight: 400,
        bytes: include_bytes!("../../../static/fonts/special-elite-regular.woff2"),
    },
    SceneFont {
        family: "Bottleship Permanent Marker",
        file: "permanent-marker-regular.woff2",
        weight: 400,
        bytes: include_bytes!("../../../static/fonts/permanent-marker-regular.woff2"),
    },
];

pub const SCENE: Scene = Scene {
    theme: "punk",
    css: include_str!("../../../themes/punk/scene.css"),
    art: &[
        (
            "punk-1-grain.svg",
            include_bytes!("../../../themes/punk/art/punk-1-grain.svg"),
        ),
        (
            "punk-2-scribble.svg",
            include_bytes!("../../../themes/punk/art/punk-2-scribble.svg"),
        ),
        (
            "punk-3-pin.svg",
            include_bytes!("../../../themes/punk/art/punk-3-pin.svg"),
        ),
        (
            "punk-4-anarchy.svg",
            include_bytes!("../../../themes/punk/art/punk-4-anarchy.svg"),
        ),
        (
            "punk-4-stencil.svg",
            include_bytes!("../../../themes/punk/art/punk-4-stencil.svg"),
        ),
        (
            "punk-5-tape.svg",
            include_bytes!("../../../themes/punk/art/punk-5-tape.svg"),
        ),
        (
            "punk-6-pins.svg",
            include_bytes!("../../../themes/punk/art/punk-6-pins.svg"),
        ),
        (
            "punk-7-toner.svg",
            include_bytes!("../../../themes/punk/art/punk-7-toner.svg"),
        ),
        (
            "punk-8-wall.svg",
            include_bytes!("../../../themes/punk/art/punk-8-wall.svg"),
        ),
    ],
    fonts: FONTS,
    display: "\"Bottleship Anton\"",
    body: "\"Bottleship Archivo\"",
    sets: include_str!("../../../themes/punk/sets.json"),
};

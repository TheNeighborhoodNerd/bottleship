//! The Pirate scene (step 26): see `themes/pirate/` and the mockup
//! an unpublished planning note.
//!
//! Decided by Claude, 2026-11-21, because Pirata One's licence reserves its
//! name for unchanged copies: the cut-down copy is renamed "Bottleship
//! Corsair" inside the file and here (see `themes/pirate/FONTS.md`).

use crate::theme::scene::{Scene, SceneFont};

pub const FONTS: &[SceneFont] = &[
    SceneFont {
        family: "Bottleship Corsair",
        file: "corsair-regular.woff2",
        weight: 400,
        bytes: include_bytes!("../../../static/fonts/corsair-regular.woff2"),
    },
    SceneFont {
        family: "Bottleship Alegreya",
        file: "alegreya-regular.woff2",
        weight: 400,
        bytes: include_bytes!("../../../static/fonts/alegreya-regular.woff2"),
    },
    SceneFont {
        family: "Bottleship Alegreya",
        file: "alegreya-bold.woff2",
        weight: 700,
        bytes: include_bytes!("../../../static/fonts/alegreya-bold.woff2"),
    },
    SceneFont {
        family: "Bottleship IM Fell",
        file: "im-fell-english-sc-regular.woff2",
        weight: 400,
        bytes: include_bytes!("../../../static/fonts/im-fell-english-sc-regular.woff2"),
    },
];

const ART: &[(&str, &[u8])] = &[
    (
        "pirate-1-foam.svg",
        include_bytes!("../../../themes/pirate/art/pirate-1-foam.svg"),
    ),
    (
        "pirate-1-hull.svg",
        include_bytes!("../../../themes/pirate/art/pirate-1-hull.svg"),
    ),
    (
        "pirate-1-rhumbs.svg",
        include_bytes!("../../../themes/pirate/art/pirate-1-rhumbs.svg"),
    ),
    (
        "pirate-1-rose-brass.svg",
        include_bytes!("../../../themes/pirate/art/pirate-1-rose-brass.svg"),
    ),
    (
        "pirate-1-rose-points.svg",
        include_bytes!("../../../themes/pirate/art/pirate-1-rose-points.svg"),
    ),
    (
        "pirate-1-sails.svg",
        include_bytes!("../../../themes/pirate/art/pirate-1-sails.svg"),
    ),
    (
        "pirate-1-wave-far.svg",
        include_bytes!("../../../themes/pirate/art/pirate-1-wave-far.svg"),
    ),
    (
        "pirate-1-wave-mid.svg",
        include_bytes!("../../../themes/pirate/art/pirate-1-wave-mid.svg"),
    ),
    (
        "pirate-1-wave-near.svg",
        include_bytes!("../../../themes/pirate/art/pirate-1-wave-near.svg"),
    ),
];

pub const SCENE: Scene = Scene {
    theme: "pirate",
    css: include_str!("../../../themes/pirate/scene.css"),
    art: ART,
    fonts: FONTS,
    display: "\"Bottleship Corsair\", Georgia, serif",
    body: "\"Bottleship Alegreya\", Georgia, serif",
    sets: include_str!("../../../themes/pirate/sets.json"),
};

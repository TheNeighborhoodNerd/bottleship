//! The Pirate scene (step 26): see `themes/pirate/` and the mockup
//! an unpublished planning note.
//!
//! Decided by Claude, 2026-11-21, because Pirata One's licence reserves its
//! name for unchanged copies: the cut-down copy is renamed "Bottleship
//! Corsair" inside the file and here (see `themes/pirate/FONTS.md`).
//!
//! #478 ( 2026-12-04): the scene starts over as a pirate ship under the
//! moon, drawn by `scripts/pirate_scene.py`; headings move to a swash script,
//! Berkshire Swash, renamed "Bottleship Swash" for the same reason (its
//! licence reserves its name too).

use crate::theme::scene::{Scene, SceneFont};

pub const FONTS: &[SceneFont] = &[
    SceneFont {
        family: "Bottleship Swash",
        file: "swash-regular.woff2",
        weight: 400,
        bytes: include_bytes!("../../../static/fonts/swash-regular.woff2"),
    },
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
        "pirate-1-rose-brass.svg",
        include_bytes!("../../../themes/pirate/art/pirate-1-rose-brass.svg"),
    ),
    (
        "pirate-1-rose-points.svg",
        include_bytes!("../../../themes/pirate/art/pirate-1-rose-points.svg"),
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
    (
        "pirate-2-cloud.svg",
        include_bytes!("../../../themes/pirate/art/pirate-2-cloud.svg"),
    ),
    (
        "pirate-2-clouds.svg",
        include_bytes!("../../../themes/pirate/art/pirate-2-clouds.svg"),
    ),
    (
        "pirate-2-coin.svg",
        include_bytes!("../../../themes/pirate/art/pirate-2-coin.svg"),
    ),
    (
        "pirate-2-cutlass.svg",
        include_bytes!("../../../themes/pirate/art/pirate-2-cutlass.svg"),
    ),
    (
        "pirate-2-fog.svg",
        include_bytes!("../../../themes/pirate/art/pirate-2-fog.svg"),
    ),
    (
        "pirate-2-planks.svg",
        include_bytes!("../../../themes/pirate/art/pirate-2-planks.svg"),
    ),
    (
        "pirate-2-route.svg",
        include_bytes!("../../../themes/pirate/art/pirate-2-route.svg"),
    ),
    (
        "pirate-2-stars.svg",
        include_bytes!("../../../themes/pirate/art/pirate-2-stars.svg"),
    ),
    (
        "pirate-2-x.svg",
        include_bytes!("../../../themes/pirate/art/pirate-2-x.svg"),
    ),
    (
        "pirate-3-cabin.svg",
        include_bytes!("../../../themes/pirate/art/pirate-3-cabin.svg"),
    ),
    (
        "pirate-3-chart.svg",
        include_bytes!("../../../themes/pirate/art/pirate-3-chart.svg"),
    ),
    (
        "pirate-3-grain.svg",
        include_bytes!("../../../themes/pirate/art/pirate-3-grain.svg"),
    ),
    (
        "pirate-3-paper.svg",
        include_bytes!("../../../themes/pirate/art/pirate-3-paper.svg"),
    ),
    (
        "pirate-4-flag.svg",
        include_bytes!("../../../themes/pirate/art/pirate-4-flag.svg"),
    ),
    (
        "pirate-4-ship.svg",
        include_bytes!("../../../themes/pirate/art/pirate-4-ship.svg"),
    ),
    (
        "pirate-4-skull.svg",
        include_bytes!("../../../themes/pirate/art/pirate-4-skull.svg"),
    ),
];

pub const SCENE: Scene = Scene {
    theme: "pirate",
    css: include_str!("../../../themes/pirate/scene.css"),
    art: ART,
    fonts: FONTS,
    display: "\"Bottleship Swash\", Georgia, serif",
    body: "\"Bottleship Alegreya\", Georgia, serif",
    sets: include_str!("../../../themes/pirate/sets.json"),
};

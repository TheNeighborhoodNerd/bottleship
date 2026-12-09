//! The Pride scene (step 26): see `themes/pride/` and the mockup
//! an unpublished planning note.
//!
//! Two moods, picked by the colour set: the day parade sets (light) draw a
//! pastel rainbow sky, a big outlined rainbow, flag bunting, heart balloons,
//! confetti and a street parade; the night club sets (dark) draw a club with
//! beams, lasers, mirror balls, a dance floor and a crowd. The dancers are
//! drawn in two poses each and the CSS flips between them.

use crate::theme::scene::{Scene, SceneFont};

pub const FONTS: &[SceneFont] = &[
    SceneFont {
        family: "Bottleship Bungee",
        file: "bungee-400.woff2",
        weight: 400,
        bytes: include_bytes!("../../../static/fonts/bungee-400.woff2"),
    },
    SceneFont {
        family: "Bottleship Rubik",
        file: "rubik-400.woff2",
        weight: 400,
        bytes: include_bytes!("../../../static/fonts/rubik-400.woff2"),
    },
    SceneFont {
        family: "Bottleship Rubik",
        file: "rubik-700.woff2",
        weight: 700,
        bytes: include_bytes!("../../../static/fonts/rubik-700.woff2"),
    },
];

const ART: &[(&str, &[u8])] = &[
    (
        "pride-1-ball-flash.svg",
        include_bytes!("../../../themes/pride/art/pride-1-ball-flash.svg"),
    ),
    (
        "pride-1-balloon-lines.svg",
        include_bytes!("../../../themes/pride/art/pride-1-balloon-lines.svg"),
    ),
    (
        "pride-1-balloons.svg",
        include_bytes!("../../../themes/pride/art/pride-1-balloons.svg"),
    ),
    (
        "pride-1-balls.svg",
        include_bytes!("../../../themes/pride/art/pride-1-balls.svg"),
    ),
    (
        "pride-1-bunting.svg",
        include_bytes!("../../../themes/pride/art/pride-1-bunting.svg"),
    ),
    (
        "pride-1-cloud.svg",
        include_bytes!("../../../themes/pride/art/pride-1-cloud.svg"),
    ),
    (
        "pride-1-confetti.svg",
        include_bytes!("../../../themes/pride/art/pride-1-confetti.svg"),
    ),
    (
        "pride-1-crowd-a.svg",
        include_bytes!("../../../themes/pride/art/pride-1-crowd-a.svg"),
    ),
    (
        "pride-1-crowd-b.svg",
        include_bytes!("../../../themes/pride/art/pride-1-crowd-b.svg"),
    ),
    (
        "pride-1-deck.svg",
        include_bytes!("../../../themes/pride/art/pride-1-deck.svg"),
    ),
    (
        "pride-1-dj-a.svg",
        include_bytes!("../../../themes/pride/art/pride-1-dj-a.svg"),
    ),
    (
        "pride-1-dj-b.svg",
        include_bytes!("../../../themes/pride/art/pride-1-dj-b.svg"),
    ),
    (
        "pride-1-heart.svg",
        include_bytes!("../../../themes/pride/art/pride-1-heart.svg"),
    ),
    (
        "pride-1-lasers.svg",
        include_bytes!("../../../themes/pride/art/pride-1-lasers.svg"),
    ),
    (
        "pride-1-parade-a.svg",
        include_bytes!("../../../themes/pride/art/pride-1-parade-a.svg"),
    ),
    (
        "pride-1-parade-b.svg",
        include_bytes!("../../../themes/pride/art/pride-1-parade-b.svg"),
    ),
    (
        "pride-1-sparkles.svg",
        include_bytes!("../../../themes/pride/art/pride-1-sparkles.svg"),
    ),
    (
        "pride-1-streamers.svg",
        include_bytes!("../../../themes/pride/art/pride-1-streamers.svg"),
    ),
    (
        "pride-1-town.svg",
        include_bytes!("../../../themes/pride/art/pride-1-town.svg"),
    ),
    (
        "pride-1-truss.svg",
        include_bytes!("../../../themes/pride/art/pride-1-truss.svg"),
    ),
];

pub const SCENE: Scene = Scene {
    theme: "pride",
    css: include_str!("../../../themes/pride/scene.css"),
    art: ART,
    fonts: FONTS,
    display: "\"Bottleship Bungee\"",
    body: "\"Bottleship Rubik\"",
    sets: include_str!("../../../themes/pride/sets.json"),
};

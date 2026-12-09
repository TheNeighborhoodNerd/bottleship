//! The Cyberpunk scene (step 26): see `themes/cyberpunk/` and the mockup
//! an unpublished planning note.
//!
//! The Neighborhood Nerd's Night look: a circuit board (drawn by
//! `scripts/cyber_board.py`, #260) under violet glows, two traces with light running along them, scanlines, stepped pixel
//! corners and one magenta spark. Michroma for headings and the site name,
//! Exo 2 for the rest, JetBrains Mono for labels and code.

use crate::theme::scene::{Scene, SceneFont};

pub const FONTS: &[SceneFont] = &[
    SceneFont {
        family: "Bottleship Michroma",
        file: "michroma-regular.woff2",
        weight: 400,
        bytes: include_bytes!("../../../static/fonts/michroma-regular.woff2"),
    },
    SceneFont {
        family: "Bottleship Exo 2",
        file: "exo2-regular.woff2",
        weight: 400,
        bytes: include_bytes!("../../../static/fonts/exo2-regular.woff2"),
    },
    SceneFont {
        family: "Bottleship Exo 2",
        file: "exo2-bold.woff2",
        weight: 700,
        bytes: include_bytes!("../../../static/fonts/exo2-bold.woff2"),
    },
    SceneFont {
        family: "Bottleship JetBrains Mono",
        file: "jetbrains-mono-regular.woff2",
        weight: 400,
        bytes: include_bytes!("../../../static/fonts/jetbrains-mono-regular.woff2"),
    },
];

pub const SCENE: Scene = Scene {
    theme: "cyberpunk",
    css: include_str!("../../../themes/cyberpunk/scene.css"),
    art: &[
        (
            "cyberpunk-1-traces.svg",
            include_bytes!("../../../themes/cyberpunk/art/cyberpunk-1-traces.svg"),
        ),
        (
            "cyberpunk-1-parts.svg",
            include_bytes!("../../../themes/cyberpunk/art/cyberpunk-1-parts.svg"),
        ),
        (
            "cyberpunk-2-trace-a.svg",
            include_bytes!("../../../themes/cyberpunk/art/cyberpunk-2-trace-a.svg"),
        ),
        (
            "cyberpunk-3-trace-b.svg",
            include_bytes!("../../../themes/cyberpunk/art/cyberpunk-3-trace-b.svg"),
        ),
        (
            "cyberpunk-4-pixel-border.svg",
            include_bytes!("../../../themes/cyberpunk/art/cyberpunk-4-pixel-border.svg"),
        ),
    ],
    fonts: FONTS,
    display: "\"Bottleship Michroma\", \"Bottleship Exo 2\"",
    body: "\"Bottleship Exo 2\"",
    sets: include_str!("../../../themes/cyberpunk/sets.json"),
};

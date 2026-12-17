//! The Gothic scene (step 26): see `themes/gothic/` and the mockup
//! an unpublished planning note.
//!
//! Decided by Claude, 2026-11-21, because the mockup sets its body text in
//! Cormorant Garamond at 500 (the 400 cut is too thin on the dark page) and
//! its capitals in Cinzel at 600: those are the weights bundled, with 700 for
//! bold. A page asking for 400 gets the 500 face (the browser's own rule).
//!
//! Every edge is torn cloth (#260, #267): the `gothic-2` strips, drawn by
//! `scripts/gothic_cloth.py`. The backdrop (0.0.4) is the owner's own painting of a
//! moonlit woodland in two layers, with fog and eyes drawn by `scripts/gothic_woods.py`;
//! the bats' wingbeat is `scripts/gothic_bats.py`, and the moon's phases
//! `scripts/gothic_moon.py`.

use crate::theme::scene::{Scene, SceneFont};

pub const FONTS: &[SceneFont] = &[
    SceneFont {
        family: "Bottleship Grenze Gotisch",
        file: "grenze-gotisch-bold.woff2",
        weight: 700,
        bytes: include_bytes!("../../../static/fonts/grenze-gotisch-bold.woff2"),
    },
    SceneFont {
        family: "Bottleship Cormorant Garamond",
        file: "cormorant-garamond-medium.woff2",
        weight: 500,
        bytes: include_bytes!("../../../static/fonts/cormorant-garamond-medium.woff2"),
    },
    SceneFont {
        family: "Bottleship Cormorant Garamond",
        file: "cormorant-garamond-bold.woff2",
        weight: 700,
        bytes: include_bytes!("../../../static/fonts/cormorant-garamond-bold.woff2"),
    },
    SceneFont {
        family: "Bottleship Cinzel",
        file: "cinzel-semibold.woff2",
        weight: 600,
        bytes: include_bytes!("../../../static/fonts/cinzel-semibold.woff2"),
    },
];

pub const SCENE: Scene = Scene {
    theme: "gothic",
    css: include_str!("../../../themes/gothic/scene.css"),
    art: &[
        (
            "gothic-1-crest.svg",
            include_bytes!("../../../themes/gothic/art/gothic-1-crest.svg"),
        ),
        (
            "gothic-1-underline.svg",
            include_bytes!("../../../themes/gothic/art/gothic-1-underline.svg"),
        ),
        (
            "gothic-2-hem.svg",
            include_bytes!("../../../themes/gothic/art/gothic-2-hem.svg"),
        ),
        (
            "gothic-2-left.svg",
            include_bytes!("../../../themes/gothic/art/gothic-2-left.svg"),
        ),
        (
            "gothic-2-right.svg",
            include_bytes!("../../../themes/gothic/art/gothic-2-right.svg"),
        ),
        (
            "gothic-2-top.svg",
            include_bytes!("../../../themes/gothic/art/gothic-2-top.svg"),
        ),
        (
            "gothic-2-gap-hem.svg",
            include_bytes!("../../../themes/gothic/art/gothic-2-gap-hem.svg"),
        ),
        (
            "gothic-2-gap-left.svg",
            include_bytes!("../../../themes/gothic/art/gothic-2-gap-left.svg"),
        ),
        (
            "gothic-2-gap-right.svg",
            include_bytes!("../../../themes/gothic/art/gothic-2-gap-right.svg"),
        ),
        (
            "gothic-2-gap-top.svg",
            include_bytes!("../../../themes/gothic/art/gothic-2-gap-top.svg"),
        ),
        (
            "gothic-2-nick-foot.svg",
            include_bytes!("../../../themes/gothic/art/gothic-2-nick-foot.svg"),
        ),
        (
            "gothic-2-nick-left.svg",
            include_bytes!("../../../themes/gothic/art/gothic-2-nick-left.svg"),
        ),
        (
            "gothic-2-nick-right.svg",
            include_bytes!("../../../themes/gothic/art/gothic-2-nick-right.svg"),
        ),
        (
            "gothic-2-nick-top.svg",
            include_bytes!("../../../themes/gothic/art/gothic-2-nick-top.svg"),
        ),
        (
            "gothic-4-phases.svg",
            include_bytes!("../../../themes/gothic/art/gothic-4-phases.svg"),
        ),
        (
            "gothic-6-forest.webp",
            include_bytes!("../../../themes/gothic/art/gothic-6-forest.webp"),
        ),
        (
            "gothic-6-trees-left.webp",
            include_bytes!("../../../themes/gothic/art/gothic-6-trees-left.webp"),
        ),
        (
            "gothic-6-trees-right.webp",
            include_bytes!("../../../themes/gothic/art/gothic-6-trees-right.webp"),
        ),
        (
            "gothic-5-fog-a.svg",
            include_bytes!("../../../themes/gothic/art/gothic-5-fog-a.svg"),
        ),
        (
            "gothic-5-fog-b.svg",
            include_bytes!("../../../themes/gothic/art/gothic-5-fog-b.svg"),
        ),
        (
            "gothic-5-fog-c.svg",
            include_bytes!("../../../themes/gothic/art/gothic-5-fog-c.svg"),
        ),
        (
            "gothic-5-eyes.svg",
            include_bytes!("../../../themes/gothic/art/gothic-5-eyes.svg"),
        ),
        (
            "gothic-2-bat.svg",
            include_bytes!("../../../themes/gothic/art/gothic-2-bat.svg"),
        ),
        (
            "gothic-2-hanging.svg",
            include_bytes!("../../../themes/gothic/art/gothic-2-hanging.svg"),
        ),
        (
            "gothic-3-colony-a.svg",
            include_bytes!("../../../themes/gothic/art/gothic-3-colony-a.svg"),
        ),
        (
            "gothic-3-colony-b.svg",
            include_bytes!("../../../themes/gothic/art/gothic-3-colony-b.svg"),
        ),
    ],
    fonts: FONTS,
    display: "\"Bottleship Grenze Gotisch\"",
    body: "\"Bottleship Cormorant Garamond\", Georgia",
    sets: include_str!("../../../themes/gothic/sets.json"),
};

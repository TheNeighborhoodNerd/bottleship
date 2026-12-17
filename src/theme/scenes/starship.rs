//! The Starship scene: see `themes/starship/`. A frame drawn in CSS, so it
//! has no pictures. Its one font, Antonio (SIL Open Font License, copy beside
//! it in `static/fonts/antonio-OFL.txt`), is for titles, the menu and
//! buttons; ordinary text uses the theme's own readable font.

use crate::theme::scene::{Scene, SceneFont};

pub const FONTS: &[SceneFont] = &[
    SceneFont {
        family: "Bottleship Antonio",
        file: "antonio-regular.woff2",
        weight: 400,
        bytes: include_bytes!("../../../static/fonts/antonio-regular.woff2"),
    },
    SceneFont {
        family: "Bottleship Antonio",
        file: "antonio-bold.woff2",
        weight: 700,
        bytes: include_bytes!("../../../static/fonts/antonio-bold.woff2"),
    },
];

const ART: &[(&str, &[u8])] = &[];

pub const SCENE: Scene = Scene {
    theme: "starship",
    css: include_str!("../../../themes/starship/scene.css"),
    art: ART,
    fonts: FONTS,
    display: "\"Bottleship Antonio\", \"Bottleship atkinson\"",
    body: "\"Bottleship atkinson\"",
    sets: include_str!("../../../themes/starship/sets.json"),
};

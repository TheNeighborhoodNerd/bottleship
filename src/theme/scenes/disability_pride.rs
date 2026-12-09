//! The Disability Pride scene (#257): see `themes/disability-pride/`. It stands still for
//! everyone, and uses the bundled Atkinson Hyperlegible typeface (the theme's
//! own `font`), so it brings no fonts of its own.

use crate::theme::scene::Scene;

const ART: &[(&str, &[u8])] = &[];

pub const SCENE: Scene = Scene {
    theme: "disability-pride",
    css: include_str!("../../../themes/disability-pride/scene.css"),
    art: ART,
    fonts: &[],
    display: "\"Bottleship atkinson\"",
    body: "\"Bottleship atkinson\"",
    sets: include_str!("../../../themes/disability-pride/sets.json"),
};

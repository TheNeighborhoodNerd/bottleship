//! The Autistic Pride scene (#257): see `themes/autistic-pride/`. It stands still for
//! everyone, and uses the bundled Atkinson Hyperlegible typeface (the theme's
//! own `font`), so it brings no fonts of its own.

use crate::theme::scene::Scene;

const ART: &[(&str, &[u8])] = &[(
    "autistic-1-infinity.svg",
    include_bytes!("../../../themes/autistic-pride/art/autistic-1-infinity.svg"),
)];

pub const SCENE: Scene = Scene {
    theme: "autistic-pride",
    css: include_str!("../../../themes/autistic-pride/scene.css"),
    art: ART,
    fonts: &[],
    display: "\"Bottleship atkinson\"",
    body: "\"Bottleship atkinson\"",
    sets: include_str!("../../../themes/autistic-pride/sets.json"),
};

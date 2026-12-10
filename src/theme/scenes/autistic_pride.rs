//! The Autistic Pride scene (#257, redrawn for #478): see
//! `themes/autistic-pride/`. A quiet room at night where only the lamp's
//! light moves, slowly (and not at all with less motion). It uses the bundled Atkinson Hyperlegible typeface (the theme's
//! own `font`), so it brings no fonts of its own.

use crate::theme::scene::Scene;

/// A picture from `themes/autistic-pride/art/`, by file name.
macro_rules! art {
    ($file:literal) => {
        (
            $file,
            include_bytes!(concat!("../../../themes/autistic-pride/art/", $file)),
        )
    };
}

const ART: &[(&str, &[u8])] = &[
    art!("autistic-1-infinity.svg"),
    art!("autistic-2-wood.svg"),
    art!("autistic-2-blanket.svg"),
    art!("autistic-2-cat.svg"),
    art!("autistic-2-plants.svg"),
    art!("autistic-2-things.svg"),
    art!("autistic-2-shelf.svg"),
    art!("autistic-2-shade.svg"),
];

pub const SCENE: Scene = Scene {
    theme: "autistic-pride",
    css: include_str!("../../../themes/autistic-pride/scene.css"),
    art: ART,
    fonts: &[],
    display: "\"Bottleship atkinson\"",
    body: "\"Bottleship atkinson\"",
    sets: include_str!("../../../themes/autistic-pride/sets.json"),
};

//! The Visitor map's map (GeoMetrikks part 3; plan:
//! an unpublished planning note): countries shaded by how
//! many visits came from them, drawn by the server as SVG.
//!
//! The shapes are Natural Earth's 1:110m countries (public domain), made
//! into `world-map.tsv` by `scripts/world-map.py` ahead of time (projected,
//! simplified), so nothing is worked out per page. Only shapes from that
//! file and two-letter codes it knows are ever drawn; counts are numbers.

use std::collections::HashMap;
use std::sync::LazyLock;

const DATA: &str = include_str!("world-map.tsv");

/// The view box and each country's outline, by its two-letter code.
pub struct World {
    pub view_box: &'static str,
    pub shapes: Vec<(&'static str, &'static str)>,
    index: HashMap<&'static str, usize>,
}

pub static WORLD: LazyLock<World> = LazyLock::new(|| {
    let mut view_box = "0 0 1000 500";
    let mut shapes = Vec::new();
    for line in DATA.lines().filter(|line| !line.starts_with('#')) {
        let Some((key, value)) = line.split_once('\t') else {
            continue;
        };
        if key == "viewbox" {
            view_box = value;
        } else if key.len() == 2 && key.bytes().all(|b| b.is_ascii_uppercase()) {
            shapes.push((key, value));
        }
    }
    let index = shapes
        .iter()
        .enumerate()
        .map(|(at, (code, _))| (*code, at))
        .collect();
    World {
        view_box,
        shapes,
        index,
    }
});

impl World {
    /// Whether the map has a shape for `code`.
    pub fn has(&self, code: &str) -> bool {
        self.index.contains_key(code)
    }
}

/// What a country says on hover: its name and its requests.
pub fn title(name: &str, count: u64) -> String {
    format!("{name}: {count}")
}

/// The shade for `count` out of the busiest country's `most`: 0 for none,
/// then 1 to 5 on a log scale, so a few busy countries don't leave all the
/// others looking empty.
pub fn shade(count: u64, most: u64) -> u8 {
    if count == 0 || most == 0 {
        return 0;
    }
    if most == 1 {
        return 5;
    }
    let ratio = ((count as f64).ln() / (most as f64).ln()).clamp(0.0, 1.0);
    1 + (ratio * 4.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_map_has_the_countries_and_no_antarctica() {
        assert!(WORLD.shapes.len() > 150, "{}", WORLD.shapes.len());
        for code in ["US", "FR", "NO", "XK", "AU", "BR", "JP"] {
            assert!(WORLD.has(code), "{code}");
        }
        assert!(!WORLD.has("AQ"));
        assert!(!WORLD.has("-9"));
        // Only path commands and numbers: nothing else reaches the page.
        for (_, d) in &WORLD.shapes {
            assert!(d.bytes().all(|b| b"Mlz- 0123456789".contains(&b)), "{d}");
        }
        assert!(WORLD.view_box.split(' ').all(|n| n.parse::<i64>().is_ok()));
        // An enclave is drawn after the country around it, so it shows.
        let at = |code: &str| WORLD.index[code];
        assert!(at("LS") > at("ZA"));
    }

    #[test]
    fn shades_grow_on_a_log_scale() {
        assert_eq!(shade(0, 100), 0);
        assert_eq!(shade(100, 100), 5);
        assert_eq!(shade(1, 100), 1);
        assert_eq!(shade(10, 100), 3);
        assert_eq!(shade(1, 1), 5);
        assert_eq!(shade(5, 0), 0);
    }
}

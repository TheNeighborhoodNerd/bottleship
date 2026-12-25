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

/// The same at 1:50m and eight times as wide, for the Map page: a country
/// opened closer still has its coast, and small countries are on it.
const FINE_DATA: &str = include_str!("world-map-fine.tsv");

/// The view box and each country's outline, by its two-letter code.
pub struct World {
    pub view_box: &'static str,
    pub shapes: Vec<(&'static str, &'static str)>,
    /// The world's edge and the lines every 30 degrees: only the finer map
    /// has them.
    pub sea: &'static str,
    pub grid: &'static str,
    index: HashMap<&'static str, usize>,
}

pub static WORLD: LazyLock<World> = LazyLock::new(|| World::read(DATA));
pub static FINE_WORLD: LazyLock<World> = LazyLock::new(|| World::read(FINE_DATA));

impl World {
    fn read(data: &'static str) -> Self {
        let (mut view_box, mut sea, mut grid) = ("0 0 1000 500", "", "");
        let mut shapes = Vec::new();
        for line in data.lines().filter(|line| !line.starts_with('#')) {
            let Some((key, value)) = line.split_once('\t') else {
                continue;
            };
            match key {
                "viewbox" => view_box = value,
                "sea" => sea = value,
                "grid" => grid = value,
                _ if key.len() == 2 && key.bytes().all(|b| b.is_ascii_uppercase()) => {
                    shapes.push((key, value));
                }
                _ => {}
            }
        }
        let index = shapes
            .iter()
            .enumerate()
            .map(|(at, (code, _))| (*code, at))
            .collect();
        Self {
            view_box,
            shapes,
            sea,
            grid,
            index,
        }
    }

    /// Whether the map has a shape for `code`.
    pub fn has(&self, code: &str) -> bool {
        self.index.contains_key(code)
    }

    /// The map's width.
    pub fn width(&self) -> i64 {
        self.view_box
            .split(' ')
            .nth(2)
            .and_then(|n| n.parse().ok())
            .unwrap_or(1000)
    }

    /// Where a country's main land is: the box round its largest piece and
    /// the pieces near it, so France is in Europe and not also in South
    /// America, and Russia does not reach round the date line.
    pub fn place(&self, code: &str) -> Option<Edges> {
        let (_, outline) = self.shapes.get(*self.index.get(code)?)?;
        let pieces: Vec<Edges> = outline
            .split_inclusive('z')
            .filter_map(|piece| Edges::around(&corners(piece)))
            .collect();
        let main = *pieces.iter().max_by_key(|e| e.wide() * e.high())?;
        let (side, up) = (main.wide() / 2, main.high() / 2);
        let near = |e: &&Edges| {
            e.right >= main.left - side
                && e.left <= main.right + side
                && e.bottom >= main.top - up
                && e.top <= main.bottom + up
        };
        Some(pieces.iter().filter(near).fold(main, |all, e| Edges {
            left: all.left.min(e.left),
            top: all.top.min(e.top),
            right: all.right.max(e.right),
            bottom: all.bottom.max(e.bottom),
        }))
    }

    /// A `viewBox` that shows `code` with room around it, in the shape of the
    /// whole map (so the picture keeps its size), or `None` for a country the
    /// map has no shape for.
    pub fn zoomed(&self, code: &str) -> Option<String> {
        let at = self.place(code)?;
        let whole: Vec<i64> = self
            .view_box
            .split(' ')
            .filter_map(|n| n.parse().ok())
            .collect();
        let &[_, _, full_wide, full_high] = whole.as_slice() else {
            return None;
        };
        // As wide as the country or its height needs, and half as much again;
        // never closer than a twelfth of the map, so a small country still has
        // its neighbours around it.
        let wide = at.wide().max(at.high() * full_wide / full_high.max(1));
        let wide = (wide * 3 / 2).clamp(full_wide / 12, full_wide);
        let high = wide * full_high / full_wide.max(1);
        let (x, y) = at.middle();
        Some(format!("{} {} {wide} {high}", x - wide / 2, y - high / 2))
    }
}

/// A box on the map, in its own units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Edges {
    left: i64,
    top: i64,
    right: i64,
    bottom: i64,
}

impl Edges {
    fn around(corners: &[(i64, i64)]) -> Option<Self> {
        Some(Self {
            left: corners.iter().map(|(x, _)| *x).min()?,
            top: corners.iter().map(|(_, y)| *y).min()?,
            right: corners.iter().map(|(x, _)| *x).max()?,
            bottom: corners.iter().map(|(_, y)| *y).max()?,
        })
    }

    pub fn wide(&self) -> i64 {
        self.right - self.left
    }

    pub fn high(&self) -> i64 {
        self.bottom - self.top
    }

    pub fn middle(&self) -> (i64, i64) {
        (
            i64::midpoint(self.left, self.right),
            i64::midpoint(self.top, self.bottom),
        )
    }
}

/// Every corner of an outline (`M`, `l` and `z` only, whole numbers; a test
/// holds the shipped map to that).
fn corners(outline: &str) -> Vec<(i64, i64)> {
    let mut found = Vec::new();
    let mut at = (0_i64, 0_i64);
    for part in outline
        .split_inclusive(['M', 'l', 'z'])
        .collect::<Vec<_>>()
        .windows(2)
    {
        let absolute = part[0].ends_with('M');
        let mut numbers = part[1]
            .trim_end_matches(['M', 'l', 'z'])
            .split_whitespace()
            .filter_map(|n| n.parse::<i64>().ok());
        while let (Some(x), Some(y)) = (numbers.next(), numbers.next()) {
            at = if absolute {
                (x, y)
            } else {
                (at.0 + x, at.1 + y)
            };
            found.push(at);
        }
    }
    found
}

/// Countries with fewer visitors than this say "fewer than 5" on the Map
/// page, never their number: a handful of visits could point at one person.
pub const LEAST_VISITS: i64 = 5;

/// A country's name and what is said of it, when that isn't an exact number.
pub fn title_in_words(name: &str, words: &str) -> String {
    format!("{name}: {words}")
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
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn a_zoom_shows_the_country_and_stays_on_the_shape_of_the_map() {
        assert_eq!(
            corners("M10 20l-2 3l4 -1zM5 5l1 1z"),
            [(10, 20), (8, 23), (12, 22), (5, 5), (6, 6)]
        );
        for code in ["FR", "LU", "US", "RU", "AU"] {
            let shown = WORLD.zoomed(code).unwrap();
            let n: Vec<i64> = shown.split(' ').map(|n| n.parse().unwrap()).collect();
            assert!(n[2] >= 83 && n[2] <= 1000, "{code}: {shown}");
            assert_eq!(n[3], n[2] * 435 / 1000, "{code}: {shown}");
        }
        // France: smaller than the whole map.
        let france = WORLD.zoomed("FR").unwrap();
        assert_ne!(france.split(' ').nth(2), Some("1000"));
        assert_eq!(WORLD.zoomed("ZZ"), None);
    }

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
    fn the_finer_map_has_every_country_of_the_other_and_the_small_ones() {
        for (code, _) in &WORLD.shapes {
            assert!(FINE_WORLD.has(code), "{code}");
        }
        for code in ["SG", "MT", "BH", "LI", "SM", "MC"] {
            assert!(
                FINE_WORLD.has(code) && FINE_WORLD.zoomed(code).is_some(),
                "{code}"
            );
        }
        assert!(!FINE_WORLD.has("AQ"));
        for d in FINE_WORLD
            .shapes
            .iter()
            .map(|(_, d)| *d)
            .chain([FINE_WORLD.sea, FINE_WORLD.grid])
        {
            assert!(!d.is_empty());
            assert!(d.bytes().all(|b| b"Mlz- 0123456789".contains(&b)), "{d}");
        }
        assert_eq!(FINE_WORLD.width(), 8000);
        assert!(WORLD.sea.is_empty() && WORLD.grid.is_empty());
    }

    #[test]
    fn a_country_is_where_its_main_land_is() {
        // The islands past the date line are left out of the United States' box.
        let us = FINE_WORLD.place("US").unwrap();
        assert!(us.wide() < 2100, "{us:?}");
        // France is in Europe, without French Guiana.
        let fr = FINE_WORLD.place("FR").unwrap();
        assert!(fr.wide() < 400 && fr.middle().0 > 3900, "{fr:?}");
        // Both of New Zealand's islands are in its.
        let nz = FINE_WORLD.place("NZ").unwrap();
        assert!(nz.high() > 250, "{nz:?}");
        assert_eq!(FINE_WORLD.place("ZZ"), None);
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

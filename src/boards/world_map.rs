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
    /// Each country's label point (Natural Earth's `LABEL_X`, `LABEL_Y`):
    /// longitude and latitude in degrees. The globe puts its marker there.
    centres: HashMap<&'static str, (f64, f64)>,
}

pub static WORLD: LazyLock<World> = LazyLock::new(|| {
    let mut view_box = "0 0 1000 500";
    let mut shapes = Vec::new();
    let mut centres = HashMap::new();
    for line in DATA.lines().filter(|line| !line.starts_with('#')) {
        let Some((key, value)) = line.split_once('\t') else {
            continue;
        };
        if key == "viewbox" {
            view_box = value;
        } else if key == "centre" {
            // `centre<TAB>CODE lon lat`
            let mut parts = value.split(' ');
            if let (Some(code), Some(lon), Some(lat)) = (parts.next(), parts.next(), parts.next())
                && let (Ok(lon), Ok(lat)) = (lon.parse::<f64>(), lat.parse::<f64>())
            {
                centres.insert(code, (lon, lat));
            }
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
        centres,
    }
});

impl World {
    /// Whether the map has a shape for `code`.
    pub fn has(&self, code: &str) -> bool {
        self.index.contains_key(code)
    }

    /// Where a country's marker goes on the globe: `(longitude, latitude)`
    /// in degrees, for a country the map has.
    pub fn centre(&self, code: &str) -> Option<(f64, f64)> {
        self.centres.get(code).copied()
    }
}

/// Countries with fewer visits than this are left off the globe (the
/// "fewer than 5" rule: a handful of visits could point at one person).
/// They stay in the table, as "fewer than 5".
pub const GLOBE_LEAST_VISITS: i64 = 5;

/// What the globe's script is given for one country.
#[derive(Debug, Clone, PartialEq)]
pub struct GlobePoint {
    pub code: &'static str,
    pub lon: f64,
    pub lat: f64,
    pub visits: i64,
}

/// The countries to plot, busiest first: only those the map has a centre for
/// and with at least [`GLOBE_LEAST_VISITS`] visits. `counts` is most first.
pub fn globe_points(counts: &[(String, i64)]) -> Vec<GlobePoint> {
    counts
        .iter()
        .filter(|(_, visits)| *visits >= GLOBE_LEAST_VISITS)
        .filter_map(|(code, visits)| {
            let (key, _) = WORLD.shapes.iter().find(|(known, _)| known == code)?;
            let (lon, lat) = WORLD.centre(key)?;
            Some(GlobePoint {
                code: key,
                lon,
                lat,
                visits: *visits,
            })
        })
        .collect()
}

/// The data block's text: only two-letter codes and numbers, so nothing in
/// it can end the script element early.
pub fn globe_json(points: &[GlobePoint]) -> String {
    let rows: Vec<String> = points
        .iter()
        .map(|p| {
            format!(
                r#"{{"code":"{}","lat":{:.2},"lon":{:.2},"visits":{}}}"#,
                p.code, p.lat, p.lon, p.visits
            )
        })
        .collect();
    format!(r#"{{"countries":[{}]}}"#, rows.join(","))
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
    fn every_country_has_a_centre_inside_the_world() {
        for (code, _) in &WORLD.shapes {
            let (lon, lat) = WORLD.centre(code).unwrap_or((999.0, 999.0));
            assert!(
                (-180.0..=180.0).contains(&lon) && (-90.0..=90.0).contains(&lat),
                "{code}"
            );
        }
        // Natural Earth's own label point: the United States sits over the middle of it.
        let (lon, lat) = WORLD.centre("US").unwrap();
        assert!(
            (-125.0..-70.0).contains(&lon) && (25.0..50.0).contains(&lat),
            "{lon} {lat}"
        );
        assert_eq!(WORLD.centre("ZZ"), None);
    }

    #[test]
    fn the_globe_leaves_off_countries_with_fewer_than_five_visits() {
        let counts = vec![
            ("US".to_string(), 320),
            ("DE".to_string(), 5),
            ("GB".to_string(), 4),
            ("ZZ".to_string(), 900),
        ];
        let points = globe_points(&counts);
        let codes: Vec<&str> = points.iter().map(|p| p.code).collect();
        assert_eq!(
            codes,
            ["US", "DE"],
            "GB is too few, ZZ is not a country the map has"
        );
        let json = globe_json(&points);
        assert!(json.starts_with(r#"{"countries":[{"code":"US""#), "{json}");
        assert!(!json.contains("GB") && !json.contains('<'));
        assert_eq!(globe_json(&[]), r#"{"countries":[]}"#);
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

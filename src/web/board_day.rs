//! The top of a dashboard in Default: how its apps are, and which of them
//! were down in the last 24 hours, in words.
//!
//! Only the items this visitor sees, and of those only the apps whose light
//! is on, so it says nothing the dashboard itself doesn't.

use maud::{Markup, html};

use crate::boards::faces;
use crate::dashboards::{Tile, TileKind};
use crate::uptime::day::Outage;
use crate::uptime::words;

/// The apps the top speaks of: id and name.
pub fn apps(tiles: &[Tile]) -> Vec<(i64, String)> {
    lit(tiles)
        .map(|tile| (tile.id.get(), tile.title.clone()))
        .collect()
}

fn lit(tiles: &[Tile]) -> impl Iterator<Item = &Tile> {
    tiles
        .iter()
        .filter(|tile| tile.kind == TileKind::App && faces::app_face(&tile.options).show_status)
}

/// Nothing while no app on the dashboard has been checked.
pub fn top(tiles: &[Tile], outages: &[Outage]) -> Markup {
    let up = lit(tiles).filter(|tile| tile.up == Some(true)).count();
    let down: Vec<&str> = lit(tiles)
        .filter(|tile| tile.up == Some(false))
        .map(|tile| tile.title.as_str())
        .collect();
    let unchecked = lit(tiles).filter(|tile| tile.up.is_none()).count();
    if up + down.len() == 0 {
        return Markup::default();
    }
    html! {
        div.day-words {
            p.day-said { (words::day_headline(up, &down, unchecked)) }
            p.day-line { (words::day_line(&in_all(outages))) }
            @if unchecked > 0 {
                p.day-line { (words::day_unchecked(unchecked)) }
            }
        }
    }
}

/// Each app once, with all its time down together, the longest first.
fn in_all(outages: &[Outage]) -> Vec<(String, i64)> {
    let mut all: Vec<(String, i64)> = Vec::new();
    for outage in outages {
        let seconds = outage.to - outage.from;
        match all.iter_mut().find(|(name, _)| *name == outage.name) {
            Some((_, total)) => *total += seconds,
            None => all.push((outage.name.clone(), seconds)),
        }
    }
    all.sort_by_key(|(_, seconds)| std::cmp::Reverse(*seconds));
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_down_twice_is_said_once_with_its_time_together() {
        let down = |name: &str, from: i64, to: i64| Outage {
            name: name.to_string(),
            from,
            to,
            still: false,
        };
        let all = in_all(&[
            down("Sonarr", 0, 60),
            down("Radarr", 10, 190),
            down("Sonarr", 500, 800),
        ]);
        assert_eq!(
            all,
            [("Sonarr".to_string(), 360), ("Radarr".to_string(), 180)]
        );
    }
}

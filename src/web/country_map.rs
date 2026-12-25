//! The Map page's drawing: the world with the countries people came from
//! coloured in, and closer on one of them. Plain SVG from the server, whole
//! without a script; `static/map.js` adds closer, further away and dragging.

use maud::{Markup, html};

use crate::boards::world_map::{FINE_WORLD, shade};

/// One country with something to show.
pub struct Mark<'a> {
    pub code: &'a str,
    pub count: u64,
    /// What it says under the pointer.
    pub said: String,
    /// Where pressing it goes.
    pub link: Option<String>,
}

/// The map. `chosen` is the country opened, if any. With a `label` it is a
/// picture a screen reader names; without one it is left out for them (the
/// page then has the same countries as links in a table).
pub fn drawn(marks: &[Mark<'_>], chosen: Option<&str>, label: Option<&str>) -> Markup {
    let world = &*FINE_WORLD;
    let view = chosen
        .and_then(|code| world.zoomed(code))
        .unwrap_or_else(|| world.view_box.to_string());
    let shown: i64 = view
        .split(' ')
        .nth(2)
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| world.width());
    let most = marks.iter().map(|mark| mark.count).max().unwrap_or(0);
    let class = |mark: &Mark<'_>| {
        if chosen == Some(mark.code) {
            "map-chosen".to_string()
        } else {
            format!("visitor-shade-{}", shade(mark.count, most))
        }
    };
    let linked = |mark: &Mark<'_>, inner: Markup| {
        html! {
            @if let Some(link) = &mark.link { a href=(link) tabindex="-1" { (inner) } } @else { (inner) }
        }
    };
    html! {
        svg.visitor-map.map-page viewBox=(view) data-whole=(world.view_box) role=[label.map(|_| "img")] aria-label=[label] aria-hidden=[label.is_none().then_some("true")] {
            path.map-sea d=(world.sea) {}
            path.map-grid d=(world.grid) {}
            @for (code, outline) in &world.shapes {
                @match marks.iter().find(|mark| mark.code == *code) {
                    Some(mark) => (linked(mark, html! {
                        path class=(class(mark)) d=(outline) { title { (mark.said) } }
                    })),
                    None => path.visitor-shade-0 d=(outline) {},
                }
            }
            // A country too small to see gets a ring, so none is missed.
            @for mark in marks {
                @if let Some(at) = world.place(mark.code).filter(|at| at.wide().max(at.high()) * 70 < world.width()) {
                    (linked(mark, html! {
                        circle class=(format!("map-ring {}", class(mark))) cx=(at.middle().0) cy=(at.middle().1) r=(shown / 130) { title { (mark.said) } }
                    }))
                }
            }
        }
    }
}

/// How a country's number compares with the busiest one's, under its name in
/// the list. The number is beside it, so this is only a picture.
pub fn bar(count: u64, most: u64) -> Markup {
    let wide = (count.min(most) * 100 / most.max(1)).max(2);
    html! {
        svg.map-bar viewBox="0 0 100 4" preserveAspectRatio="none" aria-hidden="true" {
            rect width=(wide) height="4" {}
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn mark<'a>(code: &'a str, count: u64, link: Option<&str>) -> Mark<'a> {
        Mark {
            code,
            count,
            said: format!("{code}: {count}"),
            link: link.map(str::to_string),
        }
    }

    #[test]
    fn both_sides_of_the_world_show_at_once() {
        let marks = [
            mark("US", 9, None),
            mark("AU", 3, None),
            mark("SG", 1, None),
        ];
        let svg = drawn(&marks, None, Some("A map")).into_string();
        for said in ["US: 9", "AU: 3", "SG: 1"] {
            assert!(svg.contains(&format!("<title>{said}</title>")), "{said}");
        }
        assert!(svg.contains(&format!(r#"viewBox="{}""#, FINE_WORLD.view_box)));
        // Singapore is too small to see, so it also has a ring; Australia has none.
        assert_eq!(svg.matches("map-ring").count(), 1);
        assert!(svg.contains(r#"role="img""#) && !svg.contains("aria-hidden"));
        assert!(!svg.contains("<a "));
    }

    #[test]
    fn a_chosen_country_is_closer_and_marked() {
        let marks = [mark("DE", 2, Some("/x?country=DE")), mark("FR", 1, None)];
        let svg = drawn(&marks, Some("DE"), None).into_string();
        assert!(!svg.contains(&format!(r#"viewBox="{}""#, FINE_WORLD.view_box)));
        assert!(svg.contains("map-chosen") && svg.contains(r#"href="/x?country=DE""#));
        assert!(svg.contains(r#"aria-hidden="true""#) && !svg.contains("role="));
        // A country the map doesn't have opens the whole world.
        let svg = drawn(&marks, Some("ZZ"), None).into_string();
        assert!(svg.contains(&format!(r#"viewBox="{}""#, FINE_WORLD.view_box)));
    }

    #[test]
    fn bars_compare_with_the_busiest() {
        assert!(bar(5, 10).into_string().contains(r#"width="50""#));
        assert!(bar(1, 5000).into_string().contains(r#"width="2""#));
        assert!(bar(0, 0).into_string().contains(r#"width="2""#));
    }
}

//! Turns an SVG into a plain PNG (#512). An SVG is a small text file of
//! drawing instructions that can also carry scripts and links, so Bottleship
//! never keeps or serves one: it draws the picture once, here, and keeps only
//! the pixels.
//!
//! The drawing library (resvg) runs no scripts and never uses the network,
//! but by itself it opens files named by `<image>`. That is switched off, and
//! a file that would cost a lot to draw is refused before it is drawn:
//!
//! - at most [`MAX_SVG_BYTES`], [`MOST_NODES`] parts and [`DEEPEST`] levels;
//! - the cost of every `<use>`, mask, clip path and marker is counted with
//!   what it points at, so a few that point at each other can't multiply;
//! - no entities, no patterns (they can ask for a huge picture in memory) and
//!   only the plain filters;
//! - the result is always [`SIDE`] by [`SIDE`].

use std::collections::HashMap;

use resvg::{tiny_skia, usvg};
use roxmltree::{Document, Node, NodeId, ParsingOptions};

/// The biggest SVG read.
const MAX_SVG_BYTES: usize = 256 * 1024;
/// Most parts (elements, texts and comments) in one file.
const MOST_NODES: u32 = 10_000;
/// Deepest nesting, what is pointed at included.
const DEEPEST: usize = 64;
/// The most one file may cost: about the number of shapes drawn.
const MOST_COST: u64 = 5_000;
/// What a dashed line costs on top: it can be cut in very many pieces.
const DASHES_COST: u64 = 50;
/// The PNG is this many pixels each way.
const SIDE: u32 = 128;
/// The filters that are drawn. The others can be slow at any picture size.
const FILTERS: [&str; 9] = [
    "feBlend",
    "feColorMatrix",
    "feComposite",
    "feDropShadow",
    "feFlood",
    "feGaussianBlur",
    "feMerge",
    "feMergeNode",
    "feOffset",
];

/// A PNG of the SVG in `bytes`, with its own shape kept and centred on a
/// clear square. `None` if it isn't an SVG, costs too much to draw, or shows
/// nothing (a file that only wraps another picture, say).
///
/// This is CPU work: call it off the request threads.
pub fn to_png(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.len() > MAX_SVG_BYTES {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let text = text.trim_start_matches('\u{feff}').trim_start();
    // Entities can grow without end, and no icon needs them.
    if !text.starts_with('<') || text.contains("<!ENTITY") {
        return None;
    }
    let options = ParsingOptions {
        allow_dtd: true,
        nodes_limit: MOST_NODES,
        ..ParsingOptions::default()
    };
    let document = Document::parse_with_options(text, options).ok()?;
    if !document.root_element().has_tag_name("svg")
        && !document
            .root_element()
            .has_tag_name(("http://www.w3.org/2000/svg", "svg"))
    {
        return None;
    }
    Costs::of(&document)?;

    let options = usvg::Options {
        // Never another picture: not a file of this machine, not one inside.
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        max_depth: 2 * DEEPEST as u32,
        ..usvg::Options::default()
    };
    let tree = usvg::Tree::from_xmltree(&document, &options).ok()?;
    let side = SIDE as f32;
    let (wide, high) = (tree.size().width(), tree.size().height());
    let scale = (side / wide).min(side / high);
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let place = tiny_skia::Transform::from_scale(scale, scale)
        .post_translate((side - wide * scale) / 2.0, (side - high * scale) / 2.0);
    let mut pixels = tiny_skia::Pixmap::new(SIDE, SIDE)?;
    resvg::render(&tree, place, &mut pixels.as_mut());
    if pixels.pixels().iter().all(|pixel| pixel.alpha() == 0) {
        return None;
    }
    pixels.encode_png().ok()
}

/// The names in `url(#name)` in `text`.
fn pointed_at(text: &str) -> impl Iterator<Item = &str> {
    text.split("url(").skip(1).filter_map(|rest| {
        rest.split(')')
            .next()
            .map(|name| name.trim().trim_matches(['"', '\'']).trim())
            .and_then(|name| name.strip_prefix('#'))
    })
}

/// Whether a `<style>` can be read by looking for `{` and `}` alone, as
/// [`Costs`] does: no comment, no escape, and no bracket inside a quoted
/// text. The drawing library reads those rightly, so a rule hidden behind one
/// would be drawn and not counted.
fn is_plain_style(text: &str) -> bool {
    if text.contains("/*") || text.contains('\\') {
        return false;
    }
    let mut quote = None;
    for letter in text.chars() {
        match (quote, letter) {
            (None, '"' | '\'') => quote = Some(letter),
            (Some(open), _) if open == letter => quote = None,
            (Some(_), '{' | '}') => return false,
            _ => {}
        }
    }
    quote.is_none()
}

/// Whether some of a style's text costs something to draw.
fn is_costly(text: &str) -> bool {
    text.contains("url(") || text.contains("dasharray")
}

/// One rule of a `<style>`: whom it is for, and what its text points at.
struct Rule<'a> {
    selector: &'a str,
    names: Vec<&'a str>,
    dashes: bool,
}

/// What each part of a file costs to draw, with what it points at.
struct Costs<'a, 'input> {
    by_id: HashMap<&'a str, Node<'a, 'input>>,
    rules: Vec<Rule<'a>>,
    /// Cost and height of the parts already counted.
    counted: HashMap<NodeId, (u64, usize)>,
}

impl<'a, 'input> Costs<'a, 'input> {
    /// The whole file's cost, or `None` if it is refused.
    fn of(document: &'a Document<'input>) -> Option<u64> {
        let mut by_id = HashMap::new();
        let mut rules = Vec::new();
        for node in document.descendants().filter(Node::is_element) {
            let tag = node.tag_name().name();
            if tag == "pattern" || (tag.starts_with("fe") && !FILTERS.contains(&tag)) {
                return None;
            }
            // The drawing library takes `xml:id` too, and the last of two
            // parts with one name: what is counted has to be what is drawn.
            for id in node.attributes().filter(|one| one.name() == "id") {
                // A name with a bracket or a quote in it could be read
                // otherwise than [`pointed_at`] does.
                let odd = |c: char| c.is_whitespace() || "()'\"#\\".contains(c);
                if id.namespace().is_some()
                    || id.value().contains(odd)
                    || by_id.insert(id.value(), node).is_some()
                {
                    return None;
                }
            }
            if tag == "style" {
                for text in node.children().filter_map(|child| child.text()) {
                    if !is_plain_style(text) {
                        return None;
                    }
                    for rule in text.split('}') {
                        let (selector, body) = rule.rsplit_once('{').unwrap_or((rule, ""));
                        if is_costly(selector) {
                            return None;
                        }
                        let names: Vec<&str> = pointed_at(body).collect();
                        let dashes = body.contains("dasharray");
                        if dashes || !names.is_empty() {
                            rules.push(Rule {
                                selector,
                                names,
                                dashes,
                            });
                        }
                    }
                }
            }
        }
        let mut costs = Self {
            by_id,
            rules,
            counted: HashMap::new(),
        };
        let (cost, _) = costs.count(document.root_element(), 0)?;
        (cost <= MOST_COST).then_some(cost)
    }

    /// Whether `rule` may be for `node`. Says yes when in doubt.
    fn is_for(rule: &Rule<'_>, node: Node<'_, '_>) -> bool {
        if rule.selector.contains(['*', '[', ':']) {
            return true;
        }
        let mut before = ' ';
        rule.selector
            .split_inclusive(|c: char| !(c.is_alphanumeric() || c == '-' || c == '_'))
            .any(|piece| {
                let word = piece
                    .trim_end_matches(|c: char| !(c.is_alphanumeric() || c == '-' || c == '_'));
                let kind = before;
                before = piece.chars().next_back().unwrap_or(' ');
                match kind {
                    '.' => node
                        .attribute("class")
                        .is_some_and(|all| all.split_whitespace().any(|one| one == word)),
                    '#' => node.attribute("id") == Some(word),
                    _ => node.tag_name().name() == word,
                }
            })
    }

    /// The cost and height of `node`. `None` for a circle, or past a limit.
    fn count(&mut self, node: Node<'a, 'input>, level: usize) -> Option<(u64, usize)> {
        if let Some(had) = self.counted.get(&node.id()) {
            return Some(*had);
        }
        // Also what stops a circle: going round it only gets deeper.
        if level > DEEPEST {
            return None;
        }
        let mut cost: u64 = 1;
        let mut height = 0;
        for child in node.children().filter(Node::is_element) {
            let (more, high) = self.count(child, level + 1)?;
            cost = cost.saturating_add(more);
            height = height.max(high);
        }
        let mut names: Vec<(&'a str, u64)> = Vec::new();
        // A marker is drawn at every corner of its line.
        let corners = ["d", "points"]
            .iter()
            .filter_map(|name| node.attribute(*name))
            .map(|line| line.len() as u64 / 2)
            .sum::<u64>()
            + 2;
        for attribute in node.attributes() {
            let value = attribute.value();
            // A link (`<a>`) points at a page, not at something to draw.
            if attribute.name() == "href" && node.tag_name().name() != "a" {
                names.extend(value.trim().strip_prefix('#').map(|name| (name, 1)));
            }
            let times = if attribute.name().starts_with("marker") || value.contains("marker") {
                corners
            } else {
                1
            };
            names.extend(pointed_at(value).map(|name| (name, times)));
            if attribute.name() == "stroke-dasharray" || value.contains("dasharray") {
                cost = cost.saturating_add(DASHES_COST);
            }
        }
        for rule in self.rules.iter().filter(|rule| Self::is_for(rule, node)) {
            // A marker can be set here too: count every corner.
            names.extend(rule.names.iter().map(|name| (*name, 1)));
            if rule.dashes {
                cost = cost.saturating_add(DASHES_COST);
            }
        }
        for (name, times) in names {
            // Nothing by that name: nothing is drawn for it either, as every
            // name the drawing library knows is in `by_id`.
            let Some(there) = self.by_id.get(name).copied() else {
                continue;
            };
            let times = if there.tag_name().name() == "marker" {
                corners.max(times)
            } else {
                times
            };
            let (more, high) = self.count(there, level + 1)?;
            cost = cost.saturating_add(more.saturating_mul(times));
            height = height.max(high);
        }
        let height = height + 1;
        if height > DEEPEST || cost > MOST_COST {
            return None;
        }
        self.counted.insert(node.id(), (cost, height));
        Some((cost, height))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    const START: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 10 10">"#;

    fn drawn(inside: &str) -> Option<image::RgbaImage> {
        let png = to_png(format!("{START}{inside}</svg>").as_bytes())?;
        Some(image::load_from_memory(&png).unwrap().to_rgba8())
    }

    #[test]
    fn a_drawing_becomes_a_square_png_with_its_colours() {
        let picture = drawn(r##"<rect width="5" height="10" fill="#ff0000"/>"##).unwrap();
        assert_eq!(picture.dimensions(), (SIDE, SIDE));
        assert_eq!(picture.get_pixel(20, 64).0, [255, 0, 0, 255]);
        assert_eq!(picture.get_pixel(100, 64).0[3], 0);
    }

    #[test]
    fn a_wide_drawing_is_centred_and_not_stretched() {
        let wide = br##"<?xml version="1.0"?><!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd">
            <svg xmlns="http://www.w3.org/2000/svg" width="200" height="100"><rect width="200" height="100" fill="#00ff00"/></svg>"##;
        let picture = image::load_from_memory(&to_png(wide).unwrap())
            .unwrap()
            .to_rgba8();
        assert_eq!(picture.get_pixel(64, 64).0, [0, 255, 0, 255]);
        assert_eq!(picture.get_pixel(64, 10).0[3], 0);
        assert_eq!(picture.get_pixel(64, 118).0[3], 0);
    }

    #[test]
    fn the_usual_icon_parts_are_drawn() {
        let picture = drawn(
            r##"<style>.a{fill:url(#g)}.b{clip-path:url(#c)}</style>
            <defs><linearGradient id="g"><stop stop-color="#00f"/></linearGradient>
            <clipPath id="c"><rect width="10" height="5"/></clipPath><rect id="r" width="10" height="10"/></defs>
            <g class="b"><use xlink:href="#r" class="a"/></g>"##,
        )
        .unwrap();
        assert_eq!(picture.get_pixel(64, 20).0, [0, 0, 255, 255]);
        assert_eq!(picture.get_pixel(64, 100).0[3], 0);
    }

    #[test]
    fn a_style_for_one_name_is_not_counted_for_a_longer_one() {
        // `.a` is clipped by a path whose own shape is `.ab`: no circle.
        let picture = drawn(
            r##"<style>.a,#z{clip-path:url(#path)}.ab{fill:url(#g)}</style>
            <clipPath id="path"><path class="ab" d="M0 0H10V5H0z"/></clipPath>
            <rect class="a" width="10" height="10" fill="#f00"/>"##,
        )
        .unwrap();
        assert_eq!(picture.get_pixel(64, 20).0, [255, 0, 0, 255]);
        assert_eq!(picture.get_pixel(64, 100).0[3], 0);
    }

    #[test]
    fn a_picture_on_this_machine_is_never_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret.png");
        image::RgbaImage::from_pixel(4, 4, image::Rgba([9, 9, 9, 255]))
            .save(&path)
            .unwrap();
        let inside = format!(
            r#"<image xlink:href="{}" width="10" height="10"/>"#,
            path.display()
        );
        // Nothing else is in the drawing, so nothing at all comes out.
        assert_eq!(drawn(&inside), None);
    }

    #[test]
    fn what_is_not_a_drawing_is_refused() {
        for not in [
            &b""[..],
            b"<svg></svg>",
            b"not xml",
            b"\xff\xfe<svg/>",
            b"<!doctype html><html><body><svg viewBox='0 0 1 1'/></body></html>",
            b"<html><svg xmlns='http://www.w3.org/2000/svg'><rect width='9' height='9'/></svg></html>",
        ] {
            assert_eq!(to_png(not), None, "{}", String::from_utf8_lossy(not));
        }
        let mut big = format!(r#"{START}<rect width="9" height="9"/>"#).into_bytes();
        big.resize(MAX_SVG_BYTES, b' ');
        big.extend(b"</svg>");
        assert_eq!(to_png(&big), None);
    }

    #[test]
    fn a_file_made_to_be_slow_is_refused_quickly() {
        let start = std::time::Instant::now();
        // Each level uses the one before it ten times: ten billion shapes.
        let mut uses = r#"<defs><rect id="l0" width="1" height="1"/>"#.to_string();
        for level in 1..=10 {
            uses += &format!(r#"<g id="l{level}">"#);
            uses += &format!(r##"<use xlink:href="#l{}"/>"##, level - 1).repeat(10);
            uses += "</g>";
        }
        uses += r##"</defs><use xlink:href="#l10"/>"##;
        // The same with masks, set by a style.
        let mut masks = "<style>".to_string();
        for level in 1..=10 {
            masks += &format!(".m{level}{{mask:url(#m{})}}", level - 1);
        }
        masks += "</style>";
        for level in 0..=10 {
            masks += &format!(r#"<mask id="m{level}">"#);
            masks += &format!(r#"<rect class="m{level}" width="9" height="9"/>"#).repeat(10);
            masks += "</mask>";
        }
        masks += r#"<rect class="m10" width="9" height="9"/>"#;
        let deep = format!("{}{}", "<g>".repeat(4_000), "</g>".repeat(4_000));
        let many = r#"<rect width="1" height="1"/>"#.repeat(6_000);
        let dots = format!(
            r##"<marker id="k">{}</marker><path marker-mid="url(#k)" d="M0 0{}"/>"##,
            r#"<rect width="1" height="1"/>"#.repeat(50),
            "h1".repeat(1_000)
        );
        for slow in [
            uses.as_str(),
            &masks,
            &deep,
            &many,
            &dots,
            r##"<g id="a"><use xlink:href="#a"/><rect width="9" height="9"/></g>"##,
            r#"<pattern id="p" width="99999" height="99999"/><rect width="9" height="9"/>"#,
            r#"<filter id="f"><feTurbulence numOctaves="999999999"/></filter><rect width="9" height="9" filter="url(#f)"/>"#,
        ] {
            assert_eq!(drawn(slow), None, "{}", &slow[..slow.len().min(80)]);
        }
        // Drawn by the library, so each has to be seen by the count: a name
        // given as `xml:id`, the second of two with one name, and rules after
        // a comment or a quoted bracket.
        let clip = |id: &str, inside: &str| {
            format!(r#"<clipPath {id}><rect width="9" height="9" {inside}/></clipPath>"#)
        };
        let shape = r#"<rect class="a" width="9" height="9" fill="red"/>"#;
        for hidden in [
            format!(
                r#"{}<rect width="9" height="9" clip-path="url(#c)"/>"#,
                clip(r#"xml:id="c""#, "")
            ),
            format!("{}{}{shape}", clip(r#"id="c""#, ""), clip(r#"id="c""#, "")),
            format!("<style>.a{{/*}}*/clip-path:url(#c)}}</style>{shape}"),
            format!("<style>.a{{x:\"}}\";clip-path:url(#c)}}</style>{shape}"),
            format!("<style>.a{{x:\"}}b{{\";clip-path:url(#c)}}</style>{shape}"),
            format!(
                r#"{}<rect width="9" height="9" clip-path="url('#c)d')"/>"#,
                clip(r#"id="c)d""#, "")
            ),
        ] {
            assert_eq!(drawn(&hidden), None, "{hidden}");
        }
        assert!(drawn(&format!("<style>.a{{font-family:\"A b\"}}</style>{shape}")).is_some());
        let entities = br#"<!DOCTYPE svg [<!ENTITY a "aaaa">]><svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 9 9"><rect width="9" height="9"/></svg>"#;
        assert_eq!(to_png(entities), None);
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
    }
}

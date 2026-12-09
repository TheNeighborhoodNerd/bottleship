//! The outside files a page asks for (#464, 2026-12-03: "off by default,
//! never silent"): fonts, styles, scripts, pictures and frames that a page,
//! a subdomain or the own Home would load from another site.
//!
//! Only advice for the admin: the browser's content rule is what blocks
//! them, so a file this misses is still blocked, never let through. It reads
//! the HTML, SVG and CSS of an upload (not scripts: what a script loads is
//! seen only when it runs) and gives each outside address with where it is
//! in the file, so "Keep it local" and "click to load" can change it in
//! place.
//!
//! Decided by Claude, 2026-12-04: a small reader of our own rather than an
//! HTML library. `lol_html` (the mature rewriter) needs two MPL-2.0 crates,
//! which need X's approval (#30), and nothing here is a safety check.

/// What an outside file is for, as the editor names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Font,
    Style,
    Script,
    Picture,
    /// Video, sound and subtitles.
    Media,
    /// A frame: another site's page inside this one (an embed).
    Frame,
    /// A connection made ahead of time (`preconnect`, `dns-prefetch`).
    Other,
}

impl Kind {
    pub const ALL: [Self; 7] = [
        Self::Font,
        Self::Style,
        Self::Script,
        Self::Picture,
        Self::Media,
        Self::Frame,
        Self::Other,
    ];

    /// Its place in a set of kinds held as one byte.
    pub fn bit(self) -> u8 {
        match self {
            Self::Font => 1,
            Self::Style => 2,
            Self::Script => 4,
            Self::Picture => 8,
            Self::Media => 16,
            Self::Frame => 32,
            Self::Other => 64,
        }
    }
}

impl OutsideSite {
    /// Its kinds as one byte (see [`Kind::bit`]).
    pub fn bits(&self) -> u8 {
        self.kinds.iter().fold(0, |bits, kind| bits | kind.bit())
    }
}

/// One outside address in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outside {
    /// Where the address is in the file, in bytes (as written, so
    /// replacing that range changes exactly it).
    pub start: usize,
    pub end: usize,
    /// The address as written, without surrounding spaces.
    pub address: String,
    /// Its site, lower case: `fonts.example-cdn.com`.
    pub host: String,
    pub kind: Kind,
}

/// The files read for outside addresses, by their ending.
pub fn is_read(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    [".html", ".htm", ".svg", ".css"]
        .iter()
        .any(|ending| lower.ends_with(ending))
}

/// The outside addresses in one file of an upload.
pub fn in_file(path: &str, text: &str) -> Vec<Outside> {
    let mut found = Vec::new();
    if path.to_ascii_lowercase().ends_with(".css") {
        in_css(text, 0, &mut found, false);
    } else if is_read(path) {
        in_html(text, &mut found);
    }
    found
}

/// Every address a downloaded stylesheet names, outside or its own
/// (`host` empty), with where it is: what "Keep it local" downloads next.
pub fn css_references(css: &str) -> Vec<Outside> {
    let mut found = Vec::new();
    in_css(css, 0, &mut found, true);
    found
}

/// The site of an outside address (`https://`, `http://` or `//`), lower
/// case; `None` for the page's own files and anything else.
pub fn host_of(address: &str) -> Option<String> {
    let address = address.trim();
    let lower = address.to_ascii_lowercase();
    let full = if lower.starts_with("https://") || lower.starts_with("http://") {
        address.to_string()
    } else if lower.starts_with("//") {
        ["https:", address].concat()
    } else {
        return None;
    };
    let host = url::Url::parse(&full)
        .ok()?
        .host_str()?
        .to_ascii_lowercase();
    (!host.is_empty()).then_some(host)
}

fn push(found: &mut Vec<Outside>, text: &str, start: usize, end: usize, kind: Kind) {
    let Some(raw) = text.get(start..end) else {
        return;
    };
    let lead = raw.len() - raw.trim_start().len();
    let address = raw.trim();
    if let Some(host) = host_of(address) {
        let start = start + lead;
        found.push(Outside {
            start,
            end: start + address.len(),
            address: address.to_string(),
            host,
            kind,
        });
    }
}

/// The largest file read for outside addresses. A bigger one is skipped
/// (the browser still blocks what it asks for).
pub const MAX_READ_BYTES: u64 = 4 * 1024 * 1024;

/// One outside site an upload asks for, and what for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutsideSite {
    pub host: String,
    /// In [`Kind`] order, each once.
    pub kinds: Vec<Kind>,
}

/// The outside sites in these files, by name.
pub fn sites_in<'a>(files: impl IntoIterator<Item = (&'a str, &'a [u8])>) -> Vec<OutsideSite> {
    let mut by_host: std::collections::BTreeMap<String, std::collections::BTreeSet<Kind>> =
        std::collections::BTreeMap::new();
    for (path, bytes) in files {
        let text = String::from_utf8_lossy(bytes);
        for found in in_file(path, &text) {
            by_host.entry(found.host).or_default().insert(found.kind);
        }
    }
    by_host
        .into_iter()
        .map(|(host, kinds)| OutsideSite {
            host,
            kinds: kinds.into_iter().collect(),
        })
        .collect()
}

// ----- click to load ------------------------------------------------------------

/// The words on an embed's placeholder: the link, and the note under it,
/// each with `{}` where the site's name goes.
pub struct EmbedWords<'a> {
    pub load: &'a str,
    pub note: &'a str,
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// "Click to load" (#464, 2026-12-03: embeds are a placeholder until the
/// visitor clicks, so nothing reaches the embed's company before they
/// choose). Every `<iframe>` whose address is on an `allowed` site gets a
/// placeholder (`srcdoc`, which browsers show instead of the address) with
/// a link that loads the address in the same frame. No script needed.
/// `None` when nothing changed.
pub fn click_to_load(html: &str, allowed: &[String], words: &EmbedWords<'_>) -> Option<String> {
    let mut changes = Vec::new();
    for found in in_file("index.html", html) {
        if found.kind != Kind::Frame || !allowed.contains(&found.host) {
            continue;
        }
        // Only an iframe (not an <embed> or <object>), and one without its
        // own srcdoc.
        let Some(open) = html[..found.start].rfind('<') else {
            continue;
        };
        let tag_end = html[found.end..]
            .find('>')
            .map_or(html.len(), |end| found.end + end);
        let tag = html[open..tag_end].to_ascii_lowercase();
        if !tag.starts_with("<iframe") || tag.contains("srcdoc") {
            continue;
        }
        let quote = match html.as_bytes().get(found.start.wrapping_sub(1)) {
            Some(b'"') => "\"",
            Some(b'\'') => "'",
            _ => "",
        };
        let address = found.address.replace("&amp;", "&");
        let host = escaped(&found.host);
        let inner = format!(
            "<!doctype html><meta charset=utf-8><style>html,body{{height:100%;margin:0}}\
             body{{display:grid;place-content:center;gap:.75rem;padding:1rem;box-sizing:border-box;\
             font:1rem/1.4 system-ui,sans-serif;text-align:center;background:#1d1d1f;color:#f5f5f7}}\
             a{{color:#fff;font-weight:600;padding:.75rem 1.25rem;border:2px solid #f5f5f7;\
             border-radius:.5rem;text-decoration:none}}a:focus,a:hover{{background:#f5f5f7;color:#1d1d1f}}\
             p{{margin:0;font-size:.875rem;opacity:.85}}</style><a href=\"{}\" target=_self>{}</a><p>{}</p>",
            escaped(&address),
            words.load.replacen("{}", &host, 1),
            words.note.replacen("{}", &host, 1),
        );
        // The address becomes about:blank, kept in a data attribute, and
        // the placeholder goes in after it.
        let with = if quote.is_empty() {
            format!(
                "\"about:blank\" srcdoc=\"{}\" data-bottleship-embed=\"{}\"",
                escaped(&inner),
                escaped(&address)
            )
        } else {
            format!(
                "about:blank{quote} srcdoc=\"{}\" data-bottleship-embed={quote}{}",
                escaped(&inner),
                escaped(&address)
            )
        };
        changes.push((found.start, found.end, with));
    }
    if changes.is_empty() {
        return None;
    }
    let mut out = html.to_string();
    changes.sort_by_key(|change| std::cmp::Reverse(change.0));
    for (start, end, with) in changes {
        out.replace_range(start..end, &with);
    }
    Some(out)
}

// ----- HTML and SVG ------------------------------------------------------------

/// An attribute's name and where its value is.
struct Attribute {
    name: String,
    start: usize,
    end: usize,
}

fn in_html(text: &str, found: &mut Vec<Outside>) {
    let bytes = text.as_bytes();
    let mut at = 0;
    while let Some(open) = find_from(bytes, b"<", at) {
        at = open + 1;
        if bytes[at..].starts_with(b"!--") {
            at = find_from(bytes, b"-->", at + 3).map_or(bytes.len(), |end| end + 3);
            continue;
        }
        let name_end = at
            + bytes[at..]
                .iter()
                .take_while(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b':' | b'-'))
                .count();
        if name_end == at {
            continue;
        }
        let name = text[at..name_end].to_ascii_lowercase();
        let (attributes, after) = attributes(text, name_end);
        at = after;
        tag(text, &name, &attributes, found);
        // What is inside a script is not read; a style's is CSS.
        if name == "script" || name == "style" {
            let close = find_ignoring_case(bytes, format!("</{name}").as_bytes(), at)
                .unwrap_or(bytes.len());
            if name == "style" {
                in_css(&text[at..close], at, found, false);
            }
            at = close;
        }
    }
}

/// Reads a tag's attributes from `at` (just after its name) to its `>`.
/// Gives them and where reading stopped.
fn attributes(text: &str, mut at: usize) -> (Vec<Attribute>, usize) {
    let bytes = text.as_bytes();
    let mut list = Vec::new();
    loop {
        while at < bytes.len() && (bytes[at].is_ascii_whitespace() || bytes[at] == b'/') {
            at += 1;
        }
        if at >= bytes.len() {
            return (list, at);
        }
        if bytes[at] == b'>' {
            return (list, at + 1);
        }
        let name_start = at;
        while at < bytes.len()
            && !bytes[at].is_ascii_whitespace()
            && !matches!(bytes[at], b'=' | b'>' | b'/')
        {
            at += 1;
        }
        let name = text[name_start..at].to_ascii_lowercase();
        while at < bytes.len() && bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        if bytes.get(at) != Some(&b'=') {
            if at == name_start {
                at += 1;
            }
            continue;
        }
        at += 1;
        while at < bytes.len() && bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        let (start, end) = match bytes.get(at) {
            Some(quote @ (b'"' | b'\'')) => {
                let start = at + 1;
                let end = find_from(bytes, &[*quote], start).unwrap_or(bytes.len());
                at = (end + 1).min(bytes.len());
                (start, end)
            }
            _ => {
                let start = at;
                while at < bytes.len() && !bytes[at].is_ascii_whitespace() && bytes[at] != b'>' {
                    at += 1;
                }
                (start, at)
            }
        };
        list.push(Attribute { name, start, end });
    }
}

fn tag(text: &str, name: &str, attributes: &[Attribute], found: &mut Vec<Outside>) {
    let value = |wanted: &str| {
        attributes
            .iter()
            .find(|attribute| attribute.name == wanted)
            .map(|attribute| text[attribute.start..attribute.end].to_ascii_lowercase())
            .unwrap_or_default()
    };
    for attribute in attributes {
        let (start, end) = (attribute.start, attribute.end);
        match attribute.name.as_str() {
            "style" => in_css(&text[start..end], start, found, false),
            "srcset" | "imagesrcset" => {
                // "a.jpg 1x, https://x/b.jpg 2x": each address before its size.
                let mut piece = start;
                for part in text[start..end].split(',') {
                    let trimmed = part.trim_start();
                    let lead = part.len() - trimmed.len();
                    let address = trimmed.split_whitespace().next().unwrap_or_default();
                    let from = piece + lead;
                    push(found, text, from, from + address.len(), Kind::Picture);
                    piece += part.len() + 1;
                }
            }
            "src" => {
                let kind = match name {
                    "script" => Kind::Script,
                    "iframe" | "frame" | "embed" => Kind::Frame,
                    "video" | "audio" | "track" => Kind::Media,
                    "source" => match value("type").split('/').next() {
                        Some("video" | "audio") => Kind::Media,
                        _ => Kind::Picture,
                    },
                    _ => Kind::Picture,
                };
                push(found, text, start, end, kind);
            }
            "poster" | "background" => push(found, text, start, end, Kind::Picture),
            "data" if name == "object" => push(found, text, start, end, Kind::Frame),
            "href" | "xlink:href" => {
                let kind = match name {
                    "link" => {
                        let rel = value("rel");
                        let rel: Vec<&str> = rel.split_whitespace().collect();
                        if rel.contains(&"stylesheet") {
                            Some(Kind::Style)
                        } else if rel.iter().any(|word| word.contains("icon")) {
                            Some(Kind::Picture)
                        } else if rel.contains(&"preload") || rel.contains(&"modulepreload") {
                            Some(match value("as").as_str() {
                                "font" => Kind::Font,
                                "style" => Kind::Style,
                                "script" => Kind::Script,
                                "image" => Kind::Picture,
                                _ => Kind::Other,
                            })
                        } else if rel.contains(&"preconnect") || rel.contains(&"dns-prefetch") {
                            Some(Kind::Other)
                        } else {
                            None
                        }
                    }
                    "image" | "use" | "feimage" => Some(Kind::Picture),
                    _ => None,
                };
                if let Some(kind) = kind {
                    push(found, text, start, end, kind);
                }
            }
            _ => {}
        }
    }
}

// ----- CSS ---------------------------------------------------------------------

/// The outside addresses in CSS: `url(…)` and `@import`. `offset` is where
/// `css` starts in the whole file. A `url()` inside `@font-face`, or with a
/// font's ending, is a font.
fn in_css(css: &str, offset: usize, found: &mut Vec<Outside>, every: bool) {
    let bytes = css.as_bytes();
    let lower = css.to_ascii_lowercase();
    let lower = lower.as_bytes();
    let mut at = 0;
    let mut depth = 0usize;
    // The depth a `@font-face` block opened at.
    let mut font_face: Option<usize> = None;
    while at < bytes.len() {
        if lower[at..].starts_with(b"/*") {
            at = find_from(bytes, b"*/", at + 2).map_or(bytes.len(), |end| end + 2);
            continue;
        }
        match bytes[at] {
            quote @ (b'"' | b'\'') => {
                at = find_from(bytes, &[quote], at + 1).map_or(bytes.len(), |end| end + 1);
                continue;
            }
            b'{' => {
                depth += 1;
                at += 1;
                continue;
            }
            b'}' => {
                depth = depth.saturating_sub(1);
                if font_face.is_some_and(|opened| depth < opened) {
                    font_face = None;
                }
                at += 1;
                continue;
            }
            _ => {}
        }
        if lower[at..].starts_with(b"@font-face") {
            font_face = Some(depth + 1);
            at += "@font-face".len();
        } else if lower[at..].starts_with(b"@import") {
            at += "@import".len();
            while at < bytes.len() && bytes[at].is_ascii_whitespace() {
                at += 1;
            }
            if lower[at..].starts_with(b"url(") {
                at = css_url(css, at, offset, Kind::Style, found, every);
            } else if let Some(quote @ (b'"' | b'\'')) = bytes.get(at).copied() {
                let end = find_from(bytes, &[quote], at + 1).unwrap_or(bytes.len());
                push_css(found, css, offset, (at + 1, end), Kind::Style, every);
                at = end + 1;
            }
        } else if lower[at..].starts_with(b"url(") {
            let kind = if font_face.is_some() {
                Kind::Font
            } else {
                Kind::Picture
            };
            at = css_url(css, at, offset, kind, found, every);
        } else {
            at += 1;
        }
    }
}

/// Reads `url(…)` at `at`; gives where reading stopped. A picture-kind
/// address with a font's ending is a font.
fn css_url(
    css: &str,
    at: usize,
    offset: usize,
    kind: Kind,
    found: &mut Vec<Outside>,
    every: bool,
) -> usize {
    let bytes = css.as_bytes();
    let mut start = at + "url(".len();
    while start < bytes.len() && bytes[start].is_ascii_whitespace() {
        start += 1;
    }
    let (start, end, after) = match bytes.get(start) {
        Some(quote @ (b'"' | b'\'')) => {
            let end = find_from(bytes, &[*quote], start + 1).unwrap_or(bytes.len());
            let close = find_from(bytes, b")", end).unwrap_or(bytes.len());
            (start + 1, end, close + 1)
        }
        _ => {
            let close = find_from(bytes, b")", start).unwrap_or(bytes.len());
            (start, close, close + 1)
        }
    };
    let address = css.get(start..end).unwrap_or_default().to_ascii_lowercase();
    let path = address.split(['?', '#']).next().unwrap_or_default();
    let kind = if kind == Kind::Picture
        && [".woff2", ".woff", ".ttf", ".otf", ".eot"]
            .iter()
            .any(|ending| path.ends_with(ending))
    {
        Kind::Font
    } else {
        kind
    };
    push_css(found, css, offset, (start, end), kind, every);
    after.min(bytes.len())
}

/// [`push`] for an address in CSS that starts at `offset` in the whole
/// file: the address is kept where it is in the file.
///
/// With `every`, the CSS's own references count too (`../fonts/a.woff2`,
/// with an empty host): a stylesheet downloaded for "Keep it local" names
/// its fonts relative to where it came from.
fn push_css(
    found: &mut Vec<Outside>,
    css: &str,
    offset: usize,
    (start, end): (usize, usize),
    kind: Kind,
    every: bool,
) {
    let before = found.len();
    push(found, css, start, end, kind);
    if every
        && found.len() == before
        && let Some(raw) = css.get(start..end)
    {
        let address = raw.trim();
        let lower = address.to_ascii_lowercase();
        let own = !address.is_empty()
            && !address.starts_with('#')
            && !lower.starts_with("data:")
            && !lower.contains("://")
            && !address.starts_with("//")
            && !lower.starts_with("javascript:");
        if own {
            let lead = raw.len() - raw.trim_start().len();
            found.push(Outside {
                start: start + lead,
                end: start + lead + address.len(),
                address: address.to_string(),
                host: String::new(),
                kind,
            });
        }
    }
    if found.len() > before
        && let Some(last) = found.last_mut()
    {
        last.start += offset;
        last.end += offset;
    }
}

fn find_from(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    haystack
        .get(from..)?
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|found| from + found)
}

fn find_ignoring_case(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    haystack
        .get(from..)?
        .windows(needle.len())
        .position(|window| window.eq_ignore_ascii_case(needle))
        .map(|found| from + found)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn listed(path: &str, text: &str) -> Vec<(String, Kind)> {
        in_file(path, text)
            .into_iter()
            .map(|found| {
                // Each place given is exactly the address.
                assert_eq!(&text[found.start..found.end], found.address);
                (found.host, found.kind)
            })
            .collect()
    }

    #[test]
    fn what_an_ai_made_page_usually_asks_for_is_found() {
        let page = r#"<!doctype html><html><head>
<link rel="preconnect" href="https://fonts.example-cdn.com">
<link href="https://fonts.example-cdn.com/css2?family=Inter&display=swap" rel="stylesheet">
<link rel=stylesheet href=//cdn.example.net/a.css>
<script src="https://cdn.tailwindcss.com"></script>
<link rel="icon" href="https://icons.example.org/i.png">
<style>body { background: url('https://pics.example.org/bg.jpg') } @import "https://css.example.org/b.css";</style>
</head><body>
<img src="pic.jpg" srcset="small.jpg 1x, https://img.example.com/big.jpg 2x">
<iframe src="https://www.youtube-nocookie.com/embed/x" allowfullscreen></iframe>
<video poster="https://pics.example.org/p.jpg"><source src="https://media.example.com/v.mp4" type="video/mp4"></video>
<div style="background-image:url(https://pics.example.org/d.png)"></div>
<a href="https://elsewhere.example.com/">a link is not a load</a>
<!-- <script src="https://commented.example.com/x.js"></script> -->
<script>let x = "<img src='https://inside-script.example.com/x.png'>";</script>
</body></html>"#;
        assert_eq!(
            listed("index.html", page),
            vec![
                ("fonts.example-cdn.com".into(), Kind::Other),
                ("fonts.example-cdn.com".into(), Kind::Style),
                ("cdn.example.net".into(), Kind::Style),
                ("cdn.tailwindcss.com".into(), Kind::Script),
                ("icons.example.org".into(), Kind::Picture),
                ("pics.example.org".into(), Kind::Picture),
                ("css.example.org".into(), Kind::Style),
                ("img.example.com".into(), Kind::Picture),
                ("www.youtube-nocookie.com".into(), Kind::Frame),
                ("pics.example.org".into(), Kind::Picture),
                ("media.example.com".into(), Kind::Media),
                ("pics.example.org".into(), Kind::Picture),
            ]
        );
    }

    #[test]
    fn fonts_in_css_are_fonts() {
        let css = r#"/* url(https://comment.example.com/x.png) */
@import url("https://css.example.org/more.css");
@font-face { font-family: X; src: url(https://fontfiles.example-cdn.com/s/x.woff2) format("woff2"); }
.a { background: url( "https://pics.example.org/a.svg" ); }
.b { src: url(https://fonts.example.net/y.TTF?v=1); }
.c { background: url(local.png); content: "url(https://in-a-string.example.com/z)"; }"#;
        assert_eq!(
            listed("site.css", css),
            vec![
                ("css.example.org".into(), Kind::Style),
                ("fontfiles.example-cdn.com".into(), Kind::Font),
                ("pics.example.org".into(), Kind::Picture),
                ("fonts.example.net".into(), Kind::Font),
            ]
        );
    }

    #[test]
    fn own_files_and_other_kinds_of_address_are_not_outside() {
        for address in [
            "pic.jpg",
            "/pic.jpg",
            "./a/b.css",
            "data:image/png;base64,AAAA",
            "mailto:me@example.com",
            "javascript:void(0)",
            "",
        ] {
            assert_eq!(host_of(address), None, "{address}");
        }
        assert_eq!(
            host_of(" HTTPS://Fonts.Example.COM:8443/x "),
            Some("fonts.example.com".into())
        );
        assert!(listed("app.js", "fetch('https://api.example.com')").is_empty());
        assert!(listed("notes.txt", "<img src=https://x.example.com/a.png>").is_empty());
    }

    #[test]
    fn allowed_embeds_wait_for_a_click() {
        let words = EmbedWords {
            load: "Load from {}",
            note: "{} sees your address.",
        };
        let page = "<p>x</p><iframe width=560 src=\"https://www.video.example.com/embed/1?a=1&amp;b=2\" allowfullscreen></iframe>\
            <iframe src='https://maps.example.org/m'></iframe>\
            <iframe src=https://www.video.example.com/embed/2></iframe>\
            <iframe src=\"https://other.example.net/x\"></iframe>\
            <iframe srcdoc=\"mine\" src=\"https://www.video.example.com/3\"></iframe>\
            <img src=\"https://www.video.example.com/pic.png\">";
        let allowed = [
            "www.video.example.com".to_string(),
            "maps.example.org".to_string(),
        ];
        let out = click_to_load(page, &allowed, &words).unwrap();
        // Each allowed iframe waits; its address is nowhere the browser
        // would load it from by itself.
        assert_eq!(out.matches("src=\"about:blank\"").count(), 2, "{out}");
        assert_eq!(out.matches("src='about:blank'").count(), 1, "{out}");
        assert!(
            out.contains(
                "data-bottleship-embed=\"https://www.video.example.com/embed/1?a=1&amp;b=2\""
            ),
            "{out}"
        );
        assert!(out.contains("Load from www.video.example.com"), "{out}");
        assert!(out.contains("maps.example.org sees your address."), "{out}");
        // The link inside the placeholder is escaped twice over.
        assert!(
            out.contains("href=&quot;https://www.video.example.com/embed/1?a=1&amp;amp;b=2&quot;"),
            "{out}"
        );
        // Not allowed (blocked anyway), its own srcdoc, or not a frame: left alone.
        assert!(out.contains("<iframe src=\"https://other.example.net/x\">"));
        assert!(out.contains("<iframe srcdoc=\"mine\" src=\"https://www.video.example.com/3\">"));
        assert!(out.contains("<img src=\"https://www.video.example.com/pic.png\">"));
        assert!(click_to_load("<p>no frames</p>", &allowed, &words).is_none());
    }

    #[test]
    fn broken_html_never_stops_the_reading() {
        for page in [
            "<",
            "<img src=",
            "<img src=\"https://a.example.com/x",
            "<style>url(",
            "<!--",
            "<a b c=d e='",
            "<script src=https://a.example.com/s.js>",
            "<link rel=stylesheet href='https://a.example.com/x.css'",
        ] {
            let _ = in_file("index.html", page);
            let _ = in_file("a.css", page);
        }
        assert_eq!(
            listed("index.html", "<script src=https://a.example.com/s.js>"),
            vec![("a.example.com".into(), Kind::Script)]
        );
        // Not UTF-8 boundaries: addresses are ASCII, the rest may not be.
        assert_eq!(
            listed(
                "index.html",
                "<p>héllo ünïcode</p><img src='https://ü.example.com/a.png'>"
            ),
            vec![("xn--tda.example.com".into(), Kind::Picture)]
        );
    }
}

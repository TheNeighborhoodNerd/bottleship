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
//! Read with two libraries (2026-12-15). Pages: `lol_html`, which follows how
//! a browser switches between HTML, SVG and the text of scripts and styles,
//! and gives the exact bytes of every attribute, which the changes in place
//! need. (`html5gum` is smaller, but leaves that switching to its caller and
//! reports a value only once its `&amp;`s are read, so where it stops is not
//! exact.) Styles: `cssparser`, Firefox's reader, in the version `lol_html`
//! uses itself.

use std::borrow::Cow;
use std::cell::RefCell;
use std::ops::Range;

use cssparser::{ParseError, Parser, ParserInput, Token};
use lol_html::html_content::{Element, TextChunk};
use lol_html::{
    ElementContentHandlers, HandlerResult, HtmlRewriter, MemorySettings, Selector, Settings,
};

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
    /// The address as written, without surrounding spaces (in CSS, with its
    /// `\\` escapes read).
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
    // As a browser reads it: tabs and line breaks inside are dropped, spaces
    // and control characters around it too, and `\` is `/` (security review,
    // 2026-12-15).
    let address: String = address
        .chars()
        .filter(|letter| !matches!(letter, '\t' | '\n' | '\r'))
        .collect();
    let address = address
        .trim_matches(|letter: char| letter.is_ascii_control() || letter == ' ')
        .replace('\\', "/");
    let address = address.as_str();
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
/// `Ok(None)` when nothing changed. An address that can't be read the way a
/// browser would (an `&colon;` or `&#47;` in it) becomes a blank frame, and
/// a page that can't be read to its end, with a frame in it, is an error:
/// never a frame left to load by itself.
pub fn click_to_load(
    html: &str,
    allowed: &[String],
    words: &EmbedWords<'_>,
) -> Result<Option<String>, TooComplex> {
    let mut changes = Vec::new();
    let (list, whole) = read_tags(html);
    if !whole && html.to_ascii_lowercase().contains("<iframe") {
        return Err(TooComplex);
    }
    for tag in list {
        // Only an iframe (not an <embed> or <object>), and one without its
        // own srcdoc. A browser reads the first `src` only.
        if tag.name != "iframe" || tag.attribute("srcdoc").is_some() {
            continue;
        }
        let Some(src) = tag.attribute("src") else {
            continue;
        };
        if html
            .get(src.start..src.end)
            .is_some_and(has_character_reference)
        {
            changes.push((src.start, src.end, "about:blank".to_string()));
            continue;
        }
        let mut found = Vec::new();
        push(&mut found, html, src.start, src.end, Kind::Frame);
        let Some(found) = found.pop().filter(|found| allowed.contains(&found.host)) else {
            continue;
        };
        let quote = match src.quote {
            Some(b'"') => "\"",
            Some(_) => "'",
            None => "",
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
        changes.push((src.start, src.end, with));
    }
    if changes.is_empty() {
        return Ok(None);
    }
    Ok(Some(replaced(html, changes)))
}

/// `text` with the given places replaced, written once from start to end:
/// with very many places, moving the rest of the file for each would take
/// hours.
pub(super) fn replaced(text: &str, mut changes: Vec<(usize, usize, String)>) -> String {
    changes.sort_by_key(|change| change.0);
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (start, end, with) in changes {
        // Overlapping places can't happen with what the reader gives, but
        // never let one cut into another.
        let (Some(before), Some(_)) = (text.get(at..start), text.get(start..end)) else {
            continue;
        };
        out.push_str(before);
        out.push_str(&with);
        at = end;
    }
    out.push_str(text.get(at..).unwrap_or_default());
    out
}

/// A page too big or too tangled to be read to its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TooComplex;

/// Whether a value holds an HTML character reference other than `&amp;`
/// (`&colon;`, `&#47;`): browsers read it as the character, and Bottleship
/// doesn't.
fn has_character_reference(value: &str) -> bool {
    let value = value.replace("&amp;", "&");
    let bytes = value.as_bytes();
    bytes.iter().enumerate().any(|(at, byte)| {
        let after = bytes.get(at + 1..).unwrap_or_default();
        *byte == b'&'
            && match after.first() {
                // A number counts without its `;` too.
                Some(b'#') => true,
                Some(next) if next.is_ascii_alphabetic() => {
                    after.iter().take(33).any(|byte| *byte == b';')
                }
                _ => false,
            }
    })
}

// ----- HTML and SVG ------------------------------------------------------------

/// An attribute: its name, and where it and its value are.
pub(super) struct Attribute {
    /// Lower case.
    pub name: String,
    /// Where its name starts, and where the whole of it stops (after the
    /// closing quote).
    pub from: usize,
    pub after: usize,
    /// Its value, without the quotes. Empty when it has none.
    pub start: usize,
    pub end: usize,
    /// The quote around the value.
    pub quote: Option<u8>,
}

/// A start tag.
pub(super) struct Tag {
    /// Lower case.
    pub name: String,
    pub attributes: Vec<Attribute>,
    /// Where the text in it is, for a `<style>` or a `<noscript>`.
    content: Option<Range<usize>>,
}

impl Tag {
    /// The first attribute of that name: browsers ignore a second one.
    pub fn attribute(&self, name: &str) -> Option<&Attribute> {
        self.attributes
            .iter()
            .find(|attribute| attribute.name == name)
    }
}

/// The most memory reading one page may take, next to the page itself: a
/// page of nothing but tags inside tags is read as far as this goes.
const MOST_MEMORY: usize = 64 * 1024 * 1024;

/// The start tags of a page, in order: not those in comments, or in what
/// scripts and styles hold. Those in a `<noscript>` count: browsers without
/// scripts load them.
pub(super) fn tags(text: &str) -> Vec<Tag> {
    read_tags(text).0
}

/// [`tags`], and whether the page was read to its end (not when it took
/// more memory than allowed).
fn read_tags(text: &str) -> (Vec<Tag>, bool) {
    let mut list = Vec::new();
    let (first, mut whole) = tags_from(text, 0);
    for tag in first {
        let inside = (tag.name == "noscript")
            .then(|| tag.content.clone())
            .flatten();
        list.push(tag);
        if let Some(inside) = inside
            && let Some(held) = text.get(inside.clone())
        {
            // Once: a `<noscript>` in a `<noscript>` is not read further.
            let (more, read) = tags_from(held, inside.start);
            list.extend(more);
            whole &= read;
        }
    }
    (list, whole)
}

/// [`tags`] as a browser with scripts sees them, where a `<noscript>` holds
/// only text. `offset` is where `text` starts in the whole page.
fn tags_from(text: &str, offset: usize) -> (Vec<Tag>, bool) {
    let (Ok(every), Ok(holders)) = (
        "*".parse::<Selector>(),
        "style, noscript".parse::<Selector>(),
    ) else {
        return (Vec::new(), false);
    };
    let mut whole = false;
    let list: RefCell<Vec<Tag>> = RefCell::new(Vec::new());
    {
        let on_tag = |element: &mut Element<'_, '_>| -> HandlerResult {
            let attributes = element
                .attributes()
                .iter()
                .filter_map(|attribute| placed(text, offset, attribute))
                .collect();
            list.borrow_mut().push(Tag {
                name: element.tag_name(),
                attributes,
                content: None,
            });
            Ok(())
        };
        let on_text = |chunk: &mut TextChunk<'_>| -> HandlerResult {
            let place = chunk.source_location().bytes();
            let place = place.start + offset..place.end + offset;
            if !place.is_empty()
                && let Some(tag) = list.borrow_mut().last_mut()
                && matches!(tag.name.as_str(), "style" | "noscript")
            {
                let start = tag.content.as_ref().map_or(place.start, |had| had.start);
                tag.content = Some(start..place.end);
            }
            Ok(())
        };
        let settings = Settings::new()
            // Odd nesting is read as well as it can be, not given up on.
            .with_strict(false)
            .with_memory_settings(MemorySettings::new().with_max_allowed_memory_usage(MOST_MEMORY))
            .append_element_content_handler((
                Cow::Owned(every),
                ElementContentHandlers::default().element(on_tag),
            ))
            .append_element_content_handler((
                Cow::Owned(holders),
                ElementContentHandlers::default().text(on_text),
            ));
        // Only read: what it would write goes nowhere. After an error (too
        // much memory) what was read so far stands.
        let mut reader = HtmlRewriter::new(settings, |_: &[u8]| {});
        if reader.write(text.as_bytes()).is_ok() {
            whole = reader.end().is_ok();
        }
    }
    (list.into_inner(), whole)
}

/// Where an attribute of `text` is, counted from `offset`.
fn placed(
    text: &str,
    offset: usize,
    attribute: &lol_html::html_content::Attribute<'_>,
) -> Option<Attribute> {
    let name = attribute.name_source_location()?.bytes();
    let value = attribute
        .value_source_location()
        .map_or(name.end..name.end, |value| value.bytes());
    // A value without quotes follows its `=` or a space.
    let quote = (value.start > name.end)
        .then(|| text.as_bytes().get(value.start - 1).copied())
        .flatten()
        .filter(|before| matches!(before, b'"' | b'\''));
    Some(Attribute {
        name: attribute.name(),
        from: offset + name.start,
        after: offset + value.end + usize::from(quote.is_some()),
        start: offset + value.start,
        end: offset + value.end,
        quote,
    })
}

fn in_html(text: &str, found: &mut Vec<Outside>) {
    for tag in tags(text) {
        in_tag(text, &tag.name, &tag.attributes, found);
        if tag.name == "style"
            && let Some(place) = tag.content
            && let Some(css) = text.get(place.clone())
        {
            in_css(css, place.start, found, false);
        }
    }
}

/// Where each address of a `srcset` is, read as browsers do: an address
/// goes on to the next space, so it may hold commas (picture services write
/// `w_400,h_300` in theirs), and its size goes on to the next comma.
fn srcset(text: &str, start: usize, end: usize) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut list = Vec::new();
    let mut at = start;
    loop {
        while at < end && (bytes[at].is_ascii_whitespace() || bytes[at] == b',') {
            at += 1;
        }
        if at >= end {
            return list;
        }
        let from = at;
        while at < end && !bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        let mut to = at;
        while bytes[to - 1] == b',' {
            to -= 1;
        }
        list.push((from, to));
        if to == at {
            while at < end && bytes[at] != b',' {
                at += 1;
            }
        }
    }
}

fn in_tag(text: &str, name: &str, attributes: &[Attribute], found: &mut Vec<Outside>) {
    let value = |wanted: &str| {
        attributes
            .iter()
            .find(|attribute| attribute.name == wanted)
            .map(|attribute| text[attribute.start..attribute.end].to_ascii_lowercase())
            .unwrap_or_default()
    };
    // Looked up once, however many addresses a tag has.
    let (media, rel, preloaded) = (value("type"), value("rel"), value("as"));
    for attribute in attributes {
        let (start, end) = (attribute.start, attribute.end);
        match attribute.name.as_str() {
            "style" => in_css(&text[start..end], start, found, false),
            "srcset" | "imagesrcset" => {
                // "a.jpg 1x, https://x/b.jpg 2x": each address before its size.
                for (from, to) in srcset(text, start, end) {
                    push(found, text, from, to, Kind::Picture);
                }
            }
            "src" => {
                let kind = match name {
                    "script" => Kind::Script,
                    "iframe" | "frame" | "embed" => Kind::Frame,
                    "video" | "audio" | "track" => Kind::Media,
                    "source" => match media.split('/').next() {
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
                        let rel: Vec<&str> = rel.split_whitespace().collect();
                        if rel.contains(&"stylesheet") {
                            Some(Kind::Style)
                        } else if rel.iter().any(|word| word.contains("icon")) {
                            Some(Kind::Picture)
                        } else if rel.contains(&"preload") || rel.contains(&"modulepreload") {
                            Some(match preloaded.as_str() {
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

/// How many blocks inside blocks are read in CSS; what is deeper is skipped.
/// Real styles have a handful, and each one read takes room on the stack.
const MOST_BLOCKS: usize = 64;

/// The outside addresses in CSS: `url(…)` and `@import`. `offset` is where
/// `css` starts in the whole file. A `url()` inside `@font-face`, or with a
/// font's ending, is a font.
///
/// With `every`, the CSS's own references count too (`../fonts/a.woff2`,
/// with an empty host): a stylesheet downloaded for "Keep it local" names
/// its fonts relative to where it came from.
fn in_css(css: &str, offset: usize, found: &mut Vec<Outside>, every: bool) {
    let mut input = ParserInput::new(css);
    CssReader {
        css,
        offset,
        every,
        found,
    }
    .read(&mut Parser::new(&mut input), false, 0);
}

struct CssReader<'a> {
    css: &'a str,
    offset: usize,
    every: bool,
    found: &'a mut Vec<Outside>,
}

impl CssReader<'_> {
    /// Reads to the end of a block (or of the whole). `font`: it is in a
    /// `@font-face`.
    fn read<'i>(&mut self, input: &mut Parser<'i, '_>, font: bool, depth: usize) {
        let kind = if font { Kind::Font } else { Kind::Picture };
        // Just after `@import`, and between `@font-face` and its block.
        let (mut import, mut font_face) = (false, false);
        loop {
            let start = input.position().byte_index();
            let Ok(token) = input.next_including_whitespace_and_comments().cloned() else {
                return;
            };
            let place = start..input.position().byte_index();
            let kind = if import { Kind::Style } else { kind };
            match &token {
                Token::WhiteSpace(_) | Token::Comment(_) => continue,
                Token::AtKeyword(name) => {
                    import = name.eq_ignore_ascii_case("import");
                    font_face = name.eq_ignore_ascii_case("font-face");
                    continue;
                }
                Token::QuotedString(address) if import => self.quoted(place, address, kind),
                Token::UnquotedUrl(address) => {
                    // `url( address )`: what is between the brackets.
                    let written = self.css.get(place.clone()).unwrap_or_default();
                    let open = written.find('(').map_or(written.len(), |at| at + 1);
                    let close = written.len() - usize::from(written.ends_with(')'));
                    self.add(
                        place.start + open..place.start + close.max(open),
                        address,
                        kind,
                    );
                }
                Token::Function(name) => {
                    let is_url = name.eq_ignore_ascii_case("url");
                    self.block(input, |reader, inner| {
                        if is_url {
                            reader.quoted_url(inner, kind);
                        } else if depth < MOST_BLOCKS {
                            reader.read(inner, font, depth + 1);
                        }
                    });
                }
                Token::CurlyBracketBlock | Token::ParenthesisBlock | Token::SquareBracketBlock => {
                    let font = font || (font_face && token == Token::CurlyBracketBlock);
                    self.block(input, |reader, inner| {
                        if depth < MOST_BLOCKS {
                            reader.read(inner, font, depth + 1);
                        }
                    });
                }
                _ => {}
            }
            import = false;
            if matches!(token, Token::CurlyBracketBlock | Token::Semicolon) {
                font_face = false;
            }
        }
    }

    /// Reads the block that just opened, and goes on after it, whatever was
    /// left in it.
    fn block<'i>(
        &mut self,
        input: &mut Parser<'i, '_>,
        read: impl FnOnce(&mut Self, &mut Parser<'i, '_>),
    ) {
        let _ = input.parse_nested_block(|inner| {
            read(self, inner);
            Ok::<(), ParseError<'i, ()>>(())
        });
    }

    /// The address in a `url("…")`, from after its bracket.
    fn quoted_url(&mut self, input: &mut Parser<'_, '_>, kind: Kind) {
        input.skip_whitespace();
        let start = input.position().byte_index();
        if let Ok(Token::QuotedString(address)) = input.next().cloned() {
            self.quoted(start..input.position().byte_index(), &address, kind);
        }
    }

    /// An address in quotes; `place` has the quotes in it.
    fn quoted(&mut self, place: Range<usize>, address: &str, kind: Kind) {
        let written = self.css.get(place.clone()).unwrap_or_default();
        // The last one is missing when the file stops first.
        let closed = written.len() > 1 && written.as_bytes().first() == written.as_bytes().last();
        self.add(
            place.start + 1..place.end - usize::from(closed),
            address,
            kind,
        );
    }

    /// Keeps the address written at `place`. A picture with a font's ending
    /// is a font.
    fn add(&mut self, place: Range<usize>, address: &str, kind: Kind) {
        let Some(raw) = self.css.get(place.clone()) else {
            return;
        };
        let address = address.trim();
        let lower = address.to_ascii_lowercase();
        let path = lower.split(['?', '#']).next().unwrap_or_default();
        let kind = if kind == Kind::Picture
            && [".woff2", ".woff", ".ttf", ".otf", ".eot"]
                .iter()
                .any(|ending| path.ends_with(ending))
        {
            Kind::Font
        } else {
            kind
        };
        let own = self.every
            && !address.is_empty()
            && !address.starts_with('#')
            && !address.starts_with("//")
            && !lower.starts_with("data:")
            && !lower.contains("://")
            && !lower.starts_with("javascript:");
        let Some(host) = host_of(address).or_else(|| own.then(String::new)) else {
            return;
        };
        let start = self.offset + place.start + (raw.len() - raw.trim_start().len());
        self.found.push(Outside {
            start,
            end: start + raw.trim().len(),
            address: address.to_string(),
            host,
            kind,
        });
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn ctl(page: &str, allowed: &[String], words: &EmbedWords<'_>) -> Option<String> {
        click_to_load(page, allowed, words).unwrap()
    }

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
        let out = ctl(page, &allowed, &words).unwrap();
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
        assert!(ctl("<p>no frames</p>", &allowed, &words).is_none());
    }

    #[test]
    fn picture_lists_with_commas_in_their_addresses_are_whole() {
        let page = "<img srcset=\"https://pics.example.org/w_400,h_300/a.jpg 400w,\n\
                    https://pics.example.org/w_800,h_600/a.jpg 800w, \
                    https://more.example.net/b.jpg, own.jpg 2x\">";
        let found: Vec<String> = in_file("index.html", page)
            .into_iter()
            .map(|found| found.address)
            .collect();
        assert_eq!(
            found,
            [
                "https://pics.example.org/w_400,h_300/a.jpg",
                "https://pics.example.org/w_800,h_600/a.jpg",
                "https://more.example.net/b.jpg",
            ]
        );
        for broken in ["", ",", " , ,", "a.jpg,", ",,https://x.example.com/a.png,,"] {
            let _ = in_file("index.html", &format!("<img srcset='{broken}'>"));
        }
    }

    #[test]
    fn a_quote_written_inside_css_text_does_not_end_it() {
        let css = r#".a::after { content: "\""; } .b { background: url(https://pics.example.org/b.png); }
.c { content: "never closed
} .d { background: url('https://pics.example.net/d.png'); }"#;
        assert_eq!(
            listed("site.css", css),
            vec![
                ("pics.example.org".into(), Kind::Picture),
                ("pics.example.net".into(), Kind::Picture),
            ]
        );
    }

    #[test]
    fn an_embed_waits_whatever_its_other_attributes_hold() {
        let words = EmbedWords {
            load: "Load from {}",
            note: "{}",
        };
        let allowed = ["video.example.com".to_string()];
        for page in [
            "<iframe title=\"a < b > c\" src=\"https://video.example.com/1\"></iframe>",
            "<iframe src=\" https://video.example.com/1 \" title=\"how srcdoc works\"></iframe>",
        ] {
            let out = ctl(page, &allowed, &words).unwrap();
            assert!(
                out.contains("src=\"about:blank\" srcdoc=\"&lt;!doctype"),
                "{out}"
            );
            assert!(
                out.contains("data-bottleship-embed=\"https://video.example.com/1\""),
                "{out}"
            );
        }
        // Its own placeholder, even an empty one.
        let own = "<iframe srcdoc src=\"https://video.example.com/1\"></iframe>";
        assert!(ctl(own, &allowed, &words).is_none());
    }

    #[test]
    fn a_page_is_read_as_a_browser_reads_it() {
        // Words in a title or a text box are no tags; a drawing's own style
        // and script are read as what they are.
        let page = r#"<title><img src="https://title.example.com/a.png"></title>
<textarea><iframe src="https://box.example.com/1"></iframe></textarea>
<svg><script href="a.js"/><image href="https://pics.example.org/in.svg"/></svg>
<noscript><img src="https://plain.example.org/p.png"><style>a { background: url(https://pics.example.net/n.png) }</style></noscript>
<img alt=https://words.example.com src=https://pics.example.org/last.png>"#;
        assert_eq!(
            listed("index.html", page),
            vec![
                ("pics.example.org".into(), Kind::Picture),
                ("plain.example.org".into(), Kind::Picture),
                ("pics.example.net".into(), Kind::Picture),
                ("pics.example.org".into(), Kind::Picture),
            ]
        );
        let drawing = r#"<?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg"><title/><style><![CDATA[
@font-face { src: url(https://fonts.example.net/a) } ]]></style><image xlink:href='https://pics.example.org/b.png'/></svg>"#;
        assert_eq!(
            listed("logo.svg", drawing),
            vec![
                ("fonts.example.net".into(), Kind::Font),
                ("pics.example.org".into(), Kind::Picture),
            ]
        );
    }

    #[test]
    fn an_embed_for_browsers_without_scripts_waits_too() {
        let words = EmbedWords {
            load: "Load from {}",
            note: "{}",
        };
        let allowed = ["video.example.com".to_string()];
        let page = "<p>é</p><noscript><iframe src='https://video.example.com/1'></iframe></noscript>\
            <textarea><iframe src='https://video.example.com/2'></iframe></textarea>";
        let out = ctl(page, &allowed, &words).unwrap();
        assert!(
            out.starts_with("<p>é</p><noscript><iframe src='about:blank' srcdoc="),
            "{out}"
        );
        // Words in a text box stay as they were typed.
        assert!(
            out.ends_with(
                "<textarea><iframe src='https://video.example.com/2'></iframe></textarea>"
            ),
            "{out}"
        );
    }

    #[test]
    fn css_is_read_as_a_browser_reads_it() {
        let css = r#"@import /* why */ url(https://css.example.org/a.css) screen;
@media print { @font-face { src: local("x"), url('https://fonts.example.net/f') } .a { background: url(https://pics.example.org/b.png) } }
.c { background: image-set(url("https://pics.example.net/c.png") 1x) } } .d { background: URL(  https://pics.example.com/d.png  ) }"#;
        assert_eq!(
            listed("site.css", css),
            vec![
                ("css.example.org".into(), Kind::Style),
                ("fonts.example.net".into(), Kind::Font),
                ("pics.example.org".into(), Kind::Picture),
                ("pics.example.net".into(), Kind::Picture),
                ("pics.example.com".into(), Kind::Picture),
            ]
        );
        // Escapes are read, and the place is still all that was written.
        let css = r".a { background: url(https\:\/\/pics.example.org/a.png) }";
        let found = in_file("site.css", css);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].address, "https://pics.example.org/a.png");
        assert_eq!(
            &css[found[0].start..found[0].end],
            r"https\:\/\/pics.example.org/a.png"
        );
        // A stylesheet's own files, when asked for.
        let own: Vec<String> = css_references("a{b:url( 'x.png' )} c{d:url(#e) url(data:,f)}")
            .into_iter()
            .map(|found| found.address)
            .collect();
        assert_eq!(own, ["x.png"]);
    }

    #[test]
    fn blocks_without_end_are_read_without_trouble() {
        let last = ".z { background: url(https://pics.example.org/z.png) }";
        for open in ["(", "[", "{", "a("] {
            let _ = in_file("site.css", &open.repeat(200_000));
        }
        let deep = format!("{}{}{last}", "{".repeat(1_000), "}".repeat(1_000));
        assert_eq!(
            listed("site.css", &deep),
            vec![("pics.example.org".into(), Kind::Picture)]
        );
        for open in ["<b>", "<svg>", "<noscript>", "<a b", "<style>"] {
            let _ = in_file("index.html", &open.repeat(100_000));
        }
    }

    /// Everything that reads an upload, on `text`. What it gives has to be in
    /// `text`.
    fn read_in_every_way(text: &str) {
        let words = EmbedWords {
            load: "{}",
            note: "{}",
        };
        let allowed = ["video.example.com".to_string()];
        for path in ["index.html", "site.css"] {
            for found in in_file(path, text) {
                assert!(text.get(found.start..found.end).is_some(), "{text:?}");
            }
        }
        for found in css_references(text) {
            assert!(text.get(found.start..found.end).is_some(), "{text:?}");
        }
        for tag in tags(text) {
            for attribute in &tag.attributes {
                assert!(
                    text.get(attribute.from..attribute.after).is_some()
                        && text.get(attribute.start..attribute.end).is_some(),
                    "{text:?}"
                );
            }
        }
        let _ = ctl(text, &allowed, &words);
    }

    /// Releases stop on a panic, so no upload may cause one (2026-12-15).
    #[test]
    fn a_cut_off_or_changed_file_never_stops_the_reading() {
        let page = r#"<!doctype html><title>é & &amp;</title><!-- x --><link rel=stylesheet href="//a.example.com/é.css" integrity='x'>
<style>@import "https://b.example.com/a.css"; @font-face { src: url( 'https://c.example.com/f' ) } .ü { background: url(https\:\2f/d.example.com/p.png) }</style>
<noscript><iframe src='https://video.example.com/1?a&amp;b'></iframe></noscript><img srcset="https://e.example.com/w_1,h_2.png 1x, b.png 2x" style="background:url(//f.example.com)">
<svg><title/><style><![CDATA[a{b:url(//g.example.com)}]]></style><font color=x></svg><math><mi><annotation-xml encoding="text/html"></math>
<script>"<!--<script>"</script><iframe src=https://video.example.com/2 srcdoc></iframe><iframe src=https://video.example.com/3>"#;
        let css = r#"/* é */ @charset "x"; @import url("a.css") layer(x); @media (min-width: 1px) { .a::after { content: "\"é"; b: url(x.woff2?é#y) [c] } } <!-- u+1-f --> .b { width: calc((1px + 2e3%) * -.5); c: url( bad"url ) }"#;
        for sample in [page, css] {
            let bytes = sample.as_bytes();
            for at in 0..=bytes.len() {
                read_in_every_way(&String::from_utf8_lossy(&bytes[..at]));
                read_in_every_way(&String::from_utf8_lossy(&bytes[at..]));
            }
            for at in 0..bytes.len() {
                for other in *b"<>/\"'&\\(){} \0\xff" {
                    let mut changed = bytes.to_vec();
                    changed[at] = other;
                    read_in_every_way(&String::from_utf8_lossy(&changed));
                }
            }
        }
    }

    /// As deep as the largest file allows, on a thread with the room a
    /// server's has (2 MB).
    #[test]
    fn nesting_without_end_never_stops_the_reading() {
        let most = usize::try_from(MAX_READ_BYTES).unwrap();
        let reading = std::thread::Builder::new()
            .stack_size(2 * 1024 * 1024)
            .spawn(move || {
                for open in [
                    "<b>",
                    "<div a=1>",
                    "<svg>",
                    "<svg><title>",
                    "<math><mi>",
                    "<noscript>",
                    "<svg><noscript><style>",
                ] {
                    let _ = in_file("index.html", &open.repeat(most / open.len()));
                }
                for open in ["(", "[", "{", "a(", "url(", "@media{", "@font-face{("] {
                    let _ = in_file("site.css", &open.repeat(most / open.len()));
                    let _ = css_references(&open.repeat(most / open.len()));
                }
            })
            .unwrap();
        assert!(reading.join().is_ok());
        // As deep as the limit is read; deeper is not, but what follows is.
        let nested = |blocks: usize| {
            let css = format!(
                "{}a:url(https://in.example.com/a.png){} b{{c:url(https://after.example.com/b.png)}}",
                "{".repeat(blocks),
                "}".repeat(blocks)
            );
            listed("site.css", &css).len()
        };
        assert_eq!(nested(MOST_BLOCKS), 2);
        assert_eq!(nested(MOST_BLOCKS + 1), 1);
    }

    #[test]
    fn an_embed_written_the_way_only_a_browser_reads_waits_too() {
        let words = EmbedWords {
            load: "Load from {}",
            note: "{}",
        };
        let allowed = ["video.example.com".to_string()];
        for src in [
            "ht\ntps://video.example.com/1",
            "\x01https://video.example.com/1",
            " \thttps://video.example.com/1\r\n",
            "\\\\video.example.com/1",
            "HTTPS://Video.Example.com/1",
        ] {
            let page = format!("<iframe src=\"{src}\"></iframe>");
            let out = ctl(&page, &allowed, &words).unwrap();
            assert!(
                out.contains("src=\"about:blank\" srcdoc="),
                "{src:?}: {out}"
            );
            assert!(
                out.contains("Load from video.example.com"),
                "{src:?}: {out}"
            );
        }
        // What can't be read as a browser does is a blank frame, never a
        // frame that loads by itself, whoever the site is.
        for src in [
            "https&colon;//video.example.com/1",
            "&#47;&#47;video.example.com/1",
            "https:&#47&#x2fvideo.example.com/1",
            "https://video&#46;example.com/1",
            "https://elsewhere&#46;example.org/1",
        ] {
            let page = format!("<iframe src='{src}'></iframe>");
            assert_eq!(
                ctl(&page, &allowed, &words).unwrap(),
                "<iframe src='about:blank'></iframe>",
                "{src:?}"
            );
        }
        // Words that only look like a reference are left alone.
        let own = "<iframe src='/a?x=1&y=2&amp;z=3 &lt'></iframe><iframe src='a.html'></iframe>";
        assert!(ctl(own, &allowed, &words).is_none());
        assert_eq!(
            host_of("ht\ntps://Video.example.com/x").as_deref(),
            Some("video.example.com")
        );
        assert_eq!(
            host_of("/\\video.example.com/x").as_deref(),
            Some("video.example.com")
        );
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

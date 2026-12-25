//! Showing a table as a list, cards, a calendar or a chart on any page
//! (#523 tasks 3 and 4). A simple page types `{{block events calendar}}`; an
//! own HTML page writes `<bottleship-block table="events" view="calendar">`.
//! Both end as a [`Spec`]: this file reads them and checks them against the
//! table's fields; the drawing is in `web/pages/collection_embed.rs`.
//!
//! In own HTML pages only tables open to everyone are filled in (the same
//! rule as `/data/<name>.json`); anything else is an empty element.

use super::{Collection, FieldKind, Row};

/// The most tags filled on one page; later ones are empty.
pub const MOST_TAGS: usize = 20;
/// The longest tag, attribute value or option kept.
const LONGEST: usize = 120;
/// The longest a tag may be, from its name to its `>`. A longer one is no tag.
const LONGEST_TAG: usize = 4_096;
/// How many bytes may be read for tags that turn out to be no tag, in one
/// page; after that the rest of the page has none. (A page of `<bottleship-block `
/// without a `>` made reading it take time in proportion to its size squared.)
const MOST_WASTED: usize = 256 * 1024;
/// The most a page may grow by through the tables drawn into it.
pub const MOST_DRAWN_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    List,
    Cards,
    Calendar,
    Chart,
}

impl View {
    pub fn key(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Cards => "cards",
            Self::Calendar => "calendar",
            Self::Chart => "chart",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        [Self::List, Self::Cards, Self::Calendar, Self::Chart]
            .into_iter()
            .find(|view| view.key() == key)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Bar,
    Line,
    Total,
}

impl Shape {
    pub fn key(self) -> &'static str {
        match self {
            Self::Bar => "bar",
            Self::Line => "line",
            Self::Total => "total",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        [Self::Bar, Self::Line, Self::Total]
            .into_iter()
            .find(|shape| shape.key() == key)
    }
}

/// What a block asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spec {
    pub view: View,
    pub shape: Shape,
    /// The date field a calendar places rows by (`from=`).
    pub from: Option<String>,
    /// The date field that ends an event, so one that lasts days is on each
    /// of them (`until=`, also `end=` or `to=`).
    pub until: Option<String>,
    /// The field a chart groups by (`label=`).
    pub label: Option<String>,
    /// The field a chart adds up (`value=`); none counts rows.
    pub value: Option<String>,
}

/// Why a block can't be drawn as asked. Shown to admins only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// An option names a field the table doesn't have (or the wrong kind).
    NoSuchField,
    /// The calendar needs a date field and there is none.
    NoDateField,
    /// The chart has nothing to group by.
    NoGroupField,
}

fn clip(text: &str) -> String {
    text.chars().take(LONGEST).collect()
}

impl Spec {
    pub fn plain() -> Self {
        Self {
            view: View::List,
            shape: Shape::Bar,
            from: None,
            until: None,
            label: None,
            value: None,
        }
    }

    /// From the words after the table's name: `calendar from=start`,
    /// `chart bar label=month value=amount`. Unknown words are ignored.
    pub fn from_words(words: &str) -> Self {
        let mut spec = Self::plain();
        for word in words.split_whitespace().take(12) {
            if let Some((name, value)) = word.split_once('=') {
                spec.set(name, value);
            } else if let Some(view) = View::from_key(word) {
                spec.view = view;
            } else if let Some(shape) = Shape::from_key(word) {
                spec.shape = shape;
            }
        }
        spec
    }

    /// From a tag's attributes (names in lower case). Unknown ones are ignored.
    pub fn from_attributes(attributes: &[(String, String)]) -> Self {
        let mut spec = Self::plain();
        for (name, value) in attributes {
            spec.set(name, value);
        }
        spec
    }

    fn set(&mut self, name: &str, value: &str) {
        let value = clip(value.trim());
        match name {
            "view" => {
                if let Some(view) = View::from_key(&value) {
                    self.view = view;
                }
            }
            "chart" | "shape" => {
                if let Some(shape) = Shape::from_key(&value) {
                    self.shape = shape;
                }
            }
            "from" | "by" if !value.is_empty() => self.from = Some(value),
            "until" | "end" | "to" if !value.is_empty() => self.until = Some(value),
            "label" if !value.is_empty() => self.label = Some(value),
            "value" if !value.is_empty() && value != "count" => self.value = Some(value),
            _ => {}
        }
    }

    /// A name for this block, to keep what was drawn for it.
    pub fn key(&self) -> String {
        format!(
            "{}.{}.{}.{}.{}.{}",
            self.view.key(),
            self.shape.key(),
            self.from.as_deref().unwrap_or(""),
            self.until.as_deref().unwrap_or(""),
            self.label.as_deref().unwrap_or(""),
            self.value.as_deref().unwrap_or("")
        )
    }

    /// Checks the options against the table's fields.
    pub fn problem(&self, collection: &Collection) -> Option<Problem> {
        let named = |key: &Option<String>, fits: &dyn Fn(FieldKind) -> bool| {
            key.as_deref()
                .is_none_or(|key| collection.field(key).is_some_and(|field| fits(field.kind)))
        };
        if !named(&self.from, &|kind| kind == FieldKind::Date)
            || !named(&self.until, &|kind| kind == FieldKind::Date)
            || !named(&self.label, &super::views::can_group)
            || !named(&self.value, &FieldKind::is_amount)
        {
            return Some(Problem::NoSuchField);
        }
        match self.view {
            View::Calendar
                if !collection
                    .fields
                    .iter()
                    .any(|field| field.kind == FieldKind::Date) =>
            {
                Some(Problem::NoDateField)
            }
            View::Chart
                if !collection
                    .fields
                    .iter()
                    .any(|field| super::views::can_group(field.kind)) =>
            {
                Some(Problem::NoGroupField)
            }
            _ => None,
        }
    }
}

/// What to paste to show a table: for each view it can have, the line for a
/// simple page and the tag for an own HTML page (#523 task 6).
pub fn copy_lines(collection: &Collection) -> Vec<(View, String, String)> {
    let slug = &collection.slug;
    let has_date = collection
        .fields
        .iter()
        .any(|field| field.kind == FieldKind::Date);
    let can_chart = collection
        .fields
        .iter()
        .any(|field| super::views::can_group(field.kind));
    [View::List, View::Cards, View::Calendar, View::Chart]
        .into_iter()
        .filter(|view| match view {
            View::Calendar => has_date,
            View::Chart => can_chart,
            View::List | View::Cards => true,
        })
        .map(|view| {
            let line = if view == View::List {
                format!("{{{{block {slug}}}}}")
            } else {
                format!("{{{{block {slug} {}}}}}", view.key())
            };
            let tag = format!(
                "<bottleship-block table=\"{slug}\" view=\"{}\"></bottleship-block>",
                view.key()
            );
            (view, line, tag)
        })
        .collect()
}

/// Whether a table is there to draw, for [`fill_tags`] (borrowed: a table
/// named by many tags is read once, never copied for each).
#[derive(Clone, Copy)]
pub enum Found<'a> {
    /// Open to everyone: drawn.
    Open(&'a Collection, &'a [Row]),
    /// There, but not open to everyone: an empty element (admins get a note).
    Closed,
    Missing,
}

fn lower_at(html: &str, at: usize, word: &str) -> bool {
    html.get(at..at + word.len())
        .is_some_and(|piece| piece.eq_ignore_ascii_case(word))
}

/// Where `word` (lower case) first appears in `bytes`, whatever its case. It
/// looks at the bytes in place: copying the rest of a page for each `<script`
/// made a page full of them take quadratic time (#523 review).
fn find_ignoring_case(bytes: &[u8], word: &str) -> Option<usize> {
    let word = word.as_bytes();
    bytes
        .windows(word.len())
        .position(|piece| piece.eq_ignore_ascii_case(word))
}

/// One `<bottleship-block …>` tag found in a page.
struct Tag {
    start: usize,
    end: usize,
    attributes: Vec<(String, String)>,
}

/// The tags in `html`, in order, leaving out any inside a comment, a
/// `<script>` or a `<style>`.
fn tags(html: &str) -> Vec<Tag> {
    let mut found = Vec::new();
    let mut at = 0;
    let mut wasted = 0usize;
    while let Some(offset) = html.get(at..).and_then(|rest| rest.find('<')) {
        let start = at + offset;
        at = start + 1;
        if html
            .get(start..)
            .is_some_and(|rest| rest.starts_with("<!--"))
        {
            at = html
                .get(start + 4..)
                .and_then(|rest| rest.find("-->"))
                .map_or(html.len(), |end| start + 4 + end + 3);
        } else if lower_at(html, start, "<script") || lower_at(html, start, "<style") {
            let closer = if lower_at(html, start, "<script") {
                "</script"
            } else {
                "</style"
            };
            at = find_ignoring_case(html.as_bytes().get(start..).unwrap_or_default(), closer)
                .map_or(html.len(), |end| start + end + closer.len());
        } else if lower_at(html, start, "<bottleship-block")
            && html
                .get(start + 17..)
                .and_then(|rest| rest.chars().next())
                .is_some_and(|c| c.is_whitespace() || c == '>' || c == '/')
        {
            match read_attributes(html, start + 17) {
                Ok((attributes, end)) => {
                    found.push(Tag {
                        start,
                        end,
                        attributes,
                    });
                    at = end;
                }
                Err(Unread { looked, to_end }) => {
                    // A tag that has no end in the page has none after it
                    // either; one that is too long, or too many of them, stop
                    // the reading as well: only the first ones were meant.
                    wasted += looked;
                    if to_end || wasted > MOST_WASTED {
                        break;
                    }
                }
            }
        }
    }
    found
}

/// A tag that could not be read: how far it was looked at, and whether that
/// reached the end of the page.
struct Unread {
    looked: usize,
    to_end: bool,
}

/// Reads attributes from `from` to the closing `>`; gives them and the
/// index after the tag (and after a following `</bottleship-block>`). Never
/// looks further than [`LONGEST_TAG`] bytes.
fn read_attributes(html: &str, from: usize) -> Result<(Vec<(String, String)>, usize), Unread> {
    let bytes = html.as_bytes();
    let limit = (from + LONGEST_TAG).min(bytes.len());
    let unread = |at: usize| Unread {
        looked: at.saturating_sub(from) + 1,
        to_end: limit == bytes.len() && at >= limit,
    };
    let mut at = from;
    let mut attributes = Vec::new();
    loop {
        while at < limit
            && bytes
                .get(at)
                .is_some_and(|b| b.is_ascii_whitespace() || *b == b'/')
        {
            at += 1;
        }
        if at >= limit {
            return Err(unread(at));
        }
        if bytes.get(at) == Some(&b'>') {
            at += 1;
            break;
        }
        let name_start = at;
        while at < limit
            && bytes
                .get(at)
                .is_some_and(|b| !b.is_ascii_whitespace() && !matches!(b, b'=' | b'>' | b'/'))
        {
            at += 1;
        }
        let name = html
            .get(name_start..at)
            .ok_or_else(|| unread(at))?
            .to_ascii_lowercase();
        while at < limit && bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
            at += 1;
        }
        let mut value = String::new();
        if bytes.get(at) == Some(&b'=') {
            at += 1;
            while at < limit && bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
                at += 1;
            }
            match bytes.get(at) {
                Some(&quote @ (b'"' | b'\'')) => {
                    let begin = at + 1;
                    let Some(end) = bytes
                        .get(begin..limit)
                        .and_then(|rest| rest.iter().position(|b| *b == quote))
                        .map(|found| begin + found)
                    else {
                        return Err(unread(limit));
                    };
                    value = html.get(begin..end).ok_or_else(|| unread(end))?.to_string();
                    at = end + 1;
                }
                _ => {
                    let begin = at;
                    while at < limit
                        && bytes
                            .get(at)
                            .is_some_and(|b| !b.is_ascii_whitespace() && *b != b'>')
                    {
                        at += 1;
                    }
                    value = html.get(begin..at).ok_or_else(|| unread(at))?.to_string();
                }
            }
        }
        if attributes.len() < 12 && !name.is_empty() {
            attributes.push((name, value));
        } else if name.is_empty() {
            // A stray character: step over it so reading always moves on.
            at += 1;
        }
    }
    // An empty closing tag straight after belongs to it.
    let rest = html.get(at..).ok_or_else(|| unread(at))?;
    let trimmed = rest.trim_start();
    if trimmed.len() >= 19 && lower_at(trimmed, 0, "</bottleship-block>") {
        at += rest.len() - trimmed.len() + 19;
    }
    Ok((attributes, at))
}

/// The tables the tags in `html` name, each once (at most [`MOST_TAGS`]).
pub fn tag_slugs(html: &str) -> Vec<String> {
    let mut slugs: Vec<String> = Vec::new();
    for tag in tags(html).into_iter().take(MOST_TAGS) {
        if let Some((_, slug)) = tag.attributes.iter().find(|(name, _)| name == "table")
            && !slug.is_empty()
            && !slugs.contains(slug)
        {
            slugs.push(slug.clone());
        }
    }
    slugs
}

/// Replaces each tag with what `draw` gives for it (`None`: an empty
/// element). The rest of the page comes through byte for byte. Tags past
/// [`MOST_TAGS`] are empty elements, and so are those after the drawn tables
/// have added [`MOST_DRAWN_BYTES`] to the page.
pub fn fill_tags<'a>(
    html: &str,
    lookup: &dyn Fn(&str) -> Found<'a>,
    draw: &dyn Fn(&Found<'a>, &Spec) -> String,
) -> String {
    let mut out = String::with_capacity(html.len());
    let mut at = 0;
    let mut added = 0usize;
    for (index, tag) in tags(html).into_iter().enumerate() {
        out.push_str(html.get(at..tag.start).unwrap_or(""));
        at = tag.end;
        let slug = tag
            .attributes
            .iter()
            .find(|(name, _)| name == "table")
            .map_or("", |(_, slug)| slug.as_str());
        if index < MOST_TAGS && !slug.is_empty() && added <= MOST_DRAWN_BYTES {
            let found = lookup(slug);
            let drawn = draw(&found, &Spec::from_attributes(&tag.attributes));
            added += drawn.len();
            out.push_str(&drawn);
        } else {
            out.push_str(EMPTY);
        }
    }
    out.push_str(html.get(at..).unwrap_or(""));
    out
}

/// An SVG's `viewBox`.
pub fn view_box(width: impl std::fmt::Display, height: impl std::fmt::Display) -> String {
    format!("0 0 {width} {height}")
}

/// What an unseen table is drawn as.
pub const EMPTY: &str = "<div class=\"bs-embed\"></div>";

#[cfg(test)]
#[path = "embed_tests.rs"]
mod tests;

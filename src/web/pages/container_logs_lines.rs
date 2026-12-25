//! How the Logs tab draws its lines (C6 Task 8, from Dozzle): stack traces grouped into one
//! entry, the same entry repeated folded into one with "×12", and JSON, logfmt and access
//! lines shown readably (message first, then dimmed `key=value`). Raw shows lines as written.
//! The live follow script gets the same pieces as JSON ([`entry_json`]).

use maud::{Markup, html};

use ghostship_proto::LogLine;
use ghostship_proto::alerts::group::Grouper;
use ghostship_proto::alerts::readable::{Readable, readable};
use ghostship_proto::alerts::{LogLevel, Stream};

use crate::machines::words;

/// One entry to draw: one line, or a stack trace's lines, perhaps repeated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub at_ns: i64,
    pub error_stream: bool,
    pub level: LogLevel,
    pub lines: Vec<String>,
    /// How many times in a row it came (1 when not repeated or not folded).
    pub repeats: u32,
}

impl Shown {
    /// The CSS class of its colour, from the level the line itself names. The stream is not a
    /// level: a line on stderr that names none stays plain, and its "err" tag says which stream
    /// it came from.
    pub fn class(&self) -> &'static str {
        match self.level {
            LogLevel::Error | LogLevel::Fatal => "log-error",
            LogLevel::Warn => "log-warning",
            _ => "log-info",
        }
    }
}

fn add(out: &mut Vec<Shown>, entry: ghostship_proto::alerts::group::Entry, fold: bool) {
    let error_stream = entry.stream == Stream::Err;
    if fold
        && let Some(last) = out.last_mut()
        && last.lines == entry.lines
        && last.error_stream == error_stream
    {
        last.repeats = last.repeats.saturating_add(1);
        last.at_ns = entry.at_ns;
        return;
    }
    out.push(Shown {
        at_ns: entry.at_ns,
        error_stream,
        level: entry.level,
        lines: entry.lines,
        repeats: 1,
    });
}

/// The lines as entries, oldest first: stack traces grouped; repeats folded when `fold`.
pub fn entries(lines: &[LogLine], fold: bool) -> Vec<Shown> {
    let mut grouper = Grouper::default();
    let mut out = Vec::new();
    for line in lines {
        let stream = if line.error_stream {
            Stream::Err
        } else {
            Stream::Out
        };
        for entry in grouper.push(line.at_ns, stream, line.text.clone()) {
            add(&mut out, entry, fold);
        }
    }
    if let Some(entry) = grouper.flush() {
        add(&mut out, entry, fold);
    }
    out
}

/// What a search marks: plain text with smart case (all lower case ignores case), or a
/// regular expression when the box is ticked (smart case too). `None` when nothing is searched
/// or the expression doesn't compile (Ghostship then said why).
pub fn search_marker(search: &str, regex: bool) -> Option<regex::Regex> {
    if search.is_empty() {
        return None;
    }
    let pattern = if regex {
        search.to_owned()
    } else {
        regex::escape(search)
    };
    regex::RegexBuilder::new(&pattern)
        .case_insensitive(!search.chars().any(char::is_uppercase))
        .size_limit(ghostship_proto::alerts::text::REGEX_SIZE_LIMIT)
        .dfa_size_limit(ghostship_proto::alerts::text::REGEX_SIZE_LIMIT)
        .build()
        .ok()
}

/// `text` with what `marker` finds wrapped in `mark`.
pub fn marked(text: &str, marker: Option<&regex::Regex>) -> Markup {
    let Some(marker) = marker else {
        return html! { (text) };
    };
    let mut parts = Vec::new();
    let mut start = 0;
    for found in marker
        .find_iter(text)
        .filter(|found| !found.is_empty())
        .take(100)
    {
        parts.push((&text[start..found.start()], found.as_str()));
        start = found.end();
    }
    let rest = &text[start..];
    html! {
        @for (before, hit) in parts { (before) mark { (hit) } }
        (rest)
    }
}

/// One line's text: readable pieces, or as written.
pub fn line_text(text: &str, readable_style: bool, marker: Option<&regex::Regex>) -> Markup {
    if !readable_style {
        return marked(text, marker);
    }
    match readable(text) {
        Readable::Plain => marked(text, marker),
        Readable::Fields {
            prefix,
            message,
            fields,
        } => html! {
            @if !prefix.is_empty() { span.log-prefix { (marked(&prefix, marker)) } (words::SPACE) }
            @if let Some(message) = &message { span.log-message { (marked(message, marker)) } }
            @for (key, value) in &fields {
                (words::SPACE) span.log-field { span.log-key { (key) "=" } (marked(value, marker)) }
            }
        },
        Readable::Access {
            client,
            method,
            path,
            status,
            size,
        } => html! {
            span.log-method { (method) } (words::SPACE) span.log-message { (marked(&path, marker)) } (words::SPACE)
            span class=(crate::web::logs_bits::status_class(status)) { (status) }
            (words::SPACE) span.log-key { (words::LOGS_ACCESS_FROM) } (words::SPACE) (marked(&client, marker))
            (words::SPACE) span.log-key { (words::LOGS_ACCESS_SIZE) } (words::SPACE) (size)
        },
    }
}

/// The same entry for the live follow script: text pieces only (it uses `textContent`).
pub fn entry_json(entry: &Shown, readable_style: bool) -> serde_json::Value {
    let pieces = |text: &str| -> serde_json::Value {
        if !readable_style {
            return serde_json::json!({ "text": text });
        }
        match readable(text) {
            Readable::Plain => serde_json::json!({ "text": text }),
            Readable::Fields {
                prefix,
                message,
                fields,
            } => serde_json::json!({
                "prefix": prefix, "message": message,
                "fields": fields.iter().map(|(key, value)| [key, value]).collect::<Vec<_>>(),
            }),
            Readable::Access {
                client,
                method,
                path,
                status,
                size,
            } => serde_json::json!({
                "method": method, "message": path, "status": status,
                "fields": [[words::LOGS_ACCESS_FROM, client], [words::LOGS_ACCESS_SIZE, size]],
            }),
        }
    };
    serde_json::json!({
        "time": crate::web::pages::container_logs::time_of(entry.at_ns, false),
        "class": entry.class(),
        "err": entry.error_stream,
        "lines": entry.lines.iter().map(|line| pieces(line)).collect::<Vec<_>>(),
        "repeats": entry.repeats,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#[path = "../container_logs_lines_tests.rs"]
mod tests;

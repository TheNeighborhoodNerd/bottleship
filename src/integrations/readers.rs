//! Reading an app's answer into the one shape templates read: JSON values.
//!
//! - **JSON** as it is.
//! - **XML** (through `quick-xml`): an element becomes an object; attributes
//!   are `@name`; text is `#text`, or the element's whole value when it has
//!   nothing else; an element seen twice becomes a list.
//! - **RSS and Atom** feeds: a list of rows, each `title`, `link`,
//!   `published` (RFC 3339) and `summary`.
//! - **Calendar files** (iCalendar): a list of rows, each `summary`,
//!   `start`, `end` (RFC 3339, UTC) and `location`. Only VEVENTs are read.
//!   No package: the one Rust candidate is unmaintained (step 30's plan).
//! - **Metrics** in Prometheus's text format (and OpenMetrics), as apps
//!   serve them on `/metrics` (step 49): an object of metric names, each a
//!   list of rows `{"labels": {…}, "value": n}`, so `rows` picks a metric
//!   and `sums` adds it up. Samples that aren't finite (`NaN`, `+Inf`) are
//!   left out: JSON can't hold them. No package: the Rust parsers are tied
//!   to a client library or unmaintained, and the format is small.
//!
//! Every reader is limited (size, depth, rows) and gives `None` for an
//! answer it can't read, never a half-read one.

use serde_json::{Map, Value};

use super::Reader;

/// The deepest XML nesting read.
const MAX_DEPTH: usize = 32;
/// The most rows a feed or calendar gives.
const MAX_ROWS: usize = 500;
/// The most samples a metrics answer may have; with more it isn't read.
/// Caddy serves about 1,500, Synapse about 6,000.
const MAX_SAMPLES: usize = 20_000;
/// The most labels on one sample, and the longest name or label value.
const MAX_LABELS: usize = 32;
const MAX_NAME: usize = 256;
const MAX_LABEL_VALUE: usize = 1024;

pub fn read(reader: Reader, text: &str) -> Option<Value> {
    match reader {
        Reader::Json => serde_json::from_str(text).ok(),
        Reader::Xml => xml(text),
        Reader::Rss => feed(&xml(text)?),
        Reader::Calendar => calendar(text),
        Reader::Metrics => metrics(text),
        // Never read from text: the websocket gives its answer directly.
        Reader::Warrior => None,
    }
}

/// The five XML entities and numeric ones; anything else is dropped.
fn entity(name: &str) -> Option<char> {
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => number.parse().ok()?,
            };
            char::from_u32(code)
        }
    }
}

struct Element {
    name: String,
    map: Map<String, Value>,
    text: String,
}

impl Element {
    fn new(start: &quick_xml::events::BytesStart<'_>) -> Option<Self> {
        let name = start.local_name().as_ref().to_string();
        let mut map = Map::new();
        for attribute in start.attributes() {
            let attribute = attribute.ok()?;
            let key = attribute.key.local_name().as_ref().to_string();
            let value = attribute
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .ok()?
                .into_owned();
            map.insert(format!("@{key}"), Value::String(value));
        }
        Some(Self {
            name,
            map,
            text: String::new(),
        })
    }

    /// Its value: text alone, or an object.
    fn finish(mut self) -> (String, Value) {
        let text = self.text.trim().to_string();
        if self.map.is_empty() {
            return (self.name, Value::String(text));
        }
        if !text.is_empty() {
            self.map.insert("#text".into(), Value::String(text));
        }
        (self.name, Value::Object(self.map))
    }
}

fn add_child(map: &mut Map<String, Value>, name: String, value: Value) {
    match map.get_mut(&name) {
        None => {
            map.insert(name, value);
        }
        Some(Value::Array(items)) => items.push(value),
        Some(existing) => {
            let first = existing.take();
            *existing = Value::Array(vec![first, value]);
        }
    }
}

/// XML into JSON-like values: `{ "rss": { "channel": { "item": [...] } } }`.
pub fn xml(text: &str) -> Option<Value> {
    use quick_xml::events::Event;
    let mut reader = quick_xml::Reader::from_str(text);
    reader.config_mut().trim_text(false);
    let mut stack: Vec<Element> = Vec::new();
    let mut root = Map::new();
    loop {
        match reader.read_event().ok()? {
            Event::Start(start) => {
                if stack.len() >= MAX_DEPTH {
                    return None;
                }
                stack.push(Element::new(&start)?);
            }
            Event::Empty(start) => {
                let (name, value) = Element::new(&start)?.finish();
                match stack.last_mut() {
                    Some(parent) => add_child(&mut parent.map, name, value),
                    None => add_child(&mut root, name, value),
                }
            }
            Event::Text(text) => {
                if let Some(here) = stack.last_mut() {
                    here.text.push_str(&text.xml10_content());
                }
            }
            Event::CData(data) => {
                if let Some(here) = stack.last_mut() {
                    here.text.push_str(&data.xml10_content());
                }
            }
            Event::GeneralRef(reference) => {
                if let Some(here) = stack.last_mut()
                    && let Some(character) = entity(&reference)
                {
                    here.text.push(character);
                }
            }
            Event::End(_) => {
                let (name, value) = stack.pop()?.finish();
                match stack.last_mut() {
                    Some(parent) => add_child(&mut parent.map, name, value),
                    None => add_child(&mut root, name, value),
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if !stack.is_empty() || root.is_empty() {
        return None;
    }
    Some(Value::Object(root))
}

/// A list, whether the XML had one item or several.
fn many(value: Option<&Value>) -> Vec<&Value> {
    match value {
        None => Vec::new(),
        Some(Value::Array(items)) => items.iter().collect(),
        Some(one) => vec![one],
    }
}

fn text_of(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Object(map)) => map
            .get("#text")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        _ => String::new(),
    }
}

/// RFC 2822 (RSS) or RFC 3339 (Atom) as RFC 3339 UTC, or empty.
fn feed_date(text: &str) -> String {
    let text = text.trim();
    let parsed = text.parse::<jiff::Timestamp>().ok().or_else(|| {
        jiff::fmt::rfc2822::parse(text)
            .ok()
            .map(|zoned| zoned.timestamp())
    });
    parsed.map(|at| at.to_string()).unwrap_or_default()
}

/// The most letters of a summary that are read: a tile shows a line or two,
/// and some feeds hold whole articles.
const MOST_SUMMARY: usize = 4_000;

/// A feed's summary as plain words: its HTML tags gone, its codes as the
/// letters they mean, and every gap one space.
fn plain(html: &str) -> String {
    let mut words = String::new();
    let mut in_tag = false;
    let mut letters = html.chars().take(MOST_SUMMARY).peekable();
    while let Some(letter) = letters.next() {
        // "Temp < 5 today" is no tag.
        let opens = letters
            .peek()
            .is_some_and(|next| next.is_ascii_alphabetic() || matches!(next, '/' | '!' | '?'));
        match letter {
            '<' if opens => {
                in_tag = true;
                words.push(' ');
            }
            '>' if in_tag => in_tag = false,
            _ if in_tag => {}
            _ => words.push(letter),
        }
    }
    let words = crate::homepage::unescaped(&words);
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// RSS 2.0 (`rss.channel.item`) or Atom (`feed.entry`) as rows.
fn feed(document: &Value) -> Option<Value> {
    let mut rows = Vec::new();
    if let Some(channel) = document.pointer("/rss/channel") {
        let named = Value::String(plain(&text_of(channel.get("title"))));
        for item in many(channel.get("item")).into_iter().take(MAX_ROWS) {
            let mut row = Map::new();
            row.insert("feed".into(), named.clone());
            row.insert("title".into(), Value::String(text_of(item.get("title"))));
            row.insert("link".into(), Value::String(text_of(item.get("link"))));
            row.insert(
                "published".into(),
                Value::String(feed_date(&text_of(item.get("pubDate")))),
            );
            row.insert(
                "summary".into(),
                Value::String(plain(&text_of(item.get("description")))),
            );
            rows.push(Value::Object(row));
        }
    } else {
        let feed = document.get("feed")?;
        let named = Value::String(plain(&text_of(feed.get("title"))));
        for entry in many(feed.get("entry")).into_iter().take(MAX_ROWS) {
            let link = many(entry.get("link"))
                .into_iter()
                .find_map(|link| link.get("@href").and_then(Value::as_str))
                .unwrap_or("")
                .to_string();
            let date = text_of(entry.get("published").or_else(|| entry.get("updated")));
            let mut row = Map::new();
            row.insert("feed".into(), named.clone());
            row.insert("title".into(), Value::String(text_of(entry.get("title"))));
            row.insert("link".into(), Value::String(link));
            row.insert("published".into(), Value::String(feed_date(&date)));
            row.insert(
                "summary".into(),
                Value::String(plain(&text_of(
                    entry.get("summary").or_else(|| entry.get("content")),
                ))),
            );
            rows.push(Value::Object(row));
        }
    }
    Some(Value::Array(rows))
}

/// iCalendar text values: `\n`, `\,`, `\;` and `\\`.
fn ical_text(value: &str) -> String {
    let mut out = String::new();
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n' | 'N') => out.push('\n'),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// `20261123T010000Z`, `20261123T010000` (with a TZID, or floating: read as
/// UTC) or `20261123` (all day: midnight UTC) as RFC 3339 UTC.
fn ical_moment(params: &str, value: &str) -> Option<String> {
    let value = value.trim();
    let zone = params
        .split(';')
        .find_map(|param| param.strip_prefix("TZID="))
        .map(|zone| zone.trim_matches('"'));
    if value.len() == 8 {
        let date = jiff::civil::Date::strptime("%Y%m%d", value).ok()?;
        return Some(
            date.at(0, 0, 0, 0)
                .to_zoned_datetime(jiff::tz::TimeZone::UTC)
                .ok()?
                .timestamp()
                .to_string(),
        );
    }
    let (local, utc) = match value.strip_suffix('Z') {
        Some(local) => (local, true),
        None => (value, false),
    };
    let civil = jiff::civil::DateTime::strptime("%Y%m%dT%H%M%S", local).ok()?;
    let zone = match (utc, zone) {
        (true, _) | (false, None) => jiff::tz::TimeZone::UTC,
        (false, Some(name)) => jiff::tz::TimeZone::get(name).ok()?,
    };
    Some(civil.to_zoned_datetime(zone).ok()?.timestamp().to_string())
}

/// VEVENTs as rows.
pub fn calendar(text: &str) -> Option<Value> {
    if !text.trim_start().starts_with("BEGIN:VCALENDAR") {
        return None;
    }
    // Unfold: a line starting with a space or tab continues the one before.
    let mut lines: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        if let Some(rest) = raw.strip_prefix([' ', '\t']) {
            lines.last_mut()?.push_str(rest);
        } else {
            lines.push(raw.to_string());
        }
    }
    let mut rows = Vec::new();
    let mut event: Option<Map<String, Value>> = None;
    for line in lines {
        if line == "BEGIN:VEVENT" {
            event = Some(Map::new());
            continue;
        }
        if line == "END:VEVENT" {
            if let Some(done) = event.take()
                && done.contains_key("start")
                && rows.len() < MAX_ROWS
            {
                rows.push(Value::Object(done));
            }
            continue;
        }
        let Some(row) = event.as_mut() else {
            continue;
        };
        let Some((head, value)) = line.split_once(':') else {
            continue;
        };
        let (name, params) = head.split_once(';').unwrap_or((head, ""));
        match name.to_ascii_uppercase().as_str() {
            "SUMMARY" => {
                row.insert("summary".into(), Value::String(ical_text(value)));
            }
            "LOCATION" => {
                row.insert("location".into(), Value::String(ical_text(value)));
            }
            "DTSTART" => {
                if let Some(at) = ical_moment(params, value) {
                    row.insert("start".into(), Value::String(at));
                }
            }
            "DTEND" => {
                if let Some(at) = ical_moment(params, value) {
                    row.insert("end".into(), Value::String(at));
                }
            }
            _ => {}
        }
    }
    Some(Value::Array(rows))
}

/// Prometheus's text format: `name{label="value",…} value [timestamp]`,
/// with `#` lines (`HELP`, `TYPE`, OpenMetrics' `EOF`) skipped. A line that
/// can't be read means the answer isn't metrics (a sign-in page, say), so
/// nothing is read from it. An answer with no samples isn't either.
pub fn metrics(text: &str) -> Option<Value> {
    let mut found: Map<String, Value> = Map::new();
    let mut samples = 0usize;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        samples += 1;
        if samples > MAX_SAMPLES {
            return None;
        }
        let (name, labels, value) = sample(line)?;
        let Some(value) = value.and_then(serde_json::Number::from_f64) else {
            continue;
        };
        let mut row = Map::new();
        row.insert("labels".into(), Value::Object(labels));
        row.insert("value".into(), Value::Number(value));
        match found
            .entry(name)
            .or_insert_with(|| Value::Array(Vec::new()))
        {
            Value::Array(rows) => rows.push(Value::Object(row)),
            _ => return None,
        }
    }
    if samples == 0 {
        return None;
    }
    Some(Value::Object(found))
}

/// One sample line: its metric name, labels and value (`None` for a value
/// that isn't finite). `None` overall for a line that isn't a sample.
fn sample(line: &str) -> Option<(String, Map<String, Value>, Option<f64>)> {
    let name_end = line
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == ':'))
        .unwrap_or(line.len());
    let name = &line[..name_end];
    if name.is_empty() || name.len() > MAX_NAME || name.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let mut rest = &line[name_end..];
    let mut labels = Map::new();
    if let Some(inside) = rest.strip_prefix('{') {
        rest = read_labels(inside, &mut labels)?;
    }
    // After the value may come a timestamp, and in OpenMetrics an exemplar
    // (` # {…} 1.0`); only the value is kept.
    let value = rest.split_whitespace().next()?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let value: f64 = match value {
        "+Inf" | "Inf" => f64::INFINITY,
        "-Inf" => f64::NEG_INFINITY,
        "NaN" => f64::NAN,
        number
            if number
                .bytes()
                .all(|b| b.is_ascii_digit() || b"+-.eE".contains(&b)) =>
        {
            number.parse().ok()?
        }
        _ => return None,
    };
    Some((name.to_string(), labels, value.is_finite().then_some(value)))
}

/// The labels after `{`, up to and including `}`: `a="1",b="x\"y"`, with
/// the format's three escapes (`\\`, `\"`, `\n`) and an allowed comma
/// before `}`. Gives what comes after the `}`.
fn read_labels<'a>(text: &'a str, labels: &mut Map<String, Value>) -> Option<&'a str> {
    let mut rest = text.trim_start();
    loop {
        if let Some(after) = rest.strip_prefix('}') {
            return Some(after);
        }
        let name_end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))?;
        let name = &rest[..name_end];
        if name.is_empty()
            || name.len() > MAX_NAME
            || name.starts_with(|c: char| c.is_ascii_digit())
        {
            return None;
        }
        rest = rest[name_end..].trim_start().strip_prefix('=')?;
        rest = rest.trim_start().strip_prefix('"')?;
        let mut value = String::new();
        let mut chars = rest.char_indices();
        let end = loop {
            match chars.next()? {
                (at, '"') => break at,
                (_, '\\') => match chars.next()?.1 {
                    'n' => value.push('\n'),
                    other @ ('\\' | '"') => value.push(other),
                    _ => return None,
                },
                (_, '\n') => return None,
                (_, other) => value.push(other),
            }
            if value.len() > MAX_LABEL_VALUE {
                return None;
            }
        };
        if labels.len() >= MAX_LABELS
            || labels
                .insert(name.to_string(), Value::String(value))
                .is_some()
        {
            return None;
        }
        rest = rest[end + 1..].trim_start();
        if let Some(after) = rest.strip_prefix(',') {
            rest = after.trim_start();
        } else if !rest.starts_with('}') {
            return None;
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn xml_becomes_values() {
        let found = xml(r#"<?xml version="1.0"?><MediaContainer size="2"><Video title="A &amp; B"/><Video title="C"><Media id="1">x &lt; y</Media></Video></MediaContainer>"#).unwrap();
        assert_eq!(found.pointer("/MediaContainer/@size").unwrap(), "2");
        assert_eq!(
            found.pointer("/MediaContainer/Video/0/@title").unwrap(),
            "A & B"
        );
        assert_eq!(
            found
                .pointer("/MediaContainer/Video/1/Media/#text")
                .unwrap(),
            "x < y"
        );
        assert!(xml("<a><b></a>").is_none());
        assert!(xml("").is_none());
        let deep = "<a>".repeat(40) + &"</a>".repeat(40);
        assert!(xml(&deep).is_none(), "too deep");
    }

    #[test]
    fn rss_and_atom_become_rows() {
        let rss = r#"<rss version="2.0"><channel><title>T</title>
            <item><title>One</title><link>https://a/1</link><pubDate>Wed, 18 Nov 2026 07:00:00 +0000</pubDate><description><![CDATA[<b>Hi</b>]]></description></item>
            <item><title>Two</title></item></channel></rss>"#;
        let rows = read(Reader::Rss, rss).unwrap();
        assert_eq!(rows[0]["title"], "One");
        assert_eq!(rows[0]["published"], "2026-11-18T07:00:00Z");
        assert_eq!(rows[0]["summary"], "Hi");
        assert_eq!(
            plain("<p>Temp < 5 today</p><br/>a &lt;b&gt;<!-- x --> c"),
            "Temp < 5 today a <b> c"
        );
        assert_eq!(rows[1]["published"], "");
        let atom = r#"<feed xmlns="http://www.w3.org/2005/Atom"><entry><title>E</title><link href="https://b/e"/><updated>2026-11-18T08:00:00Z</updated></entry></feed>"#;
        let rows = read(Reader::Rss, atom).unwrap();
        assert_eq!(rows[0]["link"], "https://b/e");
        assert_eq!(rows[0]["published"], "2026-11-18T08:00:00Z");
        assert!(read(Reader::Rss, "<html/>").is_none());
    }

    #[test]
    fn calendar_events_become_rows() {
        let ics = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nSUMMARY:Bin day\\, green\r\nDTSTART:20261123T010000Z\r\nDTEND;TZID=Europe/London:20261123T020000\r\nLOCATION:Out\r\n side\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nSUMMARY:All day\r\nDTSTART;VALUE=DATE:20261125\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nSUMMARY:No start\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let rows = calendar(ics).unwrap();
        let rows = rows.as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["summary"], "Bin day, green");
        assert_eq!(rows[0]["start"], "2026-11-23T01:00:00Z");
        assert_eq!(rows[0]["end"], "2026-11-23T02:00:00Z");
        assert_eq!(rows[0]["location"], "Outside");
        assert_eq!(rows[1]["start"], "2026-11-25T00:00:00Z");
        assert!(calendar("not a calendar").is_none());
    }

    #[test]
    fn metrics_become_rows_by_name() {
        let text = "# HELP caddy_http_requests_total Counter of requests.\n\
# TYPE caddy_http_requests_total counter\n\
caddy_http_requests_total{code=\"200\",server=\"srv0\"} 1027\n\
caddy_http_requests_total{code=\"500\",server=\"srv0\",} 3 1700000000000\n\
process_resident_memory_bytes 2.1495808e+07\n\
go_gc_duration_seconds{quantile=\"1\"} NaN\n\
http_request_size_bytes_bucket{le=\"+Inf\"} 12\n\
odd{path=\"C:\\\\x\",say=\"a \\\"b\\\"\\nc\"} -1.5\n\
# EOF\n";
        let found = read(Reader::Metrics, text).unwrap();
        let requests = found["caddy_http_requests_total"].as_array().unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0]["labels"]["code"], "200");
        assert_eq!(requests[0]["value"], 1027.0);
        assert_eq!(requests[1]["labels"]["server"], "srv0");
        assert_eq!(requests[1]["value"], 3.0, "the timestamp isn't the value");
        assert_eq!(
            found["process_resident_memory_bytes"][0]["value"],
            21_495_808.0
        );
        assert!(
            found.get("go_gc_duration_seconds").is_none(),
            "NaN is left out"
        );
        assert_eq!(
            found["http_request_size_bytes_bucket"][0]["labels"]["le"],
            "+Inf"
        );
        assert_eq!(found["odd"][0]["labels"]["path"], "C:\\x");
        assert_eq!(found["odd"][0]["labels"]["say"], "a \"b\"\nc");
        assert_eq!(found["odd"][0]["value"], -1.5);
    }

    #[test]
    fn what_isnt_metrics_isnt_read() {
        for text in [
            "",
            "# only comments\n",
            "<!doctype html><html>Sign in</html>",
            "up{job=\"a\" 1",
            "up{job=\"a\"} one",
            "up{job=\"a\",job=\"b\"} 1",
            "up{job=\"a\\q\"} 1",
            "up{job=a} 1",
            "1up 1",
            "up",
            "up{}1",
        ] {
            assert!(metrics(text).is_none(), "{text:?}");
        }
        let many = "up 1\n".repeat(MAX_SAMPLES + 1);
        assert!(metrics(&many).is_none(), "too many samples");
        assert!(metrics(&"up 1\n".repeat(MAX_SAMPLES)).is_some());
        let long = format!("up{{a=\"{}\"}} 1", "x".repeat(MAX_LABEL_VALUE + 1));
        assert!(metrics(&long).is_none(), "a label value too long");
        assert!(metrics("up{} 1").is_some(), "empty braces are allowed");
    }
}

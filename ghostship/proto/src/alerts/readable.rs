//! A log line made easier to read (C6 Task 8, Dozzle's "readable" lines): JSON and logfmt
//! lines as their message first, then the other fields as `key=value`; web server access lines
//! as client, method, path, status and size. Anything else stays as it is. Shared so Bottleship's
//! page and its live follow draw lines the same way.

use serde_json::{Map, Value};

use super::level::strip_timestamp;
use super::parse::logfmt;

/// The most fields shown after the message.
pub const MAX_FIELDS: usize = 30;
/// The longest field value shown.
pub const MAX_VALUE: usize = 200;

/// Field names that hold a line's message, in the order looked for.
const MESSAGE_KEYS: [&str; 6] = ["msg", "message", "MESSAGE", "log", "text", "event"];

/// How a line reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Readable {
    /// Not something to take apart: shown as written.
    Plain,
    /// JSON or logfmt: the message (if any) and the other fields.
    Fields {
        /// Any text before the JSON (`2026-12-13 ERROR {..}`).
        prefix: String,
        message: Option<String>,
        fields: Vec<(String, String)>,
    },
    /// A web server's access line (common or combined log format).
    Access {
        client: String,
        method: String,
        path: String,
        status: u16,
        size: String,
    },
}

fn cut(text: &str) -> String {
    if text.chars().count() <= MAX_VALUE {
        return text.to_owned();
    }
    text.chars().take(MAX_VALUE).chain(['…']).collect()
}

fn shown(value: &Value) -> String {
    match value {
        Value::String(text) => cut(text),
        Value::Null => "null".to_owned(),
        other => cut(&other.to_string()),
    }
}

fn split_message(mut pairs: Vec<(String, String)>) -> (Option<String>, Vec<(String, String)>) {
    let found = MESSAGE_KEYS
        .iter()
        .find_map(|key| pairs.iter().position(|(name, _)| name == key));
    let message = found.map(|index| pairs.remove(index).1);
    pairs.truncate(MAX_FIELDS);
    (message, pairs)
}

/// A JSON object, alone or after some text (at most 256 characters of it), with that text.
fn json_object(line: &str) -> Option<(String, Map<String, Value>)> {
    let line = line.trim_end();
    if !line.ends_with('}') {
        return None;
    }
    let start = line.find('{')?;
    if start > 256 || (start > 0 && !matches!(line.as_bytes()[start - 1], b' ' | b'\t')) {
        return None;
    }
    let Ok(Value::Object(object)) = serde_json::from_str::<Value>(&line[start..]) else {
        return None;
    };
    Some((line[..start].trim().to_owned(), object))
}

/// `1.2.3.4 - - [13/Dec/2026:10:00:00 +0000] "GET /path HTTP/1.1" 200 512 ...`
fn access(line: &str) -> Option<Readable> {
    let (client, rest) = line.split_once(' ')?;
    let open = rest.find('[')?;
    let close = rest[open..].find(']')? + open;
    let after = rest[close + 1..].trim_start().strip_prefix('"')?;
    let end = after.find('"')?;
    let mut request = after[..end].split(' ');
    let method = request.next()?;
    let path = request.next()?;
    if method.is_empty()
        || !method.chars().all(|c| c.is_ascii_uppercase())
        || !path.starts_with('/')
    {
        return None;
    }
    let mut numbers = after[end + 1..].split_whitespace();
    let status: u16 = numbers
        .next()?
        .parse()
        .ok()
        .filter(|code| (100..600).contains(code))?;
    let size = numbers.next().unwrap_or("-");
    Some(Readable::Access {
        client: cut(client),
        method: method.to_owned(),
        path: cut(path),
        status,
        size: cut(size),
    })
}

/// How `line` reads (its own leading timestamp left out of the fields).
pub fn readable(line: &str) -> Readable {
    let text = strip_timestamp(line);
    if let Some(found) = access(&text) {
        return found;
    }
    if let Some((prefix, object)) = json_object(&text) {
        let pairs = object
            .iter()
            .map(|(key, value)| (cut(key), shown(value)))
            .collect();
        let (message, fields) = split_message(pairs);
        return Readable::Fields {
            prefix: cut(&prefix),
            message,
            fields,
        };
    }
    if let Some(pairs) = logfmt(&text) {
        let pairs = pairs
            .into_iter()
            .map(|(key, value)| (cut(&key), cut(&value)))
            .collect();
        let (message, fields) = split_message(pairs);
        return Readable::Fields {
            prefix: String::new(),
            message,
            fields,
        };
    }
    Readable::Plain
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn json_line_reads_message_first() {
        let read = readable(r#"{"level":"error","msg":"disk nearly full","n":5110,"ok":false}"#);
        assert_eq!(
            read,
            Readable::Fields {
                prefix: String::new(),
                message: Some("disk nearly full".into()),
                fields: vec![
                    ("level".into(), "error".into()),
                    ("n".into(), "5110".into()),
                    ("ok".into(), "false".into()),
                ],
            }
        );
    }

    #[test]
    fn logfmt_and_prefixed_json_read_too() {
        let read =
            readable(r#"time="2026-12-14T01:18:37Z" level="info" method="GET" status="200""#);
        let Readable::Fields {
            message, fields, ..
        } = read.clone()
        else {
            panic!("{read:?}")
        };
        assert_eq!(message, None);
        assert_eq!(fields.len(), 4);
        let read = readable(r#"ERROR worker {"message":"queue closed","job":7}"#);
        let Readable::Fields {
            prefix, message, ..
        } = read.clone()
        else {
            panic!("{read:?}")
        };
        assert_eq!(prefix, "ERROR worker");
        assert_eq!(message.as_deref(), Some("queue closed"));
    }

    #[test]
    fn access_lines_read_as_request_and_status() {
        let read = readable(
            r#"10.0.0.1 - - [14/Dec/2026:01:18:37 +0000] "GET /orders/3403 HTTP/1.1" 200 512 "-" "curl/8""#,
        );
        assert_eq!(
            read,
            Readable::Access {
                client: "10.0.0.1".into(),
                method: "GET".into(),
                path: "/orders/3403".into(),
                status: 200,
                size: "512".into(),
            }
        );
    }

    #[test]
    fn plain_text_stays_plain_and_long_values_are_cut() {
        assert_eq!(
            readable("INFO request 5108 served in 12ms"),
            Readable::Plain
        );
        let long = format!(r#"{{"msg":"{}"}}"#, "x".repeat(500));
        let Readable::Fields { message, .. } = readable(&long) else {
            panic!()
        };
        assert_eq!(message.unwrap().chars().count(), MAX_VALUE + 1);
    }
}

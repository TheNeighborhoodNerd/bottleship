//! The two shapes of a log line besides JSON and plain text, read as Dozzle 11.6.4 reads them:
//! `key=value` (logfmt) and text followed by a JSON object (zap's console encoder).

use serde_json::{Map, Value};

use super::level::{LogLevel, from_text, normalize, strip_timestamp};

/// The longest text allowed before a trailing JSON object.
const MAX_JSON_PREFIX: usize = 256;

/// `key=value key2="quoted value"` as pairs (any spaces or tabs between them), or `None` when
/// the line isn't logfmt.
pub fn logfmt(line: &str) -> Option<Vec<(String, String)>> {
    let bytes = line.as_bytes();
    let mut pairs = Vec::new();
    let (mut start, mut key, mut in_key, mut quoted, mut escaping) = (0, "", true, false, false);
    for (i, &byte) in bytes.iter().enumerate() {
        if in_key {
            if byte == b'=' {
                if start >= i {
                    return None;
                }
                key = &line[start..i];
                in_key = false;
                start = i + 1;
            } else if matches!(byte, b' ' | b'\t') {
                if i > start {
                    return None;
                }
                // More spaces or tabs before a key aren't part of its name.
                if i == start {
                    start = i + 1;
                }
            }
        } else if quoted {
            if escaping {
                escaping = false;
            } else if byte == b'\\' {
                escaping = true;
            } else if byte == b'"' {
                let raw = &line[start - 1..=i];
                let value = serde_json::from_str::<String>(raw)
                    .unwrap_or_else(|_| line[start..i].to_owned());
                pairs.push((key.to_owned(), value));
                quoted = false;
                in_key = true;
                start = i + 2;
            }
        } else if byte == b'"' {
            quoted = true;
            start = i + 1;
        } else if matches!(byte, b' ' | b'\t') {
            pairs.push((key.to_owned(), line[start..i].to_owned()));
            in_key = true;
            start = i + 1;
        }
    }
    if quoted {
        return None;
    }
    if in_key {
        if start < line.len() {
            return None;
        }
    } else {
        pairs.push((key.to_owned(), line.get(start..).unwrap_or("").to_owned()));
    }
    (!pairs.is_empty()).then_some(pairs)
}

/// "text, then a JSON object" (zap's console encoder): the object, plus a `level` (and `msg`)
/// taken from the text before it when the object has none.
pub fn prefixed_json(line: &str) -> Option<Map<String, Value>> {
    if line.len() < 3 || !line.ends_with('}') {
        return None;
    }
    let start = line.find('{')?;
    if !(1..=MAX_JSON_PREFIX).contains(&start)
        || !matches!(line.as_bytes()[start - 1], b' ' | b'\t')
    {
        return None;
    }
    let prefix = line[..start].trim();
    let prefix = strip_timestamp(prefix);
    let prefix = prefix.trim();
    if prefix.is_empty() {
        return None;
    }
    let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(&line[start..]) else {
        return None;
    };
    let mut level = None;
    let mut words = Vec::new();
    for part in prefix
        .split('\t')
        .map(str::trim)
        .filter(|part| !part.is_empty())
    {
        if level.is_none() && words.is_empty() {
            let found = normalize(part);
            if found != LogLevel::Unknown {
                level = Some(found);
                continue;
            }
        }
        words.push(part);
    }
    let level = level.or_else(|| Some(from_text(prefix)).filter(|l| *l != LogLevel::Unknown));
    let mut out = Map::new();
    if let Some(level) = level
        && !fields.contains_key("level")
    {
        out.insert("level".into(), Value::String(level.word().into()));
    }
    if !words.is_empty() && !fields.contains_key("msg") {
        out.insert("msg".into(), Value::String(words.join(" ")));
    }
    out.extend(fields);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::level::guess;

    fn pairs(expected: &[(&str, &str)]) -> Option<Vec<(String, String)>> {
        Some(
            expected
                .iter()
                .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
                .collect(),
        )
    }

    #[test]
    fn extra_spaces_and_tabs_between_fields() {
        assert_eq!(
            logfmt(" level=info  msg=\"hello world\"  count=3  "),
            pairs(&[("level", "info"), ("msg", "hello world"), ("count", "3")])
        );
        assert_eq!(
            logfmt("\tlevel=warn\tmsg=\"retry later\"\t count=3\t"),
            pairs(&[("level", "warn"), ("msg", "retry later"), ("count", "3")])
        );
        assert_eq!(logfmt("   "), None);
        assert_eq!(logfmt("\t"), None);
        assert_eq!(logfmt("a=1\tplain words"), None);
        for line in ["time=1  level=error msg=x", "time=1\tlevel=error\tmsg=x"] {
            assert_eq!(guess(line), LogLevel::Error, "{line:?}");
        }
    }
}

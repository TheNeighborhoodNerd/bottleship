//! The words an integration shows, filled in from an app's answer.
//!
//! A template is text with `{…}` placeholders. A placeholder is a path into
//! the answer (`series.title`, `queries.blocked`, `items.0.name`) followed by
//! modifiers from a fixed list, each after a `|`:
//!
//! | Modifier | What it does |
//! |---|---|
//! | `02` | a whole number, at least two digits (`7` → `07`) |
//! | `count` | a number of 0 or more, rounded to a whole one |
//! | `grouped` | a whole number with thousands commas (`7311` → `7,311`) |
//! | `tenths` | a number as `13.9` (rounded, 0 to 100) |
//! | `round` | a number rounded to a whole one, below 0 too (`-2.6` → `-3`) |
//! | `decimal` | a number rounded to one decimal, below 0 too (`-3.4`, `5.0`) |
//! | `word:<prefix>` | the file's own word `<prefix>_<value>` (`word:wmo` with 3 → the word `wmo_3`); capitals as small letters, `_` as `-` |
//! | `percent_of:<path>` | this number as a whole percent of another (0 to 100) |
//! | `not:<words>` | missing if it is exactly these words (`not:TBA`) |
//! | `is:<words>` | nothing, but missing unless it is exactly these words |
//! | `starts:<words>` | nothing, but missing unless it starts with these words (`starts:2.`) |
//! | `not_starts:<words>` | nothing, but missing when it starts with these words (`not_starts:Europe/`) |
//! | `band:<prefix>` | the number rounded, then the file's word `<prefix>_<n>` with the largest `n` at or below it (`band:uv` with 6.2 → the word `uv_6`), as plain text, never filled in again; 1 to 16 bands, or the file is refused |
//! | `or:<words>` | these words when the value is missing |
//! | `true` | nothing, but missing unless the value is `true` |
//! | `string` | a text value, even an empty one |
//! | `maybe` | nothing when missing, instead of failing |
//! | `moment` | missing unless it is a date and time |
//! | `present` | nothing, but missing unless the value is there (any kind) |
//! | `size` | bytes as `1.2 GB` (1024-based, like Sonarr and qBittorrent); `size:kb`, `size:mb` when the app counts in those |
//! | `speed` | bytes a second as `12.4 MB/s`; `speed:kb`, `speed:mb` likewise |
//! | `duration` | seconds as `3 h 20 min` (the two largest units); `duration:ms` for milliseconds |
//! | `money:<code>` | a number as money in that currency (`money:USD` → `$1,240.50`) |
//! | `money_in:<path>` | the same, with the three-letter currency code at that path in the row |
//!
//! A missing value (absent, `null`, or empty text) makes the whole template
//! fail, which is how a line's optional parts drop out. Nothing here runs
//! code: unknown modifiers are refused when the file is read ([`check`]).

use std::borrow::Cow;

use serde_json::Value;

/// Why a template was refused when the file was read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BadTemplate(pub String);

const MODIFIERS: [&str; 25] = [
    "02",
    "count",
    "grouped",
    "tenths",
    "true",
    "string",
    "maybe",
    "moment",
    "percent_of",
    "not",
    "present",
    "is",
    "size",
    "speed",
    "duration",
    "money",
    "money_in",
    "starts",
    "round",
    "decimal",
    "word",
    "band",
    "not_starts",
    // For a picture's path (widget faces, part 4): the value percent-encoded,
    // so it can never add a `/`, `?`, `#` or `%` of its own.
    "encode",
    // Keeps a value only if it is Plex's own artwork path
    // (`/library/metadata/5/thumb/17`): never an address elsewhere, which
    // Plex's resizer would fetch (review, 2026-11-30).
    "artwork",
];

/// The modifiers this version knows, for a refusal: in the order of the
/// table above (`or` too, which is matched apart).
fn known_list() -> String {
    let mut names: Vec<&str> = MODIFIERS.to_vec();
    names.push("or");
    names.join(", ")
}

/// The most placeholders in one template (review, 2026-11-18).
const MAX_PLACEHOLDERS: usize = 16;

/// Checks a template's shape once, when the integration is read.
pub fn check(template: &str) -> Result<(), BadTemplate> {
    let bad = |why: &str| Err(BadTemplate(format!("{why}: {template}")));
    if template.chars().count() > 300 {
        return bad("too long");
    }
    if template.matches('{').count() > MAX_PLACEHOLDERS {
        return bad("too many placeholders");
    }
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            return bad("a { without its }");
        };
        let inside = &after[..close];
        if inside.contains('{') {
            return bad("a { inside a placeholder");
        }
        let mut parts = inside.split('|');
        let path = parts.next().unwrap_or("");
        if !path_ok(path) {
            return bad("a placeholder's path");
        }
        for modifier in parts {
            let (name, argument) = modifier.split_once(':').unwrap_or((modifier, ""));
            let known = MODIFIERS.contains(&name) || name == "or";
            let needs_argument = matches!(
                name,
                "percent_of"
                    | "not"
                    | "or"
                    | "is"
                    | "money"
                    | "money_in"
                    | "starts"
                    | "not_starts"
                    | "word"
                    | "band"
            );
            let optional_argument = matches!(name, "size" | "speed" | "duration");
            // Name the modifier, so a file's author need not guess which of
            // several it was (#598).
            if !known {
                return bad(&format!(
                    "an unknown modifier, {name} (this version knows {})",
                    known_list()
                ));
            }
            if !optional_argument && name != "or" && needs_argument == argument.is_empty() {
                return bad(&if needs_argument {
                    format!("the modifier {name} needs a value after a colon ({name}:…)")
                } else {
                    format!("the modifier {name} takes nothing after a colon")
                });
            }
            let argument_ok = match name {
                "size" | "speed" => matches!(argument, "" | "kb" | "mb"),
                "duration" => matches!(argument, "" | "ms"),
                "money" => currency_ok(argument),
                "money_in" => path_ok(argument),
                "word" | "band" => word_key_ok(argument),
                _ => true,
            };
            if !argument_ok {
                return bad("a modifier's argument");
            }
            if name == "percent_of" && !path_ok(argument) {
                return bad("percent_of's path");
            }
        }
        rest = &after[close + 1..];
    }
    if rest.contains('}') {
        return bad("a } without its {");
    }
    Ok(())
}

/// A path: letters, digits, `_`, `-`, `@`, joined by dots; or `@soonest`.
pub fn path_ok(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 120
        && path.split('.').all(|part| {
            !part.is_empty()
                && part.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'@' | b'#')
                })
        })
}

/// The most bands one `band:` prefix may have; a file with more is refused.
pub const MAX_BANDS: usize = 16;

/// The prefixes of a template's `band:` modifiers, so a file can be refused
/// when one has no words.
pub fn band_prefixes(template: &str) -> Vec<&str> {
    template
        .split("|band:")
        .skip(1)
        .map(|rest| rest.split(['|', '}']).next().unwrap_or(""))
        .collect()
}

/// The band words `<prefix>_<n>` among `words`, as `(n, word)`; keys like
/// `uv_extra` aren't bands. A file is refused when there are none or more
/// than [`MAX_BANDS`] (`check`), so the words read here are never cut short.
pub fn bands<'w>(
    words: &'w std::collections::BTreeMap<String, String>,
    prefix: &str,
) -> Vec<(u64, &'w String)> {
    let start = [prefix, "_"].concat();
    words
        .range(start.clone()..)
        .take_while(|(key, _)| key.starts_with(&start))
        .filter_map(|(key, word)| {
            let digits = &key[start.len()..];
            let whole = !digits.is_empty()
                && digits.len() <= 9
                && digits.bytes().all(|byte| byte.is_ascii_digit());
            whole
                .then(|| digits.parse::<u64>().ok())
                .flatten()
                .map(|number| (number, word))
        })
        .collect()
}

/// A `word:` prefix, or a value it is joined with: what a word key may hold.
fn word_key_ok(part: &str) -> bool {
    !part.is_empty()
        && part.len() <= 32
        && part
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// The largest number `round` shows: beyond it an app's number is nonsense.
const MOST_ROUNDED: f64 = 1e12;

/// The longest value `encode` takes: an app's item id or picture path.
const MAX_ENCODED: usize = 400;

/// Every byte but `A-Z a-z 0-9 - _ ~ .` as `%XX`, so a value placed in a
/// path stays one piece of it. A value of dots alone has them written as
/// `%2E` too, so it is never `.` or `..` (Frigate's ids have one inside).
pub fn encode(text: &str) -> String {
    let dots_stay = text.bytes().any(|byte| byte != b'.');
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric()
            || matches!(byte, b'-' | b'_' | b'~')
            || (byte == b'.' && dots_stay)
        {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// What a template can read: the row, extra named values (`@soonest`), and
/// the file's own words (for `word:`).
pub struct Context<'a> {
    pub row: &'a Value,
    pub soonest: Option<&'a str>,
    pub words: Option<&'a std::collections::BTreeMap<String, String>>,
}

/// Finds a path in a value: object keys, and list positions as numbers.
pub fn lookup<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    if path.is_empty() {
        return Some(value);
    }
    let mut here = value;
    for part in path.split('.') {
        here = match here {
            Value::Object(map) => map.get(part)?,
            Value::Array(items) => items.get(part.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(here)
}

/// A value in words: text as it is, whole numbers without `.0`.
pub(super) fn as_words(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(match (number.as_i64(), number.as_f64()) {
            (Some(whole), _) => whole.to_string(),
            (None, Some(float)) if float.fract() == 0.0 && float.abs() < 1e15 => {
                format!("{}", float as i64)
            }
            _ => number.to_string(),
        }),
        Value::Bool(yes) => Some(yes.to_string()),
        _ => None,
    }
}

/// A date and time in an answer: RFC 3339 text, or seconds since 1970
/// (Frigate sends parts of a second too, which are dropped).
pub fn moment(value: &Value) -> Option<i64> {
    match value {
        Value::String(text) => text
            .parse::<jiff::Timestamp>()
            .ok()
            .map(jiff::Timestamp::as_second)
            // A plain date (Whisparr's `releaseDate`): its start, in UTC.
            .or_else(|| {
                let date = (text.len() == 10)
                    .then(|| text.parse::<jiff::civil::Date>().ok())
                    .flatten()?;
                date.to_zoned_datetime(jiff::tz::TimeZone::UTC)
                    .ok()
                    .map(|zoned| zoned.timestamp().as_second())
            }),
        // Seconds since 1970, only within the dates a clock can show.
        Value::Number(number) => number
            .as_i64()
            .or_else(|| {
                number
                    .as_f64()
                    .filter(|seconds| seconds.abs() < 1e12)
                    .map(|seconds| seconds.floor() as i64)
            })
            .and_then(|seconds| jiff::Timestamp::from_second(seconds).ok())
            .map(jiff::Timestamp::as_second),
        _ => None,
    }
}

/// `1234567` → `1,234,567`.
pub fn grouped(number: i64) -> String {
    let digits = number.unsigned_abs().to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    if number < 0 { format!("-{out}") } else { out }
}

/// The largest size and duration shown (1 EB; 1,000 years): beyond that an
/// app's number is nonsense, and the line drops out.
const MOST_BYTES: f64 = 1_152_921_504_606_846_976.0;
const MOST_SECONDS: f64 = 1_000.0 * 365.25 * 86_400.0;

/// A number from a JSON number or a numeric string: finite only.
fn number(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str()?.trim().parse().ok())
        .filter(|number: &f64| number.is_finite())
}

/// Bytes as `1.2 GB`: one decimal under 100, whole above.
pub fn size(bytes: f64) -> Option<String> {
    if !(0.0..=MOST_BYTES).contains(&bytes) {
        return None;
    }
    const UNITS: [&str; 7] = ["B", "KB", "MB", "GB", "TB", "PB", "EB"];
    let mut amount = bytes;
    let mut unit = 0;
    while amount >= 1024.0 && unit + 1 < UNITS.len() {
        amount /= 1024.0;
        unit += 1;
    }
    // 1023.96 KB would round to "1024 KB": say 1.0 MB instead.
    if amount.round() >= 1024.0 && unit + 1 < UNITS.len() {
        return Some(format!("1.0 {}", UNITS[unit + 1]));
    }
    let tenths = (amount * 10.0).round() as u64;
    let shown = if unit == 0 || tenths >= 1000 {
        format!("{}", amount.round() as u64)
    } else {
        format!("{}.{}", tenths / 10, tenths % 10)
    };
    Some(format!("{shown} {}", UNITS[unit]))
}

/// Seconds as `3 h 20 min`: the two largest units that aren't zero.
pub fn duration(seconds: f64) -> Option<String> {
    if !(0.0..=MOST_SECONDS).contains(&seconds) {
        return None;
    }
    let mut left = seconds.round() as u64;
    if left == 0 {
        return Some("0 s".to_string());
    }
    let mut parts = Vec::new();
    // The largest unit, then the next one down if it isn't zero: "2 d 4 h",
    // "1 d" (never "1 d 5 s").
    const UNITS: [(u64, &str); 4] = [(86_400, "d"), (3_600, "h"), (60, "min"), (1, "s")];
    if let Some(first) = UNITS.iter().position(|(size, _)| left >= *size) {
        let (size, unit) = UNITS[first];
        parts.push(format!("{} {unit}", left / size));
        left %= size;
        if let Some((size, unit)) = UNITS.get(first + 1)
            && left / size > 0
        {
            parts.push(format!("{} {unit}", left / size));
        }
    }
    Some(parts.join(" "))
}

/// A three-letter currency code (`USD`).
fn currency_ok(code: &str) -> bool {
    code.len() == 3 && code.bytes().all(|byte| byte.is_ascii_uppercase())
}

/// A number as money: `$1,240.50`, or `1,240.50 CHF` for currencies
/// without a symbol here. Negative amounts keep their sign.
pub fn money(amount: f64, code: &str) -> Option<String> {
    if !currency_ok(code) || !amount.is_finite() || amount.abs() >= 1e15 {
        return None;
    }
    let cents = (amount.abs() * 100.0).round() as i64;
    let (whole, part) = (cents / 100, cents % 100);
    let digits = if code == "JPY" {
        grouped((amount.abs()).round() as i64)
    } else {
        format!("{}.{part:02}", grouped(whole))
    };
    let shown_zero = if code == "JPY" {
        amount.abs().round() == 0.0
    } else {
        cents == 0
    };
    let sign = if amount < 0.0 && !shown_zero { "-" } else { "" };
    let symbol = match code {
        "USD" | "CAD" | "AUD" => Some("$"),
        "EUR" => Some("€"),
        "GBP" => Some("£"),
        "JPY" => Some("¥"),
        _ => None,
    };
    Some(match symbol {
        Some(symbol) => format!("{sign}{symbol}{digits}"),
        None => format!("{sign}{digits} {code}"),
    })
}

/// One placeholder's words, or `None` if its value is missing.
fn placeholder<'a>(inside: &str, context: &Context<'a>) -> Option<String> {
    let mut parts = inside.split('|');
    let path = parts.next().unwrap_or("");
    // Borrowed, never copied, until a modifier makes something new (review,
    // 2026-11-18: a copy of a whole answer per placeholder was a way to make
    // one file cost a lot).
    let mut value: Option<Cow<'a, Value>> = if path == "@soonest" {
        context
            .soonest
            .map(|words| Cow::Owned(Value::String(words.to_string())))
    } else {
        lookup(context.row, path)
            .filter(|value| !value.is_null())
            .map(Cow::Borrowed)
    };
    let mut silent = false;
    let mut allow_empty = false;
    for modifier in parts {
        let (name, argument) = modifier.split_once(':').unwrap_or((modifier, ""));
        let owned = |made: Value| -> Option<Cow<'a, Value>> { Some(Cow::Owned(made)) };
        value = match name {
            "or" => Some(value.unwrap_or_else(|| Cow::Owned(Value::String(argument.to_string())))),
            "maybe" => {
                allow_empty = true;
                Some(value.unwrap_or_else(|| Cow::Owned(Value::String(String::new()))))
            }
            "string" => {
                allow_empty = true;
                value.filter(|value| value.is_string())
            }
            "true" => {
                silent = true;
                value.filter(|value| value.as_bool() == Some(true))
            }
            "present" => {
                silent = true;
                value
            }
            "moment" => value.filter(|value| moment(value).is_some()),
            "not" => value.filter(|value| as_words(value).as_deref() != Some(argument)),
            "is" => {
                silent = true;
                value.filter(|value| as_words(value).as_deref() == Some(argument))
            }
            "starts" => {
                silent = true;
                value.filter(|value| {
                    as_words(value).is_some_and(|words| words.starts_with(argument))
                })
            }
            "not_starts" => {
                silent = true;
                value.filter(|value| {
                    as_words(value).is_some_and(|words| !words.starts_with(argument))
                })
            }
            "band" => value
                .as_deref()
                .and_then(number)
                .filter(|number| number.abs() <= MOST_ROUNDED)
                // Rounded first, so the number shown and its word agree.
                .map(f64::round)
                .and_then(|whole| {
                    let word = bands(context.words?, argument)
                        .into_iter()
                        .filter(|(at, _)| *at as f64 <= whole)
                        .max_by_key(|(at, _)| *at)?
                        .1;
                    owned(Value::String(word.clone()))
                }),
            "decimal" => value
                .as_deref()
                .and_then(number)
                .filter(|number| number.abs() <= MOST_ROUNDED)
                .and_then(|number| {
                    // One decimal, below zero too; `-0.04` is `0.0`, never "-0.0".
                    let tenths = (number * 10.0).round() as i64;
                    owned(Value::String(format!(
                        "{}{}.{}",
                        if tenths < 0 { "-" } else { "" },
                        tenths.abs() / 10,
                        tenths.abs() % 10
                    )))
                }),
            "round" => value
                .as_deref()
                .and_then(number)
                .filter(|number| number.abs() <= MOST_ROUNDED)
                .and_then(|number| {
                    // `-0.4` rounds to 0, never "-0".
                    let whole = number.round() as i64;
                    owned(Value::String(whole.to_string()))
                }),
            "word" => value
                .as_deref()
                .and_then(as_words)
                // Apps write `stalledDL` or `PP_QUEUED`: words' keys are
                // small letters and dashes.
                .map(|found| found.to_ascii_lowercase().replace('_', "-"))
                .filter(|found| word_key_ok(found))
                .and_then(|found| {
                    let key = [argument, "_", found.as_str()].concat();
                    // The word as written in the file: plain text, never
                    // filled in again.
                    let word = context.words?.get(&key)?;
                    owned(Value::String(word.clone()))
                }),
            "encode" => value
                .as_deref()
                .and_then(as_words)
                .filter(|words| !words.is_empty() && words.len() <= MAX_ENCODED)
                .and_then(|words| owned(Value::String(encode(&words)))),
            // Plex's own artwork only: /library/metadata/<digits>/thumb/<digits>
            // or .../art/<digits>.
            "artwork" => value.filter(|value| {
                value.as_str().is_some_and(|path| {
                    let digits = |part: &str| {
                        !part.is_empty()
                            && part.len() <= 20
                            && part.bytes().all(|b| b.is_ascii_digit())
                    };
                    let parts: Vec<&str> = path.split('/').collect();
                    parts.len() == 6
                        && parts[0].is_empty()
                        && parts[1] == "library"
                        && parts[2] == "metadata"
                        && digits(parts[3])
                        && matches!(parts[4], "thumb" | "art")
                        && digits(parts[5])
                })
            }),
            "02" => value
                .and_then(|value| value.as_i64())
                .and_then(|number| owned(Value::String(format!("{number:02}")))),
            "count" => value
                .and_then(|value| value.as_f64().or_else(|| value.as_str()?.parse().ok()))
                .filter(|number| *number >= 0.0)
                .and_then(|number| owned(Value::from(number.round() as u64))),
            "grouped" => value
                .and_then(|value| value.as_f64())
                .and_then(|number| owned(Value::String(grouped(number.round() as i64)))),
            "tenths" => value
                .and_then(|value| value.as_f64().or_else(|| value.as_str()?.parse().ok()))
                .and_then(|number| {
                    let tenths = (number * 10.0).round().clamp(0.0, 1000.0) as u64;
                    owned(Value::String(format!("{}.{}", tenths / 10, tenths % 10)))
                }),
            "size" | "speed" => value.as_deref().and_then(number).and_then(|amount| {
                let scale = match argument {
                    "kb" => 1024.0,
                    "mb" => 1024.0 * 1024.0,
                    _ => 1.0,
                };
                let shown = size(amount * scale)?;
                owned(Value::String(if name == "speed" {
                    [shown.as_str(), "/s"].concat()
                } else {
                    shown
                }))
            }),
            "duration" => value.as_deref().and_then(number).and_then(|amount| {
                let seconds = if argument == "ms" {
                    amount / 1000.0
                } else {
                    amount
                };
                owned(Value::String(duration(seconds)?))
            }),
            "money" => value
                .as_deref()
                .and_then(number)
                .and_then(|amount| owned(Value::String(money(amount, argument)?))),
            "money_in" => {
                let code = lookup(context.row, argument).and_then(Value::as_str);
                match (value.as_deref().and_then(number), code) {
                    (Some(amount), Some(code)) => owned(Value::String(money(amount, code)?)),
                    _ => None,
                }
            }
            "percent_of" => {
                let whole = lookup(context.row, argument).and_then(Value::as_f64);
                match (value.and_then(|value| value.as_f64()), whole) {
                    (Some(part), Some(whole)) if whole > 0.0 => {
                        let percent = (part / whole * 100.0).clamp(0.0, 100.0).round() as u64;
                        owned(Value::from(percent))
                    }
                    _ => None,
                }
            }
            _ => None,
        };
    }
    let value = value?;
    if silent {
        return Some(String::new());
    }
    let words = as_words(&value)?;
    if words.is_empty() && !allow_empty {
        return None;
    }
    Some(words)
}

/// Fills a template in, or `None` if any placeholder's value is missing.
pub fn fill(template: &str, context: &Context<'_>) -> Option<String> {
    let mut out = String::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let close = after.find('}')?;
        out.push_str(&placeholder(&after[..close], context)?);
        rest = &after[close + 1..];
    }
    out.push_str(rest);
    Some(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn filled(template: &str, row: &str) -> Option<String> {
        let row: Value = serde_json::from_str(row).unwrap();
        fill(
            template,
            &Context {
                row: &row,
                soonest: None,
                words: None,
            },
        )
    }

    fn with_words(template: &str, row: &str, words: &[(&str, &str)]) -> Option<String> {
        let row: Value = serde_json::from_str(row).unwrap();
        let words: std::collections::BTreeMap<String, String> = words
            .iter()
            .map(|(key, word)| (key.to_string(), word.to_string()))
            .collect();
        fill(
            template,
            &Context {
                row: &row,
                soonest: None,
                words: Some(&words),
            },
        )
    }

    const EAQI: &[(&str, &str)] = &[
        ("eaqi_0", "Good"),
        ("eaqi_21", "Fair"),
        ("eaqi_41", "Moderate"),
        ("eaqi_61", "Poor"),
        ("eaqi_81", "Very poor"),
        ("eaqi_101", "Extremely poor"),
        ("eaqi_extra", "not a band"),
    ];

    #[test]
    fn a_refusal_names_the_modifier_and_lists_the_known_ones() {
        // The template from #598: `decimal` is known, `fancy` is not.
        let refused = check("{solved|fancy} solved ({solve_pct|decimal}%)").unwrap_err();
        assert!(
            refused
                .0
                .starts_with("an unknown modifier, fancy (this version knows 02, count,"),
            "{refused:?}"
        );
        assert!(
            refused.0.contains("decimal") && refused.0.contains(", or)"),
            "{refused:?}"
        );
        // A known modifier used the wrong way says what is wrong with it.
        assert!(
            check("{a|band}")
                .unwrap_err()
                .0
                .starts_with("the modifier band needs a value after a colon"),
        );
        assert!(
            check("{a|count:5}")
                .unwrap_err()
                .0
                .starts_with("the modifier count takes nothing after a colon"),
        );
    }

    #[test]
    fn a_band_is_the_largest_at_or_below_the_rounded_number() {
        let band = |value: &str| with_words("{v|band:eaqi}", &format!("{{\"v\":{value}}}"), EAQI);
        assert_eq!(band("0").as_deref(), Some("Good"));
        assert_eq!(band("20").as_deref(), Some("Good"));
        assert_eq!(band("21").as_deref(), Some("Fair"));
        assert_eq!(band("100").as_deref(), Some("Very poor"));
        assert_eq!(band("101").as_deref(), Some("Extremely poor"));
        assert_eq!(band("4000").as_deref(), Some("Extremely poor"));
        // Rounded first: 20.4 is 20, 20.5 is 21; text numbers count too.
        assert_eq!(band("20.4").as_deref(), Some("Good"));
        assert_eq!(band("20.5").as_deref(), Some("Fair"));
        assert_eq!(band("\"61\"").as_deref(), Some("Poor"));
        // Below every band, not a number, or missing: nothing.
        assert_eq!(band("-1"), None);
        assert_eq!(band("\"high\""), None);
        assert_eq!(band("null"), None);
        assert_eq!(band("true"), None);
        // No words at all, or none for this prefix.
        assert_eq!(filled("{v|band:eaqi}", r#"{"v":5}"#), None);
        assert_eq!(with_words("{v|band:uv}", r#"{"v":5}"#, EAQI), None);
    }

    #[test]
    fn the_uv_number_and_its_word_agree() {
        let uv = [
            ("uv_0", "Low"),
            ("uv_3", "Moderate"),
            ("uv_6", "High"),
            ("uv_8", "Very high"),
            ("uv_11", "Extreme"),
        ];
        let line = |value: &str| {
            with_words(
                "UV {v|round}, {v|band:uv}",
                &format!("{{\"v\":{value}}}"),
                &uv,
            )
        };
        assert_eq!(line("2.4").as_deref(), Some("UV 2, Low"));
        assert_eq!(line("2.5").as_deref(), Some("UV 3, Moderate"));
        assert_eq!(line("2.6").as_deref(), Some("UV 3, Moderate"));
        assert_eq!(line("11.2").as_deref(), Some("UV 11, Extreme"));
    }

    #[test]
    fn bands_are_whole_numbered_keys_and_at_most_sixteen() {
        let many: std::collections::BTreeMap<String, String> = (0..40)
            .map(|at| (format!("b_{at:02}"), at.to_string()))
            .chain([
                ("b_x1".to_string(), "x".to_string()),
                ("b_".to_string(), "e".to_string()),
            ])
            .collect();
        // All of them are found, whatever their order as text; a file with
        // more than MAX_BANDS is refused when it is read.
        let found = bands(&many, "b");
        assert_eq!(found.len(), 40);
        assert!(found.iter().all(|(_, word)| word.parse::<u64>().is_ok()));
        assert_eq!(
            band_prefixes("{a|band:uv} and {b|round|band:eaqi}"),
            ["uv", "eaqi"]
        );
        assert!(band_prefixes("{a|word:uv}").is_empty());
    }

    #[test]
    fn not_starts_drops_what_starts_with_its_words() {
        let zone =
            |value: &str| filled("US{tz|not_starts:Europe/}", &format!("{{\"tz\":{value}}}"));
        assert_eq!(zone("\"America/New_York\"").as_deref(), Some("US"));
        assert_eq!(zone("\"Europe/Paris\""), None);
        assert_eq!(zone("\"GMT\"").as_deref(), Some("US"));
        assert_eq!(zone("null"), None);
        assert!(check("{tz|not_starts:Europe/}").is_ok());
        assert!(check("{tz|not_starts}").is_err());
        assert!(check("{v|band:eaqi}").is_ok());
        assert!(check("{v|band}").is_err());
        assert!(check("{v|band:EAQI}").is_err());
    }

    #[test]
    fn a_plain_date_is_a_moment_at_its_start() {
        let day = moment(&Value::String("2026-09-24".into()));
        let midnight = moment(&Value::String("2026-09-24T00:00:00Z".into()));
        assert!(day.is_some());
        assert_eq!(day, midnight);
        for odd in ["2026-9-24", "2026-13-01", "24/09/2026", "2026-09-24x", ""] {
            assert_eq!(moment(&Value::String(odd.into())), None, "{odd}");
        }
    }

    #[test]
    fn sizes_speeds_durations_and_money_read_plainly() {
        assert_eq!(size(0.0).as_deref(), Some("0 B"));
        assert_eq!(size(1023.0).as_deref(), Some("1023 B"));
        assert_eq!(size(1024.0).as_deref(), Some("1.0 KB"));
        assert_eq!(size(1_288_490_189.0).as_deref(), Some("1.2 GB"));
        assert_eq!(size(150.0 * 1024.0 * 1024.0).as_deref(), Some("150 MB"));
        assert_eq!(size(1048575.0).as_deref(), Some("1.0 MB"));
        assert_eq!(size(-1.0), None);
        assert_eq!(size(f64::NAN), None);
        assert_eq!(size(1e30), None);
        assert_eq!(duration(0.0).as_deref(), Some("0 s"));
        assert_eq!(duration(45.0).as_deref(), Some("45 s"));
        assert_eq!(duration(12_000.0).as_deref(), Some("3 h 20 min"));
        assert_eq!(
            duration(2.0 * 86_400.0 + 4.0 * 3_600.0 + 5.0).as_deref(),
            Some("2 d 4 h")
        );
        assert_eq!(duration(-5.0), None);
        assert_eq!(duration(86_405.0).as_deref(), Some("1 d"));
        assert_eq!(size(99.96 * 1024.0).as_deref(), Some("100 KB"));
        assert_eq!(money(-0.3, "JPY").as_deref(), Some("¥0"));
        assert_eq!(money(1240.5, "USD").as_deref(), Some("$1,240.50"));
        assert_eq!(money(-12.0, "EUR").as_deref(), Some("-€12.00"));
        assert_eq!(money(1240.5, "CHF").as_deref(), Some("1,240.50 CHF"));
        assert_eq!(money(1500.4, "JPY").as_deref(), Some("¥1,500"));
        assert_eq!(money(1.0, "usd"), None);
        assert_eq!(money(f64::INFINITY, "USD"), None);
        let row = r#"{"bytes":1288490189,"mb":"2048","rate":13002342,"ms":12000000,"owed":"99.5","currency":"GBP","bad":"<b>","code":"x<y"}"#;
        assert_eq!(
            filled("{bytes|size} free", row).as_deref(),
            Some("1.2 GB free")
        );
        assert_eq!(filled("{mb|size:mb}", row).as_deref(), Some("2.0 GB"));
        assert_eq!(filled("{rate|speed}", row).as_deref(), Some("12.4 MB/s"));
        assert_eq!(
            filled("{ms|duration:ms}", row).as_deref(),
            Some("3 h 20 min")
        );
        assert_eq!(filled("{owed|money:USD}", row).as_deref(), Some("$99.50"));
        assert_eq!(
            filled("{owed|money_in:currency}", row).as_deref(),
            Some("£99.50")
        );
        // Odd values drop the line out instead of showing nonsense.
        assert_eq!(filled("{bad|size}", row), None);
        assert_eq!(filled("{owed|money_in:code}", row), None);
        assert_eq!(filled("{nothing|speed}", row), None);
        // Arguments are checked when the file is read.
        assert!(check("{a|size}").is_ok() && check("{a|size:mb}").is_ok());
        assert!(check("{a|size:gb}").is_err());
        assert!(check("{a|duration:s}").is_err());
        assert!(check("{a|money}").is_err() && check("{a|money:usd}").is_err());
        assert!(check("{a|money:EUR}").is_ok());
        assert!(
            check("{a|money_in:x..y}").is_err() && check("{a|money_in:client.currency}").is_ok()
        );
    }

    #[test]
    fn placeholders_fill_in_or_the_whole_template_fails() {
        let row =
            r#"{"series":{"title":"The Simpsons"},"season":3,"episode":7,"title":"TBA","name":""}"#;
        assert_eq!(
            filled("{series.title}", row).as_deref(),
            Some("The Simpsons")
        );
        assert_eq!(
            filled("S{season|02}E{episode|02}", row).as_deref(),
            Some("S03E07")
        );
        assert_eq!(filled("{title|not:TBA}", row), None);
        assert_eq!(filled("{missing}", row), None);
        assert_eq!(filled("{name}", row), None, "empty text is missing");
        assert_eq!(filled("[{name|maybe}]", row).as_deref(), Some("[]"));
        assert_eq!(filled("[{name|string}]", row).as_deref(), Some("[]"));
        assert_eq!(filled("{missing|or:0|tenths}", row).as_deref(), Some("0.0"));
    }

    #[test]
    fn numbers_are_formatted_as_today() {
        let row = r#"{"blocked":7311,"total":52310.4,"percent":13.976,"neg":-2,"pos":150000000,"len":600230000,"paused":true}"#;
        assert_eq!(
            filled("{blocked|count|grouped}", row).as_deref(),
            Some("7,311")
        );
        assert_eq!(
            filled("{total|count|grouped}", row).as_deref(),
            Some("52,310")
        );
        assert_eq!(filled("{percent|tenths}", row).as_deref(), Some("14.0"));
        assert_eq!(filled("{neg|count}", row), None);
        assert_eq!(filled("{pos|percent_of:len}%", row).as_deref(), Some("25%"));
        assert_eq!(
            filled("{paused|true}Paused", row).as_deref(),
            Some("Paused")
        );
        assert_eq!(filled("{blocked|true}Paused", row), None);
    }

    #[test]
    fn number_moments_must_be_real_dates() {
        assert_eq!(moment(&Value::from(1_800_000_000i64)), Some(1_800_000_000));
        assert_eq!(moment(&Value::from(i64::MAX)), None);
    }

    #[test]
    fn only_the_fixed_menu_is_accepted() {
        assert!(check("{a.b|02} and {c|not:TBA} {d|percent_of:e.f}").is_ok());
        for bad in [
            "{a|run}",
            "{a",
            "a}",
            "{a|not}",
            "{a|percent_of:}",
            "{a b}",
            "{}",
            "{a|{b}}",
        ] {
            assert!(check(bad).is_err(), "{bad}");
        }
    }
}

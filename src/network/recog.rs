//! What an SSH server's identification line says it runs, from Rapid7
//! Recog's fingerprints (the Scanopy port, P3a).
//!
//! Recog (BSD-2-Clause, `licenses/BSD-2-Clause-recog.txt`) publishes one
//! XML file per kind of string; `recog/ssh_banners.xml` is its SSH file,
//! unchanged, from upstream commit `1714aaed118861b4567bb6754920b4b929f59380`
//! (release 3.3.2). Each fingerprint is a pattern plus the values a match
//! gives (`service.product`, `os.vendor`, ...), and carries examples stating
//! what they must give, which the tests run. Refresh by replacing the file.
//!
//! The parser and pattern rules follow Scanopy's
//! `backend/src/server/hosts/impl/os/recog/mod.rs`
//! (<https://github.com/scanopy/scanopy>, 0.20.5, read at commit `0b6e79d`,
//! copyright (C) 2025 mayanayza, AGPL-3.0-only, as Bottleship's own;
//! `licenses/AGPL-3.0-scanopy.txt`),
//! credited in THIRD-PARTY-NOTICES.md. Changes:
//! only the SSH file; two plain results ([`Identified`]) in place of
//! Scanopy's OS and device types; and a value taken from the line itself
//! is kept only when it is short plain text.
//!
//! What a match says is a reading of the device's own line: the page says
//! so ("says it runs").

use std::collections::HashMap;
use std::sync::LazyLock;

use quick_xml::XmlVersion;
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;
use regex::{Regex, RegexBuilder};

/// Recog's SSH fingerprints.
const SSH_BANNERS: &str = include_str!("recog/ssh_banners.xml");

/// The lowest `os.certainty` that still names a system (as Scanopy): lower
/// marks a line other systems send too.
const MIN_OS_CERTAINTY: f32 = 0.9;
/// The lowest `service.certainty` that still names the software.
const MIN_SERVICE_CERTAINTY: f32 = 0.5;
/// The longest value kept from a match.
const MAX_VALUE: usize = 64;

/// What one SSH line says, in plain words: the software (like
/// `OpenSSH 9.6p1`) and the system (like `Ubuntu Linux`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Identified {
    pub software: Option<String>,
    pub system: Option<String>,
}

/// What an SSH identification line (`SSH-2.0-...`) says, if Recog knows it.
pub fn ssh(line: &str) -> Option<Identified> {
    // `SSH-protoversion-softwareversion comments`: Recog matches what
    // follows the second dash.
    let rest = line.strip_prefix("SSH-")?;
    let (_, software) = rest.split_once('-')?;
    let params = fingerprints().iter().find_map(|fp| fp.extract(software))?;
    let found = Identified::from_params(&params);
    (found != Identified::default()).then_some(found)
}

impl Identified {
    fn from_params(params: &HashMap<String, String>) -> Self {
        let value = |key: &str| params.get(key).and_then(|v| plain(v));
        let certain = |key: &str, bar: f32| {
            params
                .get(key)
                .and_then(|c| c.parse::<f32>().ok())
                .is_none_or(|c| c >= bar)
        };
        let joined = |parts: &[Option<String>]| {
            let words: Vec<&str> = parts.iter().flatten().map(String::as_str).collect();
            (!words.is_empty()).then(|| words.join(" "))
        };
        let software = value("service.product")
            .filter(|_| certain("service.certainty", MIN_SERVICE_CERTAINTY))
            .and_then(|product| joined(&[Some(product), value("service.version")]));
        // The vendor is the distribution on Linux ("Ubuntu" "Linux"); where
        // the product already names it ("Windows Server 2019"), not twice.
        let system = (certain("os.certainty", MIN_OS_CERTAINTY))
            .then(|| {
                let product = value("os.product").or_else(|| value("os.family"))?;
                let vendor = value("os.vendor").filter(|v| !product.contains(v.as_str()));
                joined(&[vendor, Some(product), value("os.version")])
            })
            .flatten();
        Self { software, system }
    }
}

/// A value fit to show: printable ASCII, no unfilled `{param}`, at most
/// [`MAX_VALUE`] long.
fn plain(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()
        && value.len() <= MAX_VALUE
        && !value.contains('{')
        && value.bytes().all(|b| (0x20..0x7f).contains(&b)))
    .then(|| value.to_string())
}

/// The SSH fingerprints, read once. A file that doesn't read gives none
/// (the tests make sure it reads).
fn fingerprints() -> &'static [Fingerprint] {
    static PARSED: LazyLock<Vec<Fingerprint>> = LazyLock::new(|| {
        parse(SSH_BANNERS).unwrap_or_else(|error| {
            eprintln!("Recog's SSH fingerprints don't read: {error}");
            Vec::new()
        })
    });
    &PARSED
}

/// One `<fingerprint>`: a pattern and the values a match gives.
struct Fingerprint {
    pattern: Regex,
    params: Vec<Param>,
    #[cfg_attr(not(test), allow(dead_code))]
    examples: Vec<Example>,
}

/// A `<param>`: a fixed value (`pos="0"`), or group `pos` of the match.
struct Param {
    pos: usize,
    name: String,
    value: Option<String>,
}

/// An `<example>`: a line, and the values it says a match gives.
#[cfg_attr(not(test), allow(dead_code))]
struct Example {
    input: String,
    expected: Vec<(String, String)>,
    /// Base64 or file examples are not run.
    runnable: bool,
}

impl Fingerprint {
    /// The values this fingerprint gives for `input`, or `None`.
    fn extract(&self, input: &str) -> Option<HashMap<String, String>> {
        let captures = self.pattern.captures(input)?;
        let mut params = HashMap::new();
        for param in &self.params {
            let value = match (&param.value, param.pos) {
                (Some(value), 0) => value.clone(),
                (_, pos) if pos > 0 => match captures.get(pos) {
                    Some(m) if !m.as_str().is_empty() => m.as_str().to_string(),
                    _ => continue,
                },
                _ => continue,
            };
            params.insert(param.name.clone(), value);
        }
        // Fixed values may name another, as in `{service.version}`.
        let snapshot = params.clone();
        for value in params.values_mut() {
            if value.contains('{') {
                for (name, captured) in &snapshot {
                    *value = value.replace(&format!("{{{name}}}"), captured);
                }
            }
        }
        Some(params)
    }
}

/// A Recog pattern as a Rust regex. Recog's are Ruby's, where `^` and `$`
/// match at line ends, so all run multi-line; `REG_ICASE` ignores case and
/// the others let `.` match a line end.
fn compile(pattern: &str, flags: Option<&str>) -> Result<Regex, String> {
    let mut inline = String::from("m");
    for flag in flags.into_iter().flat_map(|f| f.split(',')).map(str::trim) {
        match flag {
            "REG_ICASE" => inline.push('i'),
            "REG_MULTILINE" | "REG_DOT_NEWLINE" | "REG_LINE_ANY_CRLF" => inline.push('s'),
            _ => {}
        }
    }
    // Ruby's `\w` and `\d` are ASCII and the regex crate's Unicode, so a
    // bounded repeat compiles far bigger here than Recog wrote it for.
    RegexBuilder::new(&format!("(?{inline}){pattern}"))
        .size_limit(64 << 20)
        .build()
        .map_err(|error| format!("pattern {pattern:?} doesn't compile: {error}"))
}

/// Reads one Recog XML file.
fn parse(xml: &str) -> Result<Vec<Fingerprint>, String> {
    let mut reader = Reader::from_str(xml);
    let mut fingerprints = Vec::new();
    let mut current: Option<Fingerprint> = None;
    let mut example: Option<Example> = None;
    loop {
        match reader.read_event().map_err(|e| e.to_string())? {
            Event::Start(e) | Event::Empty(e) if e.name().as_ref() == "fingerprint" => {
                let attrs = attributes(&e)?;
                let pattern = attrs
                    .get("pattern")
                    .ok_or("a fingerprint without a pattern")?;
                current = Some(Fingerprint {
                    pattern: compile(pattern, attrs.get("flags").map(String::as_str))?,
                    params: Vec::new(),
                    examples: Vec::new(),
                });
            }
            Event::Start(e) | Event::Empty(e) if e.name().as_ref() == "param" => {
                let attrs = attributes(&e)?;
                if let Some(fp) = current.as_mut() {
                    fp.params.push(Param {
                        pos: attrs
                            .get("pos")
                            .and_then(|p| p.parse().ok())
                            .unwrap_or_default(),
                        name: attrs.get("name").cloned().unwrap_or_default(),
                        value: attrs.get("value").cloned(),
                    });
                }
            }
            Event::Start(e) if e.name().as_ref() == "example" => {
                let attrs = attributes(&e)?;
                let runnable = !attrs.contains_key("_encoding") && !attrs.contains_key("_filename");
                example = Some(Example {
                    input: String::new(),
                    expected: attrs
                        .into_iter()
                        .filter(|(k, _)| !k.starts_with('_'))
                        .collect(),
                    runnable,
                });
            }
            Event::Text(t) => {
                if let Some(ex) = example.as_mut() {
                    ex.input.push_str(&t.xml_content(XmlVersion::Implicit1_0));
                }
            }
            Event::GeneralRef(r) => {
                if let Some(ex) = example.as_mut() {
                    let resolved = match r.resolve_char_ref() {
                        Ok(Some(c)) => Some(c.to_string()),
                        _ => quick_xml::escape::resolve_predefined_entity(r.as_ref())
                            .map(str::to_string),
                    };
                    ex.input.push_str(&resolved.unwrap_or_default());
                }
            }
            Event::End(e) if e.name().as_ref() == "example" => {
                if let (Some(ex), Some(fp)) = (example.take(), current.as_mut()) {
                    fp.examples.push(ex);
                }
            }
            Event::End(e) if e.name().as_ref() == "fingerprint" => {
                fingerprints.extend(current.take());
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(fingerprints)
}

fn attributes(e: &BytesStart<'_>) -> Result<HashMap<String, String>, String> {
    e.attributes()
        .map(|attr| {
            let attr = attr.map_err(|error| error.to_string())?;
            let key = attr.key.as_ref().to_string();
            let value = attr
                .normalized_value(XmlVersion::Implicit1_0)
                .map_err(|error| error.to_string())?
                .into_owned();
            Ok((key, value))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn the_file_reads_and_every_pattern_compiles() {
        let parsed = parse(SSH_BANNERS).unwrap();
        assert!(parsed.len() > 100, "{}", parsed.len());
    }

    /// Recog's own examples: each matches its fingerprint and gives what it says.
    #[test]
    fn every_example_gives_what_it_says() {
        let mut failures = Vec::new();
        for fp in fingerprints() {
            for ex in fp.examples.iter().filter(|ex| ex.runnable) {
                let Some(params) = fp.extract(&ex.input) else {
                    failures.push(format!("{:?} doesn't match", ex.input));
                    continue;
                };
                for (name, expected) in &ex.expected {
                    if params.get(name) != Some(expected) {
                        failures.push(format!(
                            "{:?} gave {name}={:?}, not {expected:?}",
                            ex.input,
                            params.get(name)
                        ));
                    }
                }
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[test]
    fn plain_words_from_a_line() {
        let found = ssh("SSH-2.0-OpenSSH_8.2p1 Ubuntu-4ubuntu0.1").unwrap();
        assert_eq!(found.software.as_deref(), Some("OpenSSH 8.2p1"));
        assert_eq!(found.system.as_deref(), Some("Ubuntu Linux 20.04"));
        // A release newer than the file: the software, but no system.
        let found = ssh("SSH-2.0-OpenSSH_9.6p1 Ubuntu-3ubuntu13.5").unwrap();
        assert_eq!(found.software.as_deref(), Some("OpenSSH 9.6p1"));
        assert_eq!(found.system, None);
        let found = ssh("SSH-2.0-dropbear_2022.83").unwrap();
        assert_eq!(found.software.as_deref(), Some("Dropbear SSH 2022.83"));
        // A real Debian 13 line is newer than Recog 3.3.2: no match (as in
        // Scanopy); the page then shows the line alone.
        assert_eq!(ssh("SSH-2.0-OpenSSH_10.0p2 Debian-7+deb13u4"), None);
        // Not an SSH line, or nothing Recog knows.
        assert_eq!(ssh("HTTP/1.1 200 OK"), None);
        assert_eq!(ssh("SSH-2.0-SomethingNobodyMakes"), None);
    }

    #[test]
    fn only_short_plain_values_are_shown() {
        assert_eq!(plain(" 9.6p1 ").as_deref(), Some("9.6p1"));
        assert_eq!(plain(""), None);
        assert_eq!(plain("<b>x</b>\u{7}"), None);
        assert_eq!(plain("{service.version}"), None);
        assert_eq!(plain(&"a".repeat(65)), None);
    }
}

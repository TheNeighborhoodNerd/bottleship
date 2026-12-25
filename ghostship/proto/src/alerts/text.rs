//! Text helpers for alert rules: colour codes removed, search text matched (smart case, or a
//! regular expression when asked), and the containers a rule watches.

use std::borrow::Cow;
use std::sync::LazyLock;

use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};

/// The most search text a rule may hold.
pub const MAX_TEXT: usize = 200;
/// The most a compiled regular expression may take (Rust's `regex` runs in linear time; this
/// caps its size, so a huge pattern is refused rather than built).
pub const REGEX_SIZE_LIMIT: usize = 1 << 20;

static ANSI: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        "[\u{1b}\u{9b}][\\[\\]()#;?]*(?:(?:(?:[a-zA-Z\\d]*(?:;[a-zA-Z\\d]*)*)?\u{7})|(?:(?:\\d{1,4}(?:;\\d{0,4})*)?[\\dA-PRZcf-ntqry=><~]))",
    )
    .ok()
});

/// The text without terminal colour codes.
pub fn strip_ansi(text: &str) -> Cow<'_, str> {
    if !text.contains(['\u{1b}', '\u{9b}']) {
        return Cow::Borrowed(text);
    }
    match &*ANSI {
        Some(ansi) => ansi.replace_all(text, ""),
        None => Cow::Borrowed(text),
    }
}

/// What a rule looks for in a line's text.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TextMatch {
    pub text: String,
    /// A regular expression instead of plain text.
    #[serde(default)]
    pub regex: bool,
}

/// A [`TextMatch`] ready to use.
#[derive(Debug, Clone)]
pub enum Matcher {
    /// Plain text; `exact_case` when it has a capital letter (smart case).
    Plain {
        needle: String,
        exact_case: bool,
    },
    Regex(Regex),
}

impl TextMatch {
    /// Ready to match, or why not.
    pub fn compile(&self) -> Result<Matcher, String> {
        if self.text.is_empty() {
            return Err("The search text is empty.".into());
        }
        if self.text.chars().count() > MAX_TEXT {
            return Err(format!(
                "The search text is longer than {MAX_TEXT} characters."
            ));
        }
        let exact_case = self.text.chars().any(char::is_uppercase);
        if self.regex {
            return RegexBuilder::new(&self.text)
                .case_insensitive(!exact_case)
                .size_limit(REGEX_SIZE_LIMIT)
                .dfa_size_limit(REGEX_SIZE_LIMIT)
                .build()
                .map(Matcher::Regex)
                .map_err(|_| "That isn't a regular expression Bottleship can use.".into());
        }
        let needle = if exact_case {
            self.text.clone()
        } else {
            self.text.to_lowercase()
        };
        Ok(Matcher::Plain { needle, exact_case })
    }
}

impl Matcher {
    pub fn is_match(&self, line: &str) -> bool {
        match self {
            Matcher::Plain {
                needle,
                exact_case: true,
            } => line.contains(needle.as_str()),
            Matcher::Plain {
                needle,
                exact_case: false,
            } => line.to_lowercase().contains(needle.as_str()),
            Matcher::Regex(regex) => regex.is_match(line),
        }
    }
}

/// Which containers a rule watches. Every field that is set must match; at least one is set.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Pick {
    /// The container's name contains this (any case).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name_contains: Option<String>,
    /// The image starts with this ("postgres" matches "postgres:16" and "docker.io/library/postgres"
    /// is compared without its registry and "library/").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_starts: Option<String>,
    /// A label with this value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<(String, String)>,
    /// Part of this compose project or stack.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stack: Option<String>,
    /// On this machine (its id).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    /// Every container (must be chosen on purpose; then the others must be empty).
    #[serde(default)]
    pub all: bool,
}

/// What a [`Pick`] is matched against.
#[derive(Debug, Clone, Copy)]
pub struct Subject<'a> {
    pub name: &'a str,
    pub image: &'a str,
    pub labels: &'a [(String, String)],
    pub stack: Option<&'a str>,
    pub machine: &'a str,
}

/// "docker.io/library/postgres:16" → "postgres:16"; "ghcr.io/org/app" → "org/app".
pub fn short_image(image: &str) -> &str {
    let without_registry = match image.split_once('/') {
        Some((first, rest)) if first.contains(['.', ':']) || first == "localhost" => rest,
        _ => image,
    };
    without_registry
        .strip_prefix("library/")
        .unwrap_or(without_registry)
}

impl Pick {
    /// Set, and sensible.
    pub fn check(&self) -> Result<(), String> {
        let fields = [
            self.name_contains.is_some(),
            self.image_starts.is_some(),
            self.label.is_some(),
            self.stack.is_some(),
            self.machine.is_some(),
        ];
        let set = fields.iter().filter(|set| **set).count();
        if self.all && set > 0 {
            return Err("Choose either every container or which ones, not both.".into());
        }
        if !self.all && set == 0 {
            return Err("Choose which containers to watch.".into());
        }
        // A label's value may be empty ("set, with no value"); everything else may not.
        let must_have = [
            self.name_contains.as_deref(),
            self.image_starts.as_deref(),
            self.stack.as_deref(),
            self.machine.as_deref(),
            self.label.as_ref().map(|(key, _)| key.as_str()),
        ];
        if must_have
            .into_iter()
            .flatten()
            .any(|text| text.trim().is_empty())
        {
            return Err("A container choice is empty.".into());
        }
        let label_value = self.label.as_ref().map(|(_, value)| value.as_str());
        if must_have
            .into_iter()
            .chain([label_value])
            .flatten()
            .any(|text| text.chars().count() > MAX_TEXT)
        {
            return Err(format!(
                "A container choice is longer than {MAX_TEXT} characters."
            ));
        }
        Ok(())
    }

    pub fn matches(&self, subject: &Subject<'_>) -> bool {
        if self.all {
            return true;
        }
        if let Some(part) = &self.name_contains
            && !subject.name.to_lowercase().contains(&part.to_lowercase())
        {
            return false;
        }
        if let Some(start) = &self.image_starts
            && !(short_image(subject.image).starts_with(short_image(start))
                || subject.image.starts_with(start.as_str()))
        {
            return false;
        }
        if let Some((key, value)) = &self.label
            && !subject.labels.iter().any(|(k, v)| k == key && v == value)
        {
            return false;
        }
        if let Some(stack) = &self.stack
            && subject.stack != Some(stack.as_str())
        {
            return false;
        }
        if let Some(machine) = &self.machine
            && subject.machine != machine
        {
            return false;
        }
        true
    }
}

//! Small shared marks: a state chip (shape + word, colour as an extra), a
//! bar with colour steps (the number and its level in words, the bar only
//! a help), the empty state, and the one wording for "Ghostship must do
//! something first".

use maud::{Markup, html};

use super::words;

/// Where something stands. Each has its own shape, so colour is never
/// the only sign.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Up, running, healthy, passed.
    Good,
    /// Needs a look soon.
    Warning,
    /// Down, failing, critical.
    Problem,
    /// Stopped on purpose, or not running.
    Stopped,
    /// Nothing known yet.
    Unknown,
    /// Paused, quiet hours, archived.
    Paused,
}

impl State {
    fn class(self) -> &'static str {
        match self {
            State::Good => "chip-good",
            State::Warning => "chip-warning",
            State::Problem => "chip-problem",
            State::Stopped => "chip-stopped",
            State::Unknown => "chip-unknown",
            State::Paused => "chip-paused",
        }
    }

    pub fn shape(self) -> &'static str {
        match self {
            State::Good => words::SHAPE_GOOD,
            State::Warning => words::SHAPE_WARNING,
            State::Problem => words::SHAPE_PROBLEM,
            State::Stopped => words::SHAPE_STOPPED,
            State::Unknown => words::SHAPE_UNKNOWN,
            State::Paused => words::SHAPE_PAUSED,
        }
    }
}

/// A state chip: its shape, then the word ("Up", "Failing", "No data").
pub fn state(state: State, word: &str) -> Markup {
    html! {
        span class={ "chip " (state.class()) } {
            span.chip-shape aria-hidden="true" { (state.shape()) }
            " " (word)
        }
    }
}

/// Only the dot (before a name in a list row), with the word for screen
/// readers and as its title.
pub fn dot(state: State, word: &str) -> Markup {
    html! {
        span class={ "chip-dot " (state.class()) } title=(word) {
            span aria-hidden="true" { (state.shape()) }
            span.visually-hidden { (word) }
        }
    }
}

/// How full or busy something is, against its limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Warning,
    Critical,
}

/// The level of `value` against a warning and a critical limit.
pub fn level_of(value: f64, warning: f64, critical: f64) -> Option<Level> {
    if value >= critical {
        Some(Level::Critical)
    } else if value >= warning {
        Some(Level::Warning)
    } else {
        None
    }
}

/// A share (0 to 100) as its number with the level in words, then a small
/// bar: the theme's good colour, then the warning and problem colours as
/// it passes the limits. `said` is the number as words ("71 %").
pub fn bar(share: f64, said: &str, level: Option<Level>) -> Markup {
    let class = match level {
        None => "bar",
        Some(Level::Warning) => "bar bar-warning",
        Some(Level::Critical) => "bar bar-critical",
    };
    html! {
        span class=(class) {
            span.bar-text { (words::with_level(said, level)) }
            meter.bar-meter value=(share.clamp(0.0, 100.0)) min="0" max="100" aria-hidden="true" {}
        }
    }
}

/// An empty part says what would be here and how to get it there.
pub fn empty(what: &str, how: &str) -> Markup {
    html! {
        div.empty-note {
            p.empty-what { (what) }
            @if !how.is_empty() { p.empty-how { (how) } }
        }
    }
}

/// What a host's Ghostship has to do before a part can show anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Needs<'a> {
    /// Allow this word in GHOSTSHIP_ALLOW.
    Allow(&'a str),
    /// A newer Ghostship.
    Update,
    /// No host paired yet.
    Pair,
}

/// The one wording for "Ghostship must do something first".
pub fn needs_ghostship(needs: Needs<'_>) -> Markup {
    let said = match needs {
        Needs::Allow(word) => words::allow_in_ghostship(word),
        Needs::Update => words::UPDATE_GHOSTSHIP.to_string(),
        Needs::Pair => words::PAIR_FIRST.to_string(),
    };
    html! { div.empty-note.needs-ghostship { p { (said) } } }
}

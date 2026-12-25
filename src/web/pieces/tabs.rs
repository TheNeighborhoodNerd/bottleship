//! Tabs inside a section (Overview · Services · Drives …) and the
//! segmented choice (1 hour · 24 hours …, Average · Highest, Table ·
//! Cards, All 5 · Up 3 · Down 2). Both are plain links: each tab or choice
//! is its own address, so they work without a script, can be bookmarked
//! and are reached by Tab. The current tab says so to screen readers
//! (`aria-current="page"`) and is shown by weight and an underline bar,
//! not by colour alone; a chosen choice is filled and outlined.

use maud::{Markup, html};

use super::words;

/// One tab in a section's strip.
#[derive(Debug, Clone)]
pub struct Tab<'a> {
    pub href: String,
    pub label: &'a str,
    /// Something to look at (alerts, drives to watch, containers): shown
    /// after the label, left out at zero.
    pub count: Option<usize>,
    pub current: bool,
}

/// A link at the end of the strip that leaves the section, filtered to
/// what the page is about (a host's containers in Containers).
#[derive(Debug, Clone)]
pub struct Out<'a> {
    pub href: String,
    pub label: &'a str,
    pub count: Option<usize>,
    /// Says where it goes, as the link's title.
    pub title: &'a str,
}

/// A section's strip of tabs.
#[derive(Debug, Clone)]
pub struct Strip<'a> {
    /// The strip's name for screen readers ("Parts of this host").
    pub label: &'a str,
    pub tabs: Vec<Tab<'a>>,
    pub out: Vec<Out<'a>>,
    /// The name of the links-out list ("Elsewhere for this host").
    pub out_label: &'a str,
    /// The `data-live` name, when the page refreshes the strip's counts.
    pub live: Option<&'a str>,
}

fn label_of(label: &str, count: Option<usize>) -> Markup {
    html! {
        (label)
        @if let Some(count) = count.filter(|count| *count > 0) {
            " " span.tab-count { (count) }
        }
    }
}

/// The strip: the tabs, then (if any) the links out, set apart.
pub fn strip(strip: &Strip<'_>) -> Markup {
    html! {
        nav.section-tabs aria-label=(strip.label) data-live=[strip.live] {
            ul {
                @for tab in &strip.tabs {
                    li {
                        @if tab.current {
                            a href=(tab.href) aria-current="page" { (label_of(tab.label, tab.count)) }
                        } @else {
                            a href=(tab.href) { (label_of(tab.label, tab.count)) }
                        }
                    }
                }
            }
            @if !strip.out.is_empty() {
                ul.section-tabs-out aria-label=(strip.out_label) {
                    @for out in &strip.out {
                        li {
                            a href=(out.href) title=(out.title) {
                                (label_of(out.label, out.count))
                                " " span.out-mark aria-hidden="true" { (words::OUT_MARK) }
                                span.visually-hidden { " " (words::OUT_SAYS) }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// One choice in a segmented switch.
#[derive(Debug, Clone)]
pub struct Choice<'a> {
    pub href: String,
    pub label: &'a str,
    pub count: Option<usize>,
    pub chosen: bool,
}

/// A segmented switch: a few choices of how to see the same thing. The
/// chosen one is a link too (so it can be reloaded or copied), marked
/// `aria-current="true"`.
pub fn choice(label: &str, choices: &[Choice<'_>]) -> Markup {
    html! {
        nav.choice aria-label=(label) {
            ul {
                @for one in choices {
                    li {
                        @if one.chosen {
                            a href=(one.href) aria-current="true" { (one.label) @if let Some(count) = one.count { " " span.choice-count { (count) } } }
                        } @else {
                            a href=(one.href) { (one.label) @if let Some(count) = one.count { " " span.choice-count { (count) } } }
                        }
                    }
                }
            }
        }
    }
}

//! The pulse, drawn (2026-12-11: the uptime monitor looks like a
//! heartbeat; `uptime::pulse` decides what each result looks like).
//!
//! The server writes the SVG in theme colours (classes in `bottleship.css`),
//! so it works without JavaScript, and every spike is one real check. Colour
//! is never the only sign: a down or paused line carries its word, and the
//! picture has a sentence for screen readers. With less motion the glow that
//! sweeps across when a newer result has just arrived stands still (the
//! stylesheet's calm rules do that); nothing ever flashes.

use maud::{Markup, html};

use crate::uptime::pulse::{Item, Mark, Overall};
use crate::uptime::pulse_shape::{
    BASE, FRESH_SECONDS, bar_class, flat_across, runs, view_box, wide,
};
use crate::web::clock::Moment;
use crate::web::text::Text;
use crate::web::ui::Ui;

/// The line for one check. `paused`: a dotted line and its word. Each
/// result's time and answer are on its bar ([`bars`]), on the check's page.
pub fn line(ui: &Ui, items: &[Item], paused: bool, now: i64) -> Markup {
    let beats: Vec<(i64, Mark, Option<i64>)> = items
        .iter()
        .filter_map(|item| match item {
            Item::Beat { at, mark, ms } => Some((*at, *mark, *ms)),
            Item::Gap { .. } => None,
        })
        .collect();
    let answered = beats
        .iter()
        .filter(|(_, mark, _)| matches!(mark, Mark::Spike | Mark::Slow))
        .count();
    let (paths, width) = runs(items);
    let fresh = beats
        .last()
        .is_some_and(|(at, _, _)| now - *at <= FRESH_SECONDS && !paused);
    let down_now = matches!(beats.last(), Some((_, Mark::Flat, _)));
    let summary = if beats.is_empty() {
        ui.t(Text::PulseNothing).into_owned()
    } else {
        ui.t(Text::PulseSummary)
            .replacen("{}", &answered.to_string(), 1)
            .replacen("{}", &beats.len().to_string(), 1)
    };
    html! {
        div.pulse.pulse-fresh[fresh].pulse-paused-line[paused] {
            @if beats.is_empty() && !paused {
                p.pulse-word { (ui.t(Text::PulseNothing)) }
            } @else {
                svg.pulse-line viewBox=(view_box(width)) preserveAspectRatio="none"
                    role="img" aria-label=(summary) focusable="false" {
                    @if paused {
                        path.pulse-paused d=(flat_across(width)) {}
                    } @else {
                        @for run in &paths {
                            path class=(run.class) d=(run.d.trim_end()) {}
                        }
                    }
                }
                @if paused {
                    p.pulse-word { (ui.t(Text::PulsePaused)) }
                } @else if down_now {
                    p.pulse-word.pulse-word-down { (ui.t(Text::UptimeDown)) }
                }
            }
        }
    }
}

/// The one wide bar for everything, a bar for each of the last minutes: green while every check
/// answered, striped amber while some were down, striped red when all were, faint where nothing
/// was recorded. Says how many are down now.
pub fn overall_strip(ui: &Ui, moments: &[(i64, Overall)]) -> Markup {
    let latest = moments.last().map(|(_, state)| *state);
    let words = match latest {
        Some(Overall::AllDown) => ui.t(Text::PulseAllDown).into_owned(),
        Some(Overall::SomeDown(count)) => ui.t_with(Text::PulseSomeDown, &count.to_string()),
        Some(Overall::AllUp) => ui.t(Text::PulseAllUp).into_owned(),
        Some(Overall::Nothing) | None => ui.t(Text::PulseNothing).into_owned(),
    };
    let down = matches!(latest, Some(Overall::AllDown | Overall::SomeDown(_)));
    html! {
        div.pulse.pulse-wide.pulse-bars {
            ol.beats-strip role="img" aria-label=(words) {
                @for (start, state) in moments {
                    @let (class, said) = match state {
                        Overall::AllUp => ("beat-up", ui.t(Text::PulseAllUp).into_owned()),
                        Overall::SomeDown(count) => ("beat-retry", ui.t_with(Text::PulseSomeDown, &count.to_string())),
                        Overall::AllDown => ("beat-down", ui.t(Text::PulseAllDown).into_owned()),
                        Overall::Nothing => ("beat-none", ui.t(Text::PulseNothing).into_owned()),
                    };
                    li.(class) title=([Moment::in_zone(*start, &ui.time_zone).shown.as_str(), &ui.t(Text::LinkSeparator), &said].concat()) {}
                }
            }
            p.pulse-word.pulse-word-down[down] { (words) }
        }
    }
}

/// What one result is, in words: the bar's tooltip, and what a screen reader
/// says.
fn result_words(ui: &Ui, at: i64, mark: Mark, ms: Option<i64>) -> String {
    let word = match (mark, ms) {
        (Mark::Flat, _) => ui.t(Text::UptimeDown).into_owned(),
        (Mark::Bump, _) => ui.t(Text::PulseRetryWord).into_owned(),
        (_, Some(ms)) => ui.t_with(Text::MonitorAnsweredIn, &ms.to_string()),
        (_, None) => ui.t(Text::UptimeUp).into_owned(),
    };
    let between = ui.t(Text::LinkSeparator);
    let mut said = [
        Moment::in_zone(at, &ui.time_zone).shown.as_str(),
        &between,
        &word,
    ]
    .concat();
    if mark == Mark::Slow {
        said.push_str(&between);
        said.push_str(&ui.t(Text::PulseSlowWord));
    }
    said
}

/// The last checks as bars, oldest first: solid for an answer, stripes
/// rising for a miss that is tried again, stripes falling for down, so
/// colour is never the only sign. Pointing at one (or the arrow keys,
/// `monitor.js`) says when it was and what it answered.
pub fn bars(ui: &Ui, items: &[Item]) -> Markup {
    let beats: Vec<(i64, Mark, Option<i64>)> = items
        .iter()
        .filter_map(|item| match item {
            Item::Beat { at, mark, ms } => Some((*at, *mark, *ms)),
            Item::Gap { .. } => None,
        })
        .collect();
    let missed = beats
        .iter()
        .filter(|(_, mark, _)| matches!(mark, Mark::Bump | Mark::Flat))
        .count();
    let latest = beats
        .last()
        .map(|(at, mark, ms)| result_words(ui, *at, *mark, *ms));
    html! {
        @if let Some(latest) = latest {
            div.beats {
                div.beats-top {
                    strong { (ui.t_with(Text::BeatsHeading, &beats.len().to_string())) }
                    span { (ui.t(Text::BeatsCount { passed: beats.len() - missed, missed })) }
                }
                ol.beats-bars aria-label=(ui.t(Text::BeatsLabel)) {
                    @for (index, (at, mark, ms)) in beats.iter().enumerate() {
                        @let said = result_words(ui, *at, *mark, *ms);
                        li.(bar_class(*mark)) title=(said) aria-label=(said)
                            tabindex=(if index + 1 == beats.len() { "0" } else { "-1" }) {}
                    }
                }
                p.beats-said data-latest=(latest) { (latest) }
            }
        }
    }
}

/// The one wide line for everything: it beats while anything answers, goes
/// flat only when every check that isn't paused is down, keeps a red dot at
/// each moment some were down, and says how many are down now.
pub fn overall_line(ui: &Ui, moments: &[(i64, Overall)], now: i64) -> Markup {
    let drawn = wide(moments);
    let latest = moments.last().map(|(_, state)| *state);
    let fresh = moments.iter().any(|(start, state)| {
        !matches!(state, Overall::Nothing) && now - (*start + 60) <= FRESH_SECONDS
    });
    let words = match latest {
        Some(Overall::AllDown) => ui.t(Text::PulseAllDown).into_owned(),
        Some(Overall::SomeDown(count)) => ui.t_with(Text::PulseSomeDown, &count.to_string()),
        Some(Overall::AllUp) => ui.t(Text::PulseAllUp).into_owned(),
        Some(Overall::Nothing) | None => ui.t(Text::PulseNothing).into_owned(),
    };
    let down = matches!(latest, Some(Overall::AllDown | Overall::SomeDown(_)));
    html! {
        div.pulse.pulse-wide.pulse-fresh[fresh] {
            svg.pulse-line viewBox=(view_box(drawn.width)) preserveAspectRatio="none"
                role="img" aria-label=(words) focusable="false" {
                @if !drawn.beating.is_empty() { path.pulse-spike d=(drawn.beating.trim_end()) {} }
                @if !drawn.flat.is_empty() { path.pulse-flat d=(drawn.flat.trim_end()) {} }
                @for dot in &drawn.dots { circle.pulse-dot cx=(format!("{dot:.1}")) cy=(BASE + 4.0) r="2" {} }
            }
            p.pulse-word.pulse-word-down[down] { (words) }
        }
    }
}

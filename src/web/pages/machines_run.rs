//! The page of a run of updates, Recreates or a stack's Deploy (#686): one
//! block for each, with what Docker or Podman said of it. It is drawn whole
//! here, so it works without scripts (each reload shows the state so far);
//! `update-run.js` asks for it again each second and changes it in place.

use ghostship_proto::progress::{Part, PartState, Step};
use maud::{Markup, html};

use crate::machines::bulk::{self, ItemState, Job, Run, Told};
use crate::machines::progress::Seen;
use crate::machines::words;
use crate::web::assets::UPDATE_RUN_SCRIPT_PATH;

/// One item of the run, gathered.
pub(super) struct Item<'a> {
    pub at: usize,
    pub name: &'a str,
    pub host: &'a str,
    pub state: &'a ItemState,
    pub told: Told,
}

impl Item<'_> {
    fn seen(&self) -> Option<&Seen> {
        self.told.seen.as_ref()
    }

    fn parts(&self) -> &[Part] {
        self.seen().map_or(&[], |seen| &seen.progress.parts)
    }

    /// The host's whole message, once there is one.
    fn said(&self) -> &str {
        match self.state {
            ItemState::Done(said) | ItemState::Refused(said) => said,
            _ => "",
        }
    }
}

fn step_words(step: Step) -> (&'static str, &'static str) {
    match step {
        Step::Downloading => (words::RUN_STEP_DOWNLOAD, words::RUN_NOW_DOWNLOAD),
        Step::Stopping => (words::RUN_STEP_STOP, words::RUN_NOW_STOP),
        Step::Making => (words::RUN_STEP_MAKE, words::RUN_NOW_MAKE),
        Step::Starting => (words::RUN_STEP_START, words::RUN_NOW_START),
        Step::Watching => (words::RUN_STEP_WATCH, words::RUN_NOW_WATCH),
        Step::PuttingBack => (words::RUN_STEP_BACK, words::RUN_NOW_BACK),
        Step::Restarting => (words::RUN_STEP_RESTART, words::RUN_NOW_RESTART),
        Step::Returning => (words::RUN_STEP_RETURN, words::RUN_NOW_RETURN),
        Step::Checking | Step::Other => (words::RUN_CHECKING, words::RUN_CHECKING),
    }
}

/// `done`, `now`, `failed` or nothing, for each step of the item.
fn steps(item: &Item) -> Vec<(Step, &'static str)> {
    let Some(seen) = item.seen() else {
        return Vec::new();
    };
    let mut plan: Vec<Step> = seen.progress.plan.clone();
    if seen.put_back {
        plan.push(Step::PuttingBack);
    }
    let now = seen.progress.step;
    let at = plan.iter().position(|step| *step == now);
    let reached = plan.iter().position(|step| *step == seen.reached);
    plan.iter()
        .enumerate()
        .map(|(n, step)| {
            let mark = match item.state {
                // "Already up to date" stops after the download.
                ItemState::Done(_) => match at {
                    Some(at) if n <= at => "done",
                    _ => "",
                },
                _ if seen.put_back && *step != Step::PuttingBack => match reached {
                    Some(reached) if n < reached => "done",
                    Some(reached) if n == reached => "failed",
                    _ => "",
                },
                ItemState::Refused(_) if seen.put_back => "done",
                ItemState::Refused(_) => match at {
                    Some(at) if n < at => "done",
                    Some(at) if n == at => "failed",
                    _ => "",
                },
                _ => match at {
                    Some(at) if n < at => "done",
                    Some(at) if n == at => "now",
                    _ => "",
                },
            };
            (*step, mark)
        })
        .collect()
}

/// How far one part is, of 100.
fn percent(part: &Part) -> u64 {
    match part.state {
        PartState::Done | PartState::Downloaded | PartState::Here => 100,
        _ if part.total == 0 => 0,
        _ => (part.got.saturating_mul(100) / part.total).min(100),
    }
}

fn counts(parts: &[Part]) -> (usize, usize, usize) {
    let here = parts.iter().filter(|p| p.state == PartState::Here).count();
    let done = parts.iter().filter(|p| p.state == PartState::Done).count();
    (parts.len(), here, done)
}

/// Bytes downloaded, as far as the parts say.
fn downloaded(parts: &[Part]) -> u64 {
    parts
        .iter()
        .map(|part| match part.state {
            PartState::Downloading => part.got,
            PartState::Downloaded | PartState::Unpacking | PartState::Done => part.total,
            _ => 0,
        })
        .fold(0, u64::saturating_add)
}

/// Whether the update went past the download.
fn went_on(item: &Item) -> bool {
    item.seen()
        .is_some_and(|seen| !matches!(seen.progress.step, Step::Checking | Step::Downloading))
}

/// The block's one line: what it is doing, or what came of it.
fn line(item: &Item, waits_for: Option<&str>) -> String {
    let (named, here, done) = counts(item.parts());
    match item.state {
        ItemState::Waiting => waits_for.map_or_else(
            || words::RUN_WAITING_TURN.to_string(),
            words::run_waiting_for,
        ),
        ItemState::Working if item.told.silent => words::run_update_ghostship(item.host),
        ItemState::Working => {
            let Some(seen) = item.seen() else {
                return words::RUN_ASKING.to_string();
            };
            let progress = &seen.progress;
            let parts = words::run_parts(progress.all_listed, named, here, done);
            match progress.step {
                Step::Downloading if named == 0 => words::RUN_NAMING.to_string(),
                Step::Downloading => match downloaded(&progress.parts) {
                    0 => parts,
                    bytes => words::run_so_far(&parts, bytes),
                },
                step if named == 0 => step_words(step).1.to_string(),
                step => words::run_then(step_words(step).1, &parts),
            }
        }
        // Parts are counted only when the new image went into use.
        ItemState::Done(_) if named > 0 && went_on(item) => {
            words::run_parts_done(named, here, downloaded(item.parts()))
        }
        ItemState::Done(said) if item.told.silent => [
            words::run_update_ghostship(item.host),
            bulk::brief(said).into_owned(),
        ]
        .join(words::SPACE_DOT),
        ItemState::Done(said) if said.is_empty() => words::RUN_UPDATED.to_string(),
        ItemState::Done(said) | ItemState::Refused(said) => bulk::brief(said).into_owned(),
        ItemState::NoAnswer => words::BULK_NO_ANSWER.to_string(),
    }
}

fn kind(item: &Item) -> &'static str {
    match item.state {
        ItemState::Waiting => "waiting",
        ItemState::Working => "working",
        ItemState::Done(_) => "done",
        ItemState::Refused(_) | ItemState::NoAnswer => "refused",
    }
}

fn state_word(item: &Item) -> &'static str {
    match item.state {
        ItemState::Waiting => words::BULK_WAITING,
        ItemState::Working => words::BULK_WORKING,
        ItemState::Done(_) => words::BULK_DONE,
        ItemState::Refused(_) if item.told.by_hand => words::RUN_BY_HAND,
        ItemState::Refused(_) if item.seen().is_some() => words::RUN_NOT_UPDATED,
        ItemState::Refused(_) => words::BULK_REFUSED,
        ItemState::NoAnswer => words::BULK_NO_ANSWER,
    }
}

/// The thin bar: a piece for each step; the download fills by parts done.
fn mini(item: &Item) -> Markup {
    let marks = steps(item);
    let to_get: Vec<&Part> = item
        .parts()
        .iter()
        .filter(|part| part.state != PartState::Here)
        .collect();
    let pieces = u64::try_from(to_get.len()).unwrap_or(1).max(1);
    let got = to_get.iter().map(|part| percent(part)).sum::<u64>() / pieces;
    html! {
        span.run-mini aria-hidden="true" {
            @if marks.is_empty() && *item.state == ItemState::Working {
                progress.run-seg.moving {}
            }
            @for (step, mark) in &marks {
                @let value = match (*mark, step) {
                    ("now", Step::Downloading) => got,
                    ("", _) => 0,
                    _ => 100,
                };
                progress class=([words::RUN_SEG_CLASS, mark].concat()) max="100" value=(value) {}
            }
        }
    }
}

fn part_word(state: PartState) -> &'static str {
    match state {
        PartState::Waiting => words::RUN_PART_WAITING,
        PartState::Started | PartState::Other => words::RUN_PART_STARTED,
        PartState::Downloaded => words::RUN_PART_GOT,
        PartState::Unpacking => words::RUN_PART_UNPACKING,
        PartState::Done | PartState::Here => words::RUN_PART_DONE,
        PartState::Downloading => "",
    }
}

fn part_class(state: PartState) -> &'static str {
    match state {
        PartState::Here => "here",
        PartState::Waiting => "waiting",
        PartState::Started | PartState::Other => "started",
        PartState::Downloading => "getting",
        PartState::Downloaded => "got",
        PartState::Unpacking => "unpacking",
        PartState::Done => "done",
    }
}

/// Every part as a small square, and a row for each one downloaded.
pub(super) fn drawing(item: &Item) -> Markup {
    let parts = item.parts();
    let many = parts
        .iter()
        .filter(|part| part.state != PartState::Here)
        .count()
        > 8;
    html! {
        div.run-cells aria-hidden="true" {
            @for part in parts {
                progress class=([words::RUN_CELL_CLASS, part_class(part.state)].concat()) title=(part.id) max="100" value=(percent(part)) {}
            }
        }
        div.run-parts.many[many] {
            @for part in parts.iter().filter(|part| part.state != PartState::Here) {
                @let getting = part.state == PartState::Downloading;
                @let speed = item.seen().and_then(|seen| seen.rates.get(&part.id)).copied().filter(|rate| *rate > 0 && getting);
                div class=([words::RUN_PART_CLASS, part_class(part.state)].concat()) {
                    code { (part.id) }
                    progress max="100" value=(percent(part)) aria-label=(part.id) {}
                    span {
                        @if getting && part.total > 0 { (words::run_size_of(part.got, part.total)) }
                        @else if getting && part.got > 0 { (words::run_size(part.got)) }
                        @else if part.total > 0 { (words::run_size(part.total)) }
                    }
                    span { @if let Some(speed) = speed { (words::run_speed(speed)) } }
                    span {
                        @if let Some(speed) = speed.filter(|_| part.total > part.got) {
                            (words::run_left((part.total - part.got).div_ceil(speed)))
                        } @else {
                            (part_word(part.state))
                        }
                    }
                    span { @if part.total > 0 { (words::run_percent(percent(part))) } }
                }
            }
        }
    }
}

/// What "Show details" holds: the engine's words for each part, the steps
/// taken, what compose or systemd printed, and the host's message.
fn text(item: &Item) -> String {
    let mut lines: Vec<String> = Vec::new();
    // A stack's own output says its parts and steps.
    if item.told.output.is_empty() {
        for part in item.parts() {
            let word = match part.state {
                PartState::Here => words::ENGINE_HERE,
                PartState::Waiting => words::ENGINE_WAITING,
                PartState::Started | PartState::Other => words::ENGINE_STARTED,
                PartState::Downloading => words::ENGINE_GETTING,
                PartState::Downloaded => words::ENGINE_GOT,
                PartState::Unpacking => words::ENGINE_UNPACKING,
                PartState::Done => words::ENGINE_DONE,
            };
            let mut line = [part.id.as_str(), words::COLON, word].concat();
            if matches!(part.state, PartState::Downloading | PartState::Unpacking) && part.total > 0
            {
                line.push_str(words::SPACE);
                line.push_str(&words::run_size_of(part.got, part.total));
            }
            lines.push(line);
        }
        for (step, mark) in steps(item) {
            if !mark.is_empty() && step != Step::Downloading {
                lines.push(words::run_step_line(step_words(step).1, item.name));
            }
        }
    } else {
        lines.extend(item.told.output.iter().cloned());
    }
    if !item.said().is_empty() {
        lines.push(item.said().to_string());
    }
    lines.join("\n")
}

fn head(item: &Item, line: &str) -> Markup {
    let time = match (item.told.started, item.told.ended) {
        (Some(started), Some(ended)) => words::run_took(ended - started),
        (Some(started), None) => words::run_time(crate::web::now() - started),
        _ => String::new(),
    };
    let word = state_word(item);
    html! {
        span.run-mark aria-hidden="true" {}
        span.run-name { (item.name) span.muted { (words::run_on(item.host)) } }
        span class=([words::BULK_STATE_CLASS, kind(item)].concat()) { (word) }
        span.run-line title=(line) { (line) }
        (mini(item))
        span.run-time.muted { (time) }
    }
}

fn card(item: &Item, line: &str, open: bool) -> Markup {
    let shown = text(item);
    // One being worked on is a fold from the start, so it can be the one open.
    let at_work = *item.state == ItemState::Working && !item.told.silent;
    // Details that only repeat the line above are none.
    let no_more = shown.is_empty() || shown == line;
    let empty = !at_work && item.parts().is_empty() && steps(item).is_empty() && no_more;
    let key = item.at.to_string();
    html! {
        // Nothing to open: just the line.
        @if empty {
            div.run-card data-kind=(kind(item)) { div.run-head { (head(item, line)) } }
        } @else {
            details.run-card data-kind=(kind(item)) data-item=(key) open[open] {
                summary.run-head { (head(item, line)) }
                div.run-body {
                    (drawing(item))
                    ol.run-steps {
                        @for (step, mark) in steps(item) {
                            li class=(mark) { (step_words(step).0) }
                        }
                    }
                    // Not where the line above has already said all of it.
                    @if matches!(item.state, ItemState::Refused(_)) && !item.said().is_empty() && item.said() != line {
                        p.run-problem { (item.said()) }
                    }
                    @if !shown.is_empty() {
                        details.run-text data-keep=(key) {
                            summary { (words::BULK_DETAILS) span.visually-hidden { (words::SPACE) (item.name) } }
                            pre tabindex="0" { (shown) }
                        }
                    }
                }
            }
        }
    }
}

/// The blocks, in the run's order.
pub fn run_cards(run: &Run) -> Markup {
    let items: Vec<Item> = run
        .items
        .iter()
        .enumerate()
        .map(|(at, (machine, name, state))| Item {
            at,
            name: match &run.job {
                Job::Deploy(deploy) => &deploy.shown,
                _ => name,
            },
            host: run
                .names
                .get(machine)
                .map_or(machine.as_str(), String::as_str),
            state,
            told: run.told.get(at).cloned().unwrap_or_default(),
        })
        .collect();
    let finished = items.iter().filter(|item| item.state.finished()).count();
    // Open as drawn: the first one working, or the only one, or the first
    // that failed.
    let open = items
        .iter()
        .find(|item| *item.state == ItemState::Working && !item.told.silent)
        .or_else(|| {
            items
                .iter()
                .find(|item| run.finished() && matches!(item.state, ItemState::Refused(_)))
        })
        .or_else(|| items.first().filter(|_| items.len() == 1))
        .map(|item| item.at);
    html! {
        p.run-count role="status" { (words::run_count(finished, items.len())) }
        div.run-list {
            @for item in &items {
                // On one host one goes after another: the one it waits for.
                @let own = run.items.get(item.at).map(|own| &own.0);
                @let ahead = items.iter().zip(&run.items).take(item.at).rev()
                    .find(|(other, (machine, _, _))| !other.state.finished() && Some(machine) == own)
                    .map(|(other, _)| other.name);
                (card(item, &line(item, ahead), open == Some(item.at)))
            }
        }
    }
}

/// The part of the page under its heading: what the script asks for again.
pub fn live(run: &Run) -> Markup {
    html! {
        div data-run data-finished[run.finished()]
            data-pause=(words::RUN_PAUSE) data-resume=(words::RUN_RESUME) data-failed=(words::RUN_FAILED) {
            (run_cards(run))
            @if run.finished() { p role="status" { (words::BULK_RUN_FINISHED) } }
        }
    }
}

/// The whole of a run's page under the heading.
pub fn body(run: &Run) -> Markup {
    html! {
        @if !run.finished() {
            p.run-tools {
                button.button.button-secondary type="button" data-run-pause hidden { (words::RUN_PAUSE) }
                noscript { a href="" { (words::RUN_RELOAD) } }
            }
        }
        (live(run))
        script src=(UPDATE_RUN_SCRIPT_PATH) defer {}
    }
}

#[cfg(test)]
#[path = "../machines_run_tests.rs"]
mod tests;

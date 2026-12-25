//! A drive's SMART attribute table (Hosts > Drives > Attributes): critical
//! first, with each attribute's history from the hourly snapshots.

use ghostship_proto::{Attribute, Drive};
use maud::{Markup, html};

use crate::machines::drive_attributes::{self, Status};
use crate::machines::drive_limits::Limit;
use crate::machines::words;
use crate::web::pages::common::MACHINES_ONE;
use crate::web::pages::machines_shared::shown_time;
use crate::web::pages::machines_tabs::One;
use crate::web::pieces::chart::spark;
use crate::web::pieces::chips::{self, State};
use crate::web::pieces::tabs::{self, Choice};

/// The address of a drive's attribute table.
pub fn address(machine: &str, device: &str, all: bool) -> String {
    [
        MACHINES_ONE,
        "?id=",
        &crate::web::form::percent_encode(machine),
        "&tab=drives&drive=",
        &crate::web::form::percent_encode(device),
        if all { "&attributes=all" } else { "" },
        "#attributes",
    ]
    .concat()
}

fn chip(status: Status) -> Markup {
    match status {
        Status::Failed => chips::state(State::Problem, words::ATTR_FAILED),
        Status::Watch => chips::state(State::Warning, words::ATTR_WATCH),
        Status::Passed => chips::state(State::Good, words::ATTR_PASSED),
        Status::Shown => chips::state(State::Unknown, words::ATTR_SHOWN),
    }
}

/// The limit set for this attribute of this drive, if there is one.
fn limit_of<'a>(one: &One<'a>, drive: &Drive, row: &Attribute) -> Option<&'a Limit> {
    one.drive_limits.iter().find(|limit| {
        limit.device == drive.device && limit.model == drive.model && limit.key.is(row)
    })
}

/// The table, with its filter, for one drive.
pub fn table(one: &One<'_>, drive: &Drive) -> Markup {
    let title = crate::machines::drive_notes::title(one.drive_notes, drive);
    let back = crate::web::pages::machines_tabs::tab_address(
        &one.machine.id,
        crate::web::pages::machines_tabs::Tab::Drives,
    );
    let facts = words::drive_facts(drive).join(words::FACTS_JOIN);
    let Some((hour, latest)) = one.attributes.last() else {
        return html! {
            section #attributes {
                h2 { (words::ATTR_HEADING) (words::NAME_JOIN) (title) }
                @if !facts.is_empty() { p { (facts) } }
                p { (words::ATTR_NONE) }
                p { a href=(back) { (words::ATTR_BACK) } }
            }
        };
    };
    let is_ata = latest.iter().any(|row| row.id > 0);
    let shown: Vec<&Attribute> = latest
        .iter()
        .filter(|row| {
            one.attributes_all
                || drive_attributes::is_critical(row)
                || matches!(
                    drive_attributes::status(row),
                    Status::Failed | Status::Watch
                )
        })
        .collect();
    let judged = one.judged(drive);
    let hidden = latest.len() - shown.len();
    // Each attribute's raw numbers over the snapshots, oldest first.
    let history = |row: &Attribute| -> Vec<f64> {
        one.attributes
            .iter()
            .filter_map(|(_, rows)| {
                rows.iter()
                    .find(|other| other.id == row.id && other.name == row.name)
            })
            .map(|other| other.raw as f64)
            .collect()
    };
    let choices = [
        Choice {
            href: address(&one.machine.id, &drive.device, false),
            label: words::ATTR_CRITICAL,
            count: None,
            chosen: !one.attributes_all,
        },
        Choice {
            href: address(&one.machine.id, &drive.device, true),
            label: words::ATTR_ALL,
            count: Some(latest.len()),
            chosen: one.attributes_all,
        },
    ];
    html! {
        section #attributes {
            h2 { (words::ATTR_HEADING) (words::NAME_JOIN) (title) (' ') code { (drive.device) } }
            @if !facts.is_empty() { p { (facts) } }
            (tabs::choice(words::ATTR_FILTER, &choices))
            // A wide table scrolls inside its own box, so a narrow page card cannot clip it.
            div.table-wrap { table.machine-table.attributes {
                thead { tr {
                    th scope="col" { (words::ATTR_COL_STATUS) }
                    @if is_ata { th scope="col" { (words::ATTR_COL_ID) } }
                    th scope="col" { (words::ATTR_COL_NAME) }
                    @if is_ata {
                        th scope="col" { (words::ATTR_COL_VALUE) }
                        th scope="col" { (words::ATTR_COL_WORST) }
                    }
                    th scope="col" { (words::ATTR_COL_THRESHOLD) }
                    th scope="col" { (words::ATTR_COL_LIMIT) }
                    th scope="col" { (words::ATTR_COL_RAW) }
                    th scope="col" { (words::ATTR_COL_HISTORY) }
                } }
                tbody {
                    @for row in &shown {
                        @let status = drive_attributes::status(row);
                        // Held back by a limit: neither to watch nor simply passed.
                        @let within = status == Status::Watch && judged.holds_back(row);
                        tr.attr-failed[status == Status::Failed] {
                            td { @if within { (chips::state(State::Unknown, words::ATTR_WITHIN)) } @else { (chip(status)) } }
                            @if is_ata { td { (row.id) } }
                            td title=[words::attribute_hint(row)] { (words::attribute_name(row)) }
                            @if is_ata {
                                td { (row.value.map_or_else(String::new, |n| n.to_string())) }
                                td { (row.worst.map_or_else(String::new, |n| n.to_string())) }
                            }
                            td { (row.threshold.map_or_else(String::new, |n| n.to_string())) }
                            td { (limit_of(one, drive, row).map_or_else(String::new, |limit| limit.most.to_string())) }
                            td { (words::attribute_raw(row)) }
                            td.attr-history.attr-failed[status == Status::Failed].attr-watch[status == Status::Watch && !within].attr-ok[!matches!(status, Status::Failed | Status::Watch)] { (spark(&history(row))) }
                        }
                    }
                }
            } }
            @if hidden > 0 && !one.attributes_all {
                p.hint { (words::attr_hidden(hidden)) }
            }
            p.hint { (words::attr_as_of(&shown_time(Some(hour * 3600)))) (' ') (words::ATTR_NOTE) }
            p { a href=(back) { (words::ATTR_BACK) } }
        }
    }
}

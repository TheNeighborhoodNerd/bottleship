//! An admin's own limits for a drive's SMART readings (#593): the form under
//! the attribute table, and what a drive's card says about them.

use ghostship_proto::Drive;
use maud::{Markup, html};

use crate::machines::drive_attributes::{self, Status};
use crate::machines::drive_limits::{Judged, Key, Limit, MAX_REASON, Refused};
use crate::machines::words;
use crate::web::pages::common::ADMIN_MACHINES_DRIVE_LIMIT;
use crate::web::pages::machines_tabs::One;
use crate::web::ui::hidden_field;

fn name(key: &Key) -> String {
    words::reading_name(key.id, &key.name)
}

/// Why a drive is as it is, on its card: what is wrong, and each count that
/// has a limit with that limit.
pub fn reasons(judged: &Judged<'_>) -> Markup {
    // The worst attribute, unless a line below says it with its limit.
    let worst = drive_attributes::worst(&judged.drive.attributes)
        .map(|(row, _)| row)
        .filter(|row| !judged.passed.iter().any(|(limit, _)| limit.key.is(row)));
    html! {
        @if let Some(row) = worst {
            p.drive-reason { (words::attribute_reason(row)) }
        }
        @for (limit, count) in judged.passed.iter().chain(&judged.within) {
            p.drive-reason { (words::drive_limit_line(&name(&limit.key), *count, limit.most)) }
        }
    }
}

/// The limits of the drive whose attributes are open, outside the live
/// region (a refresh would drop what is being typed). Nothing when it has no
/// limit and no reading one could be set for.
pub fn section(one: &One<'_>) -> Markup {
    let Some(drive) = one.drive.and_then(|device| {
        one.latest?
            .drives
            .iter()
            .find(|drive| drive.device == device)
    }) else {
        return html! {};
    };
    let limits: Vec<&Limit> = one
        .drive_limits
        .iter()
        .filter(|limit| limit.device == drive.device && limit.model == drive.model)
        .collect();
    // What is to watch and has no limit yet, with its count.
    let open: Vec<(Key, u64)> = drive
        .attributes
        .iter()
        .filter(|row| drive_attributes::status(row) == Status::Watch)
        .filter_map(|row| Some((Key::of(row)?, drive_attributes::counted(row))))
        .filter(|(key, _)| !limits.iter().any(|limit| limit.key == *key))
        .collect();
    let refused = one.limit_said.and_then(Refused::from_word);
    let said = match one.limit_said {
        Some("saved") => Some(words::DRIVE_LIMIT_SAVED),
        Some("removed") => Some(words::DRIVE_LIMIT_REMOVED),
        _ => None,
    };
    if limits.is_empty() && open.is_empty() && refused.is_none() && said.is_none() {
        return html! {};
    }
    let judged = one.judged(drive);
    html! {
        section #drive-limits {
            h2 { (words::DRIVE_LIMITS_HEADING) }
            p { (words::DRIVE_LIMITS_INTRO) }
            @if let Some(why) = refused {
                p.notice.notice-important role="alert" { (words::drive_limit_refused(why)) }
            } @else if let Some(said) = said {
                p.notice role="status" { (said) }
            }
            @if one.limits_locked {
                p.hint { (words::DRIVE_LIMITS_LOCKED) }
            } @else if drive.power_on_hours.is_none() && !open.is_empty() {
                p.hint { (words::DRIVE_LIMITS_NO_HOURS) }
            }
            ul.drive-notes {
                @for limit in &limits {
                    li {
                        @if one.limits_locked {
                            (name(&limit.key)) (words::NAME_JOIN) (limit.most) (' ') (limit.reason)
                        } @else {
                            (form(one, drive, &limit.key, limit.most, limit.key.count(drive), Some(limit)))
                        }
                        p.hint { (words::drive_limit_set_by(limit.set_by.as_deref(), &words::stamp(limit.set_at, one.zone), limit.count_then)) }
                        @if judged.set_aside.contains(limit) {
                            p.hint { (words::DRIVE_LIMIT_ASIDE) }
                        }
                    }
                }
                @if !one.limits_locked && drive.power_on_hours.is_some() {
                    @for (key, count) in &open {
                        li { (form(one, drive, key, *count, Some(*count), None)) }
                    }
                }
            }
        }
    }
}

/// One reading's limit: the count, the reason, Save, and Remove when there
/// is one already.
fn form(
    one: &One<'_>,
    drive: &Drive,
    key: &Key,
    most: u64,
    count: Option<u64>,
    limit: Option<&Limit>,
) -> Markup {
    html! {
        form method="post" action=(ADMIN_MACHINES_DRIVE_LIMIT) {
            (hidden_field("id", &one.machine.id))
            (hidden_field("device", &drive.device))
            (hidden_field("model", &drive.model))
            (hidden_field("attribute", &key.id.to_string()))
            (hidden_field("name", &key.name))
            label {
                span { (words::drive_limit_label(&name(key))) }
                input.text-input type="number" name="most" value=(most) min=(count.unwrap_or(1)) required;
            }
            label {
                span { (words::DRIVE_LIMIT_REASON) }
                input.text-input type="text" name="reason" value=(limit.map_or("", |limit| limit.reason.as_str())) maxlength=(MAX_REASON) placeholder=(words::DRIVE_LIMIT_WHY) required;
            }
            button.button.button-secondary type="submit" { (words::DRIVE_LIMIT_SAVE) }
            @if limit.is_some() {
                button.button.button-secondary type="submit" name="remove" value="1" formnovalidate { (words::DRIVE_LIMIT_REMOVE) }
            }
        }
    }
}

//! Maintenance times for status checks (#521, task 6): the list, a form to
//! add one (a one-off time or a weekly one, for chosen checks and groups) and
//! a button to delete one. The rules are in [`crate::uptime::maintenance`].

use axum::response::Response;
use maud::{Markup, html};

use crate::alerts::quiet::words as quiet_words;
use crate::auth::{AdminSession, Event, TwoStepAdminSession, record_admin_change};
use crate::uptime::{self, maintenance};
use crate::web::clock::{self, Moment};
use crate::web::pages::common::{
    ADMIN_ALERTS_PAGE, ADMIN_MONITOR, ADMIN_MONITOR_MAINTENANCE, ADMIN_MONITOR_MAINTENANCE_DELETE,
    answer, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{NoticeKind, Ui, hidden_field, notice, page, submit_button};
use crate::web::{Context, Posted, now};

pub(super) const DAYS: [Text; 7] = [
    Text::MaintenanceMon,
    Text::MaintenanceTue,
    Text::MaintenanceWed,
    Text::MaintenanceThu,
    Text::MaintenanceFri,
    Text::MaintenanceSat,
    Text::MaintenanceSun,
];

/// `GET /admin/monitor/maintenance`.
pub async fn show(_who: AdminSession, context: Context) -> Response {
    let at = now();
    let found = context
        .state
        .db
        .read(move |db| {
            let zone = maintenance::site_zone(db)?;
            let windows = maintenance::list(db)?;
            let mut named = Vec::new();
            for window in windows {
                let (addresses, groups) = maintenance::targets(db, window.id)?;
                named.push((window, addresses, groups));
            }
            Ok((
                named,
                zone,
                uptime::monitors(db, at)?,
                uptime::groups::groups(db)?,
            ))
        })
        .await;
    let (windows, zone, monitors, groups) = match found {
        Ok(found) => found,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let ui = Ui::current();
    let message = match context.query.get("notice") {
        Some("added") => Some((NoticeKind::Done, Text::MaintenanceAddedNotice)),
        Some("deleted") => Some((NoticeKind::Done, Text::MaintenanceDeletedNotice)),
        Some("refused") => Some((NoticeKind::Important, Text::MaintenanceRefusedNotice)),
        _ => None,
    };
    let name_of = |address: &str| {
        monitors
            .iter()
            .find(|m| m.address == address)
            .map_or_else(|| address.to_string(), |m| m.name.clone())
    };
    let main = html! {
        p { a href=(ADMIN_MONITOR) { (ui.t(Text::MonitorBackLink)) } }
        h1 { (ui.t(Text::CheckMaintenanceTitle)) }
        p { (ui.t(Text::CheckMaintenanceIntro)) }
        p.hint { (quiet_words::FROM_MAINTENANCE) a href=([ADMIN_ALERTS_PAGE, "#quiet-hours"].concat()) { (quiet_words::LINK) } "." }
        p.hint { (ui.t_with(Text::MaintenanceZoneHint, zone.iana_name().unwrap_or(uptime::words::UTC))) }
        @if let Some((kind, text)) = message { (notice(&ui, kind, text)) }
        @if windows.is_empty() {
            p { (ui.t(Text::MaintenanceNone)) }
        } @else {
            ul.maintenance-list {
                @for (window, addresses, group_ids) in &windows {
                    li.card {
                        h2 { (window.name) }
                        @if maintenance::is_on(window, at, &zone) {
                            p { span.status-light.status-maintenance { (ui.t(Text::MaintenanceOnNow)) } }
                        }
                        dl.monitor-numbers {
                            @if window.weekly {
                                div { dt { (ui.t(Text::MaintenanceDays)) } dd {
                                    @for (bit, day) in DAYS.iter().enumerate() {
                                        @if window.weekdays >> bit & 1 == 1 { (ui.t(*day)) (' ') }
                                    }
                                } }
                                div { dt { (ui.t(Text::MaintenanceAt)) } dd { (format!("{:02}:{:02}", window.start_minute / 60, window.start_minute % 60)) } }
                                div { dt { (ui.t(Text::MaintenanceLength)) } dd { (window.length_minutes) } }
                            } @else {
                                div { dt { (ui.t(Text::MaintenanceStarts)) } dd { (Moment::in_zone(window.starts_at.unwrap_or(0), &zone).shown) } }
                                div { dt { (ui.t(Text::MaintenanceEnds)) } dd { (Moment::in_zone(window.ends_at.unwrap_or(0), &zone).shown) } }
                            }
                        }
                        p {
                            @for address in addresses { (name_of(address)) (uptime::words::LIST_JOIN) }
                            @for id in group_ids {
                                @if groups.iter().any(|g| g.id == *id) { (uptime::groups::path(&groups, *id)) (uptime::words::LIST_JOIN) }
                            }
                        }
                        form method="post" action=(ADMIN_MONITOR_MAINTENANCE_DELETE) {
                            (hidden_field("id", &window.id.to_string()))
                            button.button.button-secondary type="submit" aria-label=(ui.t_with(Text::MaintenanceDeleteNamed, &window.name)) { (ui.t(Text::MonitorDelete)) }
                        }
                    }
                }
            }
        }
        (crate::web::ui::section(&ui, "maintenance-add", Text::MaintenanceAddHeading, None, html! {
            form method="post" action=(ADMIN_MONITOR_MAINTENANCE) {
                div.field {
                    label.label for="maintenance-name" { (ui.t(Text::MaintenanceName)) }
                    input.text-input #maintenance-name type="text" name="name" maxlength=(maintenance::MOST_NAME_CHARS) required;
                }
                fieldset.field {
                    div.choices {
                        div.choice {
                            input type="radio" id="maintenance-once" name="kind" value="once" checked;
                            label for="maintenance-once" { (ui.t(Text::MaintenanceOnce)) }
                        }
                        div.choice {
                            input type="radio" id="maintenance-weekly" name="kind" value="weekly";
                            label for="maintenance-weekly" { (ui.t(Text::MaintenanceWeekly)) }
                        }
                    }
                }
                div.field {
                    label.label for="maintenance-starts" { (ui.t(Text::MaintenanceStarts)) }
                    input.text-input #maintenance-starts type="datetime-local" name="starts";
                }
                div.field {
                    label.label for="maintenance-ends" { (ui.t(Text::MaintenanceEnds)) }
                    input.text-input #maintenance-ends type="datetime-local" name="ends";
                }
                fieldset.field {
                    legend.label { (ui.t(Text::MaintenanceDays)) }
                    div.choices {
                        @for (bit, day) in DAYS.iter().enumerate() {
                            @let id = format!("maintenance-day-{bit}");
                            div.choice {
                                input type="checkbox" id=(id) name="day" value=(bit);
                                label for=(id) { (ui.t(*day)) }
                            }
                        }
                    }
                }
                div.field {
                    label.label for="maintenance-at" { (ui.t(Text::MaintenanceAt)) }
                    input.text-input #maintenance-at type="time" name="at" value="03:00";
                }
                div.field {
                    label.label for="maintenance-length" { (ui.t(Text::MaintenanceLength)) }
                    input.text-input #maintenance-length type="number" name="length" min="1" max=(maintenance::MOST_MINUTES) value="60";
                }
                fieldset.field {
                    legend.label { (ui.t(Text::MaintenanceWhich)) }
                    div.choices {
                        @for monitor in &monitors {
                            @let id = format!("maintenance-check-{}", crate::web::form::percent_encode(&monitor.address));
                            div.choice {
                                input type="checkbox" id=(id) name="check" value=(monitor.address);
                                label for=(id) { (monitor.name) }
                            }
                        }
                    }
                }
                @if !groups.is_empty() {
                    fieldset.field {
                        legend.label { (ui.t(Text::MaintenanceGroups)) }
                        div.choices {
                            @for group in &groups {
                                @let id = format!("maintenance-group-{}", group.id);
                                div.choice {
                                    input type="checkbox" id=(id) name="group" value=(group.id);
                                    label for=(id) { (uptime::groups::path(&groups, group.id)) }
                                }
                            }
                        }
                    }
                }
                (submit_button(&ui, Text::MaintenanceAdd))
            }
        }))
    };
    page(&ui, Text::CheckMaintenanceTitle, false, main)
}

/// `POST /admin/monitor/maintenance` (two-step, logged).
pub async fn add(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let ui = Ui::current();
    let zone = ui.time_zone.clone();
    let weekly = answer(&answers, "kind") == "weekly";
    let mut weekdays = 0i64;
    for word in answers.all("day") {
        if let Ok(bit @ 0..=6) = word.parse::<i64>() {
            weekdays |= 1 << bit;
        }
    }
    let (hour, minute) = answer(&answers, "at")
        .split_once(':')
        .and_then(|(h, m)| Some((h.parse::<i64>().ok()?, m.parse::<i64>().ok()?)))
        .unwrap_or((-1, -1));
    let draft = maintenance::Draft {
        name: answer(&answers, "name").to_string(),
        weekly,
        starts_at: clock::parse_local(answer(&answers, "starts"), &zone),
        ends_at: clock::parse_local(answer(&answers, "ends"), &zone),
        weekdays,
        start_minute: if (0..24).contains(&hour) && (0..60).contains(&minute) {
            hour * 60 + minute
        } else {
            -1
        },
        length_minutes: answer(&answers, "length").parse().unwrap_or(0),
    };
    let addresses: Vec<String> = answers.all("check").map(str::to_string).collect();
    let groups: Vec<i64> = answers
        .all("group")
        .filter_map(|word| word.parse().ok())
        .collect();
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let name = draft.name.trim().to_string();
    let done = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            // Only checks and groups that exist can be named.
            let real: Vec<String> = addresses
                .into_iter()
                .filter(|address| uptime::words::check_exists(&transaction, address))
                .collect();
            let known: Vec<i64> = groups
                .into_iter()
                .filter(|id| uptime::words::group_exists(&transaction, *id))
                .collect();
            let added = maintenance::add(&transaction, &draft, &real, &known)?;
            if added.is_ok() {
                record_admin_change(
                    &transaction,
                    at,
                    &admin,
                    Event::SettingChanged,
                    uptime::LOG_SUBJECT,
                    Some(("", &uptime::words::maintenance_entry(&name))),
                    from,
                )?;
            }
            transaction.commit()?;
            Ok(added.is_ok())
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(true) => redirect(&[ADMIN_MONITOR_MAINTENANCE, "?notice=added"].concat()),
        Ok(false) => redirect(&[ADMIN_MONITOR_MAINTENANCE, "?notice=refused"].concat()),
    }
}

/// `POST /admin/monitor/maintenance/delete` (two-step, logged).
pub async fn delete(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let id = answer(&answers, "id").parse::<i64>().unwrap_or(0);
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let done = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            if let Some(name) = maintenance::remove(&transaction, id)? {
                record_admin_change(
                    &transaction,
                    at,
                    &admin,
                    Event::SettingChanged,
                    uptime::LOG_SUBJECT,
                    Some((&uptime::words::maintenance_entry(&name), "")),
                    from,
                )?;
            }
            transaction.commit()
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(()) => redirect(&[ADMIN_MONITOR_MAINTENANCE, "?notice=deleted"].concat()),
    }
}

/// The link to this page, for the Monitor page.
pub fn link(ui: &Ui) -> Markup {
    html! { a href=(ADMIN_MONITOR_MAINTENANCE) { (ui.t(Text::CheckMaintenanceTitle)) } }
}

//! Machines as a view (#323): how each machine is doing, for admins. A
//! password is enough (it only shows); pairing, removing, containers,
//! services, logs and powers stay on Settings → Machines, behind two-step.
//! Members never see it (2026-11-28).

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::AdminSession;
use crate::machines::{self, Machine, Reading, conditions, words};
use crate::web::pages::common::{
    ADMIN_MACHINE, ADMIN_MACHINES, MACHINES, MACHINES_ONE, server_error,
};
use crate::web::pages::machines_shared::{
    machines_table, now_readings, range_links, recent_graphs, row_state, shown_time, state_words,
};
use crate::web::pages::not_found;
use crate::web::text::Text;
use crate::web::ui::{PageHead, Ui, empty_state, page_head, page_titled};
use crate::web::{Context, now};

/// The warnings shown here: health only. Container, service and host-watch
/// findings stay on Settings → Machines, behind two-step; anything added
/// later stays hidden until it is listed here on purpose.
const SHOWN_KINDS: [conditions::Kind; 4] = [
    conditions::Kind::Disk,
    conditions::Kind::Temperature,
    conditions::Kind::Drive,
    conditions::Kind::Offline,
];

fn visible(found: Vec<conditions::Condition>) -> Vec<conditions::Condition> {
    found
        .into_iter()
        .filter(|condition| SHOWN_KINDS.iter().any(|kind| kind.key() == condition.kind))
        .collect()
}

/// `GET /machines`: every machine in the table, with its search, filter and
/// sort (the same table as Settings → Machines).
pub async fn list(_who: AdminSession, context: Context) -> Response {
    let found = context
        .state
        .db
        .read(|db| {
            let mut rows = Vec::new();
            for machine in machines::list(db)? {
                let latest = machines::latest(db, &machine.id)?;
                let limits = machines::limits::get(db, &machine.id)?;
                rows.push((machine, latest, limits));
            }
            Ok::<_, rusqlite::Error>(rows)
        })
        .await;
    let found = match found {
        Ok(found) => found,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let hub = machines::Hub::new(context.state.db.clone());
    let ui = Ui::current();
    let view =
        machines::table::View::from_query(|name| context.query.get(name).map(str::to_string));
    let rows: Vec<machines::table::Row<'_>> = found
        .iter()
        .map(|(machine, reading, limits)| machines::table::Row {
            machine,
            reading: reading.as_ref(),
            state: row_state(&hub, machine),
            limits: *limits,
        })
        .collect();
    let main = html! {
        (page_head(&ui, words::TITLE, PageHead::lead(ui.t(Text::MachinesViewIntro))))
        @if found.is_empty() {
            (empty_state(&ui, Text::MachinesViewNone, Text::MachinesViewNoneAdminHow, Some(ADMIN_MACHINES)))
        } @else {
            (machines_table(&ui, rows, &view, |machine| [MACHINES_ONE, "?id=", machine.id.as_str()].concat(), false))
        }
    };
    page_titled(&ui, words::TITLE, false, main)
}

/// `GET /machines/one?id=`: one machine's health now and over 24 hours.
pub async fn one(_who: AdminSession, context: Context) -> Response {
    let id = context.query.get("id").unwrap_or("").to_string();
    let range = machines::range::Range::from_key(context.query.get("range").unwrap_or(""));
    let since = now() - range.seconds();
    let found = context
        .state
        .db
        .read(move |db| {
            let Some(machine) = machines::get(db, &id)? else {
                return Ok(None);
            };
            let readings = machines::readings_thinned(db, &id, since, range.bucket())?;
            let warnings = visible(conditions::list(db, &id)?);
            Ok::<_, rusqlite::Error>(Some((machine, readings, warnings)))
        })
        .await;
    let (machine, readings, warnings) = match found {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok(None) => return not_found::missing(&context).await,
        Ok(Some(found)) => found,
    };
    let hub = machines::Hub::new(context.state.db.clone());
    let ui = Ui::current();
    let main = draw_one(&ui, &hub, &machine, &readings, &warnings, range);
    page_titled(&ui, &machine.name, false, main)
}

fn draw_one(
    ui: &Ui,
    hub: &machines::Hub,
    machine: &Machine,
    readings: &[Reading],
    warnings: &[conditions::Condition],
    range: machines::range::Range,
) -> Markup {
    html! {
        h1 { (machine.name) }
        p { (words::state_line(state_words(hub, machine), &shown_time(machine.last_seen))) }
        h2 { (ui.t(Text::MachinesViewWarningsHeading)) }
        @if warnings.is_empty() {
            p { (ui.t(Text::MachinesViewNoWarnings)) }
        } @else {
            ul.conditions {
                @for condition in warnings {
                    li.notice {
                        strong.notice-label {
                            (if condition.level == conditions::Level::Critical { words::CRITICAL } else { words::WARNING })
                        }
                        (' ')
                        (condition.detail)
                        (' ')
                        small { (words::CONDITION_SINCE) (' ') (shown_time(Some(condition.first_seen))) }
                    }
                }
            }
        }
        h2 { (words::NOW_HEADING) }
        @match readings.last() {
            None => p { (words::NO_READINGS) },
            Some(reading) => (now_readings(reading)),
        }
        @if readings.len() > 1 || range != machines::range::Range::Day {
            h2 { (words::range_heading(range)) }
            (range_links(MACHINES_ONE, &machine.id, range))
            @if readings.len() > 1 { (recent_graphs(readings)) }
        }
        p { a href=([ADMIN_MACHINE, "?id=", machine.id.as_str()].concat()) { (ui.t(Text::MachinesViewManageLink)) } }
        p { a href=(MACHINES) { (ui.t(Text::MachinesViewBack)) } }
    }
}

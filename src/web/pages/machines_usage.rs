//! Machines → Usage (#519): one machine's numbers now and its graphs, in
//! folding groups, with one marker across all graphs (a small script).
//! Admins only, like the rest of the view; nothing here needs two-factor.

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::AdminSession;
use crate::machines::{self, Reading, words};
use crate::web::pages::common::{MACHINES, MACHINES_USAGE, server_error};
use crate::web::pages::machines_cards::Numbers;
use crate::web::pages::machines_shared::{Group, graphs_of, range_links};
use crate::web::ui::{PageHead, Ui, empty_state, page_head, page_titled};
use crate::web::{Context, now};

/// `GET /machines/usage?id=&range=`.
pub async fn show(_who: AdminSession, context: Context) -> Response {
    // Stage 3: until a paired machine gives this page, it says how to pair.
    if let Some(answer) = crate::web::pages::pair_first::needs(&context, None).await {
        return answer;
    }
    let range = machines::range::Range::from_key(context.query.get("range").unwrap_or(""));
    let pick = machines::Pick::from_key(context.query.get("stat").unwrap_or(""));
    let wanted = context.query.get("id").unwrap_or("").to_string();
    let zone = Ui::current().time_zone.clone();
    let custom = machines::range::Custom::from_query(
        context.query.get("from").unwrap_or(""),
        context.query.get("to").unwrap_or(""),
        &zone,
        now(),
    );
    let since = custom.map_or(now() - range.seconds(), |c| c.since);
    let until = custom.map_or(i64::MAX, |c| c.until);
    let bucket = custom.map_or(range.bucket(), machines::range::Custom::bucket);
    let found = context
        .state
        .db
        .read(move |db| {
            let all = machines::list(db)?;
            let chosen = all
                .iter()
                .find(|machine| machine.id == wanted)
                .or_else(|| all.first())
                .map(|machine| machine.id.clone());
            let readings = match &chosen {
                Some(id) => machines::readings_picked(db, id, since, until, bucket, pick)?,
                None => Vec::new(),
            };
            Ok::<_, rusqlite::Error>((all, chosen, readings))
        })
        .await;
    let (all, chosen, readings) = match found {
        Ok(found) => found,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let hub = machines::Hub::new(context.state.db.clone());
    let ui = Ui::current();
    let at = now();
    let main = html! {
        (page_head(&ui, words::USAGE_TITLE, PageHead::lead(words::USAGE_INTRO.to_string())))
        @if let Some(id) = chosen.as_deref() {
            @let live = hub.is_connected(id);
            form method="get" action=(MACHINES_USAGE) {
                label for="usage-machine" { (words::USAGE_MACHINE) } (' ')
                select #usage-machine name="id" {
                    @for machine in &all {
                        option value=(machine.id) selected[machine.id == id] { (machine.name) }
                    }
                }
                input type="hidden" name="range" value=(range.key());
                (' ') button.button type="submit" { (words::USAGE_SHOW) }
            }
            (range_links(MACHINES_USAGE, id, range, pick))
            (crate::web::pages::machines_shared::window_form(
                MACHINES_USAGE,
                &[(words::PARAM_ID, id)],
                custom,
                &zone,
            ))
            @if readings.is_empty() {
                p { (words::USAGE_NO_READINGS) }
            } @else {
                @if !live { p.hint { (words::USAGE_QUIET) } }
                (numbers_now(readings.last(), live, at))
                @let (from, to, base) = crate::web::pages::machines_shared::zoom_attributes(&readings, &[MACHINES_USAGE, "?id=", id].concat());
                div.usage-graphs data-from=(from) data-to=(to) data-base=(base) {
                    (group(words::USAGE_GROUP_PROCESSOR, &readings, Group::Processor, true))
                    (group(words::USAGE_GROUP_DISKS, &readings, Group::Disks, false))
                    (group(words::USAGE_GROUP_NETWORK, &readings, Group::Network, false))
                    (group(words::USAGE_GROUP_CONTAINERS, &readings, Group::Containers, false))
                }
                p.hint { (words::USAGE_ZOOM_NOTE) (' ') (words::WINDOW_DRAG_NOTE) }
                script src=(crate::web::assets::MACHINE_USAGE_SCRIPT_PATH) defer {}
            }
        } @else {
            (empty_state(&ui, crate::web::text::Text::MachinesViewNone, crate::web::text::Text::MachinesViewNoneAdminHow, Some(crate::web::pages::common::ADMIN_MACHINES)))
        }
        p { a href=(MACHINES) { (words::USAGE_BACK) } }
    };
    page_titled(&ui, words::USAGE_TITLE, false, main)
}

/// The numbers now, each with a gauge. A quiet machine shows none.
fn numbers_now(latest: Option<&Reading>, live: bool, _at: i64) -> Markup {
    let numbers = Numbers::of(latest, live);
    let boxes = [
        (words::RING_CPU, numbers.cpu, words::UNIT_PERCENT, true),
        (
            words::RING_MEMORY,
            numbers.memory,
            words::UNIT_PERCENT,
            true,
        ),
        (words::RING_DISK, numbers.disk, words::UNIT_PERCENT, true),
        (words::RING_TEMP, numbers.heat, words::UNIT_CELSIUS, false),
    ];
    html! {
        section aria-label=(words::USAGE_NOW) {
            div.usage-numbers {
                @for (label, value, unit, gauge) in boxes {
                    div.usage-number {
                        span { (label) }
                        strong { (words::ring_value(value, unit)) }
                        @if let (true, Some(share)) = (gauge, value) {
                            meter min="0" max="100" value=(share) { (words::ring_value(value, unit)) }
                        } @else if value.is_none() {
                            span.hint { (words::RING_NOT_KNOWN) }
                        }
                    }
                }
            }
        }
    }
}

fn group(title: &str, readings: &[Reading], which: Group, open: bool) -> Markup {
    let drawn = graphs_of(readings, which);
    let body = drawn.into_string();
    html! {
        @if !body.is_empty() {
            details.usage-group open[open] {
                summary { (title) }
                (maud::PreEscaped(body))
            }
        }
    }
}

//! The Events part of a machine's storage page (C5 Task 11): the engine's
//! events of the last hour, then, with JavaScript, what comes after every
//! five seconds while the page is open. Filter by kind (the address) and
//! by action or name (the search, also live). Desktop first: one full-width
//! table, newest at the bottom like the logs.
//!
//! On the Admin's machine, the Admin's alone, like its logs (#211).

use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use ghostship_proto::events::{EngineEvent, EventKind, FEATURE_EVENTS, FIRST_SECONDS_BACK, WORD};
use maud::{Markup, html};

use crate::auth::TwoStepAdminSession;
use crate::machines::{self, Machine, words};
use crate::web::pages::machine_storage::{Part, engine_nav, storage_address};
use crate::web::ui::{Ui, page_titled};
use crate::web::{Context, now};

const NS: i64 = 1_000_000_000;

/// What the address asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub kind: Option<EventKind>,
    pub search: String,
}

impl Shown {
    pub fn from_query(query: &crate::web::form::FormAnswers) -> Self {
        let kind = query
            .get("kind")
            .map(EventKind::from_word)
            .filter(|kind| *kind != EventKind::Other);
        let search = query
            .get("q")
            .unwrap_or("")
            .trim()
            .chars()
            .take(60)
            .collect::<String>()
            .to_lowercase();
        Self { kind, search }
    }

    pub fn fits(&self, event: &EngineEvent) -> bool {
        self.search.is_empty()
            || event.action.to_lowercase().contains(&self.search)
            || event.name.to_lowercase().contains(&self.search)
            || event.image.to_lowercase().contains(&self.search)
    }

    fn kinds(&self) -> Vec<EventKind> {
        self.kind.into_iter().collect()
    }
}

/// Seconds matter for events: `2026-12-14 01:56:07` (UTC, like the logs).
fn time(at_ns: i64) -> String {
    jiff::Timestamp::from_second(at_ns.div_euclid(NS))
        .map(|at| at.strftime(crate::web::logs_bits::LINE_TIME).to_string())
        .unwrap_or_default()
}

fn kind_words(kind: EventKind) -> &'static str {
    match kind {
        EventKind::Container => words::EVENTS_CONTAINER,
        EventKind::Image => words::EVENTS_IMAGE_KIND,
        EventKind::Volume => words::EVENTS_VOLUME,
        EventKind::Network => words::EVENTS_NETWORK,
        EventKind::Other => words::EVENTS_OTHER,
    }
}

fn row(event: &EngineEvent) -> Markup {
    html! {
        tr {
            td { (time(event.at_ns)) }
            td { (kind_words(event.kind)) }
            td { code { (event.action) } }
            td { (event.name) }
            td { @if !event.image.is_empty() { code { (event.image) } } }
        }
    }
}

/// One event for the page's script (text only; it sets `textContent`).
pub fn event_json(event: &EngineEvent) -> serde_json::Value {
    serde_json::json!({
        "time": time(event.at_ns),
        "kind": kind_words(event.kind),
        "action": event.action,
        "name": event.name,
        "image": event.image,
    })
}

fn filters(machine: &Machine, shown: &Shown) -> Markup {
    html! {
        form.table-bar method="get" action=(crate::web::pages::common::CONTAINERS_STORAGE) {
            input type="hidden" name="id" value=(machine.id);
            input type="hidden" name="part" value="events";
            label for="events-kind" { (words::EVENTS_KIND) }
            select #events-kind name="kind" {
                option value="" selected[shown.kind.is_none()] { (words::EVENTS_ALL) }
                @for kind in EventKind::SHOWN {
                    option value=(kind.word()) selected[shown.kind == Some(kind)] { (kind_words(kind)) }
                }
            }
            label for="events-search" { (words::EVENTS_SEARCH) }
            input.text-input #events-search type="search" name="q" value=(shown.search) maxlength="60";
            button.button.button-secondary type="submit" { (words::SEARCH_BUTTON) }
        }
    }
}

fn table(machine: &Machine, shown: &Shown, events: &[EngineEvent], cut: bool) -> Markup {
    let fitting: Vec<&EngineEvent> = events.iter().filter(|event| shown.fits(event)).collect();
    let newest = events.iter().map(|event| event.at_ns).max().unwrap_or(0);
    let mut source = [
        storage_address(&machine.id, Part::Events).as_str(),
        "&format=json",
    ]
    .concat();
    if let Some(kind) = shown.kind {
        source.push_str("&kind=");
        source.push_str(kind.word());
    }
    html! {
        @if cut { p.hint { (words::EVENTS_CUT) } }
        section.ct-box {
        div.ct-boxhead {
            h2 { (words::EVENTS_PART) }
            (filters(machine, shown))
        }
        div.ct-scroll {
        table.machine-table.storage-table.events-table.container-table.ct-list {
            caption.visually-hidden { (words::EVENTS_CAPTION) }
            thead { tr {
                th scope="col" { (words::EVENTS_TIME) }
                th scope="col" { (words::EVENTS_KIND) }
                th scope="col" { (words::EVENTS_ACTION) }
                th scope="col" { (words::EVENTS_NAME) }
                th scope="col" { (words::EVENTS_IMAGE) }
            } }
            tbody #event-rows data-source=(source) data-after=(newest.to_string()) data-search=(shown.search) {
                @for event in &fitting { (row(event)) }
            }
        }
        }
        }
        @if fitting.is_empty() { p.muted #events-none { (words::EVENTS_NONE) } }
        p.hint #events-stopped hidden { (words::EVENTS_STOPPED) }
        script src=(crate::web::assets::MACHINE_EVENTS_SCRIPT_PATH) defer {}
    }
}

/// `GET /machines/storage?id=…&part=events[&kind=…][&q=…][&format=json&after=…]`.
pub async fn show(who: TwoStepAdminSession, context: Context) -> Response {
    let id = context.query.get("id").unwrap_or("").to_string();
    let shown = Shown::from_query(&context.query);
    let json = context.query.get("format") == Some("json");
    let lookup = id.clone();
    let machine = match context
        .state
        .db
        .read(move |db| machines::get(db, &lookup))
        .await
    {
        Ok(Some(machine)) => machine,
        Ok(None) => return crate::web::pages::not_found::missing(&context).await,
        Err(error) => {
            return crate::web::pages::common::server_error(crate::auth::AuthError::Db(error));
        }
    };
    let locked = crate::web::pages::admin_machines::owners_machine_for_co_admin(
        &context,
        who.account_id(),
        &machine.id,
    )
    .await
    .unwrap_or(true);
    let on = machine.allowed.iter().any(|word| word == WORD)
        && machine
            .features
            .iter()
            .any(|feature| feature == FEATURE_EVENTS);
    let after_ns = if json {
        context
            .query
            .get("after")
            .and_then(|after| after.parse().ok())
            .unwrap_or(0)
    } else {
        (now() - FIRST_SECONDS_BACK).saturating_mul(NS)
    };
    let asked = if on && !locked {
        Some(
            machines::Hub::new(context.state.db.clone())
                .events(&machine.id, after_ns, shown.kinds())
                .await,
        )
    } else {
        None
    };
    if json {
        let body = match &asked {
            Some(Ok((events, _))) => {
                let next = events
                    .iter()
                    .map(|event| event.at_ns)
                    .max()
                    .unwrap_or(after_ns)
                    .max(after_ns);
                let rows: Vec<serde_json::Value> = events.iter().map(event_json).collect();
                // As text: a number this big loses digits in JavaScript.
                serde_json::json!({ "events": rows, "after": next.to_string() })
            }
            Some(Err(answer)) => serde_json::json!({ "error": words::answer(answer).1 }),
            None => serde_json::json!({ "error": words::EVENTS_OFF }),
        };
        return (
            [
                (CONTENT_TYPE, "application/json"),
                (CACHE_CONTROL, "no-store"),
            ],
            body.to_string(),
        )
            .into_response();
    }
    let ui = Ui::current();
    let title = words::storage_title(&machine.name);
    // Opened from the Containers section: drawn inside its frame, whose menu
    // and host picker stand in for the heading and tabs.
    let section = crate::web::pages::containers_section::is_inside(&context);
    let body = html! {
        div.storage-page {
            @if !section {
                p.view-choice { a href=(crate::web::pages::containers_section::address(
                    crate::web::pages::containers_section::Part::Containers,
                    Some(&machine.id),
                )) { (words::CONTAINER_BACK) } }
                h1 { (title) }
                (engine_nav(&machine.id, Part::Events))
            }
            @if locked {
                p.notice { (words::LOGS_OWNER_ONLY) }
            } @else if !on {
                p.notice { (words::EVENTS_OFF) }
            } @else {
                @if !matches!(asked, Some(Ok(_))) { (filters(&machine, &shown)) }
                @match &asked {
                    Some(Ok((events, cut))) => (table(&machine, &shown, events, *cut)),
                    Some(Err(answer)) => p.notice.notice-important role="status" { (words::answer(answer).1) },
                    None => {}
                }
            }
        }
    };
    let main = if section {
        use crate::web::pages::containers_section as frame;
        let hosts = frame::host_list(&context).await;
        let counts = frame::counts(&context, &hosts, Some(&machine.id));
        frame::frame(frame::Part::Events, Some(&machine.id), &hosts, counts, body)
    } else {
        body
    };
    page_titled(&ui, &title, false, main)
}

#[cfg(test)]
#[path = "../machine_events_tests.rs"]
mod tests;

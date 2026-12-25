//! Several containers' logs in one list (C6 Task 6, Dozzle's merged view): up to
//! [`MAX_MERGED`] containers of one machine, each asked in turn with the Logs tab's choices,
//! their entries (stack traces grouped per container) merged by time, each tagged with a
//! coloured name. A stack's "All logs" and the containers page's groups link here. The
//! download is a zip with one `.log` per container. Same rules as one container's logs:
//! two-step, the owner's machine only for the owner, logged, nothing kept.

use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use maud::{Markup, html};

use crate::auth::TwoStepAdminSession;
use crate::machines::{self, Machine, words};
use crate::web::Context;
use crate::web::pages::common::{MACHINES_LOGS_MERGED, MACHINES_LOGS_MERGED_ZIP};
use crate::web::pages::container_logs::{
    LogsAsk, Shown, ask_machine, entry_item, file_body, file_lines, file_name, list_class, note,
    toolbar,
};
use crate::web::pages::container_logs_lines::{Shown as Entry, entries, search_marker};
use crate::web::ui::{Ui, page_titled};

/// The most containers in one view (Dozzle has no limit; each is one request to the machine).
pub const MAX_MERGED: usize = 20;

/// `?id=…&c=a&c=b…` and its address.
pub fn merged_address(machine: &str, containers: &[&str]) -> String {
    let mut address = [
        MACHINES_LOGS_MERGED,
        "?id=",
        &crate::web::form::percent_encode(machine),
    ]
    .concat();
    for name in containers.iter().take(MAX_MERGED) {
        address.push_str("&c=");
        address.push_str(&crate::web::form::percent_encode(name));
    }
    address
}

/// One entry and whose it is (its index in the asked list).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tagged {
    pub source: usize,
    pub entry: Entry,
}

/// Each container's entries merged by time (oldest first), the newest `most` kept.
pub fn merged(per: &[Vec<ghostship_proto::LogLine>], fold: bool, most: usize) -> Vec<Tagged> {
    let mut all: Vec<Tagged> = per
        .iter()
        .enumerate()
        .flat_map(|(source, lines)| {
            entries(lines, fold)
                .into_iter()
                .map(move |entry| Tagged { source, entry })
        })
        .collect();
    all.sort_by_key(|tagged| (tagged.entry.at_ns, tagged.source));
    let extra = all.len().saturating_sub(most);
    all.drain(..extra);
    all
}

/// The machine and the asked containers it has (in its last report), or the answer to give.
#[allow(clippy::result_large_err)]
async fn target(
    context: &Context,
    who: &TwoStepAdminSession,
) -> Result<(Machine, Vec<String>), Response> {
    let id = context.query.get("id").unwrap_or("").to_string();
    if crate::web::pages::admin_machines::owners_machine_for_co_admin(
        context,
        who.account_id(),
        &id,
    )
    .await
    .unwrap_or(true)
    {
        return Err((StatusCode::FORBIDDEN, words::LOGS_OWNER_ONLY).into_response());
    }
    let lookup = id.clone();
    let Some(machine) = context
        .state
        .db
        .read(move |db| machines::get(db, &lookup))
        .await
        .ok()
        .flatten()
    else {
        return Err(crate::web::pages::not_found::missing(context).await);
    };
    if !machine.allowed.iter().any(|word| word == "logs") {
        return Err((StatusCode::FORBIDDEN, words::LOGS_OFF).into_response());
    }
    let mut names: Vec<String> = Vec::new();
    for name in context.query.all("c") {
        let known = machine.containers.iter().any(|c| c.name == name);
        if words::container_name_ok(name) && known && !names.iter().any(|n| n == name) {
            names.push(name.to_owned());
        }
        if names.len() == MAX_MERGED {
            break;
        }
    }
    if names.is_empty() {
        return Err(crate::web::pages::not_found::missing(context).await);
    }
    Ok((machine, names))
}

fn hidden(machine: &Machine, names: &[String], section: bool) -> Markup {
    html! {
        input type="hidden" name="id" value=(machine.id);
        @for name in names { input type="hidden" name="c" value=(name); }
        @if section { input type="hidden" name="in" value="section"; }
    }
}

/// `GET /machines/logs?id=…&c=…`: the page.
pub async fn show(who: TwoStepAdminSession, context: Context) -> Response {
    let (machine, names) = match target(&context, &who).await {
        Ok(found) => found,
        Err(answer) => return answer,
    };
    let ask = LogsAsk::parse(&context.query);
    note(
        &context,
        &who,
        &machine,
        words::logs_log(&names.join(words::LIST_JOIN)),
    )
    .await;
    let hub = machines::Hub::new(context.state.db.clone());
    let at = crate::web::now();
    // One at a time: Ghostship reads one log at a time.
    let mut per = Vec::new();
    let mut failed: Vec<(String, String)> = Vec::new();
    let mut needs_update = false;
    let mut cut = false;
    for name in &names {
        match ask_machine(&hub, &machine, name, &ask, at).await {
            Shown::Follow(Ok(lines)) => per.push(lines),
            Shown::Range(Ok(found)) => {
                cut |= found.cut;
                per.push(found.lines);
            }
            Shown::Follow(Err(answer)) | Shown::Range(Err(answer)) => {
                failed.push((name.clone(), words::answer(&answer).1));
                per.push(Vec::new());
            }
            Shown::NeedsUpdate => {
                needs_update = true;
                break;
            }
        }
    }
    let explanations = context
        .state
        .db
        .read(crate::log_help::all)
        .await
        .unwrap_or_else(|_| crate::log_help::built_in().to_vec());
    let most = usize::try_from(ask.lines).unwrap_or(usize::MAX);
    let shown = merged(&per, ask.fold, most);
    let marker = search_marker(&ask.search, ask.regex);
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let address = merged_address(&machine.id, &refs);
    let download = [
        MACHINES_LOGS_MERGED_ZIP,
        &address[MACHINES_LOGS_MERGED.len()..],
        &ask.query(),
    ]
    .concat();
    let today = at - at.rem_euclid(86_400);
    let ui = Ui::current();
    let heading = words::logs_merged_heading(names.len(), &machine.name);
    // Opened from the Containers section's Logs: drawn inside its frame.
    let section = crate::web::pages::containers_section::is_inside(&context);
    let hosts = if section {
        crate::web::pages::containers_section::host_list(&context).await
    } else {
        Vec::new()
    };
    let body = html! {
        @if section {
            h2 { (heading) }
        } @else {
            h1 { (heading) }
        }
        p.merged-names {
            @for (index, name) in names.iter().enumerate() {
                a class=(crate::web::logs_bits::source_class(index))
                    href=(crate::web::pages::container_page::container_address(&machine.id, name, Some("logs"))) { (name) }
                (words::SPACE)
            }
        }
        (toolbar(MACHINES_LOGS_MERGED, hidden(&machine, &names, section), &ask, &address, &download))
        p.hint { (words::LOGS_TAB_INTRO) (words::SPACE) (words::LOGS_MERGED_NO_FOLLOW) }
        (crate::web::pages::container_logs::steps(&address, &ask, at))
        @if needs_update {
            p.notice { (words::LOGS_SEARCH_UPDATE) }
        } @else {
            @for (name, why) in &failed {
                p.notice.notice-important role="status" { (name) (words::COLON) (why) }
            }
            @if shown.is_empty() {
                p { (words::LOGS_NONE) }
            } @else {
                @if cut || shown.len() == most { p.hint { (words::logs_merged_newest(shown.len())) } }
                ol #log-lines class=(list_class(&ask)) {
                    @for tagged in &shown {
                        @let name = names.get(tagged.source).map(String::as_str).unwrap_or_default();
                        (entry_item(&tagged.entry, Some((tagged.source, name)), &ask, marker.as_ref(),
                            ask.is_range() || tagged.entry.at_ns / 1_000_000_000 < today, &explanations))
                    }
                }
                script src=(crate::web::assets::MACHINE_LOGS_SCRIPT_PATH) defer {}
            }
        }
    };
    let main = if section {
        use crate::web::pages::containers_section as frame;
        let counts = frame::counts(&context, &hosts, Some(&machine.id));
        frame::frame(frame::Part::Logs, Some(&machine.id), &hosts, counts, body)
    } else {
        body
    };
    page_titled(&ui, &heading, false, main)
}

/// `GET /machines/logs.zip?id=…&c=…`: one `.log` per container, the same choice as the page.
/// Same-site only, two-step, logged, never kept.
pub async fn download(who: TwoStepAdminSession, context: Context) -> Response {
    if context
        .fetch_site
        .as_deref()
        .is_some_and(|site| site != "same-origin" && site != "none")
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let (machine, names) = match target(&context, &who).await {
        Ok(found) => found,
        Err(answer) => return answer,
    };
    let ask = LogsAsk::parse(&context.query);
    let at = crate::web::now();
    let hub = machines::Hub::new(context.state.db.clone());
    let mut files = Vec::new();
    for name in &names {
        let body = match file_lines(&hub, &machine, name, &ask, at).await {
            Ok((head, lines)) => file_body(&head, &lines),
            // One that can't be read says why in its own file; the rest still come.
            Err(answer) => crate::web::logs_bits::file_note(&words::answer(&answer).1),
        };
        files.push((file_name(&machine.name, name, at), body.into_bytes()));
    }
    note(
        &context,
        &who,
        &machine,
        words::logs_download_log(&names.join(words::LIST_JOIN)),
    )
    .await;
    let Ok(zip) = crate::sites::keep_local::zipped(&files) else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let zip_name = file_name(&machine.name, "logs", at).replace(".log", ".zip");
    (
        [
            (header::CONTENT_TYPE, "application/zip".to_string()),
            (
                header::CONTENT_DISPOSITION,
                crate::web::logs_bits::attachment(&zip_name),
            ),
            (header::CACHE_CONTROL, "no-store".to_string()),
        ],
        zip,
    )
        .into_response()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#[path = "../merged_logs_tests.rs"]
mod tests;

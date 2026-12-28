//! Tick several containers and act on all of them (containers C2 task 13,
//! spec 4.3): the tick boxes, the bar under a table, the form's handler and
//! the run's page. The run itself is `machines::bulk`.

use axum::response::Response;
use ghostship_proto::{Container, ContainerAction};
use maud::{Markup, html};

use crate::auth::TwoStepAdminSession;
use crate::machines::bulk::{self, BulkRefused, ItemState, Job, Pick};
use crate::machines::{self, words};
use crate::web::pages::admin_machines::owners_machine_for_co_admin;
use crate::web::pages::common::{
    ADMIN_MACHINE, ADMIN_MACHINES_BULK, CONTAINERS, CONTAINERS_CHANGES, MACHINES, MACHINES_BULK,
    next_page, redirect,
};
use crate::web::pages::containers_section::{self, Part};
use crate::web::pages::not_found;
use crate::web::ui::{Ui, hidden_field, page_titled};
use crate::web::{Context, Posted};

/// The form the tick boxes belong to (they sit in the table, the form
/// under it, so no form is put inside another).
pub const FORM: &str = "bulk-containers";
/// The Updates tab's own form.
pub const UPDATES_FORM: &str = "bulk-updates";

fn pick_value(machine: &str, container: &str) -> String {
    [machine, "/", container].concat()
}

/// A container's tick box. One Ghostship protects, or whose name can't be
/// sent, has a small lock instead, which says why.
pub fn pick_box(form: &str, machine: &str, container: &Container, ticked: bool) -> Markup {
    if container.protected {
        return no_pick(words::BULK_PROTECTED);
    }
    if !words::container_name_ok(&container.name) {
        return no_pick(words::BULK_NAME_NOT_SENT);
    }
    pick_box_named(form, machine, &container.name, ticked)
}

fn no_pick(why: &str) -> Markup {
    html! {
        span.no-pick title=(why) {
            (crate::web::shell::icon("lock"))
            span.visually-hidden { (why) }
        }
    }
}

/// [`pick_box`] for a name alone (the Updates tab's rows).
pub fn pick_box_named(form: &str, machine: &str, container: &str, ticked: bool) -> Markup {
    let id = ["pick-", form, "-", machine, "-", container].concat();
    html! {
        input.pick-box type="checkbox" name="pick" value=(pick_value(machine, container)) form=(form) id=(id) checked[ticked];
        label.visually-hidden for=(id) { (words::bulk_select(container)) }
    }
}

/// A pod's tick box: it ticks the pod's listed containers (`machines.js`) and
/// sends nothing itself. Hidden without the script; a lock where none of them
/// can be ticked.
pub fn pod_box(key: &str, pod: &str, can_tick: bool) -> Markup {
    if !can_tick {
        return no_pick(words::POD_PROTECTED);
    }
    html! { input type="checkbox" data-pod-pick=(key) aria-label=(words::pod_select(pod)); }
}

/// The actions for ticked containers, joined, in a list's head (the tick
/// boxes belong to this form). Each machine's part is checked before
/// sending: a machine that doesn't allow it (or whose Ghostship is older)
/// says so in the run.
pub fn head_actions(with_update: bool, with_window: bool, back: &str) -> Markup {
    // What stops or holds a container up asks first when some of the ticked
    // ones are out of sight, in a closed pod (`machines.js`).
    let actions = [
        ("start", words::BULK_START),
        ("stop", words::BULK_STOP),
        ("restart", words::BULK_RESTART),
        ("pause", words::BULK_PAUSE),
        ("resume", words::BULK_RESUME),
    ];
    html! {
        form.ct-bulk #(FORM) method="post" action=(ADMIN_MACHINES_BULK) aria-label=(words::BULK_WITH) {
            (hidden_field("back", back))
            @for (value, word) in actions {
                button type="submit" name="action" value=(value) data-ask=[(!matches!(value, "start" | "resume")).then(|| words::bulk_ask(word))] { (word) }
            }
            @if with_update { button type="submit" name="action" value="update" data-ask=(words::bulk_ask(words::BULK_UPDATE)) { (words::BULK_UPDATE) } }
            @if with_update && with_window { button type="submit" name="action" value=(IN_WINDOW) data-ask=(words::UPDATES_ASK_WINDOW) { (words::UPDATES_IN_WINDOW) } }
            // Last and apart: it stops a container without letting it finish.
            button.ct-kill type="submit" name="action" value="kill" data-ask=(words::bulk_ask(words::BULK_KILL)) { (words::BULK_KILL) }
        }
    }
}

/// The bar's "Update in the window": one button can say only one thing.
const IN_WINDOW: &str = "update-window";

/// The Updates tab's bar: Update now (the window comes with task 14).
pub fn updates_bar(select_all: &str) -> Markup {
    html! {
        form.bulk-bar #(UPDATES_FORM) method="post" action=(ADMIN_MACHINES_BULK) {
            (hidden_field("back", "updates"))
            (hidden_field("action", "update"))
            button.button type="submit" name="when" value="now" { (words::UPDATES_NOW) }
            button.button.button-secondary type="submit" name="when" value="window" { (words::UPDATES_IN_WINDOW) }
            a href=(select_all) { (words::BULK_SELECT_ALL) }
        }
    }
}

/// An address with `all=1` added: the shown boxes drawn ticked.
pub fn with_all(address: &str) -> String {
    let join = if address.contains('?') { "&" } else { "?" };
    [address, join, "all=1"].concat()
}

/// Whether an address is one of the pages a bulk change is started from in
/// the Containers section: the list, or "What is changing".
fn a_container_list(address: &str) -> bool {
    let path = address.split('?').next().unwrap_or("");
    path == CONTAINERS || path == CONTAINERS_CHANGES
}

/// Where a bulk change sends you back: the page it was pressed on, as the
/// form says it, if that is one of ours; else the list.
pub(crate) fn back_address(back: &str) -> String {
    if back == "updates" {
        return [MACHINES, "?tab=updates"].concat();
    }
    next_page(back)
        .filter(|address| a_container_list(address))
        .unwrap_or_else(|| containers_section::address(Part::Containers, None))
}

/// `address` with the answer to show on it.
pub(crate) fn with_answer(address: &str, token: &str) -> String {
    let join = if address.contains('?') { "&" } else { "?" };
    [address, join, "answer=", token].concat()
}

/// The words of the link back to `address`, after a run.
fn back_words(address: &str) -> &'static str {
    // A host's settings page is under Hosts too.
    if matches!(address.split('?').next(), Some(MACHINES | ADMIN_MACHINE)) {
        words::BULK_BACK
    } else {
        words::CHANGES_BACK
    }
}

/// `POST /admin/machines/bulk`.
pub async fn apply(who: TwoStepAdminSession, posted: Posted) -> Response {
    let admin = who.as_admin();
    let Posted { context, answers } = posted;
    let back = back_address(crate::web::pages::common::answer(&answers, "back"));
    // "What is changing" shows its own answers; a run it starts goes back
    // to the list it was opened from.
    let list = next_page(crate::web::pages::common::answer(&answers, "list"))
        .filter(|address| a_container_list(address));
    let refused = |said: &str| {
        let token = machines::keep_answer(false, said.to_string());
        redirect(&with_answer(&back, &token))
    };
    let word = crate::web::pages::common::answer(&answers, "action");
    let in_window =
        word == IN_WINDOW || crate::web::pages::common::answer(&answers, "when") == "window";
    let word = if word == IN_WINDOW {
        ContainerAction::Update.word()
    } else {
        word
    };
    let Some(action) = ContainerAction::from_word(word) else {
        return refused(words::BULK_NONE);
    };
    let values: Vec<&str> = answers.all("pick").collect();
    let picks = match bulk::parse_picks(&values) {
        Ok(picks) => picks,
        Err(BulkRefused::None) => return refused(words::BULK_NONE),
        Err(BulkRefused::TooMany) => return refused(words::BULK_TOO_MANY),
    };
    // The Co-Admin rule, per machine, before anything is sent.
    let mut checked: Vec<Pick> = Vec::with_capacity(picks.len());
    let mut owner_only: Vec<(String, bool)> = Vec::new();
    for (machine, container) in picks {
        let locked = match owner_only.iter().find(|(id, _)| *id == machine) {
            Some((_, locked)) => *locked,
            None => {
                let locked = owners_machine_for_co_admin(&context, admin.account_id(), &machine)
                    .await
                    .unwrap_or(true);
                owner_only.push((machine.clone(), locked));
                locked
            }
        };
        checked.push(Pick {
            machine,
            container,
            refused: locked.then(|| words::LOGS_OWNER_ONLY.to_string()),
        });
    }
    if action == ContainerAction::Update && in_window {
        let (ok, said) = queue_for_window(&context, &admin, checked).await;
        let token = machines::keep_answer(ok, said);
        return redirect(&with_answer(&back, &token));
    }
    let hub = machines::Hub::new(context.state.db.clone());
    match bulk::start(
        hub,
        context.state.db.clone(),
        admin,
        context.from,
        Job::Act(action),
        checked,
        Some(list.unwrap_or_else(|| back.clone())),
    ) {
        Some(token) => redirect(&[MACHINES_BULK, "?run=", &token].concat()),
        None => refused(words::BULK_BUSY),
    }
}

/// One pick put in its host's window, or why it can't wait there. `held`:
/// why its row says it can't be updated, so nothing waits for the night only
/// to be refused when nobody looks.
fn queue_one(
    db: &rusqlite::Connection,
    machine: &machines::Machine,
    container: &str,
    held: Option<&str>,
    account: Option<crate::auth::AccountId>,
    now: i64,
) -> rusqlite::Result<Result<(), String>> {
    use crate::machines::update_window;
    let about = |why: &str| Ok(Err(crate::machines::words::about(container, why)));
    if !machine.allowed.iter().any(|word| word == "update") {
        return about(&words::not_allowed("update"));
    }
    if let Some(why) = held {
        return about(why);
    }
    if update_window::get(db, &machine.id)?.is_none() {
        return Ok(Err(words::updates_no_window_for(&machine.name)));
    }
    if !update_window::queue(db, &machine.id, container, account, now)? {
        return about(words::QUEUED_ALREADY);
    }
    Ok(Ok(()))
}

/// "Update in the window": each pick queued on its machine, or refused
/// (no window there, or the Co-Admin rule). Logged per item.
async fn queue_for_window(
    context: &Context,
    admin: &crate::auth::AdminSession,
    picks: Vec<Pick>,
) -> (bool, String) {
    let (account, now, from) = (admin.account_id(), crate::web::now(), context.from);
    let admin = admin.clone();
    let done = context
        .state
        .db
        .call(move |db| {
            let mut queued = 0usize;
            let mut refused: Vec<String> = Vec::new();
            let held: std::collections::HashMap<(String, String), String> =
                crate::machines::updates::all(db)?
                    .iter()
                    .filter_map(|row| {
                        crate::machines::updates::held_reason(row)
                            .map(|why| ((row.machine_id.clone(), row.container.clone()), why))
                    })
                    .collect();
            for pick in picks {
                let Some(machine) = machines::get(db, &pick.machine)? else {
                    continue;
                };
                if let Some(why) = pick.refused {
                    refused.push(crate::machines::words::about(&pick.container, &why));
                    continue;
                }
                let why = held
                    .get(&(machine.id.clone(), pick.container.clone()))
                    .map(String::as_str);
                match queue_one(db, &machine, &pick.container, why, Some(account), now)? {
                    Ok(()) => {
                        queued += 1;
                        let what = words::window_queued_one(&pick.container);
                        crate::auth::record_admin_change(
                            db,
                            now,
                            &admin,
                            crate::auth::Event::SettingChanged,
                            words::LOG_SUBJECT,
                            Some((&machine.name, &what)),
                            from,
                        )?;
                    }
                    // One host without a window says so once.
                    Err(why) => {
                        if !refused.contains(&why) {
                            refused.push(why);
                        }
                    }
                }
            }
            Ok::<_, rusqlite::Error>((queued, refused))
        })
        .await;
    match done {
        Ok((queued, refused)) => {
            let mut said = words::updates_queued(queued);
            if !refused.is_empty() {
                said.push(' ');
                said.push_str(&refused.join(crate::machines::words::SPACE));
            }
            (refused.is_empty(), said)
        }
        Err(error) => {
            crate::web::log_problem(&crate::auth::AuthError::Db(error));
            (false, words::BULK_NONE.to_string())
        }
    }
}

fn state_words(state: &ItemState) -> (&'static str, Option<&str>) {
    match state {
        ItemState::Waiting => (words::BULK_WAITING, None),
        ItemState::Working => (words::BULK_WORKING, None),
        ItemState::Done(said) => (words::BULK_DONE, Some(said)),
        ItemState::Refused(why) => (words::BULK_REFUSED, Some(why)),
        ItemState::NoAnswer => (words::BULK_NO_ANSWER, None),
    }
}

/// A host's whole message, folded. `data-keep` names the fold, so the page's
/// refresh leaves it open (`machines.js`).
fn details(key: &str, about: &str, said: &str) -> Markup {
    html! {
        details.bulk-said data-keep=(key) {
            summary { (words::BULK_DETAILS) span.visually-hidden { (crate::machines::words::SPACE) (about) } }
            p { (said) }
        }
    }
}

/// When every row was refused for the same reason: that reason, and the
/// whole message where it is also the same everywhere.
fn refused_alike(run: &bulk::Run) -> Option<(std::borrow::Cow<'_, str>, Option<&str>)> {
    let mut whys = run.items.iter().map(|(_, _, state)| match state {
        ItemState::Refused(why) if !why.is_empty() => Some(why.as_str()),
        _ => None,
    });
    let first = whys.next()??;
    let reason = bulk::brief(first);
    let mut same_message = true;
    for why in whys {
        let why = why?;
        if bulk::brief(why) != reason {
            return None;
        }
        same_message &= why == first;
    }
    (run.items.len() > 1).then_some((reason, same_message.then_some(first)))
}

/// The run's list (inside `data-live`, so `machines.js` refreshes it).
pub fn run_list(run: &bulk::Run) -> Markup {
    let alike = refused_alike(run);
    html! {
        @if let Some((reason, message)) = &alike {
            div.notice.notice-important {
                p { (words::bulk_all_refused(run.items.len(), reason)) }
                @if let Some(message) = message.filter(|message| *message != reason.as_ref()) {
                    (details("all", words::BULK_DETAILS_FOR_ALL, message))
                }
            }
        }
        div.table-scroll {
            table.container-table.bulk-run {
                thead {
                    tr {
                        th scope="col" { (words::UPDATES_COL_CONTAINER) }
                        th scope="col" { (words::UPDATES_COL_MACHINE) }
                        th scope="col" { (words::BULK_COL_STATE) }
                    }
                }
                tbody {
                    @for (machine, container, state) in &run.items {
                        @let (word, said) = state_words(state);
                        @let host = run.names.get(machine).map_or(machine.as_str(), String::as_str);
                        tr {
                            th scope="row" { (container) }
                            td { (host) }
                            td {
                                span class=([crate::machines::words::BULK_STATE_CLASS, word.replace(' ', "-").as_str()].concat()) { (word) }
                                @if let Some(said) = said.filter(|said| !said.is_empty()) {
                                    @let short = bulk::brief(said);
                                    @if alike.is_none() { (crate::machines::words::SPACE) span.muted { (short) } }
                                    // Said whole above when every message is the same.
                                    @if short != said && alike.as_ref().is_none_or(|(_, message)| message.is_none()) {
                                        (details(&[machine.as_str(), "/", container.as_str()].concat(), &words::bulk_details_for(container, host), said))
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn to_a_container(address: &str) -> bool {
    address.starts_with(crate::web::pages::common::CONTAINERS_ONE)
}

/// `GET /machines/bulk?run=<token>`.
pub async fn show(_who: TwoStepAdminSession, context: Context) -> Response {
    let token = context.query.get("run").unwrap_or("");
    if token.is_empty() || token.len() > 100 {
        return not_found::missing(&context).await;
    }
    let ui = Ui::current();
    let main = match bulk::get(token, crate::web::now()) {
        None => html! {
            h1 { (words::BULK_RUN_TITLE) }
            p.notice role="status" { (words::BULK_RUN_GONE) }
            p { a href=(containers_section::address(Part::Containers, None)) { (words::CHANGES_BACK) } }
        },
        Some(run) if run.job.shows_progress() => {
            let names: Vec<&str> = match &run.job {
                Job::Deploy(deploy) => vec![deploy.shown.as_str()],
                _ => run.items.iter().map(|(_, name, _)| name.as_str()).collect(),
            };
            let back = match &run.job {
                Job::Deploy(_) => words::RUN_BACK_STACK,
                Job::Recreate { .. } => words::RUN_BACK_CONTAINER,
                // One container's own Update button.
                _ if run.items.len() == 1 && run.back.as_deref().is_some_and(to_a_container) => {
                    words::RUN_BACK_CONTAINER
                }
                _ => run.back.as_deref().map_or(words::CHANGES_BACK, back_words),
            };
            html! {
                h1 { (words::run_heading(run.job.word(), &names)) }
                @if run.items.len() > 1 { p.lead { (words::bulk_run_action(run.job.word())) } }
                (crate::web::pages::machines_run::body(&run))
                p {
                    @match &run.back {
                        Some(address) => { a href=(address) { (back) } }
                        None => { a href=(containers_section::address(Part::Containers, None)) { (words::CHANGES_BACK) } }
                    }
                }
            }
        }
        Some(run) => html! {
            h1 { (words::bulk_run_heading(run.items.len())) }
            p.lead { (words::bulk_run_action(run.job.word())) }
            @if !run.finished() { (crate::web::pages::machines_tabs::live_controls()) }
            div data-live="bulk-run" {
                (run_list(&run))
                @if run.finished() { p role="status" { (words::BULK_RUN_FINISHED) } }
            }
            @let address = run.back.clone().unwrap_or_else(|| containers_section::address(Part::Containers, None));
            p { a href=(address) { (back_words(&address)) } }
        },
    };
    page_titled(&ui, words::BULK_RUN_TITLE, false, main)
}

#[cfg(test)]
#[path = "../machines_bulk_tests.rs"]
mod tests;

//! "Update Ghostship": the part of a host's page with the button, the one on
//! the Hosts page for all of them, and the page of a run. What happens and
//! how it ended is [`crate::machines::own_update`]'s; this only draws it, so
//! a page opened late or read again after a restart says the same.

use axum::response::Response;
use maud::{Markup, html};

use super::admin_machines::{code_changes, owners_machine_for_co_admin};
use super::common::{
    ADMIN_MACHINE, ADMIN_MACHINES, ADMIN_MACHINES_ALLOW, ADMIN_MACHINES_CODES,
    ADMIN_MACHINES_OWN_UPDATE, redirect, server_error,
};
use super::machines_run::{Item, drawing};
use crate::auth::{AuthError, Event, TwoStepAdminSession, record_admin_change};
use crate::machines::bulk::{ItemState, Told};
use crate::machines::own_update::{self, End, Mark, OwnUpdate, State};
use crate::machines::own_update_run::{self, Offer};
use crate::machines::{self, Hub, Machine, own_update_words as own, progress, words};
use crate::updates::Version;
use crate::web::assets::UPDATE_RUN_SCRIPT_PATH;
use crate::web::text::Text;
use crate::web::ui::{Ui, hidden_field, page_titled};
use crate::web::{Context, Posted, now};
use ghostship_proto::self_update::{PROGRESS_NAME, Status, WORD_UPDATE_GHOSTSHIP};

/// The most hosts one press takes: a form holds 64 answers
/// ([`crate::web::form::MAX_FIELDS`]), and "Confirm it's you" adds its own.
const MOST_HOSTS: usize = 50;
/// How long a host's page still says how a run went that needs nothing done.
const SHOWN_SECONDS: i64 = 24 * 60 * 60;

fn run_address(run: &str) -> String {
    [ADMIN_MACHINES_OWN_UPDATE, "?run=", run].concat()
}

fn commands(text: &str) -> Markup {
    html! { pre.snippet tabindex="0" { code { (text) } } }
}

/// The four steps, in the update screen's own shape.
fn steps(marks: [Mark; 4]) -> Markup {
    html! {
        ol.run-steps {
            @for (word, mark) in own::STEPS.iter().zip(marks) {
                li class=(match mark {
                    Mark::Todo => "",
                    Mark::Now => "now",
                    Mark::Done => "done",
                    Mark::Failed => "failed",
                }) { (word) }
            }
        }
    }
}

/// What someone has to do on the host, and what may happen again by itself.
fn help(one: &OwnUpdate) -> Markup {
    let State::Ended(end) = one.state else {
        return html! {};
    };
    html! {
        @if own::needs_hands(end) {
            p { (own::ON_THE_HOST) }
            @for (n, text) in own::start_again(one.runs_as, one.unit.as_deref()).iter().enumerate() {
                @if n > 0 { p { (own::OR) } }
                (commands(text))
            }
            @if let Some((why, put_back)) = own::set_aside(one.runs_as, one.unit.as_deref()) {
                p { (why) }
                @for (n, text) in put_back.iter().enumerate() {
                    @if n > 0 { p { (own::OR) } }
                    (commands(text))
                }
            }
        }
        @if end.put_back() && one.auto_update {
            div.notice.notice-important {
                p { strong { (own::AGAIN_BY_ITSELF) } (' ') (own::AGAIN_WHY) }
                p { (own::AGAIN_STOP_BEFORE) code { (own::AUTO_LINE) } (own::AGAIN_STOP_AFTER) }
                @if let Some(text) = own::stop_automatic(one.runs_as, one.unit.as_deref()) { (commands(&text)) }
            }
        }
    }
}

// ----------------------------------------------------------- a host's page

/// Whether the last run is still worth saying: what failed, until the host
/// has another version or is back; the rest for a day.
fn still_worth_saying(one: &OwnUpdate, machine: &Machine, connected: bool, now: i64) -> bool {
    let State::Ended(end) = one.state else {
        return one.is_open();
    };
    let same_version = one.version_before.as_deref() == Some(machine.version.as_str());
    match end {
        End::Lost => !connected,
        end if end.put_back() || own::needs_hands(end) => same_version,
        _ => one.ended_at.is_some_and(|at| now - at < SHOWN_SECONDS),
    }
}

fn is_older(version: &str) -> bool {
    Version::parse(version)
        .zip(Version::running())
        .is_some_and(|(theirs, ours)| theirs < ours)
}

fn versions(machine: &Machine) -> Markup {
    html! {
        p {
            @if is_older(&machine.version) {
                strong { (own::is_out(crate::VERSION)) } (' ')
            }
            @if !machine.version.is_empty() { (own::has(&machine.version)) }
        }
    }
}

fn start_form(machines: &[&str], label: &str) -> Markup {
    html! {
        form method="post" action=(ADMIN_MACHINES_OWN_UPDATE) {
            @for id in machines { (hidden_field("id", id)) }
            button.button type="submit" { (label) }
        }
    }
}

/// The form that allows it, with this host's own code. `ready`: the host has
/// its code set up and can turn this on with it.
fn allow_part(machine: &Machine, by_code: Option<&[String]>, ready: bool) -> Markup {
    let field = ["own-code-", machine.id.as_str()].concat();
    html! {
        div.notice {
            p { strong { (own::ALLOW_FIRST) } (' ') (own::ALLOW_THEN) }
            @if ready {
                form.own-allow method="post" action=(ADMIN_MACHINES_ALLOW) novalidate {
                    (hidden_field("id", &machine.id))
                    (hidden_field("back", BACK_HERE))
                    // The rest it allows is kept without being sent.
                    @for word in machine.allowed.iter().filter(|word| code_changes(word, by_code)) { (hidden_field("allow", word)) }
                    (hidden_field("allow", WORD_UPDATE_GHOSTSHIP))
                    label for=(field) { (own::ALLOW_CODE) }
                    input.text-input id=(field) type="text" name="code" inputmode="numeric" autocomplete="one-time-code" required;
                    button.button type="submit" { (own::ALLOW_BUTTON) }
                }
            } @else {
                p { (own::ALLOW_NO_CODE) (' ') a href=(ADMIN_MACHINES_CODES) { (words::HOST_CODE_LINK) } }
            }
            p.hint { (own::ALLOW_WHY) }
        }
    }
}

/// `back` in the permissions form when it was sent from here.
pub(super) const BACK_HERE: &str = "ghostship";

/// The part of a host's page. `two_step`: this login may press it.
pub(super) fn section(
    ui: &Ui,
    hub: &Hub,
    machine: &Machine,
    last: Option<&OwnUpdate>,
    two_step: bool,
) -> Markup {
    if !machine.paired {
        return html! {};
    }
    let connected = hub.is_connected(&machine.id);
    let last = last.filter(|one| still_worth_saying(one, machine, connected, now()));
    let open = last.filter(|one| one.is_open());
    let offer = hub.own_update_offer(machine);
    if nothing_to_say(last.is_some(), &offer) {
        return html! {};
    }
    html! {
        section.own-update id=(BACK_HERE) aria-labelledby="own-update-title" {
            h2 #own-update-title { (own::TITLE) }
            @if let Some(one) = last {
                @let at = hub.own_update_now(one);
                div.own-last {
                    p role="status" {
                        strong { (own::state_word(one)) (own::STOP) } (' ') (own::said(one, at))
                    }
                    @if let Some(marks) = one.marks(at) { (steps(marks)) }
                    (help(one))
                    p { a href=(run_address(&one.run)) { (if one.is_open() { own::SEE_IT } else { own::SEE_LAST }) } }
                }
            }
            @if open.is_none() {
                @match &offer {
                    Offer::Ready(_) => {
                        (versions(machine))
                        p.hint { (own::LEAD) }
                        @if two_step { (start_form(&[machine.id.as_str()], own::BUTTON)) }
                        @else { (crate::web::ui::two_factor_gate(ui, Text::MachinesNeedTwoStep)) }
                    }
                    Offer::AllowFirst(_) => {
                        (versions(machine))
                        @if two_step {
                            @let by_code = hub.by_code(&machine.id);
                            @let can = code_changes(WORD_UPDATE_GHOSTSHIP, by_code.as_deref());
                            (allow_part(machine, by_code.as_deref(), can && hub.code_ready(&machine.id) == Some(true)))
                        }
                        @else { (crate::web::ui::two_factor_gate(ui, Text::MachinesNeedTwoStep)) }
                    }
                    Offer::Blocked(status) => {
                        (versions(machine))
                        @if let Some(why) = own::blocked_now(status) { p { (why) } }
                    }
                    Offer::TooOld => (too_old(machine)),
                    Offer::Unknown => {}
                }
            }
        }
    }
}

// ----------------------------------------------------------- the Hosts page

/// The hosts whose button works now, in the order given.
fn ready<'a>(hub: &Hub, list: impl Iterator<Item = &'a Machine>) -> Vec<(&'a Machine, Status)> {
    list.filter_map(|machine| match hub.own_update_offer(machine) {
        Offer::Ready(status) => Some((machine, status)),
        _ => None,
    })
    .collect()
}

/// Nothing is said of a host that is just away. One whose Ghostship lacks the
/// button is told how to get it, whatever its number: every nightly of a
/// version has the same one.
fn nothing_to_say(has_last: bool, offer: &Offer) -> bool {
    !has_last && *offer == Offer::Unknown
}

fn too_old(machine: &Machine) -> Markup {
    html! {
        (versions(machine))
        p { (own::TOO_OLD) }
        @for (how, text) in own::by_hand() { p { (how) } (commands(&text)) }
        p { (own::BY_HAND_DOCKER) }
    }
}

/// The hosts `viewer` can't update: for a Co-Admin, the Admin's own (#211).
pub(super) fn not_theirs(
    db: &rusqlite::Connection,
    viewer: Option<crate::auth::AccountId>,
    hosts: &[Machine],
) -> rusqlite::Result<Vec<String>> {
    let mut found = Vec::new();
    if let Some(account) = viewer
        && crate::auth::co_admin_name(db, account)?.is_some()
    {
        for machine in hosts {
            if crate::machines::made_by_owner(db, &machine.id)? == Some(true) {
                found.push(machine.id.clone());
            }
        }
    }
    Ok(found)
}

/// The one button for every host that has an older Ghostship and allows it.
pub(super) fn all_hosts<'a>(
    hub: &Hub,
    list: impl Iterator<Item = &'a Machine>,
    going: Option<&str>,
) -> Markup {
    let mut older = ready(hub, list.filter(|machine| is_older(&machine.version)));
    older.truncate(MOST_HOSTS);
    let ids: Vec<&str> = older
        .iter()
        .map(|(machine, _)| machine.id.as_str())
        .collect();
    html! {
        @if let Some(run) = going {
            section.own-update aria-label=(own::TITLE) {
                p role="status" { strong { (own::RUNNING) } (' ') a href=(run_address(run)) { (own::SEE_IT) } }
            }
        } @else if !ids.is_empty() {
            section.own-update aria-labelledby="own-update-title" {
                h2 #own-update-title { (own::is_out(crate::VERSION)) }
                p.hint {
                    @for (n, (machine, _)) in older.iter().enumerate() {
                        @if n > 0 { (words::COMMA) }
                        (machine.name)
                    }
                    (own::STOP)
                    @if ids.len() > 1 { (' ') (own::ONE_BY_ONE) }
                }
                (start_form(&ids, &own::button_for(ids.len())))
            }
        }
    }
}

// ------------------------------------------------------------ pressing it

/// The form with these hosts alone: "Confirm it's you" sends it again, and a
/// host that connects meanwhile isn't one that page named.
fn only_named(posted: Posted, named: &[String]) -> Posted {
    let pairs = posted
        .answers
        .pairs()
        .filter(|(name, value)| *name != "id" || named.iter().any(|id| id == value))
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect();
    Posted {
        context: posted.context,
        answers: crate::web::form::FormAnswers::from_pairs(pairs),
    }
}

/// `POST /admin/machines/update-ghostship`: one host or several, after
/// "Confirm it's you", which is asked once for the whole press.
pub async fn start(who: TwoStepAdminSession, posted: Posted) -> Response {
    let admin = who.as_admin();
    let mut ids: Vec<String> = Vec::new();
    for id in posted.answers.all("id") {
        if ids.len() < MOST_HOSTS && !ids.iter().any(|one| one == id) {
            ids.push(id.to_string());
        }
    }
    let one_host = (ids.len() == 1).then(|| ids.first().cloned()).flatten();
    let back = one_host.as_ref().map_or_else(
        || ADMIN_MACHINES.to_string(),
        |id| [ADMIN_MACHINE, "?id=", id.as_str(), "#", BACK_HERE].concat(),
    );
    // On the Admin's machine, the Admin's alone (#211).
    let mut mine = Vec::with_capacity(ids.len());
    for id in ids {
        if !owners_machine_for_co_admin(&posted.context, admin.account_id(), &id)
            .await
            .unwrap_or(true)
        {
            mine.push(id);
        }
    }
    if mine.is_empty() {
        return redirect(&[ADMIN_MACHINES, "?notice=owner_only"].concat());
    }
    let db = posted.context.state.db.clone();
    let hub = Hub::new(db.clone());
    let chosen = |list: &[Machine]| -> Vec<(String, String, Status)> {
        ready(&hub, list.iter())
            .into_iter()
            .map(|(machine, status)| (machine.id.clone(), machine.name.clone(), status))
            .collect()
    };
    let read = {
        let mine = mine.clone();
        move |db: &rusqlite::Connection| {
            let mut found = Vec::with_capacity(mine.len());
            for id in &mine {
                found.extend(machines::get(db, id)?);
            }
            Ok::<_, rusqlite::Error>(found)
        }
    };
    let found = match db.read(read.clone()).await {
        Ok(found) => found,
        Err(error) => return server_error(AuthError::Db(error)),
    };
    let (named, names): (Vec<String>, Vec<String>) = chosen(&found)
        .into_iter()
        .map(|(id, name, _)| (id, name))
        .unzip();
    if names.is_empty() {
        // It changed since the page was drawn: the host's page says how.
        return redirect(&back);
    }
    let posted = only_named(posted, &named);
    let path = ADMIN_MACHINES_OWN_UPDATE;
    let posted =
        match crate::web::confirm::high_risk_about(posted, path, &own::question(&names)).await {
            Ok(posted) => posted,
            Err(page) => return page,
        };
    // Once more: typing the code took a while.
    let found = match db.read(read).await {
        Ok(found) => found,
        Err(error) => return server_error(AuthError::Db(error)),
    };
    let hosts = chosen(&found);
    let Ok(run) = crate::auth::new_token() else {
        return redirect(&back);
    };
    let run: String = run
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(24)
        .collect();
    let (kept_run, from, by) = (run.clone(), posted.context.from, admin.account_id().get());
    let begun = db
        .call(move |db| {
            let at = now();
            let asked: Vec<(String, Status)> = hosts
                .iter()
                .map(|(id, _, status)| (id.clone(), status.clone()))
                .collect();
            if own_update::begin(db, &kept_run, &asked, Some(by), at)? {
                for one in own_update::of_run(db, &kept_run)? {
                    let what = own::asked_log(one.version_before.as_deref());
                    record_admin_change(
                        db,
                        at,
                        &admin,
                        Event::SettingChanged,
                        words::LOG_SUBJECT,
                        Some((&one.name, &what)),
                        from,
                    )?;
                }
                return Ok(Some(kept_run));
            }
            // Pressed twice, or by two people: the one going on.
            for (id, ..) in &hosts {
                if let Some(open) = own_update::newest(db, id)?.filter(OwnUpdate::is_open) {
                    return Ok(Some(open.run));
                }
            }
            Ok(None)
        })
        .await;
    match begun {
        Err(error) => server_error(AuthError::Db(error)),
        Ok(None) => redirect(&back),
        Ok(Some(shown)) => {
            if shown == run {
                tokio::spawn(own_update_run::carry_on(db, run));
            }
            redirect(&run_address(&shown))
        }
    }
}

// ------------------------------------------------------- the page of a run

fn kind(one: &OwnUpdate) -> &'static str {
    match one.state {
        State::Waiting | State::NotStarted => "waiting",
        State::Going => "working",
        State::Ended(end) if end.went_well() => "done",
        State::Ended(_) => "refused",
    }
}

fn card(hub: &Hub, at: usize, one: &OwnUpdate, open: bool) -> Markup {
    let now_at = hub.own_update_now(one);
    let said = own::said(one, now_at);
    let marks = one.marks(now_at);
    let time = match (one.asked_at, one.ended_at) {
        (Some(from), Some(to)) => words::run_took(to - from),
        (Some(from), None) => words::run_time(now() - from),
        _ => String::new(),
    };
    let seen = (one.state == State::Going)
        .then(|| progress::seen(&one.machine, PROGRESS_NAME, false))
        .flatten();
    let parts = Item {
        at,
        name: own::TITLE,
        host: &one.name,
        state: &ItemState::Working,
        told: Told {
            seen,
            ..Told::default()
        },
    };
    let head = html! {
        span.run-mark aria-hidden="true" {}
        span.run-name { (one.name) }
        span class=([words::BULK_STATE_CLASS, kind(one)].concat()) { (own::state_word(one)) }
        span.run-line { (said) }
        span.run-mini aria-hidden="true" {
            @for mark in marks.into_iter().flatten() {
                @let (class, value) = match mark {
                    Mark::Todo => ("", 0),
                    Mark::Now => ("moving", 100),
                    Mark::Done => ("done", 100),
                    Mark::Failed => ("failed", 100),
                };
                progress class=([words::RUN_SEG_CLASS, class].concat()) max="100" value=(value) {}
            }
        }
        span.run-time.muted { (time) }
    };
    html! {
        @if let Some(marks) = marks {
            details.run-card data-kind=(kind(one)) data-item=(at) open[open] {
                summary.run-head { (head) }
                div.run-body {
                    (drawing(&parts))
                    (steps(marks))
                    (help(one))
                }
            }
        } @else {
            div.run-card data-kind=(kind(one)) {
                div.run-head { (head) }
                @if matches!(one.state, State::Ended(end) if own::needs_hands(end)) {
                    div.run-body { (help(one)) }
                }
            }
        }
    }
}

/// `GET /admin/machines/update-ghostship?run=…`.
pub async fn show(_who: TwoStepAdminSession, context: Context) -> Response {
    let run = context.query.get("run").unwrap_or("").to_string();
    if run.is_empty() || run.len() > 64 {
        return redirect(ADMIN_MACHINES);
    }
    let list = match context
        .state
        .db
        .read(move |db| own_update::of_run(db, &run))
        .await
    {
        Ok(list) => list,
        Err(error) => return server_error(AuthError::Db(error)),
    };
    let ui = Ui::current();
    let hub = Hub::new(context.state.db.clone());
    let finished = !list.iter().any(OwnUpdate::is_open);
    let over = list.iter().filter(|one| !one.is_open()).count();
    let first_open = list
        .iter()
        .position(|one| one.state == State::Going)
        .or_else(|| {
            list.iter()
                .position(|one| matches!(one.state, State::Ended(end) if !end.went_well()))
        })
        .or((list.len() == 1).then_some(0));
    let title = own::heading(&list.iter().map(|one| one.name.as_str()).collect::<Vec<_>>());
    let main = html! {
        h1 { (title) }
        @if list.is_empty() {
            p.notice role="status" { (own::GONE) }
        } @else {
            p.lead { (own::LEAD) }
            @if list.len() > 1 { p.hint { (own::ONE_BY_ONE) } }
            @if !finished {
                p.run-tools {
                    button.button.button-secondary type="button" data-run-pause hidden { (words::RUN_PAUSE) }
                    noscript { a href="" { (words::RUN_RELOAD) } }
                }
            }
            div data-run data-finished[finished]
                data-pause=(words::RUN_PAUSE) data-resume=(words::RUN_RESUME) data-failed=(words::RUN_FAILED) {
                @if list.len() > 1 { p.run-count role="status" { (words::run_count(over, list.len())) } }
                div.run-list {
                    @for (at, one) in list.iter().enumerate() { (card(&hub, at, one, first_open == Some(at))) }
                }
                @if finished { p role="status" { (words::BULK_RUN_FINISHED) } }
            }
            script src=(UPDATE_RUN_SCRIPT_PATH) defer {}
        }
        p {
            @match list.as_slice() {
                [one] => a href=([ADMIN_MACHINE, "?id=", one.machine.as_str()].concat()) { (own::BACK_TO_HOST) },
                _ => a href=(ADMIN_MACHINES) { (words::BACK) },
            }
        }
    };
    page_titled(&ui, own::TITLE, false, main)
}

/// The run going on with any of these hosts, for the Hosts page.
pub(super) fn going(db: &rusqlite::Connection) -> rusqlite::Result<Option<String>> {
    own_update::open_run(db)
}

#[cfg(test)]
#[path = "../machines_own_update_tests.rs"]
mod tests;

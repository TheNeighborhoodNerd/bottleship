//! The Updates tab across machines (containers C2 task 12, spec 4.2): each
//! machine's last check and Check now, then one table of what each
//! Ghostship reported. Selecting rows and updating them is task 13; the
//! update window is task 14.

use std::collections::HashMap;

use axum::response::Response;
use ghostship_proto::updates::{FEATURE_UPDATE_CHECK, UpdateSource, UpdateState};
use maud::{Markup, html};

use crate::auth::{Event, TwoStepAdminSession, record_admin_change};
use crate::machines::updates::{self, UpdateRow};
use crate::machines::{self, Machine, words};
use crate::web::Posted;
use crate::web::pages::common::{
    ADMIN_MACHINES_CHECK_UPDATES, MACHINES, answer, redirect, server_error,
};
use crate::web::pages::container_page::container_address;
use crate::web::pages::machines_shared::{TableBar, shown_time, table_bar};
use crate::web::ui::hidden_field;

/// Which rows the Updates tab shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdatesShow {
    /// A newer image is waiting (the default).
    Available,
    /// A newer image is waiting but can't be used here, or the container is
    /// pinned to one image.
    Cant,
    /// Every checked container.
    All,
}

impl UpdatesShow {
    pub const ALL: [UpdatesShow; 3] = [UpdatesShow::Available, UpdatesShow::Cant, UpdatesShow::All];

    pub fn key(self) -> &'static str {
        match self {
            UpdatesShow::Available => "available",
            UpdatesShow::Cant => "cant",
            UpdatesShow::All => "all",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            UpdatesShow::Available => words::UPDATES_SHOW_AVAILABLE,
            UpdatesShow::Cant => words::UPDATES_SHOW_CANT,
            UpdatesShow::All => words::UPDATES_SHOW_ALL,
        }
    }

    /// Anything not understood is the default.
    pub fn from_key(key: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|show| show.key() == key)
            .unwrap_or(UpdatesShow::Available)
    }

    fn shows(self, row: &UpdateRow) -> bool {
        match self {
            UpdatesShow::Available => row.state == UpdateState::Newer,
            UpdatesShow::Cant => {
                (row.state == UpdateState::Newer && !row.can_update)
                    || row.state == UpdateState::Pinned
            }
            UpdatesShow::All => true,
        }
    }
}

fn found(row: &UpdateRow, search: &str) -> bool {
    let search = search.trim().to_lowercase();
    search.is_empty()
        || [&row.container, &row.machine_name, &row.image]
            .iter()
            .any(|text| text.to_lowercase().contains(&search))
}

fn allows(machine: &Machine, word: &str) -> bool {
    machine.allowed.iter().any(|given| given == word)
}

fn has_feature(machine: &Machine, feature: &str) -> bool {
    machine.features.iter().any(|given| given == feature)
}

fn state_words(state: UpdateState) -> &'static str {
    match state {
        UpdateState::Newer => words::UPDATE_NEWER,
        UpdateState::Current => words::UPDATE_CURRENT,
        UpdateState::Unknown => words::UPDATE_UNKNOWN,
        UpdateState::Pinned => words::UPDATE_PINNED,
    }
}

fn source_words(source: UpdateSource) -> &'static str {
    match source {
        UpdateSource::Registry => words::UPDATE_SOURCE_REGISTRY,
        UpdateSource::Podman => words::UPDATE_SOURCE_PODMAN,
    }
}

/// One machine's line: when it was last checked, Podman's failed check,
/// the window (task 14) and Check now.
fn machine_line(
    machine: &Machine,
    checked: Option<i64>,
    windows: &HashMap<String, String>,
) -> Markup {
    let podman = updates::podman_error(&machine.id);
    html! {
        li.update-machine {
            strong { (machine.name) }
            @if !has_feature(machine, FEATURE_UPDATE_CHECK) {
                (crate::machines::words::SPACE) span.muted { (words::UPDATES_OLDER_GHOSTSHIP) }
            } @else {
                (crate::machines::words::SPACE) span.muted {
                    @match checked {
                        Some(at) => (words::updates_checked_at(&shown_time(Some(at)))),
                        None => (words::UPDATES_NEVER_CHECKED),
                    }
                }
                @if let Some(window) = windows.get(&machine.id) { (crate::machines::words::SPACE) span.muted { (window) } }
                (crate::machines::words::SPACE)
                form.inline-form method="post" action=(ADMIN_MACHINES_CHECK_UPDATES) {
                    (hidden_field("id", &machine.id))
                    button.button.button-secondary type="submit" { (words::UPDATES_CHECK_NOW) }
                }
                @if let Some(why) = podman {
                    p.notice.notice-important { (words::updates_podman_failed(&why)) }
                }
            }
        }
    }
}

fn table(rows: &[&UpdateRow], ticked_all: bool) -> Markup {
    use crate::web::pages::machines_bulk::{UPDATES_FORM, pick_box_named};
    html! {
        div.table-scroll {
            table.container-table.updates-table {
                thead {
                    tr {
                        td.pick-cell {}
                        th scope="col" { (words::UPDATES_COL_CONTAINER) }
                        th scope="col" { (words::UPDATES_COL_MACHINE) }
                        th scope="col" { (words::UPDATES_COL_IMAGE) }
                        th scope="col" { (words::UPDATES_COL_STATE) }
                        th scope="col" { (words::UPDATES_COL_SOURCE) }
                        th scope="col" { (words::UPDATES_COL_CAN) }
                    }
                }
                tbody {
                    @for row in rows {
                        tr {
                            td.pick-cell {
                                @if row.state == UpdateState::Newer && row.can_update {
                                    (pick_box_named(UPDATES_FORM, &row.machine_id, &row.container, ticked_all))
                                }
                            }
                            th scope="row" {
                                a href=(container_address(&row.machine_id, &row.container, None)) { (row.container) }
                                @if row.state == UpdateState::Newer && !row.volumes.is_empty() {
                                    p.update-warning { (words::update_volumes_warning(&row.volumes.join(crate::machines::words::COMMA))) }
                                }
                            }
                            td { (row.machine_name) }
                            td.cell-path { code { (row.image) } }
                            td {
                                @if row.state == UpdateState::Newer {
                                    span.update-newer { (state_words(row.state)) }
                                } @else {
                                    (state_words(row.state))
                                }
                            }
                            td { (source_words(row.source)) }
                            td {
                                @if row.state != UpdateState::Newer {
                                    span.muted { "-" }
                                } @else if row.can_update {
                                    (words::UPDATE_CAN_YES)
                                } @else {
                                    (row.why_not.as_deref().unwrap_or(words::UPDATE_UNKNOWN))
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Each machine's "Next window" line, with what is queued for it.
pub fn window_lines(
    db: &rusqlite::Connection,
    ids: &[String],
    at: i64,
) -> rusqlite::Result<HashMap<String, String>> {
    use crate::machines::update_window;
    let zone = crate::uptime::maintenance::site_zone(db)?;
    let mut windows = HashMap::new();
    for id in ids {
        let mut line = match update_window::get(db, id)? {
            Some(window) => update_window::next_open(&window, at, &zone)
                .map(|next| words::updates_next_window(&update_window::shown(next, &zone)))
                .unwrap_or_else(|| words::UPDATES_NO_WINDOW.to_string()),
            None => words::UPDATES_NO_WINDOW.to_string(),
        };
        let waiting = update_window::waiting(db, id)?;
        if !waiting.is_empty() {
            line.push_str(words::SENTENCE_GAP);
            line.push_str(&words::updates_queued(waiting.len()));
        }
        if waiting.iter().any(|item| item.missed) {
            line.push(' ');
            line.push_str(words::UPDATES_MISSED);
        }
        windows.insert(id.clone(), line);
    }
    Ok(windows)
}

/// Above the Containers list where updates are looked at: folded to one
/// line, open to each host's last check, its window and Check now.
pub fn checks(
    machines: &[Machine],
    rows: &[UpdateRow],
    windows: &HashMap<String, String>,
    back: &str,
) -> Markup {
    let hosts: Vec<&Machine> = machines
        .iter()
        .filter(|machine| machine.paired && allows(machine, "update"))
        .collect();
    if hosts.is_empty() {
        return html! {};
    }
    let checked = updates::checked_at(rows);
    let able: Vec<Option<i64>> = hosts
        .iter()
        .filter(|machine| has_feature(machine, FEATURE_UPDATE_CHECK))
        .filter(|machine| checked.contains_key(&machine.id) || !holds_nothing(machine))
        .map(|machine| checked.get(&machine.id).copied())
        .collect();
    // The oldest of them: every host has been looked at since then.
    let oldest = able.iter().copied().collect::<Option<Vec<i64>>>();
    let summary =
        (!able.is_empty()).then(|| match oldest.and_then(|times| times.into_iter().min()) {
            Some(at) => words::updates_all_checked(&shown_time(Some(at))),
            None => words::UPDATES_SOME_UNCHECKED.to_string(),
        });
    let failed = hosts
        .iter()
        .any(|machine| updates::podman_error(&machine.id).is_some());
    html! {
        @for machine in &hosts {
            (crate::web::pages::machines_cards::apparmor_before_update(machine))
        }
        // Kept fresh after Check now; `data-keep` leaves the fold as it was.
        div data-live="update-checks" {
        details.ct-box.ct-checks data-keep="update-checks" open[failed] {
            summary.ct-boxhead {
                h2 { (words::UPDATES_CHECKS_HEADING) }
                @if let Some(summary) = &summary { (crate::machines::words::SPACE) span.muted { (summary) } }
            }
            div.table-scroll {
                table.container-table {
                    thead {
                        tr {
                            th scope="col" { (words::UPDATES_COL_MACHINE) }
                            th scope="col" { (words::UPDATES_COL_CHECKED) }
                            th scope="col" { (words::UPDATES_COL_WINDOW) }
                            // A heading, so a theme's header bar reaches the end.
                            th scope="col" { span.visually-hidden { (words::UPDATES_CHECK_NOW) } }
                        }
                    }
                    tbody {
                        @for machine in &hosts {
                            (check_row(machine, checked.get(&machine.id).copied(), windows, back))
                        }
                    }
                }
            }
        }
        }
    }
}

/// A host whose containers were read and there are none: its check leaves
/// no row, so there is no time to show and none to wait for.
fn holds_nothing(machine: &Machine) -> bool {
    machine.containers_at.is_some()
        && machine.containers_problem.is_none()
        && machine.containers.is_empty()
}

fn check_row(
    machine: &Machine,
    checked: Option<i64>,
    windows: &HashMap<String, String>,
    back: &str,
) -> Markup {
    html! {
        tr {
            th scope="row" { (machine.name) }
            @if !has_feature(machine, FEATURE_UPDATE_CHECK) {
                td colspan="3" { span.muted { (words::UPDATES_OLDER_GHOSTSHIP) } }
            } @else {
                td {
                    @match checked {
                        Some(at) => (shown_time(Some(at))),
                        None if holds_nothing(machine) => (words::UPDATES_NOTHING_TO_CHECK),
                        None => (words::UPDATES_NEVER_CHECKED),
                    }
                    @if let Some(why) = updates::podman_error(&machine.id) {
                        p.notice.notice-important { (words::updates_podman_failed(&why)) }
                    }
                }
                td { @if let Some(window) = windows.get(&machine.id) { (window) } }
                td {
                    form.inline-form method="post" action=(ADMIN_MACHINES_CHECK_UPDATES) {
                        (hidden_field("id", &machine.id))
                        (hidden_field("back", back))
                        button.button.button-secondary type="submit" { (words::UPDATES_CHECK_NOW) }
                    }
                }
            }
        }
    }
}

/// The tab: shown only when some machine allows `update` (the caller
/// checks the reach). `windows`: each machine's "Next window" line, from
/// task 14; empty until then.
pub fn updates_tab(
    rows: &[UpdateRow],
    machines: &[Machine],
    show: UpdatesShow,
    search: &str,
    windows: &HashMap<String, String>,
    ticked_all: bool,
) -> Markup {
    let checked = updates::checked_at(rows);
    let shown: Vec<&UpdateRow> = rows
        .iter()
        .filter(|row| show.shows(row) && found(row, search))
        .collect();
    let any_newer = rows.iter().any(|row| row.state == UpdateState::Newer);
    html! {
        p.lead { (words::UPDATES_INTRO) }
        @for machine in machines.iter().filter(|machine| machine.paired && allows(machine, "update")) {
            (crate::web::pages::machines_cards::apparmor_before_update(machine))
        }
        section.update-machines aria-label=(words::UPDATES_MACHINES) {
            ul.plain-list {
                @for machine in machines.iter().filter(|machine| machine.paired && allows(machine, "update")) {
                    (machine_line(machine, checked.get(&machine.id).copied(), windows))
                }
            }
        }
        @if rows.is_empty() {
            p.notice role="status" { (words::UPDATES_NO_REPORTS) }
        } @else {
        (table_bar(&TableBar {
            action: Some(MACHINES),
            id: "updates",
            search,
            choices: UpdatesShow::ALL.iter().map(|choice| (choice.key(), choice.label())).collect(),
            chosen: show.key(),
            hidden: vec![("tab", "updates")],
            button: words::SEARCH_BUTTON.to_string(),
        }))
        @if shown.is_empty() {
            @if show == UpdatesShow::Available && search.trim().is_empty() && !any_newer {
                p.notice role="status" { (words::UPDATES_NONE) }
            } @else {
                p.notice role="status" { (words::UPDATES_NOTHING_SHOWN) }
            }
        } @else {
            (table(&shown, ticked_all))
            @if shown.iter().any(|row| row.state == UpdateState::Newer && row.can_update) {
                (crate::web::pages::machines_bulk::updates_bar(&[
                    MACHINES,
                    "?tab=updates&show=",
                    show.key(),
                    "&q=",
                    &crate::web::form::percent_encode(search),
                    "&all=1",
                ]
                .concat()))
            }
        }
        }
    }
}

/// Check now: asks the machine for a check (two-step, logged).
pub async fn check_now(who: TwoStepAdminSession, posted: Posted) -> Response {
    let admin = who.as_admin();
    let Posted { context, answers } = posted;
    let id = answer(&answers, "id").to_string();
    // Back where it was pressed: the Containers list sends its own address,
    // the Updates tab none.
    let to = match super::common::answer(&answers, "back") {
        "" => super::machines_bulk::back_address("updates"),
        from => super::machines_bulk::back_address(from),
    };
    let back = |ok: bool, said: String| {
        let token = machines::keep_answer(ok, said);
        redirect(&super::machines_bulk::with_answer(&to, &token))
    };
    // On the Admin's machine, the Admin's alone (#211).
    if crate::web::pages::admin_machines::owners_machine_for_co_admin(
        &context,
        admin.account_id(),
        &id,
    )
    .await
    .unwrap_or(true)
    {
        return back(false, words::LOGS_OWNER_ONLY.to_string());
    }
    let lookup = id.clone();
    let machine = match context
        .state
        .db
        .read(move |db| machines::get(db, &lookup))
        .await
    {
        Ok(Some(machine)) => machine,
        Ok(None) => return redirect(&to),
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let hub = machines::Hub::new(context.state.db.clone());
    let done = hub.check_updates(&machine.id).await;
    let (ok, said) = words::answer(&done);
    let logged = words::outcome_log(words::UPDATES_CHECK_ASKED, &done);
    let (from, at, name) = (context.from, crate::web::now(), machine.name.clone());
    let recorded = context
        .state
        .db
        .call(move |db| {
            record_admin_change(
                db,
                at,
                &admin,
                Event::SettingChanged,
                words::LOG_SUBJECT,
                Some((&name, &logged)),
                from,
            )
        })
        .await;
    if let Err(error) = recorded {
        crate::web::log_problem(&crate::auth::AuthError::Db(error));
    }
    back(ok, said)
}

#[cfg(test)]
#[path = "../machines_updates_tests.rs"]
mod tests;

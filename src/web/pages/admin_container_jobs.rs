//! Settings → Container settings → Scheduled jobs (containers C4, spec section 12):
//! per machine, remove unused images (off, every day, every week) and
//! update in the window (off, on). Both run in the machine's update window;
//! a machine without one says so, with a link to set it. A choice is only
//! offered where the machine allows it. Two-step admins; changes logged.

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{Event, TwoStepAdminSession, record_admin_change};
use crate::machines::{self, Machine};
use crate::stacks::jobs::{self, Every, Job, JobKind};
use crate::stacks::words;
use crate::web::confirm::Confirmed;
use crate::web::pages::common::{ADMIN_CONTAINERS, ADMIN_MACHINE, redirect, server_error};
use crate::web::ui::{Ui, hidden_field, page_titled};
use crate::web::{Context, Posted, now};

pub use crate::web::pages::common::ADMIN_CONTAINER_JOBS as PAGE;

/// One machine's row on the page.
struct Row {
    machine: Machine,
    has_window: bool,
    jobs: Vec<Job>,
}

fn allows(machine: &Machine, kind: JobKind) -> bool {
    machine.allowed.iter().any(|word| word == kind.word())
}

fn last_line(job: Option<&Job>, at: i64) -> String {
    match job.and_then(|job| job.last_run_at.zip(job.last_result.as_deref())) {
        Some((last, result)) => words::job_last(&machines::words::ago_words(at - last), result),
        None => words::JOB_NEVER.to_string(),
    }
}

fn machine_form(row: &Row, at: i64) -> Markup {
    let id = &row.machine.id;
    let prune = row.jobs.iter().find(|job| job.kind == JobKind::PruneImages);
    let update = row
        .jobs
        .iter()
        .find(|job| job.kind == JobKind::UpdateWindow);
    let prune_value = match prune {
        Some(job) if job.on => job.every.key(),
        _ => "off",
    };
    let update_on = update.is_some_and(|job| job.on);
    let prune_id = format!("prune-{id}");
    let update_id = format!("update-{id}");
    html! {
        section.container-jobs aria-labelledby=(format!("jobs-{id}")) {
            h2 #(format!("jobs-{id}")) { a href=([ADMIN_MACHINE, "?id=", id].concat()) { (row.machine.name) } }
            @if !row.has_window {
                p.notice role="note" {
                    (words::JOB_NO_WINDOW) (crate::machines::words::SPACE)
                    a href=([ADMIN_MACHINE, "?id=", id, "#window"].concat()) { (words::JOB_SET_WINDOW) }
                }
            }
            form.stack-edit method="post" action=(PAGE) {
                (hidden_field("machine", id))
                div.field {
                    label for=(prune_id) { (words::JOB_PRUNE) }
                    @if allows(&row.machine, JobKind::PruneImages) {
                        select id=(prune_id) name="prune" {
                            option value="off" selected[prune_value == "off"] { (words::JOB_OFF) }
                            option value="day" selected[prune_value == "day"] { (words::JOB_DAILY) }
                            option value="week" selected[prune_value == "week"] { (words::JOB_WEEKLY) }
                        }
                        p.hint { (last_line(prune, at)) }
                    } @else {
                        p.hint id=(prune_id) { (words::JOB_NOT_ALLOWED) }
                    }
                }
                div.field {
                    label for=(update_id) { (words::JOB_UPDATE) }
                    @if allows(&row.machine, JobKind::UpdateWindow) {
                        p.hint #(format!("{update_id}-hint")) { (words::JOB_UPDATE_HINT) }
                        select id=(update_id) name="update" aria-describedby=(format!("{update_id}-hint")) {
                            option value="off" selected[!update_on] { (words::JOB_OFF) }
                            option value="on" selected[update_on] { (words::JOB_ON) }
                        }
                        p.hint { (last_line(update, at)) }
                    } @else {
                        p.hint id=(update_id) { (words::JOB_NOT_ALLOWED) }
                    }
                }
                div.stack-buttons { button.button type="submit" { (words::JOB_SAVE) } }
            }
        }
    }
}

/// `GET /admin/containers/jobs`
pub async fn show(who: TwoStepAdminSession, context: Context) -> Response {
    let found = context
        .state
        .db
        .read(|db| {
            let mut rows = Vec::new();
            for machine in machines::list(db)?.into_iter().filter(|m| m.paired) {
                let has_window = machines::update_window::get(db, &machine.id)?.is_some();
                let jobs = jobs::of_machine(db, &machine.id)?;
                rows.push(Row {
                    machine,
                    has_window,
                    jobs,
                });
            }
            Ok(rows)
        })
        .await;
    let rows = match found {
        Ok(rows) => rows,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    // A Co-Admin doesn't see the Admin's machines (as on their pages).
    let mut shown = Vec::new();
    for row in rows {
        let hidden = crate::web::pages::admin_machines::owners_machine_for_co_admin(
            &context,
            who.account_id(),
            &row.machine.id,
        )
        .await
        .unwrap_or(true);
        if !hidden {
            shown.push(row);
        }
    }
    let ui = Ui::current();
    let at = now();
    let main = html! {
        h1 { (words::JOBS_HEADING) }
        p { (words::JOBS_INTRO) }
        @if context.query.get("saved").is_some() { p.notice role="status" { (words::JOB_SAVED) } }
        @if shown.is_empty() { p { (words::JOB_NO_MACHINES) } }
        @for row in &shown { (machine_form(row, at)) }
        p { a href=(ADMIN_CONTAINERS) { (words::JOBS_BACK) } }
    };
    page_titled(&ui, words::JOBS_HEADING, false, main)
}

/// `POST /admin/containers/jobs`: one machine's two choices.
pub async fn save(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let id = answers.get("machine").unwrap_or("").to_string();
    if crate::web::pages::admin_machines::owners_machine_for_co_admin(
        &context,
        who.account_id(),
        &id,
    )
    .await
    .unwrap_or(true)
    {
        return redirect(PAGE);
    }
    let prune = match answers.get("prune") {
        Some("day") => Some((true, Every::Day)),
        Some("week") => Some((true, Every::Week)),
        Some("off") => Some((false, Every::Week)),
        _ => None,
    };
    let update = match answers.get("update") {
        Some("on") => Some(true),
        Some("off") => Some(false),
        _ => None,
    };
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let done = context
        .state
        .db
        .call(move |db| {
            let Some(machine) = machines::get(db, &id)? else {
                return Ok(());
            };
            let transaction = db.transaction()?;
            let mut said = Vec::new();
            // Only what the machine allows is saved; a crafted form can't
            // switch on a job the page didn't offer.
            if let Some((on, every)) = prune.filter(|_| allows(&machine, JobKind::PruneImages)) {
                // Off keeps how often it was.
                let every = if on {
                    every
                } else {
                    jobs::last_of(&transaction, &id, JobKind::PruneImages)?
                        .map_or(Every::Week, |job| job.every)
                };
                jobs::set(&transaction, &id, JobKind::PruneImages, on, every)?;
                said.push(crate::machines::words::about(
                    words::JOB_PRUNE,
                    if on { every.key() } else { "off" },
                ));
            }
            if let Some(on) = update.filter(|_| allows(&machine, JobKind::UpdateWindow)) {
                jobs::set(&transaction, &id, JobKind::UpdateWindow, on, Every::Day)?;
                said.push(crate::machines::words::about(
                    words::JOB_UPDATE,
                    if on { "on" } else { "off" },
                ));
            }
            if !said.is_empty() {
                record_admin_change(
                    &transaction,
                    at,
                    &admin,
                    Event::SettingChanged,
                    jobs::LOG_SUBJECT,
                    Some((
                        "",
                        &words::job_log_set(
                            &machine.name,
                            &said.join(crate::machines::words::COMMA),
                        ),
                    )),
                    from,
                )?;
            }
            transaction.commit()
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(()) => redirect(&[PAGE, "?saved=1"].concat()),
    }
}

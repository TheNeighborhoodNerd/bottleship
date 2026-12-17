//! What can be done to one check on the Monitor page (#521, task 4): pause
//! or resume it, and delete it. Edit and Clone are links (Edit is the
//! older check page; Clone is the Add a check form with the kind and the
//! name filled in and no address). A check that comes from an app or a site
//! can be paused but not deleted here: the app or site owns it.

use axum::response::{IntoResponse, Response};
use maud::html;

use crate::auth::{AdminSession, Event, TwoStepAdminSession, record_admin_change};
use crate::uptime::{self, probes, web};
use crate::web::pages::common::{
    ADMIN_MONITOR, ADMIN_MONITOR_BULK_DELETE, ADMIN_MONITOR_DELETE, answer, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{Ui, danger_button, hidden_field, page};
use crate::web::{Context, Posted, now};

/// How a check may be changed here, found from its address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Own {
    /// A web page check: it can be deleted and cloned.
    Web(i64),
    /// A port, DNS or ping check: the same.
    Port(i64),
    /// An app's, a site's or a heartbeat's: pause only.
    Borrowed,
}

/// Whose check this address is.
pub fn owner(db: &rusqlite::Connection, address: &str) -> rusqlite::Result<Own> {
    if let Some(check) = web::list(db)?.into_iter().find(|c| c.address == address) {
        return Ok(Own::Web(check.id));
    }
    if let Some(check) = probes::list(db)?
        .into_iter()
        .find(|c| c.probe.address() == address)
    {
        return Ok(Own::Port(check.id));
    }
    Ok(Own::Borrowed)
}

/// The monitor page with this check open.
fn back(address: &str, notice: &str) -> String {
    [
        ADMIN_MONITOR,
        "?address=",
        &crate::web::form::percent_encode(address),
        "&notice=",
        notice,
    ]
    .concat()
}

/// `POST /admin/monitor/pause` (two-step, logged): `pause=1` pauses,
/// anything else resumes. A paused check isn't asked and sends no alerts;
/// a resumed one is asked at the next round.
pub async fn pause(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let address = answer(&answers, "address").to_string();
    let paused = answer(&answers, "pause") == "1";
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let wanted = address.clone();
    let done = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let changed = uptime::set_paused(&transaction, &wanted, paused)?;
            if let Some(name) = &changed {
                let (before, after) = if paused {
                    ("", uptime::words::paused_entry(name))
                } else {
                    (&*uptime::words::paused_entry(name), String::new())
                };
                record_admin_change(
                    &transaction,
                    at,
                    &admin,
                    Event::SettingChanged,
                    uptime::LOG_SUBJECT,
                    Some((before, &after)),
                    from,
                )?;
            }
            transaction.commit()?;
            Ok(changed.is_some())
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(_) => redirect(&back(&address, if paused { "paused" } else { "resumed" })),
    }
}

/// `GET /admin/monitor/delete?address=`: asks first. Only checks made
/// here can go; an app's or a site's is paused instead.
pub async fn confirm_delete(_who: AdminSession, context: Context) -> Response {
    let address = context.query.get("address").unwrap_or_default().to_string();
    let wanted = address.clone();
    let found = context
        .state
        .db
        .read(move |db| {
            let own = owner(db, &wanted)?;
            let name = uptime::monitors(db, now())?
                .into_iter()
                .find(|m| m.address == wanted)
                .map(|m| m.name);
            Ok((own, name))
        })
        .await;
    let (own, name) = match found {
        Ok(found) => found,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let (Some(name), true) = (name, own != Own::Borrowed) else {
        return redirect(&back(&address, "keep"));
    };
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::MonitorDeleteTitle)) }
        p { strong { (name) } }
        p { code { (address) } }
        p { (ui.t(Text::MonitorDeleteBody)) }
        form method="post" action=(ADMIN_MONITOR_DELETE) {
            (hidden_field("address", &address))
            (danger_button(&ui, Text::MonitorDeleteConfirm))
        }
        p { a href=(back(&address, "none")) { (ui.t(Text::CancelLink)) } }
    };
    page(&ui, Text::MonitorDeleteTitle, false, main)
}

/// `POST /admin/monitor/delete` (two-step, logged): the check, its history
/// and its alert choices go.
pub async fn delete(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let address = answer(&answers, "address").to_string();
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let wanted = address.clone();
    let done = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let gone = remove_one(&transaction, &wanted, &admin, at, from)?;
            transaction.commit()?;
            Ok(gone)
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(true) => redirect(&[ADMIN_MONITOR, "?notice=deleted"].concat()),
        Ok(false) => redirect(&back(&address, "keep")),
    }
}

/// `POST /admin/monitor/group` (two-step, logged): sets the open check's
/// group and tags. A new group or tag can be typed in the same form; if it
/// is refused nothing is saved.
pub async fn organise_check(who: TwoStepAdminSession, posted: Posted) -> Response {
    use uptime::groups;
    let Posted { context, answers } = posted;
    let address = answer(&answers, "address").to_string();
    let mut ticked: Vec<i64> = Vec::new();
    for word in answers.all("tag") {
        match word.parse::<i64>() {
            Ok(id) if id > 0 => ticked.push(id),
            _ => return axum::http::StatusCode::BAD_REQUEST.into_response(),
        }
    }
    let chosen_group = match answer(&answers, "group") {
        "" => None,
        word => match word.parse::<i64>() {
            Ok(id) if id > 0 => Some(id),
            _ => return axum::http::StatusCode::BAD_REQUEST.into_response(),
        },
    };
    let (new_group, new_tag, colour) = (
        answer(&answers, "new_group").trim().to_string(),
        answer(&answers, "new_tag").trim().to_string(),
        answer(&answers, "new_tag_colour").to_string(),
    );
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let wanted = address.clone();
    let done = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let mut group = chosen_group;
            let mut tags = ticked;
            if !new_group.is_empty() {
                match groups::add_group(&transaction, &new_group)? {
                    Ok(id) => group = Some(id),
                    Err(_) => return Ok("group-refused"),
                }
            }
            if !new_tag.is_empty() {
                match groups::add_tag(&transaction, &new_tag, &colour)? {
                    Ok(id) => tags.push(id),
                    Err(_) => return Ok("tag-refused"),
                }
            }
            if !groups::assign(&transaction, &wanted, group, &tags)? {
                return Ok("group-refused");
            }
            record_admin_change(
                &transaction,
                at,
                &admin,
                Event::SettingChanged,
                uptime::LOG_SUBJECT,
                Some(("", &uptime::words::organised_entry(&wanted))),
                from,
            )?;
            transaction.commit()?;
            Ok("organised")
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(words) => redirect(&back(&address, words)),
    }
}

/// `POST /admin/monitor/organise` (two-step, logged): deletes a group or a
/// tag (`group=ID` or `tag=ID`). Its checks stay.
pub async fn delete_label(who: TwoStepAdminSession, posted: Posted) -> Response {
    use uptime::groups;
    let Posted { context, answers } = posted;
    let (group, tag) = (
        answer(&answers, "group").parse::<i64>().ok(),
        answer(&answers, "tag").parse::<i64>().ok(),
    );
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let done = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let gone = match (group, tag) {
                (Some(id), None) => {
                    groups::delete_group(&transaction, id)?.map(|n| uptime::words::group_entry(&n))
                }
                (None, Some(id)) => {
                    groups::delete_tag(&transaction, id)?.map(|n| uptime::words::tag_entry(&n))
                }
                _ => None,
            };
            if let Some(entry) = &gone {
                record_admin_change(
                    &transaction,
                    at,
                    &admin,
                    Event::SettingChanged,
                    uptime::LOG_SUBJECT,
                    Some((entry, "")),
                    from,
                )?;
            }
            transaction.commit()
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(()) => redirect(&[ADMIN_MONITOR, "?notice=label-deleted"].concat()),
    }
}

/// Deletes one check made here, with its history and alert choices, and
/// logs it. `false` when it isn't one that can go (an app's, a site's or a
/// heartbeat's check is paused instead).
fn remove_one(
    transaction: &rusqlite::Transaction<'_>,
    address: &str,
    admin: &AdminSession,
    at: i64,
    from: std::net::IpAddr,
) -> rusqlite::Result<bool> {
    let gone = match owner(transaction, address)? {
        Own::Web(id) => web::remove(transaction, id)?.map(|check| {
            (
                web::log_entry(&check.name, &check.address),
                uptime::LOG_SUBJECT,
            )
        }),
        Own::Port(id) => probes::remove(transaction, id)?.map(|name| (name, probes::LOG_SUBJECT)),
        Own::Borrowed => None,
    };
    let Some((entry, subject)) = gone else {
        return Ok(false);
    };
    uptime::words::forget_alert_places(transaction, address)?;
    uptime::groups::forget(transaction, address)?;
    record_admin_change(
        transaction,
        at,
        admin,
        Event::SettingChanged,
        subject,
        Some((&entry, "")),
        from,
    )?;
    Ok(true)
}

/// The most checks one tick-box action takes in (a form can't send more
/// than the list has, but nothing should trust that).
const MOST_TICKED: usize = 500;

fn ticked(answers: &crate::web::form::FormAnswers) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for address in answers.all("address") {
        if !address.is_empty() && !found.iter().any(|seen| seen == address) {
            found.push(address.to_string());
        }
        if found.len() >= MOST_TICKED {
            break;
        }
    }
    found
}

/// `POST /admin/monitor/bulk` (two-step, logged): pauses or resumes every
/// ticked check, or, for "delete", asks first with the names listed.
pub async fn bulk(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let wanted = ticked(&answers);
    let action = answer(&answers, "do").to_string();
    if wanted.is_empty() || !["pause", "resume", "delete"].contains(&action.as_str()) {
        return redirect(&[ADMIN_MONITOR, "?notice=bulk-none"].concat());
    }
    if action == "delete" {
        return confirm_bulk_delete(&context, wanted).await;
    }
    let paused = action == "pause";
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let done = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            for address in &wanted {
                if let Some(name) = uptime::set_paused(&transaction, address, paused)? {
                    let (before, after) = if paused {
                        (String::new(), uptime::words::paused_entry(&name))
                    } else {
                        (uptime::words::paused_entry(&name), String::new())
                    };
                    record_admin_change(
                        &transaction,
                        at,
                        &admin,
                        Event::SettingChanged,
                        uptime::LOG_SUBJECT,
                        Some((&before, &after)),
                        from,
                    )?;
                }
            }
            transaction.commit()
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(()) => redirect(
            &[
                ADMIN_MONITOR,
                if paused {
                    "?notice=bulk-paused"
                } else {
                    "?notice=bulk-resumed"
                },
            ]
            .concat(),
        ),
    }
}

/// The page that asks before deleting the ticked checks: those that can go
/// are listed under the button; the others are named as left alone.
async fn confirm_bulk_delete(context: &Context, wanted: Vec<String>) -> Response {
    let found = context
        .state
        .db
        .read(move |db| {
            let mut go: Vec<(String, String)> = Vec::new();
            let mut stay: Vec<String> = Vec::new();
            let all = uptime::monitors(db, now())?;
            for address in wanted {
                let Some(monitor) = all.iter().find(|m| m.address == address) else {
                    continue;
                };
                if owner(db, &address)? == Own::Borrowed {
                    stay.push(monitor.name.clone());
                } else {
                    go.push((address, monitor.name.clone()));
                }
            }
            Ok((go, stay))
        })
        .await;
    let (go, stay) = match found {
        Ok(found) => found,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::MonitorBulkDeleteTitle)) }
        @if go.is_empty() {
            p { (ui.t(Text::MonitorBulkNothingToDelete)) }
        } @else {
            ul { @for (_, name) in &go { li { strong { (name) } } } }
            p { (ui.t(Text::MonitorBulkDeleteBody)) }
        }
        @if !stay.is_empty() {
            p { (ui.t(Text::MonitorBulkSkipped)) }
            ul { @for name in &stay { li { (name) } } }
        }
        @if !go.is_empty() {
            form method="post" action=(ADMIN_MONITOR_BULK_DELETE) {
                @for (address, _) in &go { (hidden_field("address", address)) }
                (danger_button(&ui, Text::MonitorBulkDelete))
            }
        }
        p { a href=(ADMIN_MONITOR) { (ui.t(Text::CancelLink)) } }
    };
    page(&ui, Text::MonitorBulkDeleteTitle, false, main)
}

/// `POST /admin/monitor/bulk-delete` (two-step, logged): the ticked checks,
/// each with its history, go in one step.
pub async fn bulk_delete(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let wanted = ticked(&answers);
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let done = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            for address in &wanted {
                remove_one(&transaction, address, &admin, at, from)?;
            }
            transaction.commit()
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(()) => redirect(&[ADMIN_MONITOR, "?notice=bulk-deleted"].concat()),
    }
}

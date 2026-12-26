//! What can be done to one check on the Monitor page (#521, task 4): pause
//! or resume it, and delete it. Edit and Clone are links (Edit is the
//! older check page; Clone is the Add a check form with the kind and the
//! name filled in and no address). A check that comes from an app or a site
//! can be deleted too: the app or site stays, and the check stays away until
//! it is turned on again ([`uptime::removed`]).

use axum::response::{IntoResponse, Response};
use maud::html;

use crate::auth::{AdminSession, Event, TwoStepAdminSession, record_admin_change};
use crate::uptime::{self, probes, web};
use crate::web::pages::common::{
    ADMIN_MONITOR, ADMIN_MONITOR_BULK_DELETE, ADMIN_MONITOR_DELETE, answer, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{Ui, danger_button, hidden_field, page};
use crate::web::{Context, Posted, PostedList, now};

/// How a check may be changed here, found from its address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Own {
    /// A web page check: it can be cloned.
    Web(i64),
    /// A port, DNS or ping check: the same.
    Port(i64),
    /// An app's, a site's or a connection's: deleting it leaves that be.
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
            let changed = uptime::set_paused(&transaction, std::slice::from_ref(&wanted), paused)?;
            if let Some(name) = changed.first() {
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
            Ok(!changed.is_empty())
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(_) => redirect(&back(&address, if paused { "paused" } else { "resumed" })),
    }
}

/// Whether this sign-in may change checks: the changes all need a second
/// step, so a page without one says so instead of offering a button that
/// would refuse.
pub fn may_change(context: &Context) -> bool {
    matches!(context.session, Some(crate::auth::Session::TwoStepAdmin(_)))
}

/// `GET /admin/monitor/delete?address=`: asks first, and says what stays.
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
            let yours = uptime::removed::shared_web_checks(db)?
                .remove(&uptime::same_check(&wanted))
                .unwrap_or_default();
            Ok((
                own,
                name,
                uptime::removed::offered_again(db, &wanted)?,
                yours,
            ))
        })
        .await;
    let (own, name, offered, yours) = match found {
        Ok(found) => found,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let Some(name) = name else {
        return redirect(&[ADMIN_MONITOR, "?notice=gone"].concat());
    };
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::MonitorDeleteTitle)) }
        p { strong { (name) } }
        p { code { (address) } }
        p { (ui.t(Text::MonitorDeleteBody)) }
        @if own == Own::Borrowed || !yours.is_empty() {
            p { (ui.t(if offered { Text::MonitorDeleteStays } else { Text::MonitorDeleteStaysPublic })) }
        }
        @for check in &yours {
            p { (ui.t(Text::MonitorDeleteOwnWeb)) (' ') strong { (check) } }
        }
        @if may_change(&context) {
            form method="post" action=(ADMIN_MONITOR_DELETE) {
                (hidden_field("address", &address))
                (danger_button(&ui, Text::MonitorDeleteConfirm))
            }
        } @else {
            (crate::web::ui::two_factor_gate(&ui, Text::MonitorNeedsTwoStep))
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
            let gone = match remove_one(&transaction, &wanted, &admin, at, from)? {
                Some(check) => Some(Gone {
                    kept: uptime::removed::note(&transaction, &[check], at)? > 0,
                }),
                None => None,
            };
            transaction.commit()?;
            Ok(gone)
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(Some(Gone { kept: false })) => redirect(&[ADMIN_MONITOR, "?notice=deleted"].concat()),
        Ok(Some(Gone { kept: true })) => {
            redirect(&[ADMIN_MONITOR, "?notice=deleted-kept"].concat())
        }
        Ok(None) => redirect(&[ADMIN_MONITOR, "?notice=gone"].concat()),
    }
}

/// `POST /admin/monitor/restore` (two-step, logged): turns the check of an
/// app, website or connection on again after it was deleted.
pub async fn restore(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let address = answer(&answers, "address").to_string();
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let done = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let name = uptime::removed::list(&transaction)?
                .into_iter()
                .find(|removed| removed.address == address)
                .map(|removed| removed.name);
            if let Some(name) = name
                && uptime::removed::restore(&transaction, &address)?
            {
                record_admin_change(
                    &transaction,
                    at,
                    &admin,
                    Event::SettingChanged,
                    uptime::LOG_SUBJECT,
                    Some(("", &web::log_entry(&name, &address))),
                    from,
                )?;
            }
            transaction.commit()
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(()) => {
            uptime::check_soon();
            redirect(&[ADMIN_MONITOR, "?notice=restored"].concat())
        }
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
                match groups::add_group(&transaction, &new_group, None)? {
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

/// A check that was deleted.
struct Gone {
    /// The app, website or connection at its address stays.
    kept: bool,
}

/// Deletes one check with its history and alert choices, and logs it. What
/// an app, website or connection makes goes too: that thing stays. Returns the
/// address and name, to be given to [`uptime::removed::note`] once everything
/// ticked is gone, so the next round doesn't make the checks again. `None`
/// when there is no such check.
fn remove_one(
    transaction: &rusqlite::Transaction<'_>,
    address: &str,
    admin: &AdminSession,
    at: i64,
    from: std::net::IpAddr,
) -> rusqlite::Result<Option<(String, String)>> {
    let shown = uptime::removed::name_of(transaction, address)?;
    let gone = match owner(transaction, address)? {
        Own::Port(id) => probes::remove(transaction, id)?.map(|name| (name, probes::LOG_SUBJECT)),
        // Not only the admin's web check spelled exactly so: an app can have
        // the same check kept as `:443` beside it.
        Own::Web(_) | Own::Borrowed => {
            web::delete(transaction, address)?.map(|entry| (entry, uptime::LOG_SUBJECT))
        }
    };
    let Some((entry, subject)) = gone else {
        return Ok(None);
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
    let name = shown.unwrap_or_else(|| address.to_string());
    Ok(Some((address.to_string(), name)))
}

/// The most checks one tick-box action takes in. More are refused in words,
/// never cut off unseen.
const MOST_TICKED: usize = 1_000;

/// The most a tick-box action's form may send: [`MOST_TICKED`] long addresses.
pub const LIST_FORM: usize = 256 * 1024;

fn ticked(answers: &crate::web::form::FormAnswers) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    answers
        .all("address")
        .filter(|address| !address.is_empty() && seen.insert(*address))
        .map(str::to_string)
        .collect()
}

/// The answer to more ticks than one action takes: nothing is done.
fn too_many(wanted: &[String]) -> Option<Response> {
    (wanted.len() > MOST_TICKED).then(|| redirect(&[ADMIN_MONITOR, "?notice=bulk-many"].concat()))
}

/// `POST /admin/monitor/bulk` (two-step, logged): pauses or resumes every
/// ticked check, or, for "delete", asks first with the names listed.
pub async fn bulk(who: TwoStepAdminSession, posted: PostedList) -> Response {
    let PostedList { context, answers } = posted;
    let wanted = ticked(&answers);
    if let Some(refused) = too_many(&wanted) {
        return refused;
    }
    let action = answer(&answers, "do").to_string();
    if wanted.is_empty() || !["pause", "resume", "delete", "move"].contains(&action.as_str()) {
        return redirect(&[ADMIN_MONITOR, "?notice=bulk-none"].concat());
    }
    if action == "move" {
        let into = answer(&answers, "into").to_string();
        return move_checks(who, context, wanted, &into).await;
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
            for name in uptime::set_paused(&transaction, &wanted, paused)? {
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

/// Puts checks in a group (`into` its number, or `none`), keeping their tags.
/// Logged for each check.
async fn move_checks(
    who: TwoStepAdminSession,
    context: Context,
    wanted: Vec<String>,
    into: &str,
) -> Response {
    use uptime::groups;
    let group = match into {
        "" => return redirect(&[ADMIN_MONITOR, "?notice=move-none"].concat()),
        "none" => None,
        word => match word.parse::<i64>() {
            Ok(id) if id > 0 => Some(id),
            _ => return redirect(&[ADMIN_MONITOR, "?notice=group-refused"].concat()),
        },
    };
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let done = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let were = groups::memberships(&transaction)?;
            for address in &wanted {
                let before = were.get(address).and_then(|member| member.group);
                if before == group {
                    continue;
                }
                if !groups::move_check(&transaction, address, group)? {
                    return Ok(false);
                }
                record_admin_change(
                    &transaction,
                    at,
                    &admin,
                    Event::SettingChanged,
                    uptime::LOG_SUBJECT,
                    Some(("", &uptime::words::organised_entry(address))),
                    from,
                )?;
            }
            transaction.commit()?;
            Ok(true)
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(moved) => redirect(
            &[
                ADMIN_MONITOR,
                if moved {
                    "?notice=moved"
                } else {
                    "?notice=group-refused"
                },
            ]
            .concat(),
        ),
    }
}

/// `POST /admin/monitor/groups` (two-step, logged): the groups themselves.
/// `do=add` (`name`, `inside`), `rename` (`group`, `name`), `up` and `down`
/// (`group`), `into` (`group`, `inside`: moved to the end there) and `before`
/// (`group`, `other`: put just before that group, beside it).
pub async fn change_group(who: TwoStepAdminSession, posted: Posted) -> Response {
    use uptime::groups;
    let Posted { context, answers } = posted;
    let number = |word: &str| {
        answer(&answers, word)
            .parse::<i64>()
            .ok()
            .filter(|id| *id > 0)
    };
    let action = answer(&answers, "do").to_string();
    let (group, other, inside) = (number("group"), number("other"), number("inside"));
    let name = answer(&answers, "name").trim().to_string();
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let done = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let all = groups::groups(&transaction)?;
            let found = |id: Option<i64>| all.iter().find(|one| Some(one.id) == id);
            let done = match (action.as_str(), group) {
                ("add", _) => groups::add_group(&transaction, &name, inside)?.is_ok(),
                ("rename", Some(id)) => groups::rename(&transaction, id, &name)?.is_ok(),
                ("up", Some(id)) => groups::step(&transaction, id, true)?,
                ("down", Some(id)) => groups::step(&transaction, id, false)?,
                ("into", Some(id)) => match found(group) {
                    // Saved with nothing changed: it stays where it is.
                    Some(one) if one.parent == inside => true,
                    _ => groups::place(&transaction, id, inside, None)?.is_ok(),
                },
                ("before", Some(id)) => match found(other) {
                    Some(beside) if beside.id != id => {
                        groups::place(&transaction, id, beside.parent, other)?.is_ok()
                    }
                    _ => false,
                },
                _ => false,
            };
            if !done {
                return Ok(false);
            }
            let named = match found(group) {
                Some(one) => one.name.clone(),
                None => name.clone(),
            };
            record_admin_change(
                &transaction,
                at,
                &admin,
                Event::SettingChanged,
                uptime::LOG_SUBJECT,
                Some(("", &uptime::words::group_entry(&named))),
                from,
            )?;
            transaction.commit()?;
            Ok(true)
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(saved) => redirect(
            &[
                ADMIN_MONITOR,
                if saved {
                    "?notice=group-saved"
                } else {
                    "?notice=group-refused"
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
            let mut go: Vec<(String, String, bool, Vec<String>)> = Vec::new();
            let all = uptime::monitors(db, now())?;
            let shared = uptime::removed::shared_web_checks(db)?;
            for address in wanted {
                let Some(monitor) = all.iter().find(|m| m.address == address) else {
                    continue;
                };
                let yours = shared
                    .get(&uptime::same_check(&address))
                    .cloned()
                    .unwrap_or_default();
                let stays = !yours.is_empty() || owner(db, &address)? == Own::Borrowed;
                go.push((address, monitor.name.clone(), stays, yours));
            }
            Ok(go)
        })
        .await;
    let go = match found {
        Ok(found) => found,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::MonitorBulkDeleteTitle)) }
        @if go.is_empty() {
            p { (ui.t(Text::MonitorBulkNothingToDelete)) }
        } @else {
            ul {
                @for (_, name, stays, yours) in &go {
                    li {
                        strong { (name) }
                        @if *stays { (' ') span.hint { (ui.t(Text::MonitorBulkStays)) } }
                        @for check in yours {
                            (' ') span.hint { (ui.t(Text::MonitorDeleteOwnWeb)) (' ') (check) }
                        }
                    }
                }
            }
            p { (ui.t(Text::MonitorBulkDeleteBody)) }
            @if may_change(context) {
                form method="post" action=(ADMIN_MONITOR_BULK_DELETE) {
                    @for (address, ..) in &go { (hidden_field("address", address)) }
                    (danger_button(&ui, Text::MonitorBulkDelete))
                }
            } @else {
                (crate::web::ui::two_factor_gate(&ui, Text::MonitorNeedsTwoStep))
            }
        }
        p { a href=(ADMIN_MONITOR) { (ui.t(Text::CancelLink)) } }
    };
    page(&ui, Text::MonitorBulkDeleteTitle, false, main)
}

/// `POST /admin/monitor/bulk-delete` (two-step, logged): the ticked checks,
/// each with its history, go in one step.
pub async fn bulk_delete(who: TwoStepAdminSession, posted: PostedList) -> Response {
    let PostedList { context, answers } = posted;
    let wanted = ticked(&answers);
    if let Some(refused) = too_many(&wanted) {
        return refused;
    }
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let done = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let (mut deleted, mut missing) = (Vec::new(), 0);
            for address in &wanted {
                match remove_one(&transaction, address, &admin, at, from)? {
                    Some(check) => deleted.push(check),
                    None => missing += 1,
                }
            }
            let kept = uptime::removed::note(&transaction, &deleted, at)?;
            let gone = deleted.len();
            transaction.commit()?;
            Ok((gone, kept, missing))
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok((gone, kept, missing)) => redirect(
            &[
                ADMIN_MONITOR,
                "?notice=bulk-deleted&gone=",
                &gone.to_string(),
                "&kept=",
                &kept.to_string(),
                "&missing=",
                &missing.to_string(),
            ]
            .concat(),
        ),
    }
}

#[cfg(test)]
mod tests {
    /// A tick-box action takes every ticked check, not a short form's worth.
    #[test]
    fn every_ticked_check_is_taken() {
        let sent: Vec<String> = (0..300).map(|n| format!("address=app{n}.home")).collect();
        let answers = crate::web::form::FormAnswers::parse_list(&sent.join("&"));
        assert_eq!(super::ticked(&answers).len(), 300);
        assert!(super::too_many(&super::ticked(&answers)).is_none());
        let many: Vec<String> = (0..=super::MOST_TICKED).map(|n| n.to_string()).collect();
        assert!(super::too_many(&many).is_some());
    }
}

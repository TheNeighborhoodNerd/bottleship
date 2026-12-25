//! Boarding Pass (#428; onboarding and app access, step 37): the member's "Your apps" section
//! (their app accounts, asking for one, a made account's password shown
//! once), and Settings → App access for admins (requests, accounts that
//! couldn't be made or removed).

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{AdminSession, Event, TwoStepAdminSession, UserSession, record_admin_change};
use crate::onboarding::{self, MadeAccount, Request};
use crate::web::clock::Moment;
use crate::web::pages::common::{
    ACCOUNT, ACCOUNT_APPS_ASK, ACCOUNT_APPS_SEEN, ADMIN_APP_ACCESS, ADMIN_APP_ACCESS_DECIDE,
    ADMIN_APP_ACCESS_LOCK_DONE, ADMIN_APP_ACCESS_RETRY, answer, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{NoticeKind, Ui, hidden_field, notice, page, secondary_button};
use crate::web::{Context, Posted, now};

use crate::onboarding::REQUEST_PASSWORD;

/// "Your apps" on the account page.
pub async fn account_section(context: &Context, account: i64) -> Markup {
    let ui = Ui::current();
    let found = context
        .state
        .db
        .read(move |db| {
            Ok((
                onboarding::accounts_of(db, account)?,
                onboarding::requests_of(db, account)?,
                onboarding::offers(db)?,
            ))
        })
        .await;
    let Ok((made, requests, offers)) = found else {
        return html! {};
    };
    if made.is_empty() && requests.is_empty() && offers.is_empty() {
        return html! {};
    }
    let has = |connection: i64| {
        made.iter()
            .any(|account| account.connection_id == connection)
    };
    let asked = |connection: i64| {
        requests
            .iter()
            .any(|request| request.connection_id == connection && request.state == "open")
    };
    crate::web::ui::section(
        &ui,
        "apps",
        Text::AccountAppsHeading,
        None,
        html! {
            @for request in requests.iter().filter(|request| request.has_password) {
                div.notice.notice-important {
                    p { (ui.t(Text::AccountAppReady)) (' ') strong { (request.app_name) } }
                    form method="post" action=(ACCOUNT_APPS_SEEN) {
                        (hidden_field("request", &request.id.to_string()))
                        (secondary_button(&ui, Text::AccountAppShowPassword, Some((Text::ForName, &request.app_name))))
                    }
                }
            }
            @if !made.is_empty() {
                p { (ui.t(Text::AccountAppsYouHave)) }
                ul {
                    @for account in &made {
                        li { strong { (account.app_name) } (' ') ("·") (' ') (account.login) }
                    }
                }
            }
            @for request in requests.iter().filter(|request| request.state == "turned_down") {
                p.hint { (ui.t(Text::AccountAppTurnedDown)) (' ') (request.app_name) }
            }
            @for request in requests.iter().filter(|request| request.state == "failed") {
                p.hint { (ui.t(Text::AccountAppFailed)) (' ') (request.app_name) }
            }
            @let askable: Vec<_> = offers.iter().filter(|offer| !has(offer.connection_id)).collect();
            @if !askable.is_empty() {
                p { (ui.t(Text::AccountAppsAskIntro)) }
                ul.app-asks {
                    @for offer in askable {
                        li {
                            strong { (offer.name) }
                            @if asked(offer.connection_id) {
                                (' ') ("·") (' ') (ui.t(Text::AccountAppAsked))
                            } @else {
                                form method="post" action=(ACCOUNT_APPS_ASK) {
                                    (hidden_field("connection", &offer.connection_id.to_string()))
                                    (secondary_button(&ui, Text::AccountAppAskButton, Some((Text::ForName, &offer.name))))
                                }
                            }
                        }
                    }
                }
                p.hint { (ui.t(Text::AccountAppsAskHint)) }
            }
        },
    )
}

/// `POST /account/apps/ask`.
pub async fn ask(who: UserSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Ok(connection) = answer(&answers, "connection").parse::<i64>() else {
        return redirect(ACCOUNT);
    };
    let account = who.account_id().get();
    let at = now();
    match context
        .state
        .db
        .call(move |db| onboarding::ask(db, account, connection, at))
        .await
    {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(_) => redirect(&[ACCOUNT, "?notice=app_asked#apps"].concat()),
    }
}

/// `POST /account/apps/password`: shows a made account's password once,
/// then forgets it.
pub async fn show_password(who: UserSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Ok(request) = answer(&answers, "request").parse::<i64>() else {
        return redirect(ACCOUNT);
    };
    let account = who.account_id().get();
    let found = context
        .state
        .db
        .call(move |db| {
            let requests = onboarding::requests_of(db, account)?;
            let sealed = onboarding::forget_password(db, request, account)?;
            Ok((requests.into_iter().find(|r| r.id == request), sealed))
        })
        .await;
    let (Some(request), Some(sealed)) = (match found {
        Ok(found) => found,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    }) else {
        return redirect(&[ACCOUNT, "#apps"].concat());
    };
    let Some(password) =
        context
            .state
            .auth
            .git_sealer()
            .open(request.id, REQUEST_PASSWORD, &sealed)
    else {
        return redirect(&[ACCOUNT, "#apps"].concat());
    };
    let ui = Ui::current();
    let main = html! {
        p { a href=([ACCOUNT, "#apps"].concat()) { (ui.t(Text::AccountTitle)) } }
        h1 { (request.app_name) }
        (notice(&ui, NoticeKind::Important, Text::AccountAppPasswordOnce))
        dl {
            dt { (ui.t(Text::UsernameLabel)) }
            dd { code { (request.app_login.as_deref().unwrap_or(&request.username)) } }
            dt { (ui.t(Text::PasswordLabel)) }
            dd { code.key { (password) } }
        }
        @if request.matrix {
            p { (ui.t(Text::AccountAppMatrixSignIn)) }
        }
    };
    page(&ui, Text::AccountAppsHeading, false, main)
}

/// `GET /admin/app-access`.
pub async fn admin_show(_who: AdminSession, context: Context) -> Response {
    let found = context
        .state
        .db
        .read(|db| {
            Ok((
                onboarding::open_requests(db)?,
                failed_requests(db)?,
                onboarding::failed_removals(db)?,
                onboarding::offers(db)?,
                onboarding::lock_todos(db)?,
            ))
        })
        .await;
    let (open, failed, removals, offers, todos) = match found {
        Ok(found) => found,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let ui = Ui::current();
    let message = match context.query.get("notice") {
        Some("made") => Some((NoticeKind::Done, Text::AppAccessMadeNotice)),
        Some("turned_down") => Some((NoticeKind::Done, Text::AppAccessTurnedDownNotice)),
        Some("failed") => Some((NoticeKind::Important, Text::AppAccessFailedNotice)),
        Some("remove_failed") => Some((NoticeKind::Important, Text::AppAccessRemoveFailedNotice)),
        Some("removed") => Some((NoticeKind::Done, Text::AppAccessRemovedNotice)),
        Some("lock_by_hand") => Some((NoticeKind::Important, Text::AppAccessLockByHandNotice)),
        Some("lock_done") => Some((NoticeKind::Done, Text::AppAccessLockDoneNotice)),
        Some("access_ended") => Some((NoticeKind::Important, Text::AppAccessAccessEndedNotice)),
        _ => None,
    };
    let main = html! {
        (crate::web::ui::page_head(&ui, &ui.t(Text::AppAccessTitle), crate::web::ui::PageHead::lead(ui.t(Text::AppAccessIntro))))
        @if let Some((kind, text)) = message {
            (notice(&ui, kind, text))
        }
        @if offers.is_empty() {
            // What blocks the whole page: a notice, not a small grey hint (#234).
            p.notice.notice-important {
                strong.notice-label { (ui.t(Text::NoticeImportant)) }
                (' ')
                (crate::web::ui::linked(&ui, Text::AppAccessNoApps, crate::web::pages::common::ADMIN_CONNECTIONS))
            }
        } @else {
            p { (ui.t(Text::AppAccessAppsWord)) }
            ul {
                @for offer in &offers { li { strong { (offer.name) } } }
            }
        }
        (crate::web::ui::section(&ui, "requests", Text::AppAccessRequestsHeading, None, html! {
        @if open.is_empty() {
            // An empty state that says how requests come (#201).
            (crate::web::ui::empty_state(&ui, Text::AppAccessNoRequests, Text::AppAccessNoRequestsHow, None))
        }
        ul.messages {
            @for request in &open { (request_item(&ui, request, true)) }
        }
        }))
        @if !failed.is_empty() {
            (crate::web::ui::section(&ui, "failed", Text::AppAccessFailedHeading, Some(html! { (ui.t(Text::AppAccessFailedIntro)) }), html! {
            ul.messages {
                @for request in &failed { (request_item(&ui, request, false)) }
            }
            }))
        }
        @if !todos.is_empty() {
            (crate::web::ui::section(&ui, "lock", Text::AppAccessLockHeading, Some(html! { (ui.t(Text::AppAccessLockIntro)) }), html! {
            ul.messages {
                @for todo in &todos { (lock_item(&ui, todo)) }
            }
            }))
        }
        @if !removals.is_empty() {
            (crate::web::ui::section(&ui, "removals", Text::AppAccessRemovalsHeading, Some(html! { (ui.t(Text::AppAccessRemovalsIntro)) }), html! {
            ul.messages {
                @for account in &removals { (removal_item(&ui, account)) }
            }
            }))
        }
    };
    page(&ui, Text::AppAccessTitle, false, main)
}

fn failed_requests(db: &rusqlite::Connection) -> rusqlite::Result<Vec<Request>> {
    onboarding::requests_of_state(db, "failed")
}

fn request_item(ui: &Ui, request: &Request, open: bool) -> Markup {
    let when = Moment::in_zone(request.asked_at, &ui.time_zone);
    let label = onboarding::log_words(&request.username, &request.app_name);
    html! {
        li.message {
            p.message-about {
                strong { (request.username) } (' ') (ui.t(Text::AppAccessAsksFor)) (' ') strong { (request.app_name) }
                (' ') ("·") (' ') time datetime=(when.machine) { (when.shown) }
            }
            @if let Some(problem) = &request.problem {
                p.hint {
                    (ui.t(crate::widgets::Problem::from_stored(problem).text())) (' ')
                    (ui.t(Text::AppAccessProblemWord)) (' ') code { (problem) }
                }
            }
            div.message-actions {
                form method="post" action=(ADMIN_APP_ACCESS_DECIDE) {
                    (hidden_field("request", &request.id.to_string()))
                    (hidden_field("do", "make"))
                    (secondary_button(ui, Text::AppAccessMakeButton, Some((Text::ForName, &label))))
                }
                @if open {
                    form method="post" action=(ADMIN_APP_ACCESS_DECIDE) {
                        (hidden_field("request", &request.id.to_string()))
                        (hidden_field("do", "turn_down"))
                        (secondary_button(ui, Text::AppAccessTurnDownButton, Some((Text::ForName, &label))))
                    }
                }
            }
        }
    }
}

fn lock_item(ui: &Ui, todo: &MadeAccount) -> Markup {
    let label = onboarding::log_words(&todo.login, &todo.app_name);
    html! {
        li.message {
            p.message-about { strong { (todo.login) } (' ') ("·") (' ') (todo.app_name) }
            p.hint { (ui.t(Text::AppAccessLockWhy)) }
            form method="post" action=(ADMIN_APP_ACCESS_LOCK_DONE) {
                (hidden_field("account", &todo.id.to_string()))
                (secondary_button(ui, Text::AppAccessLockDoneButton, Some((Text::ForName, &label))))
            }
        }
    }
}

fn removal_item(ui: &Ui, account: &MadeAccount) -> Markup {
    let label = onboarding::log_words(&account.username, &account.app_name);
    html! {
        li.message {
            p.message-about { strong { (account.username) } (' ') ("·") (' ') (account.app_name) }
            @if let Some(problem) = &account.problem {
                p.hint {
                    (ui.t(crate::widgets::Problem::from_stored(problem).text())) (' ')
                    (ui.t(Text::AppAccessProblemWord)) (' ') code { (problem) }
                }
            }
            form method="post" action=(ADMIN_APP_ACCESS_RETRY) {
                (hidden_field("account", &account.id.to_string()))
                (secondary_button(ui, Text::AppAccessRetryButton, Some((Text::ForName, &label))))
            }
        }
    }
}

/// `POST /admin/app-access/decide`: makes the account (a new random
/// password, shown once to the member) or turns the request down. Two-step,
/// logged.
pub async fn decide(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Ok(id) = answer(&answers, "request").parse::<i64>() else {
        return redirect(ADMIN_APP_ACCESS);
    };
    let make = answer(&answers, "do") == "make";
    let found = context
        .state
        .db
        .read(move |db| onboarding::request(db, id))
        .await;
    let request = match found {
        Ok(Some(request)) if request.state == "open" || (make && request.state == "failed") => {
            request
        }
        Ok(_) => return redirect(ADMIN_APP_ACCESS),
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let admin = who.as_admin();
    // Nobody acts on a higher rank; claimed before the app is asked, so two
    // admins can't both make it; never a second account in the same app
    // (review, 2026-11-18).
    let (member, actor, connection) = (
        crate::auth::AccountId::new(request.account_id),
        admin.account_id(),
        request.connection_id,
    );
    // Their time is up: nothing is made for a locked account (#315). Said
    // before anything is claimed, so the request stays open.
    let at_check = now();
    match context
        .state
        .db
        .read(move |db| crate::auth::access_ended(db, member, at_check))
        .await
    {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok(true) => return redirect(&[ADMIN_APP_ACCESS, "?notice=access_ended"].concat()),
        Ok(false) => {}
    }
    let claimed = context
        .state
        .db
        .call(move |db| {
            let has = onboarding::accounts_of(db, member.get())?
                .iter()
                .any(|account| account.connection_id == connection);
            Ok(crate::auth::may_act_on(db, member, actor)? && !has && onboarding::claim(db, id)?)
        })
        .await;
    match claimed {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok(false) => return redirect(ADMIN_APP_ACCESS),
        Ok(true) => {}
    }
    let (from, at) = (context.from, now());
    let (state, sealed, problem, said) = if make {
        let Some(password) = onboarding::new_password() else {
            return server_error(crate::auth::AuthError::Interrupted);
        };
        let made = onboarding::make_account(
            &context.state.db,
            &context.state.auth.widget_sealer(),
            request.account_id,
            &request.username,
            &password,
            request.connection_id,
            at,
        )
        .await;
        match made {
            Err(error) => return server_error(error),
            Ok(Err(problem)) => ("failed", None, Some(problem), "failed"),
            Ok(Ok(false)) => ("made", None, None, "made"),
            Ok(Ok(true)) => {
                match context
                    .state
                    .auth
                    .git_sealer()
                    .seal(id, REQUEST_PASSWORD, &password)
                {
                    Ok(sealed) => ("made", Some(sealed), None, "made"),
                    Err(_) => return server_error(crate::auth::AuthError::Interrupted),
                }
            }
        }
    } else {
        ("turned_down", None, None, "turned_down")
    };
    let words = onboarding::log_words(&request.username, &request.app_name);
    let done = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            onboarding::decide(
                &transaction,
                id,
                state,
                sealed.as_deref(),
                problem.as_deref(),
                at,
            )?;
            record_admin_change(
                &transaction,
                at,
                &admin,
                Event::SettingChanged,
                onboarding::LOG_SUBJECT,
                Some((state, words.as_str())),
                from,
            )?;
            transaction.commit()?;
            Ok(())
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(()) => redirect(&[ADMIN_APP_ACCESS, "?notice=", said].concat()),
    }
}

/// `POST /admin/app-access/retry`: tries again to remove an account a
/// deleted member had in an app.
pub async fn retry(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Ok(id) = answer(&answers, "account").parse::<i64>() else {
        return redirect(ADMIN_APP_ACCESS);
    };
    let found = context
        .state
        .db
        .read(onboarding::failed_removals)
        .await
        .unwrap_or_default();
    let Some(account) = found.into_iter().find(|account| account.id == id) else {
        return redirect(ADMIN_APP_ACCESS);
    };
    let actor = Some(who.as_admin().account_id().get());
    match onboarding::remove_account(
        &context.state.db,
        &context.state.auth.widget_sealer(),
        &account,
        actor,
        context.from,
    )
    .await
    {
        Err(error) => server_error(error),
        Ok(onboarding::Removal::Removed) => {
            redirect(&[ADMIN_APP_ACCESS, "?notice=removed"].concat())
        }
        Ok(onboarding::Removal::ByHand) => {
            redirect(&[ADMIN_APP_ACCESS, "?notice=lock_by_hand"].concat())
        }
        Ok(onboarding::Removal::Failed) => {
            redirect(&[ADMIN_APP_ACCESS, "?notice=remove_failed"].concat())
        }
    }
}

/// `POST /admin/app-access/lock-done`: an admin says they locked a kept
/// account in the app. Only admins can; the to-do goes and the log names
/// who pressed Done.
pub async fn lock_done(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Ok(id) = answer(&answers, "account").parse::<i64>() else {
        return redirect(ADMIN_APP_ACCESS);
    };
    let (actor, from, at) = (who.as_admin().account_id().get(), context.from, now());
    match context
        .state
        .db
        .call(move |db| onboarding::lock_done(db, id, at, Some(actor), from))
        .await
    {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(true) => redirect(&[ADMIN_APP_ACCESS, "?notice=lock_done"].concat()),
        Ok(false) => redirect(ADMIN_APP_ACCESS),
    }
}

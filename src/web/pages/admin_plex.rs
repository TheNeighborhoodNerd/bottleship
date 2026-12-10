//! The Plex section of Sign-in options (roadmap step 18, f52 and f55; its
//! own page until 2026-11-20): connect an admin's Plex account, choose the
//! server, check it, import the people it is shared with, or disconnect.
//!
//! Any admin can see the page, but every change needs an admin signed in
//! with two-factor (as for Jellyfin, J4): whoever controls this controls who
//! can sign in, and the connected account's token can list every friend.
//! The token is sealed on the server and never shown.

use crate::web::confirm::Confirmed;
use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{Event, ImportReport, TwoStepAdminSession};
use crate::plex::{self, Chosen, PlexError, PlexServer, PlexUser, Purpose};
use crate::web::pages::common::{
    ADMIN_LOGINS, ADMIN_PLEX_BACK, ADMIN_PLEX_CHECK, ADMIN_PLEX_CONNECT, ADMIN_PLEX_FORGET,
    ADMIN_PLEX_IMPORT, ADMIN_PLEX_SERVER, ADMIN_USERS, answer, is_owner, owner_only, redirect,
    server_error, with_cookie,
};
use crate::web::pages::plex_login::{go_to_plex, waiting_page};
use crate::web::plex_cookie::clear_cookie;
use crate::web::text::Text;
use crate::web::ui::{
    Brand, NoticeKind, Ui, brand_button, hidden_field, labelled_value, notice, submit_button,
};
use crate::web::{Context, Posted, now};

/// What the Plex section shows after one of its forms.
#[derive(Default)]
pub(crate) struct Shown<'a> {
    pub message: Option<(NoticeKind, Text)>,
    pub checked: Option<Result<(PlexUser, Chosen), PlexError>>,
    pub report: Option<&'a ImportReport>,
}

/// Notices for this section on the Sign-in options page (`?notice=plex_…`).
pub(crate) fn message(word: &str) -> Option<(NoticeKind, Text)> {
    match word {
        "plex_connected" => Some((NoticeKind::Done, Text::PlexConnectedNotice)),
        "plex_server_saved" => Some((NoticeKind::Done, Text::PlexServerSavedNotice)),
        "plex_server_refused" => Some((NoticeKind::Important, Text::PlexServerRefusedNotice)),
        "plex_forgotten" => Some((NoticeKind::Done, Text::PlexForgottenNotice)),
        "plex_expired" => Some((NoticeKind::Important, Text::PlexExpiredNotice)),
        "plex_unreachable" => Some((NoticeKind::Important, Text::PlexUnreachable)),
        _ => None,
    }
}

/// The Plex section of Sign-in options.
pub(crate) async fn section(
    context: &Context,
    shown: Shown<'_>,
) -> Result<Markup, crate::auth::AuthError> {
    let Shown {
        message,
        checked,
        report,
    } = shown;
    let plex = &context.state.plex;
    let status = match plex.status().await {
        Ok(status) => status,
        Err(error) => {
            plex::log_failure(&error);
            return Err(crate::auth::AuthError::Interrupted);
        }
    };
    // The servers to choose from come from plex.tv, so they can fail
    // without the rest of the page failing.
    let servers: Option<Result<Vec<PlexServer>, PlexError>> = if status.has_token {
        Some(plex.owned_servers().await)
    } else {
        None
    };
    let ui = Ui::current();
    Ok(html! {
        h2 #plex { (ui.t(Text::PlexTitle)) }
        @if let Some((kind, text)) = message {
            (notice(&ui, kind, text))
        }
        p { (ui.t(Text::PlexIntro)) }
        @match checked {
            Some(Ok((user, server))) => {
                (notice(&ui, NoticeKind::Done, Text::PlexCheckedNotice))
                (labelled_value(&ui, Text::PlexAccountLabel, &user.username))
                (labelled_value(&ui, Text::PlexServerNameLabel, &server.name))
            }
            Some(Err(error)) => {
                (notice(&ui, NoticeKind::Important, Text::PlexCheckFailedNotice))
                (crate::web::ui::server_answer(&ui, &error.to_string()))
            }
            None => {}
        }
        @if let Some(report) = report {
            (report_section(&ui, report))
        }
        h3 { (ui.t(Text::PlexConnectHeading)) }
        @if status.has_token {
            p { (ui.t(Text::PlexConnectedAs)) }
        } @else {
            (notice(&ui, NoticeKind::Important, Text::PlexNotConnectedNotice))
        }
        p { (ui.t(Text::PlexConnectIntro)) }
        p { (ui.t(Text::PlexWaitingWarning)) }
        form method="post" action=(ADMIN_PLEX_CONNECT) {
            (submit_button(&ui, if status.has_token {
                Text::PlexReconnectButton
            } else {
                Text::PlexConnectButton
            }))
        }
        @if let Some(servers) = &servers {
            h3 { (ui.t(Text::PlexServerHeading)) }
            @if let Some(chosen) = &status.server {
                (labelled_value(&ui, Text::PlexServerChosenLabel, &chosen.name))
            }
            @match servers {
                Ok(list) if list.is_empty() => {
                    (notice(&ui, NoticeKind::Important, Text::PlexNoServers))
                }
                Ok(list) => {
                    p { (ui.t(Text::PlexServerIntro)) }
                    @for server in list {
                        (server_form(&ui, server))
                    }
                }
                Err(error) => {
                    (notice(&ui, NoticeKind::Important, Text::PlexCheckFailedNotice))
                    (crate::web::ui::server_answer(&ui, &error.to_string()))
                }
            }
        }
        @if status.has_token && status.server.is_some() {
            h3 { (ui.t(Text::PlexCheckHeading)) }
            form method="post" action=(ADMIN_PLEX_CHECK) {
                (submit_button(&ui, Text::PlexCheckButton))
            }
            h3 { (ui.t(Text::PlexImportHeading)) }
            p { (ui.t(Text::PlexImportIntro)) }
            form method="post" action=(ADMIN_PLEX_IMPORT) {
                (brand_button(&ui, Brand::Plex, Text::PlexImportButton))
            }
        }
        @if status.has_token {
            h3 { (ui.t(Text::PlexForgetHeading)) }
            p { (ui.t(Text::PlexForgetIntro)) }
            form method="post" action=(ADMIN_PLEX_FORGET) {
                (submit_button(&ui, Text::PlexForgetButton))
            }
        }
    })
}

/// The Sign-in options page with this section's outcome on it.
async fn render(
    context: &Context,
    message: Option<(NoticeKind, Text)>,
    checked: Option<Result<(PlexUser, Chosen), PlexError>>,
    report: Option<&ImportReport>,
) -> Response {
    let shown = Shown {
        message,
        checked,
        report,
    };
    super::admin_logins::render_page(
        context,
        super::admin_logins::Parts {
            plex: shown,
            ..Default::default()
        },
    )
    .await
}

fn server_form(ui: &Ui, server: &PlexServer) -> Markup {
    html! {
        form method="post" action=(ADMIN_PLEX_SERVER) {
            (hidden_field("server", &server.id))
            (labelled_value(ui, Text::PlexServerNameLabel, &server.name))
            (submit_button(ui, Text::PlexUseServerButton))
        }
    }
}

fn names(ui: &Ui, label: Text, list: &[String]) -> Markup {
    html! {
        @if !list.is_empty() {
            h3 { (ui.t(label)) }
            ul {
                @for name in list {
                    li { (name) }
                }
            }
        }
    }
}

fn report_section(ui: &Ui, report: &ImportReport) -> Markup {
    html! {
        h3 #import-heading { (ui.t(Text::PlexReportHeading)) }
        (labelled_value(ui, Text::PlexReportAdded, &report.added.len().to_string()))
        (labelled_value(ui, Text::PlexReportAlready, &report.already.to_string()))
        (names(ui, Text::PlexReportAddedList, &report.added))
        (names(ui, Text::PlexReportNameTaken, &report.name_taken))
        (names(ui, Text::PlexReportBadName, &report.bad_name))
        (names(ui, Text::PlexReportGone, &report.gone))
        p { a href=(ADMIN_USERS) { (ui.t(Text::AdminUsersLink)) } }
    }
}

/// `POST /admin/plex/connect`: the admin signs in with their own Plex
/// account on Plex's page.
pub async fn connect(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_LOGINS);
    }
    let context = posted.context;
    match context
        .state
        .auth
        .count_plex_start(context.from, now())
        .await
    {
        Err(error) => return server_error(error),
        Ok(Some(_)) => return redirect("/admin/logins?notice=plex_unreachable#plex"),
        Ok(None) => {}
    }
    let account = who.as_admin().account_id().get();
    let started = match context
        .state
        .plex
        .start_pin(Purpose::Connect, Some(account), now())
        .await
    {
        Ok(started) => started,
        Err(error) => {
            plex::log_failure(&error);
            return redirect("/admin/logins?notice=plex_unreachable#plex");
        }
    };
    go_to_plex(&context, &started, ADMIN_PLEX_BACK)
        .unwrap_or_else(|| redirect("/admin/logins?notice=plex_unreachable#plex"))
}

/// `GET /admin/plex/back`: the browser is back from Plex's page, or the
/// waiting page is checking again. Another admin's browser, or another
/// browser, can't finish this PIN.
pub async fn back(who: TwoStepAdminSession, context: Context) -> Response {
    if !is_owner(&context, who.account_id()).await {
        return owner_only(ADMIN_LOGINS);
    }
    let scheme = context.scheme;
    let plex = &context.state.plex;
    let Some(browser) = context.plex_cookie.clone() else {
        return redirect("/admin/logins?notice=plex_expired#plex");
    };
    let expired = || {
        with_cookie(
            redirect("/admin/logins?notice=plex_expired#plex"),
            &clear_cookie(scheme),
        )
    };
    let waiting = match plex.waiting(&browser, Purpose::Connect, now()).await {
        Ok(Some(waiting)) if waiting.account_id == Some(who.as_admin().account_id().get()) => {
            waiting
        }
        Ok(_) => return expired(),
        Err(error) => {
            plex::log_failure(&error);
            return server_error(crate::auth::AuthError::Interrupted);
        }
    };
    let token = match plex.approved_token(&waiting).await {
        Ok(Some(token)) => token,
        Ok(None) => {
            return waiting_page(&context, &waiting.code, ADMIN_PLEX_BACK, ADMIN_PLEX_CONNECT)
                .await;
        }
        Err(error) => {
            plex::log_failure(&error);
            return with_cookie(
                redirect("/admin/logins?notice=plex_unreachable#plex"),
                &clear_cookie(scheme),
            );
        }
    };
    // Used up whatever comes next; only the request that used it up goes on
    // (#134).
    match plex.drop_pin(&browser).await {
        Ok(true) => {}
        Ok(false) => return expired(),
        Err(error) => {
            plex::log_failure(&error);
            return server_error(crate::auth::AuthError::Interrupted);
        }
    }
    let saved = async {
        // A token plex.tv doesn't accept is never kept.
        plex.who(&token).await?;
        plex.save_owner_token(&token).await
    }
    .await;
    match saved {
        Ok(()) => {
            log(
                &context,
                &who,
                Event::PlexSettingsChanged,
                Some("connected".into()),
            )
            .await;
            with_cookie(
                redirect("/admin/logins?notice=plex_connected#plex"),
                &clear_cookie(scheme),
            )
        }
        Err(error) => {
            plex::log_failure(&error);
            with_cookie(
                redirect("/admin/logins?notice=plex_unreachable#plex"),
                &clear_cookie(scheme),
            )
        }
    }
}

/// `POST /admin/plex/server`: the server people must be shared with. Its
/// id is only compared with the connected account's own list from plex.tv.
pub async fn choose_server(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_LOGINS);
    }
    let Posted { context, answers } = posted;
    match context
        .state
        .plex
        .choose_server(answer(&answers, "server"))
        .await
    {
        Ok(chosen) => {
            log(
                &context,
                &who,
                Event::PlexSettingsChanged,
                Some(chosen.name),
            )
            .await;
            redirect("/admin/logins?notice=plex_server_saved#plex")
        }
        Err(PlexError::NoSuchServer | PlexError::NotConnected) => {
            redirect("/admin/logins?notice=plex_server_refused#plex")
        }
        Err(error) => {
            plex::log_failure(&error);
            redirect("/admin/logins?notice=plex_unreachable#plex")
        }
    }
}

/// `POST /admin/plex/check`.
pub async fn check(who: TwoStepAdminSession, posted: Posted) -> Response {
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_LOGINS);
    }
    let context = posted.context;
    let checked = context.state.plex.check().await;
    if let Err(error) = &checked {
        plex::log_failure(error);
    }
    render(&context, None, Some(checked), None).await
}

/// `POST /admin/plex/import` (f55).
pub async fn import(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_LOGINS);
    }
    let context = posted.context;
    let people = match context.state.plex.shared_people().await {
        Ok(people) => people,
        Err(error) => {
            plex::log_failure(&error);
            return render(&context, None, Some(Err(error)), None).await;
        }
    };
    match context
        .state
        .auth
        .import_plex(&who.as_admin(), &people, context.from, now())
        .await
    {
        Ok(report) => render(&context, None, None, Some(&report)).await,
        Err(error) => server_error(error),
    }
}

/// `POST /admin/plex/forget`.
pub async fn forget(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_LOGINS);
    }
    let context = posted.context;
    if let Err(error) = context.state.plex.forget().await {
        plex::log_failure(&error);
        return server_error(crate::auth::AuthError::Interrupted);
    }
    log(&context, &who, Event::PlexForgotten, None).await;
    redirect("/admin/logins?notice=plex_forgotten#plex")
}

async fn log(context: &Context, who: &TwoStepAdminSession, event: Event, after: Option<String>) {
    if let Err(error) = context
        .state
        .auth
        .log_admin_change(&who.as_admin(), event, after, context.from, now())
        .await
    {
        crate::mail::log_not_logged(&error);
    }
}

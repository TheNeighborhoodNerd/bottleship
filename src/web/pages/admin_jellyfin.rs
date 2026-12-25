//! The Jellyfin section of Sign-in options (roadmap step 17, f53 and f54;
//! its own page until 2026-11-20): connect Jellyfin, check it, import its
//! users, or disconnect it.
//!
//! Any admin can see the page, but every change needs an admin signed in
//! with two-factor (J4): whoever controls this controls who can sign in.

use crate::web::confirm::Confirmed;
use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{Event, ImportReport, TwoStepAdminSession};
use crate::jellyfin::{self, JellyfinError};
use crate::web::pages::common::{
    ADMIN_IMPORT_PEOPLE, ADMIN_JELLYFIN, ADMIN_JELLYFIN_CHECK, ADMIN_JELLYFIN_FORGET,
    ADMIN_JELLYFIN_IMPORT, ADMIN_LOGINS, ADMIN_USERS, answer, is_owner, owner_only, problem_for,
    redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{
    Brand, InputKind, NoticeKind, Problem, TextField, Ui, brand_button, danger_button,
    labelled_value, notice, secondary_button, submit_button, text_field,
};
use crate::web::{Context, Posted, now};

/// Where this section is on Sign-in options.
const JELLYFIN_PLACE: &str = "/admin/logins#jellyfin";

/// What the Jellyfin section shows after one of its forms.
#[derive(Default)]
pub(crate) struct Shown<'a> {
    pub message: Option<(NoticeKind, Text)>,
    pub checked: Option<Result<jellyfin::ServerInfo, JellyfinError>>,
    pub problems: &'a [Problem],
}

/// Notices for this section on the Sign-in options page (`?notice=jellyfin_…`).
pub(crate) fn message(word: &str) -> Option<(NoticeKind, Text)> {
    match word {
        "jellyfin_saved" => Some((NoticeKind::Done, Text::JellyfinSavedNotice)),
        "jellyfin_forgotten" => Some((NoticeKind::Done, Text::JellyfinForgottenNotice)),
        _ => None,
    }
}

/// The Jellyfin section of Sign-in options.
pub(crate) async fn section(
    context: &Context,
    shown: Shown<'_>,
) -> Result<Markup, crate::auth::AuthError> {
    let Shown {
        message,
        checked,
        problems,
    } = shown;
    let jellyfin = &context.state.jellyfin;
    let (address, has_key) = match (jellyfin.saved_address().await, jellyfin.connection().await) {
        (Ok(address), Ok(connection)) => {
            (address, connection.is_some_and(|(_, key)| key.is_some()))
        }
        (Err(error), _) | (_, Err(error)) => {
            jellyfin::log_failure(&error);
            return Err(crate::auth::AuthError::Interrupted);
        }
    };
    let ui = Ui::current();
    Ok(html! {
        (crate::web::ui::section(&ui, "jellyfin", Text::JellyfinTitle, None, html! {
        @if let Some((kind, text)) = message {
            (notice(&ui, kind, text))
        }
        p { (ui.t(Text::JellyfinIntro)) }
        @match checked {
            Some(Ok(info)) => {
                (notice(&ui, NoticeKind::Done, Text::JellyfinCheckedNotice))
                (labelled_value(&ui, Text::JellyfinServerLabel, &info.name))
                (labelled_value(&ui, Text::JellyfinVersionLabel, &info.version))
            }
            Some(Err(error)) => {
                (notice(&ui, NoticeKind::Important, Text::JellyfinCheckFailedNotice))
                (crate::web::ui::server_answer(&ui, &error.to_string()))
            }
            None => {}
        }
        form method="post" action=(ADMIN_JELLYFIN) novalidate {
            (text_field(&ui, &TextField {
                name: "address",
                label: Text::JellyfinAddressLabel,
                hint: Some(Text::JellyfinAddressHint),
                value: address.as_deref().unwrap_or(""),
                problem: problem_for(problems, "address"),
                autocomplete: "off",
                input: InputKind::Username,
            }))
            (text_field(&ui, &TextField {
                name: "api_key",
                label: Text::JellyfinKeyLabel,
                hint: Some(if has_key { Text::JellyfinKeyKeptHint } else { Text::JellyfinKeyHint }),
                value: "",
                problem: problem_for(problems, "api_key"),
                autocomplete: "off",
                input: InputKind::secret(has_key),
            }))
            (submit_button(&ui, Text::JellyfinSaveButton))
        }
        @if address.is_some() {
            h3 { (ui.t(Text::JellyfinCheckHeading)) }
            form method="post" action=(ADMIN_JELLYFIN_CHECK) {
                (secondary_button(&ui, Text::JellyfinCheckButton, None))
            }
            h3 { (ui.t(Text::JellyfinImportHeading)) }
            p { (ui.t(Text::JellyfinImportIntro)) }
            form method="post" action=(ADMIN_JELLYFIN_IMPORT) data-busy=(ui.t(Text::ImportPeopleAskingJellyfin)) {
                (brand_button(&ui, Brand::Jellyfin, Text::JellyfinImportButton))
            }
            h3 { (ui.t(Text::JellyfinForgetHeading)) }
            p { (ui.t(Text::JellyfinForgetIntro)) }
            form method="post" action=(ADMIN_JELLYFIN_FORGET) {
                (danger_button(&ui, Text::JellyfinForgetButton))
            }
        }
        }))
    })
}

/// The Sign-in options page with this section's outcome on it.
async fn render(
    context: &Context,
    message: Option<(NoticeKind, Text)>,
    checked: Option<Result<jellyfin::ServerInfo, JellyfinError>>,
    problems: &[Problem],
) -> Response {
    let shown = Shown {
        message,
        checked,
        problems,
    };
    super::admin_logins::render_page(
        context,
        super::admin_logins::Parts {
            jellyfin: shown,
            ..Default::default()
        },
    )
    .await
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

pub(super) fn report_section(ui: &Ui, report: &ImportReport) -> Markup {
    html! {
        h3 #import-heading { (ui.t(Text::JellyfinReportHeading)) }
        (labelled_value(ui, Text::JellyfinReportAdded, &report.added.len().to_string()))
        (labelled_value(ui, Text::JellyfinReportAlready, &report.already.to_string()))
        (names(ui, Text::JellyfinReportAddedList, &report.added))
        (names(ui, Text::JellyfinReportNameTaken, &report.name_taken))
        (names(ui, Text::JellyfinReportDisabled, &report.disabled))
        (names(ui, Text::JellyfinReportBadName, &report.bad_name))
        (names(ui, Text::JellyfinReportGone, &report.gone))
        p { a href=(ADMIN_USERS) { (ui.t(Text::AdminUsersLink)) } }
    }
}

/// `POST /admin/jellyfin`: save the address (and API key, if typed).
pub async fn save(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_LOGINS);
    }
    let Posted { context, answers } = posted;
    let address = answer(&answers, "address").trim().to_string();
    let key = Some(answer(&answers, "api_key").to_string()).filter(|key| !key.trim().is_empty());
    let before = context
        .state
        .jellyfin
        .saved_address()
        .await
        .unwrap_or_default();
    let new_key = key.is_some();
    match context.state.jellyfin.save(&address, key).await {
        Ok(()) => {
            // Typed once (0.0.7): Apps and the dashboards get it too.
            if let Err(error) = context
                .state
                .connections()
                .keep_sign_in(
                    &who,
                    &context.state.jellyfin,
                    before.as_deref(),
                    new_key,
                    context.from,
                    now(),
                )
                .await
            {
                // Sign-in is saved by now, so it is still logged below.
                crate::web::log_problem(&error);
            }
            log(
                &context,
                &who,
                Event::JellyfinSettingsChanged,
                Some(address),
            )
            .await;
            redirect("/admin/logins?notice=jellyfin_saved#jellyfin")
        }
        Err(JellyfinError::BadAddress) => {
            let problems = [Problem {
                field: "address",
                text: Text::JellyfinAddressProblem,
            }];
            render(&context, None, None, &problems).await
        }
        Err(error) => {
            jellyfin::log_failure(&error);
            server_error(crate::auth::AuthError::Interrupted)
        }
    }
}

/// `POST /admin/jellyfin/check`.
pub async fn check(who: TwoStepAdminSession, posted: Posted) -> Response {
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_LOGINS);
    }
    let context = posted.context;
    let checked = match context.state.jellyfin.connection().await {
        Ok(Some((address, _))) => jellyfin::check(&address).await,
        Ok(None) => return redirect(JELLYFIN_PLACE),
        Err(error) => Err(error),
    };
    render(&context, None, Some(checked), &[]).await
}

/// `POST /admin/jellyfin/import`: works out what it would do and asks first (see
/// `admin_import_people`) (f54).
pub async fn import(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_LOGINS);
    }
    let context = posted.context;
    let users = match context.state.jellyfin.connection().await {
        Ok(Some((address, Some(key)))) => jellyfin::users(&address, &key).await,
        Ok(Some((_, None))) => Err(JellyfinError::NoKey),
        Ok(None) => return redirect(JELLYFIN_PLACE),
        Err(error) => Err(error),
    };
    let users = match users {
        Ok(users) => users,
        Err(error) => return render(&context, None, Some(Err(error)), &[]).await,
    };
    match context
        .state
        .auth
        .plan_jellyfin_import(&who.as_admin(), &users, now())
        .await
    {
        Ok(()) => redirect(ADMIN_IMPORT_PEOPLE),
        Err(error) => server_error(error),
    }
}

/// `POST /admin/jellyfin/forget`.
pub async fn forget(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_LOGINS);
    }
    let context = posted.context;
    if let Err(error) = context.state.jellyfin.forget().await {
        jellyfin::log_failure(&error);
        return server_error(crate::auth::AuthError::Interrupted);
    }
    log(&context, &who, Event::JellyfinForgotten, None).await;
    redirect("/admin/logins?notice=jellyfin_forgotten#jellyfin")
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

//! `POST /account/view`: the light/dark switch, the fold button (step 24), the
//! top-bar switch (pages and subdomains in the top bar, 0.0.4) and the bell's
//! sound switch (#587).
//!
//! Anyone may send it. Someone signed in has the choice saved on their
//! account; everyone (signed in or not) gets a small cookie holding only
//! `light` or `dark`, so a visitor's choice sticks too. Plain form posts work
//! with no JavaScript; `static/shell.js` just sends the same form in the
//! background.

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

use crate::auth::ViewMode;
use crate::web::Posted;
use crate::web::pages::common::{HOME, answer, next_page, redirect, server_error, with_cookie};
use crate::web::shell::{mode_cookie, section_cookie};
use crate::web::text::Text;
use crate::web::ui::Ui;

/// Where the form is sent.
pub const ACCOUNT_VIEW: &str = "/account/view";

fn refused(ui: &Ui) -> Response {
    (
        StatusCode::BAD_REQUEST,
        ui.t(Text::ShellChoiceRefused).into_owned(),
    )
        .into_response()
}

pub async fn save(posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let mode = match answers.get("mode") {
        None => None,
        Some(word) => match ViewMode::from_word(word) {
            Some(mode) => Some(mode),
            None => return refused(&Ui::current()),
        },
    };
    let folded = match answers.get("fold") {
        None => None,
        Some("1") => Some(true),
        Some("0") => Some(false),
        Some(_) => return refused(&Ui::current()),
    };
    let top_tabs = match answers.get("top") {
        None => None,
        Some("1") => Some(true),
        Some("0") => Some(false),
        Some(_) => return refused(&Ui::current()),
    };
    let sound = match answers.get("sound") {
        None => None,
        Some("1") => Some(true),
        Some("0") => Some(false),
        Some(_) => return refused(&Ui::current()),
    };
    // The Containers menu's fold is the browser's own (a cookie).
    let section_folded = match answers.get("ctfold") {
        None => None,
        Some("1") => Some(true),
        Some("0") => Some(false),
        Some(_) => return refused(&Ui::current()),
    };
    // How the Logs screen shows its lines is the browser's own, too (a cookie).
    let logs_view = answers
        .get("lrview")
        .map(crate::web::logs_view::LogsView::from_cookie);
    if mode.is_none()
        && folded.is_none()
        && top_tabs.is_none()
        && sound.is_none()
        && section_folded.is_none()
        && logs_view.is_none()
    {
        return refused(&Ui::current());
    }
    if let Some(session) = &context.session
        && let Err(error) = context
            .state
            .auth
            .set_view_prefs(session.account_id(), mode, folded, top_tabs)
            .await
    {
        return server_error(error);
    }
    if let (Some(session), Some(on)) = (&context.session, sound)
        && let Err(error) = context
            .state
            .auth
            .set_alert_sound(session.account_id(), on)
            .await
    {
        return server_error(error);
    }
    let back = next_page(answer(&answers, "back")).unwrap_or_else(|| HOME.to_string());
    let response = redirect(&back);
    let exposure = match context.state.auth.exposure().await {
        Err(error) => return server_error(error),
        Ok(exposure) => exposure,
    };
    let response = match mode {
        Some(mode) => with_cookie(response, &mode_cookie(exposure, mode)),
        None => response,
    };
    let response = match section_folded {
        Some(folded) => with_cookie(response, &section_cookie(exposure, folded)),
        None => response,
    };
    match logs_view {
        Some(view) => with_cookie(response, &crate::web::logs_view::cookie(exposure, view)),
        None => response,
    }
}

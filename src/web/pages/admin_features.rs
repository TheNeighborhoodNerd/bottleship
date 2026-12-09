//! Settings, Optional features (#301): four switches for extras that are off
//! until needed. Two-factor admins only; one form; one activity log line.

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{Event, TwoStepAdminSession, record_admin_change};
use crate::features::{self, Features};
use crate::web::pages::common::{ADMIN_FEATURES, redirect, server_error};
use crate::web::text::Text;
use crate::web::ui::{
    CheckboxField, NoticeKind, Ui, checkbox_field, notice, page, page_head, submit_button,
};
use crate::web::{Context, Posted, now};

/// What a switched-off admin page says, with a link to the switches. For an
/// admin; anyone else gets the plain "not found" the admin routes give.
pub fn switched_off() -> Response {
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::FeaturesOffTitle)) }
        p { (crate::web::ui::linked(&ui, Text::FeaturesOffBody, ADMIN_FEATURES)) }
    };
    page(&ui, Text::FeaturesOffTitle, false, main)
}

/// For an admin page of an optional feature: `Some(answer)` when the
/// feature is switched off (the short "switched off" page), or when the
/// switches can't be read; `None` to go on.
pub async fn off(context: &Context, pick: fn(&Features) -> bool) -> Option<Response> {
    match Features::load(&context.state.db).await {
        Err(error) => Some(server_error(crate::auth::AuthError::Db(error))),
        Ok(on) if pick(&on) => None,
        Ok(_) => Some(switched_off()),
    }
}

fn boxes(ui: &Ui, on: &Features) -> Markup {
    let rows = [
        (
            "security",
            Text::FeaturesSecurityLabel,
            Text::FeaturesSecurityHint,
            on.security,
        ),
        (
            "metrics",
            Text::FeaturesMetricsLabel,
            Text::FeaturesMetricsHint,
            on.metrics,
        ),
        ("git", Text::FeaturesGitLabel, Text::FeaturesGitHint, on.git),
        (
            "contact",
            Text::FeaturesContactLabel,
            Text::FeaturesContactHint,
            on.contact,
        ),
    ];
    html! {
        fieldset {
            legend { (ui.t(Text::FeaturesLegend)) }
            @for (name, label, hint, checked) in rows {
                (checkbox_field(ui, &CheckboxField { name, label, hint: Some(hint), checked }))
            }
        }
    }
}

/// `GET /admin/features`.
pub async fn show(_who: TwoStepAdminSession, context: Context) -> Response {
    let on = match Features::load(&context.state.db).await {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok(on) => on,
    };
    let ui = Ui::current();
    let saved = context.query.get("notice") == Some("saved");
    let main = html! {
        (page_head(&ui, &ui.t(Text::FeaturesTitle), crate::web::ui::PageHead::lead(ui.t(Text::FeaturesIntro))))
        @if saved {
            (notice(&ui, NoticeKind::Done, Text::FeaturesSaved))
        }
        form method="post" action=(ADMIN_FEATURES) novalidate {
            (boxes(&ui, &on))
            (submit_button(&ui, Text::FeaturesSave))
        }
    };
    page(&ui, Text::FeaturesTitle, false, main)
}

/// `POST /admin/features`: saves the four switches in one go and logs one
/// line. A Co-Admin's change tells the Admin.
pub async fn save(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let chosen = Features {
        security: answers.get("security") == Some("1"),
        metrics: answers.get("metrics") == Some("1"),
        git: answers.get("git") == Some("1"),
        contact: answers.get("contact") == Some("1"),
    };
    let (from, at) = (context.from, now());
    let admin = who.as_admin();
    let done = context
        .state
        .db
        .call(move |db| {
            let db = db.transaction()?;
            let before = Features::read(&db)?;
            if before != chosen {
                chosen.write(&db)?;
                record_admin_change(
                    &db,
                    at,
                    &admin,
                    Event::SettingChanged,
                    features::LOG_SUBJECT,
                    Some((&features::log_words(&before), &features::log_words(&chosen))),
                    from,
                )?;
                crate::auth::tell_admin(&db, admin.account_id(), at, features::co_admin_words)?;
            }
            db.commit()
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(()) => redirect(&[ADMIN_FEATURES, "?notice=saved"].concat()),
    }
}

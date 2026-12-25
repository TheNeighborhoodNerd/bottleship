//! Settings, Optional features (#301): four switches for extras that are off
//! until needed. Two-factor admins only; one form; one activity log line.

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{Event, TwoStepAdminSession, record_admin_change};
use crate::features::{self, Features};
use crate::web::pages::common::{ADMIN_SETTINGS, redirect, server_error};
use crate::web::text::Text;
use crate::web::ui::{PageHead, Ui, hidden_field, page, page_head, submit_button, two_factor_gate};
use crate::web::{Context, Posted, now};

/// What a switched-off admin page says, with a link to the switches. For an
/// admin; anyone else gets the plain "not found" the admin routes give.
pub fn switched_off() -> Response {
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::FeaturesOffTitle)) }
        p { (crate::web::ui::linked(&ui, Text::FeaturesOffBody, &[ADMIN_SETTINGS, "#extras"].concat())) }
    };
    page(&ui, Text::FeaturesOffTitle, false, main)
}

/// What the Visitors, Map and funnels pages say while visit counts are off,
/// with the switch right there.
pub fn visits_off(context: &Context, part: crate::web::pages::activity_tabs::Part) -> Response {
    visits_off_with(context, part, html! {})
}

/// [`visits_off`] with `more` under the parts of Activity: the Map's own
/// tabs, so its other views stay in reach.
pub fn visits_off_with(
    context: &Context,
    part: crate::web::pages::activity_tabs::Part,
    more: Markup,
) -> Response {
    let ui = Ui::current();
    let can_change = matches!(context.session, Some(crate::auth::Session::TwoStepAdmin(_)));
    let main = html! {
        (page_head(&ui, &ui.t(Text::AdminVisitsLink), PageHead::lead(ui.t(Text::VisitsOffNote))))
        (crate::web::pages::activity_tabs::strip(&ui, part))
        (more)
        @if can_change {
            // General's form, with this one switch on it.
            form method="post" action=(ADMIN_SETTINGS) {
                (hidden_field("shown", "visits"))
                (hidden_field("visits", "on"))
                (hidden_field("back", "visits"))
                (submit_button(&ui, Text::VisitsTurnOn))
            }
        } @else {
            (two_factor_gate(&ui, Text::GeneralExtrasLocked))
        }
    };
    page(&ui, Text::AdminVisitsLink, false, main)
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

/// `GET /admin/features`: the switches moved to General (#524 task 3).
pub async fn show(_who: TwoStepAdminSession, _context: Context) -> Response {
    redirect(&[ADMIN_SETTINGS, "#extras"].concat())
}

fn is_on(answer: Option<&str>) -> bool {
    matches!(answer, Some("1" | "on"))
}

/// `POST /admin/features`: saves the four switches in one go and logs one
/// line. A Co-Admin's change tells the Admin.
pub async fn save(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let chosen = Features {
        security: is_on(answers.get("security")),
        metrics: is_on(answers.get("metrics")),
        git: is_on(answers.get("git")),
        contact: is_on(answers.get("contact")),
        visits: is_on(answers.get("visits")),
    };
    match store(&context, &who, chosen).await {
        Err(error) => server_error(error),
        Ok(()) => redirect(&[ADMIN_SETTINGS, "?notice=saved#extras"].concat()),
    }
}

/// Keeps the switches and logs one line, if any changed. General's one Save
/// uses this too.
pub(crate) async fn store(
    context: &Context,
    who: &TwoStepAdminSession,
    chosen: Features,
) -> Result<(), crate::auth::AuthError> {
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
    // The counter follows the switch at once, with no restart.
    if done.is_ok() {
        context.state.visits.set_on(chosen.visits);
    }
    done.map_err(crate::auth::AuthError::Db)
}

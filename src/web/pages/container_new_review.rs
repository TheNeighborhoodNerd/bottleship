//! The "more power" review before a container is made (C5 Task 4):
//! what the settings would let it do on the machine, and the button that
//! sends the same form again with `sure=yes` (only where the machine
//! allows it). And Recreate, which makes a container again from its own
//! settings.

use axum::response::Response;
use maud::html;

use super::container_new::{load, log};
use crate::auth::TwoStepAdminSession;
use crate::machines::{self, bulk, words};
use crate::web::Posted;
use crate::web::confirm::Confirmed;
use crate::web::pages::common::{
    ADMIN_MACHINES, ADMIN_MACHINES_CONTAINER_NEW, MACHINES_BULK, answer, redirect,
};
use crate::web::pages::container_form::Fields;
use crate::web::pages::container_page::container_address;
use crate::web::ui::{Ui, hidden_field, page_titled};

/// `machine`'s id, the form's `mode` and `from`, `back` to the form.
pub(super) struct Asked<'a> {
    pub machine: &'a str,
    pub mode: &'a str,
    pub from: Option<&'a str>,
    pub back: &'a str,
}

pub(super) fn page(
    asked: &Asked<'_>,
    form: &Fields,
    was: Option<&Fields>,
    power: &[String],
    allowed: bool,
) -> Response {
    let ui = Ui::current();
    let title = words::FORM_POWER_TITLE;
    let main = html! {
        h1 { (title) }
        p { (words::FORM_POWER_LIST) }
        ul.power-list { @for item in power { li { (item) } } }
        @if allowed {
            p { (words::FORM_POWER_ROOT) }
            form method="post" action=(ADMIN_MACHINES_CONTAINER_NEW) {
                (hidden_field("id", asked.machine))
                (hidden_field("mode", asked.mode))
                @if let Some(from) = asked.from { (hidden_field("from", from)) }
                (form.hidden())
                @if let Some(was) = was { (was.was_hidden()) }
                (hidden_field("sure", "yes"))
                button.button.button-danger type="submit" { (words::FORM_POWER_GO) }
            }
        } @else {
            p.notice.notice-important { (words::FORM_POWER_OFF) }
        }
        p { a href=(asked.back) { (words::FORM_BACK) } }
    };
    page_titled(&ui, title, false, main)
}

/// `POST /admin/machines/recreate`.
pub async fn recreate(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let id = answer(&answers, "id").to_string();
    let container = answer(&answers, "container").to_string();
    if !words::container_name_ok(&container) {
        return redirect(ADMIN_MACHINES);
    }
    let loaded = match load(&context, &who, &id, None).await {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    let pull = answer(&answers, "pull") == "yes";
    let hub = machines::Hub::new(context.state.db.clone());
    // #686: on a page of its own, which shows how far it is.
    let pick = bulk::Pick {
        machine: id.clone(),
        container: container.clone(),
        refused: None,
    };
    if let Some(token) = bulk::start(
        hub.clone(),
        context.state.db.clone(),
        who.as_admin(),
        context.from,
        bulk::Job::Recreate { pull },
        vec![pick],
        Some(container_address(&id, &container, None)),
    ) {
        return redirect(&[MACHINES_BULK, "?run=", &token].concat());
    }
    let came = hub.recreate(&id, &container, pull).await;
    log(
        &context,
        &who,
        &loaded.machine,
        words::outcome_log_with_reason(&words::recreate_log(&container, pull), &came),
    )
    .await;
    let (ok, said) = words::answer(&came);
    let token = machines::keep_answer(ok, said);
    redirect(
        &[
            container_address(&id, &container, None).as_str(),
            "&answer=",
            &token,
        ]
        .concat(),
    )
}

//! Showing one hidden value (C5 Task 7, decision 2): a Show button beside
//! each hidden environment variable or label on the Details tab, where the
//! machine allows `console` (machine only), and `POST
//! /admin/machines/reveal` (two-step). The value is shown on the answer
//! page once, sent with `no-store`, and kept nowhere: the activity log
//! names the variable, never the value.

use axum::http::header;
use axum::response::{IntoResponse, Response};
use ghostship_proto::reveal::{FEATURE_REVEAL, RevealKind, WORD, name_ok};
use maud::{Markup, html};

use crate::auth::{Event, TwoStepAdminSession, record_admin_change};
use crate::machines::{self, Machine, words};
use crate::web::confirm::Confirmed;
use crate::web::pages::admin_machines::owners_machine_for_co_admin;
use crate::web::pages::common::{ADMIN_MACHINES, ADMIN_MACHINES_REVEAL, answer, redirect};
use crate::web::pages::container_page::{Tab, container_address};
use crate::web::ui::{Ui, hidden_field, page_titled};
use crate::web::{Posted, now};

/// Whether hidden values of this machine's containers can be shown.
pub fn offered(machine: &Machine) -> bool {
    let has = |list: &[String], word: &str| list.iter().any(|given| given == word);
    has(&machine.allowed, "inspect")
        && has(&machine.allowed, WORD)
        && has(&machine.features, FEATURE_REVEAL)
}

fn kind_word(kind: RevealKind) -> &'static str {
    match kind {
        RevealKind::Env => "env",
        RevealKind::Label => "label",
    }
}

/// The Show button for one hidden value.
pub fn button(machine: &str, container: &str, kind: RevealKind, name: &str) -> Markup {
    html! {
        form.inline-form.reveal-form method="post" action=(ADMIN_MACHINES_REVEAL) {
            (hidden_field("id", machine))
            (hidden_field("container", container))
            (hidden_field("kind", kind_word(kind)))
            (hidden_field("name", name))
            button.button.button-secondary type="submit" aria-label=(words::reveal_label(name)) {
                (words::REVEAL_BUTTON)
            }
        }
    }
}

/// The page with the value: not cached, not kept.
fn shown_page(machine: &str, container: &str, name: &str, value: &str) -> Response {
    let ui = Ui::current();
    let heading = words::revealed_heading(name, container);
    let main = html! {
        h1 { (heading) }
        p.hint { (words::REVEALED_SAYS) }
        pre.revealed { code { (value) } }
        a.button.button-secondary href=(container_address(machine, container, Some(Tab::Details.key()))) { (words::REVEALED_BACK) }
    };
    let mut response = page_titled(&ui, &heading, false, main);
    no_store(&mut response);
    response
}

fn no_store(response: &mut Response) {
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
}

/// `POST /admin/machines/reveal`.
pub async fn reveal(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let admin = who.as_admin();
    let Posted { context, answers } = posted;
    let id = answer(&answers, "id").to_string();
    if owners_machine_for_co_admin(&context, admin.account_id(), &id)
        .await
        .unwrap_or(true)
    {
        return redirect(&[ADMIN_MACHINES, "?notice=owner_only"].concat());
    }
    let container = answer(&answers, "container").to_string();
    let name = answer(&answers, "name").to_string();
    let kind = match answer(&answers, "kind") {
        "env" => RevealKind::Env,
        "label" => RevealKind::Label,
        _ => return redirect(ADMIN_MACHINES),
    };
    if !words::container_name_ok(&container) || !name_ok(&name) {
        return redirect(ADMIN_MACHINES);
    }
    let hub = machines::Hub::new(context.state.db.clone());
    let came = hub.reveal(&id, &container, kind, &name).await;
    // Logged with the name only, whether it was shown or not.
    let (db, from, at) = (context.state.db.clone(), context.from, now());
    let what = words::reveal_log(&name, &container, came.is_ok());
    let machine_id = id.clone();
    let logged = db
        .call(move |db| {
            let machine = machines::get(db, &machine_id)?
                .map(|m| m.name)
                .unwrap_or_default();
            record_admin_change(
                db,
                at,
                &admin,
                Event::SettingChanged,
                words::LOG_SUBJECT,
                Some((&machine, &what)),
                from,
            )
        })
        .await;
    if let Err(error) = logged {
        crate::web::log_problem(&crate::auth::AuthError::Db(error));
    }
    match came {
        Ok(value) => shown_page(&id, &container, &name, &value.0),
        Err(why) => {
            let (ok, said) = words::answer(&why);
            let token = machines::keep_answer(ok, said);
            let back = container_address(&id, &container, Some(Tab::Details.key()));
            let mut response =
                redirect(&[back.as_str(), "&answer=", &token].concat()).into_response();
            no_store(&mut response);
            response
        }
    }
}

#[cfg(test)]
#[path = "../container_reveal_tests.rs"]
mod tests;

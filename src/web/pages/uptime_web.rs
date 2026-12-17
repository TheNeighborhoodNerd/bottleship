//! The web page kind of the Add a check page (#521, task 2): a name, an
//! address, a Test button that shows what Bottleship gets without saving
//! anything, and an Add button. Both buttons are plain form buttons, so it
//! works without JavaScript; Test answers with the same form filled in.

use axum::response::{IntoResponse, Response};
use maud::{Markup, html};

use crate::auth::{AdminSession, Event, TwoStepAdminSession, record_admin_change};
use crate::uptime::{self, web};
use crate::web::pages::common::{
    ADMIN_UPTIME, ADMIN_UPTIME_CHECK, ADMIN_UPTIME_EDIT, ADMIN_UPTIME_NEW, ADMIN_UPTIME_WEB_ADD,
    ADMIN_UPTIME_WEB_TEST, answer, redirect, server_error,
};
use crate::web::pages::uptime_pages::{CheckPrefill, new_main};
use crate::web::text::Text;
use crate::web::ui::{
    InputKind, NoticeKind, Problem, TextField, Ui, hidden_field, notice, notice_with, page,
    problem_list, submit_button, text_field,
};
use crate::web::{Posted, now};

/// What the web page form shows: what was typed, what was wrong and how a
/// test went.
#[derive(Debug, Default, Clone)]
pub struct WebForm {
    pub name: String,
    pub address: String,
    pub problems: Vec<(&'static str, Text)>,
    pub tested: Option<Tested>,
    /// The address an existing check is kept under, for "already checked".
    pub already: Option<String>,
}

/// How a test went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tested {
    Up(i64),
    Down,
    TooMany,
}

pub fn form(ui: &Ui, state: &WebForm) -> Markup {
    let problem = |field: &str| {
        state
            .problems
            .iter()
            .find(|(name, _)| *name == field)
            .map(|(_, text)| *text)
    };
    let problems: Vec<Problem> = state
        .problems
        .iter()
        .map(|(field, text)| Problem { field, text: *text })
        .collect();
    html! {
        p { (ui.t(Text::WebCheckHow)) }
        (problem_list(ui, &problems))
        @if let Some(address) = &state.already {
            p { (ui.t_with(Text::WebCheckAlready, address)) (' ')
                a href=(crate::web::pages::uptime_pages::check_link(address)) { (address) } }
        }
        @match state.tested {
            Some(Tested::Up(ms)) => { (notice_with(ui, NoticeKind::Done, Text::WebCheckTestUp, &ms.to_string())) }
            Some(Tested::Down) => { (notice(ui, NoticeKind::Important, Text::WebCheckTestDown)) }
            Some(Tested::TooMany) => { (notice(ui, NoticeKind::Important, Text::WebCheckTestLimit)) }
            None => {}
        }
        form method="post" action=(ADMIN_UPTIME_WEB_ADD) {
            (text_field(ui, &TextField {
                name: "name",
                label: Text::WebCheckNameLabel,
                hint: None,
                value: &state.name,
                problem: problem("name"),
                autocomplete: "off",
                input: InputKind::Text,
            }))
            (text_field(ui, &TextField {
                name: "address",
                label: Text::WebCheckAddressLabel,
                hint: Some(Text::WebCheckAddressHint),
                value: &state.address,
                problem: problem("address"),
                autocomplete: "off",
                input: InputKind::Text,
            }))
            div.actions {
                // The Test button sends the same form to another place.
                button.button.button-secondary type="submit" formaction=(ADMIN_UPTIME_WEB_TEST) {
                    (ui.t(Text::WebCheckTestButton))
                }
                button.button type="submit" { (ui.t(Text::WebCheckAddButton)) }
            }
        }
    }
}

fn show(state: &WebForm) -> Response {
    let ui = Ui::current();
    let main = new_main(&ui, "web", None, &CheckPrefill::default(), state);
    page(&ui, Text::UptimeNewTitle, !state.problems.is_empty(), main)
}

/// The problems a refused address or name means.
fn refused(why: &web::Refused, state: &mut WebForm) {
    match why {
        web::Refused::BadAddress => state.problems.push(("address", Text::WebCheckBadAddress)),
        web::Refused::NotAllowed => state.problems.push(("address", Text::WebCheckNotAllowed)),
        web::Refused::NameMissing => state.problems.push(("name", Text::WebCheckNameMissing)),
        web::Refused::TooMany => state.problems.push(("name", Text::WebCheckTooMany)),
        web::Refused::AlreadyChecked(address) => {
            state.problems.push(("address", Text::WebCheckAlready));
            state.already = Some(address.clone());
        }
    }
}

/// `POST /admin/uptime/web/test`: tries the address, saves nothing, and
/// shows the form again with the typed words and the result. At most ten a
/// minute for each admin.
pub async fn test(who: AdminSession, posted: Posted) -> Response {
    let Posted { answers, .. } = posted;
    let mut state = WebForm {
        name: answer(&answers, "name").trim().to_string(),
        address: answer(&answers, "address").trim().to_string(),
        ..WebForm::default()
    };
    if !web::test_allowed(who.account_id().get(), now()) {
        state.tested = Some(Tested::TooMany);
        return show(&state);
    }
    match web::try_out(&state.address).await {
        Ok((true, Some(ms))) => state.tested = Some(Tested::Up(ms)),
        Ok(_) => state.tested = Some(Tested::Down),
        Err(why) => refused(&why, &mut state),
    }
    show(&state)
}

/// `POST /admin/uptime/web/add` (two-step, logged): saves the check, or
/// shows the form again with what was typed and what is wrong.
pub async fn add(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let mut state = WebForm {
        name: answer(&answers, "name").trim().to_string(),
        address: answer(&answers, "address").trim().to_string(),
        ..WebForm::default()
    };
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let (name, address) = (state.name.clone(), state.address.clone());
    let added = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let added = web::add(&transaction, &name, &address, at)?;
            if added.is_ok() {
                let entry = web::log_entry(&name, &address);
                record_admin_change(
                    &transaction,
                    at,
                    &admin,
                    Event::SettingChanged,
                    uptime::LOG_SUBJECT,
                    Some(("", &entry)),
                    from,
                )?;
            }
            transaction.commit()?;
            Ok(added)
        })
        .await;
    match added {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(Err(why)) => {
            refused(&why, &mut state);
            show(&state)
        }
        Ok(Ok(_)) => redirect(&[ADMIN_UPTIME, "?notice=check-added#checks"].concat()),
    }
}

/// Where the Add a check page opens on this kind.
pub fn link() -> String {
    [ADMIN_UPTIME_NEW, "?kind=web"].concat()
}

/// The address box on a web check's own page.
pub fn edit_form(ui: &Ui, id: i64, address: &str) -> Markup {
    html! {
        form method="post" action=(ADMIN_UPTIME_EDIT) {
            (hidden_field("id", &id.to_string()))
            (hidden_field("from", address))
            (text_field(ui, &TextField {
                name: "address",
                label: Text::WebCheckEditHeading,
                hint: Some(Text::WebCheckAddressHint),
                value: address,
                problem: None,
                autocomplete: "off",
                input: InputKind::Text,
            }))
            (submit_button(ui, Text::WebCheckEditSave))
        }
    }
}

/// `POST /admin/uptime/edit` (two-step, logged): moves a web check to
/// another address, keeping its history, alerts, group and tags.
pub async fn edit(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Ok(id) = answer(&answers, "id").parse::<i64>() else {
        return axum::http::StatusCode::BAD_REQUEST.into_response();
    };
    let typed = answer(&answers, "address").trim().to_string();
    let from_address = answer(&answers, "from").to_string();
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let done = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let moved = web::rename(&transaction, id, &typed)?;
            if let Ok(old) = &moved
                && *old != web::normalise(&typed).unwrap_or_default()
            {
                let entry = web::log_entry(old, &typed);
                record_admin_change(
                    &transaction,
                    at,
                    &admin,
                    Event::SettingChanged,
                    uptime::LOG_SUBJECT,
                    Some(("", &entry)),
                    from,
                )?;
            }
            transaction.commit()?;
            Ok((moved, typed))
        })
        .await;
    let back = |address: &str, notice: &str| {
        redirect(
            &[
                ADMIN_UPTIME_CHECK,
                "?address=",
                &crate::web::form::percent_encode(address),
                "&notice=",
                notice,
            ]
            .concat(),
        )
    };
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok((Ok(_), typed)) => back(&web::normalise(&typed).unwrap_or(typed), "address-changed"),
        Ok((Err(web::Refused::NotAllowed), _)) => back(&from_address, "address-blocked"),
        Ok((Err(web::Refused::AlreadyChecked(_)), _)) => back(&from_address, "address-taken"),
        Ok((Err(_), _)) => back(&from_address, "address-bad"),
    }
}

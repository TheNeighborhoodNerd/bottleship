//! Pages, Subdomains tab: tick several app entries, then delete them or move
//! them to another site in one step (as the picture of 2026-12-21).
//!
//! The list has a tick box on every app row and a bar under the search. The
//! bar's buttons post the ticks to [`organise`], which only asks: it names
//! what was ticked and what would happen, with the password and a
//! two-factor code. The answer to that question is [`delete_many`] or
//! [`move_many`], which go through [`HighRisk`], so a wrong password brings
//! the question back with every tick still in it. Nothing here needs
//! JavaScript.

use axum::response::Response;
use maud::{Markup, html};

use crate::apps::{App, AppId, ManyRefused};
use crate::auth::TwoStepAdminSession;
use crate::hub_site::{HubSite, HubSiteId};
use crate::web::confirm::{CODE_FIELD, FIELD as PASSWORD_FIELD, HighRisk};
use crate::web::form::FormAnswers;
use crate::web::pages::common::{
    ADMIN_APPS_DELETE_MANY, ADMIN_APPS_MOVE_MANY, ADMIN_APPS_ORGANISE, ADMIN_SUBDOMAINS, answer,
    redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{
    InputKind, TextField, Ui, danger_button, hidden_field, page, row_box_name, text_field,
};
use crate::web::{Context, Posted, now};

/// The form the tick boxes belong to (they sit in the table, the bar under
/// the search, so no form is put inside another).
pub const FORM: &str = "organise-subdomains";

/// The most entries one question holds. Far more than anyone has; a longer
/// list is refused as not matching this site.
const MOST: usize = 500;

/// An app row's tick box, with its name for screen readers.
pub fn tick_box(ui: &Ui, app: &App, ticked: bool) -> Markup {
    let id = ["tick-", &app.id.get().to_string()].concat();
    html! {
        input.pick-box type="checkbox" name="id" value=(app.id.get()) form=(FORM) id=(id) checked[ticked];
        label.visually-hidden for=(id) { (row_box_name(ui, Text::TickToChoose, &app.name)) }
    }
}

/// The bar for the ticked rows: delete, and, when there is another site,
/// move to it. Its buttons only open the question.
pub fn bar(ui: &Ui, others: &[HubSite]) -> Markup {
    html! {
        form.bulk-bar #(FORM) method="post" action=(ADMIN_APPS_ORGANISE) aria-label=(ui.t(Text::SubdomainsBarLabel)) {
            span.bulk-count.needs-script #ticked-count role="status" hidden data-words=(ui.t(Text::SubdomainsTickedCount)) {}
            button.button.button-danger type="submit" name="do" value="delete" { (ui.t(Text::SubdomainsDeleteTicked)) }
            @if !others.is_empty() {
                label.visually-hidden for="organise-to" { (ui.t(Text::SubdomainsMoveToLabel)) }
                select #organise-to name="to" {
                    @for site in others {
                        option value=(site.id.get()) { (site.name) }
                    }
                }
                button.button.button-secondary type="submit" name="do" value="move" { (ui.t(Text::SubdomainsMoveTicked)) }
            }
        }
    }
}

/// The numbers ticked, or `None` when one is not a number or there are too
/// many (such a form did not come from the list).
fn ticked(answers: &FormAnswers) -> Option<Vec<AppId>> {
    let mut ids = Vec::new();
    for value in answers.all("id") {
        ids.push(AppId::new(value.trim().parse::<i64>().ok()?));
        if ids.len() > MOST {
            return None;
        }
    }
    Some(ids)
}

/// Back to the list with a notice saying why nothing was done.
fn back(why: &str) -> Response {
    redirect(&[ADMIN_SUBDOMAINS, "?notice=", why].concat())
}

fn why(refused: ManyRefused) -> &'static str {
    match refused {
        ManyRefused::NoneChosen => "none_chosen",
        ManyRefused::NotHere => "not_here",
        ManyRefused::NoSuchSite => "no_site",
    }
}

/// The ticked entries as a list of names and addresses.
fn names(chosen: &[&App]) -> Markup {
    html! {
        ul.names-list {
            @for app in chosen {
                li { strong { (app.name) } (' ') code { (app.address) } }
            }
        }
    }
}

/// The password and a two-factor code, kept to the names [`HighRisk`] reads.
fn proof_fields(ui: &Ui) -> Markup {
    html! {
        (text_field(ui, &TextField {
            name: PASSWORD_FIELD,
            label: Text::CurrentPasswordLabel,
            hint: None,
            value: "",
            problem: None,
            autocomplete: "current-password",
            input: InputKind::Password,
        }))
        (text_field(ui, &TextField {
            name: CODE_FIELD,
            label: Text::CodeLabel,
            hint: None,
            value: "",
            problem: None,
            autocomplete: "one-time-code",
            input: InputKind::Code,
        }))
    }
}

fn ids_hidden(chosen: &[&App]) -> Markup {
    html! {
        @for app in chosen {
            (hidden_field("id", &app.id.get().to_string()))
        }
    }
}

/// `POST /admin/pages/subdomains/organise`: what the bar's buttons send.
/// Shows the question for deleting, or for moving, the ticked entries; it
/// changes nothing.
pub async fn organise(_who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(ids) = ticked(&answers) else {
        return back("not_here");
    };
    if ids.is_empty() {
        return back("none_chosen");
    }
    let apps = match context.apps().list().await {
        Err(error) => return server_error(error),
        Ok(apps) => apps,
    };
    let mut chosen: Vec<&App> = Vec::with_capacity(ids.len());
    for id in &ids {
        let Some(app) = apps.iter().find(|app| app.id == *id) else {
            return back("not_here");
        };
        if !chosen.iter().any(|seen| seen.id == app.id) {
            chosen.push(app);
        }
    }
    match answer(&answers, "do") {
        "delete" => delete_question(&chosen),
        "move" => move_question(&context, &answers, &chosen).await,
        _ => back("none_chosen"),
    }
}

fn delete_question(chosen: &[&App]) -> Response {
    let ui = Ui::current();
    let count = chosen.len();
    let main = html! {
        h1 { (ui.t(Text::DeleteManyTitle { count })) }
        p { (ui.t(Text::DeleteManyLead)) }
        (names(chosen))
        (super::admin_apps::what_happens(&ui))
        form method="post" action=(ADMIN_APPS_DELETE_MANY) novalidate {
            (ids_hidden(chosen))
            (proof_fields(&ui))
            (danger_button(&ui, Text::DeleteManyButton { count }))
            (' ')
            a href=(ADMIN_SUBDOMAINS) { (ui.t(Text::KeepThemLink)) }
        }
    };
    page(&ui, Text::DeleteAppTitle, false, main)
}

async fn move_question(context: &Context, answers: &FormAnswers, chosen: &[&App]) -> Response {
    let here = Ui::chosen_site();
    let Ok(to) = answer(answers, "to").trim().parse::<i64>() else {
        return back("no_site");
    };
    let to = HubSiteId(to);
    if to == here {
        return back("no_site");
    }
    let hub_sites = context.state.hub_sites();
    let (from_site, to_site) = match (hub_sites.get(here).await, hub_sites.get(to).await) {
        (Err(error), _) | (_, Err(error)) => return server_error(error),
        (Ok(from_site), Ok(to_site)) => (from_site, to_site),
    };
    let (Some(from_site), Some(to_site)) = (from_site, to_site) else {
        return back("no_site");
    };
    let ui = Ui::current();
    let count = chosen.len();
    let main = html! {
        h1 { (ui.t_with(Text::MoveManyTitle { count }, &to_site.name)) }
        dl.from-to {
            dt { (ui.t(Text::MoveManyFromLabel)) }
            dd { strong { (from_site.name) } }
            dt { (ui.t(Text::MoveManyToLabel)) }
            dd { strong { (to_site.name) } }
        }
        (names(chosen))
        section.notice.notice-important aria-labelledby="what-changes" {
            h2 #what-changes { (ui.t(Text::MoveWhatHeading)) }
            ul {
                li { (ui.t(Text::MoveWhatMenu)) }
                li { (ui.t(Text::MoveWhatStays)) }
                li { (ui.t(Text::MoveWhatLog)) }
            }
        }
        form method="post" action=(ADMIN_APPS_MOVE_MANY) novalidate {
            (ids_hidden(chosen))
            (hidden_field("to", &to.get().to_string()))
            (proof_fields(&ui))
            button.button type="submit" { (ui.t(Text::MoveManyButton { count })) }
            (' ')
            a href=(ADMIN_SUBDOMAINS) { (ui.t(Text::KeepThemLink)) }
        }
    };
    page(&ui, Text::MoveManyButton { count }, false, main)
}

/// `POST /admin/pages/subdomains/delete-many`: the answer to the question.
pub async fn delete_many(who: TwoStepAdminSession, HighRisk(posted): HighRisk) -> Response {
    let Posted { context, answers } = posted;
    let Some(ids) = ticked(&answers) else {
        return back("not_here");
    };
    match context
        .apps()
        .delete_many(&who, ids, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(Ok(gone)) => redirect(
            &[
                ADMIN_SUBDOMAINS,
                "?notice=apps_deleted&count=",
                &gone.len().to_string(),
            ]
            .concat(),
        ),
        Ok(Err(refused)) => back(why(refused)),
    }
}

/// `POST /admin/pages/subdomains/move-many`: the answer to the question.
pub async fn move_many(who: TwoStepAdminSession, HighRisk(posted): HighRisk) -> Response {
    let Posted { context, answers } = posted;
    let Some(ids) = ticked(&answers) else {
        return back("not_here");
    };
    let Ok(to) = answer(&answers, "to").trim().parse::<i64>() else {
        return back("no_site");
    };
    match context
        .apps()
        .move_many(&who, ids, HubSiteId(to), context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(Ok(moved)) => redirect(
            &[
                ADMIN_SUBDOMAINS,
                "?notice=apps_moved&count=",
                &moved.len().to_string(),
            ]
            .concat(),
        ),
        Ok(Err(refused)) => back(why(refused)),
    }
}

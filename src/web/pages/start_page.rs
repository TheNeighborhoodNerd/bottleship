//! A start page per person or group (Organizr's default tab): where people
//! land after signing in or joining, when no `next` address says otherwise.
//! A choice only counts if the person may open it now; one they can't open is
//! skipped, so nobody lands on a page that refuses them.

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use maud::{Markup, html};

use crate::access::{Viewer, may_see};
use crate::auth::{AdminSession, Session, UserSession};
use crate::home::Choice;
use crate::start_page::{self, Owner, Target};
use crate::web::pages::common::{ACCOUNT, ADMIN_GROUPS, HOME, redirect, server_error};
use crate::web::pages::home::{Resolved, reach_of, resolve};
use crate::web::shell::Reach;
use crate::web::text::Text;
use crate::web::ui::{Ui, hidden_field, submit_button};
use crate::web::{AppState, Context, Posted};

fn choice_of(target: Target) -> Choice {
    match target {
        Target::Dashboard(id) => Choice::Dashboard(id),
        Target::App(id) => Choice::App(id),
    }
}

/// Where this person lands when sign-in has no `next` address: the first of
/// their own choice, then their groups' (by name), that they may open now;
/// else Home. Any trouble reading is Home too: signing in never fails over
/// this.
pub async fn landing(context: &Context, session: &Session) -> String {
    let account = session.account_id().get();
    let order = match context
        .state
        .db
        .read(move |db| start_page::order_for(db, account))
        .await
    {
        Ok(order) if !order.is_empty() => order,
        _ => return HOME.to_string(),
    };
    let (Ok(viewer), Ok(reach)) = (
        context.state.sites().viewer_for(Some(session)).await,
        reach_of(context).await,
    ) else {
        return HOME.to_string();
    };
    for target in order {
        if let Ok(Resolved::Go(to)) =
            resolve(&context.state, &viewer, &reach, choice_of(target)).await
        {
            return to;
        }
    }
    HOME.to_string()
}

/// The dashboards and apps a viewer may open, for the choice box: `(word,
/// name)`, dashboards first.
async fn offers(
    state: &AppState,
    viewer: &Viewer,
    reach: &Reach,
) -> Result<Vec<(String, String)>, crate::auth::AuthError> {
    let mut found = Vec::new();
    for board in state.dashboards().menu(viewer, reach.at_home).await? {
        found.push((Target::Dashboard(board.id.get()).word(), board.name));
    }
    if reach.online {
        for app in state.apps().list().await? {
            if may_see(&app.access.visibility(), viewer) && (!app.home_only || reach.at_home) {
                found.push((Target::App(app.id.get()).word(), app.name));
            }
        }
    }
    Ok(found)
}

fn select(ui: &Ui, id: &str, current: Option<Target>, offers: &[(String, String)]) -> Markup {
    let current = current.map(Target::word);
    html! {
        select.text-input id=(id) name="start" {
            option value="home" selected[current.is_none()] { (ui.t(Text::StartPageHome)) }
            @for (word, name) in offers {
                option value=(word) selected[current.as_deref() == Some(word.as_str())] { (name) }
            }
        }
    }
}

/// The "Start page" box of the Account page.
pub async fn own_section(context: &Context, session: &Session) -> Markup {
    let account = session.account_id().get();
    let current = context
        .state
        .db
        .read(move |db| start_page::get(db, Owner::Account(account)))
        .await
        .ok()
        .flatten();
    let (Ok(viewer), Ok(reach)) = (
        context.state.sites().viewer_for(Some(session)).await,
        reach_of(context).await,
    ) else {
        return html! {};
    };
    let Ok(offered) = offers(&context.state, &viewer, &reach).await else {
        return html! {};
    };
    let ui = Ui::current();
    html! {
        h2 #start-page-heading { (ui.t(Text::StartPageLabel)) }
        form method="post" action=(crate::web::pages::common::ACCOUNT_START_PAGE) {
            div.field {
                label.label for="start-page" { (ui.t(Text::StartPageLabel)) }
                p.hint #start-page-hint { (ui.t(Text::StartPageOwnHint)) }
                (select(&ui, "start-page", current, &offered))
            }
            (submit_button(&ui, Text::JoinRulesSaveButton))
        }
    }
}

/// `POST /account/start-page`.
pub async fn save_own(who: UserSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let wanted = answers.get("start").unwrap_or("");
    let target = match wanted {
        "home" => None,
        word => match Target::from_word(word) {
            Some(target) => Some(target),
            None => return StatusCode::BAD_REQUEST.into_response(),
        },
    };
    // Only what this person may open now.
    if let Some(target) = target {
        let (Ok(viewer), Ok(reach)) = (
            context
                .state
                .sites()
                .viewer_for(context.session.as_ref())
                .await,
            reach_of(&context).await,
        ) else {
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        };
        if !matches!(
            resolve(&context.state, &viewer, &reach, choice_of(target)).await,
            Ok(Resolved::Go(_))
        ) {
            return StatusCode::BAD_REQUEST.into_response();
        }
    }
    let account = who.account_id().get();
    match context
        .state
        .db
        .call(move |db| start_page::set(db, Owner::Account(account), target))
        .await
    {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(false) => StatusCode::BAD_REQUEST.into_response(),
        Ok(true) => redirect(&[ACCOUNT, "?notice=start_saved#start-page-heading"].concat()),
    }
}

/// The groups' start pages, under the groups table (admins).
pub async fn group_section(context: &Context, groups: &[crate::auth::GroupInfo]) -> Markup {
    let ui = Ui::current();
    if groups.is_empty() {
        return html! {};
    }
    let Ok(reach) = reach_of(context).await else {
        return html! {};
    };
    let Ok(offered) = offers(&context.state, &Viewer::Admin, &reach).await else {
        return html! {};
    };
    let ids: Vec<i64> = groups.iter().map(|group| group.id.get()).collect();
    let chosen: Vec<Option<Target>> = context
        .state
        .db
        .read(move |db| {
            ids.iter()
                .map(|id| start_page::get(db, Owner::Group(*id)))
                .collect::<rusqlite::Result<_>>()
        })
        .await
        .unwrap_or_default();
    html! {
        h2 #group-start-pages { (ui.t(Text::StartPageLabel)) }
        p { (ui.t(Text::StartPageHint)) }
        @for (index, group) in groups.iter().enumerate() {
            @let id = group.id.get();
            form method="post" action=(crate::web::pages::common::ADMIN_GROUP_START_PAGE) {
                (hidden_field("group", &id.to_string()))
                div.field {
                    label.label for=(format!("group-start-{id}")) { (group.name) }
                    (select(&ui, &format!("group-start-{id}"), chosen.get(index).copied().flatten(), &offered))
                }
                (submit_button(&ui, Text::JoinRulesSaveButton))
            }
        }
    }
}

/// `POST /admin/users/groups/start-page`.
pub async fn save_group(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let (from, at) = (context.from, crate::web::now());
    let said = answers.get("start").unwrap_or("").to_string();
    let Some(group) = answers.get("group").and_then(|id| id.parse::<i64>().ok()) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let target = match answers.get("start").unwrap_or("") {
        "home" => None,
        word => match Target::from_word(word) {
            Some(target) => Some(target),
            None => return StatusCode::BAD_REQUEST.into_response(),
        },
    };
    match context
        .state
        .db
        .call(move |db| {
            let before = start_page::get(db, Owner::Group(group))?;
            let there = start_page::set(db, Owner::Group(group), target)?;
            if there && before != start_page::get(db, Owner::Group(group))? {
                // Where a whole group lands after signing in: a line in the log,
                // under the group's name.
                let name = start_page::group_name(db, group)?;
                crate::auth::record_admin_change(
                    db,
                    at,
                    &who,
                    crate::auth::Event::GroupStartPageChanged,
                    name.as_deref().unwrap_or_default(),
                    Some(("", said.as_str())),
                    from,
                )?;
            }
            Ok(there)
        })
        .await
    {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(false) => redirect(&[ADMIN_GROUPS, "?notice=gone"].concat()),
        Ok(true) => redirect(&[ADMIN_GROUPS, "?notice=start_saved#group-start-pages"].concat()),
    }
}

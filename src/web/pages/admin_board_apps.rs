//! Settings → Apps, tab "On dashboards" (step 48, 64c, f159, f181): apps
//! every board of a site can show, like Homarr's Apps (dissection section
//! 5). 2026-12-14: everything about apps is on one Apps page with tabs; this
//! one keeps its own address because each site has its own list (see
//! [`crate::web::site_scope`]). Each has a name, a description, the
//! address a click opens and, if not that, the address the status check
//! asks. Changing an app changes every board that shows it. The rules are in
//! [`crate::boards::apps`].

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{AdminSession, AuthError};
use crate::boards::apps::{AppForm, AppRefused, BoardApp};
use crate::dashboards::Dashboards;
use crate::web::AppState;
use crate::web::pages::admin::table_box;
use crate::web::pages::admin_connections::apps_tabs;
use crate::web::pages::common::{
    ADMIN_BOARD_APPS, ADMIN_BOARD_APPS_DELETE, ADMIN_BOARD_APPS_ICON, ADMIN_BOARD_APPS_TEST,
    answer, button_with_value, problem_for, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{
    InputKind, NoticeKind, PageHead, Problem, TextField, Ui, empty_state, hidden_field, notice,
    page, page_head, problem_list, screen_reader_context, secondary_button, section, submit_button,
    text_field,
};
use crate::web::{Context, Posted, now};

/// `GET /admin/board-apps`.
pub async fn show(who: AdminSession, context: Context) -> Response {
    let editing = context
        .query
        .get("edit")
        .and_then(|id| id.parse::<i64>().ok());
    let message = match context.query.get("notice") {
        Some("added") => Some((NoticeKind::Done, Text::BoardAppAddedNotice)),
        Some("saved") => Some((NoticeKind::Done, Text::BoardAppSavedNotice)),
        Some("deleted") => Some((NoticeKind::Done, Text::BoardAppDeletedNotice)),
        Some("gone") => Some((NoticeKind::Important, Text::BoardAppGoneNotice)),
        Some("test_ok") => Some((NoticeKind::Done, Text::BoardAppTestOk)),
        Some("test_noframe") => Some((NoticeKind::Done, Text::BoardAppTestNoFrame)),
        Some("test_down") => Some((NoticeKind::Important, Text::BoardAppTestDown)),
        Some("icon_added") => Some((NoticeKind::Done, Text::AppIconAddedNotice)),
        Some("icon_off") => Some((NoticeKind::Important, Text::AppIconDownloadsOff)),
        Some("icon_none") => Some((NoticeKind::Important, Text::BoardAppIconNotFound)),
        _ => None,
    };
    render(&who, &context, editing, None, &[], message).await
}

/// The list, with the form open under the app being changed, or a form to
/// add one below it. `typed` is what was typed when a save was refused.
async fn render(
    who: &AdminSession,
    context: &Context,
    editing: Option<i64>,
    typed: Option<&AppForm>,
    problems: &[Problem],
    message: Option<(NoticeKind, Text)>,
) -> Response {
    let apps = match context.state.dashboards().board_apps(who).await {
        Err(error) => return server_error(error),
        Ok(apps) => apps,
    };
    let editing_app: Option<&BoardApp> =
        editing.and_then(|id| apps.iter().find(|app| app.id == id));
    let shown = match (typed, editing_app) {
        (Some(typed), _) => typed.clone(),
        (None, Some(app)) => AppForm {
            name: app.name.clone(),
            description: app.description.clone(),
            address: app.address.clone(),
            ping_address: app.ping_address.clone(),
            home_address: app.home_address.clone(),
        },
        (None, None) => AppForm::default(),
    };
    let ui = Ui::current();
    let main = html! {
        (problem_list(&ui, problems))
        (page_head(&ui, &ui.t(Text::AppsTitle), PageHead::lead(ui.t(Text::BoardAppsIntro)).more(ui.t(Text::BoardAppsIntroMore)).id("apps-heading")))
        (apps_tabs(&ui, ADMIN_BOARD_APPS))
        @if let Some((kind, text)) = message {
            (notice(&ui, kind, text))
        }
        @if apps.is_empty() {
            (empty_state(&ui, Text::BoardAppsNone, Text::BoardAppsNoneHow, Some("#app-form")))
            (crate::web::ui::import_link(crate::imports::words::LINK_APPS, &[crate::web::pages::common::ADMIN_IMPORT, "?from=homepage"].concat()))
        } @else {
            (table_box("apps-heading", html! {
                table.slim {
                    thead {
                        tr {
                            th scope="col" { (ui.t(Text::ColumnBoardAppName)) }
                            th scope="col" { (ui.t(Text::ColumnBoardAppAddress)) }
                            th scope="col" { (ui.t(Text::ColumnBoardAppStatus)) }
                            th scope="col" { (ui.t(Text::ColumnBoardAppUsed)) }
                            th scope="col" { (ui.t(Text::ColumnActions)) }
                        }
                    }
                    tbody {
                        @for app in &apps {
                            (row(&ui, app))
                            @if editing_app.is_some_and(|editing| editing.id == app.id) {
                                tr.form-row {
                                    td colspan="5" {
                                        h2 #app-form { (ui.t(Text::BoardAppEditHeading)) }
                                        (form(&ui, &shown, problems, Some(app)))
                                    }
                                }
                            }
                        }
                    }
                }
            }))
        }
        @if editing_app.is_none() {
            (section(&ui, "app-form", Text::BoardAppAddHeading, None, form(&ui, &shown, problems, None)))
        }
    };
    page(&ui, Text::AppsTitle, !problems.is_empty(), main)
}

fn row(ui: &Ui, app: &BoardApp) -> Markup {
    html! {
        tr {
            th scope="row" { (app.name) }
            td.cell-wrap { code { (app.address) } }
            td {
                @match app.up {
                    Some(true) => {
                        (ui.t(Text::StatusUp))
                        @if let Some(ms) = app.ms { (ui.t(Text::BoardAppAnswerTime { ms })) }
                    }
                    Some(false) => (ui.t(Text::StatusDown)),
                    None => span title=(ui.t(Text::StatusUnknown)) { (super::uptime_pages::not_checked(ui)) },
                }
            }
            td { (app.items) }
            td.users-actions {
                a.button.button-secondary href=(format!("{}?edit={}#app-form", ADMIN_BOARD_APPS, app.id)) {
                    (ui.t(Text::BoardAppEditLink))
                    (screen_reader_context(ui, Text::ForName, &app.name))
                }
                @if !app.has_icon {
                    (' ')
                    (button_with_value(
                        ui,
                        ADMIN_BOARD_APPS_ICON,
                        "id",
                        &app.id.to_string(),
                        Text::AppGetIconButton,
                        Some((Text::ForName, &app.name)),
                    ))
                }
                (' ')
                (button_with_value(
                    ui,
                    ADMIN_BOARD_APPS_DELETE,
                    "id",
                    &app.id.to_string(),
                    Text::BoardAppDeleteButton,
                    Some((Text::ForName, &app.name)),
                ))
            }
        }
    }
}

/// The form to add an app or change one (with a button to try its address).
fn form(ui: &Ui, shown: &AppForm, problems: &[Problem], editing: Option<&BoardApp>) -> Markup {
    html! {
        form method="post" action=(ADMIN_BOARD_APPS) novalidate {
            @if let Some(app) = editing {
                input type="hidden" name="app_id" value=(app.id);
            }
            (text_field(ui, &TextField {
                name: "app_name",
                label: Text::BoardAppNameLabel,
                hint: None,
                value: &shown.name,
                problem: problem_for(problems, "app_name"),
                autocomplete: "off",
                input: InputKind::Text,
            }))
            (text_field(ui, &TextField {
                name: "app_address",
                label: Text::BoardAppAddressLabel,
                hint: Some(Text::BoardAppAddressHint),
                value: &shown.address,
                problem: problem_for(problems, "app_address"),
                autocomplete: "off",
                input: InputKind::Username,
            }))
            (text_field(ui, &TextField {
                name: "app_ping_address",
                label: Text::BoardAppPingLabel,
                hint: Some(Text::BoardAppPingHint),
                value: &shown.ping_address,
                problem: problem_for(problems, "app_ping_address"),
                autocomplete: "off",
                input: InputKind::Username,
            }))
            (text_field(ui, &TextField {
                name: "app_home_address",
                label: Text::BoardAppHomeLabel,
                hint: Some(Text::BoardAppHomeHint),
                value: &shown.home_address,
                problem: problem_for(problems, "app_home_address"),
                autocomplete: "off",
                input: InputKind::Username,
            }))
            (text_field(ui, &TextField {
                name: "app_description",
                label: Text::BoardAppDescriptionLabel,
                hint: None,
                value: &shown.description,
                problem: problem_for(problems, "app_description"),
                autocomplete: "off",
                input: InputKind::Text,
            }))
            @if editing.is_some() {
                (submit_button(ui, Text::BoardAppSaveButton))
            } @else {
                (submit_button(ui, Text::BoardAppAddButton))
            }
        }
        @if let Some(app) = editing {
            form method="post" action=(ADMIN_BOARD_APPS_TEST) {
                (hidden_field("app_id", &app.id.to_string()))
                p { (ui.t(Text::BoardAppTestHelp)) }
                (secondary_button(ui, Text::BoardAppTestButton, None))
            }
            p { a href=(ADMIN_BOARD_APPS) { (ui.t(Text::CancelLink)) } }
        }
    }
}
/// `POST /admin/board-apps/test`: asks an app's address once, as an admin
/// asked, and says whether it answers and whether it allows a frame.
pub async fn test(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Ok(id) = answer(&answers, "app_id").parse::<i64>() else {
        return back("");
    };
    let apps = match context.state.dashboards().board_apps(&who).await {
        Ok(apps) => apps,
        Err(error) => return server_error(error),
    };
    let Some(app) = apps.into_iter().find(|app| app.id == id) else {
        return back("gone");
    };
    let mut worst = crate::boards::apps::Tried::Answers;
    for address in [&app.address, &app.home_address] {
        if address.is_empty() {
            continue;
        }
        worst = worst.worse(crate::boards::apps::try_address(address).await);
    }
    back(worst.notice())
}

/// Gives a dashboard app with no icon one (#673), if one can be had, by its
/// name or from its own page. Says how that went.
pub(super) async fn give_icon(
    who: &AdminSession,
    state: &AppState,
    dashboards: &Dashboards,
    id: i64,
) -> Result<&'static str, AuthError> {
    let apps = dashboards.board_apps(who).await?;
    let Some(app) = apps.into_iter().find(|app| app.id == id) else {
        return Ok("gone");
    };
    if app.has_icon {
        return Ok("added");
    }
    let addresses = [app.home_address.clone(), app.address.clone()];
    let found = super::admin_apps::find_icon(who, state, &app.name, &addresses).await?;
    Ok(match found {
        Ok(word) => {
            dashboards.set_board_app_icon(who, id, &word).await?;
            "added"
        }
        Err(why) => why,
    })
}

/// Starts the search for a new app's icon and returns at once: saving never
/// waits for it (#673).
pub(super) fn give_icon_later(who: &AdminSession, context: &Context, id: i64) {
    // The site being changed is known to this request only.
    let (who, state) = (who.clone(), context.state.clone());
    let dashboards = state.dashboards();
    tokio::spawn(async move {
        if let Err(error) = give_icon(&who, &state, &dashboards, id).await {
            crate::web::log_problem(&error);
        }
    });
}

/// `POST /admin/board-apps/icon`: tries again to get an app's icon.
pub async fn get_icon(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Ok(id) = answer(&answers, "id").parse::<i64>() else {
        return back("gone");
    };
    match give_icon(&who, &context.state, &context.state.dashboards(), id).await {
        Err(error) => server_error(error),
        Ok("added") => back("icon_added"),
        Ok("off") => back("icon_off"),
        Ok("none") => back("icon_none"),
        Ok(_) => back("gone"),
    }
}

/// Back to the list, with a notice if given.
fn back(notice: &str) -> Response {
    if notice.is_empty() {
        return redirect(ADMIN_BOARD_APPS);
    }
    redirect(&[ADMIN_BOARD_APPS, "?notice=", notice].concat())
}

/// `POST /admin/board-apps`: adds an app, or changes the one named by `id`.
pub async fn save(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let id = answer(&answers, "app_id").parse::<i64>().ok();
    let form = AppForm {
        name: answer(&answers, "app_name").to_string(),
        description: answer(&answers, "app_description").to_string(),
        address: answer(&answers, "app_address").to_string(),
        ping_address: answer(&answers, "app_ping_address").to_string(),
        home_address: answer(&answers, "app_home_address").to_string(),
    };
    let outcome = context
        .state
        .dashboards()
        .save_board_app(&who, id, form.clone(), context.from, now())
        .await;
    let refused = match outcome {
        Err(error) => return server_error(error),
        Ok(Ok(Some(_))) if id.is_some() => {
            return back("saved");
        }
        Ok(Ok(Some(app))) => {
            // The app is added whatever becomes of its icon.
            give_icon_later(&who, &context, app);
            return back("added");
        }
        Ok(Ok(None)) => {
            return back("gone");
        }
        Ok(Err(refused)) => refused,
    };
    let problems: Vec<Problem> = refused
        .into_iter()
        .map(|problem| Problem {
            field: match problem.field() {
                "name" => "app_name",
                "description" => "app_description",
                "address" => "app_address",
                "home_address" => "app_home_address",
                _ => "app_ping_address",
            },
            text: refused_words(problem),
        })
        .collect();
    render(&who, &context, id, Some(&form), &problems, None).await
}

/// What is wrong with an app, in words.
pub(crate) fn refused_words(problem: AppRefused) -> Text {
    match problem {
        AppRefused::NameMissing => Text::BoardAppNameMissing,
        AppRefused::NameTooLong => Text::BoardAppNameTooLong,
        AppRefused::DescriptionTooLong => Text::BoardAppDescriptionTooLong,
        AppRefused::AddressBad | AppRefused::PingAddressBad | AppRefused::HomeAddressBad => {
            Text::BoardAppAddressBad
        }
    }
}

/// `POST /admin/board-apps/delete`.
pub async fn delete(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Ok(id) = answer(&answers, "id").parse::<i64>() else {
        return back("");
    };
    match context
        .state
        .dashboards()
        .remove_board_app(&who, id, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(true) => back("deleted"),
        Ok(false) => back("gone"),
    }
}

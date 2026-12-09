//! The apps section of the Dashboards settings page (step 48, 64c, f159,
//! f181): apps every board can show, like Homarr's Apps (dissection
//! section 5). It used to be a page of its own; 2026-12-03: one settings
//! page for dashboards, not two. Each has a name, a description, the
//! address a click opens and, if not that, the address the status check
//! asks. Changing an app changes every board that shows it. The rules are in
//! [`crate::boards::apps`].

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::AdminSession;
use crate::boards::apps::{AppForm, AppRefused, BoardApp};
use crate::web::pages::admin::table_box;
use crate::web::pages::common::{
    ADMIN_BOARD_APPS, ADMIN_BOARD_APPS_DELETE, ADMIN_DASHBOARDS, answer, button_with_value,
    problem_for, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{InputKind, NoticeKind, Problem, TextField, Ui, submit_button, text_field};
use crate::web::{Context, Posted, now};

/// `GET /admin/board-apps`: the page moved into the Dashboards settings
/// page, so old links and bookmarks land there.
pub async fn show(_who: AdminSession, context: Context) -> Response {
    let mut address = ADMIN_DASHBOARDS.to_string();
    let mut joiner = '?';
    if let Some(notice) = context.query.get("notice") {
        address.push_str(&format!("{joiner}app_notice={notice}"));
        joiner = '&';
    }
    if let Some(id) = context
        .query
        .get("edit")
        .and_then(|id| id.parse::<i64>().ok())
    {
        address.push_str(&format!("{joiner}edit_app={id}"));
    }
    redirect(&format!("{address}#apps-heading"))
}

/// What the apps section shows besides the list: the app being changed and
/// what was typed when a save was refused.
#[derive(Default)]
pub struct AppsView<'a> {
    pub editing: Option<i64>,
    pub typed: Option<&'a AppForm>,
    pub problems: &'a [Problem],
    /// "Added", "Saved" and so on, shown above the list.
    pub message: Option<(NoticeKind, Text)>,
}

/// The apps section: the list, then the form to add or change one. Its form
/// fields start with `app_` so they never share an id with the dashboards
/// form on the same page.
pub async fn section(
    who: &AdminSession,
    context: &Context,
    view: &AppsView<'_>,
) -> Result<Markup, Box<Response>> {
    let apps = match context.state.dashboards().board_apps(who).await {
        Err(error) => return Err(Box::new(server_error(error))),
        Ok(apps) => apps,
    };
    let AppsView {
        editing,
        typed,
        problems,
        message,
    } = view;
    let (editing, typed, problems) = (*editing, *typed, *problems);
    let editing_app: Option<&BoardApp> =
        editing.and_then(|id| apps.iter().find(|app| app.id == id));
    let shown = match (typed, editing_app) {
        (Some(typed), _) => typed.clone(),
        (None, Some(app)) => AppForm {
            name: app.name.clone(),
            description: app.description.clone(),
            address: app.address.clone(),
            ping_address: app.ping_address.clone(),
        },
        (None, None) => AppForm::default(),
    };
    let ui = Ui::current();
    Ok(html! {
        (crate::web::ui::section(&ui, "apps-heading", Text::BoardAppsTitle, None, html! {
            @if let Some((kind, text)) = message {
                (crate::web::ui::notice(&ui, *kind, *text))
            }
            p { (ui.t(Text::BoardAppsIntro)) (' ') (ui.t(Text::BoardAppsIntroMore)) }
            @if apps.is_empty() {
                (crate::web::ui::empty_state(&ui, Text::BoardAppsNone, Text::BoardAppsNoneHow, Some("#app-form")))
            } @else {
                (table_box("apps-heading", html! {
                    table {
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
                                tr {
                                    th scope="row" { (app.name) }
                                    td { code { (app.address) } }
                                    td {
                                        @match app.up {
                                            Some(true) => {
                                                (ui.t(Text::StatusUp))
                                                @if let Some(ms) = app.ms { (ui.t(Text::BoardAppAnswerTime { ms })) }
                                            }
                                            Some(false) => (ui.t(Text::StatusDown)),
                                            None => (ui.t(Text::StatusUnknown)),
                                        }
                                    }
                                    td { (app.items) }
                                    td {
                                        a href=(format!("{}?edit_app={}#app-form", ADMIN_DASHBOARDS, app.id)) {
                                            (ui.t(Text::BoardAppEditLink))
                                        }
                                        (' ')
                                        (button_with_value(
                                            &ui,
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
                    }
                }))
            }
        }))

        (crate::web::ui::section(&ui, "app-form", if editing_app.is_some() { Text::BoardAppEditHeading } else { Text::BoardAppAddHeading }, None, html! {
            form method="post" action=(ADMIN_BOARD_APPS) novalidate {
                @if let Some(app) = editing_app {
                    input type="hidden" name="app_id" value=(app.id);
                }
                (text_field(&ui, &TextField {
                    name: "app_name",
                    label: Text::BoardAppNameLabel,
                    hint: None,
                    value: &shown.name,
                    problem: problem_for(problems, "app_name"),
                    autocomplete: "off",
                    input: InputKind::Text,
                }))
                (text_field(&ui, &TextField {
                    name: "app_address",
                    label: Text::BoardAppAddressLabel,
                    hint: Some(Text::BoardAppAddressHint),
                    value: &shown.address,
                    problem: problem_for(problems, "app_address"),
                    autocomplete: "off",
                    input: InputKind::Username,
                }))
                (text_field(&ui, &TextField {
                    name: "app_ping_address",
                    label: Text::BoardAppPingLabel,
                    hint: Some(Text::BoardAppPingHint),
                    value: &shown.ping_address,
                    problem: problem_for(problems, "app_ping_address"),
                    autocomplete: "off",
                    input: InputKind::Username,
                }))
                (text_field(&ui, &TextField {
                    name: "app_description",
                    label: Text::BoardAppDescriptionLabel,
                    hint: None,
                    value: &shown.description,
                    problem: problem_for(problems, "app_description"),
                    autocomplete: "off",
                    input: InputKind::Text,
                }))
                @if editing_app.is_some() {
                    (submit_button(&ui, Text::BoardAppSaveButton))
                } @else {
                    (submit_button(&ui, Text::BoardAppAddButton))
                }
            }
        }))
    })
}

/// Back to the apps section of the Dashboards page, with a notice if given.
fn back(notice: &str) -> Response {
    if notice.is_empty() {
        return redirect(&format!("{}#apps-heading", ADMIN_DASHBOARDS));
    }
    redirect(&format!(
        "{}?app_notice={}#apps-heading",
        ADMIN_DASHBOARDS, notice
    ))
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
        Ok(Ok(Some(_))) => {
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
                _ => "app_ping_address",
            },
            text: match problem {
                AppRefused::NameMissing => Text::BoardAppNameMissing,
                AppRefused::NameTooLong => Text::BoardAppNameTooLong,
                AppRefused::DescriptionTooLong => Text::BoardAppDescriptionTooLong,
                AppRefused::AddressBad | AppRefused::PingAddressBad => Text::BoardAppAddressBad,
            },
        })
        .collect();
    crate::web::pages::admin_dashboards::render_list_with_apps(
        &who,
        &context,
        None,
        "",
        &[],
        &AppsView {
            editing: id,
            typed: Some(&form),
            problems: &problems,
            message: None,
        },
    )
    .await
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

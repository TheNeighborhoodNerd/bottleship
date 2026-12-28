//! Dashboards in the admin backend (roadmap step 9, f35-f37).
//!
//! One table of dashboards, each row edited in place (like Organizr's
//! lists), and an editing page per dashboard where tiles are added, moved,
//! resized and changed. Every action works with plain forms; the dashboard
//! script adds dragging on top.

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use maud::{Markup, html};

use crate::access::Access;
use crate::auth::{AdminSession, GroupId, GroupInfo, Rank};
use crate::dashboards::{
    Dashboard, DashboardForm, DashboardId, Direction, MAX_DESCRIPTION_CHARS, MAX_HEIGHT,
    MAX_NAME_CHARS, MAX_NOTE_CHARS, MAX_WIDTH, NameRefused, SaveRefused, SecretChange, Tile,
    TileAccess, TileForm, TileId, TileKind, TileRefused, WidgetForm,
};
use crate::web::form::FormAnswers;
use crate::web::pages::admin::table_box;
use crate::web::pages::admin_users::ticked_groups;
use crate::web::pages::common::{
    ADMIN_DASHBOARD, ADMIN_DASHBOARD_DELETE, ADMIN_DASHBOARDS, ADMIN_TILE_ADD, ADMIN_TILE_DELETE,
    ADMIN_TILE_ICON, ADMIN_TILE_MOVE, ADMIN_TILE_SAVE, ADMIN_TILE_SIZE, answer, button_with_value,
    redirect, server_error, with_status,
};
use crate::web::pages::dashboards::{board, dashboard_url};
use crate::web::pages::sign_in_boxes::{
    BoxesByKind, SignInBoxes, boxes_of, sign_in_boxes, sign_in_data, typed_secret,
};
use crate::web::text::Text;
use crate::web::ui::{
    NoticeKind, Problem, Ui, hidden_field, notice, page, problem_list, row_box_name,
    screen_reader_context, secondary_button, submit_button,
};
use crate::web::{Context, Posted, Uploaded, now};
use crate::widgets::Service;

// ----- who can see it ------------------------------------------------------------

/// The choices for a dashboard, narrowest first.
pub(crate) const DASHBOARD_ACCESS: [(&str, Text); 6] = [
    ("admins", Text::AccessAdminsChoice),
    ("super_users", Text::AccessSuperUsersChoice),
    ("power_users", Text::AccessPowerUsersChoice),
    ("signed_in", Text::AccessSignedInChoice),
    ("groups", Text::AccessGroupsChoice),
    ("everyone", Text::DashboardEveryoneChoice),
];

/// The choices for a tile: never wider than its dashboard.
const TILE_ACCESS: [(&str, Text); 6] = [
    ("same", Text::TileSameChoice),
    ("signed_in", Text::AccessSignedInChoice),
    ("power_users", Text::AccessPowerUsersChoice),
    ("super_users", Text::AccessSuperUsersChoice),
    ("groups", Text::AccessGroupsChoice),
    ("admins", Text::AccessAdminsChoice),
];

pub(crate) fn access_word(access: &Access) -> &'static str {
    match access {
        Access::Everyone => "everyone",
        Access::SignedIn => "signed_in",
        Access::RankAndAbove(Rank::SuperUser) => "super_users",
        Access::RankAndAbove(_) => "power_users",
        Access::Groups(_) => "groups",
        Access::Admins => "admins",
    }
}

/// The rule a form asked for. Anything unknown is admins only: a tampered
/// form can only make something narrower.
pub(crate) fn access_from(word: &str, answers: &FormAnswers) -> Access {
    match word {
        "everyone" => Access::Everyone,
        "signed_in" => Access::SignedIn,
        "power_users" => Access::RankAndAbove(Rank::PowerUser),
        "super_users" => Access::RankAndAbove(Rank::SuperUser),
        "groups" => Access::Groups(ticked_groups(answers)),
        _ => Access::Admins,
    }
}

fn tile_access_from(answers: &FormAnswers) -> TileAccess {
    match answer(answers, "access") {
        "same" => TileAccess::Same,
        word => TileAccess::Narrower(access_from(word, answers)),
    }
}

pub(crate) fn groups_of(access: &Access) -> Vec<GroupId> {
    match access {
        Access::Groups(groups) => groups.clone(),
        _ => Vec::new(),
    }
}

/// A drop-down of access choices, labelled for screen readers.
pub(crate) fn access_select(
    ui: &Ui,
    id: &str,
    form: Option<&str>,
    label: Markup,
    options: &[(&'static str, Text)],
    chosen: &str,
) -> Markup {
    html! {
        label.label for=(id) { (label) }
        select.text-input id=(id) name="access" form=[form] {
            @for (value, text) in options {
                option value=(value) selected[*value == chosen] { (ui.t(*text)) }
            }
        }
    }
}

/// Group boxes, unique on the page thanks to `prefix`.
pub(crate) fn group_boxes(
    prefix: &str,
    form: Option<&str>,
    legend: Markup,
    groups: &[GroupInfo],
    ticked: &[GroupId],
) -> Markup {
    html! {
        @if !groups.is_empty() {
            fieldset.row-boxes {
                legend.label { (legend) }
                @for group in groups {
                    @let box_id = format!("{prefix}-group-{}", group.id.get());
                    div.choice {
                        input type="checkbox" id=(box_id) name="group" value=(group.id.get())
                            form=[form] checked[ticked.contains(&group.id)];
                        label for=(box_id) { (group.name) }
                    }
                }
            }
        }
    }
}

fn dashboard_id_from(text: &str) -> Option<DashboardId> {
    text.parse::<i64>().ok().map(DashboardId::new)
}

fn tile_id_from(text: &str) -> Option<TileId> {
    text.parse::<i64>().ok().map(TileId::new)
}

fn editor_url(id: DashboardId, notice: &str) -> String {
    format!("{}?id={}&notice={notice}", ADMIN_DASHBOARD, id.get())
}

fn gone() -> Response {
    redirect("/admin/dashboards?notice=gone")
}

// ----- the table of dashboards -------------------------------------------------------

/// `GET /admin/dashboards`.
pub async fn list(who: AdminSession, context: Context) -> Response {
    let message = match context.query.get("notice") {
        Some("added") => Some((NoticeKind::Done, Text::DashboardAddedNotice)),
        Some("saved") => Some((NoticeKind::Done, Text::DashboardSavedNotice)),
        Some("deleted") => Some((NoticeKind::Done, Text::DashboardDeletedNotice)),
        Some("gone") => Some((NoticeKind::Important, Text::DashboardGoneNotice)),
        _ => None,
    };
    render_list(&who, &context, message, "", &[]).await
}

/// The dashboards table and the add form.
async fn render_list(
    who: &AdminSession,
    context: &Context,
    message: Option<(NoticeKind, Text)>,
    typed_name: &str,
    problems: &[Problem],
) -> Response {
    let (dashboards, groups) = match (
        context.dashboards().all(who).await,
        context.state.auth.groups(who).await,
    ) {
        (Err(error), _) | (_, Err(error)) => return server_error(error),
        (Ok(dashboards), Ok(groups)) => (dashboards, groups),
    };
    let ui = Ui::current();
    let main = html! {
        (problem_list(&ui, problems))
        (crate::web::ui::page_head(&ui, &ui.t(Text::AdminDashboardsTitle), crate::web::ui::PageHead::lead(ui.t(Text::AdminDashboardsIntro)).more(ui.t(Text::AdminDashboardsIntroMore)).id("dashboards-heading")))
        @if let Some((kind, text)) = message {
            (notice(&ui, kind, text))
        }
        p { (crate::web::ui::linked(&ui, Text::DashboardsAppsMoved, crate::web::pages::common::ADMIN_BOARD_APPS)) }
        @if !dashboards.is_empty() {
            (table_box("dashboards-heading", html! {
                table.users.slim.group-rule {
                    thead {
                        tr {
                            th scope="col" { (ui.t(Text::ColumnName)) }
                            th scope="col" { (ui.t(Text::ColumnWhoCanSee)) }
                            th scope="col" { (ui.t(Text::ColumnWhere)) }
                            th scope="col" { (ui.t(Text::ColumnActions)) }
                        }
                    }
                    tbody {
                        @for dashboard in &dashboards {
                            (dashboard_row(&ui, dashboard, &groups))
                        }
                    }
                }
            }))
        } @else {
            (crate::web::ui::empty_state(&ui, Text::AdminDashboardsNone, Text::AdminDashboardsNoneHow, Some("#dashboard-add")))
            (crate::web::ui::import_link(&ui.t(Text::HomepageImportLink), &[crate::web::pages::common::ADMIN_IMPORT, "?from=homarr"].concat()))
        }
        (crate::web::ui::section(&ui, "dashboard-add", Text::AddDashboardHeading, None, html! {
            form method="post" action=(ADMIN_DASHBOARDS) novalidate {
                (hidden_field("add", "1"))
                (crate::web::ui::text_field(&ui, &crate::web::ui::TextField {
                    name: "name",
                    label: Text::DashboardNameLabel,
                    hint: Some(Text::DashboardNameHint { max: MAX_NAME_CHARS }),
                    value: typed_name,
                    problem: crate::web::pages::common::problem_for(problems, "name"),
                    autocomplete: "off",
                    input: crate::web::ui::InputKind::Text,
                }))
                (submit_button(&ui, Text::AddDashboardButton))
            }
        }))
    };
    page(&ui, Text::AdminDashboardsTitle, !problems.is_empty(), main)
}

fn dashboard_row(ui: &Ui, dashboard: &Dashboard, groups: &[GroupInfo]) -> Markup {
    let id = dashboard.id.get();
    let form = format!("dash-{id}");
    let name_id = format!("dash-{id}-name");
    let home_id = format!("dash-{id}-home");
    html! {
        tr {
            th scope="row" {
                label.visually-hidden for=(name_id) { (row_box_name(ui, Text::ColumnName, &dashboard.name)) }
                input.text-input id=(name_id) type="text" name="name" value=(dashboard.name) form=(form);
            }
            td {
                (access_select(ui, &format!("dash-{id}-access"), Some(&form),
                    html! { span.visually-hidden { (row_box_name(ui, Text::ColumnWhoCanSee, &dashboard.name)) } },
                    &DASHBOARD_ACCESS, access_word(&dashboard.access)))
                // Shown while "people in the groups" is chosen (CSS).
                (group_boxes(&form, Some(&form),
                    html! { span.visually-hidden { (row_box_name(ui, Text::ColumnGroups, &dashboard.name)) } },
                    groups, &groups_of(&dashboard.access)))
            }
            td {
                div.choice {
                    input type="checkbox" id=(home_id) name="home_only" value="1" form=(form)
                        checked[dashboard.home_only];
                    label for=(home_id) { (ui.t(Text::HomeOnlyLabel)) }
                }
            }
            td.users-actions {
                // Shown once something in the row changed (shell.js).
                form.row-form id=(form) method="post" action=(ADMIN_DASHBOARDS) {
                    (hidden_field("id", &id.to_string()))
                    button.button.button-secondary type="submit" {
                        (ui.t(Text::SaveRowButton))
                        (screen_reader_context(ui, Text::ForName, &dashboard.name))
                    }
                }
                (' ')
                a.button.button-secondary href=(format!("{}?id={id}", ADMIN_DASHBOARD)) {
                    (ui.t(Text::EditTilesLink))
                    (screen_reader_context(ui, Text::ForName, &dashboard.name))
                }
                (' ')
                details.users-menu name="users-menu" {
                    summary title=(ui.t(Text::UsersMenuLabel)) {
                        span aria-hidden="true" { (crate::web::pages::admin_users::MENU_DOTS) }
                        span.visually-hidden { (row_box_name(ui, Text::UsersMenuLabel, &dashboard.name)) }
                    }
                    ul {
                        li { a href=(dashboard_url(dashboard.id)) {
                            (ui.t(Text::OpenDashboardLink))
                            (screen_reader_context(ui, Text::ForName, &dashboard.name))
                        } }
                        li { a.users-delete href=(format!("{}?id={id}", ADMIN_DASHBOARD_DELETE)) {
                            (ui.t(Text::DeleteDashboardLink))
                            (screen_reader_context(ui, Text::ForName, &dashboard.name))
                        } }
                    }
                }
            }
        }
    }
}

fn name_problem(refused: NameRefused) -> Problem {
    Problem {
        field: "name",
        text: match refused {
            NameRefused::Missing => Text::DashboardNameMissing,
            NameRefused::TooLong => Text::DashboardNameTooLong {
                max: MAX_NAME_CHARS,
            },
        },
    }
}

/// `POST /admin/dashboards`: adds a dashboard (`add=1`) or saves one row.
/// Showing a dashboard to everyone, even people who aren't signed in, asks
/// first.
pub async fn save(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let dashboards = context.dashboards();
    if answer(&answers, "add") == "1" {
        let name = answer(&answers, "name");
        return match dashboards.add(&who, name, context.from, now()).await {
            Err(error) => server_error(error),
            Ok(Ok(id)) => redirect(&editor_url(id, "added")),
            Ok(Err(refused)) => {
                render_list(&who, &context, None, name, &[name_problem(refused)]).await
            }
        };
    }
    let Some(id) = dashboard_id_from(answer(&answers, "id")) else {
        return gone();
    };
    let access = access_from(answer(&answers, "access"), &answers);
    let form = DashboardForm {
        name: answer(&answers, "name").to_string(),
        access,
        home_only: answer(&answers, "home_only") == "1",
    };
    if form.access == Access::Everyone && answer(&answers, "public_ok") != "1" {
        return confirm_public(&form, id);
    }
    match dashboards.save(&who, id, form, context.from, now()).await {
        Err(error) => server_error(error),
        Ok(Ok(true)) => redirect("/admin/dashboards?notice=saved"),
        Ok(Ok(false)) => gone(),
        Ok(Err(SaveRefused::AdminsMachineTile(title))) => admins_machine_refused(&title),
        Ok(Err(SaveRefused::Name(refused))) => {
            render_list(
                &who,
                &context,
                None,
                "",
                &[Problem {
                    field: "dashboards-heading",
                    ..name_problem(refused)
                }],
            )
            .await
        }
    }
}

/// Why a Co-Admin can't change who sees this dashboard: one of its tiles
/// shows the Admin's machine to more than admins (step 45e).
fn admins_machine_refused(title: &str) -> Response {
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::DashboardMachineTileTitle)) }
        p { (ui.t_with(Text::DashboardMachineTileBody, title)) }
        p { a href=(ADMIN_DASHBOARDS) { (ui.t(Text::AdminDashboardsTitle)) } }
    };
    with_status(
        StatusCode::CONFLICT,
        page(&ui, Text::DashboardMachineTileTitle, true, main),
    )
}

/// The warning before a dashboard is shown to people who aren't signed in.
fn confirm_public(form: &DashboardForm, id: DashboardId) -> Response {
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::PublicDashboardTitle)) }
        p { strong { (form.name) } }
        (notice(&ui, NoticeKind::Important, Text::PublicDashboardBody))
        form method="post" action=(ADMIN_DASHBOARDS) {
            (hidden_field("id", &id.get().to_string()))
            (hidden_field("name", &form.name))
            (hidden_field("access", "everyone"))
            @if form.home_only { (hidden_field("home_only", "1")) }
            (hidden_field("public_ok", "1"))
            (submit_button(&ui, Text::ConfirmPublicButton))
        }
        p { a href=(ADMIN_DASHBOARDS) { (ui.t(Text::CancelLink)) } }
    };
    page(&ui, Text::PublicDashboardTitle, false, main)
}

/// `GET /admin/dashboards/delete?id=3`: asks first.
pub async fn confirm_delete(who: AdminSession, context: Context) -> Response {
    let Some(id) = context.query.get("id").and_then(dashboard_id_from) else {
        return gone();
    };
    let dashboard = match context.dashboards().get(&who, id).await {
        Err(error) => return server_error(error),
        Ok(None) => return gone(),
        Ok(Some(dashboard)) => dashboard,
    };
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::DeleteDashboardTitle)) }
        p { strong { (dashboard.name) } }
        p { (ui.t(Text::DeleteDashboardBody { tiles: dashboard.tiles.len() })) }
        (button_with_value(&ui, ADMIN_DASHBOARD_DELETE, "id", &id.get().to_string(), Text::ConfirmDeleteDashboardButton, None))
        p { a href=(ADMIN_DASHBOARDS) { (ui.t(Text::CancelLink)) } }
    };
    page(&ui, Text::DeleteDashboardTitle, false, main)
}

/// `POST /admin/dashboards/delete`.
pub async fn delete(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = dashboard_id_from(answer(&answers, "id")) else {
        return gone();
    };
    match context
        .dashboards()
        .delete(&who, id, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(true) => redirect("/admin/dashboards?notice=deleted"),
        Ok(false) => gone(),
    }
}

/// `POST /admin/dashboards/refresh`: reads every connected item again soon
/// (Homarr's refresh button), then back to the board. Rounds asked for
/// close together are one round, so it can't be used to hammer an app.
pub async fn refresh(_who: AdminSession, posted: Posted) -> Response {
    let Posted { answers, .. } = posted;
    let Some(id) = dashboard_id_from(answer(&answers, "board")) else {
        return gone();
    };
    crate::widgets::read_soon();
    redirect(&dashboard_url(id))
}

// ----- one dashboard's tiles -----------------------------------------------------------

/// `GET /admin/dashboard?id=3`: the editing page.
pub async fn edit(who: AdminSession, context: Context) -> Response {
    let Some(id) = context.query.get("id").and_then(dashboard_id_from) else {
        return gone();
    };
    let message = match context.query.get("notice") {
        Some("added") => Some((NoticeKind::Done, Text::DashboardAddedNotice)),
        Some("tile_added") => Some((NoticeKind::Done, Text::TileAddedNotice)),
        Some("tile_added_private") => Some((NoticeKind::Important, Text::TileAddedPrivateNotice)),
        Some("tile_added_machine_private") => {
            Some((NoticeKind::Important, Text::TileAddedMachinePrivateNotice))
        }
        Some("tile_saved") => Some((NoticeKind::Done, Text::TileSavedNotice)),
        Some("tile_deleted") => Some((NoticeKind::Done, Text::TileDeletedNotice)),
        _ => None,
    };
    render_editor(&who, &context, id, message, &FormAnswers::default(), &[]).await
}

/// What the dashboard editor needs besides the dashboard: the groups for
/// "who can see this tile", and the integrations a widget can use
/// (step 31: key and name, those available and on).
pub struct Editing<'a> {
    pub groups: &'a [GroupInfo],
    pub apps: &'a [(String, String)],
    /// Those of them that sign in with a name and a password (#677).
    pub boxes: &'a BoxesByKind,
    /// The machines a server health tile can show: id and name.
    pub machines: &'a [(String, String)],
    /// The board places its items by its layouts (step 64), so moving and
    /// resizing are done on the board, not here (#382).
    pub laid_out: bool,
    /// The board being edited.
    pub dashboard: DashboardId,
}

async fn render_editor(
    who: &AdminSession,
    context: &Context,
    id: DashboardId,
    message: Option<(NoticeKind, Text)>,
    typed: &FormAnswers,
    problems: &[Problem],
) -> Response {
    let (dashboard, groups) = match (
        context.dashboards().get(who, id).await,
        context.state.auth.groups(who).await,
    ) {
        (Err(error), _) | (_, Err(error)) => return server_error(error),
        (Ok(None), _) => return gone(),
        (Ok(Some(dashboard)), Ok(groups)) => (dashboard, groups),
    };
    let on: Vec<_> = match crate::integrations::registry::list(&context.state.db).await {
        Err(error) => return server_error(error),
        Ok(list) => list.into_iter().filter(|item| item.on).collect(),
    };
    let boxes: BoxesByKind = {
        let ui = Ui::current();
        on.iter()
            .map(|item| {
                let boxes = boxes_of(&ui, &item.integration);
                (item.integration.key.clone(), boxes)
            })
            .collect()
    };
    let apps: Vec<(String, String)> = on
        .into_iter()
        .map(|item| (item.integration.key, item.integration.name))
        .collect();
    let machines: Vec<(String, String)> = match context.state.db.read(crate::machines::list).await {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok(list) => list
            .into_iter()
            .map(|machine| (machine.id, machine.name))
            .collect(),
    };
    let connected: Vec<Connected> = match context.state.connections().list().await {
        Err(error) => return server_error(error),
        Ok(list) => list
            .into_iter()
            .filter(|connection| apps.iter().any(|(key, _)| *key == connection.kind))
            .map(|connection| Connected {
                id: connection.id,
                name: connection.name,
                address: connection.address,
                kind: connection.kind,
            })
            .collect(),
    };
    let laid_out = match context.dashboards().shape(id).await {
        Err(error) => return server_error(error),
        Ok(shape) => !shape.layouts.is_empty() && !shape.tabs.is_empty(),
    };
    let editing = Editing {
        groups: &groups,
        apps: &apps,
        boxes: &boxes,
        machines: &machines,
        laid_out,
        dashboard: id,
    };
    let ui = Ui::current();
    // As on Settings, Apps: a two-box app's key problems point to the name.
    let two_boxes = boxes
        .get(answer(typed, "service"))
        .is_some_and(|app| app.first_box() == "secret_name");
    let listed: Vec<Problem> = problems
        .iter()
        .map(|problem| Problem {
            field: if two_boxes && problem.field == "new-secret" {
                "new-secret_name"
            } else {
                problem.field
            },
            text: problem.text,
        })
        .collect();
    let main = html! {
        p { a href=(ADMIN_DASHBOARDS) { (ui.t(Text::AdminDashboardsTitle)) } }
        (problem_list(&ui, &listed))
        h1 { (dashboard.name) }
        (sign_in_data(editing.boxes))
        @if let Some((kind, text)) = message {
            (notice(&ui, kind, text))
        }
        p { (ui.t(Text::EditDashboardIntro)) }
        p { a href=(dashboard_url(id)) { (ui.t(Text::OpenDashboardLink)) } }
        (delete_link(&ui, id, &dashboard.name))
        details.add-tile
            open[dashboard.tiles.is_empty() || !problems.is_empty() || !answer(typed, "show_boxes").is_empty()] {
            summary { (ui.t(Text::AddTileHeading)) }
            (add_tile_form(&ui, &dashboard, &editing, &connected, typed))
        }
        (board(&ui, &dashboard, Some(&editing)))
        script src=(crate::web::assets::TILE_FORM_SCRIPT_PATH) defer {}
    };
    page(&ui, Text::EditDashboardTitle, !problems.is_empty(), main)
}

/// The way to delete this dashboard: to the page that asks first.
pub(super) fn delete_link(ui: &Ui, id: DashboardId, name: &str) -> Markup {
    html! {
        p { a href=(format!("{}?id={}", ADMIN_DASHBOARD_DELETE, id.get())) {
            (ui.t(Text::DeleteDashboardLink))
            (screen_reader_context(ui, Text::ForName, name))
        } }
    }
}

fn number_select(id: &str, name: &'static str, max: u8, chosen: u8) -> Markup {
    html! {
        select.text-input.size-select id=(id) name=(name) {
            @for number in 1..=max {
                option value=(number) selected[number == chosen] { (number) }
            }
        }
    }
}

/// An app connected under Settings, Apps, offered on the Add a tile form.
struct Connected {
    id: i64,
    name: String,
    address: String,
    kind: String,
}

fn add_tile_form(
    ui: &Ui,
    dashboard: &Dashboard,
    editing: &Editing<'_>,
    connected: &[Connected],
    typed: &FormAnswers,
) -> Markup {
    let groups = editing.groups;
    let kind = TileKind::from_key(answer(typed, "kind")).unwrap_or(TileKind::App);
    html! {
        form.add-tile-form method="post" action=(ADMIN_TILE_ADD) novalidate {
            (hidden_field("dashboard", &dashboard.id.get().to_string()))
            fieldset.field {
                legend.label { (ui.t(Text::TileKindLegend)) }
                div.choices {
                    @for option in TileKind::ALL.into_iter().filter(|kind| kind.on_admin_form() && (*kind != TileKind::Machine || ui.shell.ghostship.paired)) {
                        @let id = format!("kind-{}", option.key());
                        div.choice {
                            input type="radio" id=(id) name="kind" value=(option.key()) checked[option == kind];
                            label for=(id) { (ui.t(kind_name(option))) }
                        }
                    }
                }
            }
            div.field {
                label.label for="title" { (ui.t(Text::TileTitleLabel)) }
                input.text-input #title type="text" name="title" value=(answer(typed, "title")) autocomplete="off";
            }
            div.field data-part="address" {
                label.label for="address" { (ui.t(Text::TileAddressLabel)) }
                p.hint #address-hint { (ui.t(Text::TileAddressHint)) }
                input.text-input #address type="url" name="address" value=(answer(typed, "address"))
                    aria-describedby="address-hint" autocomplete="off" spellcheck="false";
            }
            div.field data-part="description" {
                label.label for="description" { (ui.t(Text::TileDescriptionLabel)) }
                input.text-input #description type="text" name="description" value=(answer(typed, "description"))
                    maxlength=(MAX_DESCRIPTION_CHARS) autocomplete="off";
            }
            div.field data-part="body" {
                label.label for="body" { (ui.t(Text::TileNoteLabel)) }
                p.hint #body-hint { (ui.t(Text::TileNoteHint { max: MAX_NOTE_CHARS })) }
                textarea.text-input #body name="body" rows="4" aria-describedby="body-hint" { (answer(typed, "body")) }
            }
            (widget_fields(ui, "new", Service::from_key(answer(typed, "service")).as_ref(), (editing.apps, editing.boxes), answer(typed, "fetch_from"), false, (connected, answer(typed, "connection"))))
            div data-part="machine" {
                (machine_field(ui, "machine", editing.machines, answer(typed, "machine")))
            }
            div.field.size-fields {
                label.label for="width" { (ui.t(Text::TileWidthLabel)) }
                (number_select("width", "width", MAX_WIDTH, 1))
                label.label for="height" { (ui.t(Text::TileHeightLabel)) }
                select.text-input.size-select id="height" name="height" {
                    option value="0" selected { (ui.t(Text::TileHeightAutomatic)) }
                    @for number in 1..=MAX_HEIGHT {
                        option value=(number) { (number) }
                    }
                }
            }
            div.field {
                (access_select(ui, "access", None, html! { (ui.t(Text::TileAccessLegend)) }, &TILE_ACCESS, "same"))
            }
            (group_boxes("new", None, html! { (ui.t(Text::GroupsLegend)) }, groups, &[]))
            (submit_button(ui, Text::AddTileButton))
            // Without scripts nothing changes until the form is sent.
            noscript {
                (' ')
                button.button.button-secondary type="submit" name="show_boxes" value="1" {
                    (ui.t(Text::SignInShowBoxes))
                }
            }
        }
    }
}

/// One word for a tile's kind, shown on it while editing.
fn kind_short_name(kind: TileKind) -> Text {
    match kind {
        TileKind::App => Text::TileKindAppShort,
        TileKind::Link => Text::TileKindLinkShort,
        TileKind::Note => Text::TileKindNoteShort,
        TileKind::Heading => Text::TileKindHeadingShort,
        TileKind::Clock => Text::TileKindClockShort,
        TileKind::Widget => Text::TileKindWidgetShort,
        TileKind::Machine => Text::TileKindMachineShort,
        TileKind::Bookmarks => Text::TileKindBookmarksShort,
        TileKind::Countdown => Text::TileKindCountdownShort,
        TileKind::Timer => Text::TileKindTimerShort,
        TileKind::Frame => Text::TileKindFrameShort,
        TileKind::Weather => Text::TileKindWeather,
        TileKind::Feeds => Text::TileKindFeeds,
        TileKind::Calendar => Text::TileKindCalendar,
        TileKind::MediaServer => Text::TileKindMediaServer,
        TileKind::Downloads => Text::TileKindDownloads,
        TileKind::MediaMissing => Text::TileKindMediaMissing,
        TileKind::Latest => Text::TileKindLatest,
        TileKind::Cameras => Text::TileKindCameras,
        TileKind::DnsHole => Text::TileKindDnsHole,
        TileKind::Requests => Text::TileKindRequests,
        TileKind::Indexers => Text::TileKindIndexers,
        TileKind::AppNews => Text::TileKindAppNews,
        TileKind::AirQuality => Text::TileKindAirQuality,
        TileKind::VisitorMap => Text::TileKindVisitorMap,
        TileKind::Video => Text::TileKindVideo,
        TileKind::Checks => Text::TileKindChecks,
        TileKind::Machines => Text::TileKindMachines,
        TileKind::Containers => Text::TileKindContainers,
        TileKind::Alerts => Text::TileKindAlerts,
        TileKind::Graph => Text::TileKindGraph,
    }
}

pub fn kind_name(kind: TileKind) -> Text {
    match kind {
        TileKind::App => Text::TileKindApp,
        TileKind::Link => Text::TileKindLink,
        TileKind::Note => Text::TileKindNote,
        TileKind::Heading => Text::TileKindHeading,
        TileKind::Clock => Text::TileKindClock,
        TileKind::Widget => Text::TileKindWidget,
        TileKind::Machine => Text::TileKindMachine,
        TileKind::Bookmarks => Text::TileKindBookmarks,
        TileKind::Countdown => Text::TileKindCountdown,
        TileKind::Timer => Text::TileKindTimer,
        TileKind::Frame => Text::TileKindFrame,
        TileKind::Weather => Text::TileKindWeather,
        TileKind::Feeds => Text::TileKindFeeds,
        TileKind::Calendar => Text::TileKindCalendar,
        TileKind::MediaServer => Text::TileKindMediaServer,
        TileKind::Downloads => Text::TileKindDownloads,
        TileKind::MediaMissing => Text::TileKindMediaMissing,
        TileKind::Latest => Text::TileKindLatest,
        TileKind::Cameras => Text::TileKindCameras,
        TileKind::DnsHole => Text::TileKindDnsHole,
        TileKind::Requests => Text::TileKindRequests,
        TileKind::Indexers => Text::TileKindIndexers,
        TileKind::AppNews => Text::TileKindAppNews,
        TileKind::AirQuality => Text::TileKindAirQuality,
        TileKind::VisitorMap => Text::TileKindVisitorMap,
        TileKind::Video => Text::TileKindVideo,
        TileKind::Checks => Text::TileKindChecks,
        TileKind::Machines => Text::TileKindMachines,
        TileKind::Containers => Text::TileKindContainers,
        TileKind::Alerts => Text::TileKindAlerts,
        TileKind::Graph => Text::TileKindGraph,
    }
}

/// The admin's tools on one tile: move, resize, change, delete. Plain
/// forms; the script adds a drag handle and a resize corner on top.
pub fn tile_controls(ui: &Ui, editing: &Editing<'_>, tile: &Tile) -> Markup {
    let all_groups = editing.groups;
    let id = tile.id.get();
    let prefix = format!("t{id}");
    let (access, groups) = match &tile.access {
        TileAccess::Same => ("same", Vec::new()),
        TileAccess::Narrower(rule) => (access_word(rule), groups_of(rule)),
    };
    html! {
        div.tile-tools {
            p.tile-kind { (ui.t(kind_short_name(tile.kind))) }
            @if let Some(problem) = tile.widget.as_ref().and_then(|widget| widget.problem.as_ref()) {
                div.widget-problem {
                    p { strong { (ui.t(Text::WidgetLastTryLabel)) } }
                    p { (ui.t(problem.text())) }
                    @if let Some(detail) = problem.detail() {
                        p { code { (detail) } }
                    }
                }
            }
            @if tile.kind == TileKind::Machine && tile.machine_id.is_none() {
                div.widget-problem {
                    p { (ui.t(Text::MachineTileGoneAdmin)) }
                }
            }
            @if !editing.laid_out {
                button.drag-handle type="button" tabindex="-1" aria-hidden="true" title=(ui.t(Text::DragHandleLabel)) { "⠿" }
            }
            @if tile.kind.takes_icon() {
                p {
                    a href=([ADMIN_TILE_ICON, "?id=", &id.to_string()].concat()) {
                        (ui.t(Text::TileChooseIcon))
                        (screen_reader_context(ui, Text::ForName, &tile.title))
                    }
                }
            }
            @if tile.kind == TileKind::Widget {
                p {
                    a href=([crate::web::pages::common::ADMIN_TILE_HISTORY, "?id=", &id.to_string()].concat()) {
                        (crate::history::words::LINK)
                        (screen_reader_context(ui, Text::ForName, &tile.title))
                    }
                }
            }
            @if editing.laid_out {
                p {
                    (ui.t(Text::TileArrangeOnBoard))
                    (' ')
                    a href=(format!("{}&edit=1", crate::web::pages::dashboards::dashboard_url(editing.dashboard))) {
                        (ui.t(Text::BoardEditModeLink))
                    }
                }
            } @else {
                form method="post" action=(ADMIN_TILE_MOVE) {
                    (hidden_field("id", &id.to_string()))
                    button.button.button-secondary type="submit" name="direction" value="earlier" {
                        (ui.t(Text::MoveEarlierButton))
                        (screen_reader_context(ui, Text::ForName, &tile.title))
                    }
                    button.button.button-secondary type="submit" name="direction" value="later" {
                        (ui.t(Text::MoveLaterButton))
                        (screen_reader_context(ui, Text::ForName, &tile.title))
                    }
                }
                form.size-fields method="post" action=(ADMIN_TILE_SIZE) {
                    (hidden_field("id", &id.to_string()))
                    label for=(format!("{prefix}-width")) { (ui.t(Text::TileWidthLabel)) }
                    (number_select(&format!("{prefix}-width"), "width", MAX_WIDTH, tile.width))
                    label for=(format!("{prefix}-height")) { (ui.t(Text::TileHeightLabel)) }
                    (number_select(&format!("{prefix}-height"), "height", MAX_HEIGHT, tile.height))
                    button.button.button-secondary type="submit" {
                        (ui.t(Text::SetSizeButton))
                        (screen_reader_context(ui, Text::ForName, &tile.title))
                    }
                }
            }
            details {
                summary {
                    (ui.t(Text::EditTileSummary))
                    (screen_reader_context(ui, Text::ForName, &tile.title))
                }
                form method="post" action=(ADMIN_TILE_SAVE) novalidate {
                    (hidden_field("id", &id.to_string()))
                    div.field {
                        label.label for=(format!("{prefix}-title")) { (ui.t(Text::TileTitleLabel)) }
                        input.text-input id=(format!("{prefix}-title")) type="text" name="title" value=(tile.title);
                    }
                    @if tile.kind.has_address() {
                        div.field {
                            label.label for=(format!("{prefix}-address")) { (ui.t(Text::TileAddressLabel)) }
                            input.text-input id=(format!("{prefix}-address")) type="url" name="address"
                                value=(tile.address) spellcheck="false";
                        }
                    }
                    @if tile.kind == TileKind::App {
                        div.field {
                            label.label for=(format!("{prefix}-description")) { (ui.t(Text::TileDescriptionLabel)) }
                            input.text-input id=(format!("{prefix}-description")) type="text" name="description"
                                value=(tile.body) maxlength=(MAX_DESCRIPTION_CHARS) autocomplete="off";
                        }
                    }
                    @if tile.kind == TileKind::Note {
                        div.field {
                            label.label for=(format!("{prefix}-body")) { (ui.t(Text::TileNoteLabel)) }
                            textarea.text-input id=(format!("{prefix}-body")) name="body" rows="4" { (tile.body) }
                        }
                    }
                    @if let Some(widget) = &tile.widget {
                        div.field {
                            label.label for=(format!("{prefix}-address")) { (ui.t(Text::TileAddressLabel)) }
                            input.text-input id=(format!("{prefix}-address")) type="url" name="address"
                                value=(tile.address) spellcheck="false";
                        }
                        (widget_fields(ui, &prefix, Some(&widget.service), (editing.apps, editing.boxes), &widget.fetch_from, widget.has_secret, (&[], "")))
                    }
                    @if tile.kind == TileKind::Machine {
                        (machine_field(ui, &format!("{prefix}-machine"), editing.machines, tile.machine_id.as_deref().unwrap_or("")))
                    }
                    (hidden_field("width", &tile.width.to_string()))
                    (hidden_field("height", &tile.height.to_string()))
                    div.field {
                        (access_select(ui, &format!("{prefix}-access"), None, html! { (ui.t(Text::TileAccessLegend)) }, &TILE_ACCESS, access))
                    }
                    (group_boxes(&prefix, None, html! { (ui.t(Text::GroupsLegend)) }, all_groups, &groups))
                    (submit_button(ui, Text::SaveTileButton))
                }
                form method="post" action=(ADMIN_TILE_DELETE) {
                    (hidden_field("id", &id.to_string()))
                    (secondary_button(ui, Text::DeleteTileButton, Some((Text::ForName, &tile.title))))
                }
            }
            @if !editing.laid_out {
                span.resize-handle aria-hidden="true" title=(ui.t(Text::ResizeHandleLabel)) {}
            }
        }
    }
}

/// The tile as typed; `Err` when two boxes can't be joined.
fn tile_form(answers: &FormAnswers, kind: TileKind) -> Result<TileForm, Text> {
    // With a connected app picked, its saved key is used and the boxes are
    // hidden: whatever stays in them isn't looked at.
    let secret = if kind == TileKind::Widget && answer(answers, "connection").is_empty() {
        typed_secret(answers, answer(answers, "service"))?
    } else {
        String::new()
    };
    let number = |name: &str, default: u8| answer(answers, name).parse::<u8>().unwrap_or(default);
    Ok(TileForm {
        kind,
        title: answer(answers, "title").to_string(),
        address: answer(answers, "address").to_string(),
        // An app's description (#528) is typed in its own box.
        body: if kind == TileKind::App {
            answer(answers, "description").to_string()
        } else {
            answer(answers, "body").to_string()
        },
        width: number("width", 1),
        height: number("height", 1),
        access: tile_access_from(answers),
        widget: (kind == TileKind::Widget).then(|| WidgetForm {
            service: Service::from_key(answer(answers, "service")),
            fetch_from: answer(answers, "fetch_from").to_string(),
            secret: if secret.is_empty() {
                SecretChange::Keep
            } else {
                SecretChange::Set(secret)
            },
            // Only the add form offers a pick; `add_tile` sets it.
            connection: None,
        }),
        machine: (kind == TileKind::Machine).then(|| answer(answers, "machine").to_string()),
    })
}

/// Which machine a server health tile shows, on the add and edit forms.
fn machine_field(ui: &Ui, id: &str, machines: &[(String, String)], chosen: &str) -> Markup {
    let hint = format!("{id}-hint");
    html! {
        div.field {
            label.label for=(id) { (ui.t(Text::TileMachineLabel)) }
            p.hint id=(hint) {
                (ui.t(if machines.is_empty() { Text::TileMachineNone } else { Text::TileMachineHint }))
            }
            select.text-input id=(id) name="machine" aria-describedby=(hint) {
                option value="" selected[chosen.is_empty()] { "—" }
                @for (machine, name) in machines {
                    option value=(machine) selected[machine == chosen] { (name) }
                }
            }
        }
    }
}

/// A widget's settings on the add and edit forms: which app, where Bottleship
/// reads it from, and its key (never shown back: a saved one is only said
/// to be there).
fn widget_fields(
    ui: &Ui,
    prefix: &str,
    service: Option<&Service>,
    (apps, boxes): (&[(String, String)], &BoxesByKind),
    fetch_from: &str,
    has_secret: bool,
    (connected, chosen): (&[Connected], &str),
) -> Markup {
    // The app the list starts on.
    let picked = service
        .map(Service::key)
        .or_else(|| apps.first().map(|(key, _)| key.as_str()))
        .unwrap_or_default();
    let service_list = format!("{prefix}-service");
    let id = |name: &str| format!("{prefix}-{name}");
    html! {
        fieldset.field.widget-fields {
            legend.label { (ui.t(Text::WidgetSettingsLegend)) }
            @if !connected.is_empty() {
                div.field {
                    label.label for=(id("connection")) { (ui.t(Text::TileConnectionLabel)) }
                    p.hint id=(id("connection-hint")) { (ui.t(Text::TileConnectionHint)) }
                    select.text-input id=(id("connection")) name="connection" aria-describedby=(id("connection-hint")) {
                        option value="" { (ui.t(Text::TileConnectionNone)) }
                        @for app in connected {
                            option value=(app.id) data-app=(app.kind) selected[app.id.to_string() == chosen] {
                                (app.name) (' ') ('(') (app.address) (')')
                            }
                        }
                    }
                }
            }
            div.field {
                label.label for=(id("service")) { (ui.t(Text::WidgetServiceLabel)) }
                select.text-input id=(id("service")) name="service" {
                    @if let Some(current) = service
                        && !apps.iter().any(|(key, _)| key == current.key())
                    {
                        option value=(current.key()) selected {
                            (current.key()) (' ') (ui.t(Text::IntegrationUnavailableOption))
                        }
                    }
                    @for (key, name) in apps {
                        option value=(key) selected[service.is_some_and(|chosen| chosen.key() == key)] { (name) }
                    }
                }
            }
            div.field data-part="typed" {
                label.label for=(id("fetch_from")) { (ui.t(Text::WidgetFetchFromLabel)) }
                p.hint id=(id("fetch_from-hint")) { (ui.t(Text::WidgetFetchFromHint)) (' ') (ui.t(Text::WidgetConnectionHint)) }
                input.text-input id=(id("fetch_from")) type="url" name="fetch_from" value=(fetch_from)
                    aria-describedby=(id("fetch_from-hint")) autocomplete="off" spellcheck="false";
            }
            div data-part="typed" {
                (sign_in_boxes(ui, &SignInBoxes {
                    boxes,
                    chosen: picked,
                    from: Some(&service_list),
                    prefix: &[prefix, "-"].concat(),
                    saved: has_secret,
                    problem: None,
                }))
            }
        }
    }
}

pub(super) fn tile_problems(refused: &[TileRefused], field: &'static str) -> Vec<Problem> {
    refused
        .iter()
        .map(|refused| {
            let (own_field, text) = match refused {
                TileRefused::TitleMissing => ("title", Text::TileTitleMissing),
                TileRefused::TitleTooLong => (
                    "title",
                    Text::TileTitleTooLong {
                        max: MAX_NAME_CHARS,
                    },
                ),
                TileRefused::AddressMissing => ("address", Text::TileAddressMissing),
                TileRefused::AddressNotWeb => ("address", Text::TileAddressNotWeb),
                TileRefused::NoteTooLong => (
                    "body",
                    Text::TileNoteTooLong {
                        max: MAX_NOTE_CHARS,
                    },
                ),
                TileRefused::ServiceMissing => ("new-service", Text::TileServiceMissing),
                TileRefused::FetchFromNotPlain => ("new-fetch_from", Text::TileFetchFromNotPlain),
                TileRefused::FetchFromCharacter(character) => (
                    "new-fetch_from",
                    Text::AddressCharacterRefused {
                        character: *character,
                    },
                ),
                TileRefused::SecretMissing => ("new-secret", Text::TileSecretMissing),
                TileRefused::SecretOdd => ("new-secret", Text::TileSecretOdd),
                TileRefused::SecretNeededAgain => ("new-secret", Text::TileSecretNeededAgain),
                TileRefused::SharedConnectionKey => ("new-secret", Text::TileSharedConnectionKey),
                TileRefused::ConnectionOtherApp => ("new-connection", Text::TileConnectionOtherApp),
                TileRefused::FetchFromForbidden => ("new-fetch_from", Text::TileFetchFromForbidden),
                TileRefused::AddressForbidden => ("address", Text::TileAddressForbidden),
                TileRefused::NotLookedUp => ("address", Text::TileAddressNotLookedUp),
                TileRefused::WidgetNeedsTwoStep => ("new-service", Text::TileWidgetNeedsTwoStep),
                TileRefused::MachineMissing => ("machine", Text::TileMachineMissing),
                TileRefused::MachineHigherRank => ("access", Text::TileMachineHigherRank),
            };
            Problem {
                field: if field.is_empty() { own_field } else { field },
                text,
            }
        })
        .collect()
}

/// Whether this admin signed in with two-factor.
fn two_step(context: &Context) -> bool {
    matches!(context.session, Some(crate::auth::Session::TwoStepAdmin(_)))
}

/// `POST /admin/dashboard/tile/add`.
pub async fn add_tile(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = dashboard_id_from(answer(&answers, "dashboard")) else {
        return gone();
    };
    let Some(kind) = TileKind::from_key(answer(&answers, "kind")) else {
        return redirect(&editor_url(id, ""));
    };
    // Without scripts: the form again, with the boxes of the app picked.
    if !answer(&answers, "show_boxes").is_empty() {
        return render_editor(&who, &context, id, None, &answers, &[]).await;
    }
    let mut form = match tile_form(&answers, kind) {
        Ok(form) => form,
        Err(text) => {
            let problem = Problem {
                field: "new-secret",
                text,
            };
            return render_editor(&who, &context, id, None, &answers, &[problem]).await;
        }
    };
    // A connected app gives its own address; its saved key is then used.
    let mut chosen = answer(&answers, "connection").to_string();
    // Typed once (0.0.7): with no app picked and no address or key typed, the
    // one set up under Apps is used. With several of that app, only the one at
    // the typed Address: never a guess at whose numbers are shown.
    if chosen.is_empty()
        && let Some(widget) = &form.widget
        && widget.fetch_from.trim().is_empty()
        && matches!(widget.secret, SecretChange::Keep)
        && let Some(service) = &widget.service
    {
        let list = match context.state.connections().list().await {
            Err(error) => return server_error(error),
            Ok(list) => list,
        };
        let same: Vec<_> = list
            .iter()
            .filter(|app| app.kind == service.key())
            .collect();
        match same.as_slice() {
            [] => {}
            [only] => chosen = only.id.to_string(),
            several => {
                let kept = |address: &str| {
                    crate::fetch::AppAddress::parse_connection(address)
                        .map(|address| address.to_string())
                };
                let typed = kept(&form.address);
                let mut there = several
                    .iter()
                    .filter(|app| typed.is_some() && kept(&app.address) == typed);
                match (there.next(), there.next()) {
                    (Some(app), None) => chosen = app.id.to_string(),
                    _ => {
                        let problem = Problem {
                            field: "new-connection",
                            text: Text::TileConnectionPick,
                        };
                        return render_editor(&who, &context, id, None, &answers, &[problem]).await;
                    }
                }
            }
        }
    }
    if let Some(widget) = form.widget.as_mut()
        && !chosen.is_empty()
    {
        let found = match chosen.parse() {
            Err(_) => None,
            Ok(chosen) => match context.state.connections().get(chosen).await {
                Err(error) => return server_error(error),
                Ok(found) => found,
            },
        };
        match found.filter(|found| {
            widget
                .service
                .as_ref()
                .is_some_and(|service| service.key() == found.kind)
        }) {
            Some(found) => {
                widget.fetch_from = found.address;
                widget.secret = SecretChange::Keep;
                // The tile reads through this very connection, not the
                // first one at that address (#651); checked again where
                // the tile is saved.
                widget.connection = Some(found.id);
            }
            None => {
                let problem = Problem {
                    field: "new-connection",
                    text: Text::TileConnectionOtherApp,
                };
                return render_editor(&who, &context, id, None, &answers, &[problem]).await;
            }
        }
    }
    // An app that shows what people watch, listen to or owe starts
    // admins-only, rather than "whoever sees the dashboard" (step 45).
    // "Everyone who can see the dashboard", however it was sent ("same", or
    // a narrower "everyone", which is the same thing; review, 2026-11-20).
    let whole_dashboard = matches!(
        form.access,
        TileAccess::Same | TileAccess::Narrower(crate::access::Access::Everyone)
    );
    let private = whole_dashboard
        && form
            .widget
            .as_ref()
            .and_then(|widget| widget.service.as_ref())
            .is_some_and(|service| crate::integrations::private_by_default(service.key()));
    // A machine's health is the admins' unless they say otherwise (step 45e).
    let machine_private = whole_dashboard && kind == TileKind::Machine;
    if private || machine_private {
        form.access = TileAccess::Narrower(crate::access::Access::Admins);
    }
    match context
        .dashboards()
        .add_tile(&who, id, form, two_step(&context), context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(Ok(Some(_))) if private => redirect(&editor_url(id, "tile_added_private")),
        Ok(Ok(Some(_))) if machine_private => {
            redirect(&editor_url(id, "tile_added_machine_private"))
        }
        Ok(Ok(Some(_))) => redirect(&editor_url(id, "tile_added")),
        Ok(Ok(None)) => gone(),
        Ok(Err(refused)) => {
            render_editor(
                &who,
                &context,
                id,
                None,
                &answers,
                &tile_problems(&refused, ""),
            )
            .await
        }
    }
}

/// `POST /admin/dashboard/tile`: changes a tile (its kind stays).
pub async fn save_tile(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(tile) = tile_id_from(answer(&answers, "id")) else {
        return gone();
    };
    let dashboards = context.dashboards();
    // The kind comes from the stored tile, never from the form.
    let found = match dashboards.tile_kind(&who, tile).await {
        Err(error) => return server_error(error),
        Ok(None) => return gone(),
        Ok(Some(found)) => found,
    };
    let form = match tile_form(&answers, found.1) {
        Ok(form) => form,
        Err(text) => {
            let problem = Problem {
                field: "board",
                text,
            };
            let typed = FormAnswers::default();
            return render_editor(&who, &context, found.0, None, &typed, &[problem]).await;
        }
    };
    match dashboards
        .save_tile(&who, tile, form, two_step(&context), context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(Ok(Some(dashboard))) => redirect(&editor_url(dashboard, "tile_saved")),
        Ok(Ok(None)) => gone(),
        Ok(Err(refused)) => {
            render_editor(
                &who,
                &context,
                found.0,
                None,
                &FormAnswers::default(),
                &tile_problems(&refused, "board"),
            )
            .await
        }
    }
}

/// `POST /admin/dashboard/tile/delete`.
pub async fn delete_tile(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(tile) = tile_id_from(answer(&answers, "id")) else {
        return gone();
    };
    match context
        .dashboards()
        .delete_tile(&who, tile, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(Some(dashboard)) => redirect(&editor_url(dashboard, "tile_deleted")),
        Ok(None) => gone(),
    }
}

/// `POST /admin/dashboard/tile/move`.
pub async fn move_tile(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(tile) = tile_id_from(answer(&answers, "id")) else {
        return gone();
    };
    let direction = match answer(&answers, "direction") {
        "earlier" => Direction::Earlier,
        "later" => Direction::Later,
        _ => return gone(),
    };
    match context.dashboards().move_tile(&who, tile, direction).await {
        Err(error) => server_error(error),
        Ok(Some(dashboard)) => redirect(&format!("{}?id={}", ADMIN_DASHBOARD, dashboard.get())),
        Ok(None) => gone(),
    }
}

/// `POST /admin/dashboard/tile/size`: from the size form or the script's
/// resize corner.
pub async fn resize_tile(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    // The dashboard script (`script=1`) needs a plain answer: "no content"
    // when saved, "not found" when the tile is gone. A redirect would look
    // like success to it either way (2026-11-12 build review). The form
    // without scripts keeps its redirects.
    let from_script = answer(&answers, "script") == "1";
    let Some(tile) = tile_id_from(answer(&answers, "id")) else {
        return if from_script {
            StatusCode::NOT_FOUND.into_response()
        } else {
            gone()
        };
    };
    let number = |name: &str| answer(&answers, name).parse::<u8>().unwrap_or(1);
    match context
        .dashboards()
        .resize_tile(&who, tile, number("width"), number("height"))
        .await
    {
        Err(error) => server_error(error),
        Ok(Some(_)) if from_script => StatusCode::NO_CONTENT.into_response(),
        Ok(None) if from_script => StatusCode::NOT_FOUND.into_response(),
        Ok(Some(dashboard)) => redirect(&format!("{}?id={}", ADMIN_DASHBOARD, dashboard.get())),
        Ok(None) => gone(),
    }
}

/// `POST /admin/dashboard/arrange`: the order after dragging, as
/// `order=4,2,7`. Answers "no content"; the script needs nothing back.
pub async fn arrange(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = dashboard_id_from(answer(&answers, "id")) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let order: Vec<TileId> = answer(&answers, "order")
        .split(',')
        .filter_map(tile_id_from)
        .take(500)
        .collect();
    match context.dashboards().arrange(&who, id, order).await {
        Err(error) => server_error(error),
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => StatusCode::NOT_FOUND.into_response(),
    }
}

/// `POST /admin/board/save` (step 48, 64b): edit mode's save, the whole
/// board as a JSON file. Answers 204 when saved; 409 when the board was
/// changed elsewhere since the page was drawn; 413 when too big; 422 with
/// `{"problems":[{"id":"40","words":"…"}]}` for anything else, so the page
/// can say what is wrong and where.
pub async fn save_board(who: AdminSession, uploaded: Uploaded) -> Response {
    use crate::boards::save::{MAX_SAVE_BYTES, SaveBoard, SaveRefused};
    let Uploaded {
        context,
        file,
        too_big,
        ..
    } = uploaded;
    let ui = Ui::current();
    let problems = |status: StatusCode, list: Vec<(Option<String>, Text)>| -> Response {
        let list: Vec<serde_json::Value> = list
            .into_iter()
            .map(|(id, text)| serde_json::json!({ "id": id, "words": ui.t(text) }))
            .collect();
        (
            status,
            [(axum::http::header::CONTENT_TYPE, "application/json")],
            serde_json::json!({ "problems": list }).to_string(),
        )
            .into_response()
    };
    if too_big {
        return problems(
            StatusCode::PAYLOAD_TOO_LARGE,
            vec![(None, Text::BoardSaveTooMany)],
        );
    }
    let Some(file) = file.filter(|file| file.bytes.len() <= MAX_SAVE_BYTES) else {
        return problems(
            StatusCode::UNPROCESSABLE_ENTITY,
            vec![(None, Text::BoardSaveBadItem)],
        );
    };
    let Ok(saved) = serde_json::from_slice::<SaveBoard>(&file.bytes) else {
        return problems(
            StatusCode::UNPROCESSABLE_ENTITY,
            vec![(None, Text::BoardSaveBadItem)],
        );
    };
    match context
        .state
        .dashboards()
        .save_board(
            &who,
            saved,
            matches!(context.session, Some(crate::auth::Session::TwoStepAdmin(_))),
            context.from,
            now(),
        )
        .await
    {
        Err(error) => server_error(error),
        Ok(Ok(())) => StatusCode::NO_CONTENT.into_response(),
        Ok(Err(refused)) => {
            let changed = refused.contains(&SaveRefused::ChangedElsewhere);
            let list = refused
                .into_iter()
                .map(|problem| match problem {
                    SaveRefused::ChangedElsewhere => (None, Text::BoardSaveChangedElsewhere),
                    SaveRefused::TooMany { .. } => (None, Text::BoardSaveTooMany),
                    SaveRefused::NoTab => (None, Text::BoardSaveNoTab),
                    SaveRefused::NameTooLong { .. } => (None, Text::BoardSaveNameTooLong),
                    SaveRefused::WrongBoard => (None, Text::BoardSaveBadItem),
                    SaveRefused::BadId { id }
                    | SaveRefused::Unknown { id }
                    | SaveRefused::Incomplete { id }
                    | SaveRefused::UnknownLayout { id }
                    | SaveRefused::UnknownParent { id } => (Some(id), Text::BoardSaveBadItem),
                    SaveRefused::UnknownKind { .. } => (None, Text::BoardSaveUnknownKind),
                    SaveRefused::Options { id, .. } => (Some(id), Text::BoardSaveOptions),
                    SaveRefused::Connections { id } => (Some(id), Text::BoardSaveConnections),
                    SaveRefused::Address { id } => (Some(id), Text::BoardSaveAddress),
                    SaveRefused::App { id } => (Some(id), Text::BoardSaveApp),
                    SaveRefused::MissingPlace { id } => (Some(id), Text::BoardSaveMissingPlace),
                    SaveRefused::SplitParent { id } => (Some(id), Text::BoardSaveSplitParent),
                    SaveRefused::Loop { id } | SaveRefused::TooDeep { id } => {
                        (Some(id), Text::BoardSaveLoop)
                    }
                    SaveRefused::Grid { id, .. } => (Some(id), Text::BoardSaveGrid),
                })
                .collect();
            let status = if changed {
                StatusCode::CONFLICT
            } else {
                StatusCode::UNPROCESSABLE_ENTITY
            };
            problems(status, list)
        }
    }
}

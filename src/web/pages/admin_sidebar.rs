//! Pages, Menu tab (step 24; under Pages since 2026-11-20): arrange what
//! is in the menu (the sidebar), like
//! Organizr's tab editor. Rename items, choose their icons, hide them, move
//! them, and add links. Who may *see* an item is still decided by the item's
//! own access (a page's, a website's, an app's); nothing here changes it.

use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS};
use axum::response::{IntoResponse, Response};
use maud::{Markup, html};

use std::collections::HashMap;

use crate::access::Viewer;
use crate::auth::{AdminSession, Exposure, GroupInfo, UserSession};
use crate::icons::{IconProblem, Listed};
use crate::sidebar::{Icon, Kind, LABEL_MAX, Refused, Row, shortened};
use crate::web::pages::admin_dashboards::{
    access_from, access_select, access_word, group_boxes, groups_of,
};
use crate::web::pages::common::{
    ADMIN_DASHBOARD, ADMIN_DASHBOARDS, ADMIN_ICON_PREVIEW, ADMIN_SIDEBAR, ADMIN_SIDEBAR_ICON,
    ADMIN_SIDEBAR_ICON_ADDRESS, ADMIN_SIDEBAR_ICON_PICK, ADMIN_SIDEBAR_ICON_UPLOAD,
    ADMIN_SIDEBAR_ICON_WEBSITE, ADMIN_SIDEBAR_LINK, ADMIN_SIDEBAR_LINK_DELETE, ADMIN_SIDEBAR_MOVE,
    ADMIN_SIDEBAR_SAVE, ADMIN_TILE_ICON, ADMIN_TILE_ICON_ADDRESS, ADMIN_TILE_ICON_PICK,
    ADMIN_TILE_ICON_UPLOAD, ADMIN_TILE_ICON_WEBSITE, ICON_PREFIX, answer, problem_for, redirect,
    server_error,
};
use crate::web::pages::row_order;
use crate::web::shell::{Reach, candidates, icon, item_icon};
use crate::web::text::Text;
use crate::web::ui::{
    FileField, InputKind, NoticeKind, Problem, TextField, Ui, field_problem, file_field,
    hidden_field, notice, page, problem_list, secondary_button, submit_button, text_field,
};
use crate::web::{Context, Posted, Uploaded, now};

/// Kept icons may be cached by the browser (never a shared cache) for a day.
const KEPT_ICON_CACHE: &str = "private,max-age=86400";
/// A preview is held about this long in memory, so the browser may too.
const PREVIEW_CACHE: &str = "private,max-age=1800";

fn reach_of(context: &Context, online: bool) -> Reach {
    Reach {
        online,
        host: context.host.clone(),
        at_home: context.at_home,
    }
}

/// Every page, website and app (hidden or not) with its own name.
async fn existing(
    who: &AdminSession,
    context: &Context,
) -> Result<HashMap<(Kind, i64), String>, crate::auth::AuthError> {
    let state = &context.state;
    let mut names = HashMap::new();
    for page in state
        .pages()
        .in_site(crate::web::ui::Ui::chosen_site())
        .list(who)
        .await?
    {
        names.insert((Kind::Page, page.id.get()), page.title);
    }
    for site in state
        .sites()
        .in_hub_site(crate::web::ui::Ui::chosen_site())
        .list(who)
        .await?
    {
        names.insert((Kind::Site, site.id.get()), site.address);
    }
    for app in state
        .apps()
        .in_site(crate::web::ui::Ui::chosen_site())
        .list()
        .await?
    {
        names.insert((Kind::App, app.id.get()), app.name);
    }
    Ok(names)
}

/// Makes the rows match what exists: a row for each item an admin can see,
/// none for things that were deleted. Returns every item's own name.
async fn sync(
    who: &AdminSession,
    context: &Context,
) -> Result<HashMap<(Kind, i64), String>, crate::auth::AuthError> {
    let state = &context.state;
    let online = matches!(state.auth.exposure().await?, Exposure::Online);
    let reach = reach_of(context, online);
    let visible = candidates(state, &Viewer::Admin, &reach, context.site()).await?;
    let names = existing(who, context).await?;
    let exist: Vec<(Kind, i64)> = names.keys().copied().collect();
    state
        .sidebar()
        .in_site(crate::web::ui::Ui::chosen_site())
        .sync(who, visible, exist)
        .await?;
    Ok(names)
}

/// What a row is called: what an admin typed, or the item's own name.
fn shown_name(row: &Row, names: &HashMap<(Kind, i64), String>) -> String {
    match (&row.label, row.target) {
        (Some(label), _) => label.clone(),
        (None, Some(target)) => names
            .get(&(row.kind, target))
            .map(|name| shortened(name))
            .unwrap_or_default(),
        (None, None) => String::new(),
    }
}

fn kind_text(kind: Kind) -> Text {
    match kind {
        Kind::Page => Text::SidebarKindPage,
        Kind::Site => Text::SidebarKindSite,
        Kind::App => Text::SidebarKindApp,
        Kind::Dashboard => Text::AdminDashboardsLink,
        Kind::Link => Text::SidebarKindLink,
    }
}

fn row_icon(row: &Row) -> Icon {
    row.icon
        .as_deref()
        .and_then(Icon::parse)
        .unwrap_or_else(|| Icon::Ui(row.kind.default_icon().to_string()))
}

/// `GET /admin/sidebar`.
pub async fn show(who: AdminSession, context: Context) -> Response {
    let names = match sync(&who, &context).await {
        Err(error) => return server_error(error),
        Ok(names) => names,
    };
    let groups = match context.state.auth.groups(&who).await {
        Err(error) => return server_error(error),
        Ok(groups) => groups,
    };
    let rows = match context.sidebar().rows().await {
        Err(error) => return server_error(error),
        Ok(rows) => rows,
    };
    let saved = match context.query.get("notice") {
        Some("saved") => Some(Text::SidebarSavedNotice),
        Some("link_added") => Some(Text::SidebarLinkAddedNotice),
        Some("link_removed") => Some(Text::SidebarLinkRemovedNotice),
        Some("gone") => Some(Text::SidebarItemGone),
        _ => None,
    };
    let borrowed = match borrowed(&context).await {
        Err(error) => return server_error(error),
        Ok(borrowed) => borrowed,
    };
    let view = View {
        borrowed: &borrowed,
        rows: &rows,
        names: &names,
        groups: &groups,
    };
    list(&Ui::current(), &view, saved, &[], None, None)
}

/// The icon a row shows: its own, else the one its app borrows from a
/// dashboard.
fn shown_icon(row: &Row, borrowed: &HashMap<i64, Icon>) -> Icon {
    match (&row.icon, row.kind, row.target) {
        (None, Kind::App, Some(app)) => borrowed.get(&app).cloned(),
        _ => None,
    }
    .unwrap_or_else(|| row_icon(row))
}

/// The icons apps borrow from dashboards, by the app's number.
async fn borrowed(context: &Context) -> Result<HashMap<i64, Icon>, crate::auth::AuthError> {
    let site = Ui::chosen_site();
    context
        .state
        .db
        .read(move |db| crate::sidebar::borrowed_app_icons(db, site))
        .await
        .map_err(crate::auth::AuthError::Db)
}

/// What the editor draws.
struct View<'a> {
    rows: &'a [Row],
    names: &'a HashMap<(Kind, i64), String>,
    groups: &'a [GroupInfo],
    borrowed: &'a HashMap<i64, Icon>,
}

/// The choices for who sees a link: never "everyone", since a visitor sees
/// no sidebar.
const LINK_ACCESS: [(&str, Text); 5] = [
    ("admins", Text::AccessAdminsChoice),
    ("super_users", Text::AccessSuperUsersChoice),
    ("power_users", Text::AccessPowerUsersChoice),
    ("signed_in", Text::AccessSignedInChoice),
    ("groups", Text::AccessGroupsChoice),
];

fn list(
    ui: &Ui,
    view: &View<'_>,
    saved: Option<Text>,
    problems: &[Problem],
    typed_link: Option<(&str, &str)>,
    bad_row: Option<i64>,
) -> Response {
    let (link_name, link_url) = typed_link.unwrap_or(("", ""));
    let rows = view.rows;
    let main = html! {
        (problem_list(ui, problems))
        (crate::web::ui::page_head(ui, &ui.t(Text::SidebarTitle), crate::web::ui::PageHead::lead(ui.t(Text::SidebarIntro)).more(ui.t(Text::SidebarIntroMore)).id("menu-heading")))
        (super::admin_subdomains::pages_tabs(ui, ADMIN_SIDEBAR))
        @if let Some(saved) = saved {
            (notice(ui, NoticeKind::Done, saved))
        }
        @if rows.is_empty() {
            (crate::web::ui::empty_state(ui, Text::SidebarNone, Text::SidebarEmpty, Some("#link-heading")))
        } @else {
            (crate::web::pages::admin::table_box("menu-heading", html! {
                table.users.ordered.menu-rows {
                    thead {
                        tr {
                            (row_order::heading(ui))
                            th scope="col" { (ui.t(Text::SidebarColName)) }
                            th scope="col" { (ui.t(Text::ColumnShowing)) }
                            th scope="col" { (ui.t(Text::SidebarShowLabel)) }
                            @if rows.iter().any(|row| row.kind == Kind::Link) {
                                th scope="col" { (ui.t(Text::SidebarAccessLabel)) }
                            }
                            th scope="col" { span.visually-hidden { (ui.t(Text::ColumnActions)) } }
                        }
                    }
                    tbody {
                        @for (place, row) in rows.iter().enumerate() {
                            (menu_row(ui, view, row, (place == 0, place + 1 == rows.len()), problems, bad_row == Some(row.id)))
                        }
                    }
                }
            }))
            (row_order::script(ui))
        }
        (crate::web::ui::section(ui, "link-heading", Text::SidebarLinkHeading, Some(html! { (ui.t(Text::SidebarLinkIntro)) }), html! {
            form method="post" action=(ADMIN_SIDEBAR_LINK) novalidate {
                (text_field(ui, &TextField {
                    name: "link_label",
                    label: Text::SidebarLinkNameLabel,
                    hint: None,
                    value: link_name,
                    problem: problem_for(problems, "link_label"),
                    autocomplete: "off",
                    input: InputKind::Text,
                }))
                (text_field(ui, &TextField {
                    name: "link_url",
                    label: Text::SidebarLinkUrlLabel,
                    hint: Some(Text::SidebarLinkUrlHint),
                    value: link_url,
                    problem: problem_for(problems, "link_url"),
                    autocomplete: "off",
                    input: InputKind::Username,
                }))
                (access_select(ui, "link-access", None, html! { (ui.t(Text::SidebarAccessLabel)) }, &LINK_ACCESS, "admins"))
                (group_boxes("new-link", None, html! { (ui.t(Text::SidebarGroupsLegend)) }, view.groups, &[]))
                (submit_button(ui, Text::SidebarLinkAddButton))
            }
        }))
    };
    page(ui, Text::SidebarTitle, !problems.is_empty(), main)
}

/// One item: its order, its icon and name, what it is, whether it shows,
/// and (for a link) who sees it. As on Users, a `form` can't wrap a table
/// row, so the boxes join the row's form by its name.
fn menu_row(
    ui: &Ui,
    view: &View<'_>,
    row: &Row,
    (first, last): (bool, bool),
    problems: &[Problem],
    bad: bool,
) -> Markup {
    let id = row.id;
    // The one row with a problem gets the id the problem list links to.
    let label_id = if bad {
        "bad_label".to_string()
    } else {
        format!("label-{id}")
    };
    let form_id = format!("menu-{id}");
    let shown_id = format!("shown-{id}");
    let access_id = format!("access-{id}");
    let problem = bad.then(|| problem_for(problems, "bad_label")).flatten();
    let name = shown_name(row, view.names);
    let for_name = |text: Text| {
        html! { (ui.t(text)) (crate::web::ui::screen_reader_context(ui, Text::ForName, &name)) }
    };
    html! {
        tr {
            (row_order::cell(ui, &row_order::Place {
                action: ADMIN_SIDEBAR_MOVE,
                id: &id.to_string(),
                also: None,
                name: &name,
                first,
                last,
            }))
            th scope="row" {
                @if let Some(problem) = problem {
                    (field_problem(ui, Some(&format!("{label_id}-problem")), problem))
                }
                div.menu-name {
                    a.icon-button href=(format!("{}?id={}", ADMIN_SIDEBAR_ICON, id)) title=(ui.t(Text::SidebarChooseIcon)) {
                        (item_icon(&shown_icon(row, view.borrowed)))
                        span.visually-hidden { (for_name(Text::SidebarChooseIcon)) }
                    }
                    label.visually-hidden for=(label_id) { (for_name(Text::SidebarColName)) }
                    input.text-input type="text" id=(label_id) name="label" value=(name) form=(form_id)
                        maxlength=(LABEL_MAX) autocomplete="off";
                }
            }
            td { (ui.t(kind_text(row.kind))) }
            td {
                label.visually-hidden for=(shown_id) { (for_name(Text::SidebarShowLabel)) }
                input type="checkbox" id=(shown_id) name="shown" value="1" form=(form_id) checked[row.shown];
            }
            @if view.rows.iter().any(|row| row.kind == Kind::Link) {
                td {
                    @if row.kind == Kind::Link {
                        (access_select(ui, &access_id, Some(&form_id), html! { span.visually-hidden { (for_name(Text::SidebarAccessLabel)) } }, &LINK_ACCESS, access_word(&row.access)))
                        (group_boxes(&format!("row-{id}"), Some(&form_id), html! { (ui.t(Text::SidebarGroupsLegend)) }, view.groups, &groups_of(&row.access)))
                    }
                }
            }
            td.users-actions {
                form.row-form id=(form_id) method="post" action=(ADMIN_SIDEBAR_SAVE) novalidate {
                    (hidden_field("id", &id.to_string()))
                    button.button.button-secondary type="submit" { (for_name(Text::SidebarSaveRowButton)) }
                }
                @if row.kind == Kind::Link {
                    (' ')
                    form method="post" action=(ADMIN_SIDEBAR_LINK_DELETE) {
                        (hidden_field("id", &id.to_string()))
                        (secondary_button(ui, Text::SidebarLinkRemoveButton, Some((Text::ForName, &name))))
                    }
                }
            }
        }
    }
}

fn id_of(answers: &crate::web::form::FormAnswers) -> Option<i64> {
    answer(answers, "id").parse().ok()
}

/// `POST /admin/sidebar/save`: one row's name and whether it shows.
pub async fn save(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = id_of(&answers) else {
        return redirect(ADMIN_SIDEBAR);
    };
    let sidebar = context.sidebar();
    let rows = match sidebar.rows().await {
        Err(error) => return server_error(error),
        Ok(rows) => rows,
    };
    let Some(row) = rows.iter().find(|row| row.id == id) else {
        return redirect("/admin/pages/menu?notice=gone");
    };
    let names = match existing(&who, &context).await {
        Err(error) => return server_error(error),
        Ok(names) => names,
    };
    // A name left as the item's own (or emptied) is not kept: the item's
    // name then shows as it is now, even after a rename.
    let typed = answer(&answers, "label").trim();
    let own = row
        .target
        .and_then(|target| names.get(&(row.kind, target)))
        .map(|name| shortened(name));
    let label = (row.kind == Kind::Link || (!typed.is_empty() && own.as_deref() != Some(typed)))
        .then_some(typed);
    let shown = answers.get("shown") == Some("1");
    let saved = sidebar
        .update(&who, id, label, row.icon.as_deref(), shown)
        .await;
    let outcome = match saved {
        Ok(Ok(())) if row.kind == Kind::Link => {
            let access = access_from(answer(&answers, "access"), &answers);
            sidebar.set_link_access(&who, id, &access).await
        }
        other => other,
    };
    match outcome {
        Err(error) => server_error(error),
        Ok(Ok(())) => redirect("/admin/pages/menu?notice=saved"),
        Ok(Err(Refused::Missing)) => redirect("/admin/pages/menu?notice=gone"),
        Ok(Err(_)) => {
            let groups = match context.state.auth.groups(&who).await {
                Err(error) => return server_error(error),
                Ok(groups) => groups,
            };
            let borrowed = match borrowed(&context).await {
                Err(error) => return server_error(error),
                Ok(borrowed) => borrowed,
            };
            let view = View {
                borrowed: &borrowed,
                rows: &rows,
                names: &names,
                groups: &groups,
            };
            let problems = [Problem {
                field: "bad_label",
                text: Text::SidebarLabelProblem,
            }];
            list(&Ui::current(), &view, None, &problems, None, Some(id))
        }
    }
}

/// `POST /admin/sidebar/move`.
pub async fn move_row(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = id_of(&answers) else {
        return redirect(ADMIN_SIDEBAR);
    };
    let Some(step) = row_order::step(&answers) else {
        return redirect(ADMIN_SIDEBAR);
    };
    match context.sidebar().move_row(&who, id, step).await {
        Err(error) => server_error(error),
        Ok(false) => redirect("/admin/pages/menu?notice=gone"),
        Ok(true) => row_order::saved(&answers, "/admin/pages/menu?notice=saved"),
    }
}

/// `POST /admin/sidebar/link`: a new link.
pub async fn add_link(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let (label, url) = (answer(&answers, "link_label"), answer(&answers, "link_url"));
    let access = access_from(answer(&answers, "access"), &answers);
    match context.sidebar().add_link(&who, label, url, &access).await {
        Err(error) => server_error(error),
        Ok(Ok(_)) => redirect("/admin/pages/menu?notice=link_added"),
        Ok(Err(refused)) => {
            let problem = match refused {
                Refused::Label => Problem {
                    field: "link_label",
                    text: Text::SidebarLabelProblem,
                },
                Refused::TooManyLinks => Problem {
                    field: "link_url",
                    text: Text::SidebarLinkTooMany,
                },
                _ => Problem {
                    field: "link_url",
                    text: Text::SidebarLinkBadUrl,
                },
            };
            let rows = match context.sidebar().rows().await {
                Err(error) => return server_error(error),
                Ok(rows) => rows,
            };
            let names = match existing(&who, &context).await {
                Err(error) => return server_error(error),
                Ok(names) => names,
            };
            let groups = match context.state.auth.groups(&who).await {
                Err(error) => return server_error(error),
                Ok(groups) => groups,
            };
            let borrowed = match borrowed(&context).await {
                Err(error) => return server_error(error),
                Ok(borrowed) => borrowed,
            };
            let view = View {
                borrowed: &borrowed,
                rows: &rows,
                names: &names,
                groups: &groups,
            };
            list(
                &Ui::current(),
                &view,
                None,
                &[problem],
                Some((label, url)),
                None,
            )
        }
    }
}

/// `POST /admin/sidebar/link/delete`.
pub async fn delete_link(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = id_of(&answers) else {
        return redirect(ADMIN_SIDEBAR);
    };
    match context.sidebar().delete_link(&who, id).await {
        Err(error) => server_error(error),
        Ok(_) => redirect("/admin/pages/menu?notice=link_removed"),
    }
}

// ----- choosing an icon ----------------------------------------------------

fn icon_problem_text(problem: IconProblem) -> Text {
    match problem {
        IconProblem::DownloadsOff => Text::IconPickDownloadsOffNotice,
        IconProblem::BadName => Text::IconPickBadName,
        IconProblem::NotInLibrary => Text::IconPickNotInLibrary,
        IconProblem::Unreachable => Text::IconPickUnreachable,
        IconProblem::NotUsable => Text::IconPickNotUsable,
        IconProblem::BadUpload => Text::IconUploadBad,
        IconProblem::BadAddress => Text::IconAddressBad,
        IconProblem::AddressNotAPicture => Text::IconAddressNotAPicture,
        IconProblem::AddressUnreachable => Text::IconAddressUnreachable,
        IconProblem::BadWebsite => Text::IconWebsiteBad,
        IconProblem::NoWebsiteIcon => Text::IconWebsiteNone,
    }
}

/// What an icon is being chosen for: a sidebar item or a dashboard tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickFor {
    Sidebar(i64),
    Tile(i64),
}

impl PickFor {
    fn id(self) -> i64 {
        match self {
            Self::Sidebar(id) | Self::Tile(id) => id,
        }
    }
    fn pick_action(self) -> &'static str {
        match self {
            Self::Sidebar(_) => ADMIN_SIDEBAR_ICON_PICK,
            Self::Tile(_) => ADMIN_TILE_ICON_PICK,
        }
    }
    fn upload_action(self) -> &'static str {
        match self {
            Self::Sidebar(_) => ADMIN_SIDEBAR_ICON_UPLOAD,
            Self::Tile(_) => ADMIN_TILE_ICON_UPLOAD,
        }
    }
    fn address_action(self) -> &'static str {
        match self {
            Self::Sidebar(_) => ADMIN_SIDEBAR_ICON_ADDRESS,
            Self::Tile(_) => ADMIN_TILE_ICON_ADDRESS,
        }
    }
    fn website_action(self) -> &'static str {
        match self {
            Self::Sidebar(_) => ADMIN_SIDEBAR_ICON_WEBSITE,
            Self::Tile(_) => ADMIN_TILE_ICON_WEBSITE,
        }
    }
    fn search_action(self) -> &'static str {
        match self {
            Self::Sidebar(_) => ADMIN_SIDEBAR_ICON,
            Self::Tile(_) => ADMIN_TILE_ICON,
        }
    }
}

/// `GET /admin/sidebar/icon?id=3&q=plex`: the icon picker for one item.
pub async fn picker(who: AdminSession, context: Context) -> Response {
    let Some(id) = context
        .query
        .get("id")
        .and_then(|id| id.parse::<i64>().ok())
    else {
        return redirect(ADMIN_SIDEBAR);
    };
    let query = context.query.get("q").unwrap_or("").to_string();
    picker_page(&who, &context, PickFor::Sidebar(id), &query, None).await
}

/// `GET /admin/dashboard/tile/icon?id=3&q=plex`: the same picker for a
/// tile.
pub async fn tile_picker(who: AdminSession, context: Context) -> Response {
    let Some(id) = context
        .query
        .get("id")
        .and_then(|id| id.parse::<i64>().ok())
    else {
        return redirect(ADMIN_DASHBOARDS);
    };
    let query = context.query.get("q").unwrap_or("").to_string();
    picker_page(&who, &context, PickFor::Tile(id), &query, None).await
}

async fn picker_page(
    who: &AdminSession,
    context: &Context,
    target: PickFor,
    query: &str,
    problem: Option<IconProblem>,
) -> Response {
    let id = target.id();
    let (name, back, back_text) = match target {
        PickFor::Sidebar(id) => {
            let rows = match context.sidebar().rows().await {
                Err(error) => return server_error(error),
                Ok(rows) => rows,
            };
            let Some(row) = rows.into_iter().find(|row| row.id == id) else {
                return redirect("/admin/pages/menu?notice=gone");
            };
            let names = match existing(who, context).await {
                Err(error) => return server_error(error),
                Ok(names) => names,
            };
            (
                shown_name(&row, &names),
                ADMIN_SIDEBAR.to_string(),
                Text::IconPickBack,
            )
        }
        PickFor::Tile(id) => {
            let tile = crate::dashboards::TileId::new(id);
            match context.dashboards().tile_title(who, tile).await {
                Err(error) => return server_error(error),
                Ok(Some((dashboard, title, kind))) if kind.takes_icon() => (
                    title,
                    [ADMIN_DASHBOARD, "?id=", &dashboard.get().to_string()].concat(),
                    Text::IconPickBackToDashboard,
                ),
                Ok(_) => return redirect(ADMIN_DASHBOARDS),
            }
        }
    };
    let downloads = match context.state.auth.icon_downloads_on().await {
        Err(error) => return server_error(error),
        Ok(on) => on,
    };
    let kept = match context.state.icons.kept().await {
        Err(error) => return server_error(error),
        Ok(kept) => kept,
    };
    let (results, search_problem): (Vec<Listed>, Option<IconProblem>) = if query.trim().is_empty() {
        (Vec::new(), None)
    } else {
        match context.state.icons.search(query, downloads).await {
            Ok(found) => (found, None),
            Err(problem) => (Vec::new(), Some(problem)),
        }
    };
    let problem = problem.or(search_problem);
    let ui = Ui::current();
    let searched = !query.trim().is_empty();
    let main = html! {
        h1 { (ui.t(Text::IconPickTitle)) }
        p { (ui.t(Text::IconPickForName)) (' ') strong { (name) } "." }
        @if let Some(problem) = problem {
            (notice(&ui, NoticeKind::Important, icon_problem_text(problem)))
        }
        p { a href=(back) { (ui.t(back_text)) } }

        form method="post" action=(target.pick_action()) {
            (hidden_field("id", &id.to_string()))
            (secondary_button_value(&ui, Text::IconPickStandard, ""))
        }

        (crate::web::ui::section(&ui, "builtin-heading", Text::IconPickBuiltinHeading, None, html! {
            form.icon-grid method="post" action=(target.pick_action()) {
                (hidden_field("id", &id.to_string()))
                @for name in crate::sidebar::UI_ICONS {
                    button.icon-choice type="submit" name="icon" value=(format!("ui:{name}")) aria-label=(name) title=(name) {
                        (icon(name))
                    }
                }
            }
        }))

        (crate::web::ui::section(&ui, "kept-heading", Text::IconPickKeptHeading, None, html! {
            @if kept.is_empty() {
                p { (ui.t(Text::IconPickKeptEmpty)) }
            } @else {
                form.icon-grid method="post" action=(target.pick_action()) {
                    (hidden_field("id", &id.to_string()))
                    @for (word, label) in &kept {
                        @if let Some(parsed) = Icon::parse(word) {
                            button.icon-choice type="submit" name="icon" value=(word) aria-label=(label) title=(label) {
                                (item_icon(&parsed))
                            }
                        }
                    }
                }
            }
        }))

        (crate::web::ui::section(&ui, "find-heading", Text::IconPickSearchHeading, None, html! {
            @if !downloads {
                p { (crate::web::ui::linked(&ui, Text::IconPickDownloadsOff, crate::web::pages::common::ADMIN_SETTINGS)) }
            } @else {
                form method="get" action=(target.search_action()) novalidate {
                    (hidden_field("id", &id.to_string()))
                    (text_field(&ui, &TextField {
                        name: "q",
                        label: Text::IconPickSearchLabel,
                        hint: Some(Text::IconPickSearchHint),
                        value: query,
                        problem: None,
                        autocomplete: "off",
                        input: InputKind::Username,
                    }))
                    (submit_button(&ui, Text::IconPickSearchButton))
                }
                @if searched && problem.is_none() {
                    @if results.is_empty() {
                        p { (ui.t(Text::IconPickNoResults)) }
                    } @else {
                        ul.icon-results {
                            @for found in &results {
                                li {
                                    form method="post" action=(target.pick_action()) {
                                        (hidden_field("id", &id.to_string()))
                                        (hidden_field("icon", &format!("selfhst:{}", found.slug)))
                                        span.icon-label {
                                            img.icon-preview src={ (ADMIN_ICON_PREVIEW) (found.slug) } alt="" width="32" height="32" loading="lazy";
                                            span { (found.name) (' ') span.hint { "(" (found.slug) ")" } }
                                        }
                                        (secondary_button(&ui, Text::IconPickUseButton, Some((Text::ForName, &found.name))))
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }))

        (crate::web::ui::section(&ui, "upload-heading", Text::IconUploadHeading, None, html! {
            form method="post" action=(target.upload_action()) enctype="multipart/form-data" novalidate {
                (hidden_field("id", &id.to_string()))
                (file_field(&ui, &FileField {
                    name: "picture",
                    label: Text::IconUploadLabel,
                    hint: None,
                    problem: (problem == Some(IconProblem::BadUpload)).then_some(Text::IconUploadBad),
                    accept: ".png,.webp,image/png,image/webp",
                }))
                (submit_button(&ui, Text::IconUploadButton))
            }
        }))

        (crate::web::ui::section(&ui, "website-heading", Text::IconWebsiteHeading, None, html! {
            @if !downloads {
                p { (crate::web::ui::linked(&ui, Text::IconPickDownloadsOff, crate::web::pages::common::ADMIN_SETTINGS)) }
            } @else {
                form method="post" action=(target.website_action()) novalidate {
                    (hidden_field("id", &id.to_string()))
                    (text_field(&ui, &TextField {
                        name: "website",
                        label: Text::IconWebsiteLabel,
                        hint: Some(Text::IconWebsiteHint),
                        value: "",
                        problem: matches!(
                            problem,
                            Some(IconProblem::BadWebsite | IconProblem::NoWebsiteIcon)
                        )
                            .then(|| problem.map(icon_problem_text))
                            .flatten(),
                        autocomplete: "off",
                        input: InputKind::Username,
                    }))
                    (submit_button(&ui, Text::IconWebsiteButton))
                }
            }
        }))

        (crate::web::ui::section(&ui, "address-heading", Text::IconAddressHeading, None, html! {
            form method="post" action=(target.address_action()) novalidate {
                (hidden_field("id", &id.to_string()))
                (text_field(&ui, &TextField {
                    name: "address",
                    label: Text::IconAddressLabel,
                    hint: Some(Text::IconAddressHint),
                    value: "",
                    problem: matches!(
                        problem,
                        Some(
                            IconProblem::BadAddress
                                | IconProblem::AddressNotAPicture
                                | IconProblem::AddressUnreachable
                        )
                    )
                        .then(|| problem.map(icon_problem_text))
                        .flatten(),
                    autocomplete: "off",
                    input: InputKind::Username,
                }))
                (submit_button(&ui, Text::IconAddressButton))
            }
        }))
    };
    page(&ui, Text::IconPickTitle, false, main)
}

/// A secondary button that sends one value (`icon`) with the form.
fn secondary_button_value(ui: &Ui, text: Text, value: &str) -> Markup {
    html! {
        button.button.button-secondary type="submit" name="icon" value=(value) { (ui.t(text)) }
    }
}

/// `POST /admin/sidebar/icon/pick`: use this icon for the item. A
/// selfh.st icon is downloaded first (if not already kept).
pub async fn pick(who: AdminSession, posted: Posted) -> Response {
    let Some(id) = id_of(&posted.answers) else {
        return redirect(ADMIN_SIDEBAR);
    };
    pick_for(who, posted, PickFor::Sidebar(id)).await
}

/// `POST /admin/dashboard/tile/icon/pick`.
pub async fn tile_pick(who: AdminSession, posted: Posted) -> Response {
    let Some(id) = id_of(&posted.answers) else {
        return redirect(ADMIN_DASHBOARDS);
    };
    pick_for(who, posted, PickFor::Tile(id)).await
}

async fn pick_for(who: AdminSession, posted: Posted, target: PickFor) -> Response {
    let Posted { context, answers } = posted;
    let word = answer(&answers, "icon");
    if let Some(Icon::Selfhst(slug)) = Icon::parse(word) {
        let on = match context.state.auth.icon_downloads_on().await {
            Err(error) => return server_error(error),
            Ok(on) => on,
        };
        match context.state.icons.pick(&who, &slug, on, now()).await {
            Err(error) => return server_error(error),
            Ok(Err(problem)) => {
                return picker_page(&who, &context, target, "", Some(problem)).await;
            }
            Ok(Ok(())) => {}
        }
    }
    use_icon(&who, &context, target, word).await
}

/// Saves the chosen icon and goes back.
async fn use_icon(who: &AdminSession, context: &Context, target: PickFor, word: &str) -> Response {
    match target {
        PickFor::Sidebar(id) => match context.sidebar().set_icon(who, id, Some(word)).await {
            Err(error) => server_error(error),
            Ok(Ok(())) => redirect("/admin/pages/menu?notice=saved"),
            Ok(Err(Refused::Missing)) => redirect("/admin/pages/menu?notice=gone"),
            Ok(Err(_)) => picker_page(who, context, target, "", Some(IconProblem::BadName)).await,
        },
        PickFor::Tile(id) => {
            let tile = crate::dashboards::TileId::new(id);
            match context
                .dashboards()
                .set_tile_icon(who, tile, Some(word))
                .await
            {
                Err(error) => server_error(error),
                Ok(Ok(dashboard)) => redirect(
                    &[
                        ADMIN_DASHBOARD,
                        "?id=",
                        &dashboard.get().to_string(),
                        "&notice=tile_saved",
                    ]
                    .concat(),
                ),
                Ok(Err(Refused::Missing)) => redirect(ADMIN_DASHBOARDS),
                Ok(Err(_)) => {
                    picker_page(who, context, target, "", Some(IconProblem::BadName)).await
                }
            }
        }
    }
}

/// `POST /admin/sidebar/icon/upload`.
pub async fn upload(who: AdminSession, uploaded: Uploaded) -> Response {
    let Some(id) = id_of(&uploaded.answers) else {
        return redirect(ADMIN_SIDEBAR);
    };
    upload_for(who, uploaded, PickFor::Sidebar(id)).await
}

/// `POST /admin/dashboard/tile/icon/upload`.
pub async fn tile_upload(who: AdminSession, uploaded: Uploaded) -> Response {
    let Some(id) = id_of(&uploaded.answers) else {
        return redirect(ADMIN_DASHBOARDS);
    };
    upload_for(who, uploaded, PickFor::Tile(id)).await
}

/// `POST /admin/pages/menu/icon/address`: a picture from a web address.
pub async fn address(who: AdminSession, posted: Posted) -> Response {
    let Some(id) = id_of(&posted.answers) else {
        return redirect(ADMIN_SIDEBAR);
    };
    address_for(who, posted, PickFor::Sidebar(id)).await
}

/// `POST /admin/dashboard/tile/icon/address`.
pub async fn tile_address(who: AdminSession, posted: Posted) -> Response {
    let Some(id) = id_of(&posted.answers) else {
        return redirect(ADMIN_DASHBOARDS);
    };
    address_for(who, posted, PickFor::Tile(id)).await
}

/// `POST /admin/pages/menu/icon/website`.
pub async fn website(who: AdminSession, posted: Posted) -> Response {
    let Some(id) = id_of(&posted.answers) else {
        return redirect(ADMIN_SIDEBAR);
    };
    website_for(who, posted, PickFor::Sidebar(id)).await
}

/// `POST /admin/dashboard/tile/icon/website`.
pub async fn tile_website(who: AdminSession, posted: Posted) -> Response {
    let Some(id) = id_of(&posted.answers) else {
        return redirect(ADMIN_DASHBOARDS);
    };
    website_for(who, posted, PickFor::Tile(id)).await
}

/// Finds the icon of the app or website at the address given (#512), keeps it
/// and uses it. Like the library, only while icon downloads are on.
async fn website_for(who: AdminSession, posted: Posted, target: PickFor) -> Response {
    let Posted { context, answers } = posted;
    match context.state.auth.icon_downloads_on().await {
        Err(error) => return server_error(error),
        Ok(false) => {
            return picker_page(&who, &context, target, "", Some(IconProblem::DownloadsOff)).await;
        }
        Ok(true) => {}
    }
    match context
        .state
        .icons
        .from_service(&who, answer(&answers, "website"), now())
        .await
    {
        Err(error) => server_error(error),
        Ok(Err(problem)) => picker_page(&who, &context, target, "", Some(problem)).await,
        Ok(Ok(icon_id)) => use_icon(&who, &context, target, &format!("upload:{icon_id}")).await,
    }
}

/// Fetches the picture at the address given, keeps it and uses it.
async fn address_for(who: AdminSession, posted: Posted, target: PickFor) -> Response {
    let Posted { context, answers } = posted;
    let on = match context.state.auth.icon_downloads_on().await {
        Err(error) => return server_error(error),
        Ok(on) => on,
    };
    match context
        .state
        .icons
        .from_address(&who, answer(&answers, "address"), on, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(Err(problem)) => picker_page(&who, &context, target, "", Some(problem)).await,
        Ok(Ok(icon_id)) => use_icon(&who, &context, target, &format!("upload:{icon_id}")).await,
    }
}

async fn upload_for(who: AdminSession, uploaded: Uploaded, target: PickFor) -> Response {
    let Uploaded {
        context,
        answers: _,
        file,
        too_big,
    } = uploaded;
    let (true, Some(file)) = (!too_big, file) else {
        return picker_page(&who, &context, target, "", Some(IconProblem::BadUpload)).await;
    };
    match context.state.icons.upload(&who, file.bytes, now()).await {
        Err(error) => server_error(error),
        Ok(Err(problem)) => picker_page(&who, &context, target, "", Some(problem)).await,
        Ok(Ok(icon_id)) => use_icon(&who, &context, target, &format!("upload:{icon_id}")).await,
    }
}

/// Whether this viewer may have the icon `word` (`selfhst:plex`,
/// `upload:4`): always for an admin, else only when an item of their own
/// sidebar uses it. Counted as at home, so a home-only item's icon still
/// loads there.
async fn member_sees_icon(context: &Context, word: &str) -> Result<bool, crate::auth::AuthError> {
    let state = &context.state;
    let viewer = state.sites().viewer_for(context.session.as_ref()).await?;
    if viewer == Viewer::Admin {
        return Ok(true);
    }
    let reach = Reach {
        online: matches!(state.auth.exposure().await, Ok(Exposure::Online)),
        host: None,
        at_home: true,
    };
    let found = candidates(state, &viewer, &reach, crate::hub_site::HubSiteId::MAIN).await?;
    let rows = crate::sidebar::Sidebar::new(state.db.clone())
        .rows()
        .await?;
    Ok(crate::sidebar::assemble(&found, &rows, &viewer)
        .iter()
        .any(|entry| entry.icon.word() == word))
}

/// `GET /admin/icon-preview/plex`: a library icon's picture, to look at while
/// choosing. Fetched by Bottleship and held in memory only (see
/// [`crate::icons::Icons::preview`]); admins only.
pub async fn preview(_who: AdminSession, context: Context) -> Response {
    let here = Ui::current().here;
    let path = here.split('?').next().unwrap_or("");
    let Some(slug) = path.strip_prefix(ADMIN_ICON_PREVIEW) else {
        return crate::web::pages::not_found::missing(&context).await;
    };
    let on = match context.state.auth.icon_downloads_on().await {
        Err(error) => return server_error(error),
        Ok(on) => on,
    };
    match context.state.icons.preview(slug, on).await {
        None => crate::web::pages::not_found::missing(&context).await,
        Some(picture) => (
            [
                (CONTENT_TYPE, "image/webp".to_string()),
                (CACHE_CONTROL, PREVIEW_CACHE.to_string()),
                (X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
            ],
            picture.as_slice().to_vec(),
        )
            .into_response(),
    }
}

/// `GET /icon/selfhst/plex` and `GET /icon/upload/4`: a kept icon. Only for
/// people who are signed in (the sidebar is). Always a picture, never SVG,
/// and never sniffed.
pub async fn serve(_who: UserSession, context: Context) -> Response {
    let here = Ui::current().here;
    let path = here.split('?').next().unwrap_or("");
    let wanted = path
        .strip_prefix(ICON_PREFIX)
        .and_then(|rest| rest.split_once('/'));
    let Some((source, key)) = wanted else {
        return crate::web::pages::not_found::missing(&context).await;
    };
    // A member gets only the icons their own sidebar shows, so uploads and
    // admin-only apps can't be found by trying addresses (#215). Admins see
    // every icon (they choose them).
    match member_sees_icon(&context, &[source, ":", key].concat()).await {
        Err(error) => return server_error(error),
        Ok(false) => return crate::web::pages::not_found::missing(&context).await,
        Ok(true) => {}
    }
    match context.state.icons.stored(source, key).await {
        Err(error) => server_error(error),
        Ok(None) => crate::web::pages::not_found::missing(&context).await,
        Ok(Some(mut stored)) => {
            if context.query.get("tone") == Some("light") {
                let Some(light) = crate::icons::tone::lightened(stored).await else {
                    return crate::web::pages::not_found::missing(&context).await;
                };
                stored = light;
            }
            (
                [
                    (CONTENT_TYPE, stored.content_type),
                    (CACHE_CONTROL, KEPT_ICON_CACHE.to_string()),
                    (X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
                ],
                stored.data,
            )
                .into_response()
        }
    }
}

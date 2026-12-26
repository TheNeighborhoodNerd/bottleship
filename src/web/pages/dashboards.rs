//! Dashboards as people see them (roadmap step 9, f35-f37). Anyone may open
//! these addresses; what they are shown comes from the one access check.
//! A dashboard someone may not see answers exactly like one that doesn't
//! exist, except that a visitor who isn't signed in is offered the sign-in
//! page first.

use axum::http::StatusCode;
use axum::http::header::{CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use maud::{Markup, html};

use std::collections::{HashMap, HashSet};

use crate::auth::{Session, UserSession};
use crate::boards::shape::{self, Child, Shape};
use crate::boards::{faces, notes, reads};
use crate::dashboards::{Dashboard, DashboardId, Tile, TileKind};
use crate::integrations::Login;
use crate::web::Context;
use crate::web::board_day;
use crate::web::clock::Moment;
use crate::web::now;
use crate::web::pages::admin_connections::connection_form_url;
use crate::web::pages::common::{
    ADMIN_BOARD_CARD, ADMIN_BOARD_ITEM, ADMIN_BOARD_REFRESH, ADMIN_BOARD_SAVE,
    ADMIN_BOARD_SETTINGS, ADMIN_BOARD_TASK, ADMIN_DASHBOARD, ADMIN_TILE_SIZE, ADMIN_TILES_ARRANGE,
    DASHBOARD, DASHBOARD_CSS, DASHBOARD_STATUS, DASHBOARDS, TILE_ICON, redirect, server_error,
    sign_in_then, with_status,
};
use crate::web::pages::sign_in_boxes::login_words;
use crate::web::text::Text;
use crate::web::ui::{
    BOARD_EDIT_SCRIPT_PATH, DASHBOARD_SCRIPT_PATH, NEW_TAB_REL, Ui, hidden_field, page,
    screen_reader_context,
};
use serde_json::{Value, json};

fn is_admin(session: Option<&Session>) -> bool {
    matches!(session, Some(Session::Admin(_) | Session::TwoStepAdmin(_)))
}

pub fn dashboard_url(id: DashboardId) -> String {
    format!("{}?id={}", DASHBOARD, id.get())
}

/// `GET /dashboards`: the visitor's own board, opened straight away
/// (2026-11-26: a dashboard is for quick information, and opens on the
/// one board the person chose; #326): their home board if they chose
/// one (or their group's or rank's), else the first board they may see.
/// `?all=1` lists every board they may see.
pub async fn list(context: Context) -> Response {
    let viewer = match context
        .state
        .sites()
        .viewer_for(context.session.as_ref())
        .await
    {
        Err(error) => return server_error(error),
        Ok(viewer) => viewer,
    };
    let dashboards = match context
        .state
        .dashboards()
        .menu(&viewer, context.at_home)
        .await
    {
        Err(error) => return server_error(error),
        Ok(dashboards) => dashboards,
    };
    if dashboards.is_empty() && context.session.is_none() {
        return redirect(&sign_in_then(DASHBOARDS));
    }
    if context.query.get("all").is_none()
        && let Some(first) = dashboards.first()
    {
        let mut open = first.id;
        if let Some(session) = &context.session {
            match context
                .state
                .dashboards()
                .home_board(session, &viewer, context.at_home)
                .await
            {
                Err(error) => return server_error(error),
                // Only a board they may see now, in this menu.
                Ok(Some(home)) if dashboards.iter().any(|board| board.id == home) => open = home,
                Ok(_) => {}
            }
        }
        return redirect(&dashboard_url(open));
    }
    // The admin's overview (#323) sits on the list of every board, and on
    // this page when the admin has no board yet: Dashboards itself opens a
    // board (#326). Nobody but admins gets it.
    let overview = crate::web::pages::overview::section(&context, now()).await;
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::DashboardsTitle)) }
        @if let Some(overview) = overview { (overview) }
        @if dashboards.is_empty() {
            // #323 (j): admins are led to make one, members told who to ask.
            @if ui.shell.who == crate::web::shell::Who::Admin {
                (crate::web::ui::empty_state(&ui, Text::DashboardsEmpty, Text::DashboardsEmptyAdminHow, Some(crate::web::pages::common::ADMIN_DASHBOARDS)))
            } @else {
                (crate::web::ui::empty_state(&ui, Text::DashboardsEmpty, Text::DashboardsEmptyMemberHow, None))
            }
        } @else {
            ul {
                @for dashboard in &dashboards {
                    li { a href=(dashboard_url(dashboard.id)) { (dashboard.name) } }
                }
            }
        }
    };
    page(&ui, Text::DashboardsTitle, false, main)
}

fn dashboard_id(context: &Context) -> Option<DashboardId> {
    context
        .query
        .get("id")
        .and_then(|id| id.parse::<i64>().ok())
        .map(DashboardId::new)
}

/// `GET /dashboard?id=3`.
pub async fn show(context: Context) -> Response {
    let Some(id) = dashboard_id(&context) else {
        return not_found();
    };
    let viewer = match context
        .state
        .sites()
        .viewer_for(context.session.as_ref())
        .await
    {
        Err(error) => return server_error(error),
        Ok(viewer) => viewer,
    };
    let dashboard = match context
        .state
        .dashboards()
        .view(id, &viewer, context.at_home)
        .await
    {
        Err(error) => return server_error(error),
        Ok(None) if context.session.is_none() => {
            return redirect(&sign_in_then(&Ui::current().here));
        }
        Ok(None) => return not_found(),
        Ok(Some(dashboard)) => dashboard,
    };
    let mut dashboard = dashboard;
    if let Err(error) = load_own_alerts(&context, &mut dashboard).await {
        return server_error(error);
    }
    // The boards this visitor may see, for the switcher (#326).
    let boards: Vec<(DashboardId, String)> = match context
        .state
        .dashboards()
        .menu(&viewer, context.at_home)
        .await
    {
        Err(error) => return server_error(error),
        Ok(boards) => boards
            .into_iter()
            .map(|board| (board.id, board.name))
            .collect(),
    };
    let shape = match context.state.dashboards().shape(id).await {
        Err(error) => return server_error(error),
        Ok(shape) => shape,
    };
    let own_home = match &context.session {
        None => None,
        Some(session) => match context
            .state
            .dashboards()
            .own_home_board(session.account_id())
            .await
        {
            Err(error) => return server_error(error),
            Ok(own) => Some(own),
        },
    };
    // Edit mode (step 48, 64b): admins only; anyone else just sees the board.
    let editing = is_admin(context.session.as_ref())
        && context.query.get("edit").is_some_and(|edit| edit == "1");
    let connected = if editing {
        match context.state.dashboards().connected_kinds().await {
            Err(error) => return server_error(error),
            Ok(kinds) => match crate::integrations::registry::list(&context.state.db).await {
                Err(error) => return server_error(error),
                Ok(apps) => kinds
                    .into_iter()
                    .map(|kind| {
                        let name = apps
                            .iter()
                            .find(|app| app.on && app.integration.key == kind)
                            .map(|app| app.integration.name.clone());
                        (kind, name)
                    })
                    .collect(),
            },
        }
    } else {
        Vec::new()
    };
    let showing = Showing {
        admin: is_admin(context.session.as_ref()),
        editing,
        frames_on: shape.look.frames_on,
        acts: matches!(context.session, Some(Session::TwoStepAdmin(_)))
            && Ui::chosen_site() == crate::hub_site::HubSiteId::MAIN
            && !editing,
    };
    // A board without layouts is drawn the old way, without frames.
    let on_the_old_page = shape.layouts.is_empty() || shape.tabs.is_empty();
    let ui = Ui::current();
    let heading = if shape.look.page_title.is_empty() {
        dashboard.name.as_str()
    } else {
        shape.look.page_title.as_str()
    };
    let day = if editing {
        Markup::default()
    } else {
        match day_top(&context, &ui, &dashboard).await {
            Err(error) => return server_error(error),
            Ok(day) => day,
        }
    };
    // Default's globe lies behind that top panel, so its room is kept when
    // there is nothing to say there: while editing, and on a board with no
    // checked app. Not when the board's owner turned the top off.
    let globe_room = day.0.is_empty()
        && !shape.look.top_off
        && &*ui.theme == crate::theme::builtin::STANDARD
        && !ui.plain_look
        && ui.globe.show;
    let main = html! {
        // Default's top: how the apps are, and which were down in the last 24 hours.
        @if !day.0.is_empty() {
            section.day aria-label=(ui.t(Text::DayLabel)) data-day { (day) }
        } @else if globe_room {
            div.day aria-hidden="true" data-day {}
        }
        // The board's name with its tools beside it, not three links above
        // it (gap list 6): edit on the board first, as Homarr's pencil.
        // The board is the page, as Homarr's (2026-11-26: it looks and acts
        // the same): its name and the other boards in one switcher, its
        // tools as small buttons, nothing between them and the board.
        div.board-head {
            h1.visually-hidden { (heading) }
            @if boards.len() > 1 && boards.len() <= BOARD_PILLS && !editing {
                // A few boards: one press each.
                nav.board-pills aria-label=(ui.t(Text::BoardsLabel)) {
                    ul {
                        @for (board, name) in &boards {
                            li { a href=(dashboard_url(*board)) aria-current=[(*board == id).then_some("page")] { (name) } }
                        }
                    }
                }
            } @else if boards.len() > 1 && !editing {
                details.board-switch {
                    summary title=(ui.t(Text::BoardSwitchLabel)) {
                        span.board-name { (heading) }
                        (crate::web::shell::icon("chevron-down"))
                        span.visually-hidden { (ui.t(Text::BoardSwitchLabel)) }
                    }
                    ul {
                        @for (other, name) in boards.iter().filter(|(board, _)| *board != id) {
                            li { a href=(dashboard_url(*other)) { (name) } }
                        }
                        li.board-switch-all { a href=([DASHBOARDS, "?all=1"].concat()) { (ui.t(Text::BoardSwitchAll)) } }
                    }
                }
            } @else {
                p.board-name aria-hidden="true" { (heading) }
            }
            @if !editing {
                (light_key(&ui, &dashboard.tiles))
                div.board-tools {
                    // Other sites' domains take no forms but the contact page's.
                    @if let Some(own) = own_home && Ui::chosen_site() == crate::hub_site::HubSiteId::MAIN {
                        (home_button(&ui, id, own == Some(id)))
                    }
                    @if is_admin(context.session.as_ref()) {
                        a.icon-button href=(format!("{}?id={}", ADMIN_BOARD_SETTINGS, id.get())) title=(ui.t(Text::BoardSettingsLink)) {
                            (crate::web::shell::icon("settings")) span.visually-hidden { (ui.t(Text::BoardSettingsLink)) }
                        }
                        a.icon-button href=(format!("{}?id={}", ADMIN_DASHBOARD, id.get())) title=(ui.t(Text::EditDashboardLink)) {
                            (crate::web::shell::icon("lock")) span.visually-hidden { (ui.t(Text::EditDashboardLink)) }
                        }
                        a.button.button-secondary href=(edit_url(&context, id)) {
                            (crate::web::shell::icon("pencil")) (ui.t(Text::BoardEditStart))
                        }
                    }
                }
            }
            // Editing: Undo, Add widget and Discard (the script's) and one
            // button that saves; everything else is on the board itself
            // (2026-12-11, the new editor).
            @if editing {
                div.board-edit-controls role="group" aria-label=(ui.t(Text::BoardEditToolsLabel)) data-board-controls {
                    a.button href=(dashboard_url(id)) data-board-save title=(ui.t(Text::BoardEditDone)) {
                        (ui.t(Text::BoardEditSaveBoard))
                    }
                }
            }
        }
        @match context.query.get("notice") {
            // Saved from edit mode: a toast, as Homarr's, not a line that
            // pushes the board down.
            Some("board_saved") => {
                // An empty live region the script fills (so screen readers
                // announce it); without the script, an ordinary notice.
                div.toast role="status" data-toast data-text=(ui.t(Text::BoardSavedNotice))
                    data-close-label=(ui.t(Text::BoardEditClose)) {}
                noscript { (crate::web::ui::notice(&ui, crate::web::ui::NoticeKind::Done, Text::BoardSavedNotice)) }
            }
            Some("home_set") => (crate::web::ui::notice(&ui, crate::web::ui::NoticeKind::Done, Text::HomeBoardSetNotice)),
            Some("home_usual") => (crate::web::ui::notice(&ui, crate::web::ui::NoticeKind::Done, Text::HomeBoardUsualNotice)),
            _ => (Markup::default()),
        }
        @if dashboard.tiles.is_empty() && shape.containers.is_empty() && !editing {
            @if showing.admin {
                div.board-empty {
                    h2 { (ui.t(Text::BoardEmptyTitle)) }
                    p { (ui.t(Text::BoardEmptyHow)) }
                    a.button href=(edit_url(&context, id)) { (ui.t(Text::BoardEditStart)) }
                }
            } @else {
                p.board-empty { (ui.t(Text::DashboardNoTiles)) }
            }
        }
        @if on_the_old_page {
            (board(&ui, &dashboard, None))
        } @else {
            (grid_board(&ui, &dashboard, &shape, chosen_tab(&context, &shape), showing, &connected))
            @if editing {
                noscript {
                    (crate::web::pages::admin_board_edit::forms(
                        &ui, &dashboard, &shape, chosen_tab(&context, &shape),
                        context.query.get("edit_notice"),
                    ))
                }
            }
        }
    };
    let tab_title = if shape.look.meta_title.is_empty() {
        dashboard.name.clone()
    } else {
        shape.look.meta_title.clone()
    };
    let mut response = crate::web::ui::page_titled(&ui, &tab_title, false, main);
    // Only the pages this visitor's own frames name may load in one.
    if showing.frames()
        && !on_the_old_page
        && let Some(policy) = crate::web::page_policy_with_frames(
            &frame_origins(&dashboard),
            &video_origins(&dashboard),
        )
    {
        response
            .headers_mut()
            .insert(CONTENT_SECURITY_POLICY, policy);
        response.extensions_mut().insert(crate::web::OwnPolicy);
    }
    response
}

/// What Default shows over a dashboard ([`board_day`]); nothing in other themes,
/// which then read nothing for it, nor on a board whose owner turned it off.
async fn day_top(
    context: &Context,
    ui: &Ui,
    dashboard: &Dashboard,
) -> Result<Markup, crate::auth::AuthError> {
    // Default itself: themes made from its template have no look for it.
    if &*ui.theme != crate::theme::builtin::STANDARD {
        return Ok(Markup::default());
    }
    let apps = board_day::apps(&dashboard.tiles);
    if apps.is_empty() {
        return Ok(Markup::default());
    }
    let at = now();
    match context
        .state
        .dashboards()
        .day_outages(dashboard.id, apps, at)
        .await?
    {
        None => Ok(Markup::default()),
        Some(outages) => Ok(board_day::top(&dashboard.tiles, &outages)),
    }
}

/// Where this board's frames load from, for the items this visitor may see.
fn frame_origins(dashboard: &Dashboard) -> Vec<String> {
    let mut origins: Vec<String> = Vec::new();
    for tile in &dashboard.tiles {
        if tile.kind == TileKind::Frame
            && let Some(frame) = faces::frame(&tile.options)
            && !origins.contains(&frame.origin)
            && origins.len() < faces::MAX_FRAME_ORIGINS
        {
            origins.push(frame.origin);
        }
    }
    origins
}

/// Where this board's videos load from, for the items this visitor may see.
fn video_origins(dashboard: &Dashboard) -> Vec<String> {
    let mut origins: Vec<String> = Vec::new();
    for tile in &dashboard.tiles {
        if tile.kind == TileKind::Video
            && let Some(video) = faces::video(&tile.options)
            && !origins.contains(&video.origin)
            && origins.len() < faces::MAX_FRAME_ORIGINS
        {
            origins.push(video.origin);
        }
    }
    origins
}

/// Who a board is drawn for, and how.
#[derive(Debug, Clone, Copy, Default)]
pub struct Showing {
    pub admin: bool,
    pub editing: bool,
    /// The board's own switch for frames.
    pub frames_on: bool,
    /// An admin who may ask apps to do things.
    pub acts: bool,
}

impl Showing {
    /// Frames are drawn: switched on, and not while things are being moved.
    fn frames(self) -> bool {
        self.frames_on && !self.editing
    }
}

/// The tab asked for (`&tab=<id>`), if it is one of this board's, else the
/// first.
fn chosen_tab(context: &Context, shape: &Shape) -> i64 {
    let asked = context
        .query
        .get("tab")
        .and_then(|tab| tab.parse::<i64>().ok());
    shape
        .tabs
        .iter()
        .find(|tab| Some(tab.id) == asked)
        .or_else(|| shape.tabs.first())
        .map_or(0, |tab| tab.id)
}

/// Deepest containers go inside containers; deeper ones aren't drawn. Saving
/// refuses deeper, so only a hand-edited database meets this.
const MAX_CONTAINER_DEPTH: usize = 4;

/// A board on its grid (step 48): the tabs, then the chosen tab's items and
/// containers in Base's reading order. Where each sits, per screen size,
/// comes from [`board_css`]; without it they are a list in reading order.
pub fn grid_board(
    ui: &Ui,
    dashboard: &Dashboard,
    shape: &Shape,
    tab: i64,
    showing: Showing,
    connected: &[ConnectedKind],
) -> Markup {
    let editing = showing.editing;
    let id = dashboard.id.get();
    let status = format!("{}?id={}", DASHBOARD_STATUS, id);
    let tiles: HashMap<i64, &Tile> = dashboard
        .tiles
        .iter()
        .map(|tile| (tile.id.get(), tile))
        .collect();
    let visible: Vec<i64> = dashboard.tiles.iter().map(|tile| tile.id.get()).collect();
    let drawing = Drawing {
        ui,
        dashboard: id,
        shape,
        tiles: &tiles,
        visible: &visible,
        showing,
    };
    html! {
        link rel="stylesheet" href=(format!("{}?id={}", DASHBOARD_CSS, id));
        @if shape.tabs.len() > 1 {
            nav.board-tabs aria-label=(ui.t(Text::BoardTabsLabel)) {
                ul {
                    @for (at, board_tab) in shape.tabs.iter().enumerate() {
                        li {
                            // Keys 1 to 5 open the first five (dashboard.js, #116).
                            a href=(format!("{}&tab={}", dashboard_url(dashboard.id), board_tab.id))
                                aria-current=[(board_tab.id == tab).then_some("page")]
                                aria-keyshortcuts=[(at < 5).then(|| (at + 1).to_string())] {
                                (board_tab.name)
                            }
                        }
                    }
                }
            }
        }
        div.board.board-frame
            #board
            aria-label=(dashboard.name)
            data-dashboard=(id)
            data-status-url=[(!editing).then_some(status.as_str())]
            data-word-up=(ui.t(Text::StatusUp))
            data-word-down=(ui.t(Text::StatusDown))
            data-word-unknown=(ui.t(Text::NotCheckedMark))
            data-word-unknown-said=(ui.t(Text::StatusUnknown))
            data-editing[editing]
            data-board-state=[editing.then(|| edit_state(dashboard, shape, connected).to_string())]
            data-board-words=[editing.then(|| edit_words(ui).to_string())]
            data-save-url=[editing.then_some(ADMIN_BOARD_SAVE)]
            data-item-url=[editing.then_some(ADMIN_BOARD_ITEM)]
            data-card-url=[editing.then_some(ADMIN_BOARD_CARD)]
            data-leave-url=[editing.then(|| dashboard_url(dashboard.id))]
            data-connections-url=[editing.then_some(crate::web::pages::common::ADMIN_CONNECTIONS)] {
            @if editing {
                // Every tab, so the editor can move things between them.
                @for board_tab in &shape.tabs {
                    div.board-tab-panel data-tab=(board_tab.id) hidden[board_tab.id != tab] {
                        (drawing.grid(board_tab.id, 0))
                    }
                }
            } @else {
                (drawing.grid(tab, 0))
            }
        }
        p.visually-hidden aria-live="polite" data-announce {}
        @if editing {
            div.board-problems role="alert" data-board-problems {}
            script src=(BOARD_EDIT_SCRIPT_PATH) defer {}
        } @else {
            script src=(DASHBOARD_SCRIPT_PATH) defer {}
        }
    }
}

/// A kind of app that has a connection, and its name while its integration
/// is on.
type ConnectedKind = (String, Option<String>);

/// The board as edit mode starts from: layouts, tabs, containers and items
/// with their places by layout, the change counter, and the kinds that can
/// be added from the board itself.
fn edit_state(dashboard: &Dashboard, shape: &Shape, connected: &[ConnectedKind]) -> Value {
    let places = |places: &[shape::Place]| -> Value {
        let mut by_layout = serde_json::Map::new();
        for place in places {
            by_layout.insert(
                place.layout.to_string(),
                json!({
                    "parent": place.parent, "x": place.rect.x, "y": place.rect.y,
                    "w": place.rect.w, "h": place.rect.h,
                }),
            );
        }
        Value::Object(by_layout)
    };
    let layouts: Vec<Value> = shape
        .layouts
        .iter()
        .map(|layout| {
            json!({
                "id": layout.id, "name": layout.name, "columns": layout.columns,
                "breakpoint": layout.breakpoint,
                "base": layout.role == shape::Role::Base,
            })
        })
        .collect();
    let tabs: Vec<Value> = shape
        .tabs
        .iter()
        .map(|tab| json!({ "id": tab.id, "name": tab.name }))
        .collect();
    let containers: Vec<Value> = shape
        .containers
        .iter()
        .map(|container| {
            json!({
                "id": container.id, "name": container.name,
                "options": container.options.to_json(),
                "places": places(&container.places),
            })
        })
        .collect();
    let items: Vec<Value> = dashboard
        .tiles
        .iter()
        .map(|tile| {
            let id = tile.id.get();
            json!({
                "id": id, "kind": tile.kind.key(), "title": tile.title,
                "options": tile.options,
                "address": (tile.kind == TileKind::Link).then_some(tile.address.as_str()),
                "places": shape.items.get(&id).map_or(json!({}), |list| places(list)),
            })
        })
        .collect();
    let kinds: Vec<Value> = crate::boards::widgets::DEFINITIONS
        .iter()
        .filter(|definition| {
            definition.addable_in_edit_mode()
                && definition.offered_with(&Ui::current().shell.ghostship)
        })
        .map(|definition| {
            json!({
                "kind": definition.kind, "name": definition.name,
                "description": definition.description,
                "w": definition.width, "h": definition.height,
                // Reads an app, and none of the apps it reads is connected yet.
                // A graph can show hosts without any app.
                "needs": definition.kind != "graph"
                    && !definition.integrations.is_empty()
                    && !connected.iter().any(|(kind, _)| definition.shows(kind)),
                // The services it can show, for the picker's filter: the
                // built-in ones, then connected ones from plugins (#597).
                "services": definition.integrations.iter().filter_map(|key| {
                    crate::integrations::built_in(key).map(|found| json!({"key": key, "name": found.name}))
                }).chain(connected.iter().filter_map(|(key, name)| {
                    let own = definition.integrations.contains(&key.as_str());
                    (!own && definition.shows(key)).then_some(())?;
                    name.as_ref().map(|name| json!({"key": key, "name": name}))
                })).collect::<Vec<Value>>(),
            })
        })
        .collect();
    json!({
        "board": dashboard.id.get(), "changes": shape.changes,
        "layouts": layouts, "tabs": tabs, "containers": containers, "items": items,
        "kinds": kinds,
    })
}

/// The editor's words, from the one list of texts.
fn edit_words(ui: &Ui) -> Value {
    let mut words = serde_json::Map::new();
    for (key, text) in [
        ("save", Text::BoardEditSave),
        ("undo", Text::BoardEditUndo),
        ("redo", Text::BoardEditRedo),
        ("add_widget", Text::BoardEditAddWidget),
        ("more", Text::BoardEditMore),
        ("add_here", Text::BoardEditAddHere),
        ("add_any", Text::BoardEditAddAny),
        ("add_hint", Text::BoardEditAddHint),
        ("cell", Text::BoardEditCell),
        ("change", Text::BoardEditChange),
        ("finished", Text::BoardEditFinished),
        ("back", Text::BoardEditBack),
        ("undone", Text::BoardEditUndone),
        ("redone", Text::BoardEditRedone),
        ("removed", Text::BoardEditRemoved),
        ("width", Text::BoardEditWidth),
        ("height", Text::BoardEditHeight),
        ("not_loaded", Text::BoardEditNotLoaded),
        ("add", Text::BoardEditAdd),
        ("add_tab", Text::BoardEditAddTab),
        ("rename_tab", Text::BoardEditRenameTab),
        ("rename", Text::BoardEditRename),
        ("tab_left", Text::BoardEditTabLeft),
        ("tab_right", Text::BoardEditTabRight),
        ("remove_tab", Text::BoardEditRemoveTab),
        ("remove_tab_ask", Text::BoardEditRemoveTabAsk),
        ("tab_removed", Text::BoardEditTabRemoved),
        ("tab_tools", Text::BoardEditTabTools),
        ("add_container", Text::BoardEditAddContainer),
        ("new_connection", Text::BoardEditNewConnection),
        ("remove", Text::BoardEditRemove),
        ("duplicate", Text::BoardEditDuplicate),
        ("move_to", Text::BoardEditMoveTo),
        ("how_to", Text::BoardEditHowTo),
        ("card_hint", Text::BoardEditCardHint),
        ("leave", Text::BoardEditLeave),
        ("placed", Text::BoardEditPlaced),
        ("unsaved", Text::BoardEditUnsaved),
        ("arrange_for", Text::BoardEditArrangeFor),
        ("discard", Text::BoardEditDiscard),
        ("keep", Text::BoardEditKeep),
        ("not_saved", Text::BoardEditNotSaved),
        ("new_item", Text::BoardEditNewItem),
        ("name", Text::BoardEditName),
        ("tab", Text::BoardEditTab),
        ("container", Text::BoardEditContainer),
        ("collapsible", Text::BoardEditCollapsible),
        ("deck", Text::BoardEditDeck),
        ("deck_rotate", Text::BoardEditDeckRotate),
        ("deck_seconds", Text::BoardEditDeckSeconds),
        ("deck_note", Text::BoardEditDeckNote),
        ("deck_add", Text::BoardEditDeckAdd),
        ("deck_rename", Text::BoardEditDeckRename),
        ("deck_earlier", Text::BoardEditDeckEarlier),
        ("deck_later", Text::BoardEditDeckLater),
        ("deck_remove", Text::BoardEditDeckRemove),
        ("deck_settings", Text::BoardEditDeckSettings),
        ("deck_menu", Text::BoardEditDeckMenu),
        ("deck_cards", Text::DeckCards),
        ("deck_card", Text::DeckCard),
        ("deck_previous", Text::DeckPrevious),
        ("deck_next", Text::DeckNext),
        ("full", Text::BoardEditFull),
        ("close", Text::BoardEditClose),
        ("picked", Text::BoardEditPicked),
        ("dropped", Text::BoardEditDropped),
        ("cancelled", Text::BoardEditCancelled),
        ("saving", Text::BoardEditSaving),
        ("settings", Text::BoardItemSettingsLink),
        ("menu", Text::BoardEditMenu),
        ("search", Text::BoardEditSearch),
        ("service", Text::BoardEditService),
        ("any_service", Text::BoardEditAnyService),
        ("needs_connection", Text::BoardEditNeedsConnection),
        ("no_match", Text::BoardEditNoMatch),
        ("group_basics", Text::BoardEditGroupBasics),
        ("group_info", Text::BoardEditGroupInfo),
        ("group_media", Text::BoardEditGroupMedia),
        ("group_downloads", Text::BoardEditGroupDownloads),
        ("group_network", Text::BoardEditGroupNetwork),
        ("move_left", Text::BoardEditMoveLeft),
        ("move_right", Text::BoardEditMoveRight),
        ("move_up", Text::BoardEditMoveUp),
        ("move_down", Text::BoardEditMoveDown),
        ("wider", Text::BoardEditWider),
        ("narrower", Text::BoardEditNarrower),
        ("taller", Text::BoardEditTaller),
        ("shorter", Text::BoardEditShorter),
        ("place", Text::BoardEditPlace),
        ("size", Text::BoardEditSize),
    ] {
        words.insert(key.to_string(), Value::String(ui.t(text).into_owned()));
    }
    Value::Object(words)
}

/// What drawing one board needs, so each grid can draw the grids inside it.
struct Drawing<'a> {
    ui: &'a Ui,
    dashboard: i64,
    shape: &'a Shape,
    tiles: &'a HashMap<i64, &'a Tile>,
    visible: &'a [i64],
    showing: Showing,
}

impl Drawing<'_> {
    fn grid(&self, section: i64, depth: usize) -> Markup {
        html! {
            ul.board-grid id=(shape::grid_id(section)) {
                @for child in self.shape.children(section, self.visible) {
                    @match child {
                        Child::Item(tile) => {
                            @if let Some(tile) = self.tiles.get(&tile) {
                                li class=(tile.css_classes())
                                    id=(shape::item_id(tile.id.get()))
                                    data-tile=(tile.id.get())
                                    data-title=(tile.title) {
                                    (tile_face(self.ui, tile, self.dashboard, self.showing))
                                }
                            }
                        }
                        Child::Container(container) => {
                            @if depth < MAX_CONTAINER_DEPTH {
                                @if let Some(container) = self.shape.container(container) {
                                    li.board-container id=(shape::container_id(container.id)) {
                                        (self.container(container, depth))
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// A container: its name as a heading (or as the open-and-close button,
    /// when it can be closed) and its own grid.
    fn container(&self, container: &shape::Container, depth: usize) -> Markup {
        let inner = html! { div.board-frame { (self.grid(container.id, depth + 1)) } };
        html! {
            @if container.options.deck {
                (self.deck(container, depth))
            } @else if container.options.collapsible {
                details open {
                    summary { (container.name) }
                    (inner)
                }
            } @else {
                section aria-label=(container.name) {
                    @if container.options.show_label && !container.name.is_empty() {
                        h2.board-container-title { (container.name) }
                    }
                    (inner)
                }
            }
        }
    }

    /// A deck (#583): the containers directly inside are its cards. With the
    /// page's script one shows at a time; without it they follow each other.
    fn deck(&self, deck: &shape::Container, depth: usize) -> Markup {
        let cards: Vec<(i64, String)> = self
            .shape
            .cards(deck.id)
            .iter()
            .enumerate()
            .map(|(at, card)| {
                let name = if card.name.is_empty() {
                    self.ui
                        .t(Text::DeckCard)
                        .replace("{number}", &(at + 1).to_string())
                } else {
                    card.name.clone()
                };
                (card.id, name)
            })
            .collect();
        let label = self.ui.t(Text::DeckCards).replace("{name}", &deck.name);
        let rotate = deck.options.rotate.then_some(deck.options.seconds);
        html! {
            section.deck aria-label=(deck.name) data-rotate=[rotate] {
                div.deck-head {
                    @if deck.options.show_label && !deck.name.is_empty() {
                        h2.board-container-title { (deck.name) }
                    }
                    nav.board-pills.deck-pills {
                        ul role="tablist" aria-label=(label) {
                            @for (at, (id, name)) in cards.iter().enumerate() {
                                li role="presentation" {
                                    a role="tab" href={ "#" (shape::container_id(*id)) }
                                        id={ "t" (id) } aria-controls=(shape::container_id(*id))
                                        aria-selected=(if at == 0 { "true" } else { "false" }) {
                                        (name)
                                    }
                                }
                            }
                        }
                    }
                    div.deck-tools {
                        @if rotate.is_some() {
                            button.button.button-secondary.deck-pause type="button"
                                data-resume=(self.ui.t(Text::DeckResume)) {
                                (self.ui.t(Text::DeckPause))
                            }
                        }
                        button.icon-button.deck-previous type="button"
                            title=(self.ui.t(Text::DeckPrevious)) {
                            (crate::web::shell::icon("arrow-left"))
                            span.visually-hidden { (self.ui.t(Text::DeckPrevious)) }
                        }
                        button.icon-button.deck-next type="button"
                            title=(self.ui.t(Text::DeckNext)) {
                            (crate::web::shell::icon("arrow-right"))
                            span.visually-hidden { (self.ui.t(Text::DeckNext)) }
                        }
                    }
                }
                div.board-frame.deck-cards {
                    @if depth < MAX_CONTAINER_DEPTH {
                        @for (at, (id, name)) in cards.iter().enumerate() {
                            div.deck-card.is-shown[at == 0] id=(shape::container_id(*id))
                                role="tabpanel" aria-labelledby={ "t" (id) } {
                                h3.deck-card-name { (name) }
                                (self.grid(*id, depth + 2))
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The most boards shown side by side above the board; more go in a list.
const BOARD_PILLS: usize = 5;

/// Edit mode for the tab being looked at.
fn edit_url(context: &Context, id: DashboardId) -> String {
    let tab = context
        .query
        .get("tab")
        .filter(|tab| tab.parse::<i64>().is_ok());
    match tab {
        Some(tab) => format!("{}&edit=1&tab={tab}", dashboard_url(id)),
        None => format!("{}&edit=1", dashboard_url(id)),
    }
}

/// The board as someone's own home (step s64, 64d): one button, either way.
fn home_button(ui: &Ui, id: DashboardId, is_home: bool) -> Markup {
    html! {
        // A small house button beside the board's tools; its words are its
        // name for screen readers and its tooltip.
        form.board-home method="post" action=(crate::web::pages::common::DASHBOARD_HOME) {
            (crate::web::ui::hidden_field("id", &id.get().to_string()))
            @let words = if is_home { Text::HomeBoardUsualButton } else { Text::HomeBoardSetButton };
            @if is_home { (crate::web::ui::hidden_field("usual", "1")) }
            // Its name says what it does now; a class (not aria-pressed, which
            // would announce "pressed" with a changed name) marks the home one.
            button.icon-button.is-home[is_home] type="submit" title=(ui.t(words)) {
                (crate::web::shell::icon("house")) span.visually-hidden { (ui.t(words)) }
            }
        }
    }
}

/// `POST /dashboard/home`.
pub async fn make_home(who: UserSession, posted: crate::web::Posted) -> Response {
    let crate::web::Posted { context, answers } = posted;
    let Some(id) = answers
        .get("id")
        .and_then(|id| id.parse().ok())
        .map(DashboardId::new)
    else {
        return not_found();
    };
    let viewer = match context
        .state
        .sites()
        .viewer_for(context.session.as_ref())
        .await
    {
        Err(error) => return server_error(error),
        Ok(viewer) => viewer,
    };
    let usual = answers.get("usual") == Some("1");
    match context
        .state
        .dashboards()
        .set_own_home_board(
            who.account_id(),
            &viewer,
            context.at_home,
            (!usual).then_some(id),
        )
        .await
    {
        Err(error) => server_error(error),
        Ok(false) => not_found(),
        Ok(true) => redirect(&format!(
            "{}&notice={}",
            dashboard_url(id),
            if usual { "home_usual" } else { "home_set" }
        )),
    }
}

/// `GET /dashboard/board.css?id=3`: where this board's items sit, for the
/// items this visitor may see only (see [`shape::board_css`]). Answers a
/// board the visitor may not see like one that doesn't exist.
pub async fn board_css(context: Context) -> Response {
    let Some(id) = dashboard_id(&context) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let viewer = match context
        .state
        .sites()
        .viewer_for(context.session.as_ref())
        .await
    {
        Err(error) => return server_error(error),
        Ok(viewer) => viewer,
    };
    let dashboard = match context
        .state
        .dashboards()
        .view(id, &viewer, context.at_home)
        .await
    {
        Err(error) => return server_error(error),
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Ok(Some(dashboard)) => dashboard,
    };
    let shape = match context.state.dashboards().shape(id).await {
        Err(error) => return server_error(error),
        Ok(shape) => shape,
    };
    let visible: HashSet<i64> = dashboard.tiles.iter().map(|tile| tile.id.get()).collect();
    let headings: HashSet<i64> = dashboard
        .tiles
        .iter()
        .filter(|tile| tile.kind == TileKind::Heading)
        .map(|tile| tile.id.get())
        .collect();
    (
        [
            (CONTENT_TYPE, faces::CSS_CONTENT_TYPE),
            // Who may see which item changes with the visitor.
            (CACHE_CONTROL, faces::PER_VISITOR_CACHE),
        ],
        shape::board_css(&shape, &visible, &headings),
    )
        .into_response()
}

/// `GET /dashboard/picture?id=3&v=5`: a board's background picture, for
/// whoever may see the board; anyone else gets what a missing one gets.
pub async fn board_picture(context: Context) -> Response {
    let Some(id) = dashboard_id(&context) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let viewer = match context
        .state
        .sites()
        .viewer_for(context.session.as_ref())
        .await
    {
        Err(error) => return server_error(error),
        Ok(viewer) => viewer,
    };
    match context
        .state
        .dashboards()
        .board_picture(id, &viewer, context.at_home)
        .await
    {
        Err(error) => server_error(error),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Ok(Some(picture)) => (
            [
                (CONTENT_TYPE, picture.content_type),
                // Kept by this browser only: the address changes with the
                // picture, and who may see it can change.
                (CACHE_CONTROL, faces::PICTURE_CACHE),
            ],
            picture.data,
        )
            .into_response(),
    }
}

/// The grid of tiles. With the group list (`editing`), each tile gets the
/// admin's tools, and the status refresh is off.
pub fn board(
    ui: &Ui,
    dashboard: &Dashboard,
    editing: Option<&crate::web::pages::admin_dashboards::Editing<'_>>,
) -> Markup {
    let status = format!("{}?id={}", DASHBOARD_STATUS, dashboard.id.get());
    html! {
        ul.board.editing[editing.is_some()]
            #board
            aria-label=(dashboard.name)
            data-dashboard=(dashboard.id.get())
            data-status-url=[editing.is_none().then_some(status.as_str())]
            // A board laid out by its layouts is moved and resized on the
            // board itself (#382), so the old list doesn't offer it.
            data-arrange-url=[editing.filter(|e| !e.laid_out).is_some().then_some(ADMIN_TILES_ARRANGE)]
            data-resize-url=[editing.filter(|e| !e.laid_out).is_some().then_some(ADMIN_TILE_SIZE)]
            data-word-up=(ui.t(Text::StatusUp))
            data-word-down=(ui.t(Text::StatusDown))
            data-word-unknown=(ui.t(Text::NotCheckedMark))
            data-word-unknown-said=(ui.t(Text::StatusUnknown))
            data-word-moved=(ui.t(Text::TileMovedTo))
            data-word-failed=(ui.t(Text::TileChangeNotSaved)) {
            @for tile in &dashboard.tiles {
                li class=(tile.css_classes())
                    data-tile=(tile.id.get())
                    data-title=(tile.title)
                    data-width=(tile.width)
                    data-height=(tile.height) {
                    (tile_face(ui, tile, dashboard.id.get(), Showing::default()))
                    @if let Some(editing) = editing {
                        (crate::web::pages::admin_dashboards::tile_controls(ui, editing, tile))
                    }
                }
            }
        }
        p.visually-hidden aria-live="polite" data-announce {}
        script src=(DASHBOARD_SCRIPT_PATH) defer {}
    }
}

/// A tile's icon, if it has one: built-in ones drawn here, kept ones from
/// [`TILE_ICON`] (which checks the visitor may see this tile). Decorative:
/// the title says what it is.
fn tile_icon_markup(tile: &Tile, dashboard: i64) -> Markup {
    match &tile.icon {
        // An app with no picture gets its first letter on its colour, as
        // in the menu (Homarr batch, #116; `shell::named_icon`): one colour
        // for an app everywhere, and never an empty card.
        None if tile.kind == TileKind::App && !Ui::current().personal.high_contrast => {
            match tile.title.chars().find(|c| c.is_alphanumeric()) {
                Some(first) => {
                    let hue = crate::theme::app_colours::hue_for(&tile.title);
                    html! {
                        span class=(format!("item-icon{gap}letter-icon{gap}tint-{}", hue.key, gap = ' ')) aria-hidden="true" {
                            (first.to_uppercase())
                        }
                    }
                }
                None => html! {},
            }
        }
        None => html! {},
        Some(crate::sidebar::Icon::Ui(name)) => crate::web::shell::icon(name),
        Some(kept) => {
            let letter: String = tile
                .title
                .chars()
                .find(|c| c.is_alphanumeric())
                .map(|c| c.to_uppercase().collect())
                .unwrap_or_default();
            let hue = crate::theme::app_colours::hue_for(&tile.title);
            let word = kept.word();
            let source = [
                TILE_ICON,
                "?id=",
                &dashboard.to_string(),
                "&tile=",
                &tile.id.get().to_string(),
                "&icon=",
                &word,
            ]
            .concat();
            // A logo too dark for a dark page has a light copy on top of it,
            // and `--on-dark` says which is seen.
            if crate::icons::tone::is_dark(&word) {
                return html! {
                    span.item-icon.tile-icon.two-tone data-tint=(hue.key) {
                        img src=(source) alt="" width="20" height="20" loading="lazy";
                        img src=([source.as_str(), "&tone=light"].concat()) alt="" width="20" height="20" loading="lazy";
                    }
                };
            }
            html! {
                // `data-letter` and `data-tint`: what `dashboard.js` shows in
                // its place if the picture can't be had (an icon taken away).
                img.item-icon.tile-icon
                    src=(source)
                    data-letter=(letter) data-tint=(hue.key)
                    alt="" width="20" height="20" loading="lazy";
            }
        }
    }
}

/// A card's inside, as edit mode shows it: for a card being set up.
pub(crate) fn card_face(ui: &Ui, tile: &Tile, dashboard: DashboardId) -> Markup {
    let showing = Showing {
        admin: true,
        editing: true,
        frames_on: false,
        acts: false,
    };
    tile_face(ui, tile, dashboard.get(), showing)
}

/// What a tile shows.
fn tile_face(ui: &Ui, tile: &Tile, dashboard: i64, showing: Showing) -> Markup {
    match tile.kind {
        TileKind::App | TileKind::Link => {
            let face = faces::app_face(&tile.options);
            // An app's description is its shared app's (kept in the tile's
            // body when read); a link's is its own option (#528).
            let described = if tile.kind == TileKind::App {
                tile.body.as_str()
            } else {
                tile.options
                    .get("description")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
            };
            let described = described.lines().next().unwrap_or("").trim();
            let shown = !described.is_empty() && face.description == faces::DescriptionMode::Normal;
            let hover = faces::hover_title(&tile.title, described, face.description);
            html! {
                h2.tile-title {
                    // The name in full, for a card too small to show it.
                    @if face.new_tab {
                        a href=(tile.address_here) target="_blank" rel=(NEW_TAB_REL) title=(hover) {
                            (tile_icon_markup(tile, dashboard))
                            @if face.show_title {
                                span.tile-name { (tile.title) }
                            } @else {
                                span.visually-hidden { (tile.title) }
                            }
                            (screen_reader_context(ui, Text::OpensInNewTab, ""))
                        }
                    } @else {
                        a href=(tile.address_here) title=(hover) {
                            (tile_icon_markup(tile, dashboard))
                            @if face.show_title {
                                span.tile-name { (tile.title) }
                            } @else {
                                span.visually-hidden { (tile.title) }
                            }
                        }
                    }
                }
                @if shown {
                    p.tile-description { (described) }
                }
                p.tile-host { (host_of(&tile.address_here)) }
                @if tile.kind == TileKind::App && face.show_status {
                    (light(ui, tile))
                }
            }
        }
        TileKind::Note => note_face(ui, tile, showing),
        // A group's name across the row; the card is taken off in the style.
        TileKind::Heading => html! { h2.tile-heading { (tile.title) } },
        TileKind::Frame => frame_face(ui, tile, showing),
        TileKind::Video => video_face(ui, tile, showing),
        TileKind::Weather
        | TileKind::Feeds
        | TileKind::Calendar
        | TileKind::MediaServer
        | TileKind::Downloads
        | TileKind::MediaMissing
        | TileKind::Latest
        | TileKind::Cameras
        | TileKind::DnsHole
        | TileKind::Requests
        | TileKind::Indexers
        | TileKind::AppNews
        | TileKind::AirQuality
        | TileKind::VisitorMap => html! {
            // Every widget says what it is (testbench review, item 8): its
            // own title, or else the one app it reads, or else its kind.
            @if !tile.title.is_empty() {
                h2.tile-title { (tile.title) }
            } @else {
                h2.tile-title.widget-title { (widget_title(tile)) }
            }
            div.widget data-widget-for=(tile.id.get()) aria-live="polite" {
                (connected_markup(ui, tile, now(), dashboard))
            }
            // Outside `.widget`, which the script fills again at each read.
            @if showing.acts && tile.kind == TileKind::DnsHole && !tile.reads.is_empty() {
                (crate::web::pages::board_actions::buttons(dashboard, tile))
            }
            @if showing.admin && !showing.editing {
                form.tile-refresh method="post" action=(ADMIN_BOARD_REFRESH) {
                    (hidden_field("board", &dashboard.to_string()))
                    button.tile-refresh-button type="submit" title=(ui.t(Text::WidgetRefreshHelp)) {
                        (ui.t(Text::WidgetRefresh))
                    }
                }
            }
            @if showing.acts && tile.kind == TileKind::Downloads && !tile.reads.is_empty() {
                (crate::web::pages::board_actions::link(ui, dashboard, tile))
            }
        },
        TileKind::Widget => html! {
            h2.tile-title {
                @if tile.address.is_empty() {
                    (tile_icon_markup(tile, dashboard))
                    (tile.title)
                } @else {
                    a href=(tile.address) target="_blank" rel=(NEW_TAB_REL) {
                        (tile_icon_markup(tile, dashboard))
                        (tile.title)
                        (screen_reader_context(ui, Text::OpensInNewTab, ""))
                    }
                }
            }
            div.widget data-widget-for=(tile.id.get()) aria-live="polite" {
                (widget_body(ui, tile))
            }
        },
        TileKind::Alerts if crate::dashboards::shows_own_alerts(Some(&tile.options)) => {
            own_alerts_face(ui, tile)
        }
        TileKind::Checks | TileKind::Machines | TileKind::Containers | TileKind::Alerts => html! {
            @if !tile.title.is_empty() {
                h2.tile-title { (tile.title) }
            } @else {
                h2.tile-title.widget-title { (widget_title(tile)) }
            }
            div.widget data-widget-for=(tile.id.get()) aria-live="polite" {
                (view_markup(local_view(ui, tile, crate::web::now())))
            }
        },
        TileKind::Graph => html! {
            @if !tile.title.is_empty() {
                h2.tile-title { (tile.title) }
            } @else {
                h2.tile-title.widget-title { (widget_title(tile)) }
            }
            (super::dashboard_graph::spans(tile))
            div.widget data-widget-for=(tile.id.get()) aria-live="off" {
                (view_markup(local_view(ui, tile, crate::web::now())))
            }
        },
        TileKind::Machine => html! {
            h2.tile-title { (tile.title) }
            div.widget data-widget-for=(tile.id.get()) aria-live="polite" {
                (view_markup(machine_view(ui, tile, now())))
            }
        },
        TileKind::Clock => clock_face(ui, tile),
        TileKind::Bookmarks => bookmarks_face(ui, tile),
        TileKind::Countdown => countdown_face(ui, tile),
        TileKind::Timer => timer_face(ui, tile),
    }
}

/// The notebook item (step 48, 64e): its words, drawn from Markdown. Admins
/// can tick its boxes outside edit mode, unless its settings say not to.
fn note_face(ui: &Ui, tile: &Tile, showing: Showing) -> Markup {
    let form = format!("tasks-{}", tile.id.get());
    let ticking = (showing.admin && !showing.editing && faces::note_ticking(&tile.options))
        .then_some(notes::Ticking { form: &form });
    let new_tab = ui.t(Text::OpensInNewTab);
    let task = ui.t(Text::NoteTask);
    let words = notes::Words {
        new_tab: &new_tab,
        task: &task,
    };
    let drawn = notes::draw(&tile.body, words, ticking.as_ref());
    html! {
        @if !tile.title.is_empty() {
            h2.tile-title { (tile.title) }
        }
        @if tile.body.is_empty() && tile.title.is_empty() {
            p.tile-host { (ui.t(Text::NoteEmpty)) }
        }
        div.note-words { (drawn) }
        @if ticking.is_some() {
            form.note-tasks id=(form) method="post" action=(ADMIN_BOARD_TASK) {
                input type="hidden" name="id" value=(tile.id.get());
                input type="hidden" name="seen" value=(notes::seen(&tile.body));
            }
        }
    }
}

/// The frame item (step 48, 64e): another page inside the board, only where
/// the board's settings allow frames. Its title also opens the page by
/// itself, for pages that refuse to be framed.
/// A video item: a plain player, loading only from its own address, and
/// only where the board allows outside content (the frames switch).
fn video_face(ui: &Ui, tile: &Tile, showing: Showing) -> Markup {
    let video = faces::video(&tile.options);
    let name = match &video {
        Some(video) if tile.title.is_empty() => host_of(&video.address).to_string(),
        _ => tile.title.clone(),
    };
    html! {
        @match &video {
            None => {
                @if !name.is_empty() { h2.tile-title { (name) } }
                p.tile-host { (ui.t(Text::VideoNoAddress)) }
            }
            Some(video) => {
                h2.tile-title {
                    a href=(video.address) target="_blank" rel=(NEW_TAB_REL) {
                        (name)
                        (screen_reader_context(ui, Text::OpensInNewTab, ""))
                    }
                }
                @if showing.frames() {
                    // Autoplay only ever works without sound.
                    video.tile-video src=(video.address) title=(name)
                        preload="metadata" playsinline
                        controls[video.controls]
                        muted[video.muted || video.autoplay]
                        autoplay[video.autoplay] loop[video.autoplay] {}
                } @else if !showing.frames_on {
                    p.tile-host { (ui.t(Text::FramesOff)) }
                }
            }
        }
    }
}

fn frame_face(ui: &Ui, tile: &Tile, showing: Showing) -> Markup {
    let frame = faces::frame(&tile.options);
    let host = frame.as_ref().map(|frame| host_of(&frame.address));
    let name = match &host {
        Some(host) if tile.title.is_empty() => host.to_string(),
        _ => tile.title.clone(),
    };
    html! {
        @match &frame {
            None => {
                @if !name.is_empty() { h2.tile-title { (name) } }
                p.tile-host { (ui.t(Text::FrameNoAddress)) }
            }
            Some(frame) => {
                h2.tile-title {
                    a href=(frame.address) target="_blank" rel=(NEW_TAB_REL) {
                        (name)
                        (screen_reader_context(ui, Text::OpensInNewTab, ""))
                    }
                }
                @if showing.frames() {
                    iframe src=(frame.address) title=(name) loading="lazy"
                        referrerpolicy="no-referrer"
                        sandbox=(frame.sandbox)
                        allow=(frame.allow)
                        scrolling=[(!frame.scrolling).then_some("no")] {}
                } @else if !showing.frames_on {
                    p.tile-host { (ui.t(Text::FramesOff)) }
                }
            }
        }
    }
}

/// The date-and-time item (step 48, f161): its own title, another time
/// zone, the date or not, 24- or 12-hour, seconds, and up to six more
/// zones, as Homarr's clock has (dissection section 3.1). The server writes
/// the time once; the dashboard script ticks it with the same settings.
fn clock_face(ui: &Ui, tile: &Tile) -> Markup {
    let site_zone = ui
        .time_zone
        .iana_name()
        .unwrap_or(crate::auth::DEFAULT_TIME_ZONE);
    let clock = faces::clock(&tile.options, site_zone, |zone| {
        crate::auth::time_zone(zone).is_some()
    });
    let title = clock.title.as_deref().unwrap_or(tile.title.as_str());
    let (zone, format, with_date, others) =
        (&clock.zone, clock.format, clock.with_date, &clock.others);
    html! {
        @if !title.is_empty() {
            h2.tile-title { (title) }
        }
        p.clock { (clock_time(zone, format, with_date, clock.viewer_zone)) }
        @if !others.is_empty() {
            ul.world-clocks {
                @for other in others {
                    li {
                        span.world-clock-zone { (faces::zone_place(other)) }
                        (' ')
                        (clock_time(other, format, false, false))
                    }
                }
            }
        }
    }
}

/// The bookmarks item (step 48, 64c): a title, then its links as a grid,
/// a column or a row, each opening in a new tab or this one, with its
/// address (unless hidden) and, for an app, its light.
fn bookmarks_face(ui: &Ui, tile: &Tile) -> Markup {
    let settings = faces::bookmarks(&tile.options);
    let title = settings.title.as_deref().unwrap_or(tile.title.as_str());
    let (layout, new_tab, show_host) =
        (settings.layout_class, settings.new_tab, settings.show_host);
    html! {
        @if !title.is_empty() {
            h2.tile-title { (title) }
        }
        @if tile.bookmarks.is_empty() {
            p.tile-host { (ui.t(Text::DashboardNoTiles)) }
        } @else {
            ul.bookmarks class=(layout) {
                @for bookmark in &tile.bookmarks {
                    li {
                        @if new_tab {
                            a href=(bookmark.address) target="_blank" rel=(NEW_TAB_REL) {
                                (bookmark.name)
                                (screen_reader_context(ui, Text::OpensInNewTab, ""))
                            }
                        } @else {
                            a href=(bookmark.address) { (bookmark.name) }
                        }
                        @match bookmark.up {
                            Some(true) => { (' ') span.status.status-up { (ui.t(Text::StatusUp)) } }
                            Some(false) => { (' ') span.status.status-down { (ui.t(Text::StatusDown)) } }
                            None => {}
                        }
                        @if show_host {
                            span.tile-host { (host_of(&bookmark.address)) }
                        }
                    }
                }
            }
        }
    }
}

/// A countdown's date as it was typed: without a time when it is midnight.
fn countdown_date(at: i64, zone: &jiff::tz::TimeZone) -> String {
    crate::web::clock::input_value(at, zone)
        .replace('T', "\u{20}")
        .trim_end_matches("\u{20}00:00")
        .to_string()
}

/// The countdown item (step 48, 64e): each date and how long until it. The
/// server writes the time left once; the dashboard script ticks it.
fn countdown_face(ui: &Ui, tile: &Tile) -> Markup {
    let at = jiff::Timestamp::from_second(now()).unwrap_or(jiff::Timestamp::UNIX_EPOCH);
    let dates = faces::countdown(&tile.options, at, &ui.time_zone);
    let with_seconds = faces::countdown_seconds(&tile.options);
    let words = ui.t(if with_seconds {
        Text::CountdownLeftSeconds
    } else {
        Text::CountdownLeft
    });
    let passed = ui.t(Text::CountdownPassed);
    html! {
        @if !tile.title.is_empty() {
            h2.tile-title { (tile.title) }
        }
        @if dates.is_empty() {
            p.tile-host { (ui.t(Text::CountdownNone)) }
        } @else {
            ul.countdowns {
                @for date in &dates {
                    li {
                        span.countdown-name { (date.name) }
                        (' ')
                        time datetime=(Moment::in_zone(date.at, &jiff::tz::TimeZone::UTC).machine)
                            data-countdown-to=(date.at)
                            data-countdown-then=[date.then]
                            data-countdown-words=(words)
                            data-countdown-passed=(passed) {
                            @match date.seconds {
                                Some(seconds) => { (faces::time_left(&words, seconds)) }
                                None => { (passed) }
                            }
                        }
                        span.countdown-date { (countdown_date(date.at, &ui.time_zone)) }
                        @if let Some(from) = date.from && date.seconds.is_some() {
                            progress.widget-bar value=((at.as_second() - from).max(0)) max=((date.at - from).max(1))
                                data-countdown-from=(from) aria-label=(date.name) {}
                        }
                    }
                }
            }
        }
    }
}

/// The timer item (step 48, 64e). It runs in the visitor's browser, which
/// also remembers it; the server only draws the start.
fn timer_face(ui: &Ui, tile: &Tile) -> Markup {
    let timer = faces::timer(&tile.options);
    let first = if timer.pomodoro {
        Text::TimerFocus
    } else {
        Text::TimerRunning
    };
    let phase = format!("timer-{}", tile.id.get());
    html! {
        @if !tile.title.is_empty() {
            h2.tile-title { (tile.title) }
        }
        div.timer data-timer=(tile.id.get())
            data-pomodoro=[timer.pomodoro.then_some("1")]
            data-first=(timer.first)
            data-short=(timer.short_break)
            data-long=(timer.long_break)
            data-sessions=(timer.sessions)
            data-auto-breaks=[timer.auto_breaks.then_some("1")]
            data-auto-focus=[timer.auto_focus.then_some("1")]
            data-word-start=(ui.t(Text::TimerStart))
            data-word-pause=(ui.t(Text::TimerPause))
            data-word-done=(ui.t(Text::TimerDone))
            data-word-first=(ui.t(first))
            data-word-short=(ui.t(Text::TimerShortBreak))
            data-word-long=(ui.t(Text::TimerLongBreak)) {
            p.timer-phase id=(phase) aria-live="polite" { (ui.t(first)) }
            p.timer-left role="timer" aria-labelledby=(phase) { (faces::timer_time(timer.first)) }
            p.timer-buttons hidden {
                button.button type="button" data-timer-go { (ui.t(Text::TimerStart)) }
                (' ')
                button.button.button-secondary type="button" data-timer-reset { (ui.t(Text::TimerReset)) }
                @if timer.pomodoro {
                    (' ')
                    button.button.button-secondary type="button" data-timer-skip { (ui.t(Text::TimerSkip)) }
                }
            }
            noscript { p.tile-host { (ui.t(Text::TimerNeedsScripts)) } }
        }
    }
}

/// One ticking time: the server's reading now, and what the script needs
/// to keep it going. `viewer` lets the script use the browser's own zone
/// (#288); the server's reading, in `zone`, stays for pages without it.
fn clock_time(zone: &str, format: &str, with_date: bool, viewer: bool) -> Markup {
    let at = jiff::Timestamp::from_second(now()).unwrap_or(jiff::Timestamp::UNIX_EPOCH);
    let shown_zone = crate::auth::time_zone(zone).unwrap_or(jiff::tz::TimeZone::UTC);
    // The time large and the date under it, as the website's and Homarr's
    // clocks: the board's one big element.
    let zoned = at.to_zoned_datetime(shown_zone);
    let shown =
        jiff::fmt::strtime::format(faces::time_pattern(format, false), &zoned).unwrap_or_default();
    let date = jiff::fmt::strtime::format(faces::CLOCK_DATE, &zoned).unwrap_or_default();
    let machine = Moment::in_zone(now(), &jiff::tz::TimeZone::UTC).machine;
    html! {
        time datetime=(machine)
            data-clock-zone=(zone)
            data-clock-viewer=[viewer.then_some("1")]
            data-clock-format=(format)
            data-clock-date=[with_date.then_some("1")] {
                span.clock-time { (shown) }
                @if with_date { (' ') span.clock-date { (date) } }
            }
    }
}

/// What a widget shows now, as the page draws it. The dashboard script
/// draws the same from [`status`] (see [`widget_view`]).
fn widget_body(ui: &Ui, tile: &Tile) -> Markup {
    view_markup(widget_view(ui, tile))
}

/// A connected item as the board draws it: its face, then when it was last
/// read and a mark when the last try failed.
fn connected_markup(ui: &Ui, tile: &Tile, now: i64, dashboard: i64) -> Markup {
    html! {
        (view_markup(reads_view(ui, tile, now, dashboard)))
        (updated_footer(ui, tile, now))
    }
}

/// "Updated 2 minutes ago" (the oldest of the item's reads), with a mark
/// when a read failed but older lines are still shown.
fn updated_footer(ui: &Ui, tile: &Tile, now: i64) -> Markup {
    let oldest = tile
        .reads
        .iter()
        .filter(|read| read.lines.is_some())
        .filter_map(|read| read.fetched_at)
        .min();
    let failed = tile
        .reads
        .iter()
        .any(|read| read.problem.is_some() && read.lines.is_some());
    html! {
        @if let Some(at) = oldest {
            p.widget-updated {
                @if failed {
                    span.widget-stale title=(ui.t(Text::WidgetLastTryFailed)) role="img"
                        aria-label=(ui.t(Text::WidgetLastTryFailed)) { "!" }
                    (' ')
                }
                time datetime=(Moment::in_zone(at, &ui.time_zone).machine) {
                    (ui.t_with(Text::WidgetUpdatedAgo, &crate::uptime::duration_words((now - at).max(0))))
                }
            }
        }
    }
}

/// What an item of Bottleship's own data shows (status checks): one line per
/// check, or a table, in the order the item chose.
pub(crate) fn local_view(ui: &Ui, tile: &Tile, now: i64) -> WidgetView {
    use crate::dashboards::Local;
    match &tile.local {
        Some(Local::Machines(machines)) => machines_view(ui, tile, machines, now),
        Some(Local::Containers(rows)) => containers_view(ui, tile, rows),
        Some(Local::Alerts(rows)) => alerts_view(ui, rows),
        Some(Local::OwnAlerts(rows)) => own_alerts_view(ui, rows),
        Some(Local::Graph(graph)) => {
            WidgetView::Drawn(Box::new(super::dashboard_graph::charts(tile, graph)))
        }
        _ => checks_view(ui, tile),
    }
}

/// A plain line (no look, no cells) for the views below.
fn plain_line(main: String, sub: String) -> ShownLine {
    ShownLine {
        main,
        sub,
        waiting: false,
        look: crate::widgets::Look::Plain,
        cells: Vec::new(),
        total: false,
        source: String::new(),
        picture: None,
        code: None,
        link: None,
        day: None,
        when: None,
        graph: Graph::None,
    }
}

fn cell(label: String, text: String) -> crate::widgets::Cell {
    crate::widgets::Cell { label, text }
}

/// Every machine with Ghostship: a table, a list, or just its drives.
fn machines_view(
    ui: &Ui,
    tile: &Tile,
    machines: &[crate::dashboards::MachineHealth],
    now: i64,
) -> WidgetView {
    use crate::machines::words;
    let machines: Vec<_> = machines.iter().filter(|machine| machine.paired).collect();
    if machines.is_empty() {
        return WidgetView::Note(ui.t(Text::MachinesNone).into_owned());
    }
    let face = tile.options.get("face").and_then(|value| value.as_str());
    let share = |used: u64, total: u64| used.saturating_mul(100).checked_div(total).unwrap_or(0);
    if face == Some("compare") {
        let reading = tile.options.get("reading").and_then(|value| value.as_str());
        return compare_view(ui, &machines, reading, now);
    }
    let mut lines = Vec::new();
    for machine in machines {
        let silent = machine.silent(now);
        let state = ui
            .t(if silent {
                Text::MachinesSilent
            } else {
                Text::MachinesOnline
            })
            .into_owned();
        let Some(reading) = machine.reading.as_ref().filter(|_| !silent) else {
            let mut line = plain_line(machine.name.clone(), state.clone());
            line.cells = vec![cell(ui.t(Text::ContainersColState).into_owned(), state)];
            lines.push(line);
            continue;
        };
        let memory = share(reading.memory_used, reading.memory_total);
        let fullest = reading
            .disks
            .first()
            .map(|(_, used, total)| share(*used, *total));
        let hottest = reading.temperatures.first().map(|(_, degrees)| *degrees);
        if face == Some("drives") {
            for (name, used, total) in &reading.disks {
                let mut line = plain_line(
                    crate::dashboards::words::drive_title(&machine.name, name),
                    crate::dashboards::words::used_of(
                        &words::size(i64::try_from(*used).unwrap_or(0)),
                        &words::size(i64::try_from(*total).unwrap_or(0)),
                    ),
                );
                line.look = crate::widgets::Look::Bar {
                    value: share(*used, *total),
                    max: 100,
                };
                lines.push(line);
            }
            continue;
        }
        let mut sub = crate::dashboards::words::processor_and_memory(
            &ui.t(Text::MachinesColCpu),
            reading.cpu,
            &ui.t(Text::MachinesColMemory),
            memory,
        );
        if let Some(percent) = fullest {
            sub.push_str(&crate::dashboards::words::disk_part(
                &ui.t(Text::MachinesColDisk),
                percent,
            ));
        }
        if let Some(degrees) = hottest {
            sub.push_str(&crate::dashboards::words::heat_part(degrees));
        }
        let mut line = plain_line(machine.name.clone(), sub);
        line.graph = host_graph(machine, &ui.t(Text::MachinesColCpu), |reading| reading.1);
        line.cells = vec![
            cell(ui.t(Text::ContainersColState).into_owned(), state),
            cell(
                ui.t(Text::MachinesColCpu).into_owned(),
                format!("{}%", reading.cpu),
            ),
            cell(
                ui.t(Text::MachinesColMemory).into_owned(),
                format!("{memory}%"),
            ),
            cell(
                ui.t(Text::MachinesColDisk).into_owned(),
                fullest.map_or_else(String::new, |percent| format!("{percent}%")),
            ),
            cell(
                ui.t(Text::MachinesColHeat).into_owned(),
                hottest.map_or_else(String::new, crate::dashboards::words::heat),
            ),
        ];
        lines.push(line);
    }
    if face == Some("table") || face.is_none() {
        WidgetView::Table(lines)
    } else {
        WidgetView::Lines(lines)
    }
}

/// The containers Ghostship reports, worst first.
fn containers_view(ui: &Ui, tile: &Tile, rows: &[crate::dashboards::ContainerRow]) -> WidgetView {
    use crate::machines::words;
    let running_only = tile
        .options
        .get(crate::dashboards::words::OPTION_RUNNING_ONLY)
        .and_then(|value| value.as_bool())
        .unwrap_or(false);
    let mut rows: Vec<&crate::dashboards::ContainerRow> = rows
        .iter()
        .filter(|row| !running_only || row.state == "running")
        .collect();
    if rows.is_empty() {
        return WidgetView::Note(ui.t(Text::ContainersNone).into_owned());
    }
    let trouble = |row: &crate::dashboards::ContainerRow| {
        row.health.as_deref() == Some("unhealthy") || row.state != "running"
    };
    rows.sort_by_key(|row| {
        (
            !trouble(row),
            row.machine.to_lowercase(),
            row.name.to_lowercase(),
        )
    });
    let lines: Vec<ShownLine> = rows
        .into_iter()
        .map(|row| {
            let state = match row.health.as_deref() {
                Some(health) if health != "none" => {
                    crate::dashboards::words::state_with_health(&row.state, health)
                }
                _ => row.state.clone(),
            };
            let cpu = row
                .cpu_tenths
                .map(|tenths| format!("{}.{}%", tenths / 10, tenths % 10));
            let memory = row
                .memory_used
                .map(|used| words::size(i64::try_from(used).unwrap_or(0)));
            let mut sub = vec![row.machine.clone(), state.clone()];
            sub.extend(cpu.clone());
            sub.extend(memory.clone());
            let mut line = plain_line(row.name.clone(), crate::dashboards::words::joined(&sub));
            line.cells = vec![
                cell(
                    ui.t(Text::ContainersColMachine).into_owned(),
                    row.machine.clone(),
                ),
                cell(ui.t(Text::ContainersColState).into_owned(), state),
                cell(
                    ui.t(Text::ContainersColCpu).into_owned(),
                    cpu.unwrap_or_default(),
                ),
                cell(
                    ui.t(Text::ContainersColMemory).into_owned(),
                    memory.unwrap_or_default(),
                ),
            ];
            line
        })
        .collect();
    if tile.options.get("face").and_then(|value| value.as_str()) == Some("list") {
        WidgetView::Lines(lines)
    } else {
        WidgetView::Table(lines)
    }
}

/// What is wrong now, one line each, worst first.
/// Puts the alerts of whoever looks into the items that show them. Nobody
/// signed in: nothing.
pub(crate) async fn load_own_alerts(
    context: &Context,
    dashboard: &mut Dashboard,
) -> Result<(), crate::auth::AuthError> {
    let own = |tile: &Tile| {
        tile.kind == TileKind::Alerts && crate::dashboards::shows_own_alerts(Some(&tile.options))
    };
    let Some(session) = &context.session else {
        return Ok(());
    };
    if !dashboard.tiles.iter().any(own) {
        return Ok(());
    }
    let (account, admin) = (session.account_id().get(), is_admin(Some(session)));
    let (rows, _) = context
        .state
        .db
        .read(move |db| {
            crate::notifications::page(
                db,
                account,
                admin,
                None,
                false,
                crate::notifications::PER_PAGE,
            )
        })
        .await
        .map_err(crate::auth::AuthError::Db)?;
    for tile in dashboard.tiles.iter_mut().filter(|tile| own(tile)) {
        tile.local = Some(crate::dashboards::Local::OwnAlerts(rows.clone()));
    }
    Ok(())
}

/// An alerts item with the person's own alerts: the bell's lines, picked and
/// deleted as in the bell (shell.js does both), and Refresh, which without
/// the script loads the page again.
fn own_alerts_face(ui: &Ui, tile: &Tile) -> Markup {
    let sound = tile
        .options
        .get(crate::dashboards::words::OPTION_ALERTS_SOUND)
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let title = if tile.title.is_empty() {
        widget_title(tile)
    } else {
        tile.title.as_str()
    };
    html! {
        h2.tile-title.widget-title { (title) }
        button.bell-read.bell-pick.own-alerts-pick type="button" hidden
            data-done=(ui.t(Text::BellSelectDone)) {
            (ui.t(Text::BellSelect))
        }
        div.widget.own-alerts data-widget-for=(tile.id.get()) data-own-alerts data-sound[sound]
            aria-live="polite" {
            (view_markup(local_view(ui, tile, now())))
        }
        (crate::web::shell::bell_pick_bar(ui, &ui.here))
        div.tile-refresh {
            a.tile-refresh-button href=(ui.here) data-refresh-board { (ui.t(Text::WidgetRefresh)) }
        }
    }
}

fn own_alerts_view(ui: &Ui, rows: &[crate::notifications::Notification]) -> WidgetView {
    if rows.is_empty() {
        return WidgetView::Note(ui.t(Text::BellNone).into_owned());
    }
    WidgetView::Drawn(Box::new(html! {
        ul.bell-list {
            @for row in rows {
                li.bell-new[row.unread] {
                    input.bell-tick type="checkbox" hidden data-ids=(row.id) data-count="1"
                        aria-label={ (ui.t(Text::BellSelect)) (' ') (row.title) };
                    (crate::web::shell::bell_words(ui, &[row]))
                    (crate::web::shell::bell_whole(ui, &[row]))
                }
            }
        }
    }))
}

fn alerts_view(ui: &Ui, rows: &[crate::dashboards::AlertRow]) -> WidgetView {
    if rows.is_empty() {
        return WidgetView::Note(ui.t(Text::AlertsItemNone).into_owned());
    }
    let now = crate::web::now();
    WidgetView::Lines(
        rows.iter()
            .map(|row| {
                let detail = if row.detail.is_empty() {
                    ui.t(Text::AlertsCheckDown).into_owned()
                } else {
                    row.detail.clone()
                };
                let ago = crate::uptime::duration_words((now - row.since).max(0));
                plain_line(
                    row.source.clone(),
                    crate::dashboards::words::detail_for(&detail, &ago),
                )
            })
            .collect(),
    )
}

fn checks_view(ui: &Ui, tile: &Tile) -> WidgetView {
    use crate::dashboards::{CheckState, Local};
    let note = |text: Text| WidgetView::Note(ui.t(text).into_owned());
    let Some(Local::Checks(rows)) = &tile.local else {
        return note(Text::WidgetNothingToShow);
    };
    if rows.is_empty() {
        return note(Text::ChecksNone);
    }
    let option = |key: &str| tile.options.get(key).and_then(|value| value.as_str());
    let flag = |key: &str| {
        tile.options
            .get(key)
            .and_then(|value| value.as_bool())
            .unwrap_or(true)
    };
    // Worst first by default: down, then pending, maintenance, up.
    let rank = |state: CheckState| match state {
        CheckState::Down => 0,
        CheckState::Pending => 1,
        CheckState::Unknown => 2,
        CheckState::Maintenance => 3,
        CheckState::Paused => 4,
        CheckState::Up => 5,
    };
    let mut rows: Vec<&crate::dashboards::CheckRow> = rows.iter().collect();
    match option(crate::dashboards::words::OPTION_SORT_BY) {
        Some("name") => rows.sort_by_key(|row| row.name.to_lowercase()),
        Some("uptime") => {
            rows.sort_by_key(|row| (row.month.unwrap_or(i64::MAX), row.name.to_lowercase()))
        }
        _ => rows.sort_by_key(|row| (rank(row.state), row.name.to_lowercase())),
    }
    let (show_uptime, show_time) = (
        flag(crate::dashboards::words::OPTION_SHOW_UPTIME),
        flag(crate::dashboards::words::OPTION_SHOW_RESPONSE_TIME),
    );
    let show_bars = flag(crate::dashboards::words::OPTION_SHOW_BARS);
    let lines: Vec<ShownLine> = rows
        .into_iter()
        .map(|row| {
            let state = ui
                .t(match row.state {
                    CheckState::Up => Text::StatusUp,
                    CheckState::Down => Text::StatusDown,
                    CheckState::Pending => Text::MonitorPending,
                    CheckState::Paused => Text::WidgetPaused,
                    CheckState::Maintenance => Text::MaintenanceTitle,
                    CheckState::Unknown => Text::NotCheckedMark,
                })
                .into_owned();
            let uptime = row
                .month
                .map(|hundredths| format!("{}.{:02}%", hundredths / 100, hundredths % 100));
            let time = row.last_ms.map(crate::dashboards::words::milliseconds);
            let mut sub = vec![state.clone()];
            sub.extend(uptime.clone().filter(|_| show_uptime));
            sub.extend(time.clone().filter(|_| show_time));
            let mut cells = vec![crate::widgets::Cell {
                label: ui.t(Text::ChecksColStatus).into_owned(),
                text: state,
            }];
            if show_uptime {
                cells.push(crate::widgets::Cell {
                    label: ui.t(Text::ChecksColUptime).into_owned(),
                    text: uptime.unwrap_or_default(),
                });
            }
            if show_time {
                cells.push(crate::widgets::Cell {
                    label: ui.t(Text::ChecksColResponse).into_owned(),
                    text: time.unwrap_or_default(),
                });
            }
            ShownLine {
                main: row.name.clone(),
                sub: crate::dashboards::words::joined(&sub),
                waiting: matches!(row.state, CheckState::Unknown),
                look: crate::widgets::Look::Plain,
                cells,
                total: false,
                source: String::new(),
                picture: None,
                code: None,
                link: None,
                day: None,
                when: None,
                graph: if show_bars {
                    Graph::Bars(row.beats.clone())
                } else {
                    Graph::None
                },
            }
        })
        .collect();
    if option("face") == Some("table") {
        WidgetView::Table(lines)
    } else {
        WidgetView::Lines(lines)
    }
}

/// A widget's or a machine tile's lines (or its note).
pub(crate) fn view_markup(view: WidgetView) -> Markup {
    html! {
        @match view {
            WidgetView::Note(note) if note == Ui::current().t(Text::NotCheckedMark) => {
                p.widget-note title=(Ui::current().t(Text::StatusUnknown)) {
                    (super::uptime_pages::not_checked(&Ui::current()))
                }
            },
            WidgetView::Note(note) => p.widget-note { (note) },
            WidgetView::Drawn(drawn) => (*drawn),
            WidgetView::Month(grid, agenda) => (month_face(&grid, agenda)),
            WidgetView::Table(lines) => (table_face(&lines)),
            WidgetView::Map(lines) => (map_face(&lines)),
            WidgetView::Rich(lines) => ul.widget-rich {
                @for line in lines.iter().filter(|line| !line.total) {
                    li {
                        // Decorative: the title is beside it.
                        @match &line.picture {
                            Some(address) => img.rich-picture src=(address) alt="" loading="lazy"
                                width="48" height="72" decoding="async";
                            None => span.rich-picture aria-hidden="true" {},
                        }
                        div.rich-words {
                            span.widget-main { (line.main) }
                            @if let Some((machine, shown)) = &line.when {
                                time.widget-when datetime=(machine) { (shown) }
                            }
                            @if !line.sub.is_empty() {
                                span.widget-sub { (line.sub) }
                            }
                            @if let crate::widgets::Look::Bar { value, max } = line.look {
                                progress.widget-bar value=(value) max=(max) aria-label=(line.main) { (value) }
                            }
                        }
                    }
                }
            },
            WidgetView::Lines(lines) => ul.widget-lines {
                @for (index, line) in lines.iter().enumerate() {
                    // Calendar lines: a heading when the day changes.
                    @if let Some(day) = &line.day
                        && (index == 0 || lines[index - 1].day.as_ref() != Some(day))
                    {
                        li.widget-day { (day) }
                    }
                    @if !line.main.is_empty() { li class=(["look-", look_key(line.look)].concat()) {
                        span.widget-main {
                            @if let Some(address) = &line.link {
                                a href=(address) target="_blank" rel=(NEW_TAB_REL) {
                                    (line.main)
                                    (screen_reader_context(&Ui::current(), Text::OpensInNewTab, ""))
                                }
                            } @else {
                                (line.main)
                            }
                        }
                        @if let crate::widgets::Look::Bar { value, max } = line.look {
                            progress.widget-bar value=(value) max=(max) aria-label=(line.main) { (value) }
                        }
                        @if let Some((machine, shown)) = &line.when {
                            time.widget-when datetime=(machine) { (shown) }
                        }
                        @if line.waiting {
                            span.widget-sub title=(Ui::current().t(Text::StatusUnknown)) {
                                (super::uptime_pages::not_checked(&Ui::current()))
                                (line.sub.strip_prefix(Ui::current().t(Text::NotCheckedMark).as_ref()).unwrap_or_default())
                            }
                        } @else if !line.sub.is_empty() {
                            span.widget-sub { (line.sub) }
                        }
                        (graph_markup(&line.graph))
                    } }
                }
            },
        }
    }
}

/// The calendar: a month grid (a dot and the first titles on each day that
/// has events; days outside the month are dimmed), then the coming events as
/// the day-by-day list. The grid is a real table, so a screen reader gets
/// weeks, days and the events of each.
fn month_face(grid: &crate::web::month::Month, agenda: Vec<ShownLine>) -> Markup {
    html! {
        div.month {
            p.month-title { (grid.title) }
            table.month-grid {
                thead { tr { @for head in &grid.weekdays { th scope="col" { (head) } } } }
                tbody {
                    @for week in &grid.weeks {
                        tr {
                            @for day in week {
                                td class=(month_day_class(day)) {
                                    time datetime=(day.date) { (day.number) }
                                    @if day.count > 0 {
                                        ul.month-events {
                                            @for title in &day.titles { li { (title) } }
                                            @if day.count > day.titles.len() {
                                                li.month-more { ("+") (day.count - day.titles.len()) }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        (view_markup(WidgetView::Lines(agenda)))
    }
}

fn month_day_class(day: &crate::web::month::Day) -> String {
    let mut classes = String::from("month-day");
    for (on, name) in [
        (!day.in_month, "month-out"),
        (day.today, "month-today"),
        (day.count > 0, "month-busy"),
    ] {
        if on {
            classes.push(' ');
            classes.push_str(name);
        }
    }
    classes
}

/// The table face (widget faces, part 1): a real table, the name as each
/// row's header, a progress column when the lines have bars, then the
/// cells; a total is the footer. Headers are every label, in first-seen order.
/// On a narrow tile the CSS stacks each row as label and value pairs.
/// What an empty table cell shows.
const EMPTY_CELL: &str = "–";

/// The map face: the numbers, a world map with each country shaded by its
/// requests (five steps, the strongest for the busiest), and every country in a table
/// below, so the numbers never depend on colour (and countries too small for
/// the map are there too). Only shapes and codes from the map's own file are
/// drawn; names go in as escaped text.
fn map_face(lines: &[ShownLine]) -> Markup {
    use crate::boards::world_map::{WORLD, shade};
    let ui = Ui::current();
    let requests = |line: &ShownLine| {
        line.cells
            .first()
            .and_then(|cell| {
                cell.text
                    .replace([',', ' ', '\u{202f}'], "")
                    .parse::<u64>()
                    .ok()
            })
            .unwrap_or(0)
    };
    let mut counts: std::collections::HashMap<&str, (u64, &str)> = std::collections::HashMap::new();
    for line in lines.iter().filter(|line| !line.cells.is_empty()) {
        if let Some(code) = line.code.as_deref().filter(|code| WORLD.has(code)) {
            let entry = counts.entry(code).or_insert((0, line.main.as_str()));
            entry.0 += requests(line);
        }
    }
    let most = counts.values().map(|(count, _)| *count).max().unwrap_or(0);
    let (numbers, rows): (Vec<ShownLine>, Vec<ShownLine>) = lines
        .iter()
        .cloned()
        .partition(|line| line.look == crate::widgets::Look::Number && line.cells.is_empty());
    html! {
        @if !numbers.is_empty() {
            (view_markup(WidgetView::Lines(numbers)))
        }
        svg.visitor-map viewBox=(WORLD.view_box) role="img" aria-label=(ui.t(Text::VisitorMapLabel)) {
            @for (code, outline) in &WORLD.shapes {
                @match counts.get(code) {
                    Some((count, name)) => path class=(format!("visitor-shade-{}", shade(*count, most))) d=(outline) {
                        title { (crate::boards::world_map::title(name, *count)) }
                    },
                    None => path.visitor-shade-0 d=(outline) {},
                }
            }
        }
        (table_rows(&rows))
    }
}

fn table_face(lines: &[ShownLine]) -> Markup {
    // Big numbers (library counts, GeoMetrikks' totals) go above the table
    // as they are in the list, never as rows with nothing in their columns.
    let (numbers, lines): (Vec<ShownLine>, Vec<ShownLine>) = lines
        .iter()
        .cloned()
        .partition(|line| line.look == crate::widgets::Look::Number && line.cells.is_empty());
    html! {
        @if !numbers.is_empty() {
            (view_markup(WidgetView::Lines(numbers)))
        }
        (table_rows(&lines))
    }
}

fn table_rows(lines: &[ShownLine]) -> Markup {
    let ui = Ui::current();
    let (rows, totals): (Vec<&ShownLine>, Vec<&ShownLine>) =
        lines.iter().partition(|line| !line.total);
    // Every label any row or total has, in the order they first appear (an
    // app's total may have a column its rows don't, like NZBGet's speed).
    let mut headers: Vec<&str> = Vec::new();
    for cell in rows
        .iter()
        .chain(totals.iter())
        .flat_map(|line| line.cells.iter())
    {
        if !headers.contains(&cell.label.as_str()) {
            headers.push(cell.label.as_str());
        }
    }
    let bars = rows
        .iter()
        .any(|line| matches!(line.look, crate::widgets::Look::Bar { .. }));
    let width = 1 + usize::from(bars) + headers.len();
    let row = |line: &ShownLine| {
        // A line with nothing to put in columns (NZBGet's "the whole queue
        // is paused") is a note across the table, not a row of dashes.
        if line.cells.is_empty() && !matches!(line.look, crate::widgets::Look::Bar { .. }) {
            return html! {
                tr.widget-table-note { td colspan=(width) { (line.main) } }
            };
        }
        html! {
            tr {
                th scope="row" {
                    (line.main)
                    // Which app, when the item shows several.
                    @if !line.source.is_empty() {
                        span.widget-source { (line.source) }
                    }
                    (graph_markup(&line.graph))
                }
                @if bars {
                    td data-label=(ui.t(Text::WidgetColProgress)) {
                        @if let crate::widgets::Look::Bar { value, max } = line.look {
                            @let percent = value.saturating_mul(100) / max.max(1);
                            span.widget-cell {
                                progress.widget-bar value=(value) max=(max) aria-label=(line.main) { (percent) "%" }
                                span.widget-percent { (percent) "%" }
                            }
                        } @else {
                            span.widget-cell { (EMPTY_CELL) }
                        }
                    }
                }
                // By header, so a total with fewer cells lines up. Every cell
                // holds a value, a dash when empty, so a stacked row pairs
                // each label with its own value.
                @for (place, label) in headers.iter().enumerate() {
                    @let text = line.cells.iter().find(|cell| cell.label == *label).map(|cell| cell.text.as_str()).unwrap_or_default();
                    td data-label=(label) {
                        @if line.waiting && place == 0 {
                            span.widget-cell title=(ui.t(Text::StatusUnknown)) { (super::uptime_pages::not_checked(&ui)) }
                        } @else {
                            span.widget-cell { (if text.is_empty() { EMPTY_CELL } else { text }) }
                        }
                    }
                }
            }
        }
    };
    html! {
        div.widget-table-wrap {
            table.widget-table {
                thead {
                    tr {
                        th scope="col" { (ui.t(Text::WidgetColName)) }
                        @if bars { th scope="col" { (ui.t(Text::WidgetColProgress)) } }
                        @for label in &headers { th scope="col" { (label) } }
                    }
                }
                tbody { @for line in &rows { (row(line)) } }
                @if !totals.is_empty() {
                    tfoot { @for line in &totals { (row(line)) } }
                }
            }
        }
    }
}

fn look_key(look: crate::widgets::Look) -> &'static str {
    match look {
        crate::widgets::Look::Plain => "plain",
        crate::widgets::Look::Number => "number",
        crate::widgets::Look::Bar { .. } => "bar",
        crate::widgets::Look::Day => "day",
        crate::widgets::Look::Past => "past",
    }
}

/// A widget's lines, ready to show: moments in the site's time zone, past
/// ones left out, as many as the tile's height allows.
#[derive(Clone)]
pub(crate) struct ShownLine {
    pub(crate) main: String,
    /// Named values, for the table face.
    pub(crate) cells: Vec<crate::widgets::Cell>,
    /// A total: the table's footer row.
    pub(crate) total: bool,
    /// The app it came from, when the item shows several.
    pub(crate) source: String,
    pub(crate) look: crate::widgets::Look,
    /// For calendar lines: the day, shown as a heading when it changes.
    pub(crate) day: Option<String>,
    /// For the `datetime` attribute, and for people.
    pub(crate) when: Option<(String, String)>,
    pub(crate) sub: String,
    /// A check without an answer yet: `sub` starts with "?", said in words
    /// too, and so is its first cell.
    pub(crate) waiting: bool,
    /// For the rich face: where its picture is served (only the picture's
    /// key, never the app's path; widget faces, part 4).
    pub(crate) picture: Option<String>,
    /// A country's two-letter code, for the map face.
    pub(crate) code: Option<String>,
    /// Where the line leads on its app (admins only).
    pub(crate) link: Option<String>,
    /// A small picture of how it has been.
    pub(crate) graph: Graph,
}

/// The small picture under a line: how it has been lately (0.0.5).
#[derive(Clone, Default)]
pub(crate) enum Graph {
    #[default]
    None,
    /// A status check's last results, oldest first.
    Bars(Vec<crate::uptime::pulse::Mark>),
    /// A line: its points, and what it says in words.
    Line { points: String, said: String },
}

impl Graph {
    fn of(found: Option<(String, String)>) -> Self {
        found.map_or(Self::None, |(points, said)| Self::Line { points, said })
    }
}

/// Draws a [`Graph`]. Its words are its name for a screen reader; down and
/// missed bars are striped, so colour is never the only sign.
fn graph_markup(graph: &Graph) -> Markup {
    use crate::uptime::pulse::Mark;
    match graph {
        Graph::None => html! {},
        Graph::Bars(marks) if marks.is_empty() => html! {},
        Graph::Bars(marks) => {
            let missed = marks
                .iter()
                .filter(|mark| matches!(mark, Mark::Bump | Mark::Flat))
                .count();
            let said = Ui::current().t(Text::BeatsCount {
                passed: marks.len() - missed,
                missed,
            });
            html! {
                span.widget-bars role="img" aria-label=(said) title=(said) {
                    @for mark in marks { span.(crate::uptime::pulse_shape::bar_class(*mark)) {} }
                }
            }
        }
        Graph::Line { points, said } => html! {
            svg.widget-graph viewBox=(crate::machines::words::graph_box()) preserveAspectRatio="none"
                role="img" aria-label=(said) {
                title { (said) }
                polyline points=(points) {}
            }
        },
    }
}

#[derive(Clone)]
pub(crate) enum WidgetView {
    /// A short sentence instead of lines: not checked yet, not available,
    /// nothing to show.
    Note(String),
    Lines(Vec<ShownLine>),
    /// A month grid with the coming events listed under it (the calendar).
    Month(Box<crate::web::month::Month>, Vec<ShownLine>),
    /// The same lines as a table (the item's Look is Table; widget faces).
    Table(Vec<ShownLine>),
    /// Each line a small card with its picture (the item's Look is Rich;
    /// widget faces, part 4).
    Rich(Vec<ShownLine>),
    /// A world map shaded by each country's requests, its numbers above
    /// and the countries as a table below (the Visitor map's Map look;
    /// GeoMetrikks part 3).
    Map(Vec<ShownLine>),
    /// Already drawn: a graph item's charts (#585).
    Drawn(Box<Markup>),
}

fn widget_view(ui: &Ui, tile: &Tile) -> WidgetView {
    let Some(widget) = &tile.widget else {
        return WidgetView::Note(String::new());
    };
    let Some(lines) = &widget.lines else {
        // Visitors only learn it isn't available; the reason is for the
        // admin's editing page.
        return WidgetView::Note(
            ui.t(if widget.problem.is_some() {
                Text::WidgetUnavailable
            } else {
                Text::NotCheckedMark
            })
            .into_owned(),
        );
    };
    let showing = crate::widgets::showing(lines, tile.height, now());
    if showing.is_empty() {
        return WidgetView::Note(ui.t(widget.service.empty()).into_owned());
    }
    shown_lines(ui, showing)
}

/// A line's own numbers as a graph, from nothing to at least `least_top`
/// (fifty, unless its file says otherwise), so a low quiet line stays low.
fn day_graph(numbers: &[i64], title: &str, least_top: Option<u64>) -> Option<(String, String)> {
    if numbers.len() < 2 {
        return None;
    }
    let points: Vec<(i64, f64)> = (0..)
        .zip(numbers)
        .map(|(at, number)| {
            #[allow(clippy::cast_precision_loss)]
            let number = *number as f64;
            (at, number)
        })
        .collect();
    #[allow(clippy::cast_precision_loss)]
    let least_top = least_top.map_or(50.0, |top| top as f64);
    crate::machines::words::number_graph(title, &points, least_top, "")
}

/// One reading of every host over the last day, on one chart.
fn compare_view(
    ui: &Ui,
    machines: &[&crate::dashboards::MachineHealth],
    reading: Option<&str>,
    now: i64,
) -> WidgetView {
    use crate::web::pieces::chart::{self, Chart, Series, Top, Unit};
    let title = ui.t(match reading {
        Some("memory") => Text::MachinesColMemory,
        Some("disk") => Text::MachinesColDisk,
        _ => Text::MachinesColCpu,
    });
    let part = |point: &(i64, u8, u8, Option<u8>)| match reading {
        Some("memory") => Some(point.2),
        Some("disk") => point.3,
        _ => Some(point.1),
    };
    let labels: Vec<String> = machines
        .iter()
        .map(|machine| {
            // A host that is silent has no "now".
            let latest = machine
                .day
                .last()
                .filter(|_| !machine.silent(now))
                .and_then(part);
            crate::dashboards::words::compared(&machine.name, latest)
        })
        .collect();
    let series = machines
        .iter()
        .zip(&labels)
        .map(|(machine, label)| Series {
            label,
            points: machine
                .day
                .iter()
                .filter_map(|point| part(point).map(|value| (point.0, f64::from(value))))
                .collect(),
        })
        .collect();
    WidgetView::Drawn(Box::new(chart::card(&Chart {
        title: &title,
        subtitle: crate::dashboards::words::LAST_DAY,
        unit: Unit::Percent,
        series,
        from: now - 24 * 60 * 60,
        to: now,
        top: Top::Fixed(100.0),
        low: false,
    })))
}

/// A host's last day as a graph, of the processor or of the memory.
fn host_graph(
    health: &crate::dashboards::MachineHealth,
    title: &str,
    part: impl Fn(&(i64, u8, u8, Option<u8>)) -> u8,
) -> Graph {
    if health.day.len() < 2 {
        return Graph::None;
    }
    let points: Vec<(i64, f64)> = health
        .day
        .iter()
        .map(|reading| (reading.0, f64::from(part(reading))))
        .collect();
    Graph::of(crate::machines::words::graph(title, &points))
}

fn shown_lines(ui: &Ui, lines: Vec<crate::widgets::Line>) -> WidgetView {
    WidgetView::Lines(
        lines
            .into_iter()
            .map(|line| ShownLine {
                day: line.heading.or_else(|| {
                    (line.look == crate::widgets::Look::Day)
                        .then(|| line.at.map(|at| crate::web::clock::day(at, &ui.time_zone)))
                        .flatten()
                }),
                look: line.look,
                when: line.at.map(|at| {
                    let moment = Moment::in_zone(at, &ui.time_zone);
                    (moment.machine, moment.shown)
                }),
                main: line.main,
                sub: line.sub,
                waiting: false,
                cells: line.cells,
                total: line.total,
                source: line.source,
                picture: line.picture_key,
                code: line.code,
                link: line.link,
                graph: Graph::of(day_graph(
                    &line.graph,
                    &line
                        .graph_label
                        .unwrap_or_else(|| ui.t(Text::WidgetLastDay).into_owned()),
                    line.graph_top,
                )),
            })
            .collect(),
    )
}

/// Which connections of an item still need a login, with the way to each
/// one's form. For admins, who can add it; visitors learn nothing.
fn missing_logins(ui: &Ui, tile: &Tile) -> Option<Markup> {
    if ui.shell.who != crate::web::shell::Who::Admin {
        return None;
    }
    let missing: std::collections::BTreeMap<i64, (&str, &Login)> = tile
        .reads
        .iter()
        .filter_map(|read| {
            Some((
                read.connection,
                (read.name.as_str(), read.missing.as_ref()?),
            ))
        })
        .collect();
    if missing.is_empty() {
        return None;
    }
    Some(html! {
        @for (connection, (name, login)) in &missing {
            @let needs = ui
                .t(Text::ConnectionNeeds)
                .replacen("{what}", &login_words(ui, login), 1)
                .replacen("{app}", name, 1);
            @let add = if matches!(login, Login::NameAndPassword | Login::Two(..)) {
                Text::ConnectionAddThem
            } else {
                Text::ConnectionAddIt
            };
            p.widget-note {
                (needs) (crate::imports::words::SPACE)
                a href=(connection_form_url(*connection)) {
                    (ui.t(add))
                    span.visually-hidden { (crate::imports::words::SPACE) (name) }
                }
            }
        }
    })
}

/// What a weather, feeds or calendar item shows (step 48, 64e), from what
/// its connections last said. One that fails leaves the others showing;
/// why is for the App connections page, not for visitors. An admin is also
/// told, above what the others show, which app still needs its login: under
/// it, a small item would hide the line below its scroll.
fn reads_view(ui: &Ui, tile: &Tile, now: i64, dashboard: i64) -> WidgetView {
    let view = lines_view(ui, tile, now, dashboard);
    // Where nothing else shows, `lines_view` has drawn the asking itself.
    match missing_logins(ui, tile) {
        Some(asks) if !matches!(view, WidgetView::Drawn(_)) => {
            WidgetView::Drawn(Box::new(html! { (asks) (view_markup(view)) }))
        }
        _ => view,
    }
}

/// The item's own lines, or why there are none.
fn lines_view(ui: &Ui, tile: &Tile, now: i64, dashboard: i64) -> WidgetView {
    let note = |text: Text| WidgetView::Note(ui.t(text).into_owned());
    if tile.reads.is_empty() {
        // Neither the missing nor the queued: nothing is asked for.
        if tile.kind == TileKind::MediaMissing
            && reads::views_of("mediamissing", &tile.options).is_empty()
        {
            return note(Text::WidgetNothingToShow);
        }
        if ui.shell.who != crate::web::shell::Who::Admin {
            return note(Text::BoardItemNothingConnected);
        }
        // An admin gets the way there, not only the words.
        return WidgetView::Drawn(Box::new(html! {
            p.widget-note {
                (ui.t(Text::BoardItemNothingChosen)) (' ')
                a href=(format!("{}?id={}", ADMIN_BOARD_ITEM, tile.id.get())) { (ui.t(Text::BoardItemChooseLink)) }
            }
        }));
    }
    // A library read never answered (a Plex server has no library, so it
    // isn't asked) says nothing about whether the item was checked.
    let waiting = |read: &&reads::Read| {
        read.lines.is_none() && !(read.view == "library" && read.problem.is_none())
    };
    let asks = missing_logins(ui, tile);
    if tile.reads.iter().all(|read| read.lines.is_none()) {
        if let Some(asks) = asks {
            return WidgetView::Drawn(Box::new(asks));
        }
        return note(if tile.reads.iter().any(|read| read.problem.is_some()) {
            Text::WidgetUnavailable
        } else {
            Text::NotCheckedMark
        });
    }
    let (lines, nothing) = match tile.kind {
        TileKind::Calendar => (
            reads::calendar_lines(&tile.reads, &tile.options, now),
            Text::WidgetNothingComingSoon,
        ),
        TileKind::Feeds => (
            reads::feed_lines(&tile.reads, &tile.options),
            Text::WidgetNothingToShow,
        ),
        TileKind::Weather => (reads::weather_lines(&tile.reads), Text::WidgetNothingToShow),
        TileKind::AirQuality => (
            reads::airquality_lines(&tile.reads),
            Text::WidgetNothingToShow,
        ),
        TileKind::VisitorMap => (
            reads::visitor_lines(&tile.reads, &tile.options),
            Text::WidgetNothingToShow,
        ),
        TileKind::Latest => (
            reads::feed_lines(&tile.reads, &tile.options),
            Text::WidgetNothingToShow,
        ),
        TileKind::Downloads => (
            reads::download_lines(&tile.reads, &tile.options),
            Text::DownloadsNone,
        ),
        TileKind::MediaMissing => {
            let (queued, missing) = (ui.t(Text::MediaQueued), ui.t(Text::MediaMissing));
            (
                reads::missing_lines(&tile.reads, &tile.options, (&queued, &missing)),
                if tile.reads.iter().any(|read| read.view == "missing") {
                    Text::MediaMissingNone
                } else {
                    Text::MediaQueuedNone
                },
            )
        }
        TileKind::MediaServer => (
            reads::all_lines(&tile.reads, &tile.options),
            Text::WidgetNothingPlaying,
        ),
        _ => (
            reads::all_lines(&tile.reads, &tile.options),
            Text::WidgetNothingToShow,
        ),
    };
    if lines.is_empty() {
        if let Some(asks) = asks {
            return WidgetView::Drawn(Box::new(asks));
        }
        // An app that can't be read isn't one with nothing to show.
        return note(if tile.reads.iter().any(|read| read.problem.is_some()) {
            Text::WidgetUnavailable
        } else if tile.reads.iter().any(|read| waiting(&read)) {
            Text::NotCheckedMark
        } else {
            nothing
        });
    }
    if tile.kind == TileKind::Calendar
        && tile.options.get("face").and_then(|face| face.as_str()) != Some("list")
    {
        // The grid takes every dated line the connections gave, the agenda
        // below it only the coming ones.
        let events: Vec<(i64, String)> = tile
            .reads
            .iter()
            .flat_map(|read| read.lines.iter().flatten())
            .filter_map(|line| line.at.map(|at| (at, line.main.clone())))
            .collect();
        let monday_first = tile
            .options
            .get(crate::dashboards::words::OPTION_FIRST_DAY_OF_WEEK)
            .and_then(|day| day.as_str())
            != Some("sunday");
        let grid = crate::web::month::month(now, &ui.time_zone, &events, monday_first);
        let WidgetView::Lines(agenda) = shown_lines(ui, lines) else {
            return note(Text::WidgetNothingToShow);
        };
        return WidgetView::Month(Box::new(grid), agenda);
    }
    let shown = shown_lines(ui, lines);
    // The table face, where the item asks for it and its lines have cells.
    match shown {
        WidgetView::Lines(lines)
            if tile.options.get("face").and_then(|face| face.as_str()) == Some("table")
                && lines.iter().any(|line| !line.cells.is_empty()) =>
        {
            WidgetView::Table(lines)
        }
        // The rich face: each picture's key becomes its address on this
        // board, so only a visitor who may see the item can ask for it.
        WidgetView::Lines(lines)
            if tile.options.get("face").and_then(|face| face.as_str()) == Some("rich") =>
        {
            WidgetView::Rich(
                lines
                    .into_iter()
                    .map(|mut line| {
                        line.picture = line.picture.map(|key| {
                            crate::boards::line_pictures::address(dashboard, tile.id.get(), &key)
                        });
                        line
                    })
                    .collect(),
            )
        }
        WidgetView::Lines(lines)
            if tile.kind == TileKind::VisitorMap
                && tile.options.get("face").and_then(|face| face.as_str()) == Some("map") =>
        {
            WidgetView::Map(lines)
        }
        WidgetView::Lines(mut lines) => {
            // Other faces never name a picture.
            for line in &mut lines {
                line.picture = None;
            }
            WidgetView::Lines(lines)
        }
        other => other,
    }
}

/// What a server health tile shows: its machine's warnings first (worst
/// first), then the processor, memory, disks (fullest first) and
/// temperatures (hottest first), as many as the tile's height allows. A
/// machine gone quiet says since when instead of numbers that are no
/// longer "now"; the dashboard script draws the same from [`status`].
fn machine_view(ui: &Ui, tile: &Tile, now: i64) -> WidgetView {
    use crate::machines::words;
    let note = |text: Text| WidgetView::Note(ui.t(text).into_owned());
    let Some(health) = &tile.machine else {
        return note(Text::MachineTileGone);
    };
    if !health.paired {
        return note(Text::MachineTileWaiting);
    }
    let line = |main: String, sub: String, look: crate::widgets::Look, at: Option<i64>| ShownLine {
        main,
        sub,
        waiting: false,
        look,
        cells: Vec::new(),
        total: false,
        source: String::new(),
        picture: None,
        code: None,
        link: None,
        day: None,
        when: at.map(|at| {
            let moment = Moment::in_zone(at, &ui.time_zone);
            (moment.machine, moment.shown)
        }),
        graph: Graph::None,
    };
    let fresh = health
        .reading
        .as_ref()
        .filter(|reading| reading.at >= now - crate::machines::conditions::OFFLINE_SECONDS);
    let mut lines = Vec::new();
    if health.silent(now) {
        lines.push(match health.last_seen {
            Some(seen) => line(
                ui.t(Text::MachineTileNotHeardSince).into_owned(),
                String::new(),
                crate::widgets::Look::Past,
                Some(seen),
            ),
            None => line(
                ui.t(Text::MachineTileNotHeardYet).into_owned(),
                String::new(),
                crate::widgets::Look::Plain,
                None,
            ),
        });
    } else if fresh.is_none()
        && let Some(old) = &health.reading
    {
        lines.push(line(
            ui.t(Text::MachineTileNoNewReadingsSince).into_owned(),
            String::new(),
            crate::widgets::Look::Past,
            Some(old.at),
        ));
    }
    for warning in &health.warnings {
        let level = if warning.critical {
            Text::MachineTileCritical
        } else {
            Text::MachineTileWarning
        };
        lines.push(line(
            warning.detail.clone(),
            ui.t(level).into_owned(),
            crate::widgets::Look::Plain,
            None,
        ));
    }
    if let Some(reading) = fresh.filter(|_| !health.silent(now)) {
        let bytes = |value: u64| i64::try_from(value).unwrap_or(i64::MAX);
        let first = lines.len();
        lines.push(line(
            ui.t(Text::MachineTileProcessor).into_owned(),
            words::percent(u32::try_from(reading.cpu).map_or(100.0, f64::from)),
            crate::widgets::Look::Bar {
                value: reading.cpu,
                max: 100,
            },
            None,
        ));
        if reading.memory_total > 0 {
            lines.push(line(
                ui.t(Text::MachineTileMemory).into_owned(),
                words::used_of(bytes(reading.memory_used), bytes(reading.memory_total)),
                crate::widgets::Look::Bar {
                    value: reading.memory_used,
                    max: reading.memory_total,
                },
                None,
            ));
        }
        if let Some(line) = lines.get_mut(first) {
            line.graph = host_graph(health, &line.main, |reading| reading.1);
        }
        if let Some(line) = lines.get_mut(first + 1) {
            line.graph = host_graph(health, &line.main, |reading| reading.2);
        }
        for (name, used, total) in &reading.disks {
            lines.push(line(
                name.clone(),
                words::used_of(bytes(*used), bytes(*total)),
                crate::widgets::Look::Bar {
                    value: *used,
                    max: *total,
                },
                None,
            ));
        }
        for (name, degrees) in &reading.temperatures {
            lines.push(line(
                name.clone(),
                words::celsius(i16::try_from(*degrees).map_or(0.0, f32::from)),
                crate::widgets::Look::Plain,
                None,
            ));
        }
    }
    if lines.is_empty() {
        return note(Text::MachineTileNoReadings);
    }
    lines.truncate(3 * usize::from(tile.height.max(1)));
    WidgetView::Lines(lines)
}

/// The name a widget with no title of its own shows: the one app it reads
/// (App news of one app says that app's name), or else its kind's name, as
/// the picker calls it.
fn widget_title(tile: &Tile) -> &str {
    match tile.reads.as_slice() {
        [one] if tile.kind == TileKind::AppNews && !one.name.trim().is_empty() => one.name.as_str(),
        _ => crate::boards::widgets::definition(tile.kind.key())
            .map_or("", |definition| definition.name),
    }
}

/// The up/down light, in words as well as colour. The word is also its
/// hover text, for a card so small only the shape shows.
fn light(ui: &Ui, tile: &Tile) -> Markup {
    let id = tile.id.get();
    let (shown, word) = match tile.up {
        Some(true) => ("up", ui.t(Text::StatusUp)),
        Some(false) => ("down", ui.t(Text::StatusDown)),
        None => ("unknown", ui.t(Text::StatusUnknown)),
    };
    html! {
        p.status.status-up[shown == "up"].status-down[shown == "down"].status-unknown[shown == "unknown"]
            data-status-for=(id) title=(word) {
            @if tile.up.is_none() { (super::uptime_pages::not_checked(ui)) } @else { (word) }
        }
    }
}

/// What the lights on app cards mean (testbench review, item 10): on a
/// board with small cards only the shape shows, so its key is beside the
/// board's tools. Shown when any app card has a light.
fn light_key(ui: &Ui, tiles: &[Tile]) -> Markup {
    let lit = tiles
        .iter()
        .any(|tile| tile.kind == TileKind::App && faces::app_face(&tile.options).show_status);
    html! {
        @if lit {
            ul.board-legend {
                li.status.status-up { (ui.t(Text::StatusUp)) }
                li.status.status-down { (ui.t(Text::StatusDown)) }
                li.status.status-unknown title=(ui.t(Text::StatusUnknown)) { (super::uptime_pages::not_checked(ui)) }
            }
        }
    }
}

/// The machine part of an address, shown under an app's name.
fn host_of(address: &str) -> &str {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    rest.split(['/', '?', '#']).next().unwrap_or(rest)
}

/// `GET /dashboard/status?id=3`: the app lights and widgets this visitor
/// may see, for the script.
/// `{"tiles":[{"id":4,"up":true}],"widgets":[{"id":5,"note":null,"lines":[{"main":"…","when":["…","…"],"sub":"…"}]}]}`.
/// Only what the page itself shows: never an address or a key.
pub async fn status(context: Context) -> Response {
    let Some(id) = dashboard_id(&context) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let viewer = match context
        .state
        .sites()
        .viewer_for(context.session.as_ref())
        .await
    {
        Err(error) => return server_error(error),
        Ok(viewer) => viewer,
    };
    let dashboard = match context
        .state
        .dashboards()
        .view(id, &viewer, context.at_home)
        .await
    {
        Err(error) => return server_error(error),
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Ok(Some(dashboard)) => dashboard,
    };
    let mut dashboard = dashboard;
    if let Err(error) = load_own_alerts(&context, &mut dashboard).await {
        return server_error(error);
    }
    let tiles: Vec<Value> = dashboard
        .tiles
        .iter()
        .filter(|tile| tile.kind == TileKind::App)
        .map(|tile| json!({ "id": tile.id.get(), "up": tile.up }))
        .collect();
    let ui = Ui::current();
    let day = match day_top(&context, &ui, &dashboard).await {
        Err(error) => return server_error(error),
        Ok(day) => day.into_string(),
    };
    let at = now();
    // This request loads no page frame, so `ui` doesn't say who is asking.
    // An admin's items must say the same after a refresh as on the page.
    let mut for_reads = ui.clone();
    if is_admin(context.session.as_ref()) {
        for_reads.shell.who = crate::web::shell::Who::Admin;
    }
    let widgets: Vec<Value> = dashboard
        .tiles
        .iter()
        .filter_map(|tile| match tile.kind {
            TileKind::Widget => Some((tile, widget_view(&ui, tile))),
            TileKind::Machine => Some((tile, machine_view(&ui, tile, at))),
            TileKind::Checks
            | TileKind::Machines
            | TileKind::Containers
            | TileKind::Alerts
            | TileKind::Graph => Some((tile, local_view(&ui, tile, at))),
            kind if kind.is_connected() => Some((tile, reads_view(&for_reads, tile, at, id.get()))),
            _ => None,
        })
        .map(|(tile, view)| {
            // The widget as the page draws it, so the script shows the same
            // face (a table stays a table) without drawing it twice.
            let drawn = if tile.kind.is_connected() {
                html! { (view_markup(view.clone())) (updated_footer(&ui, tile, at)) }
            } else {
                view_markup(view.clone())
            }
            .into_string();
            let (note, lines) = match view {
                WidgetView::Note(note) => (Some(note), Vec::new()),
                WidgetView::Drawn(_) => (None, Vec::new()),
                WidgetView::Lines(lines)
                | WidgetView::Table(lines)
                | WidgetView::Rich(lines)
                | WidgetView::Map(lines)
                | WidgetView::Month(_, lines) => (None, lines),
            };
            let lines: Vec<Value> = lines
                .iter()
                .map(|line| {
                    let bar = match line.look {
                        crate::widgets::Look::Bar { value, max } => Some([value, max]),
                        _ => None,
                    };
                    json!({
                        "main": line.main,
                        "when": line.when.as_ref().map(|(machine, shown)| [machine, shown]),
                        "sub": line.sub,
                        "look": look_key(line.look),
                        "bar": bar,
                        "day": line.day,
                    })
                })
                .collect();
            json!({ "id": tile.id.get(), "note": note, "lines": lines, "html": drawn })
        })
        .collect();
    let mut answer = json!({ "tiles": tiles, "widgets": widgets });
    // Only where there is one: other themes get the answer they always had.
    if !day.is_empty() {
        answer["day"] = Value::String(day);
    }
    (
        [
            (CONTENT_TYPE, "application/json"),
            (CACHE_CONTROL, "no-store"),
        ],
        answer.to_string(),
    )
        .into_response()
}

pub(super) fn not_found() -> Response {
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::DashboardNotFoundTitle)) }
        p { (ui.t(Text::DashboardNotFoundBody)) }
        p { a href=(DASHBOARDS) { (ui.t(Text::NavDashboards)) } }
    };
    with_status(
        StatusCode::NOT_FOUND,
        page(&ui, Text::DashboardNotFoundTitle, false, main),
    )
}

/// `GET /dashboard/line-picture?id=<board>&tile=<item>&p=<key>`: a line's
/// picture (widget faces, part 4), from memory only: Bottleship fetched it
/// while reading the app, never now. Answered only to a visitor who may see
/// that board and that item (the check [`tile_icon`] makes), only for an
/// item drawing the rich face, and only for a key among the lines it draws.
/// A plain 404 otherwise.
pub async fn line_picture(context: Context) -> Response {
    use crate::boards::line_pictures;
    use axum::http::header::X_CONTENT_TYPE_OPTIONS;
    let missing = || StatusCode::NOT_FOUND.into_response();
    let (Some(id), Some(tile), Some(asked)) = (
        dashboard_id(&context),
        context
            .query
            .get("tile")
            .and_then(|tile| tile.parse::<i64>().ok()),
        context
            .query
            .get("p")
            .filter(|key| line_pictures::key_ok(key)),
    ) else {
        return missing();
    };
    let asked = asked.to_string();
    let viewer = match context
        .state
        .sites()
        .viewer_for(context.session.as_ref())
        .await
    {
        Err(error) => return server_error(error),
        Ok(viewer) => viewer,
    };
    let dashboard = match context
        .state
        .dashboards()
        .view(id, &viewer, context.at_home)
        .await
    {
        Err(error) => return server_error(error),
        Ok(None) => return missing(),
        Ok(Some(dashboard)) => dashboard,
    };
    let Some(tile) = dashboard.tiles.iter().find(|found| found.id.get() == tile) else {
        return missing();
    };
    if !crate::boards::widgets::shows_pictures(tile.kind.key(), &tile.options) {
        return missing();
    }
    // Among what the item draws now (after its own limits and filters)...
    let ui = Ui::current();
    let at = now();
    let drawn = match reads_view(&ui, tile, at, id.get()) {
        WidgetView::Rich(lines) => lines.iter().any(|line| {
            line.picture
                .as_deref()
                .is_some_and(|address| address.ends_with(&["&p=", asked.as_str()].concat()))
        }),
        _ => false,
    };
    if !drawn {
        return missing();
    }
    // ...and from the connection whose line it is.
    let found = tile.reads.iter().find_map(|read| {
        read.lines.as_ref()?.iter().find_map(|line| {
            let path = line.picture.as_deref()?;
            (line_pictures::key(read.connection, &read.address, path) == asked)
                .then(|| line_pictures::kept(read.connection, &read.address, path, at))
                .flatten()
        })
    });
    let Some((kind, bytes)) = found else {
        return missing();
    };
    let mut response = (
        [
            (CONTENT_TYPE, kind.to_string()),
            // Never a shared cache: who may see it depends on the visitor.
            (CACHE_CONTROL, line_pictures::CACHE_CONTROL.to_string()),
            (X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
        ],
        bytes,
    )
        .into_response();
    // Opened by itself, a file that is also a page can't run anything.
    response.headers_mut().insert(
        CONTENT_SECURITY_POLICY,
        axum::http::HeaderValue::from_static("sandbox"),
    );
    response.extensions_mut().insert(crate::web::OwnPolicy);
    response
}

/// `GET /dashboard/tile-icon?id=<dashboard>&tile=<tile>`: a tile's kept icon,
/// only for a visitor who may see that dashboard and that tile (the same
/// check as the dashboard page); a plain 404 otherwise, so a guesser learns
/// nothing about which icons are kept.
pub async fn tile_icon(context: Context) -> Response {
    use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS};
    let missing = || StatusCode::NOT_FOUND.into_response();
    let (Some(id), Some(tile)) = (
        dashboard_id(&context),
        context
            .query
            .get("tile")
            .and_then(|tile| tile.parse::<i64>().ok()),
    ) else {
        return missing();
    };
    // The address names the icon too, so a changed icon (or a tile number
    // used again) is never a picture the browser kept from before.
    let asked = context.query.get("icon").unwrap_or("").to_string();
    let viewer = match context
        .state
        .sites()
        .viewer_for(context.session.as_ref())
        .await
    {
        Err(error) => return server_error(error),
        Ok(viewer) => viewer,
    };
    let dashboard = match context
        .state
        .dashboards()
        .view(id, &viewer, context.at_home)
        .await
    {
        Err(error) => return server_error(error),
        Ok(None) => return missing(),
        Ok(Some(dashboard)) => dashboard,
    };
    let (source, key) = match dashboard
        .tiles
        .iter()
        .find(|found| found.id.get() == tile)
        .and_then(|found| found.icon.as_ref())
        .filter(|icon| icon.word() == asked)
    {
        Some(crate::sidebar::Icon::Selfhst(slug)) => ("selfhst", slug.clone()),
        Some(crate::sidebar::Icon::Upload(number)) => ("upload", number.to_string()),
        _ => return missing(),
    };
    match context.state.icons.stored(source, &key).await {
        Err(error) => server_error(error),
        Ok(None) => missing(),
        // Only ever pictures (what uploads and downloads keep), whatever a
        // restored file says.
        Ok(Some(stored)) if !matches!(stored.content_type.as_str(), "image/png" | "image/webp") => {
            missing()
        }
        Ok(Some(mut stored)) => {
            if context.query.get("tone") == Some("light") {
                let Some(light) = crate::icons::tone::lightened(stored).await else {
                    return missing();
                };
                stored = light;
            }
            (
                [
                    (CONTENT_TYPE, stored.content_type),
                    // Never a shared cache: who may see it depends on the visitor.
                    (CACHE_CONTROL, "private,max-age=86400".to_string()),
                    (X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
                ],
                stored.data,
            )
                .into_response()
        }
    }
}

#[cfg(test)]
#[path = "../local_item_tests.rs"]
mod local_item_tests;

#[cfg(test)]
mod graph_scale_tests {
    use super::day_graph;

    #[test]
    fn a_graph_scales_to_fifty_unless_told_otherwise() {
        let few = [0, 2, 5];
        let usual = day_graph(&few, "t", None);
        assert_eq!(usual, day_graph(&few, "t", Some(50)));
        // With a least top of one, the highest number sets the scale.
        let own = day_graph(&few, "t", Some(1));
        assert_eq!(own, day_graph(&few, "t", Some(5)));
        assert_ne!(own, usual);
    }
}

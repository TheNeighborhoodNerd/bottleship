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
use crate::web::Context;
use crate::web::clock::Moment;
use crate::web::now;
use crate::web::pages::common::{
    ADMIN_BOARD_ITEM, ADMIN_BOARD_SAVE, ADMIN_BOARD_SETTINGS, ADMIN_BOARD_TASK, ADMIN_DASHBOARD,
    ADMIN_TILE_SIZE, ADMIN_TILES_ARRANGE, DASHBOARD, DASHBOARD_CSS, DASHBOARD_STATUS, DASHBOARDS,
    TILE_ICON, redirect, server_error, sign_in_then, with_status,
};
use crate::web::text::Text;
use crate::web::ui::{
    BOARD_EDIT_SCRIPT_PATH, DASHBOARD_SCRIPT_PATH, NEW_TAB_REL, Ui, page, screen_reader_context,
};
use serde_json::{Value, json};

fn is_admin(session: Option<&Session>) -> bool {
    matches!(session, Some(Session::Admin(_) | Session::TwoStepAdmin(_)))
}

pub fn dashboard_url(id: DashboardId) -> String {
    format!("{}?id={}", DASHBOARD, id.get())
}

/// `GET /dashboards`: the visitor's own board, opened straight away
/// (2026-11-26: "The dashboard is for quick info. It needs to default to a
/// single board the user selects."; #326): their home board if they chose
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
    // The other boards this visitor may see, for the switcher (#326).
    let others: Vec<(DashboardId, String)> = match context
        .state
        .dashboards()
        .menu(&viewer, context.at_home)
        .await
    {
        Err(error) => return server_error(error),
        Ok(boards) => boards
            .into_iter()
            .filter(|board| board.id != id)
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
    let main = html! {
        // The board's name with its tools beside it, not three links above
        // it (gap list 6): edit on the board first, as Homarr's pencil.
        // The board is the page, as Homarr's (2026-11-26: "look and act
        // identical"): its name and the other boards in one switcher, its
        // tools as small buttons, nothing between them and the board.
        div.board-head {
            h1.visually-hidden { (heading) }
            @if !others.is_empty() && !editing {
                details.board-switch {
                    summary title=(ui.t(Text::BoardSwitchLabel)) {
                        span.board-name { (heading) }
                        (crate::web::shell::icon("chevron-down"))
                        span.visually-hidden { (ui.t(Text::BoardSwitchLabel)) }
                    }
                    ul {
                        @for (other, name) in &others {
                            li { a href=(dashboard_url(*other)) { (name) } }
                        }
                        li.board-switch-all { a href=([DASHBOARDS, "?all=1"].concat()) { (ui.t(Text::BoardSwitchAll)) } }
                    }
                }
            } @else {
                p.board-name aria-hidden="true" { (heading) }
            }
            @if !editing {
                div.board-tools {
                    // Other sites' domains take no forms but the contact page's.
                    @if let Some(own) = own_home && Ui::chosen_site() == crate::hub_site::HubSiteId::MAIN {
                        (home_button(&ui, id, own == Some(id)))
                    }
                    @if is_admin(context.session.as_ref()) {
                        a.icon-button href=(format!("{}&edit=1", dashboard_url(id))) title=(ui.t(Text::BoardEditModeLink)) {
                            (crate::web::shell::icon("pencil")) span.visually-hidden { (ui.t(Text::BoardEditModeLink)) }
                        }
                        a.icon-button href=(format!("{}?id={}", ADMIN_BOARD_SETTINGS, id.get())) title=(ui.t(Text::BoardSettingsLink)) {
                            (crate::web::shell::icon("settings")) span.visually-hidden { (ui.t(Text::BoardSettingsLink)) }
                        }
                        a.icon-button href=(format!("{}?id={}", ADMIN_DASHBOARD, id.get())) title=(ui.t(Text::EditDashboardLink)) {
                            (crate::web::shell::icon("lock")) span.visually-hidden { (ui.t(Text::EditDashboardLink)) }
                        }
                    }
                }
            }
            // Edit mode keeps the board as it is (2026-11-26: "look and
            // act identical" to Homarr): no toolbar row and no help
            // paragraph, only a few tools where the pencil was. The same
            // pencil saves and stops editing; "+" (added by the script)
            // adds; "?" holds the how-to; each card has a short keyboard hint.
            @if editing {
                div.board-edit-controls role="group" aria-label=(ui.t(Text::BoardEditToolsLabel)) data-board-controls {
                    details.board-edit-help-menu {
                        summary.icon-button aria-label=(ui.t(Text::BoardEditHelpLabel)) title=(ui.t(Text::BoardEditHelpLabel)) {
                            span aria-hidden="true" { "?" }
                        }
                        p.board-edit-how #board-how-to { (ui.t(Text::BoardEditHowTo)) }
                    }
                    a.icon-button.board-edit-toggle href=(dashboard_url(id)) data-board-save
                        aria-label=(ui.t(Text::BoardEditDone)) title=(ui.t(Text::BoardEditDone)) {
                        (crate::web::shell::icon("pencil"))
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
        @if dashboard.tiles.is_empty() {
            // Edit mode hides it once a card is added (board-edit.js).
            p.board-empty { (ui.t(Text::DashboardNoTiles)) }
        }
        @if on_the_old_page {
            (board(&ui, &dashboard, None))
        } @else {
            (grid_board(&ui, &dashboard, &shape, chosen_tab(&context, &shape), showing))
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
        && let Some(policy) = crate::web::page_policy_with_frames(&frame_origins(&dashboard))
    {
        response
            .headers_mut()
            .insert(CONTENT_SECURITY_POLICY, policy);
        response.extensions_mut().insert(crate::web::OwnPolicy);
    }
    response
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
            data-word-unknown=(ui.t(Text::StatusUnknown))
            data-editing[editing]
            data-board-state=[editing.then(|| edit_state(dashboard, shape).to_string())]
            data-board-words=[editing.then(|| edit_words(ui).to_string())]
            data-save-url=[editing.then_some(ADMIN_BOARD_SAVE)]
            data-item-url=[editing.then_some(ADMIN_BOARD_ITEM)]
            data-leave-url=[editing.then(|| dashboard_url(dashboard.id))] {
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

/// The board as edit mode starts from: layouts, tabs, containers and items
/// with their places by layout, the change counter, and the kinds that can
/// be added from the board itself.
fn edit_state(dashboard: &Dashboard, shape: &Shape) -> Value {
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
                "places": shape.items.get(&id).map_or(json!({}), |list| places(list)),
            })
        })
        .collect();
    let kinds: Vec<Value> = crate::boards::widgets::DEFINITIONS
        .iter()
        .filter(|definition| definition.addable_on_the_board())
        .map(|definition| {
            json!({
                "kind": definition.kind, "name": definition.name,
                "description": definition.description,
                "w": definition.width, "h": definition.height,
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
        ("cancel", Text::BoardEditCancel),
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
        ("layout", Text::BoardEditLayout),
        ("remove", Text::BoardEditRemove),
        ("remove_ask", Text::BoardEditRemoveAsk),
        ("duplicate", Text::BoardEditDuplicate),
        ("move_to", Text::BoardEditMoveTo),
        ("how_to", Text::BoardEditHowTo),
        ("card_hint", Text::BoardEditCardHint),
        ("leave", Text::BoardEditLeave),
        ("placed", Text::BoardEditPlaced),
        ("unsaved", Text::BoardEditUnsaved),
        ("add_menu", Text::BoardEditAddMenu),
        ("arrange_for", Text::BoardEditArrangeFor),
        ("discard", Text::BoardEditDiscard),
        ("keep", Text::BoardEditKeep),
        ("not_saved", Text::BoardEditNotSaved),
        ("new_item", Text::BoardEditNewItem),
        ("name", Text::BoardEditName),
        ("tab", Text::BoardEditTab),
        ("container", Text::BoardEditContainer),
        ("collapsible", Text::BoardEditCollapsible),
        ("full", Text::BoardEditFull),
        ("choose", Text::BoardEditChoose),
        ("close", Text::BoardEditClose),
        ("picked", Text::BoardEditPicked),
        ("dropped", Text::BoardEditDropped),
        ("cancelled", Text::BoardEditCancelled),
        ("saving", Text::BoardEditSaving),
        ("settings", Text::BoardItemSettingsLink),
        ("menu", Text::BoardEditMenu),
        ("search", Text::BoardEditSearch),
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
            @if container.options.collapsible {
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
    (
        [
            (CONTENT_TYPE, faces::CSS_CONTENT_TYPE),
            // Who may see which item changes with the visitor.
            (CACHE_CONTROL, faces::PER_VISITOR_CACHE),
        ],
        shape::board_css(&shape, &visible),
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
            data-word-unknown=(ui.t(Text::StatusUnknown))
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
        Some(kept) => html! {
            img.item-icon.tile-icon
                src=([TILE_ICON, "?id=", &dashboard.to_string(), "&tile=", &tile.id.get().to_string(), "&icon=", &kept.word()].concat())
                alt="" width="20" height="20" loading="lazy";
        },
    }
}

/// What a tile shows.
fn tile_face(ui: &Ui, tile: &Tile, dashboard: i64, showing: Showing) -> Markup {
    match tile.kind {
        TileKind::App | TileKind::Link => html! {
            h2.tile-title {
                // The name in full, for a card too small to show it.
                a href=(tile.address) target="_blank" rel=(NEW_TAB_REL) title=(tile.title) {
                    (tile_icon_markup(tile, dashboard))
                    (tile.title)
                    (screen_reader_context(ui, Text::OpensInNewTab, ""))
                }
            }
            p.tile-host { (host_of(&tile.address)) }
            @if tile.kind == TileKind::App {
                (light(ui, tile))
            }
        },
        TileKind::Note => note_face(ui, tile, showing),
        TileKind::Frame => frame_face(ui, tile, showing),
        TileKind::Weather
        | TileKind::Feeds
        | TileKind::Calendar
        | TileKind::MediaServer
        | TileKind::Downloads
        | TileKind::MediaMissing
        | TileKind::Latest
        | TileKind::DnsHole
        | TileKind::Requests
        | TileKind::Indexers
        | TileKind::AirQuality
        | TileKind::VisitorMap => html! {
            @if !tile.title.is_empty() {
                h2.tile-title { (tile.title) }
            }
            div.widget data-widget-for=(tile.id.get()) aria-live="polite" {
                (view_markup(reads_view(ui, tile, now(), dashboard)))
            }
            // Outside `.widget`, which the script fills again at each read.
            @if showing.acts
                && matches!(tile.kind, TileKind::Downloads | TileKind::DnsHole)
                && !tile.reads.is_empty()
            {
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
    let zoned = at.to_zoned(shown_zone);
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

/// A widget's or a machine tile's lines (or its note).
pub(crate) fn view_markup(view: WidgetView) -> Markup {
    html! {
        @match view {
            WidgetView::Note(note) => p.widget-note { (note) },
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
                    li class=(["look-", look_key(line.look)].concat()) {
                        span.widget-main { (line.main) }
                        @if let crate::widgets::Look::Bar { value, max } = line.look {
                            progress.widget-bar value=(value) max=(max) aria-label=(line.main) { (value) }
                        }
                        @if let Some((machine, shown)) = &line.when {
                            time.widget-when datetime=(machine) { (shown) }
                        }
                        @if !line.sub.is_empty() {
                            span.widget-sub { (line.sub) }
                        }
                    }
                }
            },
        }
    }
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
                @for label in &headers {
                    @let text = line.cells.iter().find(|cell| cell.label == *label).map(|cell| cell.text.as_str()).unwrap_or_default();
                    td data-label=(label) {
                        span.widget-cell { (if text.is_empty() { EMPTY_CELL } else { text }) }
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
    /// For the rich face: where its picture is served (only the picture's
    /// key, never the app's path; widget faces, part 4).
    pub(crate) picture: Option<String>,
    /// A country's two-letter code, for the map face.
    pub(crate) code: Option<String>,
}

#[derive(Clone)]
pub(crate) enum WidgetView {
    /// A short sentence instead of lines: not checked yet, not available,
    /// nothing to show.
    Note(String),
    Lines(Vec<ShownLine>),
    /// The same lines as a table (the item's Look is Table; widget faces).
    Table(Vec<ShownLine>),
    /// Each line a small card with its picture (the item's Look is Rich;
    /// widget faces, part 4).
    Rich(Vec<ShownLine>),
    /// A world map shaded by each country's requests, its numbers above
    /// and the countries as a table below (the Visitor map's Map look;
    /// GeoMetrikks part 3).
    Map(Vec<ShownLine>),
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
                Text::WidgetNotCheckedYet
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

fn shown_lines(ui: &Ui, lines: Vec<crate::widgets::Line>) -> WidgetView {
    WidgetView::Lines(
        lines
            .into_iter()
            .map(|line| ShownLine {
                day: (line.look == crate::widgets::Look::Day)
                    .then(|| line.at.map(|at| crate::web::clock::day(at, &ui.time_zone)))
                    .flatten(),
                look: line.look,
                when: line.at.map(|at| {
                    let moment = Moment::in_zone(at, &ui.time_zone);
                    (moment.machine, moment.shown)
                }),
                main: line.main,
                sub: line.sub,
                cells: line.cells,
                total: line.total,
                source: line.source,
                picture: line.picture_key,
                code: line.code,
            })
            .collect(),
    )
}

/// What a weather, feeds or calendar item shows (step 48, 64e), from what
/// its connections last said. One that fails leaves the others showing;
/// why is for the App connections page, not for visitors.
fn reads_view(ui: &Ui, tile: &Tile, now: i64, dashboard: i64) -> WidgetView {
    let note = |text: Text| WidgetView::Note(ui.t(text).into_owned());
    if tile.reads.is_empty() {
        // Neither the missing nor the queued: nothing is asked for.
        return note(
            if tile.kind == TileKind::MediaMissing
                && reads::views_of("mediamissing", &tile.options).is_empty()
            {
                Text::WidgetNothingToShow
            } else {
                Text::BoardItemNothingConnected
            },
        );
    }
    // A library read never answered (a Plex server has no library, so it
    // isn't asked) says nothing about whether the item was checked.
    let waiting = |read: &&reads::Read| {
        read.lines.is_none() && !(read.view == "library" && read.problem.is_none())
    };
    if tile.reads.iter().all(|read| read.lines.is_none()) {
        return note(if tile.reads.iter().any(|read| read.problem.is_some()) {
            Text::WidgetUnavailable
        } else {
            Text::WidgetNotCheckedYet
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
        // An app that can't be read isn't one with nothing to show.
        return note(if tile.reads.iter().any(|read| read.problem.is_some()) {
            Text::WidgetUnavailable
        } else if tile.reads.iter().any(|read| waiting(&read)) {
            Text::WidgetNotCheckedYet
        } else {
            nothing
        });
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
        look,
        cells: Vec::new(),
        total: false,
        source: String::new(),
        picture: None,
        code: None,
        day: None,
        when: at.map(|at| {
            let moment = Moment::in_zone(at, &ui.time_zone);
            (moment.machine, moment.shown)
        }),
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

/// The up/down light, in words as well as colour.
fn light(ui: &Ui, tile: &Tile) -> Markup {
    let id = tile.id.get();
    match tile.up {
        Some(true) => html! { p.status.status-up data-status-for=(id) { (ui.t(Text::StatusUp)) } },
        Some(false) => {
            html! { p.status.status-down data-status-for=(id) { (ui.t(Text::StatusDown)) } }
        }
        None => {
            html! { p.status.status-unknown data-status-for=(id) { (ui.t(Text::StatusUnknown)) } }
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
    let tiles: Vec<Value> = dashboard
        .tiles
        .iter()
        .filter(|tile| tile.kind == TileKind::App)
        .map(|tile| json!({ "id": tile.id.get(), "up": tile.up }))
        .collect();
    let ui = Ui::current();
    let at = now();
    let widgets: Vec<Value> = dashboard
        .tiles
        .iter()
        .filter_map(|tile| match tile.kind {
            TileKind::Widget => Some((tile, widget_view(&ui, tile))),
            TileKind::Machine => Some((tile, machine_view(&ui, tile, at))),
            kind if kind.is_connected() => Some((tile, reads_view(&ui, tile, at, id.get()))),
            _ => None,
        })
        .map(|(tile, view)| {
            // The widget as the page draws it, so the script shows the same
            // face (a table stays a table) without drawing it twice.
            let drawn = view_markup(view.clone()).into_string();
            let (note, lines) = match view {
                WidgetView::Note(note) => (Some(note), Vec::new()),
                WidgetView::Lines(lines)
                | WidgetView::Table(lines)
                | WidgetView::Rich(lines)
                | WidgetView::Map(lines) => (None, lines),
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
    (
        [
            (CONTENT_TYPE, "application/json"),
            (CACHE_CONTROL, "no-store"),
        ],
        json!({ "tiles": tiles, "widgets": widgets }).to_string(),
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
        Ok(Some(stored)) => (
            [
                (CONTENT_TYPE, stored.content_type),
                // Never a shared cache: who may see it depends on the visitor.
                (CACHE_CONTROL, "private,max-age=86400".to_string()),
                (X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
            ],
            stored.data,
        )
            .into_response(),
    }
}

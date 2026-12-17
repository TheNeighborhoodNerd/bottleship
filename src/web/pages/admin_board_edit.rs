//! Editing a board without JavaScript (step 48, 64b). Edit mode's page
//! carries, inside `noscript`, a small form per item (where it is and how
//! big, per layout) and forms to add a tab, a container or an item. Each
//! posts one change; [`crate::boards::edits`] makes it a whole save, checked
//! and written exactly as the script's save is.

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::AdminSession;
use crate::boards::edits::{Edit, EditRefused, Refused};
use crate::boards::grid::Rect;
use crate::boards::save::SaveRefused;
use crate::boards::shape::Shape;
use crate::boards::widgets;
use crate::dashboards::{Dashboard, DashboardId};
use crate::web::pages::common::{
    ADMIN_BOARD_EDIT, ADMIN_BOARD_ITEM, ADMIN_BOARD_REMOVE, ADMIN_DASHBOARDS, answer, redirect,
    server_error,
};
use crate::web::pages::dashboards::dashboard_url;
use crate::web::text::Text;
use crate::web::ui::{NoticeKind, Ui, hidden_field, notice, page, submit_button};
use crate::web::{Context, Posted, now};

/// The words a form's outcome is shown with, from the code in the address
/// the form sends the admin back to (`&edit_notice=`).
pub fn notice_for(ui: &Ui, code: &str) -> Option<Markup> {
    let (kind, text) = match code {
        "saved" => (NoticeKind::Done, Text::BoardNoJsSaved),
        "stale" => (NoticeKind::Important, Text::BoardSaveChangedElsewhere),
        "too_many" => (NoticeKind::Important, Text::BoardSaveTooMany),
        "no_tab" => (NoticeKind::Important, Text::BoardSaveNoTab),
        "name" => (NoticeKind::Important, Text::BoardSaveNameTooLong),
        "kind" => (NoticeKind::Important, Text::BoardSaveUnknownKind),
        "options" => (NoticeKind::Important, Text::BoardSaveOptions),
        "missing" => (NoticeKind::Important, Text::BoardSaveMissingPlace),
        "split" => (NoticeKind::Important, Text::BoardSaveSplitParent),
        "loop" => (NoticeKind::Important, Text::BoardSaveLoop),
        "grid" => (NoticeKind::Important, Text::BoardSaveGrid),
        "not_addable" => (NoticeKind::Important, Text::BoardNoJsNotAddable),
        "bad" => (NoticeKind::Important, Text::BoardSaveBadItem),
        _ => return None,
    };
    Some(notice(ui, kind, text))
}

/// The code for the first thing wrong (one notice is shown; the board
/// itself is unchanged, so the admin fixes one form at a time).
fn code_for(refused: &Refused) -> &'static str {
    match refused {
        Refused::Edit(EditRefused::NotAddable) => "not_addable",
        Refused::Edit(EditRefused::NoTab) => "no_tab",
        Refused::Save(problems) => match problems.first() {
            Some(SaveRefused::ChangedElsewhere) => "stale",
            Some(SaveRefused::TooMany { .. }) => "too_many",
            Some(SaveRefused::NoTab) => "no_tab",
            Some(SaveRefused::NameTooLong { .. }) => "name",
            Some(SaveRefused::UnknownKind { .. }) => "kind",
            Some(SaveRefused::Options { .. }) => "options",
            Some(SaveRefused::MissingPlace { .. }) => "missing",
            Some(SaveRefused::SplitParent { .. }) => "split",
            Some(SaveRefused::Loop { .. } | SaveRefused::TooDeep { .. }) => "loop",
            Some(SaveRefused::Grid { .. }) => "grid",
            Some(
                SaveRefused::WrongBoard
                | SaveRefused::BadId { .. }
                | SaveRefused::Unknown { .. }
                | SaveRefused::Incomplete { .. }
                | SaveRefused::Connections { .. }
                | SaveRefused::UnknownLayout { .. }
                | SaveRefused::UnknownParent { .. },
            )
            | Some(SaveRefused::Address { .. } | SaveRefused::App { .. })
            | None => "bad",
        },
    }
}

/// Back to the board's edit page, at the forms, saying how it went.
fn back(board: DashboardId, tab: Option<i64>, code: &str) -> Response {
    let tab = tab.map_or_else(String::new, |tab| format!("&tab={}", tab));
    redirect(&format!(
        "{}&edit=1{}&edit_notice={}#board-forms",
        dashboard_url(board),
        tab,
        code
    ))
}

fn number(answers: &crate::web::form::FormAnswers, name: &str) -> Option<i64> {
    answer(answers, name).trim().parse::<i64>().ok()
}

/// A cell number as the form shows it (from 1) back to the grid's (from 0).
fn cell(answers: &crate::web::form::FormAnswers, name: &str) -> Option<u16> {
    answer(answers, name)
        .trim()
        .parse::<u16>()
        .ok()
        .and_then(|shown| shown.checked_sub(1))
}

fn size(answers: &crate::web::form::FormAnswers, name: &str) -> Option<u16> {
    answer(answers, name).trim().parse::<u16>().ok()
}

/// The form field names for one layout's place.
fn field(what: &str, layout: i64) -> String {
    format!("{}_{}", what, layout)
}

/// `POST /admin/board/edit`: one change from a form (`do` says which).
pub async fn edit(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let (Some(board), Some(changes)) = (number(&answers, "board"), number(&answers, "changes"))
    else {
        return redirect(ADMIN_DASHBOARDS);
    };
    let board = DashboardId::new(board);
    let tab = number(&answers, "tab");
    let edit = match answer(&answers, "do") {
        "place" => {
            let (Some(item), Some(parent)) = (number(&answers, "item"), number(&answers, "parent"))
            else {
                return back(board, tab, "bad");
            };
            let mut places = Vec::new();
            for layout in answer(&answers, "layouts")
                .split(',')
                .filter_map(|id| id.trim().parse::<i64>().ok())
            {
                let rect = (
                    cell(&answers, &field("x", layout)),
                    cell(&answers, &field("y", layout)),
                    size(&answers, &field("w", layout)),
                    size(&answers, &field("h", layout)),
                );
                let (Some(x), Some(y), Some(w), Some(h)) = rect else {
                    return back(board, tab, "grid");
                };
                places.push((layout, Rect::new(x, y, w, h)));
            }
            Edit::Place {
                item,
                parent,
                places,
            }
        }
        "remove" => {
            let Some(item) = number(&answers, "item") else {
                return back(board, tab, "bad");
            };
            Edit::Remove { item }
        }
        "tab" => Edit::AddTab {
            name: answer(&answers, "name").trim().to_string(),
        },
        "container" => {
            let Some(parent) = number(&answers, "parent") else {
                return back(board, tab, "bad");
            };
            Edit::AddContainer {
                name: answer(&answers, "name").trim().to_string(),
                parent,
            }
        }
        "item" => Edit::AddItem {
            kind: answer(&answers, "kind").to_string(),
            title: answer(&answers, "title").trim().to_string(),
        },
        _ => return back(board, tab, "bad"),
    };
    match context
        .state
        .dashboards()
        .edit_board(&who, board, changes, edit, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        // A new item's settings come next, as after Add in edit mode.
        Ok(Ok(Some(tile))) => redirect(&format!("{}?id={}", ADMIN_BOARD_ITEM, tile)),
        Ok(Ok(None)) => back(board, tab, "saved"),
        Ok(Err(refused)) => back(board, tab, code_for(&refused)),
    }
}

/// `GET /admin/board/remove?board=3&item=40&changes=41`: asks first.
pub async fn confirm_remove(_who: AdminSession, context: Context) -> Response {
    let get = |name: &str| {
        context
            .query
            .get(name)
            .and_then(|value| value.parse::<i64>().ok())
    };
    let (Some(board), Some(item), Some(changes)) = (get("board"), get("item"), get("changes"))
    else {
        return redirect(ADMIN_DASHBOARDS);
    };
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::BoardRemoveTitle)) }
        p { (ui.t(Text::BoardRemoveBody)) }
        form method="post" action=(ADMIN_BOARD_EDIT) {
            (hidden_field("do", "remove"))
            (hidden_field("board", &board.to_string()))
            (hidden_field("changes", &changes.to_string()))
            (hidden_field("item", &item.to_string()))
            (submit_button(&ui, Text::BoardRemoveButton))
        }
        p {
            a href=(format!("{}&edit=1#board-forms", dashboard_url(DashboardId::new(board)))) {
                (ui.t(Text::CancelLink))
            }
        }
    };
    page(&ui, Text::BoardRemoveTitle, false, main)
}

/// Where an item can go: every tab and container, by name.
fn parents(shape: &Shape) -> Vec<(i64, String)> {
    shape
        .tabs
        .iter()
        .map(|tab| (tab.id, tab.name.clone()))
        .chain(
            shape
                .containers
                .iter()
                .map(|container| (container.id, container.name.clone())),
        )
        .collect()
}

fn parent_select(ui: &Ui, id: &str, chosen: Option<i64>, all: &[(i64, String)]) -> Markup {
    html! {
        div.field {
            label.label for=(id) { (ui.t(Text::BoardNoJsIn)) }
            select.text-input id=(id) name="parent" {
                @for (section, name) in all {
                    option value=(section) selected[Some(*section) == chosen] { (name) }
                }
            }
        }
    }
}

fn number_input(label: String, id: &str, name: &str, value: u16, min: u16) -> Markup {
    html! {
        div.field.board-form-number {
            label.label for=(id) { (label) }
            input.text-input type="number" id=(id) name=(name) value=(value) min=(min)
                max=(crate::boards::grid::MAX_ROW) required;
        }
    }
}

/// One item's form: where it is, and how big, in each layout.
fn item_form(
    ui: &Ui,
    dashboard: &Dashboard,
    shape: &Shape,
    tab: i64,
    tile: &crate::dashboards::Tile,
    all: &[(i64, String)],
) -> Markup {
    let id = tile.id.get();
    let places = shape.items.get(&id).cloned().unwrap_or_default();
    let parent = places.first().map(|place| place.parent);
    let layouts: Vec<String> = shape.layouts.iter().map(|l| l.id.to_string()).collect();
    let name = if tile.title.is_empty() {
        widgets::definition(tile.kind.key()).map_or("", |definition| definition.name)
    } else {
        tile.title.as_str()
    };
    html! {
        li {
            details {
                summary { (name) }
                form.board-form method="post" action=(ADMIN_BOARD_EDIT) {
                    (hidden_field("do", "place"))
                    (hidden_field("board", &dashboard.id.get().to_string()))
                    (hidden_field("changes", &shape.changes.to_string()))
                    (hidden_field("tab", &tab.to_string()))
                    (hidden_field("item", &id.to_string()))
                    (hidden_field("layouts", &layouts.join(",")))
                    (parent_select(ui, &format!("parent-{}", id), parent, all))
                    @for layout in &shape.layouts {
                        @let rect = places
                            .iter()
                            .find(|place| place.layout == layout.id)
                            .map_or(Rect::new(0, 0, 1, 1), |place| place.rect);
                        fieldset.board-form-layout {
                            legend { (layout.name) }
                            (number_input(ui.t(Text::BoardNoJsColumn).into_owned(),
                                &format!("x-{}-{}", id, layout.id), &field("x", layout.id), rect.x + 1, 1))
                            (number_input(ui.t(Text::BoardNoJsRow).into_owned(),
                                &format!("y-{}-{}", id, layout.id), &field("y", layout.id), rect.y + 1, 1))
                            (number_input(ui.t(Text::BoardNoJsWidth).into_owned(),
                                &format!("w-{}-{}", id, layout.id), &field("w", layout.id), rect.w, 1))
                            (number_input(ui.t(Text::BoardNoJsHeight).into_owned(),
                                &format!("h-{}-{}", id, layout.id), &field("h", layout.id), rect.h, 1))
                        }
                    }
                    (submit_button(ui, Text::BoardNoJsSavePlace))
                }
                p.board-form-links {
                    a href=(format!("{}?id={}", ADMIN_BOARD_ITEM, id)) { (ui.t(Text::BoardItemSettingsLink)) }
                    (ui.t(Text::LinkSeparator))
                    a href=(format!("{}?board={}&item={}&changes={}", ADMIN_BOARD_REMOVE,
                        dashboard.id.get(), id, shape.changes)) { (ui.t(Text::BoardNoJsRemoveLink)) }
                }
            }
        }
    }
}

/// The forms edit mode's page carries for browsers without JavaScript
/// (inside `noscript`, so a browser running the editor never shows them).
pub fn forms(
    ui: &Ui,
    dashboard: &Dashboard,
    shape: &Shape,
    tab: i64,
    edit_notice: Option<&str>,
) -> Markup {
    let all = parents(shape);
    let board = dashboard.id.get().to_string();
    let changes = shape.changes.to_string();
    let tab_word = tab.to_string();
    let common = html! {
        (hidden_field("board", &board))
        (hidden_field("changes", &changes))
        (hidden_field("tab", &tab_word))
    };
    html! {
        section.board-forms #board-forms aria-labelledby="board-forms-title" {
            h2 #board-forms-title { (ui.t(Text::BoardNoJsTitle)) }
            @if let Some(shown) = edit_notice.and_then(|code| notice_for(ui, code)) {
                (shown)
            }
            p.hint { (ui.t(Text::BoardNoJsHint)) }
            ul.board-form-items {
                @for tile in &dashboard.tiles {
                    (item_form(ui, dashboard, shape, tab, tile, &all))
                }
            }
            form.board-form method="post" action=(ADMIN_BOARD_EDIT) {
                h3 { (ui.t(Text::BoardNoJsAddTab)) }
                (hidden_field("do", "tab"))
                (common)
                div.field {
                    label.label for="new-tab-name" { (ui.t(Text::BoardEditName)) }
                    input.text-input type="text" id="new-tab-name" name="name" required
                        maxlength=(crate::boards::save::MAX_NAME_CHARS);
                }
                (submit_button(ui, Text::BoardNoJsAddTab))
            }
            form.board-form method="post" action=(ADMIN_BOARD_EDIT) {
                h3 { (ui.t(Text::BoardNoJsAddContainer)) }
                (hidden_field("do", "container"))
                (common)
                div.field {
                    label.label for="new-container-name" { (ui.t(Text::BoardEditName)) }
                    input.text-input type="text" id="new-container-name" name="name"
                        maxlength=(crate::boards::save::MAX_NAME_CHARS);
                }
                (parent_select(ui, "new-container-parent", Some(tab), &all))
                (submit_button(ui, Text::BoardNoJsAddContainer))
            }
            form.board-form method="post" action=(ADMIN_BOARD_EDIT) {
                h3 { (ui.t(Text::BoardNoJsAddItem)) }
                (hidden_field("do", "item"))
                (common)
                div.field {
                    label.label for="new-item-kind" { (ui.t(Text::BoardNoJsKind)) }
                    select.text-input id="new-item-kind" name="kind" {
                        @for definition in widgets::DEFINITIONS.iter().filter(|d| d.addable_on_the_board() && d.offered_with(&ui.shell.ghostship)) {
                            option value=(definition.kind) { (definition.name) }
                        }
                    }
                }
                div.field {
                    label.label for="new-item-title" { (ui.t(Text::BoardNoJsItemTitle)) }
                    input.text-input type="text" id="new-item-title" name="title"
                        maxlength=(crate::boards::save::MAX_NAME_CHARS);
                }
                (submit_button(ui, Text::BoardNoJsAddItem))
            }
        }
    }
}

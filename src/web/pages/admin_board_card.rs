//! One card while its board is being edited (2026-12-11, the new board
//! editor): what it would show with the settings typed so far, and the form
//! to change them. The editor shows both beside the board and sends
//! everything in one save at the end, so nothing here changes a board.
//!
//! The one thing this does write is a new board app, when an admin adds one
//! from the app card's form: it goes to the same list as on the Dashboards
//! settings page, through the same checks.

use axum::http::StatusCode;
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use maud::{Markup, html};
use serde_json::{Value, json};

use crate::auth::{AdminSession, Session};
use crate::boards::apps::{AppForm, BoardApp};
use crate::boards::card_height;
use crate::boards::reads::CONNECTIONS;
use crate::boards::widgets::{self, Definition};
use crate::dashboards::{DashboardId, ItemDraft, TileId, check_address};
use crate::web::form::FormAnswers;
use crate::web::pages::admin_board_item::{self, Choices};
use crate::web::pages::common::{answer, server_error};
use crate::web::pages::dashboards::{card_face, not_found};
use crate::web::text::Text;
use crate::web::ui::{InputKind, TextField, Ui, text_field};
use crate::web::{Context, Posted, now};

/// The app card's choice for an app that isn't in the list yet.
const NEW_APP: &str = "new";

/// `POST /admin/board/card`. Sent by the editor:
///
/// - `board`, `kind`, and `id` for a card that is already on the board;
/// - for a new card, `service`: the app chosen in the editor's picker, which
///   the card then starts with, and `connection` when it is one of them;
/// - to open its form: `options` and `title` as the editor has them (JSON;
///   none for a new card), answered with the form and the card;
/// - as the form is filled in: `typed=1` and the form's own fields, answered
///   with the card and with what the editor keeps, or with what is wrong;
/// - with `add=1` as well, when the form is done: a new app is added then.
pub async fn show(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(board) = answer(&answers, "board").parse::<i64>().ok() else {
        return not_found();
    };
    let Some(definition) = widgets::definition(answer(&answers, "kind")) else {
        return not_found();
    };
    let tile = answer(&answers, "id").parse::<i64>().ok().map(TileId::new);
    let draft = Draft {
        board: DashboardId::new(board),
        tile,
        definition,
    };
    if answer(&answers, "typed") == "1" {
        typed(&who, &context, draft, &answers).await
    } else {
        opened(&who, &context, draft, &answers).await
    }
}

/// Which card this is about.
#[derive(Clone, Copy)]
struct Draft {
    board: DashboardId,
    tile: Option<TileId>,
    definition: &'static Definition,
}

impl Draft {
    /// A card to preview with these settings.
    fn item(&self, title: &str, address: &str, options: Value, two_step: bool) -> ItemDraft {
        ItemDraft {
            board: self.board,
            tile: self.tile,
            kind: self.definition.kind.to_string(),
            title: title.to_string(),
            address: address.to_string(),
            app: None,
            options,
            two_step,
        }
    }

    /// A new app card: its form asks which app.
    fn asks_for_app(&self) -> bool {
        self.tile.is_none() && self.definition.kind == "app"
    }
}

fn is_two_step(context: &Context) -> bool {
    matches!(context.session, Some(Session::TwoStepAdmin(_)))
}

fn answered(status: StatusCode, value: &Value) -> Response {
    (
        status,
        [(CONTENT_TYPE, "application/json")],
        value.to_string(),
    )
        .into_response()
}

fn wrong(ui: &Ui, problems: &[Text]) -> Response {
    let words: Vec<String> = problems
        .iter()
        .map(|problem| ui.t(*problem).into_owned())
        .collect();
    answered(
        StatusCode::UNPROCESSABLE_ENTITY,
        &json!({ "problems": words }),
    )
}

/// The form for a card, and the card as it is.
async fn opened(
    who: &AdminSession,
    context: &Context,
    draft: Draft,
    answers: &FormAnswers,
) -> Response {
    let ui = Ui::current();
    let dashboards = context.state.dashboards();
    let connections = match dashboards
        .connections_for_item(who, draft.definition.kind)
        .await
    {
        Err(error) => return server_error(error),
        Ok(connections) => connections,
    };
    let apps = match dashboards.board_apps(who).await {
        Err(error) => return server_error(error),
        Ok(apps) => apps,
    };
    let readings = match dashboards.graph_choices(who).await {
        Err(error) => return server_error(error),
        Ok(readings) => readings,
    };
    let two_step = is_two_step(context);
    let mut options = serde_json::from_str::<Value>(answer(answers, "options"))
        .ok()
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    // A new card starts with what is connected, so it shows something real
    // at once; who may see it is narrowed when it is saved, as ever.
    let fresh = draft.tile.is_none() && answer(answers, "options").is_empty();
    if fresh && two_step {
        let of_app = match dashboards
            .connections_of_app(who, answer(answers, "service"))
            .await
        {
            Err(error) => return server_error(error),
            Ok(ids) => ids,
        };
        // The one just connected, when the editor was opened for it.
        let just = answer(answers, "connection").parse::<i64>().ok();
        let of_app = match just.filter(|id| of_app.contains(id)) {
            Some(id) => vec![id],
            None => of_app,
        };
        // Only the chosen app, when the item can show it.
        let only = connections.iter().any(|(id, _)| of_app.contains(id));
        let first: Vec<i64> = connections
            .iter()
            .map(|(id, _)| *id)
            .filter(|id| !only || of_app.contains(id))
            .take(draft.definition.most_connections())
            .collect();
        if !first.is_empty()
            && let Value::Object(options) = &mut options
        {
            options.insert(CONNECTIONS.to_string(), json!(first));
        }
    }
    let title = answer(answers, "title");
    let address = answer(answers, "address");
    let chosen_app = answer(answers, "app").parse::<i64>().ok();
    let mut item = draft.item(title, address, options.clone(), two_step);
    if draft.asks_for_app() {
        item.app = chosen_app.or_else(|| apps.first().map(|app| app.id));
    }
    let app = item.app;
    // A new app card is as tall as what its app draws: in the editor's own
    // unit of two Base cells, and in a phone's rows.
    let reads = options
        .get(CONNECTIONS)
        .and_then(|list| list.get(0))
        .and_then(Value::as_i64)
        .filter(|_| draft.tile.is_none() && draft.definition.kind == "appnews");
    let tall = match reads {
        None => None,
        Some(id) => match dashboards.app_card_cells(who, id).await {
            Err(error) => return server_error(error),
            Ok(cells) => cells.map(|cells| {
                json!({ "rows": cells.div_ceil(2), "phone": card_height::phone_rows(cells) })
            }),
        },
    };
    match dashboards.preview_item(who, item).await {
        Err(error) => server_error(error),
        Ok(Ok(None)) => not_found(),
        Ok(Err(refused)) => {
            let words: Vec<Text> = refused
                .iter()
                .map(admin_board_item::refused_words)
                .collect();
            wrong(&ui, &words)
        }
        Ok(Ok(Some(tile))) => {
            let choices = Choices {
                apps: &apps,
                connections: &connections,
                readings: &readings,
            };
            let fields = fields(
                &ui,
                draft,
                &Typed {
                    title: if tile.title.is_empty() {
                        title
                    } else {
                        &tile.title
                    },
                    address,
                    app,
                },
                &tile.options,
                choices,
            );
            answered(
                StatusCode::OK,
                &json!({
                    "form": fields.into_string(),
                    "face": card_face(&ui, &tile, draft.board).into_string(),
                    "look": tile.css_classes(),
                    "title": tile.title,
                    "address": tile.address,
                    "app": app,
                    "options": tile.options,
                    "tall": tall,
                }),
            )
        }
    }
}

/// The card with what the form says now.
async fn typed(
    who: &AdminSession,
    context: &Context,
    draft: Draft,
    answers: &FormAnswers,
) -> Response {
    let ui = Ui::current();
    let dashboards = context.state.dashboards();
    let done = answer(answers, "add") == "1";
    let given = admin_board_item::posted_options(draft.definition, answers);
    let mut title: String = answer(answers, "card_title")
        .trim()
        .chars()
        .take(crate::boards::save::MAX_NAME_CHARS)
        .collect();
    let mut address = answer(answers, "card_address").trim().to_string();
    let mut problems: Vec<Text> = Vec::new();

    if draft.definition.kind == "link" {
        match check_address(&address) {
            Ok(checked) => address = checked,
            // While it is still being typed it is only not there yet.
            Err(_) if done => problems.push(Text::BoardSaveAddress),
            Err(_) => address.clear(),
        }
        if title.is_empty() && !address.is_empty() {
            title = crate::boards::apps::app_name("", &address);
        }
    }

    let mut app = None;
    if draft.asks_for_app() {
        match answer(answers, "card_app") {
            NEW_APP => {
                let form = AppForm {
                    name: title.clone(),
                    description: String::new(),
                    address: address.clone(),
                    ping_address: String::new(),
                    home_address: String::new(),
                };
                // Asked again (an answer that got lost on the way), it is the
                // app that was added the first time.
                let apps = match dashboards.board_apps(who).await {
                    Err(error) => return server_error(error),
                    Ok(apps) => apps,
                };
                app = apps
                    .iter()
                    .find(|app| app.name == form.name && app.address == form.address)
                    .map(|app| app.id);
                if done && app.is_none() {
                    match dashboards
                        .save_board_app(who, None, form, context.from, now())
                        .await
                    {
                        Err(error) => return server_error(error),
                        Ok(Ok(added)) => {
                            app = added;
                            // Its icon (#673), behind the page; the list of
                            // apps offers another try if there is none.
                            if let Some(id) = added {
                                super::admin_board_apps::give_icon_later(who, context, id);
                            }
                        }
                        Ok(Err(refused)) => {
                            problems.extend(
                                refused
                                    .into_iter()
                                    .map(super::admin_board_apps::refused_words),
                            );
                        }
                    }
                }
            }
            chosen => {
                app = chosen.parse::<i64>().ok();
                if app.is_none() {
                    problems.push(Text::BoardSaveApp);
                }
            }
        }
    }
    if !problems.is_empty() {
        return wrong(&ui, &problems);
    }

    let mut item = draft.item(&title, &address, given, is_two_step(context));
    item.app = app;
    match dashboards.preview_item(who, item).await {
        Err(error) => server_error(error),
        Ok(Ok(None)) => not_found(),
        Ok(Err(refused)) => {
            let words: Vec<Text> = refused
                .iter()
                .map(admin_board_item::refused_words)
                .collect();
            wrong(&ui, &words)
        }
        Ok(Ok(Some(tile))) => answered(
            StatusCode::OK,
            &json!({
                "face": card_face(&ui, &tile, draft.board).into_string(),
                "look": tile.css_classes(),
                "title": tile.title,
                "address": tile.address,
                "app": app,
                "options": tile.options,
            }),
        ),
    }
}

/// What the form's own fields start with.
struct Typed<'a> {
    title: &'a str,
    address: &'a str,
    app: Option<i64>,
}

fn fields(
    ui: &Ui,
    draft: Draft,
    typed: &Typed<'_>,
    options: &serde_json::Map<String, Value>,
    choices: Choices<'_>,
) -> Markup {
    let kind = draft.definition.kind;
    let title = |label: Text| {
        text_field(
            ui,
            &TextField {
                name: "card_title",
                label,
                hint: None,
                value: typed.title,
                problem: None,
                autocomplete: "off",
                input: InputKind::Text,
            },
        )
    };
    let address = || {
        text_field(
            ui,
            &TextField {
                name: "card_address",
                label: Text::BoardAppAddressLabel,
                hint: None,
                value: typed.address,
                problem: None,
                autocomplete: "off",
                input: InputKind::Username,
            },
        )
    };
    html! {
        @if draft.asks_for_app() {
            (app_choice(ui, choices.apps, typed.app))
            div data-new-app hidden[typed.app.is_some()] {
                (title(Text::BoardAppNameLabel))
                (address())
            }
        } @else if kind == "app" {
            p.hint {
                (ui.t(Text::BoardCardAppHint)) (' ')
                a href=(crate::web::pages::common::ADMIN_BOARD_APPS) { (ui.t(Text::AppsTitle)) }
            }
        } @else {
            (title(Text::BoardItemTitleLabel))
            @if kind == "link" { (address()) }
        }
        @for spec in draft.definition.options.iter().filter(|spec| !widgets::second_title(spec.key, options)) {
            (admin_board_item::field(ui, spec, options.get(spec.key), choices))
        }
    }
}

/// Which app the card opens: one of the board apps, or a new one.
fn app_choice(ui: &Ui, apps: &[BoardApp], chosen: Option<i64>) -> Markup {
    html! {
        div.field hidden[apps.is_empty()] {
            label.label for="card_app" { (ui.t(Text::BoardCardWhichApp)) }
            select.text-input #card_app name="card_app" {
                @for app in apps {
                    option value=(app.id) selected[Some(app.id) == chosen] { (app.name) }
                }
                option value=(NEW_APP) selected[chosen.is_none()] { (ui.t(Text::BoardCardNewApp)) }
            }
        }
    }
}

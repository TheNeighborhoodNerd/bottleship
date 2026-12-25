//! An item's settings page (step 48, s64): the form is made from the item's
//! kind in the one registry ([`crate::boards::widgets`]), so every kind gets
//! the same page and the same checks. It works without JavaScript; edit
//! mode links each card to it.

use axum::response::Response;
use maud::{Markup, html};
use serde_json::{Map, Value};

use crate::auth::AdminSession;
use crate::boards::apps::BoardApp;
use crate::boards::widgets::{self, Definition, OptionKind, OptionRefused, OptionSpec};
use crate::dashboards::{ItemForm, TileId};
use crate::web::form::FormAnswers;
use crate::web::pages::common::{
    ADMIN_BOARD_ITEM, ADMIN_CONNECTIONS, answer, redirect, server_error,
};
use crate::web::pages::dashboards::dashboard_url;
use crate::web::text::Text;
use crate::web::ui::{Problem, Ui, page, problem_list, submit_button};
use crate::web::{Context, Posted, now};

fn tile_from(word: &str) -> Option<TileId> {
    word.parse::<i64>().ok().map(TileId::new)
}

/// `GET /admin/board/item?id=40`.
pub async fn show(who: AdminSession, context: Context) -> Response {
    let Some(tile) = context.query.get("id").and_then(tile_from) else {
        return redirect(crate::web::pages::common::ADMIN_DASHBOARDS);
    };
    match context.state.dashboards().item_settings(&who, tile).await {
        Err(error) => server_error(error),
        Ok(None) => redirect(crate::web::pages::common::ADMIN_DASHBOARDS),
        Ok(Some((board, kind, title, options))) => {
            let apps = match context
                .state
                .dashboards()
                .board_apps_for_item(&who, tile)
                .await
            {
                Err(error) => return server_error(error),
                Ok(apps) => apps,
            };
            let connections = match context
                .state
                .dashboards()
                .connections_for_item(&who, &kind)
                .await
            {
                Err(error) => return server_error(error),
                Ok(connections) => connections,
            };
            let back = format!("{}&edit=1", dashboard_url(board));
            let readings = match dashboards_readings(&context, &who).await {
                Err(error) => return server_error(error),
                Ok(readings) => readings,
            };
            let choices = Choices {
                apps: &apps,
                connections: &connections,
                readings: &readings,
            };
            render(tile, &kind, &title, &options, &back, &[], choices)
        }
    }
}

/// Every reading of every host, as a graph item's choices.
async fn dashboards_readings(
    context: &Context,
    who: &AdminSession,
) -> Result<Vec<(String, String)>, crate::auth::AuthError> {
    context.state.dashboards().graph_choices(who).await
}

/// What an option can be chosen from.
#[derive(Clone, Copy)]
pub(crate) struct Choices<'a> {
    pub apps: &'a [BoardApp],
    /// App connections this kind shows: number and name.
    pub connections: &'a [(i64, String)],
    /// Host readings a graph can show: saved value and words.
    pub readings: &'a [(String, String)],
}

fn render(
    tile: TileId,
    kind: &str,
    title: &str,
    options: &Value,
    back: &str,
    problems: &[Text],
    choices: Choices<'_>,
) -> Response {
    let ui = Ui::current();
    let definition = widgets::definition(kind);
    let listed: Vec<Problem> = problems
        .iter()
        .map(|text| Problem {
            field: "title",
            text: *text,
        })
        .collect();
    let main = html! {
        (problem_list(&ui, &listed))
        h1 { (ui.t(Text::BoardItemSettingsTitle)) }
        p { a href=(back) { (ui.t(Text::BoardItemBackLink)) } }
        @if let Some(definition) = definition {
            h2 { (definition.name) }
            p { (definition.description) }
        }
        p { (ui.t(Text::BoardItemSettingsIntro)) }
        form method="post" action=(ADMIN_BOARD_ITEM) novalidate {
            input type="hidden" name="id" value=(tile.get());
            div.field {
                label.label for="title" { (ui.t(Text::BoardItemTitleLabel)) }
                p.hint #title-hint { (ui.t(Text::BoardItemTitleHint)) }
                input.text-input #title type="text" name="title" value=(title) maxlength="60"
                    aria-describedby="title-hint" autocomplete="off";
            }
            @match definition {
                Some(definition) if !definition.options.is_empty() => {
                    @for spec in definition.options {
                        (field(&ui, spec, options.get(spec.key), choices))
                    }
                }
                _ => p { (ui.t(Text::BoardItemNoOptions)) },
            }
            (submit_button(&ui, Text::BoardItemSaveButton))
        }
    };
    page(
        &ui,
        Text::BoardItemSettingsTitle,
        !problems.is_empty(),
        main,
    )
}

/// The form field for one option, showing its stored value (or its default).
pub(crate) fn field(
    ui: &Ui,
    spec: &OptionSpec,
    stored: Option<&Value>,
    choices: Choices<'_>,
) -> Markup {
    let apps = choices.apps;
    let name = format!("o_{}", spec.key);
    match spec.kind {
        OptionKind::Switch { default } => {
            let on = stored.and_then(Value::as_bool).unwrap_or(default);
            html! {
                div.field.choice {
                    input type="checkbox" id=(name) name=(name) value="1" checked[on];
                    label for=(name) { (spec.label) }
                }
            }
        }
        OptionKind::Text { default, max } => {
            let value = stored.and_then(Value::as_str).unwrap_or(default);
            html! {
                div.field {
                    label.label for=(name) { (spec.label) }
                    input.text-input type="text" id=(name) name=(name) value=(value)
                        maxlength=(max) autocomplete="off";
                }
            }
        }
        OptionKind::Number { default, min, max } => {
            let value = stored.and_then(Value::as_i64).unwrap_or(default);
            html! {
                div.field {
                    label.label for=(name) { (spec.label) }
                    input.text-input type="number" id=(name) name=(name) value=(value)
                        min=(min) max=(max) step="1" inputmode="numeric";
                }
            }
        }
        OptionKind::Select { default, choices } => {
            let value = stored.and_then(Value::as_str).unwrap_or(default);
            html! {
                div.field {
                    label.label for=(name) { (spec.label) }
                    select.text-input id=(name) name=(name) {
                        @for choice in choices {
                            option value=(choice) selected[*choice == value] { (crate::boards::widgets::choice_words(choice)) }
                        }
                    }
                }
            }
        }
        OptionKind::TextList { max_items, .. } => {
            let lines: Vec<&str> = stored
                .and_then(Value::as_array)
                .map(|lines| lines.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            let hint = format!("{}-hint", name);
            html! {
                div.field {
                    label.label for=(name) { (spec.label) }
                    p.hint id=(hint) { (ui.t(Text::BoardItemOneLineEach)) }
                    textarea.text-input id=(name) name=(name) rows=(max_items.clamp(2, 8))
                        aria-describedby=(hint) { (lines.join("\n")) }
                }
            }
        }
        OptionKind::LongText { max } => {
            let words = stored.and_then(Value::as_str).unwrap_or("");
            let hint = format!("{}-hint", name);
            html! {
                div.field {
                    label.label for=(name) { (spec.label) }
                    p.hint id=(hint) { (ui.t(Text::NoteWordsHint { max })) }
                    // No maxlength: browsers count line ends twice. The check says.
                    textarea.text-input id=(name) name=(name) rows="12" aria-describedby=(hint) { (words) }
                }
            }
        }
        OptionKind::FrameAddress => {
            let value = stored.and_then(Value::as_str).unwrap_or("");
            let hint = format!("{}-hint", name);
            html! {
                div.field {
                    label.label for=(name) { (spec.label) }
                    p.hint id=(hint) { (ui.t(Text::FrameAddressHint)) }
                    input.text-input type="url" id=(name) name=(name) value=(value)
                        aria-describedby=(hint) autocomplete="off" spellcheck="false";
                }
            }
        }
        OptionKind::Apps { .. } => {
            let ticked: Vec<i64> = stored
                .and_then(Value::as_array)
                .map(|ids| ids.iter().filter_map(Value::as_i64).collect())
                .unwrap_or_default();
            html! {
                fieldset.field {
                    legend.label { (spec.label) }
                    @if apps.is_empty() {
                        p.hint { (ui.t(Text::BoardItemNoApps)) }
                    }
                    div.choices {
                        @for app in apps {
                            @let id = format!("{}-{}", name, app.id);
                            div.choice {
                                input type="checkbox" id=(id) name=(name) value=(app.id)
                                    checked[ticked.contains(&app.id)];
                                label for=(id) { (app.name) }
                            }
                        }
                    }
                }
            }
        }
        OptionKind::Connections { max_items } => {
            let ticked: Vec<i64> = stored
                .and_then(Value::as_array)
                .map(|ids| ids.iter().filter_map(Value::as_i64).collect())
                .unwrap_or_default();
            let one = max_items == 1;
            html! {
                fieldset.field {
                    legend.label { (spec.label) }
                    p.hint {
                        (ui.t(Text::BoardItemConnectionsHint)) (' ')
                        a href=(ADMIN_CONNECTIONS) { (ui.t(Text::AdminConnectionsLink)) }
                    }
                    @if choices.connections.is_empty() {
                        p.hint { (ui.t(Text::BoardItemNoConnections)) }
                    }
                    div.choices {
                        @if one {
                            @let id = format!("{}-none", name);
                            div.choice {
                                input type="radio" id=(id) name=(name) value="" checked[ticked.is_empty()];
                                label for=(id) { (ui.t(Text::BoardItemNoConnection)) }
                            }
                        }
                        @for (number, connection) in choices.connections {
                            @let id = format!("{}-{}", name, number);
                            div.choice {
                                input type=(if one { "radio" } else { "checkbox" }) id=(id) name=(name)
                                    value=(number) checked[ticked.contains(number)];
                                label for=(id) { (connection) }
                            }
                        }
                    }
                }
            }
        }
        OptionKind::Readings { .. } => {
            let ticked: Vec<&str> = stored
                .and_then(Value::as_array)
                .map(|chosen| chosen.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            html! {
                fieldset.field {
                    legend.label { (spec.label) }
                    @if choices.readings.is_empty() {
                        p.hint { (crate::machines::words::GRAPH_NO_HOSTS) }
                    }
                    @if choices.readings.iter().any(|(value, _)| crate::dashboards::graph::is_host(value)) {
                        p.hint { (crate::machines::words::GRAPH_HOSTS_ADMINS) }
                    }
                    div.choices {
                        @for (at, (value, words)) in choices.readings.iter().enumerate() {
                            @let id = format!("{}-{}", name, at);
                            div.choice {
                                input type="checkbox" id=(id) name=(name) value=(value)
                                    checked[ticked.contains(&value.as_str())];
                                label for=(id) { (words) }
                            }
                        }
                    }
                }
            }
        }
        OptionKind::Links { max_items } | OptionKind::Events { max_items } => {
            let lines: Vec<&str> = stored
                .and_then(Value::as_array)
                .map(|lines| lines.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            html! {
                div.field {
                    label.label for=(name) { (spec.label) }
                    textarea.text-input id=(name) name=(name) rows=(max_items.clamp(2, 8)) { (lines.join("\n")) }
                }
            }
        }
        OptionKind::TimeZone => {
            let value = stored.and_then(Value::as_str).unwrap_or("");
            html! {
                div.field {
                    label.label for=(name) { (spec.label) }
                    select.text-input id=(name) name=(name) {
                        option value="" selected[value.is_empty()] { (ui.t(Text::BoardItemSiteTimeZone)) }
                        @for zone in crate::auth::time_zones() {
                            option value=(zone) selected[zone == value] { (zone) }
                        }
                    }
                }
            }
        }
    }
}

/// What the form sent, as the options object the registry checks. A
/// number that isn't one is passed on as words, so the check refuses it.
pub(crate) fn posted_options(definition: &Definition, answers: &FormAnswers) -> Value {
    let mut given = Map::new();
    for spec in definition.options {
        let typed = answer(answers, &format!("o_{}", spec.key));
        let value = match spec.kind {
            OptionKind::Switch { .. } => Value::Bool(typed == "1"),
            OptionKind::Number { .. } => match typed.trim().parse::<i64>() {
                Ok(number) => Value::from(number),
                Err(_) => Value::String(typed.to_string()),
            },
            OptionKind::TextList { .. } => Value::Array(
                typed
                    .lines()
                    .map(|line| Value::String(line.to_string()))
                    .collect(),
            ),
            OptionKind::Readings { .. } => Value::Array(
                answers
                    .all(&format!("o_{}", spec.key))
                    .map(|choice| Value::String(choice.to_string()))
                    .collect(),
            ),
            OptionKind::Apps { .. } | OptionKind::Connections { .. } => Value::Array(
                answers
                    .all(&format!("o_{}", spec.key))
                    .filter_map(|id| id.parse::<i64>().ok())
                    .map(Value::from)
                    .collect(),
            ),
            OptionKind::Links { .. } | OptionKind::Events { .. } => Value::Array(
                typed
                    .lines()
                    .map(|line| Value::String(line.to_string()))
                    .collect(),
            ),
            OptionKind::Text { .. }
            | OptionKind::Select { .. }
            | OptionKind::LongText { .. }
            | OptionKind::FrameAddress
            | OptionKind::TimeZone => Value::String(typed.to_string()),
        };
        given.insert(spec.key.to_string(), value);
    }
    Value::Object(given)
}

pub(crate) fn refused_words(problem: &OptionRefused) -> Text {
    match *problem {
        OptionRefused::WrongType { label } => Text::BoardOptionWrongType { label },
        // A form always sends an object; only a hand-made request doesn't.
        OptionRefused::NotAnObject => Text::BoardOptionsNotAnObject,
        OptionRefused::TooLong { label, max } => Text::BoardOptionTooLong { label, max },
        OptionRefused::OutOfRange { label, min, max } => {
            Text::BoardOptionOutOfRange { label, min, max }
        }
        OptionRefused::NotAChoice { label } => Text::BoardOptionNotAChoice { label },
        OptionRefused::TooMany { label, max } => Text::BoardOptionTooMany { label, max },
        OptionRefused::UnknownTimeZone { label } => Text::BoardOptionTimeZone { label },
        OptionRefused::NotALink { label } => Text::BoardOptionNotALink { label },
        OptionRefused::NotADate { label } => Text::BoardOptionNotADate { label },
        OptionRefused::NeedsTwoStep { label } => Text::BoardOptionNeedsTwoStep { label },
        OptionRefused::NotThatApp { label } => Text::BoardOptionNotThatApp { label },
        OptionRefused::NotAFrameAddress { label } => Text::BoardOptionNotAFrameAddress { label },
    }
}

/// `POST /admin/board/task`: ticks one of a notebook's boxes, then goes back
/// to the board at that item. A box drawn from words that have changed since
/// changes nothing; the board then shows them as they are.
pub async fn tick(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let back = redirect(crate::web::pages::common::ADMIN_DASHBOARDS);
    let (Some(tile), Ok(task)) = (
        tile_from(answer(&answers, "id")),
        answer(&answers, "task").parse::<usize>(),
    ) else {
        return back;
    };
    let dashboards = context.state.dashboards();
    let seen = answer(&answers, "seen").to_string();
    let board = match dashboards
        .tick_task(&who, tile, task, seen, context.from, now())
        .await
    {
        Err(error) => return server_error(error),
        Ok(Some(board)) => board,
        Ok(None) => match dashboards.item_settings(&who, tile).await {
            Err(error) => return server_error(error),
            Ok(None) => return back,
            Ok(Some((board, ..))) => board,
        },
    };
    let tab = match dashboards.shape(board).await {
        Err(error) => return server_error(error),
        Ok(shape) => shape.tab_of_item(tile.get()),
    };
    let item = crate::boards::shape::item_id(tile.get());
    redirect(&match tab {
        Some(tab) => format!("{}&tab={tab}#{item}", dashboard_url(board)),
        None => format!("{}#{item}", dashboard_url(board)),
    })
}

/// `POST /admin/board/item`.
pub async fn save(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(tile) = tile_from(answer(&answers, "id")) else {
        return redirect(crate::web::pages::common::ADMIN_DASHBOARDS);
    };
    let dashboards = context.state.dashboards();
    let (board, kind, _, _) = match dashboards.item_settings(&who, tile).await {
        Err(error) => return server_error(error),
        Ok(None) => return redirect(crate::web::pages::common::ADMIN_DASHBOARDS),
        Ok(Some(found)) => found,
    };
    let Some(definition) = widgets::definition(&kind) else {
        return redirect(crate::web::pages::common::ADMIN_DASHBOARDS);
    };
    let title = answer(&answers, "title").to_string();
    let given = posted_options(definition, &answers);
    let back = format!("{}&edit=1", dashboard_url(board));
    match dashboards
        .save_item_settings(
            &who,
            tile,
            ItemForm {
                title: title.clone(),
                options: given.clone(),
                two_step: matches!(context.session, Some(crate::auth::Session::TwoStepAdmin(_))),
            },
            context.from,
            now(),
        )
        .await
    {
        Err(error) => server_error(error),
        Ok(Ok(Some(_))) => redirect(&back),
        Ok(Ok(None)) => redirect(crate::web::pages::common::ADMIN_DASHBOARDS),
        Ok(Err(refused)) => {
            let problems: Vec<Text> = refused.iter().map(refused_words).collect();
            let apps = match context
                .state
                .dashboards()
                .board_apps_for_item(&who, tile)
                .await
            {
                Err(error) => return server_error(error),
                Ok(apps) => apps,
            };
            let connections = match dashboards.connections_for_item(&who, &kind).await {
                Err(error) => return server_error(error),
                Ok(connections) => connections,
            };
            let readings = match dashboards_readings(&context, &who).await {
                Err(error) => return server_error(error),
                Ok(readings) => readings,
            };
            let choices = Choices {
                apps: &apps,
                connections: &connections,
                readings: &readings,
            };
            // Shows what was typed, not what was stored.
            render(tile, &kind, &title, &given, &back, &problems, choices)
        }
    }
}

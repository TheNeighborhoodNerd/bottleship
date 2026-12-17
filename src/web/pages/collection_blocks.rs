//! Drawing a collection on a page (step 27b): the block its shape's plugin
//! chose, with Bottleship's own markup. Every value is escaped by maud; a
//! link is drawn as a link only if page text could hold it
//! ([`crate::content::body::safe_link`]).
//!
//! A collection made from a plugin's shape is drawn only while that plugin
//! is switched on; a plain one is drawn as a list of every field.

use std::collections::HashMap;

use maud::{Markup, html};

use crate::access::Viewer;
use crate::collections::shape::{Cards, ListBlock, ListStyle, Progress, Rows};
use crate::collections::{Block, Collection, FieldKind, Row, money_words, value_words};
use crate::web::text::Text;
use crate::web::ui::Ui;
use crate::web::{AppState, log_problem};

/// The drawn collections of one page, by slug.
pub type Drawn = HashMap<String, Markup>;

/// The block a collection is drawn with, and the plugin it came from:
/// `None` when its plugin is switched off or gone (nothing is drawn).
pub async fn block_of(
    state: &AppState,
    collection: &Collection,
) -> Option<(Block, Option<String>)> {
    if collection.shape.is_none() {
        return Some((Block::plain(), None));
    }
    match state.auth.plugin_shapes().await {
        Err(error) => {
            log_problem(&error);
            None
        }
        Ok(shapes) => block_from(&shapes, collection),
    }
}

/// [`block_of`], from the switched-on plugins' shapes already read.
pub fn block_from(
    shapes: &[(String, String, crate::collections::Shape)],
    collection: &Collection,
) -> Option<(Block, Option<String>)> {
    let Some((plugin, key)) = &collection.shape else {
        return Some((Block::plain(), None));
    };
    shapes
        .iter()
        .find(|(from, shape_key, _)| from == plugin && shape_key == key)
        .map(|(from, _, shape)| (shape.block.clone(), Some(from.clone())))
}

/// Draws every collection `body` shows that `viewer` may see.
pub async fn draw_for_page(
    state: &AppState,
    ui: &Ui,
    body: &str,
    viewer: &Viewer,
    query: &crate::web::form::FormAnswers,
) -> Drawn {
    let mut drawn = Drawn::new();
    // Table views (#523): `{{block events calendar}}`. A table the viewer
    // may see is drawn; for anyone else nothing is. An admin is told why
    // when a block names a field the table doesn't have.
    for (slug, words) in crate::content::body::table_views(body) {
        let Ok(Some((collection, rows))) = state.collections().with_rows(&slug).await else {
            continue;
        };
        if !collection.visible_to(viewer) {
            continue;
        }
        // A table made from a plugin shows only while that plugin is on.
        if block_of(state, &collection).await.is_none() {
            continue;
        }
        let spec = crate::collections::embed::Spec::from_words(&words);
        let month = query
            .get(&super::collection_embed::month_key(&collection))
            .map(str::to_string);
        drawn.insert(
            table_view_key(&slug, &words),
            super::collection_embed::draw(
                ui,
                &collection,
                &rows,
                &spec,
                month.as_deref(),
                matches!(viewer, Viewer::Admin),
            ),
        );
    }
    for slug in crate::content::body::collections(body) {
        let found = match state.collections().with_rows(&slug).await {
            Err(error) => {
                log_problem(&error);
                continue;
            }
            Ok(found) => found,
        };
        let Some((collection, rows)) = found.filter(|(c, _)| c.visible_to(viewer)) else {
            continue;
        };
        if let Some((block, plugin)) = block_of(state, &collection).await {
            drawn.insert(
                slug,
                draw(ui, &collection, &rows, &block, plugin.as_deref()),
            );
        }
    }
    // Code plugins' blocks (step 36): their page text, drawn like the
    // admin's sign-in message (no pictures, forms or blocks inside).
    // Drawn side by side, so several slow blocks don't add up.
    let code = state.code_plugins();
    let asked = crate::content::body::plugin_blocks(body)
        .into_iter()
        .filter_map(|name| {
            let (plugin, block) = name.split_once('/')?;
            let (plugin, block) = (plugin.to_string(), block.to_string());
            let code = code.clone();
            Some(async move {
                let text = code.draw_block(&plugin, &block, viewer).await;
                (name, text)
            })
        });
    for (name, text) in futures_util::future::join_all(asked).await {
        if let Ok(text) = text {
            drawn.insert(plugin_key(&name), super::site_pages::draw_message(&text));
        }
    }
    drawn
}

/// Where a table view is kept among the drawn blocks (a colon, like the
/// others, so no table's slug can be it).
pub fn table_view_key(slug: &str, words: &str) -> String {
    ["view:", slug, ":", words].concat()
}

/// Where a plugin block is kept among the drawn blocks (apart from
/// collections' slugs, which never hold a colon).
pub fn plugin_key(name: &str) -> String {
    ["plugin:", name].concat()
}

/// Where a status line's row is kept among the drawn blocks, by the
/// check's name as [`crate::content::body::status_key`] matches it.
pub fn status_key(name: &str) -> String {
    ["status:", &crate::content::body::status_key(name)].concat()
}

fn words(ui: &Ui, collection: &Collection, row: &Row, key: &str) -> String {
    let Some(field) = collection.field(key) else {
        return String::new();
    };
    match (field.kind, row.values.get(key)) {
        (FieldKind::YesNo, Some(serde_json::Value::Bool(yes))) => ui
            .t(if *yes {
                Text::CollectionYes
            } else {
                Text::CollectionNo
            })
            .into_owned(),
        (kind, Some(value)) => value_words(kind, value, &collection.currency),
        (_, None) => String::new(),
    }
}

/// One value, as a link when it is a link page text could hold.
fn value_markup(ui: &Ui, collection: &Collection, row: &Row, key: &str) -> Markup {
    let text = words(ui, collection, row, key);
    let is_link = collection
        .field(key)
        .is_some_and(|field| field.kind == FieldKind::Link)
        && crate::content::body::safe_link(&text);
    html! {
        @if is_link { a href=(text) { (text) } } @else { (text) }
    }
}

/// A collection drawn with its block.
pub fn draw(
    ui: &Ui,
    collection: &Collection,
    rows: &[Row],
    block: &Block,
    plugin: Option<&str>,
) -> Markup {
    let kind = match block {
        Block::Progress(_) => "progress",
        Block::List(_) => "list",
        Block::Value(_) => "value",
        Block::Cards(_) => "cards",
    };
    // Class names, not words: joined with a plain space character.
    let mut classes = vec!["bs-block".to_string(), ["bs-block-", kind].concat()];
    if let Some(plugin) = plugin {
        classes.push(["bs-plugin-", plugin].concat());
    }
    let classes = classes.join("\u{20}");
    html! {
        section class=(classes) aria-label=(collection.name) {
            @if rows.is_empty() {
                p.hint { (ui.t(Text::CollectionNothingYet)) }
            } @else {
                @match block {
                    Block::Progress(progress) => (draw_progress(ui, collection, rows, progress)),
                    Block::List(list) => (draw_list(ui, collection, crate::collections::most_rows(rows), list)),
                    Block::Value(value) => p.bs-value {
                        @if let Some(first) = rows.first() {
                            (value_markup(ui, collection, first, &value.field))
                        }
                    },
                    Block::Cards(cards) => (draw_cards(ui, collection, crate::collections::most_rows(rows), cards)),
                }
            }
        }
    }
}

fn amount_words(collection: &Collection, key: &str, hundredths: i64) -> String {
    match collection.field(key).map(|field| field.kind) {
        Some(FieldKind::Money) => money_words(&collection.currency, hundredths),
        _ => {
            let whole = hundredths / 100;
            let part = (hundredths % 100).abs();
            if part == 0 {
                whole.to_string()
            } else {
                format!("{whole}.{part:02}")
            }
        }
    }
}

fn draw_progress(ui: &Ui, collection: &Collection, rows: &[Row], progress: &Progress) -> Markup {
    let shown = match progress.rows {
        Rows::All => rows,
        Rows::First => rows.get(..1).unwrap_or(&[]),
    };
    html! {
        @for row in shown {
            @let title = progress.title.as_deref().map(|key| words(ui, collection, row, key)).unwrap_or_default();
            @let label = if title.is_empty() { collection.name.clone() } else { title.clone() };
            div.bs-progress-item {
                @if !title.is_empty() {
                    p.bs-progress-title { strong { (title) } }
                }
                @if let Some((value, max)) = progress.amounts(collection, row) {
                    @let percent = progress.percent(collection, row).unwrap_or(0);
                    progress.bs-progress value=(percent) max="100" aria-label=(label) { (percent) "%" }
                    p.bs-progress-words {
                        (amount_words(collection, &progress.value, value))
                        (' ') (ui.t(Text::CollectionOfWord)) (' ')
                        (amount_words(collection, &progress.max, max))
                        (' ') (format!("({percent}%)"))
                    }
                }
                @if let Some(note) = progress.note.as_deref() {
                    @let note = words(ui, collection, row, note);
                    @if !note.is_empty() { p.hint { (note) } }
                }
            }
        }
    }
}

fn draw_list(ui: &Ui, collection: &Collection, rows: &[Row], list: &ListBlock) -> Markup {
    let keys: Vec<&str> = if list.fields.is_empty() {
        collection
            .fields
            .iter()
            .map(|field| field.key.as_str())
            .collect()
    } else {
        list.fields.iter().map(String::as_str).collect()
    };
    let label = |key: &str| {
        collection
            .field(key)
            .map(|field| field.label.clone())
            .unwrap_or_default()
    };
    html! {
        @match list.style {
            ListStyle::Table => div.table-box {
                table {
                    thead { tr { @for key in &keys { th scope="col" { (label(key)) } } } }
                    tbody {
                        @for row in rows {
                            tr { @for key in &keys { td { (value_markup(ui, collection, row, key)) } } }
                        }
                    }
                }
            },
            ListStyle::List => ul.bs-list {
                @for row in rows {
                    li {
                        @for (index, key) in keys.iter().enumerate() {
                            @if !words(ui, collection, row, key).is_empty() {
                                @if index == 0 {
                                    strong { (value_markup(ui, collection, row, key)) }
                                } @else {
                                    br; span.hint { (label(key)) (':') } (' ') (value_markup(ui, collection, row, key))
                                }
                            }
                        }
                    }
                }
            },
        }
    }
}

fn draw_cards(ui: &Ui, collection: &Collection, rows: &[Row], cards: &Cards) -> Markup {
    html! {
        ul.bs-cards {
            @for row in rows {
                @let title = words(ui, collection, row, &cards.title);
                @let link = cards.link.as_deref().map(|key| words(ui, collection, row, key)).filter(|link| crate::content::body::safe_link(link));
                li.bs-card {
                    h3 {
                        @if let Some(link) = link { a href=(link) { (title) } } @else { (title) }
                    }
                    @if let Some(text) = cards.text.as_deref() {
                        p { (words(ui, collection, row, text)) }
                    }
                }
            }
        }
    }
}

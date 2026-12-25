//! Collections (step 27b, f94): the admin pages (the list, making one, its
//! settings and fields), the rows page that admins and chosen editors share,
//! and the public JSON address.
//!
//! - Only admins make collections and change their settings and fields;
//!   those changes and deleting ask "Confirm it's you".
//! - Rows are changed on `/collection?c=<slug>` by admins and by the editors
//!   a collection names ([`Collection::editable_by`]); anyone else gets the
//!   same "not found" as for a collection that doesn't exist.
//! - `/data/<slug>.json` answers only for collections open to everyone.

use axum::http::StatusCode;
use axum::http::header::{
    ACCESS_CONTROL_ALLOW_ORIGIN, CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_NONE_MATCH,
};
use axum::response::{IntoResponse, Response};
use maud::{Markup, html};

use crate::access::{Access, Viewer};
use crate::auth::{AdminSession, GroupId, GroupInfo, Rank, UserSession};
use crate::collections::csv;
use crate::collections::ready::Ready;
use crate::collections::view::{self, RowQuery};
use crate::collections::views::Mode;
use crate::collections::{
    Changer, Collection, CollectionId, CollectionRefused, Field, FieldKind, Row, RowId,
    ValueRefused, value_words,
};
use crate::web::confirm::Confirmed;
use crate::web::form::FormAnswers;
use crate::web::pages::admin::table_box;
use crate::web::pages::admin_dashboards::{
    DASHBOARD_ACCESS, access_from, access_select, access_word, group_boxes, groups_of,
};
use crate::web::pages::common::{
    ADMIN_COLLECTION, ADMIN_COLLECTION_DELETE, ADMIN_COLLECTION_FIELD_ADD,
    ADMIN_COLLECTION_FIELD_REMOVE, ADMIN_COLLECTION_IMPORT, ADMIN_COLLECTION_SAVE,
    ADMIN_COLLECTIONS, ADMIN_COLLECTIONS_READY, COLLECTION, COLLECTION_EXPORT, COLLECTION_ROW,
    COLLECTION_ROW_ADD, COLLECTION_ROW_DELETE, COLLECTION_ROW_MOVE, COLLECTION_ROW_RESTORE,
    COLLECTION_ROW_SAVE, answer, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{
    FileField, InputKind, NoticeKind, Problem, TextField, Ui, danger_button, file_field,
    hidden_field, notice, page, page_titled, problem_list, secondary_button, submit_button,
    text_field,
};
use crate::web::{Context, Posted, Uploaded, now};

/// The choices for who may change rows: never everyone.
const EDITOR_ACCESS: [(&str, Text); 5] = [
    ("admins", Text::CollectionEditorsAdminsChoice),
    ("super_users", Text::AccessSuperUsersChoice),
    ("power_users", Text::AccessPowerUsersChoice),
    ("signed_in", Text::AccessSignedInChoice),
    ("groups", Text::AccessGroupsChoice),
];

fn kind_name(kind: FieldKind) -> Text {
    match kind {
        FieldKind::Text => Text::FieldKindText,
        FieldKind::Number => Text::FieldKindNumber,
        FieldKind::Money => Text::FieldKindMoney,
        FieldKind::Date => Text::FieldKindDate,
        FieldKind::Link => Text::FieldKindLink,
        FieldKind::YesNo => Text::FieldKindYesNo,
        FieldKind::Choice => Text::FieldKindChoice,
        FieldKind::LongText => Text::FieldKindLongText,
    }
}

fn refusal(refused: &CollectionRefused) -> Text {
    match refused {
        CollectionRefused::NameMissing => Text::CollectionNameMissing,
        CollectionRefused::NameTooLong => Text::CollectionNameTooLong,
        CollectionRefused::SlugTaken => Text::CollectionNameMissing,
        CollectionRefused::TooManyCollections => Text::CollectionTooMany {
            max: crate::collections::MAX_COLLECTIONS,
        },
        CollectionRefused::CurrencyBad => Text::CollectionCurrencyBad,
        CollectionRefused::LabelMissing => Text::CollectionLabelMissing,
        CollectionRefused::LabelTooLong => Text::CollectionLabelTooLong,
        CollectionRefused::FieldTaken => Text::CollectionFieldTaken,
        CollectionRefused::TooManyFields => Text::CollectionTooManyFields {
            max: crate::collections::MAX_FIELDS,
        },
        CollectionRefused::FieldNeeded => Text::CollectionFieldNeeded,
        CollectionRefused::TooManyRows => Text::CollectionTooManyRows {
            max: crate::collections::MAX_ROWS,
        },
        CollectionRefused::EditorsTooWide => Text::CollectionEditorsTooWide,
        CollectionRefused::OptionsBad => Text::CollectionOptionsBad {
            max: crate::collections::MAX_OPTIONS,
        },
        CollectionRefused::Value(_, refused) => match refused {
            ValueRefused::TextTooLong => Text::CollectionValueTooLong {
                max: crate::collections::MAX_TEXT_CHARS,
            },
            ValueRefused::NotANumber => Text::CollectionValueNotANumber,
            ValueRefused::NotMoney => Text::CollectionValueNotMoney,
            ValueRefused::NotADate => Text::CollectionValueNotADate,
            ValueRefused::NotALink => Text::CollectionValueNotALink,
            ValueRefused::NotAChoice => Text::CollectionValueNotAChoice,
            ValueRefused::Required => Text::CollectionValueRequired,
        },
    }
}

fn admin_url(id: CollectionId, notice: &str) -> String {
    format!("{}?id={}&notice={notice}", ADMIN_COLLECTION, id.get())
}

fn rows_url(slug: &str, notice: &str) -> String {
    format!("{}?c={slug}&notice={notice}", COLLECTION)
}

fn not_found() -> Response {
    StatusCode::NOT_FOUND.into_response()
}

// ----- the list, and making one ------------------------------------------------------

/// `GET /admin/collections`.
pub async fn list(who: AdminSession, context: Context) -> Response {
    let _ = who;
    let message = match context.query.get("notice") {
        Some("deleted") => Some((NoticeKind::Done, Text::CollectionDeletedNotice)),
        _ => None,
    };
    render_list(&context, message, &[]).await
}

async fn render_list(
    context: &Context,
    message: Option<(NoticeKind, Text)>,
    problems: &[Problem],
) -> Response {
    let collections = match context.state.collections().list().await {
        Err(error) => return server_error(error),
        Ok(found) => found,
    };
    let shapes = match context.state.auth.plugin_shapes().await {
        Err(error) => return server_error(error),
        Ok(shapes) => shapes,
    };
    let ui = Ui::current();
    let main = html! {
        (problem_list(&ui, problems))
        (crate::web::ui::page_head(&ui, &ui.t(Text::CollectionsTitle), crate::web::ui::PageHead::lead(ui.t(Text::CollectionsIntro)).id("collections-heading")))
        @if let Some((kind, text)) = message { (notice(&ui, kind, text)) }
        @if collections.is_empty() {
            (crate::web::ui::empty_state(&ui, Text::CollectionsNone, Text::CollectionsNoneHow, Some("#table-new")))
        } @else {
            (table_box("collections-heading", html! {
                table {
                    thead { tr {
                        th scope="col" { (ui.t(Text::ColumnTitle)) }
                        th scope="col" { (ui.t(Text::CollectionShapeColumn)) }
                        th scope="col" { (ui.t(Text::ColumnActions)) }
                    } }
                    tbody {
                        @for collection in &collections {
                            tr {
                                th scope="row" { (collection.name) br; small { code { (collection.slug) } } }
                                td {
                                    @match &collection.shape {
                                        Some((plugin, key)) => {
                                            @match shapes.iter().find(|(p, k, _)| p == plugin && k == key) {
                                                Some((_, _, shape)) => (shape.name),
                                                None => { code { (plugin) ('/') (key) } (' ') em { (ui.t(Text::CollectionShapeOff)) } },
                                            }
                                        }
                                        None => (ui.t(Text::CollectionPlainShape)),
                                    }
                                }
                                td {
                                    p { a href=(format!("{}?c={}", COLLECTION, collection.slug)) { (ui.t(Text::CollectionRowsLink)) } }
                                    p { a href=(format!("{}?id={}", ADMIN_COLLECTION, collection.id.get())) { (ui.t(Text::CollectionSettingsLink)) } }
                                }
                            }
                        }
                    }
                }
            }))
        }
        (crate::web::ui::section(&ui, "table-ready", Text::CollectionReadyHeading, None, html! {
            p { (ui.t(Text::CollectionReadyIntro)) }
            @for (ready, words) in [
                (Ready::Events, Text::CollectionReadyEvents),
                (Ready::Goals, Text::CollectionReadyGoals),
                (Ready::OpeningHours, Text::CollectionReadyHours),
            ] {
                form method="post" action=(ADMIN_COLLECTIONS_READY) {
                    (hidden_field("ready", ready.key()))
                    p { (ui.t(words)) }
                    (secondary_button(&ui, Text::CollectionReadyButton, None))
                }
            }
        }))
        (crate::web::ui::section(&ui, "table-new", Text::CollectionNewHeading, None, html! {
            form method="post" action=(ADMIN_COLLECTIONS) novalidate {
                (text_field(&ui, &TextField {
                    name: "name",
                    label: Text::CollectionNameLabel,
                    hint: Some(Text::CollectionNameHint),
                    value: "",
                    problem: problems.iter().find(|p| p.field == "name").map(|p| p.text),
                    autocomplete: "off",
                    input: InputKind::Text,
                }))
                // With no plugin shapes there is one kind: say it, rather than
                // offer a choice of one (#234).
                @if shapes.is_empty() {
                    div.field {
                        p.label { (ui.t(Text::CollectionShapeLegend)) }
                        p { (ui.t(Text::CollectionPlainShape)) }
                        p.hint { (crate::web::ui::linked(&ui, Text::CollectionNoShapesHint, crate::web::pages::common::ADMIN_PLUGINS)) }
                        (hidden_field("shape", "plain"))
                    }
                } @else {
                    fieldset.field {
                        legend.label { (ui.t(Text::CollectionShapeLegend)) }
                        div.choices {
                            @for (index, (plugin, key, shape)) in shapes.iter().enumerate() {
                                @let id = format!("shape-{index}");
                                div.choice {
                                    input type="radio" id=(id) name="shape" value=([plugin.as_str(), "/", key.as_str()].concat()) checked[index == 0];
                                    label for=(id) {
                                        (shape.name)
                                        @if !shape.description.is_empty() { br; small { (shape.description) } }
                                    }
                                }
                            }
                            div.choice {
                                input type="radio" id="shape-plain" name="shape" value="plain" checked[shapes.is_empty()];
                                label for="shape-plain" {
                                    (ui.t(Text::CollectionPlainShape))
                                    br; small { (ui.t(Text::CollectionPlainHint)) }
                                }
                            }
                        }
                    }
                }
                (submit_button(&ui, Text::CollectionMakeButton))
            }
        }))
    };
    page(&ui, Text::CollectionsTitle, !problems.is_empty(), main)
}

/// `POST /admin/collections/ready`: a ready-made table (#523 task 7).
pub async fn create_ready(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(ready) = Ready::from_key(answer(&answers, "ready")) else {
        return redirect(ADMIN_COLLECTIONS);
    };
    match context
        .state
        .collections()
        .make_ready(&who, ready, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(Ok(id)) => redirect(&admin_url(id, "made")),
        Ok(Err(refused)) => {
            let problems = [Problem {
                field: "name",
                text: refusal(&refused),
            }];
            render_list(&context, None, &problems).await
        }
    }
}

/// `POST /admin/collections`: makes one, open to admins only to start.
pub async fn create(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let shape = match answer(&answers, "shape").split_once('/') {
        Some((plugin, key)) => {
            let shapes = match context.state.auth.plugin_shapes().await {
                Err(error) => return server_error(error),
                Ok(shapes) => shapes,
            };
            match shapes.into_iter().find(|(p, k, _)| p == plugin && k == key) {
                Some(found) => Some(found),
                // Its plugin was switched off meanwhile.
                None => return redirect(ADMIN_COLLECTIONS),
            }
        }
        None => None,
    };
    match context
        .state
        .collections()
        .create(&who, answer(&answers, "name"), shape, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(Ok(id)) => redirect(&admin_url(id, "made")),
        Ok(Err(refused)) => {
            let problems = [Problem {
                field: "name",
                text: refusal(&refused),
            }];
            render_list(&context, None, &problems).await
        }
    }
}

// ----- one collection's settings and fields ---------------------------------------------

async fn collection_by_id(
    context: &Context,
    id: &str,
) -> Result<Option<Collection>, Box<Response>> {
    let Some(id) = id.parse::<i64>().ok().map(CollectionId::new) else {
        return Ok(None);
    };
    context
        .state
        .collections()
        .get(id)
        .await
        .map_err(|error| Box::new(server_error(error)))
}

/// The fields a collection's block draws (which can't be removed).
async fn needed_fields(context: &Context, collection: &Collection) -> Vec<String> {
    match super::collection_blocks::block_of(&context.state, collection).await {
        Some((block, Some(_))) => block.needed_fields(),
        _ => Vec::new(),
    }
}

/// `GET /admin/collection?id=`.
pub async fn settings(who: AdminSession, context: Context) -> Response {
    let found = match collection_by_id(&context, context.query.get("id").unwrap_or("")).await {
        Err(response) => return *response,
        Ok(found) => found,
    };
    let Some(collection) = found else {
        return redirect(ADMIN_COLLECTIONS);
    };
    let message = match context.query.get("notice") {
        Some("made") => Some((NoticeKind::Done, Text::CollectionMadeNotice)),
        Some("saved") => Some((NoticeKind::Done, Text::CollectionSavedNotice)),
        Some("import_big") => Some((NoticeKind::Important, Text::CollectionImportBig)),
        Some("import_nofile") => Some((NoticeKind::Important, Text::CollectionImportNoFile)),
        Some("import_room") => Some((
            NoticeKind::Important,
            Text::CollectionImportRoom {
                max: crate::collections::MAX_ROWS,
            },
        )),
        Some(other) => csv_notice(other),
        _ => None,
    };
    render_settings(&who, &context, &collection, message, &[]).await
}

/// What a refused file says, by the word the address carries.
fn csv_notice(word: &str) -> Option<(NoticeKind, Text)> {
    let text = match word {
        "import_not_text" => Text::CollectionImportNotText,
        "import_bad_quote" => Text::CollectionImportBadQuote,
        "import_cell_long" => Text::CollectionImportCellLong,
        "import_too_many" => Text::CollectionImportTooMany {
            max: crate::collections::MAX_ROWS,
        },
        "import_empty" => Text::CollectionImportEmpty,
        "import_no_column" => Text::CollectionImportNoColumn,
        _ => return None,
    };
    Some((NoticeKind::Important, text))
}

/// The row a file was refused at, from the address: its line, the field
/// (only if it is a field of this table) and why.
fn import_row_notice(ui: &Ui, collection: &Collection, context: &Context) -> Option<Markup> {
    if context.query.get("notice") != Some("import_row") {
        return None;
    }
    let line = context.query.get("line")?.parse::<usize>().ok()?;
    let field = collection.field(context.query.get("field")?)?;
    let why = csv::why_from_code(context.query.get("why")?)?;
    let reason = refusal(&CollectionRefused::Value(field.key.clone(), why));
    Some(html! {
        p.notice.notice-important role="status" {
            strong.notice-label { (ui.t(Text::NoticeImportant)) }
            (' ')
            (ui.t(Text::CollectionImportRowRefused { line }))
            (' ')
            strong { (field.label) }
            (':') (' ')
            (ui.t(reason))
            (' ')
            (ui.t(Text::CollectionImportNothingAdded))
        }
    })
}

/// How many rows an import added, from the address.
fn imported_notice(ui: &Ui, context: &Context) -> Option<Markup> {
    if context.query.get("notice") != Some("imported") {
        return None;
    }
    let added = context.query.get("n")?.parse::<usize>().ok()?;
    Some(notice(
        ui,
        NoticeKind::Done,
        Text::CollectionImported { added },
    ))
}

async fn render_settings(
    who: &AdminSession,
    context: &Context,
    collection: &Collection,
    message: Option<(NoticeKind, Text)>,
    problems: &[Problem],
) -> Response {
    let groups = match context.state.auth.groups(who).await {
        Err(error) => return server_error(error),
        Ok(groups) => groups,
    };
    let needed = needed_fields(context, collection).await;
    let on_notice = {
        let collection_id = collection.id.get();
        match context
            .state
            .db
            .read(move |db| crate::collections::notices::mapping_of(db, collection_id))
            .await
        {
            Ok(found) => found,
            Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        }
    };
    let ui = Ui::current();
    let id = collection.id.get().to_string();
    let first_field = collection.fields.first().map(|field| field.key.clone());
    let main = html! {
        (problem_list(&ui, problems))
        h1 { (collection.name) }
        @if let Some((kind, text)) = message { (notice(&ui, kind, text)) }
        @if let Some(shown) = import_row_notice(&ui, collection, context) { (shown) }
        @if let Some(shown) = imported_notice(&ui, context) { (shown) }
        p { a href=(format!("{}?c={}", COLLECTION, collection.slug)) { (ui.t(Text::CollectionRowsLink)) } }

        (crate::web::ui::section(&ui, "show-heading", Text::CollectionShowHeading, None, html! {
            ul {
                li { (ui.t(Text::CollectionShowOnPage)) (' ') code { "{{block" (' ') (collection.slug) "}}" } }
                @if let Some(key) = &first_field {
                    li { (ui.t(Text::CollectionShowOnSite)) (' ') code { "{{bs:" (collection.slug) "." (key) "}}" } }
                }
                @if collection.access == Access::Everyone {
                    li { (ui.t(Text::CollectionShowAsData)) (' ') a href=(format!("/data/{}.json", collection.slug)) { code { "/data/" (collection.slug) ".json" } } }
                }
            }
        }))

        (crate::web::ui::section(&ui, "settings-heading", Text::CollectionSettingsHeading, None, html! {
            form method="post" action=(ADMIN_COLLECTION_SAVE) novalidate {
                (hidden_field("id", &id))
                (text_field(&ui, &TextField {
                    name: "name",
                    label: Text::CollectionNameLabel,
                    hint: None,
                    value: &collection.name,
                    problem: problems.iter().find(|p| p.field == "name").map(|p| p.text),
                    autocomplete: "off",
                    input: InputKind::Text,
                }))
                (text_field(&ui, &TextField {
                    name: "currency",
                    label: Text::CollectionCurrencyLabel,
                    hint: Some(Text::CollectionCurrencyHint),
                    value: &collection.currency,
                    problem: problems.iter().find(|p| p.field == "currency").map(|p| p.text),
                    autocomplete: "off",
                    input: InputKind::Code,
                }))
                div.field {
                    (access_select(&ui, "access", None, html! { (ui.t(Text::CollectionWhoSeesLegend)) }, &DASHBOARD_ACCESS, access_word(&collection.access)))
                }
                (group_boxes("see", None, html! { (ui.t(Text::GroupsLegend)) }, &groups, &groups_of(&collection.access)))
                div.field {
                    label.label for="editors" { (ui.t(Text::CollectionWhoEditsLegend)) }
                    p.hint #editors-hint { (ui.t(Text::CollectionWhoEditsHint)) }
                    select.text-input #editors name="editors" aria-describedby="editors-hint" {
                        @for (value, text) in EDITOR_ACCESS {
                            option value=(value) selected[value == access_word(&collection.editors)] { (ui.t(text)) }
                        }
                    }
                }
                (edit_group_boxes(&ui, &groups, &groups_of(&collection.editors)))
                (submit_button(&ui, Text::CollectionSaveButton))
            }
        }))

        (crate::web::ui::section(&ui, "fields", Text::CollectionFieldsHeading, None, html! {
            @if collection.fields.is_empty() {
                p { (ui.t(Text::CollectionNoFields)) }
            } @else {
                ul {
                    @for field in &collection.fields {
                        li {
                            strong { (field.label) } (' ') code { (field.key) } (' ') (ui.t(kind_name(field.kind)))
                            @if needed.contains(&field.key) {
                                (' ') em { (ui.t(Text::CollectionFieldNeededBadge)) }
                            } @else {
                                form method="post" action=(ADMIN_COLLECTION_FIELD_REMOVE) {
                                    (hidden_field("id", &id))
                                    (hidden_field("key", &field.key))
                                    (secondary_button(&ui, Text::CollectionFieldRemoveButton, Some((Text::ForName, field.label.as_str()))))
                                }
                            }
                        }
                    }
                }
            }
            h3 { (ui.t(Text::CollectionFieldAddHeading)) }
            form method="post" action=(ADMIN_COLLECTION_FIELD_ADD) novalidate {
                (hidden_field("id", &id))
                (text_field(&ui, &TextField {
                    name: "label",
                    label: Text::CollectionFieldLabelLabel,
                    hint: Some(Text::CollectionFieldLabelHint),
                    value: "",
                    problem: problems.iter().find(|p| p.field == "label").map(|p| p.text),
                    autocomplete: "off",
                    input: InputKind::Text,
                }))
                div.field {
                    label.label for="kind" { (ui.t(Text::CollectionFieldKindLabel)) }
                    select.text-input #kind name="kind" {
                        @for kind in FieldKind::ALL {
                            option value=(kind.key()) { (ui.t(kind_name(kind))) }
                        }
                    }
                }
                div.field {
                    label.label for="options" { (ui.t(Text::CollectionOptionsLabel)) }
                    p.hint #options-hint { (ui.t(Text::CollectionOptionsHint)) }
                    textarea.text-input #options name="options" rows="4" aria-describedby="options-hint" {}
                }
                div.choice {
                    input type="checkbox" #required name="required" value="1";
                    label for="required" { (ui.t(Text::CollectionRequiredLabel)) }
                }
                (submit_button(&ui, Text::CollectionFieldAddButton))
            }
        }))

        (crate::web::ui::section(&ui, "sheet-heading", Text::CollectionSheetHeading, Some(html! { (ui.t(Text::CollectionSheetHint)) }), html! {
            p { a href=(csv::address(COLLECTION_EXPORT, &collection.slug)) { (ui.t(Text::CollectionExportLink)) } }
            form method="post" action=(ADMIN_COLLECTION_IMPORT) enctype="multipart/form-data" novalidate {
                (hidden_field("id", &id))
                (file_field(&ui, &FileField {
                    name: "file",
                    label: Text::CollectionImportFileLabel,
                    hint: None,
                    problem: None,
                    accept: ".csv,text/csv",
                }))
                (submit_button(&ui, Text::CollectionImportButton))
            }
        }))

        (crate::web::ui::section(&ui, "notice-heading", Text::NoticeHeading, None, super::collection_notice::section(&ui, &id, on_notice.as_deref())))

        (crate::web::ui::section(&ui, "delete-heading", Text::CollectionDeleteHeading, Some(html! { (ui.t(Text::CollectionDeleteWarning)) }), html! {
            form method="post" action=(ADMIN_COLLECTION_DELETE) {
                (hidden_field("id", &id))
                (danger_button(&ui, Text::CollectionDeleteButton))
            }
        }))
    };
    page_titled(&ui, &collection.name, !problems.is_empty(), main)
}

/// Group boxes for "who may change rows", named apart from "who may see".
fn edit_group_boxes(ui: &Ui, groups: &[GroupInfo], ticked: &[GroupId]) -> Markup {
    html! {
        @if !groups.is_empty() {
            fieldset.row-boxes {
                legend.label { (ui.t(Text::CollectionEditGroupsLegend)) }
                @for group in groups {
                    @let box_id = format!("edit-group-{}", group.id.get());
                    div.choice {
                        input type="checkbox" id=(box_id) name="edit_group" value=(group.id.get())
                            checked[ticked.contains(&group.id)];
                        label for=(box_id) { (group.name) }
                    }
                }
            }
        }
    }
}

fn editors_from(answers: &FormAnswers) -> Access {
    match answer(answers, "editors") {
        "signed_in" => Access::SignedIn,
        "power_users" => Access::RankAndAbove(Rank::PowerUser),
        "super_users" => Access::RankAndAbove(Rank::SuperUser),
        "groups" => Access::Groups(
            answers
                .all("edit_group")
                .filter_map(|value| value.parse::<i64>().ok())
                .map(GroupId::new)
                .collect(),
        ),
        _ => Access::Admins,
    }
}

/// `POST /admin/collection/save`: name, currency, who may see and edit.
pub async fn save(who: AdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let found = match collection_by_id(&context, answer(&answers, "id")).await {
        Err(response) => return *response,
        Ok(found) => found,
    };
    let Some(collection) = found else {
        return redirect(ADMIN_COLLECTIONS);
    };
    let access = access_from(answer(&answers, "access"), &answers);
    match context
        .state
        .collections()
        .update_settings(
            &who,
            collection.id,
            crate::collections::Settings {
                name: answer(&answers, "name").to_string(),
                currency: answer(&answers, "currency").to_string(),
                access,
                editors: editors_from(&answers),
            },
            context.from,
            now(),
        )
        .await
    {
        Err(error) => server_error(error),
        Ok(Ok(_)) => redirect(&admin_url(collection.id, "saved")),
        Ok(Err(refused)) => {
            let field = match refused {
                CollectionRefused::CurrencyBad => "currency",
                _ => "name",
            };
            let problems = [Problem {
                field,
                text: refusal(&refused),
            }];
            render_settings(&who, &context, &collection, None, &problems).await
        }
    }
}

/// `POST /admin/collection/field/add`.
pub async fn add_field(who: AdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let found = match collection_by_id(&context, answer(&answers, "id")).await {
        Err(response) => return *response,
        Ok(found) => found,
    };
    let Some(collection) = found else {
        return redirect(ADMIN_COLLECTIONS);
    };
    let kind = FieldKind::from_key(answer(&answers, "kind")).unwrap_or(FieldKind::Text);
    match context
        .state
        .collections()
        .add_field_full(
            &who,
            collection.id,
            answer(&answers, "label"),
            kind,
            answer(&answers, "options"),
            answer(&answers, "required") == "1",
            context.from,
            now(),
        )
        .await
    {
        Err(error) => server_error(error),
        Ok(Ok(_)) => redirect(&format!("{}#fields", admin_url(collection.id, "saved"))),
        Ok(Err(refused)) => {
            let problems = [Problem {
                field: "label",
                text: refusal(&refused),
            }];
            render_settings(&who, &context, &collection, None, &problems).await
        }
    }
}

/// `POST /admin/collection/import`: rows from a spreadsheet file, all or none.
pub async fn import(who: AdminSession, uploaded: Uploaded) -> Response {
    let Uploaded {
        context,
        answers,
        file,
        too_big,
    } = uploaded;
    let found = match collection_by_id(&context, answer(&answers, "id")).await {
        Err(response) => return *response,
        Ok(found) => found,
    };
    let Some(collection) = found else {
        return redirect(ADMIN_COLLECTIONS);
    };
    let back = |query: &str| {
        redirect(&csv::settings_address(
            ADMIN_COLLECTION,
            collection.id.get(),
            query,
        ))
    };
    if too_big {
        return back("import_big");
    }
    let Some(file) = file else {
        return back("import_nofile");
    };
    if file.bytes.len() > csv::MAX_BYTES {
        return back("import_big");
    }
    let typed = match csv::read(&collection, &file.bytes) {
        Ok(typed) => typed,
        Err(refused) => return back(&format!("import_{}", refused.code())),
    };
    let changer = Changer {
        account: who.account_id(),
        from: context.from,
        via: None,
    };
    match context
        .state
        .collections()
        .import_rows(changer, &collection, typed, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(Ok(added)) => back(&format!("imported&n={added}")),
        Ok(Err(None)) => back("import_room"),
        Ok(Err(Some(row))) => {
            let field = collection
                .fields
                .iter()
                .find(|field| field.label == row.label)
                .map(|field| field.key.as_str())
                .unwrap_or_default();
            back(&format!(
                "import_row&line={}&field={field}&why={}",
                row.line,
                csv::why_code(row.refused)
            ))
        }
    }
}

/// `GET /collection/export?c=<slug>`: the table as a CSV file, for the people
/// who may change its rows.
pub async fn export(who: UserSession, context: Context) -> Response {
    let _ = who;
    let slug = context.query.get("c").unwrap_or("").to_string();
    let (collection, rows, _viewer) = match editable(&context, &slug).await {
        Err(response) => return *response,
        Ok(found) => found,
    };
    (
        [
            (CONTENT_TYPE, csv::CONTENT_TYPE_CSV.to_string()),
            (
                axum::http::header::CONTENT_DISPOSITION,
                csv::disposition(&collection.slug),
            ),
            (CACHE_CONTROL, "no-store".to_string()),
        ],
        csv::write(&collection, &rows),
    )
        .into_response()
}

/// `POST /admin/collection/field/remove`.
pub async fn remove_field(who: AdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let found = match collection_by_id(&context, answer(&answers, "id")).await {
        Err(response) => return *response,
        Ok(found) => found,
    };
    let Some(collection) = found else {
        return redirect(ADMIN_COLLECTIONS);
    };
    let needed = needed_fields(&context, &collection).await;
    match context
        .state
        .collections()
        .remove_field(
            &who,
            collection.id,
            answer(&answers, "key"),
            needed,
            context.from,
            now(),
        )
        .await
    {
        Err(error) => server_error(error),
        Ok(Ok(_)) => redirect(&format!("{}#fields", admin_url(collection.id, "saved"))),
        Ok(Err(refused)) => {
            let problems = [Problem {
                field: "label",
                text: refusal(&refused),
            }];
            render_settings(&who, &context, &collection, None, &problems).await
        }
    }
}

/// `POST /admin/collection/delete`.
pub async fn delete(who: AdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = answer(&answers, "id")
        .parse::<i64>()
        .ok()
        .map(CollectionId::new)
    else {
        return redirect(ADMIN_COLLECTIONS);
    };
    match context
        .state
        .collections()
        .delete(&who, id, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(_) => redirect(&format!("{}?notice=deleted", ADMIN_COLLECTIONS)),
    }
}

// ----- rows: admins and editors ----------------------------------------------------------

/// The collection named by `c=`, if this person may change its rows, with
/// what they may see as. Anyone else gets "not found", as for one that
/// doesn't exist.
async fn editable(
    context: &Context,
    slug: &str,
) -> Result<(Collection, Vec<Row>, Viewer), Box<Response>> {
    let viewer = context
        .state
        .sites()
        .viewer_for(context.session.as_ref())
        .await
        .map_err(|error| Box::new(server_error(error)))?;
    let found = context
        .state
        .collections()
        .with_rows(slug)
        .await
        .map_err(|error| Box::new(server_error(error)))?;
    match found {
        Some((collection, rows)) if collection.editable_by(&viewer) => {
            Ok((collection, rows, viewer))
        }
        _ => Err(Box::new(not_found())),
    }
}

fn changer(who: &UserSession, context: &Context) -> Changer {
    Changer {
        account: who.account_id(),
        from: context.from,
        via: None,
    }
}

/// What a row form sent, by field key.
fn typed_values(collection: &Collection, answers: &FormAnswers) -> Vec<(String, String)> {
    collection
        .fields
        .iter()
        .map(|field| {
            let name = format!("f-{}", field.key);
            let mut value = answers.get(&name).unwrap_or("").to_string();
            // A date's time has its own box: a date box can't hold one.
            if field.kind == FieldKind::Date
                && let Some(time) = answers.get(&format!("t-{}", field.key))
                && !time.is_empty()
            {
                value.push(' ');
                value.push_str(time);
            }
            (field.key.clone(), value)
        })
        .collect()
}

/// A value as it goes back into a form box.
fn form_value(collection: &Collection, row: Option<&Row>, key: &str) -> String {
    let Some(field) = collection.field(key) else {
        return String::new();
    };
    let Some(value) = row.and_then(|row| row.values.get(key)) else {
        return String::new();
    };
    match (field.kind, value) {
        (FieldKind::Money, serde_json::Value::Number(number)) => number
            .as_i64()
            .map(|cents| format!("{}.{:02}", cents / 100, cents % 100))
            .unwrap_or_default(),
        (FieldKind::YesNo, serde_json::Value::Bool(yes)) => if *yes { "1" } else { "" }.to_string(),
        (kind, value) => value_words(kind, value, ""),
    }
}

fn row_fields(ui: &Ui, collection: &Collection, row: Option<&Row>, prefix: &str) -> Markup {
    html! {
        @for field in &collection.fields {
            @let id = format!("{prefix}-{}", field.key);
            @let name = format!("f-{}", field.key);
            @let value = form_value(collection, row, &field.key);
            div.field {
                @match field.kind {
                    FieldKind::YesNo => div.choice {
                        input type="checkbox" id=(id) name=(name) value="1" checked[value == "1"];
                        label for=(id) { (field.label) }
                    },
                    FieldKind::Date => {
                        @let (day, time) = value.split_once(' ').unwrap_or((value.as_str(), ""));
                        @let time_id = [&id, "-time"].concat();
                        @let time_name = ["t-", &field.key].concat();
                        label.label for=(id) { (field.label) }
                        input.text-input id=(id) type="date" name=(name) value=(day);
                        label.label for=(time_id) {
                            span.visually-hidden { (field.label) (' ') }
                            (ui.t(Text::CollectionRowTimeLabel))
                        }
                        input.text-input id=(time_id) type="time" name=(time_name) value=(time);
                    },
                    FieldKind::Money | FieldKind::Number => {
                        label.label for=(id) { (field.label) }
                        @if field.kind == FieldKind::Money {
                            p.hint { (ui.t(Text::CollectionMoneyHint)) (' ') (collection.currency) }
                        }
                        input.text-input id=(id) type="text" inputmode="decimal" name=(name) value=(value) autocomplete="off";
                    },
                    FieldKind::Link => {
                        label.label for=(id) { (field.label) }
                        p.hint { (ui.t(Text::CollectionLinkHint)) }
                        input.text-input id=(id) type="text" inputmode="url" name=(name) value=(value) autocomplete="off";
                    },
                    FieldKind::Text => {
                        label.label for=(id) { (field.label) }
                        textarea.text-input id=(id) name=(name) rows="2" { (value) }
                    },
                    FieldKind::LongText => {
                        label.label for=(id) { (field.label) }
                        textarea.text-input id=(id) name=(name) rows="8" { (value) }
                    },
                    FieldKind::Choice => {
                        label.label for=(id) { (field.label) }
                        select.text-input id=(id) name=(name) {
                            option value="" selected[value.is_empty()] { (ui.t(Text::CollectionChoosePrompt)) }
                            @for option in &field.options {
                                option value=(option) selected[&value == option] { (option) }
                            }
                            // A choice taken off the list since stays on the row that has it.
                            @if !value.is_empty() && !field.options.contains(&value) {
                                option value=(value) selected { (value) }
                            }
                        }
                    },
                }
            }
        }
    }
}

pub(super) fn cell(ui: &Ui, collection: &Collection, row: &Row, key: &str) -> String {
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
        _ => String::new(),
    }
}

/// `GET /collection?c=<slug>`: the rows, for admins and editors.
pub async fn rows(who: UserSession, context: Context) -> Response {
    let _ = who;
    let slug = context.query.get("c").unwrap_or("").to_string();
    let (collection, rows, viewer) = match editable(&context, &slug).await {
        Err(response) => return *response,
        Ok(found) => found,
    };
    let message = match context.query.get("notice") {
        Some("added") => Some((NoticeKind::Done, Text::CollectionRowAddedNotice)),
        Some("saved") => Some((NoticeKind::Done, Text::CollectionRowSavedNotice)),
        Some("deleted") => Some((NoticeKind::Done, Text::CollectionRowDeletedNotice)),
        Some("restored") => Some((NoticeKind::Done, Text::CollectionRowRestoredNotice)),
        _ => None,
    };
    render_rows(&context, &collection, &rows, &viewer, message, &[]).await
}

async fn render_rows(
    context: &Context,
    collection: &Collection,
    rows: &[Row],
    viewer: &Viewer,
    message: Option<(NoticeKind, Text)>,
    problems: &[Problem],
) -> Response {
    let ui = Ui::current();
    let slug = collection.slug.as_str();
    // Search, sort and filter (#523): the table keeps its own order and its
    // Move buttons until one of them is used.
    let query = RowQuery::parse(
        collection,
        context.query.get("q"),
        context.query.get("sort"),
        context.query.get("dir"),
        context.query.get("only"),
    );
    let shown = view::apply(collection, rows, &query);
    let mode = Mode::parse(context.query.get("view"));
    let main = html! {
        (problem_list(&ui, problems))
        h1 #rows-heading { (collection.name) }
        @if let Some((kind, text)) = message { (notice(&ui, kind, text)) }
        p { (ui.t(Text::CollectionRowsIntro)) }
        @if matches!(viewer, Viewer::Admin) {
            p { a href=(format!("{}?id={}", ADMIN_COLLECTION, collection.id.get())) { (ui.t(Text::CollectionSettingsLink)) } }
        }
        @if collection.fields.is_empty() {
            p { (ui.t(Text::CollectionNoFields)) }
        } @else {
            @if rows.is_empty() {
                p { (ui.t(Text::CollectionNothingYet)) }
            } @else {
                p { a href=(csv::address(COLLECTION_EXPORT, slug)) { (ui.t(Text::CollectionExportLink)) } }
                (row_search(&ui, collection, &query))
                (super::collection_views::switch(&ui, collection, &query, mode))
                @if shown.is_empty() {
                    p { (ui.t(Text::CollectionNoMatch)) }
                }
                @if !shown.is_empty() && mode == Mode::Cards {
                    (super::collection_views::cards(&ui, collection, &shown))
                }
                @if !shown.is_empty() && mode == Mode::Calendar {
                    (super::collection_views::calendar(&ui, collection, &shown, &query, context))
                }
                @if !shown.is_empty() && mode == Mode::Chart {
                    (super::collection_views::chart(&ui, collection, &shown, &query, context))
                }
                @if !shown.is_empty() && mode == Mode::Table {
                (table_box("rows-heading", html! {
                    table.rows-grid {
                        thead { tr {
                            @for field in &collection.fields { (row_heading(&ui, collection, &query, field)) }
                            th scope="col" { (ui.t(Text::ColumnActions)) }
                        } }
                        tbody {
                            @for (index, row) in shown.iter().copied().enumerate() {
                                @let id = row.id.get().to_string();
                                tr {
                                    @for field in &collection.fields {
                                        @let said = cell(&ui, collection, row, &field.key);
                                        td class=[field.kind.is_amount().then_some("number")] {
                                            @if field.kind == FieldKind::Choice && !said.is_empty() {
                                                span.choice-pill { (said) }
                                            } @else {
                                                (said)
                                            }
                                        }
                                    }
                                    td.row-actions {
                                        a href=(format!("{}?c={slug}&row={id}", COLLECTION_ROW)) { (ui.t(Text::CollectionRowEditLink)) }
                                        form method="post" action=(COLLECTION_ROW_MOVE) {
                                            (hidden_field("c", slug))
                                            (hidden_field("row", &id))
                                            // Both on every row, the one that can't be
                                            // used greyed, so Delete never sits where
                                            // another row has Move.
                                            @if !query.is_active() {
                                                button.button.button-secondary type="submit" name="direction" value="up" disabled[index == 0] { (ui.t(Text::MoveUpButton)) }
                                                button.button.button-secondary type="submit" name="direction" value="down" disabled[index + 1 >= rows.len()] { (ui.t(Text::MoveDownButton)) }
                                            }
                                        }
                                        form method="post" action=(COLLECTION_ROW_DELETE) {
                                            (hidden_field("c", slug))
                                            (hidden_field("row", &id))
                                            (secondary_button(&ui, Text::CollectionRowDeleteButton, None))
                                        }
                                    }
                                }
                            }
                        }
                    }
                }))
                p.users-count { (ui.t(Text::CollectionShowing { shown: shown.len(), total: rows.len() })) }
                }
            }
            @if matches!(viewer, Viewer::Admin) {
                (show_on_a_page(&ui, collection))
            }
            (crate::web::ui::section(&ui, "row-add", Text::CollectionRowAddHeading, None, html! {
                form method="post" action=(COLLECTION_ROW_ADD) novalidate {
                    (hidden_field("c", slug))
                    (row_fields(&ui, collection, None, "new"))
                    div.choice {
                        input type="checkbox" id="first" name="first" value="1";
                        label for="first" { (ui.t(Text::CollectionRowFirstLabel)) }
                    }
                    (submit_button(&ui, Text::CollectionRowAddButton))
                }
            }))
        }
    };
    page_titled(&ui, &collection.name, !problems.is_empty(), main)
}

fn view_name(view: crate::collections::embed::View) -> Text {
    use crate::collections::embed::View;
    match view {
        View::List => Text::CollectionViewList,
        View::Cards => Text::CollectionViewCards,
        View::Calendar => Text::CollectionViewCalendar,
        View::Chart => Text::CollectionViewChart,
    }
}

/// The lines to paste to show this table on a page (#523 task 6), one pair
/// for each view, each with a Copy button where scripts run.
fn show_on_a_page(ui: &Ui, collection: &Collection) -> Markup {
    html! {
        details.ai-prompt #show-on-a-page {
            summary { (ui.t(Text::CollectionPasteHeading)) }
            p.hint { (ui.t(Text::CollectionShowIntro)) }
            @for (view, line, tag) in crate::collections::embed::copy_lines(collection) {
                p.label { (ui.t(view_name(view))) }
                @for (kind, label, text) in [("line", Text::CollectionShowLineLabel, line), ("tag", Text::CollectionShowTagLabel, tag)] {
                    @let id = ["show-", view.key(), "-", kind].concat();
                    p.hint { (ui.t(label)) }
                    pre.config-text.ai-prompt-text #(id) tabindex="0" { (text) }
                    button.button.button-secondary type="button" data-copy=(id)
                        data-copied=(ui.t(Text::CopiedNotice)) hidden { (ui.t(Text::CopyButton)) }
                }
            }
        }
    }
}

/// A column heading that sorts by it: up, then down, then the table's order.
fn row_heading(ui: &Ui, collection: &Collection, query: &RowQuery, field: &Field) -> Markup {
    let state = match &query.sort {
        Some((key, true)) if *key == field.key => Some("ascending"),
        Some((key, false)) if *key == field.key => Some("descending"),
        _ => None,
    };
    let _ = ui;
    html! {
        th scope="col" aria-sort=[state] {
            a.sort-link href=(query.link(COLLECTION, &collection.slug, query.next_sort(&field.key).as_ref())) {
                (field.label)
                (crate::web::pieces::list::sort_mark(state.map(|state| state == "ascending")))
            }
        }
    }
}

/// Search, and a list to show only one choice or yes/no answer. A plain
/// form that goes by address.
fn row_search(ui: &Ui, collection: &Collection, query: &RowQuery) -> Markup {
    let only = query
        .filter
        .as_ref()
        .map(|(key, wanted)| format!("{key}={wanted}"))
        .unwrap_or_default();
    let filters: Vec<&Field> = collection
        .fields
        .iter()
        .filter(|field| view::can_filter(field.kind))
        .collect();
    html! {
        form.users-search method="get" action=(COLLECTION) role="search" {
            (hidden_field("c", &collection.slug))
            @if let Some((key, up)) = &query.sort {
                (hidden_field("sort", key))
                (hidden_field("dir", if *up { "up" } else { "down" }))
            }
            label for="rows-q" { (ui.t(Text::CollectionSearchLabel)) }
            (' ')
            input id="rows-q" type="search" name="q" value=(query.search) maxlength="60" autocomplete="off";
            @if !filters.is_empty() {
                (' ')
                label for="rows-only" { (ui.t(Text::CollectionFilterLabel)) }
                (' ')
                select id="rows-only" name="only" {
                    option value="" { (ui.t(Text::CollectionFilterAny)) }
                    @for field in filters {
                        optgroup label=(field.label) {
                            @if field.kind == FieldKind::YesNo {
                                @for (word, text) in [("yes", Text::CollectionYes), ("no", Text::CollectionNo)] {
                                    @let value = format!("{}={word}", field.key);
                                    option value=(value) selected[value == only] { (ui.t(text)) }
                                }
                            } @else {
                                @for option in &field.options {
                                    @let value = format!("{}={option}", field.key);
                                    option value=(value) selected[value == only] { (option) }
                                }
                            }
                        }
                    }
                }
            }
            (' ')
            (secondary_button(ui, Text::CollectionSearchButton, None))
            @if query.is_active() {
                (' ')
                a href=(csv::address(COLLECTION, &collection.slug)) { (ui.t(Text::CollectionClearView)) }
            }
        }
    }
}

fn row_id(answers: &FormAnswers, name: &str) -> Option<RowId> {
    answer(answers, name).parse::<i64>().ok().map(RowId::new)
}

/// `POST /collection/row/add`.
pub async fn add_row(who: UserSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let (collection, rows, viewer) = match editable(&context, answer(&answers, "c")).await {
        Err(response) => return *response,
        Ok(found) => found,
    };
    let typed = typed_values(&collection, &answers);
    match context
        .state
        .collections()
        .add_row(
            changer(&who, &context),
            &collection,
            typed,
            answer(&answers, "first") == "1",
            now(),
        )
        .await
    {
        Err(error) => server_error(error),
        Ok(Ok(_)) => redirect(&rows_url(&collection.slug, "added")),
        Ok(Err(refused)) => {
            let problems = [Problem {
                field: "row",
                text: refusal(&refused),
            }];
            render_rows(&context, &collection, &rows, &viewer, None, &problems).await
        }
    }
}

/// `GET /collection/row?c=&row=`: change one row, or put an old version back.
pub async fn edit_row(who: UserSession, context: Context) -> Response {
    let _ = who;
    let slug = context.query.get("c").unwrap_or("").to_string();
    let (collection, rows, _) = match editable(&context, &slug).await {
        Err(response) => return *response,
        Ok(found) => found,
    };
    let wanted = context
        .query
        .get("row")
        .and_then(|text| text.parse::<i64>().ok())
        .map(RowId::new);
    let Some(row) = rows.iter().find(|row| Some(row.id) == wanted) else {
        return redirect(&rows_url(&slug, "deleted"));
    };
    render_row(&context, &collection, row, &[]).await
}

async fn render_row(
    context: &Context,
    collection: &Collection,
    row: &Row,
    problems: &[Problem],
) -> Response {
    let versions = match context
        .state
        .collections()
        .versions(collection, row.id)
        .await
    {
        Err(error) => return server_error(error),
        Ok(versions) => versions.unwrap_or_default(),
    };
    let ui = Ui::current();
    let slug = collection.slug.as_str();
    let id = row.id.get().to_string();
    let main = html! {
        (problem_list(&ui, problems))
        h1 { (collection.name) }
        p { a href=(format!("{}?c={slug}", COLLECTION)) { (ui.t(Text::CollectionBackToRows)) } }
        form method="post" action=(COLLECTION_ROW_SAVE) novalidate {
            (hidden_field("c", slug))
            (hidden_field("row", &id))
            (row_fields(&ui, collection, Some(row), "edit"))
            (submit_button(&ui, Text::CollectionRowSaveButton))
        }
        (crate::web::ui::section(&ui, "versions-heading", Text::CollectionVersionsHeading, Some(html! { (ui.t(Text::CollectionVersionsIntro { kept: crate::collections::KEEP_VERSIONS })) }), html! {
            ol {
                @for version in &versions {
                    @let shown = Row { id: row.id, values: version.values.clone(), changed_at: version.changed_at, changed_by: version.changed_by.clone() };
                    li {
                        @let when = crate::web::clock::Moment::in_zone(version.changed_at, &ui.time_zone);
                        time datetime=(when.machine) { (when.shown) }
                        @if let Some(by) = &version.changed_by { (' ') (ui.t(Text::PluginByWord)) (' ') (by) }
                        ul {
                            @for field in &collection.fields {
                                li { (field.label) (':') (' ') (cell(&ui, collection, &shown, &field.key)) }
                            }
                        }
                        form method="post" action=(COLLECTION_ROW_RESTORE) {
                            (hidden_field("c", slug))
                            (hidden_field("row", &id))
                            (hidden_field("version", &version.id.to_string()))
                            (secondary_button(&ui, Text::CollectionRestoreButton, None))
                        }
                    }
                }
            }
        }))
    };
    page_titled(&ui, &collection.name, !problems.is_empty(), main)
}

/// `POST /collection/row/save`.
pub async fn save_row(who: UserSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let (collection, rows, _) = match editable(&context, answer(&answers, "c")).await {
        Err(response) => return *response,
        Ok(found) => found,
    };
    let Some(row) = row_id(&answers, "row") else {
        return redirect(&rows_url(&collection.slug, "deleted"));
    };
    let typed = typed_values(&collection, &answers);
    match context
        .state
        .collections()
        .update_row(changer(&who, &context), &collection, row, typed, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(Ok(true)) => redirect(&rows_url(&collection.slug, "saved")),
        Ok(Ok(false)) => redirect(&rows_url(&collection.slug, "deleted")),
        Ok(Err(refused)) => {
            let problems = [Problem {
                field: "row",
                text: refusal(&refused),
            }];
            match rows.iter().find(|found| found.id == row) {
                Some(found) => render_row(&context, &collection, found, &problems).await,
                None => redirect(&rows_url(&collection.slug, "deleted")),
            }
        }
    }
}

/// `POST /collection/row/delete`.
pub async fn delete_row(who: UserSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let (collection, _, _) = match editable(&context, answer(&answers, "c")).await {
        Err(response) => return *response,
        Ok(found) => found,
    };
    let Some(row) = row_id(&answers, "row") else {
        return redirect(&rows_url(&collection.slug, "deleted"));
    };
    match context
        .state
        .collections()
        .delete_row(changer(&who, &context), &collection, row, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(_) => redirect(&rows_url(&collection.slug, "deleted")),
    }
}

/// `POST /collection/row/move`.
pub async fn move_row(who: UserSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let (collection, _, _) = match editable(&context, answer(&answers, "c")).await {
        Err(response) => return *response,
        Ok(found) => found,
    };
    let Some(row) = row_id(&answers, "row") else {
        return redirect(&rows_url(&collection.slug, "saved"));
    };
    let up = answer(&answers, "direction") == "up";
    match context
        .state
        .collections()
        .move_row(changer(&who, &context), &collection, row, up, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(_) => redirect(&rows_url(&collection.slug, "saved")),
    }
}

/// `POST /collection/row/restore`: puts an old version back.
pub async fn restore(who: UserSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let (collection, _, _) = match editable(&context, answer(&answers, "c")).await {
        Err(response) => return *response,
        Ok(found) => found,
    };
    let (Some(row), Ok(version)) = (
        row_id(&answers, "row"),
        answer(&answers, "version").parse::<i64>(),
    ) else {
        return redirect(&rows_url(&collection.slug, "saved"));
    };
    match context
        .state
        .collections()
        .restore(changer(&who, &context), &collection, row, version, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(_) => redirect(&rows_url(&collection.slug, "restored")),
    }
}

// ----- the public JSON address -------------------------------------------------------------

/// `GET /data/<slug>.json`: a collection open to everyone, for a site's own
/// scripts. Anything else is "not found", the same as a missing one. No
/// cookies are read, and any site may ask (no credentials).
pub async fn data(
    axum::extract::Path(file): axum::extract::Path<String>,
    context: Context,
    headers: axum::http::HeaderMap,
) -> Response {
    let Some(slug) = file.strip_suffix(".json") else {
        return not_found();
    };
    let found = match context.state.collections().with_rows(slug).await {
        Err(error) => return server_error(error),
        Ok(found) => found,
    };
    let Some((collection, rows)) = found.filter(|(c, _)| c.access == Access::Everyone) else {
        return not_found();
    };
    // A table made from a plugin is given out only while that plugin is on,
    // as on pages.
    if super::collection_blocks::block_of(&context.state, &collection)
        .await
        .is_none()
    {
        return not_found();
    }
    let tag = format!(
        "\"c{}-{}-{}\"",
        collection.id.get(),
        collection.made_at,
        collection.version
    );
    let unchanged = headers
        .get(IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.split(',').any(|one| one.trim() == tag));
    let mut response = if unchanged {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        (
            [(CONTENT_TYPE, "application/json")],
            crate::collections::json(&collection, &rows).to_string(),
        )
            .into_response()
    };
    let headers = response.headers_mut();
    headers.insert(
        ACCESS_CONTROL_ALLOW_ORIGIN,
        axum::http::HeaderValue::from_static("*"),
    );
    headers.insert(
        CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-cache"),
    );
    if let Ok(tag) = axum::http::HeaderValue::from_str(&tag) {
        headers.insert(ETAG, tag);
    }
    response
}

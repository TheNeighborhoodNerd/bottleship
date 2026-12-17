//! Settings → Search engines (step 48, 64g, f162): the engines search offers,
//! each with a keyword (`!ddg cats`). The rules are in [`crate::search`].

use axum::response::Response;
use maud::html;

use crate::auth::AdminSession;
use crate::search::{EngineForm, EngineRefused, Engines};
use crate::web::pages::admin::table_box;
use crate::web::pages::common::{
    ADMIN_SEARCH, ADMIN_SEARCH_DELETE, answer, button_with_value, problem_for, redirect,
    server_error,
};
use crate::web::text::Text;
use crate::web::ui::{
    InputKind, NoticeKind, PageHead, Problem, TextField, Ui, empty_state, notice, page, page_head,
    problem_list, screen_reader_context, section, submit_button, text_field,
};
use crate::web::{Context, Posted, now};

/// `GET /admin/search-engines` (`?edit=<id>` fills the form with that one).
pub async fn show(_who: AdminSession, context: Context) -> Response {
    let message = match context.query.get("notice") {
        Some("saved") => Some((NoticeKind::Done, Text::SearchEngineSavedNotice)),
        Some("deleted") => Some((NoticeKind::Done, Text::SearchEngineDeletedNotice)),
        Some("gone") => Some((NoticeKind::Important, Text::SearchEngineGoneNotice)),
        _ => None,
    };
    let editing = context
        .query
        .get("edit")
        .and_then(|id| id.parse::<i64>().ok());
    render(&context, message, &[], editing, None).await
}

async fn render(
    context: &Context,
    message: Option<(NoticeKind, Text)>,
    problems: &[Problem],
    editing: Option<i64>,
    typed: Option<&EngineForm>,
) -> Response {
    let engines = match Engines::new(context.state.db.clone()).list().await {
        Err(error) => return server_error(error),
        Ok(engines) => engines,
    };
    let edited = editing.and_then(|id| engines.iter().find(|engine| engine.id == id));
    let shown = match (typed, edited) {
        (Some(typed), _) => typed.clone(),
        (None, Some(engine)) => EngineForm {
            name: engine.name.clone(),
            keyword: engine.keyword.clone(),
            template: engine.template.clone(),
            is_default: engine.is_default,
        },
        (None, None) => EngineForm::default(),
    };
    let ui = Ui::current();
    let heading = if edited.is_some() {
        Text::SearchEngineEditHeading
    } else {
        Text::SearchEngineAddHeading
    };
    let form = html! {
        form method="post" action=(ADMIN_SEARCH) novalidate {
            @if let Some(engine) = edited {
                input type="hidden" name="id" value=(engine.id);
            }
            (text_field(&ui, &TextField {
                name: "name",
                label: Text::ColumnName,
                hint: None,
                value: &shown.name,
                problem: problem_for(problems, "name"),
                autocomplete: "off",
                input: InputKind::Text,
            }))
            (text_field(&ui, &TextField {
                name: "keyword",
                label: Text::ColumnSearchKeyword,
                hint: Some(Text::SearchKeywordHint),
                value: &shown.keyword,
                problem: problem_for(problems, "keyword"),
                autocomplete: "off",
                input: InputKind::Code,
            }))
            (text_field(&ui, &TextField {
                name: "template",
                label: Text::ColumnSearchTemplate,
                hint: Some(Text::SearchTemplateHint),
                value: &shown.template,
                problem: problem_for(problems, "template"),
                autocomplete: "off",
                input: InputKind::Code,
            }))
            div.field.choice {
                input #is_default type="checkbox" name="is_default" value="1" checked[shown.is_default];
                label for="is_default" { (ui.t(Text::SearchDefaultLabel)) }
            }
            (submit_button(&ui, Text::SearchEngineSaveButton))
        }
        @if edited.is_some() {
            p { a href=(ADMIN_SEARCH) { (ui.t(Text::CancelLink)) } }
        }
    };
    let main = html! {
        (problem_list(&ui, problems))
        (page_head(&ui, &ui.t(Text::SearchEnginesTitle), PageHead::lead(ui.t(Text::SearchEnginesIntro))))
        @if let Some((kind, text)) = message {
            (notice(&ui, kind, text))
        }
        (section(&ui, "engines-heading", Text::SearchEnginesListHeading, None, html! {
            @if engines.is_empty() {
                (empty_state(&ui, Text::SearchEnginesNone, Text::SearchEnginesNoneHow, Some("#engine-form")))
            } @else {
                (table_box("engines-heading", html! {
                    table.slim.stack {
                        thead {
                            tr {
                                th scope="col" { (ui.t(Text::ColumnName)) }
                                th scope="col" { (ui.t(Text::ColumnSearchKeyword)) }
                                th scope="col" { (ui.t(Text::ColumnSearchTemplate)) }
                                th scope="col" { (ui.t(Text::ColumnActions)) }
                            }
                        }
                        tbody {
                            @for engine in &engines {
                                tr {
                                    th.cell-wrap scope="row" {
                                        (engine.name)
                                        @if engine.is_default { (' ') small { (ui.t(Text::SearchEngineIsDefault)) } }
                                    }
                                    td data-label=(ui.t(Text::ColumnSearchKeyword)) { code { (format!("!{}", engine.keyword)) } }
                                    td.cell-wrap data-label=(ui.t(Text::ColumnSearchTemplate)) { code { (engine.template) } }
                                    td.users-actions {
                                        a.button.button-secondary href=(format!("{}?edit={}#engine-form", ADMIN_SEARCH, engine.id)) {
                                            (ui.t(Text::BoardAppEditLink))
                                            (screen_reader_context(&ui, Text::ForName, &engine.name))
                                        }
                                        (' ')
                                        (button_with_value(&ui, ADMIN_SEARCH_DELETE, "id",
                                            &engine.id.to_string(), Text::BoardAppDeleteButton,
                                            Some((Text::ForName, &engine.name))))
                                    }
                                }
                                // The form opens under the row it changes.
                                @if edited.is_some_and(|edited| edited.id == engine.id) {
                                    tr.form-row {
                                        td colspan="4" {
                                            h2 #engine-form { (ui.t(heading)) }
                                            (form)
                                        }
                                    }
                                }
                            }
                        }
                    }
                }))
            }
        }))
        @if edited.is_none() {
            (section(&ui, "engine-form", heading, None, form))
        }
    };
    page(&ui, Text::SearchEnginesTitle, !problems.is_empty(), main)
}

/// `POST /admin/search-engines`.
pub async fn save(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let id = answer(&answers, "id").parse::<i64>().ok();
    let form = EngineForm {
        name: answer(&answers, "name").to_string(),
        keyword: answer(&answers, "keyword").to_string(),
        template: answer(&answers, "template").to_string(),
        is_default: answer(&answers, "is_default") == "1",
    };
    let outcome = Engines::new(context.state.db.clone())
        .save(&who, id, &form, context.from, now())
        .await;
    let refused = match outcome {
        Err(error) => return server_error(error),
        Ok(Ok(true)) => return redirect(&format!("{}?notice=saved", ADMIN_SEARCH)),
        Ok(Ok(false)) => return redirect(&format!("{}?notice=gone", ADMIN_SEARCH)),
        Ok(Err(refused)) => refused,
    };
    let problems: Vec<Problem> = refused
        .into_iter()
        .map(|problem| Problem {
            field: problem.field(),
            text: match problem {
                EngineRefused::Name => Text::SearchEngineNameBad,
                EngineRefused::Keyword => Text::SearchEngineKeywordBad,
                EngineRefused::KeywordTaken => Text::SearchEngineKeywordTaken,
                EngineRefused::Template => Text::SearchEngineTemplateBad,
                EngineRefused::Google => Text::SearchEngineGoogle,
                EngineRefused::TooMany => Text::SearchEngineTooMany,
            },
        })
        .collect();
    render(&context, None, &problems, id, Some(&form)).await
}

/// `POST /admin/search-engines/delete`.
pub async fn delete(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Ok(id) = answer(&answers, "id").parse::<i64>() else {
        return redirect(ADMIN_SEARCH);
    };
    match Engines::new(context.state.db.clone())
        .remove(&who, id, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(true) => redirect(&format!("{}?notice=deleted", ADMIN_SEARCH)),
        Ok(false) => redirect(&format!("{}?notice=gone", ADMIN_SEARCH)),
    }
}

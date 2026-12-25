//! A board's settings page (step 48, 64d, f160), like Homarr's board
//! settings (dissection section 1.3): its heading and tab title, its colours,
//! how solid its cards are, their corners, custom CSS, and whether apps show
//! their status. The rules are in [`crate::boards::look`].

use axum::response::Response;
use maud::html;

use crate::auth::AdminSession;
use crate::boards::look::{BoardLook, LookRefused, MAX_CUSTOM_CSS_BYTES};
use crate::boards::pictures;
use crate::dashboards::DashboardId;
use crate::web::pages::admin_dashboards::delete_link;
use crate::web::pages::common::{
    ADMIN_BOARD_COLUMNS, ADMIN_BOARD_PICTURE, ADMIN_BOARD_PICTURE_REMOVE, ADMIN_BOARD_SETTINGS,
    ADMIN_DASHBOARDS, answer, button_with_value, problem_for, redirect, server_error,
};
use crate::web::pages::dashboards::dashboard_url;
use crate::web::text::Text;
use crate::web::ui::{
    FileField, InputKind, NoticeKind, Problem, TextField, Ui, field_problem, file_field, notice,
    page, problem_list, section, submit_button, text_field,
};
use crate::web::{Context, Posted, Uploaded, now};

fn board_from(word: &str) -> Option<DashboardId> {
    word.parse::<i64>().ok().map(DashboardId::new)
}

/// `GET /admin/board/settings?id=3`.
pub async fn show(who: AdminSession, context: Context) -> Response {
    let Some(id) = context.query.get("id").and_then(board_from) else {
        return redirect(ADMIN_DASHBOARDS);
    };
    let saved = context
        .query
        .get("notice")
        .is_some_and(|word| word == "saved");
    match context.state.dashboards().board_look(&who, id).await {
        Err(error) => server_error(error),
        Ok(None) => redirect(ADMIN_DASHBOARDS),
        Ok(Some((name, look))) => match layouts_of(&context, id).await {
            Err(error) => server_error(crate::auth::AuthError::Db(error)),
            Ok(layouts) => render(
                id,
                &name,
                &look,
                &[],
                saved,
                &layouts,
                context.query.get("notice"),
            ),
        },
    }
}

fn render(
    id: DashboardId,
    name: &str,
    look: &BoardLook,
    problems: &[Problem],
    saved: bool,
    layouts: &[LayoutRow],
    notice_word: Option<&str>,
) -> Response {
    let ui = Ui::current();
    let radius = |key: &str| look.item_radius == key;
    let main = html! {
        (problem_list(&ui, problems))
        h1 { (ui.t(Text::BoardSettingsTitle)) (ui.t(Text::ChoiceSeparator)) (name) }
        @if saved {
            (notice(&ui, NoticeKind::Done, Text::BoardSettingsSavedNotice))
        }
        p { a href=(dashboard_url(id)) { (ui.t(Text::BoardItemBackLink)) } }
        (delete_link(&ui, id, name))
        form method="post" action=(ADMIN_BOARD_SETTINGS) novalidate {
            input type="hidden" name="id" value=(id.get());
            h2 { (ui.t(Text::BoardSettingsGeneral)) }
            (text_field(&ui, &TextField {
                name: "page_title",
                label: Text::BoardSettingsPageTitle,
                hint: Some(Text::BoardSettingsPageTitleHint),
                value: &look.page_title,
                problem: problem_for(problems, "page_title"),
                autocomplete: "off",
                input: InputKind::Text,
            }))
            (text_field(&ui, &TextField {
                name: "meta_title",
                label: Text::BoardSettingsMetaTitle,
                hint: Some(Text::BoardSettingsMetaTitleHint),
                value: &look.meta_title,
                problem: problem_for(problems, "meta_title"),
                autocomplete: "off",
                input: InputKind::Text,
            }))
            h2 { (ui.t(Text::BoardSettingsColours)) }
            (text_field(&ui, &TextField {
                name: "primary_color",
                label: Text::BoardSettingsPrimary,
                hint: Some(Text::BoardSettingsColourHint),
                value: &look.primary_color,
                problem: problem_for(problems, "primary_color"),
                autocomplete: "off",
                input: InputKind::Code,
            }))
            (text_field(&ui, &TextField {
                name: "secondary_color",
                label: Text::BoardSettingsSecondary,
                hint: Some(Text::BoardSettingsColourHint),
                value: &look.secondary_color,
                problem: problem_for(problems, "secondary_color"),
                autocomplete: "off",
                input: InputKind::Code,
            }))
            div.field.field-has-problem[problem_for(problems, "opacity").is_some()] {
                label.label for="opacity" { (ui.t(Text::BoardSettingsOpacity)) }
                @if let Some(problem) = problem_for(problems, "opacity") {
                    (field_problem(&ui, None, problem))
                }
                input.text-input #opacity type="number" name="opacity" min="0" max="100" step="5"
                    value=(look.opacity) inputmode="numeric";
            }
            div.field.field-has-problem[problem_for(problems, "container_opacity").is_some()] {
                label.label for="container_opacity" { (ui.t(Text::BoardSettingsContainerOpacity)) }
                p.hint #container_opacity-hint { (ui.t(Text::BoardSettingsContainerOpacityHint)) }
                @if let Some(problem) = problem_for(problems, "container_opacity") {
                    (field_problem(&ui, None, problem))
                }
                input.text-input #container_opacity type="number" name="container_opacity" min="0"
                    max="100" step="5" inputmode="numeric" aria-describedby="container_opacity-hint"
                    value=(look.container_opacity.map(|solid| solid.to_string()).unwrap_or_default());
            }
            div.field.field-has-problem[problem_for(problems, "item_radius").is_some()] {
                label.label for="item_radius" { (ui.t(Text::BoardSettingsRadius)) }
                @if let Some(problem) = problem_for(problems, "item_radius") {
                    (field_problem(&ui, None, problem))
                }
                select.text-input #item_radius name="item_radius" {
                    option value="" selected[look.item_radius.is_empty()] { (ui.t(Text::BoardSettingsRadiusTheme)) }
                    option value="xs" selected[radius("xs")] { (ui.t(Text::BoardSettingsRadiusXs)) }
                    option value="sm" selected[radius("sm")] { (ui.t(Text::BoardSettingsRadiusSm)) }
                    option value="md" selected[radius("md")] { (ui.t(Text::BoardSettingsRadiusMd)) }
                    option value="lg" selected[radius("lg")] { (ui.t(Text::BoardSettingsRadiusLg)) }
                    option value="xl" selected[radius("xl")] { (ui.t(Text::BoardSettingsRadiusXl)) }
                }
            }
            h2 { (ui.t(Text::BoardSettingsBehaviour)) }
            div.field.choice {
                input #status_off type="checkbox" name="status_off" value="1" checked[look.status_off];
                label for="status_off" { (ui.t(Text::BoardSettingsStatusOff)) }
            }
            div.field.choice {
                input #frames_on type="checkbox" name="frames_on" value="1" checked[look.frames_on]
                    aria-describedby="frames_on-hint";
                label for="frames_on" { (ui.t(Text::BoardSettingsFrames)) }
                p.hint #frames_on-hint { (ui.t(Text::BoardSettingsFramesHint)) }
            }
            div.field.choice {
                input #top_off type="checkbox" name="top_off" value="1" checked[look.top_off]
                    aria-describedby="top_off-hint";
                label for="top_off" { (ui.t(Text::BoardSettingsTopOff)) }
                p.hint #top_off-hint { (ui.t(Text::BoardSettingsTopOffHint)) }
            }
            div.field.choice {
                input #glow_off type="checkbox" name="glow_off" value="1" checked[look.glow_off]
                    aria-describedby="glow_off-hint";
                label for="glow_off" { (ui.t(Text::BoardSettingsGlowOff)) }
                p.hint #glow_off-hint { (ui.t(Text::BoardSettingsGlowOffHint)) }
            }
            @if look.background.is_some() {
                h2 { (ui.t(Text::BoardSettingsBackground)) }
                (choice(&ui, "background_size", Text::BoardBackgroundSize, pictures::SIZES, &look.background_size))
                (choice(&ui, "background_repeat", Text::BoardBackgroundRepeat, pictures::REPEATS, &look.background_repeat))
                (choice(&ui, "background_attachment", Text::BoardBackgroundAttachment, pictures::ATTACHMENTS, &look.background_attachment))
            }
            h2 { (ui.t(Text::BoardSettingsCss)) }
            div.field.field-has-problem[problem_for(problems, "custom_css").is_some()] {
                label.label for="custom_css" { (ui.t(Text::BoardSettingsCssLabel)) }
                p.hint #custom_css-hint { (ui.t(Text::BoardSettingsCssHint { kilobytes: MAX_CUSTOM_CSS_BYTES / 1024 })) }
                @if let Some(problem) = problem_for(problems, "custom_css") {
                    (field_problem(&ui, None, problem))
                }
                textarea.text-input.code-input #custom_css name="custom_css" rows="10"
                    spellcheck="false" aria-describedby="custom_css-hint" { (look.custom_css) }
            }
            (submit_button(&ui, Text::BoardSettingsSaveButton))
        }
        // How many columns each layout has (a real Homarr board: narrow app
        // strips need many columns). Changing it moves everything to fit.
        @if !layouts.is_empty() {
            (section(&ui, "columns-heading", Text::BoardColumnsHeading, Some(html! { (ui.t(Text::BoardColumnsIntro)) }), html! {
                @if notice_word == Some("columns_refused") {
                    (notice(&ui, NoticeKind::Important, Text::BoardColumnsRefused))
                }
                @if notice_word == Some("columns_saved") {
                    (notice(&ui, NoticeKind::Done, Text::BoardColumnsSaved))
                }
                form method="post" action=(ADMIN_BOARD_COLUMNS) novalidate {
                    (crate::web::ui::hidden_field("id", &id.get().to_string()))
                    @for layout in layouts {
                        @let (least, most) = crate::boards::columns::range_of(&layout.role);
                        @let field = format!("columns-{}", layout.id);
                        div.field {
                            label.label for=(field) { (layout.name) }
                            p.hint id=(format!("{field}-hint")) { (ui.t(Text::BoardColumnsRange { least, most })) }
                            input.text-input type="number" id=(field) name=(field) min=(least) max=(most)
                                value=(layout.columns) aria-describedby=(format!("{field}-hint"));
                        }
                    }
                    (submit_button(&ui, Text::BoardColumnsSave))
                }
            }))
        }
        (section(&ui, "picture-heading", Text::BoardSettingsBackground, None, html! {
            form method="post" action=(ADMIN_BOARD_PICTURE) enctype="multipart/form-data" novalidate {
                input type="hidden" name="id" value=(id.get());
                (file_field(&ui, &FileField {
                    name: "picture",
                    label: Text::BoardBackgroundFile,
                    hint: Some(Text::BoardBackgroundHint { megabytes: pictures::MAX_BYTES / (1024 * 1024) }),
                    problem: problem_for(problems, "picture"),
                    accept: "image/png,image/jpeg,image/webp",
                }))
                (submit_button(&ui, Text::BoardBackgroundSave))
            }
            @if look.background.is_some() {
                (button_with_value(&ui, ADMIN_BOARD_PICTURE_REMOVE, "id", &id.get().to_string(), Text::BoardBackgroundRemove, None))
            }
        }))
    };
    page(&ui, Text::BoardSettingsTitle, !problems.is_empty(), main)
}

/// A choice from a fixed list.
fn choice(ui: &Ui, name: &str, label: Text, words: &[&str], chosen: &str) -> maud::Markup {
    html! {
        div.field {
            label.label for=(name) { (ui.t(label)) }
            select.text-input id=(name) name=(name) {
                @for word in words {
                    option value=(word) selected[*word == chosen] { (crate::boards::widgets::choice_words(word)) }
                }
            }
        }
    }
}

use crate::boards::columns::LayoutRow;

async fn layouts_of(
    context: &Context,
    id: DashboardId,
) -> Result<Vec<LayoutRow>, crate::db::DbError> {
    let board = id.get();
    context
        .state
        .db
        .read(move |db| crate::boards::columns::layouts(db, board))
        .await
}

/// `POST /admin/board/columns`: each layout's columns; its items are
/// moved to fit (`boards::columns`). All or nothing per layout.
pub async fn save_columns(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = board_from(answer(&answers, "id")) else {
        return redirect(ADMIN_DASHBOARDS);
    };
    // Only a board this admin may change.
    match context.state.dashboards().board_look(&who, id).await {
        Err(error) => return server_error(error),
        Ok(None) => return redirect(ADMIN_DASHBOARDS),
        Ok(Some(_)) => {}
    }
    let layouts = match layouts_of(&context, id).await {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok(layouts) => layouts,
    };
    let wanted: Vec<(i64, Option<u16>)> = layouts
        .iter()
        .map(|layout| {
            let typed = answer(&answers, &format!("columns-{}", layout.id));
            (
                layout.id,
                if typed.is_empty() {
                    Some(layout.columns)
                } else {
                    typed.trim().parse().ok()
                },
            )
        })
        .collect();
    let board = id.get();
    let done = context
        .state
        .db
        .call(move |db| {
            let mut refused = false;
            for (layout, columns) in wanted {
                match columns {
                    None => refused = true,
                    Some(columns) => {
                        if crate::boards::columns::set(db, board, layout, columns)?.is_err() {
                            refused = true;
                        }
                    }
                }
            }
            Ok::<_, rusqlite::Error>(refused)
        })
        .await;
    let word = match done {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok(true) => "columns_refused",
        Ok(false) => "columns_saved",
    };
    redirect(&format!(
        "{}?id={}&notice={}#columns-heading",
        ADMIN_BOARD_SETTINGS, board, word
    ))
}

/// Back to the settings page, saying it is saved.
fn saved(id: DashboardId) -> Response {
    redirect(&format!(
        "{}?id={}&notice=saved",
        ADMIN_BOARD_SETTINGS,
        id.get()
    ))
}

/// `POST /admin/board/picture`: the board's background picture.
pub async fn save_picture(who: AdminSession, uploaded: Uploaded) -> Response {
    let Uploaded {
        context,
        answers,
        file,
        too_big,
    } = uploaded;
    let Some(id) = board_from(answer(&answers, "id")) else {
        return redirect(ADMIN_DASHBOARDS);
    };
    let dashboards = context.state.dashboards();
    let (name, look) = match dashboards.board_look(&who, id).await {
        Err(error) => return server_error(error),
        Ok(None) => return redirect(ADMIN_DASHBOARDS),
        Ok(Some(found)) => found,
    };
    let layouts = match layouts_of(&context, id).await {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok(layouts) => layouts,
    };
    let refused = |text: Text| {
        let problems = [Problem {
            field: "picture",
            text,
        }];
        render(id, &name, &look, &problems, false, &layouts, None)
    };
    let megabytes = pictures::MAX_BYTES / (1024 * 1024);
    let bytes = match (file, too_big) {
        (_, true) => return refused(Text::BoardBackgroundTooBig { megabytes }),
        (None, false) => return refused(Text::BoardBackgroundNone),
        (Some(file), false) => file.bytes,
    };
    if pictures::kind(&bytes).is_none() {
        return refused(Text::BoardBackgroundNotAPicture { megabytes });
    }
    match dashboards
        .save_board_picture(&who, id, Some(bytes), context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(true) => saved(id),
        Ok(false) => redirect(ADMIN_DASHBOARDS),
    }
}

/// `POST /admin/board/picture/remove`.
pub async fn remove_picture(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = board_from(answer(&answers, "id")) else {
        return redirect(ADMIN_DASHBOARDS);
    };
    match context
        .state
        .dashboards()
        .save_board_picture(&who, id, None, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(_) => saved(id),
    }
}

/// `POST /admin/board/settings`.
pub async fn save(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = board_from(answer(&answers, "id")) else {
        return redirect(ADMIN_DASHBOARDS);
    };
    let dashboards = context.state.dashboards();
    let stored = match dashboards.board_look(&who, id).await {
        Err(error) => return server_error(error),
        Ok(None) => return redirect(ADMIN_DASHBOARDS),
        Ok(Some((_, stored))) => stored,
    };
    // Only asked on a page drawn with a picture: kept as they are otherwise.
    let kept = |name: &str, stored: String| {
        answers
            .get(name)
            .map_or(stored, |chosen| chosen.to_string())
    };
    let look = BoardLook {
        page_title: answer(&answers, "page_title").to_string(),
        meta_title: answer(&answers, "meta_title").to_string(),
        primary_color: answer(&answers, "primary_color").to_string(),
        secondary_color: answer(&answers, "secondary_color").to_string(),
        // A number that isn't one, or past 100, is refused by the check.
        opacity: answer(&answers, "opacity")
            .trim()
            .parse::<u8>()
            .unwrap_or(101),
        // Empty is the usual look; a form without it changes nothing.
        container_opacity: match answers.get("container_opacity").map(|typed| typed.trim()) {
            None => stored.container_opacity,
            Some("") => None,
            Some(typed) => Some(typed.parse::<u8>().unwrap_or(101)),
        },
        item_radius: answer(&answers, "item_radius").to_string(),
        custom_css: answer(&answers, "custom_css").to_string(),
        status_off: answer(&answers, "status_off") == "1",
        frames_on: answer(&answers, "frames_on") == "1",
        top_off: answer(&answers, "top_off") == "1",
        glow_off: answer(&answers, "glow_off") == "1",
        background_attachment: kept("background_attachment", stored.background_attachment),
        background_repeat: kept("background_repeat", stored.background_repeat),
        background_size: kept("background_size", stored.background_size),
        background: stored.background,
    };
    match dashboards
        .save_board_look(&who, id, look.clone(), context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(Ok(true)) => redirect(&format!(
            "{}?id={}&notice=saved",
            ADMIN_BOARD_SETTINGS,
            id.get()
        )),
        Ok(Ok(false)) => redirect(ADMIN_DASHBOARDS),
        Ok(Err(refused)) => {
            let problems: Vec<Problem> = refused
                .into_iter()
                .map(|problem| Problem {
                    field: problem.field(),
                    text: match problem {
                        LookRefused::TitleTooLong => Text::BoardSettingsTitleTooLong,
                        LookRefused::NotAColour { .. } => Text::BoardSettingsNotAColour,
                        LookRefused::PrimaryUnreadable => Text::BoardSettingsUnreadable,
                        LookRefused::OpacityOutOfRange => Text::BoardSettingsOpacityBad,
                        LookRefused::ContainerOpacityOutOfRange => {
                            Text::BoardSettingsContainerOpacityBad
                        }
                        LookRefused::UnknownRadius => Text::BoardSettingsRadiusBad,
                        LookRefused::CssTooBig => Text::BoardSettingsCssTooBig {
                            kilobytes: MAX_CUSTOM_CSS_BYTES / 1024,
                        },
                        LookRefused::CssNotText => Text::CustomCssNotText,
                    },
                })
                .collect();
            let name = match dashboards.board_look(&who, id).await {
                Ok(Some((name, _))) => name,
                Ok(None) => return redirect(ADMIN_DASHBOARDS),
                Err(error) => return server_error(error),
            };
            let layouts = match layouts_of(&context, id).await {
                Err(error) => return server_error(crate::auth::AuthError::Db(error)),
                Ok(layouts) => layouts,
            };
            render(id, &name, &look, &problems, false, &layouts, None)
        }
    }
}

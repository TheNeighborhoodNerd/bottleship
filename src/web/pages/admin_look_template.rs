//! Settings, Appearance, Theme Template (0.0.5, stage 1): themes an admin
//! makes in the browser. A list of them, and an editor for one: three
//! colours a side, or all thirteen; a picture a side; a sample beside the
//! form. Everything works without scripts; with them the sample follows the
//! colour boxes (`static/theme-template.js`), with the colours worked out
//! here, so the rules exist once.

use axum::response::{IntoResponse, Response};
use maud::{Markup, html};

use crate::auth::{
    AdminSession, BackgroundChange, LookChoice, MAX_DIMMING, MAX_TEMPLATES, NewTemplate, Template,
    TemplateRefused,
};
use crate::theme::builtin;
use crate::theme::contrast::{self, Part, WORDS_AA};
use crate::theme::look::MAX_BACKGROUND_BYTES;
use crate::theme::manifest::{
    Corners, DESCRIPTION_MAX, FORMAT, FontChoice, Manifest, NAME_MAX, Palette, is_colour,
};
use crate::theme::package::{self, MAX_PACKAGE_BYTES};
use crate::theme::template::colours::{self, Picks};
use crate::theme::template::picture::{self, Drawn};
use crate::theme::template::{SHOWN_CACHE, Side, disposition, exported, sample_css};
use crate::web::form::FormAnswers;
use crate::web::pages::admin_look::look_tabs;
use crate::web::pages::admin_look_packages::refusal_text;
use crate::web::pages::admin_page_html::ai_prompt;
use crate::web::pages::common::{
    ADMIN_LOOK, ADMIN_LOOK_TEMPLATE, ADMIN_LOOK_TEMPLATE_ALL, ADMIN_LOOK_TEMPLATE_APPLY,
    ADMIN_LOOK_TEMPLATE_COLOURS, ADMIN_LOOK_TEMPLATE_COPY, ADMIN_LOOK_TEMPLATE_DELETE,
    ADMIN_LOOK_TEMPLATE_EDIT, ADMIN_LOOK_TEMPLATE_EXPORT, ADMIN_LOOK_TEMPLATE_IMPORT,
    ADMIN_LOOK_TEMPLATE_NEW, ADMIN_LOOK_TEMPLATE_PICTURE, ADMIN_LOOK_TEMPLATE_PICTURE_REMOVE,
    ADMIN_LOOK_TEMPLATE_PICTURE_SHOWN, ADMIN_LOOK_TEMPLATE_SAMPLE, ADMIN_LOOK_TEMPLATE_SAVE,
    answer, problem_for, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{
    CheckboxField, Choice, FileField, InputKind, NoticeKind, PageHead, Problem, TextField, Ui,
    checkbox_field, choices, danger_button, empty_state, file_field, hidden_field, notice, page,
    page_head, problem_list, screen_reader_context, secondary_button, section, submit_button,
    text_field,
};
use crate::web::{Context, Posted, Uploaded, now};

const MB: usize = 1024 * 1024;
const PICTURES: &str = ".png,.jpg,.jpeg,.webp,image/png,image/jpeg,image/webp";

/// The three boxes of easy mode, as the form names them after the side.
const PICKS: [(&str, Text); 3] = [
    ("background", Text::TemplateBackground),
    ("surface", Text::TemplateSurface),
    ("accent", Text::TemplateAccent),
];

fn side_name(side: Side) -> Text {
    match side {
        Side::Light => Text::TemplateLight,
        Side::Dark => Text::TemplateDark,
    }
}

fn colour_name(key: &str) -> Text {
    match key {
        "text" => Text::TemplateColourText,
        "muted" => Text::TemplateColourMuted,
        "background" => Text::TemplateBackground,
        "surface" => Text::TemplateSurface,
        "border" => Text::TemplateColourBorder,
        "link" => Text::TemplateColourLink,
        "focus" => Text::TemplateColourFocus,
        "focus-outline" => Text::TemplateColourFocusOutline,
        "problem" => Text::TemplateColourProblem,
        "done" => Text::TemplateColourDone,
        "important" => Text::TemplateColourImportant,
        "button" => Text::TemplateColourButton,
        _ => Text::TemplateColourButtonText,
    }
}

/// The palette of a side; a template without a dark one shows its light one.
pub(super) fn palette_of(manifest: &Manifest, side: Side) -> &Palette {
    match side {
        Side::Light => &manifest.light,
        Side::Dark => manifest.dark.as_ref().unwrap_or(&manifest.light),
    }
}

fn edit_address(key: &str, notice: &str) -> String {
    if notice.is_empty() {
        [ADMIN_LOOK_TEMPLATE_EDIT, "?key=", key].concat()
    } else {
        [ADMIN_LOOK_TEMPLATE_EDIT, "?key=", key, "&notice=", notice].concat()
    }
}

fn list_address(notice: &str) -> String {
    [ADMIN_LOOK_TEMPLATE, "?notice=", notice].concat()
}

// ----- the list --------------------------------------------------------------

/// `GET /admin/look/template`.
pub async fn list(_who: AdminSession, context: Context) -> Response {
    crate::web::pages::admin_look_more::ask_behind(&context);
    let message = match context.query.get("notice") {
        Some("deleted") => Some((NoticeKind::Done, Text::TemplateDeletedNotice)),
        Some("applied") => Some((NoticeKind::Done, Text::LookAppliedNotice)),
        Some("gone") => Some((NoticeKind::Important, Text::TemplateGoneNotice)),
        Some("full") => Some((NoticeKind::Important, Text::TemplateFullNotice)),
        _ => None,
    };
    render_list(&context, message, &[], "").await
}

async fn render_list(
    context: &Context,
    message: Option<(NoticeKind, Text)>,
    problems: &[Problem],
    typed_name: &str,
) -> Response {
    let auth = context.site_auth();
    let (templates, live) = match (auth.templates().await, auth.look().await) {
        (Ok(templates), Ok(look)) => (templates, look.theme),
        (Err(error), _) | (_, Err(error)) => return server_error(error),
    };
    let full = i64::try_from(templates.len()).unwrap_or(i64::MAX) >= MAX_TEMPLATES;
    let ui = Ui::current();
    let main = html! {
        (problem_list(&ui, problems))
        (page_head(&ui, &ui.t(Text::LookTitle), PageHead::lead(ui.t(Text::TemplateIntro)).more(ui.t(Text::TemplateIntroMore))))
        (look_tabs(&ui, ADMIN_LOOK_TEMPLATE))
        @if let Some((kind, text)) = message { (notice(&ui, kind, text)) }
        @if templates.is_empty() {
            (empty_state(&ui, Text::TemplateNone, Text::TemplateNoneHow, Some("#template-new")))
        } @else {
            div.theme-grid {
                @for template in &templates { (card(&ui, template, template.key == live)) }
            }
        }
        @if full {
            p.hint { (ui.t(Text::TemplateFullNotice)) }
        } @else {
            div.template-starts {
                (section(&ui, "template-new", Text::TemplateNewHeading, Some(html! { (ui.t(Text::TemplateNewHint)) }), html! {
                    form method="post" action=(ADMIN_LOOK_TEMPLATE_NEW) novalidate {
                        (text_field(&ui, &TextField {
                            name: "name",
                            label: Text::TemplateName,
                            hint: None,
                            value: typed_name,
                            problem: problem_for(problems, "name"),
                            autocomplete: "off",
                            input: InputKind::Text,
                        }))
                        div.field {
                            label.label for="start" { (ui.t(Text::TemplateStartFrom)) }
                            select.text-input id="start" name="start" { (starts()) }
                        }
                        (submit_button(&ui, Text::TemplateNewButton))
                    }
                }))
                (section(&ui, "template-import", Text::TemplateImportHeading, Some(html! { (ui.t(Text::TemplateImportHint { mb: MAX_PACKAGE_BYTES / MB })) }), html! {
                    form method="post" action=(ADMIN_LOOK_TEMPLATE_IMPORT) enctype="multipart/form-data" novalidate {
                        (file_field(&ui, &FileField {
                            name: "package",
                            label: Text::TemplateImportFile,
                            hint: None,
                            problem: problem_for(problems, "package"),
                            accept: ".zip,.json,application/zip,application/json",
                        }))
                        div.field {
                            label.label for="pasted" { (ui.t(Text::TemplatePaste)) }
                            div.hint #pasted-hint { (ui.t(Text::TemplatePasteHint)) }
                            textarea.text-input #pasted name="pasted" rows="4" spellcheck="false" aria-describedby="pasted-hint" {}
                        }
                        (secondary_button(&ui, Text::TemplateImportButton, None))
                    }
                    (ai_prompt(&ui, "theme-ai", Text::ThemeAiSummary, Text::ThemeAiHint, &crate::theme::ai::theme_prompt()))
                }))
            }
        }
    };
    page(&ui, Text::LookTabTemplate, !problems.is_empty(), main)
}

/// One of the admin's themes, as a card like those on the Theme tab.
fn card(ui: &Ui, template: &Template, live: bool) -> Markup {
    let name = template.manifest.name.as_str();
    html! {
        div.theme-card.in-use[live] id=(template.key) {
            div.theme-previews {
                (crate::web::shell::theme_preview(&template.manifest.light))
                @if let Some(dark) = &template.manifest.dark { (crate::web::shell::theme_preview(dark)) }
            }
            div.theme-words {
                p.theme-name {
                    strong { (name) }
                    @if live { span.theme-in-use { (ui.t(Text::LookThemeInUse)) } }
                }
            }
            div.template-actions {
                a.button.button-secondary href=(edit_address(&template.key, "")) {
                    (ui.t(Text::TemplateEdit)) (screen_reader_context(ui, Text::ForName, name))
                }
                @if !live {
                    form method="post" action=(ADMIN_LOOK_TEMPLATE_APPLY) {
                        (hidden_field("key", &template.key))
                        (secondary_button(ui, Text::LookThemeApply, Some((Text::ForName, name))))
                    }
                }
            }
        }
    }
}

/// What a new template may start from: every built-in theme on the list and
/// its colour sets.
fn starts() -> Markup {
    html! {
        @for theme in builtin::all().iter().filter(|theme| builtin::listed(&theme.key, "")) {
            @let sets = crate::theme::scene::sets(&theme.key);
            @if sets.is_empty() {
                option value=(theme.key) { (theme.name) }
            } @else {
                optgroup label=(theme.name) {
                    @for set in sets { option value=([theme.key.as_str(), "/", &set.key].concat()) { (set.name) } }
                }
            }
        }
    }
}

/// The colours behind a [`starts`] choice, on both sides.
fn start(choice: &str) -> Option<Manifest> {
    let (key, set) = choice.split_once('/').unwrap_or((choice, ""));
    let theme = builtin::all()
        .iter()
        .find(|theme| theme.key == key && builtin::listed(key, ""))?;
    let (light, dark) = if set.is_empty() {
        (theme.light.clone(), theme.dark.clone())
    } else {
        let set = crate::theme::scene::sets(key)
            .iter()
            .find(|found| found.key == set)?;
        (set.colours.clone(), set.dark.clone())
    };
    Some(Manifest {
        format: FORMAT,
        key: theme.key.clone(),
        name: String::new(),
        description: String::new(),
        dark: Some(dark.unwrap_or_else(|| light.clone())),
        light,
        font: match theme.font {
            FontChoice::Own => FontChoice::System,
            font => font,
        },
        corners: theme.corners,
        motion: Default::default(),
    })
}

fn name_problem(name: &str) -> Option<Problem> {
    let length = name.chars().count();
    (length == 0 || length > NAME_MAX || name.chars().any(char::is_control)).then_some(Problem {
        field: "name",
        text: Text::PackageBadName,
    })
}

/// `POST /admin/look/template/new`.
pub async fn new(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let name = answer(&answers, "name").trim();
    if let Some(problem) = name_problem(name) {
        return render_list(&context, None, &[problem], name).await;
    }
    let Some(mut manifest) = start(answer(&answers, "start")) else {
        return redirect(ADMIN_LOOK_TEMPLATE);
    };
    manifest.name = name.to_string();
    let new = NewTemplate {
        manifest,
        light: None,
        dark: None,
        behind_pages: false,
        dimming: 0,
    };
    add(&who, &context, new, "made").await
}

async fn add(who: &AdminSession, context: &Context, new: NewTemplate, notice: &str) -> Response {
    let auth = context.site_auth();
    match auth.add_template(who, new, context.from, now()).await {
        Err(error) => server_error(error),
        Ok(Ok(key)) => redirect(&edit_address(&key, notice)),
        Ok(Err(refused)) => refused_answer(refused),
    }
}

fn refused_answer(refused: TemplateRefused) -> Response {
    redirect(&list_address(match refused {
        TemplateRefused::Full => "full",
        TemplateRefused::NotFound | TemplateRefused::Unfit => "gone",
    }))
}

// ----- the editor ------------------------------------------------------------

/// `GET /admin/look/template/edit?key=…`.
pub async fn edit(_who: AdminSession, context: Context) -> Response {
    let key = context.query.get("key").unwrap_or_default().to_string();
    let message = match context.query.get("notice") {
        Some("made") => Some((NoticeKind::Done, Text::TemplateMadeNotice)),
        Some("saved") => Some((NoticeKind::Done, Text::TemplateSavedNotice)),
        Some("moved") => Some((NoticeKind::Done, Text::TemplateMovedNotice)),
        Some("picture") => Some((NoticeKind::Done, Text::TemplatePictureNotice)),
        Some("busy") => Some((NoticeKind::Important, Text::TemplateBusyNotice)),
        _ => None,
    };
    render_edit(&context, &key, message, &[], None).await
}

/// The editor. `typed` is what was sent, when it had problems.
async fn render_edit(
    context: &Context,
    key: &str,
    message: Option<(NoticeKind, Text)>,
    problems: &[Problem],
    typed: Option<&FormAnswers>,
) -> Response {
    let auth = context.site_auth();
    let (template, live) = match (auth.template(key).await, auth.look().await) {
        (Ok(Some(template)), Ok(look)) => {
            let live = look.theme == template.key;
            (template, live)
        }
        (Ok(None), _) => return redirect(&list_address("gone")),
        (Err(error), _) | (_, Err(error)) => return server_error(error),
    };
    let ui = Ui::current();
    let manifest = &template.manifest;
    let shown = |name: &str, kept: &str| -> String {
        typed
            .map(|typed| answer(typed, name))
            .filter(|value| !value.is_empty())
            .unwrap_or(kept)
            .to_string()
    };
    let main = html! {
        (problem_list(&ui, problems))
        (page_head(&ui, &manifest.name, PageHead::lead(ui.t(if live { Text::TemplateLive } else { Text::TemplateNotLive }))))
        p { a href=(ADMIN_LOOK_TEMPLATE) { (ui.t(Text::TemplateBack)) } }
        @if let Some((kind, text)) = message { (notice(&ui, kind, text)) }
        div.template-editor {
            div.template-forms {
                (easy_form(&ui, &template, problems, &shown))
                (picture_forms(&ui, &template, problems))
                (all_form(&ui, &template, problems, typed))
                (more(&ui, &template))
            }
            aside.template-samples aria-label=(ui.t(Text::TemplateSampleLabel)) {
                link rel="stylesheet" href=([ADMIN_LOOK_TEMPLATE_SAMPLE, "?key=", key, "&v=", &template.version.to_string()].concat());
                @for side in Side::ALL { (sample(&ui, side)) }
                @if !live {
                    form method="post" action=(ADMIN_LOOK_TEMPLATE_APPLY) {
                        (hidden_field("key", key))
                        (submit_button(&ui, Text::TemplateApply))
                    }
                }
            }
        }
        script src=(crate::web::assets::THEME_TEMPLATE_SCRIPT_PATH) defer {}
    };
    page(&ui, Text::LookTabTemplate, !problems.is_empty(), main)
}

/// Name, the three colours a side, font, corners, and how pictures show.
fn easy_form(
    ui: &Ui,
    template: &Template,
    problems: &[Problem],
    shown: &dyn Fn(&str, &str) -> String,
) -> Markup {
    let manifest = &template.manifest;
    let fonts = [
        (FontChoice::System, Text::LookFontSystem),
        (FontChoice::Atkinson, Text::LookFontAtkinson),
        (FontChoice::Literata, Text::LookFontLiterata),
        (FontChoice::Nunito, Text::LookFontNunito),
        (FontChoice::Geist, Text::LookFontGeist),
        (FontChoice::OpenDyslexic, Text::LookFontOpenDyslexic),
    ]
    .map(|(font, label)| Choice {
        value: font.key(),
        label,
    });
    let corners = [
        (Corners::Square, Text::LookCornersSquare),
        (Corners::Small, Text::LookCornersSmall),
        (Corners::Round, Text::LookCornersRound),
    ]
    .map(|(corners, label)| Choice {
        value: corners.key(),
        label,
    });
    section(
        ui,
        "template-colours",
        Text::TemplateColoursHeading,
        Some(html! { (ui.t(Text::TemplateColoursHint)) }),
        html! {
            form method="post" action=(ADMIN_LOOK_TEMPLATE_SAVE) novalidate data-template-easy
                data-colours=(ADMIN_LOOK_TEMPLATE_COLOURS) {
                (hidden_field("key", &template.key))
                (text_field(ui, &TextField {
                    name: "name",
                    label: Text::TemplateName,
                    hint: None,
                    value: &shown("name", &manifest.name),
                    problem: problem_for(problems, "name"),
                    autocomplete: "off",
                    input: InputKind::Text,
                }))
                div.template-sides {
                    @for side in Side::ALL {
                        @let palette = palette_of(manifest, side);
                        fieldset.field data-side=(side.key()) {
                            legend.label { (ui.t(side_name(side))) }
                            @if let Some(problem) = problem_for(problems, side.key()) {
                                p.field-problem { (ui.t(problem)) }
                            }
                            @for (part, label) in PICKS {
                                @let kept = match part {
                                    "background" => &palette.background,
                                    "surface" => &palette.surface,
                                    _ => &palette.link,
                                };
                                @let name = [side.key(), "_", part].concat();
                                (colour_box(ui, &name, part, label, &shown(&name, kept)))
                            }
                            p.hint data-live aria-live="polite" {}
                        }
                    }
                }
                details.look-more {
                    summary { (ui.t(Text::TemplateFontAndCorners)) }
                    div.look-pair {
                        (choices(ui, "font", Text::LookFontLegend, &fonts, &shown("font", manifest.font.key())))
                        (choices(ui, "corners", Text::LookCornersLegend, &corners, &shown("corners", manifest.corners.key())))
                    }
                }
                @if template.light.is_some() || template.dark.is_some() {
                    (checkbox_field(ui, &CheckboxField {
                        name: "behind_pages",
                        label: Text::TemplateBehindPages,
                        hint: Some(Text::TemplateBehindPagesHint),
                        checked: template.behind_pages,
                    }))
                    div.field {
                        label.label for="dimming" { (ui.t(Text::TemplateDimming)) }
                        p.hint #dimming-hint { (ui.t(Text::TemplateDimmingHint)) }
                        input type="range" id="dimming" name="dimming" min="0" max=(MAX_DIMMING) step="5"
                            value=(template.dimming) aria-describedby="dimming-hint";
                    }
                }
                div.look-actions { (submit_button(ui, Text::TemplateSave)) }
            }
        },
    )
}

/// A colour box with its name; the browser's own colour picker.
fn colour_box(ui: &Ui, name: &str, part: &str, label: Text, value: &str) -> Markup {
    html! {
        div.template-colour {
            input type="color" id=(name) name=(name) value=(value) data-part=(part);
            label for=(name) { (ui.t(label)) }
        }
    }
}

/// A picture for each side, sent on its own so it can be large.
fn picture_forms(ui: &Ui, template: &Template, problems: &[Problem]) -> Markup {
    section(
        ui,
        "template-pictures",
        Text::TemplatePicturesHeading,
        Some(html! { (ui.t(Text::TemplatePicturesHint)) }),
        html! {
            div.template-sides {
                @for side in Side::ALL {
                    @let (has, field, label) = match side {
                        Side::Light => (template.light.is_some(), "picture_light", Text::TemplatePictureLight),
                        Side::Dark => (template.dark.is_some(), "picture_dark", Text::TemplatePictureDark),
                    };
                    div {
                        @if has {
                            img.template-picture alt="" loading="lazy"
                                src=([ADMIN_LOOK_TEMPLATE_PICTURE_SHOWN, "?key=", &template.key, "&side=", side.key(), "&v=", &template.version.to_string()].concat());
                            form method="post" action=(ADMIN_LOOK_TEMPLATE_PICTURE_REMOVE) {
                                (hidden_field("key", &template.key))
                                (hidden_field("side", side.key()))
                                (secondary_button(ui, Text::TemplatePictureRemove, Some((Text::ForName, &ui.t(side_name(side))))))
                            }
                        }
                        form method="post" action=(ADMIN_LOOK_TEMPLATE_PICTURE) enctype="multipart/form-data" novalidate {
                            (hidden_field("key", &template.key))
                            (hidden_field("side", side.key()))
                            (file_field(ui, &FileField {
                                name: field,
                                label,
                                hint: Some(Text::LookBackgroundFileHint { mb: MAX_BACKGROUND_BYTES / MB }),
                                problem: problem_for(problems, field),
                                accept: PICTURES,
                            }))
                            (secondary_button(ui, Text::TemplatePictureAdd, Some((Text::ForName, &ui.t(side_name(side))))))
                        }
                    }
                }
            }
        },
    )
}

/// Advanced: all thirteen colours a side.
fn all_form(
    ui: &Ui,
    template: &Template,
    problems: &[Problem],
    typed: Option<&FormAnswers>,
) -> Markup {
    let problem = problem_for(problems, "all");
    html! {
        details.card.part open[problem.is_some()] {
            summary { h2 { (ui.t(Text::TemplateAllHeading)) } }
            p.hint { (ui.t(Text::TemplateAllHint)) }
            @if let Some(problem) = problem {
                p.field-problem { (ui.t(problem)) }
            }
            form method="post" action=(ADMIN_LOOK_TEMPLATE_ALL) novalidate data-template-all {
                (hidden_field("key", &template.key))
                div.template-sides {
                    @for side in Side::ALL {
                        fieldset.field data-side=(side.key()) {
                            legend.label { (ui.t(side_name(side))) }
                            @for (part, kept) in palette_of(&template.manifest, side).entries() {
                                @let name = all_name(side, part);
                                @let value = typed.map(|typed| answer(typed, &name)).filter(|value| is_colour(value)).unwrap_or(kept);
                                (colour_box(ui, &name, part, colour_name(part), value))
                            }
                        }
                    }
                }
                (submit_button(ui, Text::TemplateAllSave))
            }
        }
    }
}

fn all_name(side: Side, part: &str) -> String {
    ["all_", side.key(), "_", part].concat()
}

/// Copy, save as a file, delete.
fn more(ui: &Ui, template: &Template) -> Markup {
    let name = template.manifest.name.as_str();
    section(
        ui,
        "template-more",
        Text::TemplateMoreHeading,
        None,
        html! {
            div.template-actions {
                form method="post" action=(ADMIN_LOOK_TEMPLATE_COPY) {
                    (hidden_field("key", &template.key))
                    (secondary_button(ui, Text::TemplateCopy, Some((Text::ForName, name))))
                }
                a.button.button-secondary href=([ADMIN_LOOK_TEMPLATE_EXPORT, "?key=", &template.key].concat()) download {
                    (ui.t(Text::TemplateExport)) (screen_reader_context(ui, Text::ForName, name))
                }
            }
            @if template.dark.is_some() { p.hint { (ui.t(Text::TemplateExportHint)) } }
            details.look-more {
                summary { (ui.t(Text::TemplateDelete)) }
                p { (ui.t(Text::TemplateDeleteWarning)) }
                form method="post" action=(ADMIN_LOOK_TEMPLATE_DELETE) {
                    (hidden_field("key", &template.key))
                    (danger_button(ui, Text::TemplateDeleteButton))
                }
            }
        },
    )
}

/// A small made-up page in the template's colours. Only a picture: nothing
/// in it can be pressed, and screen readers pass over it.
fn sample(ui: &Ui, side: Side) -> Markup {
    html! {
        figure.template-figure {
            figcaption { (ui.t(side_name(side))) }
            div.template-sample data-sample=(side.key()) aria-hidden="true" {
                div.sample-bar { span.sample-mark {} span { (ui.t(Text::TemplateSampleSite)) } }
                div.sample-side {
                    span.sample-here { (ui.t(Text::TemplateSampleMenuHere)) }
                    span { (ui.t(Text::TemplateSampleMenuOne)) }
                    span { (ui.t(Text::TemplateSampleMenuTwo)) }
                }
                div.sample-main {
                    strong { (ui.t(Text::TemplateSampleTitle)) }
                    div.sample-card {
                        span { (ui.t(Text::TemplateSampleWords)) }
                        span.sample-muted { (ui.t(Text::TemplateSampleQuiet)) }
                        span.sample-link { (ui.t(Text::TemplateSampleLink)) }
                        span.sample-row {
                            span.sample-button { (ui.t(Text::TemplateSampleButton)) }
                            span.sample-done { (ui.t(Text::TemplateSampleDone)) }
                            span.sample-problem { (ui.t(Text::TemplateSampleProblem)) }
                        }
                    }
                }
            }
        }
    }
}

/// `GET /admin/look/template/sample.css?key=…`: the samples' colours.
pub async fn sample_stylesheet(_who: AdminSession, context: Context) -> Response {
    let key = context.query.get("key").unwrap_or_default();
    let css = match context.site_auth().template(key).await {
        Err(error) => return server_error(error),
        Ok(None) => String::new(),
        Ok(Some(template)) => Side::ALL
            .into_iter()
            .map(|side| sample_css(side, palette_of(&template.manifest, side)))
            .collect(),
    };
    crate::web::theme::css_response(css)
}

/// `GET /admin/look/template/colours?background=…&surface=…&accent=…`: the
/// thirteen colours for three, for the live sample.
pub async fn worked_out(_who: AdminSession, context: Context) -> Response {
    let pick = |name: &str| context.query.get(name).unwrap_or_default().to_lowercase();
    let (background, surface, accent) = (pick("background"), pick("surface"), pick("accent"));
    let ui = Ui::current();
    let found = colours::palette(Picks {
        background: &background,
        surface: &surface,
        accent: &accent,
    });
    let answer = match found {
        Ok(palette) => {
            let words = if palette.link == accent {
                Text::LookAccentLiveGood
            } else {
                Text::TemplateAccentMoved
            };
            serde_json::json!({ "colours": palette, "words": ui.t(words) })
        }
        Err(_) => serde_json::json!({ "words": ui.t(Text::TemplateTooFarApart) }),
    };
    (
        [
            (axum::http::header::CACHE_CONTROL, "no-store"),
            (axum::http::header::CONTENT_TYPE, "application/json"),
        ],
        answer.to_string(),
    )
        .into_response()
}

/// The template a form names, or the answer to send instead.
#[allow(clippy::result_large_err)]
async fn named(context: &Context, answers: &FormAnswers) -> Result<Template, Response> {
    match context.site_auth().template(answer(answers, "key")).await {
        Err(error) => Err(server_error(error)),
        Ok(None) => Err(redirect(&list_address("gone"))),
        Ok(Some(template)) => Ok(template),
    }
}

/// A side's colours from its three boxes. Boxes left as they were keep every
/// colour as it is, also those set one by one. Gives whether the accent had
/// to move.
fn picked(kept: &Palette, side: Side, answers: &FormAnswers) -> Result<(Palette, bool), Text> {
    let pick = |part: &str| answer(answers, &[side.key(), "_", part].concat()).to_lowercase();
    let (background, surface, accent) = (pick("background"), pick("surface"), pick("accent"));
    if (&background, &surface, &accent) == (&kept.background, &kept.surface, &kept.link) {
        return Ok((kept.clone(), false));
    }
    match colours::palette(Picks {
        background: &background,
        surface: &surface,
        accent: &accent,
    }) {
        Ok(palette) => {
            let moved = palette.link != accent;
            Ok((palette, moved))
        }
        Err(colours::Refused::NotAColour) => Err(Text::TemplateNotAColour),
        Err(colours::Refused::TooFarApart) => Err(Text::TemplateTooFarApart),
    }
}

/// `POST /admin/look/template/save`: easy mode.
pub async fn save(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let template = match named(&context, &answers).await {
        Err(response) => return response,
        Ok(template) => template,
    };
    let mut manifest = template.manifest.clone();
    let mut problems = Vec::new();
    let name = answer(&answers, "name").trim().to_string();
    problems.extend(name_problem(&name));
    manifest.name = name;
    let mut any_moved = false;
    for side in Side::ALL {
        match picked(palette_of(&template.manifest, side), side, &answers) {
            Ok((palette, moved)) => {
                any_moved |= moved;
                match side {
                    Side::Light => manifest.light = palette,
                    Side::Dark => manifest.dark = Some(palette),
                }
            }
            Err(text) => problems.push(Problem {
                field: side.key(),
                text,
            }),
        }
    }
    // Both come from a fixed list; anything else leaves what was kept.
    if let Some(font) =
        FontChoice::from_key(answer(&answers, "font")).filter(|font| *font != FontChoice::Own)
    {
        manifest.font = font;
    }
    if let Some(corners) = Corners::from_key(answer(&answers, "corners")) {
        manifest.corners = corners;
    }
    if !problems.is_empty() {
        return render_edit(&context, &template.key, None, &problems, Some(&answers)).await;
    }
    let pictures = template.light.is_some() || template.dark.is_some();
    let (behind_pages, dimming) = if pictures {
        (
            answer(&answers, "behind_pages") == "1",
            answer(&answers, "dimming")
                .parse()
                .unwrap_or(template.dimming),
        )
    } else {
        (template.behind_pages, template.dimming)
    };
    let notice = if any_moved { "moved" } else { "saved" };
    keep(
        &who,
        &context,
        &template.key,
        manifest,
        (behind_pages, dimming),
        notice,
    )
    .await
}

async fn keep(
    who: &AdminSession,
    context: &Context,
    key: &str,
    manifest: Manifest,
    (behind_pages, dimming): (bool, u8),
    notice: &str,
) -> Response {
    match context
        .site_auth()
        .save_template(
            who,
            key,
            manifest,
            behind_pages,
            dimming,
            context.from,
            now(),
        )
        .await
    {
        Err(error) => server_error(error),
        Ok(Ok(())) => redirect(&edit_address(key, notice)),
        Ok(Err(refused)) => refused_answer(refused),
    }
}

/// `POST /admin/look/template/all`: advanced mode. A pair that can't be read
/// is refused, with the nearest colour that can.
pub async fn save_all(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let template = match named(&context, &answers).await {
        Err(response) => return response,
        Ok(template) => template,
    };
    let typed = |side: Side| -> Option<Palette> {
        let part = |name: &str| {
            Some(answer(&answers, &all_name(side, name)).to_lowercase())
                .filter(|colour| is_colour(colour))
        };
        Some(Palette {
            text: part("text")?,
            muted: part("muted")?,
            background: part("background")?,
            surface: part("surface")?,
            border: part("border")?,
            link: part("link")?,
            focus: part("focus")?,
            focus_outline: part("focus-outline")?,
            problem: part("problem")?,
            done: part("done")?,
            important: part("important")?,
            button: part("button")?,
            button_text: part("button-text")?,
        })
    };
    let problem = |text| [Problem { field: "all", text }];
    let (Some(light), Some(dark)) = (typed(Side::Light), typed(Side::Dark)) else {
        let problems = problem(Text::TemplateNotAColour);
        return render_edit(&context, &template.key, None, &problems, Some(&answers)).await;
    };
    for palette in [&light, &dark] {
        if let Some(failure) = contrast::check(palette, WORDS_AA).into_iter().next() {
            let (got_tenths, needed_tenths) = failure.tenths();
            let text = match nearest(palette, failure.part) {
                Some(colour) => Text::TemplateContrast {
                    part: failure.part,
                    ground: failure.ground,
                    got_tenths,
                    needed_tenths,
                    nearest: colour,
                },
                None => Text::PackageContrast {
                    part: failure.part,
                    ground: failure.ground,
                    got_tenths,
                    needed_tenths,
                },
            };
            let problems = problem(text);
            return render_edit(&context, &template.key, None, &problems, Some(&answers)).await;
        }
    }
    let manifest = Manifest {
        light,
        dark: Some(dark),
        ..template.manifest
    };
    let pictures = (template.behind_pages, template.dimming);
    keep(&who, &context, &template.key, manifest, pictures, "saved").await
}

/// The nearest colour for `part` that reads on its grounds, as a number so
/// [`Text`] stays a plain value.
fn nearest(palette: &Palette, part: Part) -> Option<u32> {
    let colour = match part {
        Part::Text => &palette.text,
        Part::Muted => &palette.muted,
        Part::Link => &palette.link,
        Part::Problem => &palette.problem,
        Part::Done => &palette.done,
        Part::Important => &palette.important,
        Part::Border | Part::ButtonWords | Part::FocusRing | Part::FocusedLink => return None,
    };
    let found = colours::nearest(colour, [&palette.background, &palette.surface])?;
    u32::from_str_radix(found.strip_prefix('#')?, 16).ok()
}

// ----- pictures --------------------------------------------------------------

/// `GET /admin/look/template/shown?key=…&side=…`.
pub async fn shown_picture(who: AdminSession, context: Context) -> Response {
    let key = context.query.get("key").unwrap_or_default();
    let side = context.query.get("side").and_then(Side::from_key);
    let found = match side {
        Some(side) => context.site_auth().template_picture(&who, key, side).await,
        None => Ok(None),
    };
    match found {
        Err(error) => server_error(error),
        Ok(None) => axum::http::StatusCode::NOT_FOUND.into_response(),
        Ok(Some(found)) => (
            [
                (axum::http::header::CONTENT_TYPE, picture::KIND),
                (axum::http::header::CACHE_CONTROL, SHOWN_CACHE),
            ],
            found.data,
        )
            .into_response(),
    }
}

/// Draws a sent picture on a thread of its own, a few at a time.
pub(super) async fn drawn(
    context: &Context,
    bytes: Vec<u8>,
    palette: &Palette,
) -> Option<Result<Drawn, picture::Refused>> {
    let ground = picture::parts(&palette.background).unwrap_or_default();
    let _place = context.state.pictures.hold().await?;
    Some(
        tokio::task::spawn_blocking(move || picture::draw(&bytes, ground))
            .await
            .unwrap_or(Err(picture::Refused::NotAPicture)),
    )
}

fn picture_text(refused: picture::Refused) -> Text {
    match refused {
        picture::Refused::NotAPicture => Text::LookBackgroundNotAPicture,
        picture::Refused::TooBig => Text::LookBackgroundTooBig {
            mb: MAX_BACKGROUND_BYTES / MB,
        },
        picture::Refused::TooLarge => Text::TemplatePictureTooLarge,
    }
}

/// `POST /admin/look/template/picture`.
pub async fn add_picture(who: AdminSession, uploaded: Uploaded) -> Response {
    let Uploaded {
        context,
        answers,
        file,
        too_big,
    } = uploaded;
    let template = match named(&context, &answers).await {
        Err(response) => return response,
        Ok(template) => template,
    };
    let Some(side) = Side::from_key(answer(&answers, "side")) else {
        return redirect(&edit_address(&template.key, ""));
    };
    let field = match side {
        Side::Light => "picture_light",
        Side::Dark => "picture_dark",
    };
    let file = file.filter(|file| !file.bytes.is_empty());
    let result = match (too_big, file) {
        (true, _) => Err(picture::Refused::TooBig),
        (false, None) => Err(picture::Refused::NotAPicture),
        (false, Some(file)) => {
            let palette = palette_of(&template.manifest, side);
            match drawn(&context, file.bytes, palette).await {
                None => return redirect(&edit_address(&template.key, "busy")),
                Some(result) => result,
            }
        }
    };
    match result {
        Err(refused) => {
            let problems = [Problem {
                field,
                text: picture_text(refused),
            }];
            render_edit(&context, &template.key, None, &problems, None).await
        }
        Ok(drawn) => set_picture(&who, &context, &template.key, side, Some(drawn)).await,
    }
}

async fn set_picture(
    who: &AdminSession,
    context: &Context,
    key: &str,
    side: Side,
    drawn: Option<Drawn>,
) -> Response {
    let notice = if drawn.is_some() { "picture" } else { "saved" };
    match context
        .site_auth()
        .set_template_picture(who, key, side, drawn, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(Ok(())) => redirect(&edit_address(key, notice)),
        Ok(Err(refused)) => refused_answer(refused),
    }
}

/// `POST /admin/look/template/picture/remove`.
pub async fn remove_picture(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let key = answer(&answers, "key");
    match Side::from_key(answer(&answers, "side")) {
        Some(side) => set_picture(&who, &context, key, side, None).await,
        None => redirect(ADMIN_LOOK_TEMPLATE),
    }
}

// ----- applying, copying, deleting, files ------------------------------------

/// `POST /admin/look/template/apply`: the template becomes the site's look,
/// as it is: an accent, font or corners picked for another theme go. The
/// admin's own background picture stays; Undo puts the last look back.
pub async fn apply(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let template = match named(&context, &answers).await {
        Err(response) => return response,
        Ok(template) => template,
    };
    let auth = context.site_auth();
    let look = match auth.look().await {
        Err(error) => return server_error(error),
        Ok(look) => look,
    };
    let choice = LookChoice {
        theme: template.key,
        accent: None,
        font: None,
        corners: None,
        colour_set: None,
        icons: look.icons,
        top_bar: look.top_bar,
        board: look.board,
        globe: look.globe,
        motion: None,
    };
    match auth
        .apply_look(&who, choice, BackgroundChange::Keep, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(()) => redirect(&[ADMIN_LOOK, "?notice=applied"].concat()),
    }
}

/// `POST /admin/look/template/copy`.
pub async fn copy(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let template = match named(&context, &answers).await {
        Err(response) => return response,
        Ok(template) => template,
    };
    let ui = Ui::current();
    let ending = ui.t(Text::TemplateCopyEnding);
    let room = NAME_MAX.saturating_sub(ending.chars().count());
    let mut name: String = template.manifest.name.chars().take(room).collect();
    name.push_str(&ending);
    match context
        .site_auth()
        .copy_template(&who, &template.key, &name, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(Ok(key)) => redirect(&edit_address(&key, "made")),
        Ok(Err(refused)) => refused_answer(refused),
    }
}

/// `POST /admin/look/template/delete`.
pub async fn delete(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    match context
        .site_auth()
        .delete_template(&who, answer(&answers, "key"), context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(gone) => redirect(&list_address(if gone { "deleted" } else { "gone" })),
    }
}

/// `GET /admin/look/template/export?key=…`: a theme package.
pub async fn export(who: AdminSession, context: Context) -> Response {
    use axum::http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE};
    let auth = context.site_auth();
    let key = context.query.get("key").unwrap_or_default();
    let template = match auth.template(key).await {
        Err(error) => return server_error(error),
        Ok(None) => return redirect(&list_address("gone")),
        Ok(Some(template)) => template,
    };
    let mut pictures = Vec::new();
    for side in Side::ALL {
        match auth.template_picture(&who, key, side).await {
            Err(error) => return server_error(error),
            Ok(Some(found)) => pictures.push((side, found.data)),
            Ok(None) => {}
        }
    }
    match exported(template.manifest, &pictures) {
        // Writing to memory: only a template that isn't one could fail.
        Err(_) => refused_answer(TemplateRefused::Unfit),
        Ok((name, zip)) => (
            [
                (CONTENT_TYPE, "application/zip".to_string()),
                (CONTENT_DISPOSITION, disposition(&name)),
                (CACHE_CONTROL, "no-store".to_string()),
            ],
            zip,
        )
            .into_response(),
    }
}

/// `POST /admin/look/template/import`: a theme package becomes a template.
/// A font inside it is left out; its pictures are drawn again.
pub async fn import(who: AdminSession, uploaded: Uploaded) -> Response {
    let Uploaded {
        context,
        answers,
        file,
        too_big,
    } = uploaded;
    let refused = |text| {
        [Problem {
            field: "package",
            text,
        }]
    };
    if too_big {
        let problems = refused(refusal_text(&package::PackageRefused::TooBig));
        return render_list(&context, None, &problems, "").await;
    }
    let bytes = file.map(|file| file.bytes).unwrap_or_default();
    // A package, or a theme.json by itself: as a file, or pasted.
    let pasted = if bytes.is_empty() {
        crate::theme::ai::json_in(answers.get("pasted").unwrap_or_default()).as_bytes()
    } else {
        &bytes
    };
    let found = if pasted.trim_ascii_start().starts_with(b"{") {
        let json = pasted.trim_ascii().to_vec();
        package::check_files(vec![("theme.json".to_string(), json)])
    } else {
        package::read(&bytes)
    };
    let package = match found {
        Err(why) => return render_list(&context, None, &refused(refusal_text(&why)), "").await,
        Ok(package) => package,
    };
    let mut manifest = package.manifest;
    if manifest.font == FontChoice::Own {
        manifest.font = FontChoice::System;
    }
    manifest.description = manifest.description.chars().take(DESCRIPTION_MAX).collect();
    if manifest.dark.is_none() {
        manifest.dark = Some(manifest.light.clone());
    }
    let mut pictures = [None, None];
    let sent = [package.background, package.background_dark];
    for ((kept, side), found) in pictures.iter_mut().zip(Side::ALL).zip(sent) {
        let Some((_, bytes)) = found else {
            continue;
        };
        *kept = match drawn(&context, bytes, palette_of(&manifest, side)).await {
            Some(Ok(drawn)) => Some(drawn),
            Some(Err(why)) => {
                return render_list(&context, None, &refused(picture_text(why)), "").await;
            }
            None => {
                return render_list(&context, None, &refused(Text::TemplateBusyNotice), "").await;
            }
        };
    }
    let [light, dark] = pictures;
    let new = NewTemplate {
        manifest,
        light,
        dark,
        behind_pages: false,
        dimming: 0,
    };
    add(&who, &context, new, "made").await
}

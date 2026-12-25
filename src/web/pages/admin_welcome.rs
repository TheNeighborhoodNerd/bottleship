//! Invites → Join pages: an admin writes the steps a new person reads on the
//! join page (before the name and password) and in the guide after joining.
//! Sets of steps are a switch; a step is a one-line row that opens to edit in
//! place; a preview sits beside the list and follows what is typed.

use axum::http::header;
use axum::response::{Html, IntoResponse, Response};
use maud::{Markup, html};

use crate::auth::{AdminSession, Event, record_admin_change};
use crate::web::pages::common::{
    ADMIN_JOIN_PAGES, ADMIN_JOIN_PAGES_EXPORT, ADMIN_JOIN_PAGES_PREVIEW, WELCOME, answer, redirect,
    server_error,
};
use crate::web::pieces::tabs::{self, Choice};
use crate::web::text::Text;
use crate::web::ui::{
    NoticeKind, PageHead, Ui, hidden_field, notice, notice_with, page, page_head, submit_button,
};
use crate::web::{Context, Posted};
use crate::welcome::{self, Extras, MAX_BODY, MAX_LABEL, MAX_TITLE, MAX_URL, Phase, Step};
use crate::welcome_presets;
use crate::welcome_rules;

fn problem_text(code: &str) -> Option<Text> {
    match code {
        "title" => Some(Text::WelcomeProblemTitle),
        "body" => Some(Text::WelcomeProblemBody),
        "button" => Some(Text::WelcomeProblemButton),
        "too_many" => Some(Text::WelcomeProblemTooMany),
        "app" => Some(Text::WelcomeProblemApp),
        "set" => Some(Text::WelcomeProblemSet),
        "set_name" => Some(Text::WelcomeProblemSetName),
        "set_in_use" => Some(Text::WelcomeProblemSetInUse),
        "file" => Some(Text::JoinLoadProblem),
        "about" => Some(Text::JoinRulesProblemAbout),
        "rules" => Some(Text::JoinRulesProblemRules),
        _ => None,
    }
}

/// Which steps the page shows: every invite's (Standard) or one set's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum View {
    Standard,
    Set(i64),
}

impl View {
    /// The word in an address and a form.
    fn word(self) -> String {
        match self {
            Self::Standard => "all".to_string(),
            Self::Set(id) => id.to_string(),
        }
    }

    fn set_id(self) -> Option<i64> {
        match self {
            Self::Standard => None,
            Self::Set(id) => Some(id),
        }
    }

    /// The word asked for, if it names a set that is there.
    fn from_word(word: &str, sets: &[welcome::JoinSet]) -> Self {
        word.parse::<i64>()
            .ok()
            .filter(|id| sets.iter().any(|set| set.id == *id))
            .map_or(Self::Standard, Self::Set)
    }
}

/// The page's address for a view, with what else to keep in it.
fn address(view: View, extra: &str) -> String {
    let mut query = Vec::new();
    if view != View::Standard {
        query.push(format!("set={}", view.word()));
    }
    if !extra.is_empty() {
        query.push(extra.to_string());
    }
    if query.is_empty() {
        ADMIN_JOIN_PAGES.to_string()
    } else {
        [ADMIN_JOIN_PAGES, "?", &query.join("&")].concat()
    }
}

/// The boxes of one step, or of a new one, in two columns.
fn fields(
    ui: &Ui,
    key: &str,
    step: Option<&Step>,
    phase: Phase,
    apps: &[(i64, String)],
    sets: &[welcome::JoinSet],
    view: View,
) -> Markup {
    let (title, body, label, url) = step.map_or(("", "", "", ""), |step| {
        let (label, url) = step
            .button
            .as_ref()
            .map_or(("", ""), |(label, url)| (label.as_str(), url.as_str()));
        (step.title.as_str(), step.body.as_str(), label, url)
    });
    let id = |name: &str| format!("{name}-{key}");
    let chosen = step.and_then(|step| step.connection_id);
    let must_click = step.is_some_and(|step| step.must_click);
    let in_set = step.map_or(view.set_id(), |step| step.set_id);
    html! {
        div.jp-edit {
            div.wide {
                label for=(id("title")) { (ui.t(Text::WelcomeTitleLabel)) }
                input.text-input id=(id("title")) name="title" value=(title) maxlength=(MAX_TITLE) required;
            }
            div.wide {
                label for=(id("body")) { (ui.t(Text::WelcomeBodyLabel)) }
                textarea.welcome-text.text-input id=(id("body")) name="body" rows="6" maxlength=(MAX_BODY) required aria-describedby=(id("words")) { (body) }
                p.hint id=(id("words")) {
                    (ui.t(Text::JoinWordsLabel)) (':') (' ')
                    @for word in welcome::WORDS { code.jp-word { (word) } (' ') }
                }
            }
            div {
                label for=(id("for")) { (ui.t(Text::WelcomeStepFor)) }
                select.text-input id=(id("for")) name="for" {
                    option value="everyone" selected[chosen.is_none()] { (ui.t(Text::WelcomeStepForEveryone)) }
                    @for (app, name) in apps {
                        option value=(app) selected[chosen == Some(*app)] { (name) }
                    }
                }
            }
            div {
                label for=(id("phase")) { (ui.t(Text::WelcomeStepWhen)) }
                select.text-input id=(id("phase")) name="phase" {
                    option value=(Phase::Before.word()) selected[phase == Phase::Before] { (ui.t(Text::JoinBeforeHeading)) }
                    option value=(Phase::After.word()) selected[phase == Phase::After] { (ui.t(Text::JoinAfterHeading)) }
                }
            }
            div {
                label for=(id("label")) { (ui.t(Text::WelcomeButtonLabelLabel)) }
                input.text-input id=(id("label")) name="label" value=(label) maxlength=(MAX_LABEL);
            }
            div {
                label for=(id("url")) { (ui.t(Text::WelcomeButtonUrlLabel)) }
                input.text-input id=(id("url")) name="url" value=(url) maxlength=(MAX_URL) autocomplete="off";
            }
            @if !sets.is_empty() {
                div {
                    label for=(id("set")) { (ui.t(Text::WelcomeStepSet)) }
                    select.text-input id=(id("set")) name="set" {
                        option value="all" selected[in_set.is_none()] { (ui.t(Text::WelcomeSetAll)) }
                        @for set in sets {
                            option value=(set.id) selected[in_set == Some(set.id)] { (set.name) }
                        }
                    }
                }
            }
            div.wide {
                div.choice {
                    input type="checkbox" id=(id("must_click")) name="must_click" value="1" checked[must_click] aria-describedby=(id("must-hint"));
                    label for=(id("must_click")) { (ui.t(Text::WelcomeStepMustClick)) }
                }
                p.hint id=(id("must-hint")) { (ui.t(Text::WelcomeStepMustClickHint)) }
            }
        }
    }
}

/// The step the preview draws.
struct PreviewStep {
    title: String,
    body: String,
    label: String,
    /// The app it is for: its name and the address people open it at.
    app: Option<(String, String)>,
}

/// What a new person sees of one step, with sample words filled in. Drawn on
/// the page and again, as the same piece, for the live preview.
fn preview_card(ui: &Ui, step: Option<(usize, usize)>, shown: &PreviewStep) -> Markup {
    let sample = ui.t(Text::JoinSampleUsername).to_string();
    let words = welcome::Words {
        site_name: &ui.site_name,
        username: Some(&sample),
        app: shown
            .app
            .as_ref()
            .map(|(name, address)| (name.as_str(), address.as_str())),
    };
    html! {
        @if shown.title.trim().is_empty() && shown.body.trim().is_empty() {
            p.hint { (ui.t(Text::JoinPreviewEmpty)) }
        } @else {
            @if let Some((number, of)) = step {
                p.jp-note.first {
                    (ui.t(Text::JoinPreviewStep).replacen("{}", &number.to_string(), 1).replacen("{}", &of.to_string(), 1))
                }
            }
            h3 { (welcome::fill_in(&shown.title, &words)) }
            div.welcome-body { (crate::whats_new::render(&welcome::fill_in(&shown.body, &words))) }
            @if !shown.label.trim().is_empty() {
                span.jp-btn { (shown.label.trim()) }
            }
        }
    }
}

/// One small action in a row: a form of its own, named for the step.
fn row_button(ui: &Ui, view: View, action: &str, id: i64, text: Text, title: &str) -> Markup {
    html! {
        form.inline method="post" action=(ADMIN_JOIN_PAGES) {
            (hidden_field("do", action))
            (hidden_field("id", &id.to_string()))
            (hidden_field("view", &view.word()))
            button.jp-link type="submit" {
                (ui.t(text))
                span.visually-hidden { (' ') (ui.t(Text::WelcomeStepContext)) (' ') (title) }
            }
        }
    }
}

/// Everything the page reads.
struct Loaded {
    steps: Vec<Step>,
    sets: Vec<welcome::JoinSet>,
    apps: Vec<(i64, String)>,
    addresses: Vec<(i64, String, String)>,
    rules: welcome_rules::JoinRules,
    request_apps: Vec<(i64, String)>,
}

/// `GET /admin/invites/join-pages`.
pub async fn show(_who: AdminSession, context: Context) -> Response {
    let loaded = context
        .state
        .db
        .read(|db| {
            Ok(Loaded {
                steps: welcome::list(db)?,
                sets: welcome::sets(db)?,
                apps: welcome::apps(db)?,
                addresses: welcome::app_names(db)?,
                rules: welcome_rules::get(db)?,
                request_apps: welcome::request_apps(db)?,
            })
        })
        .await;
    let Loaded {
        steps,
        sets,
        apps,
        addresses,
        rules,
        request_apps,
    } = match loaded {
        Ok(loaded) => loaded,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let ui = Ui::current();
    let view = View::from_word(context.query.get("set").unwrap_or_default(), &sets);
    let message: Option<(NoticeKind, Text, Option<String>)> = match context.query.get("notice") {
        Some("saved") => Some((NoticeKind::Done, Text::WelcomeSavedNotice, None)),
        Some("added") => Some((NoticeKind::Done, Text::WelcomeAddedNotice, None)),
        Some("set_added") => Some((NoticeKind::Done, Text::WelcomeSetAddedNotice, None)),
        Some("deleted") => Some((NoticeKind::Done, Text::WelcomeDeletedNotice, None)),
        Some("rules_saved") => Some((NoticeKind::Done, Text::JoinRulesSavedNotice, None)),
        Some("starter") => Some((NoticeKind::Done, Text::JoinStarterNotice, None)),
        Some("loaded") => Some((
            NoticeKind::Done,
            Text::JoinLoadedNotice,
            Some(
                context
                    .query
                    .get("n")
                    .unwrap_or("0")
                    .chars()
                    .filter(char::is_ascii_digit)
                    .take(4)
                    .collect(),
            ),
        )),
        Some("gone") => Some((NoticeKind::Important, Text::WelcomeGoneNotice, None)),
        _ => context
            .query
            .get("problem")
            .and_then(problem_text)
            .map(|text| (NoticeKind::Important, text, None)),
    };
    let own: Vec<&Step> = steps
        .iter()
        .filter(|step| step.set_id == view.set_id())
        .collect();
    let by_phase = |phase: Phase| -> Vec<&Step> {
        own.iter()
            .copied()
            .filter(|step| step.phase == phase)
            .collect()
    };
    let (before, after) = (by_phase(Phase::Before), by_phase(Phase::After));
    // Which row is open, and which list has a new step being written.
    let editing: Option<i64> = context.query.get("edit").and_then(|id| id.parse().ok());
    let adding = match context.query.get("add") {
        Some("before") => Some(Phase::Before),
        Some("after") => Some(Phase::After),
        _ => None,
    };
    // The step the preview draws: the one being changed, one picked by its
    // title, else the first of the part shown.
    let picked: Option<i64> =
        editing.or_else(|| context.query.get("preview").and_then(|id| id.parse().ok()));
    let wanted_part = match context.query.get("preview") {
        Some("after") => Some(Phase::After),
        Some("before") => Some(Phase::Before),
        _ => None,
    };
    let shown_step: Option<&Step> = picked
        .and_then(|id| own.iter().copied().find(|step| step.id == id))
        .or_else(|| match wanted_part {
            Some(Phase::After) => after.first().copied(),
            Some(Phase::Before) => before.first().copied(),
            None => None,
        })
        .or_else(|| before.first().copied())
        .or_else(|| after.first().copied());
    let preview_phase = wanted_part
        .filter(|_| picked.is_none())
        .or_else(|| shown_step.map(|step| step.phase))
        .unwrap_or(Phase::Before);
    let part = if preview_phase == Phase::Before {
        &before
    } else {
        &after
    };
    let number = shown_step
        .and_then(|shown| part.iter().position(|step| step.id == shown.id))
        .map(|index| (index + 1, part.len()));
    let shown = shown_step.map(|step| PreviewStep {
        title: step.title.clone(),
        body: step.body.clone(),
        label: step
            .button
            .as_ref()
            .map(|(label, _)| label.clone())
            .unwrap_or_default(),
        app: step.connection_id.and_then(|id| {
            addresses
                .iter()
                .find(|(app, _, _)| *app == id)
                .map(|(_, name, address)| (name.clone(), address.clone()))
        }),
    });
    let standard_label = ui.t(Text::JoinSetStandard);
    let mut set_choices = vec![Choice {
        href: address(View::Standard, ""),
        label: &standard_label,
        count: Some(steps.iter().filter(|step| step.set_id.is_none()).count()),
        chosen: view == View::Standard,
    }];
    set_choices.extend(sets.iter().map(|set| Choice {
        href: address(View::Set(set.id), ""),
        label: &set.name,
        count: Some(usize::try_from(set.steps).unwrap_or_default()),
        chosen: view == View::Set(set.id),
    }));
    let (before_label, after_label) = (ui.t(Text::JoinBeforeHeading), ui.t(Text::JoinAfterHeading));
    let preview_switch = [
        Choice {
            href: address(view, "preview=before"),
            label: &before_label,
            count: None,
            chosen: preview_phase == Phase::Before,
        },
        Choice {
            href: address(view, "preview=after"),
            label: &after_label,
            count: None,
            chosen: preview_phase == Phase::After,
        },
    ];
    let current_set = match view {
        View::Standard => None,
        View::Set(id) => sets.iter().find(|set| set.id == id),
    };
    let list = |phase: Phase, rows: &[&Step], heading: Text, hint: Text| -> Markup {
        html! {
            h2.jp-part { (ui.t(heading)) }
            p.hint { (ui.t(hint)) }
            @if rows.is_empty() && adding != Some(phase) {
                p.hint { (ui.t(Text::JoinNoStepsHere)) }
            }
            ol.jp-rows {
                @for (index, step) in rows.iter().enumerate() {
                    @let open = editing == Some(step.id);
                    li.jp-row data-open[open] {
                        div.jp-head {
                            span.jp-n { (index + 1) }
                            span.jp-main {
                                a.jp-title href=(address(view, &format!("preview={}", step.id))) { (step.title) }
                                span.jp-tags {
                                    span.jp-tag {
                                        @match step.connection_id.and_then(|id| apps.iter().find(|(app, _)| *app == id)) {
                                            Some((_, name)) => { (name) }
                                            None => { (ui.t(Text::WelcomeStepForEveryone)) }
                                        }
                                    }
                                    @if let Some((label, _)) = &step.button {
                                        span.jp-tag { (ui.t_with(Text::JoinTagButton, label)) }
                                    }
                                    @if step.must_click && step.button.is_some() {
                                        span.jp-tag { (ui.t(Text::JoinTagNextWaits)) }
                                    }
                                }
                            }
                            span.jp-act {
                                @if index > 0 { (row_button(&ui, view, "up", step.id, Text::WelcomeUpButton, &step.title)) }
                                @if index + 1 < rows.len() { (row_button(&ui, view, "down", step.id, Text::WelcomeDownButton, &step.title)) }
                            }
                            span.jp-act {
                                @if open {
                                    a href=(address(view, "")) { (ui.t(Text::JoinRowClose)) }
                                } @else {
                                    a href=(address(view, &format!("edit={}", step.id))) {
                                        (ui.t(Text::JoinRowEdit))
                                        span.visually-hidden { (' ') (ui.t(Text::WelcomeStepContext)) (' ') (step.title) }
                                    }
                                }
                                (row_button(&ui, view, "delete", step.id, Text::WelcomeDeleteButton, &step.title))
                            }
                        }
                        @if open {
                            form.jp-form method="post" action=(ADMIN_JOIN_PAGES) data-preview-form data-n=(index + 1) data-of=(rows.len()) {
                                (hidden_field("do", "save"))
                                (hidden_field("id", &step.id.to_string()))
                                (hidden_field("view", &view.word()))
                                (fields(&ui, &step.id.to_string(), Some(step), step.phase, &apps, &sets, view))
                                div.jp-form-actions {
                                    (submit_button(&ui, Text::WelcomeSaveButton))
                                    (' ')
                                    a href=(address(view, "")) { (ui.t(Text::CancelLink)) }
                                }
                            }
                        }
                    }
                }
                @if adding == Some(phase) {
                    li.jp-row data-open {
                        form.jp-form method="post" action=(ADMIN_JOIN_PAGES) data-preview-form data-n=(rows.len() + 1) data-of=(rows.len() + 1) {
                            (hidden_field("do", "add"))
                            (hidden_field("view", &view.word()))
                            (fields(&ui, &format!("new-{}", phase.word()), None, phase, &apps, &sets, view))
                            div.jp-form-actions {
                                (submit_button(&ui, Text::WelcomeAddButton))
                                (' ')
                                a href=(address(view, "")) { (ui.t(Text::CancelLink)) }
                            }
                        }
                    }
                }
            }
            @if adding != Some(phase) {
                p.jp-add {
                    a.button.button-secondary href=(address(view, &format!("add={}", phase.word()))) {
                        (ui.t(if phase == Phase::Before { Text::JoinAddBefore } else { Text::JoinAddAfter }))
                    }
                }
            }
        }
    };
    let preset_forms = html! {
        h2.jp-part { (ui.t(Text::JoinReadyMadeHeading)) }
        div.jp-presets {
            @for (key, text) in [
                ("house_rules", Text::JoinPresetHouseRules),
                ("your_account", Text::JoinPresetYourAccount),
                ("ask_help", Text::JoinPresetAskHelp),
                ("join_chat", Text::JoinPresetChat),
            ] {
                form.inline method="post" action=(ADMIN_JOIN_PAGES) {
                    (hidden_field("do", "preset"))
                    (hidden_field("preset", key))
                    (hidden_field("view", &view.word()))
                    button.button.button-secondary type="submit" { (ui.t(text)) }
                }
            }
            @if !apps.is_empty() {
                form.inline.jp-install method="post" action=(ADMIN_JOIN_PAGES) {
                    (hidden_field("do", "preset"))
                    (hidden_field("preset", "install_app"))
                    (hidden_field("view", &view.word()))
                    label.visually-hidden for="preset-app" { (ui.t(Text::JoinPresetAppLabel)) }
                    select.text-input id="preset-app" name="for" {
                        @for (app, name) in &apps { option value=(app) { (name) } }
                    }
                    (' ')
                    button.button.button-secondary type="submit" { (ui.t(Text::JoinPresetInstallApp)) }
                }
            }
            @for (app, name) in &request_apps {
                form.inline method="post" action=(ADMIN_JOIN_PAGES) {
                    (hidden_field("do", "preset"))
                    (hidden_field("preset", "make_request"))
                    (hidden_field("for", &app.to_string()))
                    (hidden_field("view", &view.word()))
                    button.button.button-secondary type="submit" { (ui.t_with(Text::JoinPresetRequest, name)) }
                }
            }
        }
        p.hint { (ui.t(Text::JoinPresetChatNote)) }
    };
    let main = html! {
        (page_head(&ui, &ui.t(Text::WelcomeAdminTitle), PageHead::lead(ui.t(Text::WelcomeAdminIntro)).more(html! { (ui.t(Text::WelcomeAdminIntroMore)) })))
        (super::admin_invites::invites_tabs(&ui, ADMIN_JOIN_PAGES))
        @if let Some((kind, text, value)) = &message {
            @match value {
                Some(value) => { (notice_with(&ui, *kind, *text, value)) }
                None => { (notice(&ui, *kind, *text)) }
            }
        }
        div.jp {
            div.jp-card {
                div.jp-sets {
                    (tabs::choice(&ui.t(Text::JoinSetsLabel), &set_choices))
                    span.jp-set-tools {
                        @if let Some(set) = current_set {
                            details.jp-fold {
                                summary { (ui.t(Text::WelcomeSetRename)) }
                                form.inline method="post" action=(ADMIN_JOIN_PAGES) {
                                    (hidden_field("do", "set_rename"))
                                    (hidden_field("id", &set.id.to_string()))
                                    (hidden_field("view", &view.word()))
                                    label.visually-hidden for="set-name-current" { (ui.t(Text::WelcomeSetNameLabel)) }
                                    input.text-input id="set-name-current" name="set_name" value=(set.name) maxlength=(welcome::MAX_SET_NAME);
                                    (' ')
                                    button.button.button-secondary type="submit" { (ui.t(Text::WelcomeSetRename)) }
                                }
                            }
                            form.inline method="post" action=(ADMIN_JOIN_PAGES) {
                                (hidden_field("do", "set_delete"))
                                (hidden_field("id", &set.id.to_string()))
                                button.jp-link type="submit" { (ui.t(Text::WelcomeSetDelete)) }
                            }
                        }
                        details.jp-fold {
                            summary { (ui.t(Text::JoinSetNew)) }
                            form.inline method="post" action=(ADMIN_JOIN_PAGES) {
                                (hidden_field("do", "set_add"))
                                label.visually-hidden for="set-name-new" { (ui.t(Text::WelcomeSetNameLabel)) }
                                input.text-input id="set-name-new" name="set_name" maxlength=(welcome::MAX_SET_NAME);
                                (' ')
                                button.button.button-secondary type="submit" { (ui.t(Text::WelcomeSetAdd)) }
                            }
                        }
                    }
                }
                p.hint {
                    @match current_set {
                        None => { (ui.t(Text::JoinSetStandardHint)) }
                        Some(set) => { (ui.t(Text::WelcomeSetUse { steps: set.steps, invites: set.invites })) (' ') (ui.t(Text::JoinSetOwnHint)) }
                    }
                }
                @if steps.is_empty() {
                    div.jp-empty {
                        p { (ui.t(Text::WelcomeNoSteps)) }
                        form method="post" action=(ADMIN_JOIN_PAGES) {
                            (hidden_field("do", "starter"))
                            (hidden_field("view", &view.word()))
                            button.button type="submit" { (ui.t(Text::JoinToolStarter)) }
                        }
                    }
                }
                (list(Phase::Before, &before, Text::JoinBeforeHeading, Text::JoinBeforeHint))
                (list(Phase::After, &after, Text::JoinAfterHeading, Text::JoinAfterHint))
                (preset_forms)
                details.jp-rules {
                    summary { (ui.t(Text::JoinRulesSummary)) }
                    form method="post" action=(ADMIN_JOIN_PAGES) {
                        (hidden_field("do", "rules"))
                        (hidden_field("view", &view.word()))
                        p {
                            label for="join-about-text" { (ui.t(Text::JoinAboutLabel)) }
                            br;
                            textarea.welcome-text.text-input id="join-about-text" name="about" rows="4" maxlength=(welcome_rules::MAX_ABOUT) { (rules.about) }
                        }
                        p {
                            label for="join-rules-text" { (ui.t(Text::JoinRulesLabel)) }
                            br;
                            textarea.welcome-text.text-input id="join-rules-text" name="rules" rows="6" maxlength=(welcome_rules::MAX_RULES) aria-describedby="join-rules-hint" { (rules.rules) }
                        }
                        p.hint #join-rules-hint { (ui.t(Text::JoinRulesHint)) }
                        (submit_button(&ui, Text::JoinRulesSaveButton))
                    }
                }
            }
            aside.jp-pre.jp-card aria-label=(ui.t(Text::JoinPreviewHeading)) {
                h2 { (ui.t(Text::JoinPreviewHeading)) }
                p.hint { (ui.t(Text::JoinPreviewHint)) }
                (tabs::choice(&ui.t(Text::JoinPreviewPartLabel), &preview_switch))
                div.jp-screen #jp-card data-preview-url=(ADMIN_JOIN_PAGES_PREVIEW) {
                    @match &shown {
                        Some(shown) => { (preview_card(&ui, number, shown)) }
                        None => { p.hint { (ui.t(Text::JoinPreviewEmpty)) } }
                    }
                }
                div.jp-tools {
                    a href=(ADMIN_JOIN_PAGES_EXPORT) download { (ui.t(Text::JoinToolDownload)) }
                    @if !steps.is_empty() {
                        form.inline method="post" action=(ADMIN_JOIN_PAGES) {
                            (hidden_field("do", "starter"))
                            (hidden_field("view", &view.word()))
                            button.jp-link type="submit" aria-describedby="jp-starter-hint" { (ui.t(Text::JoinToolStarter)) }
                        }
                        small #jp-starter-hint { (ui.t(Text::JoinToolStarterHint)) }
                        a href=(WELCOME) { (ui.t(Text::WelcomePreviewLink)) }
                    }
                }
                details.jp-fold.jp-load {
                    summary { (ui.t(Text::JoinToolLoad)) }
                    form method="post" action=(ADMIN_JOIN_PAGES) {
                        (hidden_field("do", "import"))
                        (hidden_field("view", &view.word()))
                        p {
                            label for="jp-file" { (ui.t(Text::JoinLoadFile)) }
                            br;
                            input type="file" id="jp-file" accept=".json,application/json";
                        }
                        p {
                            label for="jp-file-text" { (ui.t(Text::JoinLoadLabel)) }
                            br;
                            textarea.welcome-text.text-input id="jp-file-text" name="file_text" rows="5" {}
                        }
                        (submit_button(&ui, Text::JoinLoadButton))
                    }
                }
                p.jp-note { (ui.t(Text::JoinToolNote)) }
            }
        }
        script src=(crate::web::assets::JOIN_PREVIEW_SCRIPT_PATH) defer {}
    };
    page(&ui, Text::WelcomeAdminTitle, false, main)
}

/// `GET /admin/invites/join-pages/preview?title=&body=&label=&for=&n=&of=`:
/// the preview of what is being typed, as a piece of a page. It shows only
/// what the admin sends, with the text's own safe formatting.
pub async fn preview(_who: AdminSession, context: Context) -> Response {
    let ui = Ui::current();
    let query = |key: &str| context.query.get(key).unwrap_or_default().to_string();
    let app_id: Option<i64> = context.query.get("for").and_then(|id| id.parse().ok());
    let app = match app_id {
        Some(id) => context
            .state
            .db
            .read(move |db| welcome::app_words(db, id))
            .await
            .ok()
            .flatten(),
        None => None,
    };
    let number = query("n").parse::<usize>().unwrap_or(1).max(1);
    let of = query("of").parse::<usize>().unwrap_or(1).max(number);
    let shown = PreviewStep {
        title: query("title").chars().take(MAX_TITLE).collect(),
        body: query("body").chars().take(MAX_BODY).collect(),
        label: query("label").chars().take(MAX_LABEL).collect(),
        app,
    };
    Html(preview_card(&ui, Some((number, of)), &shown).into_string()).into_response()
}

/// `GET /admin/invites/join-pages/export`: every set and step as a file.
pub async fn export(_who: AdminSession, context: Context) -> Response {
    match context.state.db.read(welcome::export).await {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(text) => (
            [
                (header::CONTENT_TYPE, welcome::EXPORT_CONTENT_TYPE),
                (header::CONTENT_DISPOSITION, welcome::EXPORT_DISPOSITION),
                (header::CACHE_CONTROL, "no-store"),
            ],
            text,
        )
            .into_response(),
    }
}

/// `GET /admin/welcome`: its old address; the editor is a tab of Invites.
pub async fn old_address(_who: AdminSession, _context: Context) -> Response {
    redirect(ADMIN_JOIN_PAGES)
}

/// `POST /admin/invites/join-pages` (and the old `/admin/welcome`): add, save,
/// move or delete a step or a set; ready-made and starter steps; load a file.
pub async fn save(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let (from, at) = (context.from, crate::web::now());
    let action = answer(&answers, "do").to_string();
    let id = answer(&answers, "id").parse::<i64>().unwrap_or(0);
    let (title, body, label, url) = (
        answer(&answers, "title").to_string(),
        answer(&answers, "body").to_string(),
        answer(&answers, "label").to_string(),
        answer(&answers, "url").to_string(),
    );
    // "everyone" (or nothing) is for all; a number is an app; anything else
    // is refused rather than guessed.
    let shown_to = match answer(&answers, "for") {
        "" | "everyone" => Ok(None),
        other => other.parse::<i64>().map(Some),
    };
    // Where a step shows and whether Next waits; a word that is not one of
    // the two is refused as a bad choice rather than guessed.
    let phase = Phase::from_word(answer(&answers, "phase"));
    // "all" (or nothing, when no sets exist yet) is every invite's.
    let in_set = match answer(&answers, "set") {
        "" | "all" => Ok(None),
        other => other.parse::<i64>().map(Some),
    };
    let extras = Extras {
        phase: phase.unwrap_or_default(),
        must_click: answer(&answers, "must_click") == "1",
        set_id: in_set.clone().unwrap_or(None),
    };
    // The set the page was showing, so the same set shows again.
    let viewed = answer(&answers, "view").to_string();
    let view_set: Option<i64> = viewed.parse().ok();
    let set_name = answer(&answers, "set_name").to_string();
    let (about, rules) = (
        answer(&answers, "about").to_string(),
        answer(&answers, "rules").to_string(),
    );
    let preset = answer(&answers, "preset").to_string();
    let file_text = answer(&answers, "file_text").to_string();
    let done = context
        .state
        .db
        .call(move |db| {
            Ok(match action.as_str() {
                "rules" => {
                    let before = welcome_rules::get(db)?;
                    match welcome_rules::set(db, &about, &rules)? {
                        Ok(()) => {
                            // What every new member is shown: a line in the log when
                            // it changed, with no text in it.
                            if welcome_rules::get(db)? != before {
                                record_admin_change(
                                    db,
                                    at,
                                    &who,
                                    Event::JoinRulesChanged,
                                    welcome_rules::LOG_SUBJECT,
                                    None,
                                    from,
                                )?;
                            }
                            "notice=rules_saved".to_string()
                        }
                        Err(problem) => format!("problem={}", problem.code()),
                    }
                }
                "add" | "save" if shown_to.is_err() => "problem=app".to_string(),
                "add" | "save" if phase.is_none() => "problem=app".to_string(),
                "add" | "save" if in_set.is_err() => "problem=set".to_string(),
                "set_add" => match welcome::add_set(db, &set_name)? {
                    Ok(_) => "notice=set_added".to_string(),
                    Err(problem) => format!("problem={}", problem.code()),
                },
                "set_rename" => match welcome::rename_set(db, id, &set_name)? {
                    Ok(true) => "notice=saved".to_string(),
                    Ok(false) => "notice=gone".to_string(),
                    Err(problem) => format!("problem={}", problem.code()),
                },
                "set_delete" => match welcome::remove_set(db, id)? {
                    Ok(true) => "notice=deleted".to_string(),
                    Ok(false) => "notice=gone".to_string(),
                    Err(problem) => format!("problem={}", problem.code()),
                },
                "add" => match welcome::add_with(
                    db,
                    &title,
                    &body,
                    &label,
                    &url,
                    shown_to.clone().unwrap_or(None),
                    extras,
                )? {
                    Ok(_) => "notice=added".to_string(),
                    Err(problem) => format!("problem={}", problem.code()),
                },
                "save" => match welcome::change_with(
                    db,
                    id,
                    &title,
                    &body,
                    &label,
                    &url,
                    shown_to.clone().unwrap_or(None),
                    extras,
                )? {
                    Ok(true) => "notice=saved".to_string(),
                    Ok(false) => "notice=gone".to_string(),
                    Err(problem) => format!("problem={}", problem.code()),
                },
                "preset" => {
                    let Some(preset) = welcome_presets::get(&preset) else {
                        return Ok("problem=title".to_string());
                    };
                    let Ok(app) = shown_to.clone() else {
                        return Ok("problem=app".to_string());
                    };
                    if preset.for_app && app.is_none() {
                        return Ok("problem=app".to_string());
                    }
                    let extras = Extras {
                        phase: preset.phase,
                        must_click: false,
                        set_id: view_set,
                    };
                    match welcome::add_with(
                        db,
                        preset.title,
                        preset.body,
                        "",
                        "",
                        app.filter(|_| preset.for_app),
                        extras,
                    )? {
                        Ok(_) => "notice=added".to_string(),
                        Err(problem) => format!("problem={}", problem.code()),
                    }
                }
                "starter" => {
                    let there = welcome::list(db)?;
                    let mut problem = None;
                    for key in welcome_presets::STARTER {
                        let Some(preset) = welcome_presets::get(key) else {
                            continue;
                        };
                        if there.iter().any(|step| {
                            step.title == preset.title
                                && step.phase == preset.phase
                                && step.set_id == view_set
                        }) {
                            continue;
                        }
                        let extras = Extras {
                            phase: preset.phase,
                            must_click: false,
                            set_id: view_set,
                        };
                        if let Err(found) =
                            welcome::add_with(db, preset.title, preset.body, "", "", None, extras)?
                        {
                            problem = Some(found);
                            break;
                        }
                    }
                    match problem {
                        None => "notice=starter".to_string(),
                        Some(problem) => format!("problem={}", problem.code()),
                    }
                }
                "import" => {
                    let transaction = db.transaction()?;
                    match welcome::import(&transaction, &file_text)? {
                        Ok(count) => {
                            transaction.commit()?;
                            format!("notice=loaded&n={count}")
                        }
                        Err(problem) => format!("problem={}", problem.code()),
                    }
                }
                "up" | "down" => {
                    welcome::shift(db, id, action == "up")?;
                    String::new()
                }
                "delete" => {
                    if welcome::remove(db, id)? {
                        "notice=deleted".to_string()
                    } else {
                        "notice=gone".to_string()
                    }
                }
                _ => String::new(),
            })
        })
        .await;
    let view = viewed.parse::<i64>().ok().map_or(View::Standard, View::Set);
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(query) => redirect(&address(view, &query)),
    }
}

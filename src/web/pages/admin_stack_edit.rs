//! Editing a stack (containers C3, spec section 9): the editor makes a
//! draft (memory only), the review shows the changes, powers, SELinux
//! warnings and Ghostship's own checks run here as a preview, and the write
//! sends the draft with the marks it expects. The editor is a plain form;
//! `static/stack-editor.js` only adds line numbers and growth.

use axum::response::Response;
use ghostship_proto::stacks::check::{stack_name_ok, stack_name_reserved};
use ghostship_proto::stacks::files::selinux_warnings;
use ghostship_proto::stacks::{
    FolderRole, MAX_STACK_FILES, MAX_WRITE_BYTES, StackFile, StackKind, StackPlace, WarningKind,
};
use maud::{Markup, html};

use crate::machines;
use crate::machines::bulk;
use crate::stacks::drafts::{self, Draft};
use crate::stacks::review::{self, Line, place_from_query};
use crate::stacks::store::Source;
use crate::stacks::words;
use crate::web::confirm::Confirmed;
use crate::web::pages::admin_stack::{Loaded, back, load, log, place_fields};
use crate::web::pages::common::{
    ADMIN_STACK_EDIT, ADMIN_STACK_NEW, ADMIN_STACK_REVIEW, ADMIN_STACK_WRITE, MACHINES,
    MACHINES_BULK, redirect,
};
use crate::web::pages::machines_stacks::stack_address;
use crate::web::ui::{Ui, hidden_field, page_titled};
use crate::web::{Context, Posted};

/// The most an editor form may send: the stack's text, encoded.
pub const EDIT_FORM_BYTES: usize = 4 * MAX_WRITE_BYTES;

fn editor_script() -> Markup {
    html! { script src=(crate::web::assets::STACK_EDITOR_SCRIPT_PATH) defer {} }
}

fn textarea(id: &str, name: &str, label: &str, text: &str) -> Markup {
    let rows = text.lines().count().clamp(6, 40);
    html! {
        div.field {
            label for=(id) { (label) }
            textarea.text-input.stack-editor id=(id) name=(name) rows=(rows) spellcheck="false" autocapitalize="off" autocomplete="off" wrap="off" { (text) }
        }
    }
}

/// `name` and `text`: what the new file starts with (Add pod's `.pod`).
fn new_file_fields(name: &str, text: &str) -> Markup {
    html! {
        fieldset.stack-new-file {
            legend { (words::ADD_FILE) }
            div.field {
                label for="new-file-name" { (words::FILE_NAME_LABEL) }
                p.hint #new-file-hint { (words::FILE_NAME_HINT) }
                input.text-input #new-file-name type="text" name="new-name" value=(name) maxlength="64" autocomplete="off" aria-describedby="new-file-hint";
            }
            (textarea("new-file-text", "new-text", words::ADD_FILE_TEXT, text))
        }
    }
}

/// The editor: one text box per file, a file can be removed or added.
/// `extra`: more hidden fields (Convert passes its own).
pub(crate) fn editor_form(
    machine: &str,
    place: &StackPlace,
    files: &[StackFile],
    marks: &[ghostship_proto::stacks::StackFileMark],
    extra: Markup,
) -> Markup {
    html! {
        form.stack-edit method="post" action=(ADMIN_STACK_EDIT) {
            (place_fields(machine, place))
            (extra)
            @for (index, file) in files.iter().enumerate() {
                @let mark = marks.iter().find(|mark| mark.name == file.name).map_or("", |mark| mark.hmac.as_str());
                fieldset.stack-file {
                    legend { code { (file.name) } }
                    input type="hidden" name=(format!("file-name-{index}")) value=(file.name);
                    input type="hidden" name=(format!("file-mark-{index}")) value=(mark);
                    (textarea(&format!("file-text-{index}"), &format!("file-text-{index}"), &words::file_text(&file.name), &file.text))
                    span.checkbox-row {
                        input type="checkbox" id=(format!("file-remove-{index}")) name=(format!("file-remove-{index}")) value="yes";
                        label for=(format!("file-remove-{index}")) { (words::REMOVE_FILE) }
                    }
                }
            }
            (new_file_fields("", ""))
            button.button type="submit" { (words::REVIEW) }
        }
        (editor_script())
    }
}

/// `GET /admin/stack/edit?…`: one text box per file.
pub async fn edit(who: crate::auth::TwoStepAdminSession, context: Context) -> Response {
    let Some((machine, place)) = place_from_query(|name| context.query.get(name)) else {
        return crate::web::pages::not_found::missing(&context).await;
    };
    let loaded = match load(&context, who.account_id(), machine, place).await {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    if !loaded.can_change() || !loaded.allows("stack_read") {
        return back(
            &loaded.machine.id,
            &loaded.place,
            false,
            words::WRITE_OFF.to_string(),
        );
    }
    let hub = machines::Hub::new(context.state.db.clone());
    let files = match hub.stack_files(&loaded.machine.id, &loaded.place).await {
        Ok(files) => files,
        Err(answer) => {
            let (ok, said) = crate::machines::words::answer(&answer);
            return back(&loaded.machine.id, &loaded.place, ok, said);
        }
    };
    log(
        &context,
        who.as_admin(),
        &loaded.machine.id,
        words::log_read(loaded.shown_name()),
    )
    .await;
    let marks = loaded.marks();
    let ui = Ui::current();
    let title = crate::machines::words::titled(
        words::EDIT,
        words::stack_heading(loaded.shown_name(), &loaded.machine.name),
    );
    let main = html! {
        h1 { (title) }
        // A file the host has and couldn't hand over.
        @for warning in loaded.summary.iter().flat_map(|summary| &summary.warnings) {
            @if warning.kind == WarningKind::Unsupported && warning.file == ".env" {
                p.notice role="note" { (machines::words::about(&warning.file, &warning.detail)) }
            }
        }
        (editor_form(&loaded.machine.id, &loaded.place, &files, &marks, html! {}))
        (editor_script())
    };
    page_titled(&ui, &title, false, main)
}

fn too_big(files: &[StackFile]) -> bool {
    files
        .iter()
        .map(|file| file.name.len() + file.text.len())
        .sum::<usize>()
        > MAX_WRITE_BYTES
        || files.len() > MAX_STACK_FILES
}

/// Text as typed in a browser: its line ends made plain.
fn typed(text: &str) -> String {
    text.replace("\r\n", "\n")
}

pub(crate) fn problem_page(title: &str, said: &str) -> Response {
    let ui = Ui::current();
    let main = html! {
        h1 { (title) }
        p.notice.notice-important role="alert" { (said) }
    };
    page_titled(&ui, title, true, main)
}

/// `POST /admin/stack/edit`: the edited files become a draft; then review.
pub async fn make_draft(
    who: crate::auth::TwoStepAdminSession,
    Confirmed(posted): Confirmed,
) -> Response {
    let Posted { context, answers } = posted;
    let Some((machine, place)) = place_from_query(|name| answers.get(name)) else {
        return redirect(MACHINES);
    };
    let loaded = match load(&context, who.account_id(), machine, place).await {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    if !loaded.can_change() || !loaded.allows("stack_read") {
        return back(
            &loaded.machine.id,
            &loaded.place,
            false,
            words::WRITE_OFF.to_string(),
        );
    }
    let mut files = Vec::new();
    let mut remove = Vec::new();
    let mut expect = Vec::new();
    for index in 0..MAX_STACK_FILES {
        let Some(name) = answers.get(&format!("file-name-{index}")) else {
            break;
        };
        if let Some(mark) = answers
            .get(&format!("file-mark-{index}"))
            .filter(|mark| !mark.is_empty())
        {
            expect.push(ghostship_proto::stacks::StackFileMark {
                name: name.to_string(),
                hmac: mark.to_string(),
            });
        }
        if answers.get(&format!("file-remove-{index}")) == Some("yes") {
            remove.push(name.to_string());
            continue;
        }
        files.push(StackFile {
            name: name.to_string(),
            text: typed(answers.get(&format!("file-text-{index}")).unwrap_or("")),
        });
    }
    let new_name = answers.get("new-name").unwrap_or("").trim();
    if !new_name.is_empty() {
        files.push(StackFile {
            name: new_name.to_string(),
            text: typed(answers.get("new-text").unwrap_or("")),
        });
    }
    if too_big(&files) {
        return problem_page(words::EDIT, words::TOO_BIG);
    }
    // What the machine has now, for the diff (the marks from the editor
    // decide whether the write may go ahead).
    let hub = machines::Hub::new(context.state.db.clone());
    let before = hub
        .stack_files(&loaded.machine.id, &loaded.place)
        .await
        .unwrap_or_default();
    let draft = Draft {
        template: None,
        account: who.account_id().get(),
        machine: loaded.machine.id.clone(),
        place: loaded.place.clone(),
        before,
        files,
        remove,
        expect,
        source: if answers.get("source") == Some("convert") {
            Source::Convert
        } else {
            Source::Hand
        },
        stop_first: answers
            .all("stop-first")
            .filter(|name| crate::machines::words::container_name_ok(name))
            .take(64)
            .map(str::to_string)
            .collect(),
        git: None,
    };
    match drafts::keep(draft) {
        Some(token) => redirect(&[ADMIN_STACK_REVIEW, "?draft=", &token].concat()),
        None => problem_page(words::EDIT, words::DRAFT_GONE),
    }
}

/// `GET /admin/stack/new?machine=…`
pub async fn new_form(who: crate::auth::TwoStepAdminSession, context: Context) -> Response {
    let machine = context.query.get("machine").unwrap_or("").to_string();
    // Add pod (C5 Task 2b) starts the new stack with a `.pod` file.
    let starter = if context.query.get("starter") == Some("pod") {
        (
            crate::machines::words::POD_STARTER_FILE.to_string(),
            crate::machines::words::POD_STARTER_TEXT.to_string(),
        )
    } else {
        (String::new(), String::new())
    };
    new_form_with(&who, &context, machine, &starter.0, &starter.1).await
}

/// The new-stack page with its first file filled in (Add pod, and Add
/// container's `.container` file, C5 Tasks 2b and 4).
pub async fn new_form_with(
    who: &crate::auth::TwoStepAdminSession,
    context: &Context,
    machine: String,
    file_name: &str,
    file_text: &str,
) -> Response {
    let place = StackPlace {
        kind: StackKind::Quadlet,
        role: FolderRole::Stacks,
        folder: 0,
        name: "new".into(),
    };
    let loaded = match load(context, who.account_id(), machine, place).await {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    let ui = Ui::current();
    let title = crate::machines::words::titled(words::NEW_STACK, &loaded.machine.name);
    if !loaded.can_change() {
        return problem_page(&title, words::WRITE_OFF);
    }
    let main = html! {
        h1 { (title) }
        form.stack-edit method="post" action=(ADMIN_STACK_NEW) {
            (hidden_field("machine", &loaded.machine.id))
            div.field {
                label for="stack-name" { (words::NAME_LABEL) }
                p.hint #stack-name-hint { (words::NAME_HINT) }
                input.text-input #stack-name type="text" name="name" maxlength="40" required pattern="[a-z0-9][a-z0-9_\\-]{0,39}" autocomplete="off" aria-describedby="stack-name-hint";
            }
            fieldset {
                legend { (words::KIND_LABEL) }
                // Compose stacks only where Docker runs them; quadlets
                // everywhere else (Podman under systemd).
                @if loaded.engine == ghostship_proto::stacks::Engine::Docker {
                    span.checkbox-row {
                        input #kind-compose type="radio" name="kind" value="compose" checked;
                        label for="kind-compose" { (words::KIND_COMPOSE) }
                    }
                } @else {
                    span.checkbox-row {
                        input #kind-quadlet type="radio" name="kind" value="quadlet" checked;
                        label for="kind-quadlet" { (words::KIND_QUADLET) }
                    }
                }
            }
            (new_file_fields(file_name, file_text))
            button.button type="submit" { (words::REVIEW) }
        }
        (editor_script())
    };
    page_titled(&ui, &title, false, main)
}

/// `POST /admin/stack/new`: a draft for a new stack; then review.
pub async fn new_post(
    who: crate::auth::TwoStepAdminSession,
    Confirmed(posted): Confirmed,
) -> Response {
    let Posted { context, answers } = posted;
    let name = answers.get("name").unwrap_or("").trim().to_string();
    if !stack_name_ok(&name) || stack_name_reserved(&name) {
        return problem_page(words::NEW_STACK, words::BAD_NAME);
    }
    let kind = if answers.get("kind") == Some("compose") {
        StackKind::Compose
    } else {
        StackKind::Quadlet
    };
    let place = StackPlace {
        kind,
        role: if kind == StackKind::Compose {
            FolderRole::ComposeStacks
        } else {
            FolderRole::Stacks
        },
        folder: 0,
        name,
    };
    let machine = answers.get("machine").unwrap_or("").to_string();
    let loaded = match load(&context, who.account_id(), machine, place).await {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    if !loaded.can_change() {
        return problem_page(words::NEW_STACK, words::WRITE_OFF);
    }
    let file_name = answers.get("new-name").unwrap_or("").trim();
    let files = if file_name.is_empty() {
        Vec::new()
    } else {
        vec![StackFile {
            name: file_name.to_string(),
            text: typed(answers.get("new-text").unwrap_or("")),
        }]
    };
    if too_big(&files) {
        return problem_page(words::NEW_STACK, words::TOO_BIG);
    }
    let draft = Draft {
        template: None,
        account: who.account_id().get(),
        machine: loaded.machine.id.clone(),
        place: loaded.place.clone(),
        before: Vec::new(),
        // An existing stack of that name: its marks, so a clash is refused.
        expect: loaded.marks(),
        files,
        remove: Vec::new(),
        source: Source::Hand,
        stop_first: Vec::new(),
        git: None,
    };
    match drafts::keep(draft) {
        Some(token) => redirect(&[ADMIN_STACK_REVIEW, "?draft=", &token].concat()),
        None => problem_page(words::NEW_STACK, words::DRAFT_GONE),
    }
}

/// The checks Ghostship runs before writing, run here as a preview.
/// `draft.files` is the whole stack as it will be (removed files left out),
/// the set Ghostship checks.
fn refusal(draft: &Draft, loaded: &Loaded) -> Option<String> {
    loaded.refusal(&draft.files)
}

fn changed(draft: &Draft) -> Vec<&StackFile> {
    draft
        .files
        .iter()
        .filter(|file| {
            draft
                .before
                .iter()
                .find(|old| old.name == file.name)
                .is_none_or(|old| old.text != file.text)
        })
        .collect()
}

fn diff_table(lines: &[Line]) -> Markup {
    html! {
        div.stack-diff tabindex="0" {
            @for line in lines {
                @match line {
                    Line::Same(text) => div { span.diff-sign aria-hidden="true" { (crate::machines::words::SPACE) } (text) },
                    Line::Added(text) => ins { span.visually-hidden { (words::ADDED) (crate::machines::words::COLON) } span.diff-sign aria-hidden="true" { "+" } (text) },
                    Line::Removed(text) => del { span.visually-hidden { (words::REMOVED) (crate::machines::words::COLON) } span.diff-sign aria-hidden="true" { "-" } (text) },
                    Line::Folded(count) => div.diff-folded { (words::same_lines(*count)) },
                }
            }
        }
    }
}

fn draft_gone() -> Response {
    problem_page(words::REVIEW, words::DRAFT_GONE)
}

/// `GET /admin/stack/review?draft=…`
pub async fn review_page(who: crate::auth::TwoStepAdminSession, context: Context) -> Response {
    let token = context.query.get("draft").unwrap_or("");
    let Some(draft) = drafts::peek(token, who.account_id().get()) else {
        return draft_gone();
    };
    let loaded = match load(
        &context,
        who.account_id(),
        draft.machine.clone(),
        draft.place.clone(),
    )
    .await
    {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    let ui = Ui::current();
    let title = words::review_heading(&draft.place.name, &loaded.machine.name);
    let changes = changed(&draft);
    let refused = refusal(&draft, &loaded);
    let powers: Vec<String> = draft
        .files
        .iter()
        .flat_map(|file| {
            review::powers(file)
                .iter()
                .map(|power| words::power(&file.name, power))
                .collect::<Vec<_>>()
        })
        .chain(
            review::over_engine_data(draft.place.kind, &draft.place.name, &draft.files)
                .iter()
                .map(|(file, folder)| words::over_engine_data(file, folder)),
        )
        .collect();
    let selinux: Vec<String> = if loaded.selinux == Some(true) {
        draft
            .files
            .iter()
            .flat_map(|file| selinux_warnings(&file.name, draft.place.kind, &file.text))
            .map(|warning| match warning.kind {
                WarningKind::SelinuxSystemFolder => {
                    words::selinux_system(&warning.file, &warning.detail)
                }
                _ => words::selinux_no_label(&warning.file, &warning.detail),
            })
            .collect()
    } else {
        Vec::new()
    };
    let nothing = changes.is_empty() && draft.remove.is_empty();
    // A version from Git: where it came from, and that nothing is deployed
    // until it is approved.
    let git_note = match &draft.git {
        Some(version) => {
            let id = version.source;
            context
                .state
                .db
                .read(move |db| crate::stacks::git::by_id(db, id))
                .await
                .ok()
                .flatten()
                .map(|source| words::git_first_review(&source.repository.shown()))
        }
        None => None,
    };
    let main = html! {
        h1 { (title) }
        @if context.query.get("made") == Some("yes") {
            div.notice role="status" { p { (words::TEMPLATE_MADE_PASSWORDS) } }
        }
        @if let Some(note) = &git_note { p.notice role="note" { (note) } }
        @if nothing { p { (words::NO_CHANGES) } }
        @for file in &changes {
            section.stack-file {
                h2 { code { (file.name) } }
                @let old = draft.before.iter().find(|old| old.name == file.name);
                @if old.is_none() { p.muted { (words::NEW_FILE) } }
                (diff_table(&review::diff(old.map_or("", |old| old.text.as_str()), &file.text)))
            }
        }
        @for name in &draft.remove {
            section.stack-file {
                h2 { code { (name) } }
                p.muted { (words::FILE_GONE) }
            }
        }
        @if !powers.is_empty() {
            h2 { (words::POWERS_HEADING) }
            ul.plain-list { @for power in &powers { li.stack-warning { (power) } } }
        }
        @if !selinux.is_empty() {
            h2 { (words::WARNINGS) }
            ul.plain-list { @for line in &selinux { li.stack-warning { (line) } } }
        }
        @if let Some(refused) = &refused {
            h2 { (words::CHECKS_HEADING) }
            p.notice.notice-important role="alert" { (refused) }
        } @else if draft.git.is_some() && loaded.can_change() {
            form.stack-buttons method="post" action=(crate::web::pages::common::ADMIN_STACK_GIT_APPROVE) {
                (hidden_field("draft", token))
                button.button type="submit" { (words::GIT_APPROVE) }
            }
        } @else if !nothing && loaded.can_change() {
            form.stack-buttons method="post" action=(ADMIN_STACK_WRITE) {
                (hidden_field("draft", token))
                button.button type="submit" name="deploy" value="yes" { (words::WRITE_DEPLOY) }
                button.button.button-secondary type="submit" name="deploy" value="no" { (words::WRITE_ONLY) }
            }
        }
        p { a href=(stack_address(&loaded.machine.id, &loaded.place)) { (words::CANCEL) } }
    };
    page_titled(&ui, &title, refused.is_some(), main)
}

/// `POST /admin/stack/write`: sends the draft, once. The two-factor code or
/// a passkey each time (#514).
pub async fn write(
    who: crate::auth::TwoStepAdminSession,
    crate::web::confirm::HighRisk(posted): crate::web::confirm::HighRisk,
) -> Response {
    let Posted { context, answers } = posted;
    let Some(draft) = drafts::take(answers.get("draft").unwrap_or(""), who.account_id().get())
    else {
        return draft_gone();
    };
    let deploy = answers.get("deploy") == Some("yes");
    let sent = match deploy {
        // #686: a deploy goes on its own page, which shows how far it is.
        true => match watched(&context, &who, &draft).await {
            Ok(Some(page)) => return page,
            // Too many runs are kept already: sent as it always was.
            Ok(None) => send(&context, &who, draft, deploy, false).await,
            Err(response) => Err(response),
        },
        false => send(&context, &who, draft, deploy, false).await,
    };
    match sent {
        Ok(sent) => back(&sent.machine, &sent.place, sent.ok, sent.said),
        Err(response) => response,
    }
}

/// How a draft's write went.
pub(crate) struct Sent {
    pub machine: String,
    pub place: StackPlace,
    pub ok: bool,
    pub said: String,
}

/// The checks again, as a draft is sent: the stack still there, writing
/// still on, the files passing. `Err` is the page to show instead.
#[allow(clippy::result_large_err)]
async fn ready(
    context: &Context,
    who: &crate::auth::TwoStepAdminSession,
    draft: &Draft,
    deploy: bool,
    put_back_on_failure: bool,
) -> Result<(Loaded, bulk::Save), Response> {
    let loaded: Loaded = load(
        context,
        who.account_id(),
        draft.machine.clone(),
        draft.place.clone(),
    )
    .await?;
    if !loaded.can_change() {
        return Err(back(
            &loaded.machine.id,
            &loaded.place,
            false,
            words::WRITE_OFF.to_string(),
        ));
    }
    if let Some(refused) = refusal(draft, &loaded) {
        return Err(back(&loaded.machine.id, &loaded.place, false, refused));
    }
    let files: Vec<StackFile> = changed(draft).into_iter().cloned().collect();
    let names: Vec<String> = files
        .iter()
        .map(|file| file.name.clone())
        .chain(draft.remove.iter().cloned())
        .collect();
    let save = bulk::Save {
        request: crate::machines::asks::StackWrite {
            place: draft.place.clone(),
            files,
            remove: draft.remove.clone(),
            expect: draft.expect.clone(),
            deploy,
            put_back_on_failure,
        },
        // A converted project's old containers stop first, when ticked
        // (kept, not removed); a refusal stops the write.
        stop_first: match loaded.allows("stop") {
            true => draft.stop_first.clone(),
            false => Vec::new(),
        },
        source: draft.source,
        template: draft.template.clone(),
        names,
    };
    Ok((loaded, save))
}

/// "Save and deploy" as a run, on the page that shows how far it is; `None`
/// when too many runs are kept already.
#[allow(clippy::result_large_err)]
async fn watched(
    context: &Context,
    who: &crate::auth::TwoStepAdminSession,
    draft: &Draft,
) -> Result<Option<Response>, Response> {
    let (loaded, save) = ready(context, who, draft, true, false).await?;
    let pick = bulk::Pick {
        machine: loaded.machine.id.clone(),
        container: draft.place.name.clone(),
        refused: None,
    };
    let job = bulk::Job::Deploy(Box::new(bulk::Deploy {
        place: draft.place.clone(),
        shown: loaded.shown_name().to_string(),
        word: "deploy",
        expect: draft.expect.clone(),
        by: Some(who.account_id().get()),
        save: Some(Box::new(save)),
    }));
    let token = bulk::start(
        machines::Hub::new(context.state.db.clone()),
        context.state.db.clone(),
        who.as_admin(),
        context.from,
        job,
        vec![pick],
        Some(stack_address(&loaded.machine.id, &draft.place)),
    );
    Ok(token.map(|token| redirect(&[MACHINES_BULK, "?run=", &token].concat())))
}

/// Sends a draft to the machine and waits for it: the checks again, the old
/// compose containers stopped when ticked, the write, the note and the log
/// line. `Err` is a page to show instead (the stack gone, writing switched
/// off, the checks refusing).
#[allow(clippy::result_large_err)]
pub(crate) async fn send(
    context: &Context,
    who: &crate::auth::TwoStepAdminSession,
    draft: Draft,
    deploy: bool,
    put_back_on_failure: bool,
) -> Result<Sent, Response> {
    let admin = who.as_admin();
    let (loaded, save) = ready(context, who, &draft, deploy, put_back_on_failure).await?;
    let hub = machines::Hub::new(context.state.db.clone());
    let account = Some(who.account_id().get());
    let done = bulk::save(&hub, &context.state.db, &loaded.machine.id, &save, account)
        .await
        .map_err(|why| back(&loaded.machine.id, &draft.place, false, why))?;
    let (ok, said) = match done {
        Ok(done) => (
            done.ok,
            crate::web::pages::admin_stack::with_output(&done.message, &done.output),
        ),
        Err(answer) => crate::machines::words::answer(&answer),
    };
    let names = save.names;
    let action = if deploy {
        words::LOG_WRITE_AND_DEPLOY
    } else {
        words::LOG_WRITE
    };
    let what = words::log_write(
        action,
        &draft.place.name,
        &names,
        said.lines().next().unwrap_or(""),
    );
    log(context, admin, &loaded.machine.id, what).await;
    Ok(Sent {
        machine: loaded.machine.id,
        place: draft.place,
        ok,
        said,
    })
}

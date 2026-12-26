//! One stack's page (containers C3, spec section 9): its files (with the
//! host's own `stack_read`), services, warnings and the buttons that
//! change it. Two-step only; a Co-Admin can't open the Admin's machines.
//! Opening it, every action and every write is logged, never any text.

use axum::response::Response;
use ghostship_proto::stacks::{
    FEATURE_STACK_FILES, StackAction, StackFile, StackFileMark, StackPlace, StackSummary,
    WarningKind,
};
use maud::{Markup, html};

use crate::auth::{AccountId, AdminSession, Event, TwoStepAdminSession, record_admin_change};
use crate::machines::{self, Machine, bulk};
use crate::stacks::drafts::{self, Draft};
use crate::stacks::review::{self, CONTAINERS_ONLY, place_from_query, place_to_show};
use crate::stacks::store::{self, Source, kind_word, role_word};
use crate::stacks::words;
use crate::web::confirm::{Confirmed, HighRisk};
use crate::web::pages::common::{
    ADMIN_STACK_ACT, ADMIN_STACK_EDIT, ADMIN_STACK_FIX_Z, ADMIN_STACK_REVIEW, MACHINES,
    MACHINES_BULK, MACHINES_ONE, owner_only, redirect, server_error,
};
use crate::web::pages::machines_stacks::stack_address;
use crate::web::ui::{Ui, hidden_field, page_titled};
use crate::web::{Context, Posted};

/// A stack and what its page needs, as stored.
pub(crate) struct Loaded {
    pub machine: Machine,
    pub place: StackPlace,
    pub summary: Option<StackSummary>,
    pub selinux: Option<bool>,
    pub engine: ghostship_proto::stacks::Engine,
    pub source: Option<String>,
    /// The app template it was made from, when Bottleship wrote it from one.
    pub template: Option<String>,
    /// Every container's host folder mounts on the machine: (container, folder).
    pub mounts: Vec<(String, String)>,
    /// The folders a stack may mount there besides its own.
    pub bind_roots: Vec<String>,
}

impl Loaded {
    pub fn allows(&self, word: &str) -> bool {
        self.machine.allowed.iter().any(|given| given == word)
    }

    /// What the machine allows a stack's files: the same checks Ghostship
    /// runs, for the preview.
    /// The checks Ghostship runs before writing, run here as a preview on
    /// the whole stack as it will be. Gives why it would be refused.
    pub fn refusal(&self, files: &[StackFile]) -> Option<String> {
        let limits = self.limits();
        let checked = match self.place.kind {
            ghostship_proto::stacks::StackKind::Quadlet => {
                ghostship_proto::stacks::check::check_quadlet_files(files, &limits)
            }
            ghostship_proto::stacks::StackKind::Compose => {
                ghostship_proto::stacks::check::check_compose_files(files, &limits)
            }
        };
        checked.err().map(|refused| refused.words())
    }

    pub fn limits(&self) -> ghostship_proto::stacks::powers::Limits {
        ghostship_proto::stacks::powers::Limits::new(&self.machine.allowed, &self.bind_roots)
            .for_stack(&self.place.name)
    }

    /// Whether Bottleship may change this stack: its own folder, not
    /// protected, `stack_write` allowed and a Ghostship that knows how.
    pub fn can_change(&self) -> bool {
        // Compose stacks run through the Docker helper: Docker only (on
        // Podman they are converted to quadlets).
        // An older Ghostship without the helper doesn't list compose_deploy.
        let engine_ok = self.place.kind != ghostship_proto::stacks::StackKind::Compose
            || (self.engine == ghostship_proto::stacks::Engine::Docker
                && self
                    .machine
                    .features
                    .iter()
                    .any(|word| word == ghostship_proto::stacks::FEATURE_COMPOSE_DEPLOY));
        engine_ok
            && self.place.role.writable()
            && self
                .summary
                .as_ref()
                .is_none_or(|summary| !summary.protected)
            && ghostship_proto::stacks::powers::writes_stacks(&self.machine.allowed)
            && self
                .machine
                .features
                .iter()
                .any(|word| word == FEATURE_STACK_FILES)
    }

    /// The marks a write expects: every file as last listed.
    pub fn marks(&self) -> Vec<StackFileMark> {
        self.summary
            .as_ref()
            .map(|summary| {
                summary
                    .files
                    .iter()
                    .map(|file| StackFileMark {
                        name: file.name.clone(),
                        hmac: file.hmac.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Whether this compose stack can be converted here: Podman, the text
    /// readable, and a new quadlet stack writable.
    pub fn can_convert(&self) -> bool {
        self.place.kind == ghostship_proto::stacks::StackKind::Compose
            && self.engine == ghostship_proto::stacks::Engine::Podman
            && self.allows("stack_read")
            && ghostship_proto::stacks::powers::writes_stacks(&self.machine.allowed)
            && self
                .machine
                .features
                .iter()
                .any(|word| word == FEATURE_STACK_FILES)
    }

    pub fn shown_name(&self) -> &str {
        &self.place.name
    }
}

/// Loads a stack for `account`: `None` (as a response) when the address is
/// wrong, the machine is unknown, or a Co-Admin asks for the Admin's machine.
#[allow(clippy::result_large_err)]
pub(crate) async fn load(
    context: &Context,
    account: AccountId,
    machine: String,
    place: StackPlace,
) -> Result<Loaded, Response> {
    if crate::web::pages::admin_machines::owners_machine_for_co_admin(context, account, &machine)
        .await
        .unwrap_or(true)
    {
        return Err(owner_only(MACHINES));
    }
    let found = context
        .state
        .db
        .read(move |db| load_stored(db, &machine, place))
        .await;
    match found {
        Err(error) => Err(server_error(crate::auth::AuthError::Db(error))),
        Ok(None) => Err(crate::web::pages::not_found::missing(context).await),
        Ok(Some(loaded)) => Ok(loaded),
    }
}

/// What [`load`] reads, for a job with no request behind it (redeploying
/// from Git): no Co-Admin check, the caller decides who acts.
pub(crate) fn load_stored(
    db: &rusqlite::Connection,
    machine: &str,
    place: StackPlace,
) -> rusqlite::Result<Option<Loaded>> {
    let Some(found) = machines::get(db, machine)? else {
        return Ok(None);
    };
    let stored = store::get(db, machine)?;
    let source = store::source_of(db, machine, &place)?;
    let template = store::template_of(db, machine, &place)?;
    let mounts = machines::inventory::get(db, machine)?
        .map(|inventory| {
            inventory
                .containers
                .iter()
                .flat_map(|container| {
                    container
                        .mounts
                        .iter()
                        .filter(|mount| mount.kind == "bind")
                        .map(|mount| (container.name.clone(), mount.source.clone()))
                        .collect::<Vec<_>>()
                })
                .collect()
        })
        .unwrap_or_default();
    let summary = stored.as_ref().and_then(|stored| {
        stored
            .stacks
            .iter()
            .find(|stack| stack.place == place)
            .cloned()
    });
    Ok(Some(Loaded {
        machine: found,
        place,
        summary,
        selinux: stored.as_ref().and_then(|stored| stored.selinux),
        bind_roots: stored
            .as_ref()
            .map(|stored| stored.bind_roots.clone())
            .unwrap_or_default(),
        engine: stored.map_or(ghostship_proto::stacks::Engine::Unknown, |stored| {
            stored.engine
        }),
        source,
        template,
        mounts,
    }))
}

/// The hidden fields naming a stack in a form.
pub(crate) fn place_fields(machine: &str, place: &StackPlace) -> Markup {
    html! {
        (hidden_field("machine", machine))
        (hidden_field("kind", kind_word(place.kind)))
        (hidden_field("role", role_word(place.role)))
        (hidden_field("folder", &place.folder.to_string()))
        (hidden_field("name", &place.name))
    }
}

/// Writes one line to the activity log, under Stacks.
pub(crate) async fn log(context: &Context, admin: AdminSession, machine: &str, what: String) {
    let (from, at, machine) = (context.from, crate::web::now(), machine.to_string());
    let recorded = context
        .state
        .db
        .call(move |db| {
            let name = machines::get(db, &machine)?
                .map(|m| m.name)
                .unwrap_or_default();
            record_admin_change(
                db,
                at,
                &admin,
                Event::SettingChanged,
                words::LOG_SUBJECT,
                Some((&name, &what)),
                from,
            )
        })
        .await;
    if let Err(error) = recorded {
        crate::web::log_problem(&crate::auth::AuthError::Db(error));
    }
}

/// `page` with a stack's place in its address (the editor, for one).
pub(crate) fn page_address(page: &str, machine: &str, place: &StackPlace) -> String {
    let full = stack_address(machine, place);
    let query = full.split_once('?').map_or("", |(_, query)| query);
    [page, "?", query].concat()
}

/// Back to the stack's page with an answer shown once.
pub(crate) fn back(machine: &str, place: &StackPlace, ok: bool, said: String) -> Response {
    let token = machines::keep_answer(ok, said);
    redirect(&[&stack_address(machine, place), "&answer=", &token].concat())
}

/// An answer's words, then systemd's or docker compose's output lines.
pub(crate) fn with_output(message: &str, output: &[String]) -> String {
    if output.is_empty() {
        return message.to_string();
    }
    [message, "\n", &output.join("\n")].concat()
}

pub(crate) fn notice(context: &Context) -> Markup {
    let said = context.query.get("answer").and_then(machines::take_answer);
    html! {
        @if let Some((ok, said)) = said {
            @let (first, rest) = said.split_once('\n').unwrap_or((said.as_str(), ""));
            @if ok { p.notice role="status" { (first) } } @else { p.notice.notice-important role="status" { (first) } }
            @if !rest.is_empty() {
                details.stack-output open[!ok] {
                    summary { (words::OUTPUT) }
                    pre.stack-files tabindex="0" { code { (rest) } }
                }
            }
        }
    }
}

fn action_button(loaded: &Loaded, action: &str, label: &str, secondary: bool) -> Markup {
    html! {
        form.inline-form method="post" action=(ADMIN_STACK_ACT) {
            (place_fields(&loaded.machine.id, &loaded.place))
            (hidden_field("action", action))
            @if secondary {
                button.button.button-secondary type="submit" { (label) }
            } @else {
                button.button type="submit" { (label) }
            }
        }
    }
}

fn warning_line(
    loaded: &Loaded,
    files: Option<&[StackFile]>,
    warning: &ghostship_proto::stacks::StackWarning,
) -> Markup {
    let text = match warning.kind {
        WarningKind::SelinuxNoLabel => words::selinux_no_label(&warning.file, &warning.detail),
        WarningKind::SelinuxSystemFolder => words::selinux_system(&warning.file, &warning.detail),
        WarningKind::NameClash => words::name_clash(&warning.file, &warning.detail),
        WarningKind::Unsupported => crate::machines::words::about(&warning.file, &warning.detail),
    };
    let fix = warning.kind == WarningKind::SelinuxNoLabel && loaded.can_change();
    let shared =
        files.and_then(|files| review::shared_elsewhere(&warning.detail, files, &loaded.mounts));
    html! {
        li.stack-warning {
            (text)
            @if fix {
                form.inline-form method="post" action=(ADMIN_STACK_FIX_Z) {
                    (place_fields(&loaded.machine.id, &loaded.place))
                    (hidden_field("file", &warning.file))
                    (hidden_field("source", &warning.detail))
                    button.button.button-secondary type="submit" {
                        @match &shared {
                            Some(container) => (words::fix_shared(container)),
                            None => (words::WARN_FIX),
                        }
                    }
                }
            }
        }
    }
}

/// `GET /admin/stack?machine=…&kind=…&role=…&folder=…&name=…`
pub async fn show(who: TwoStepAdminSession, context: Context) -> Response {
    let Some((machine, place)) = place_to_show(|name| context.query.get(name)) else {
        return crate::web::pages::not_found::missing(&context).await;
    };
    let loaded = match load(&context, who.account_id(), machine, place).await {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    let ui = Ui::current();
    let title = words::stack_heading(loaded.shown_name(), &loaded.machine.name);
    let back_link = [
        MACHINES_ONE,
        "?id=",
        &crate::web::form::percent_encode(&loaded.machine.id),
        "&tab=stacks",
    ]
    .concat();
    if loaded.place.folder == CONTAINERS_ONLY {
        return containers_only(&context, &ui, &title, &loaded, &back_link);
    }
    let Some(summary) = loaded.summary.clone() else {
        let main = html! {
            h1 { (title) }
            (notice(&context))
            p { (words::NOT_FOUND) }
            // A removed stack's files are kept once: Undo puts them back
            // (Ghostship says so when there is nothing to put back).
            @if loaded.can_change() {
                p { (words::UNDO_REMOVED) }
                div.stack-buttons { (action_button(&loaded, "undo", words::UNDO, true)) }
            }
            p { a href=(back_link) { (crate::machines::words::TAB_STACKS) } }
        };
        return page_titled(&ui, &title, false, main);
    };
    // The text, only with the host's own stack_read; asked now, kept nowhere.
    let (files, files_problem) = if loaded.allows("stack_read") {
        let hub = machines::Hub::new(context.state.db.clone());
        match hub.stack_files(&loaded.machine.id, &loaded.place).await {
            Ok(files) => {
                log(
                    &context,
                    who.as_admin(),
                    &loaded.machine.id,
                    words::log_read(loaded.shown_name()),
                )
                .await;
                (Some(files), None)
            }
            Err(crate::machines::Answer::NotConnected) => {
                (None, Some(words::FILES_NOT_CONNECTED.to_string()))
            }
            Err(crate::machines::Answer::NoAnswer) => {
                (None, Some(words::FILES_NO_ANSWER.to_string()))
            }
            Err(answer) => (None, Some(crate::machines::words::answer(&answer).1)),
        }
    } else {
        (None, None)
    };
    let can_change = loaded.can_change();
    let git_section = crate::web::pages::admin_stack_git::section(&context, &loaded).await;
    let main = html! {
        h1 { (title) }
        (notice(&context))
        @if let Some(source) = &loaded.source { p.muted { (words::source(source)) } }
        // Made from an app template with an integration: one step to add it.
        @if let Some(app) = loaded
            .template
            .as_deref()
            .and_then(crate::stacks::templates::find)
            .filter(|app| app.integration.is_some())
        {
            p {
                a.button.button-secondary href=([
                    crate::web::pages::common::ADMIN_SUBDOMAIN_NEW,
                    "?kind=app&name=",
                    &crate::web::form::percent_encode(&app.name),
                ].concat()) { (words::template_add_app(&app.name)) }
            }
        }
        @if summary.protected {
            p.notice role="note" { (words::PROTECTED) }
        } @else if !loaded.place.role.writable() {
            p.notice role="note" { (words::VIEW_ONLY) }
        } @else if !ghostship_proto::stacks::powers::writes_stacks(&loaded.machine.allowed) {
            p.notice role="note" { (words::WRITE_OFF) }
        } @else {
            p.notice role="note" { (words::WRITE_IS_ROOT) }
        }
        @if can_change {
            div.stack-buttons {
                (action_button(&loaded, "deploy", words::DEPLOY, false))
                (action_button(&loaded, "start", words::START, true))
                (action_button(&loaded, "stop", words::STOP, true))
                (action_button(&loaded, "restart", words::RESTART, true))
                @if loaded.allows("stack_read") {
                    a.button.button-secondary href=(page_address(ADMIN_STACK_EDIT, &loaded.machine.id, &loaded.place)) { (words::EDIT) }
                }
                @if summary.previous { (action_button(&loaded, "undo", words::UNDO, true)) }
                // Asked here, so the change itself asks for the code once.
                details.stack-remove {
                    summary.button.button-secondary { (words::REMOVE) }
                    p { (words::REMOVE_CONFIRM) }
                    form method="post" action=(ADMIN_STACK_ACT) {
                        (place_fields(&loaded.machine.id, &loaded.place))
                        (hidden_field("action", "remove"))
                        (hidden_field("confirm", "yes"))
                        button.button type="submit" { (words::REMOVE_YES) }
                    }
                }
            }
        }
        @if loaded.can_convert() {
            p { a.button.button-secondary href=(page_address(crate::web::pages::common::ADMIN_STACK_CONVERT, &loaded.machine.id, &loaded.place)) { (words::CONVERT_BUTTON) } }
        }
        @if loaded.allows("stack_read") && loaded.summary.is_some() {
            p { a.button.button-secondary href=(page_address(crate::web::pages::common::ADMIN_STACK_COPY, &loaded.machine.id, &loaded.place)) { (words::COPY_BUTTON) } }
            p { a.button.button-secondary href=(page_address(crate::web::pages::common::ADMIN_STACK_TEMPLATE, &loaded.machine.id, &loaded.place)) { (words::TEMPLATE_FROM_BUTTON) } }
        }
        @let private_shared = files
            .as_deref()
            .map(|files| review::private_but_shared(files, &loaded.mounts))
            .unwrap_or_default();
        @if !summary.warnings.is_empty() || !private_shared.is_empty() {
            h2 { (words::WARNINGS) }
            ul.plain-list {
                @for warning in &summary.warnings {
                    (warning_line(&loaded, files.as_deref(), warning))
                }
                @for (file, source, other) in &private_shared {
                    li.stack-warning {
                        (words::selinux_private_shared(file, source, other))
                        @if loaded.can_change() {
                            form.inline-form method="post" action=(ADMIN_STACK_FIX_Z) {
                                (place_fields(&loaded.machine.id, &loaded.place))
                                (hidden_field("file", file))
                                (hidden_field("source", source))
                                button.button.button-secondary type="submit" {
                                    (words::fix_private_shared(other))
                                }
                            }
                        }
                    }
                }
            }
        }
        // C6 Task 6: the stack's containers' logs in one list (Dozzle's "All logs").
        @if summary.containers.len() > 1 && loaded.allows("logs") {
            @let names: Vec<&str> = summary.containers.iter().map(String::as_str).collect();
            p { a.button.button-secondary href=(crate::web::pages::merged_logs::merged_address(&loaded.machine.id, &names)) { (crate::machines::words::LOGS_ALL) } }
        }
        (git_section)
        h2 { (words::SERVICES) }
        @if summary.units.is_empty() {
            p { (words::NO_UNITS) }
        } @else {
            div.table-scroll {
                table.container-table.stack-list {
                    thead { tr {
                        th scope="col" { (words::COL_UNIT) }
                        th scope="col" { (words::COL_FILE) }
                        th scope="col" { (words::COL_STATE) }
                    } }
                    tbody {
                        @for unit in &summary.units {
                            tr {
                                th scope="row" { code { (unit.name) } }
                                td { code { (unit.file) } }
                                td { (unit.active) (crate::machines::words::bracketed(&unit.sub)) }
                            }
                        }
                    }
                }
            }
        }
        h2 { (words::FILES) }
        @match (&files, &files_problem) {
            (Some(files), _) => {
                @for file in files {
                    section.stack-file {
                        h3 { code { (file.name) } }
                        pre.stack-files tabindex="0" aria-label=(words::file_text(&file.name)) { code { (file.text) } }
                    }
                }
            }
            (None, Some(problem)) => p.notice.notice-important { (problem) },
            (None, None) => {
                p.muted { (words::TEXT_HIDDEN) }
                ul.plain-list { @for file in &summary.files { li { code { (file.name) } } } }
            }
        }
        p { a href=(back_link) { (crate::machines::words::TAB_STACKS) } }
    };
    page_titled(&ui, &title, false, main)
}

/// The page of a project known only by its running containers: what they
/// are and their logs. There is no file to show and nothing to change.
fn containers_only(
    context: &Context,
    ui: &Ui,
    title: &str,
    loaded: &Loaded,
    back_link: &str,
) -> Response {
    let names: Vec<&str> = loaded
        .summary
        .iter()
        .flat_map(|summary| summary.containers.iter().map(String::as_str))
        .collect();
    let main = html! {
        h1 { (title) }
        (notice(context))
        @if names.is_empty() {
            p { (words::NOT_FOUND) }
        } @else {
            p.notice role="note" { (words::CONTAINERS_ONLY) }
            h2 { (crate::machines::words::TAB_CONTAINERS) }
            ul.plain-list { @for name in &names { li { code { (name) } } } }
            @if loaded.allows("logs") {
                p { a.button.button-secondary href=(crate::web::pages::merged_logs::merged_address(&loaded.machine.id, &names)) { (crate::machines::words::LOGS_ALL) } }
            }
        }
        p { a href=(back_link) { (crate::machines::words::TAB_STACKS) } }
    };
    page_titled(ui, title, false, main)
}

fn action_of(word: &str) -> Option<(StackAction, &'static str)> {
    Some(match word {
        "deploy" => (StackAction::Deploy, "deploy"),
        "start" => (StackAction::Start, "start"),
        "stop" => (StackAction::Stop, "stop"),
        "restart" => (StackAction::Restart, "restart"),
        "undo" => (StackAction::Undo, "undo"),
        "remove" => (StackAction::Remove, "remove"),
        _ => return None,
    })
}

/// `POST /admin/stack/act`: deploy, start, stop, restart, undo or remove.
/// Remove asks on the page first (`confirm=yes`).
/// Every action changes the machine: the two-factor code or a passkey each
/// time (#514).
pub async fn act(who: TwoStepAdminSession, HighRisk(posted): HighRisk) -> Response {
    let admin = who.as_admin();
    let Posted { context, answers } = posted;
    let Some((machine, place)) = place_from_query(|name| answers.get(name)) else {
        return redirect(MACHINES);
    };
    let Some((action, word)) = action_of(answers.get("action").unwrap_or("")) else {
        return redirect(MACHINES);
    };
    let loaded = match load(&context, who.account_id(), machine, place).await {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    if !loaded.can_change() {
        return back(
            &loaded.machine.id,
            &loaded.place,
            false,
            words::WRITE_OFF.to_string(),
        );
    }
    if action == StackAction::Remove && answers.get("confirm") != Some("yes") {
        let ui = Ui::current();
        let title = words::stack_heading(loaded.shown_name(), &loaded.machine.name);
        let main = html! {
            h1 { (title) }
            p { (words::REMOVE_CONFIRM) }
            form method="post" action=(ADMIN_STACK_ACT) {
                (place_fields(&loaded.machine.id, &loaded.place))
                (hidden_field("action", "remove"))
                (hidden_field("confirm", "yes"))
                button.button type="submit" { (words::REMOVE_YES) }
                (crate::machines::words::SPACE)
                a.button.button-secondary href=(stack_address(&loaded.machine.id, &loaded.place)) { (words::CANCEL) }
            }
        };
        return page_titled(&ui, &title, false, main);
    }
    let hub = machines::Hub::new(context.state.db.clone());
    let account = Some(who.account_id().get());
    // #686: a deploy goes on its own page, which shows how far it is.
    if action == StackAction::Deploy {
        let pick = bulk::Pick {
            machine: loaded.machine.id.clone(),
            container: loaded.place.name.clone(),
            refused: None,
        };
        let job = bulk::Job::Deploy(Box::new(bulk::Deploy {
            place: loaded.place.clone(),
            shown: loaded.shown_name().to_string(),
            word,
            expect: loaded.marks(),
            by: account,
            save: None,
        }));
        if let Some(token) = bulk::start(
            hub.clone(),
            context.state.db.clone(),
            admin.clone(),
            context.from,
            job,
            vec![pick],
            Some(stack_address(&loaded.machine.id, &loaded.place)),
        ) {
            return redirect(&[MACHINES_BULK, "?run=", &token].concat());
        }
    }
    let (ok, said) = match hub
        .stack_act(
            &loaded.machine.id,
            &loaded.place,
            action,
            loaded.marks(),
            account,
        )
        .await
    {
        Ok(done) => (done.ok, with_output(&done.message, &done.output)),
        Err(answer) => crate::machines::words::answer(&answer),
    };
    log(
        &context,
        admin,
        &loaded.machine.id,
        words::log_action(word, loaded.shown_name(), said.lines().next().unwrap_or("")),
    )
    .await;
    // A removed stack's page says so and offers Undo.
    back(&loaded.machine.id, &loaded.place, ok, said)
}

/// `POST /admin/stack/fix-z`: a draft adding `:Z` (or `:z` when another
/// container mounts the same folder) to one file's mount, for review.
pub async fn fix_z(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let Some((machine, place)) = place_from_query(|name| answers.get(name)) else {
        return redirect(MACHINES);
    };
    let loaded = match load(&context, who.account_id(), machine, place).await {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    if !loaded.can_change() {
        return back(
            &loaded.machine.id,
            &loaded.place,
            false,
            words::WRITE_OFF.to_string(),
        );
    }
    let (file, source) = (
        answers.get("file").unwrap_or(""),
        answers.get("source").unwrap_or(""),
    );
    let hub = machines::Hub::new(context.state.db.clone());
    let before = match hub.stack_files(&loaded.machine.id, &loaded.place).await {
        Ok(files) => files,
        Err(answer) => {
            let (ok, said) = crate::machines::words::answer(&answer);
            return back(&loaded.machine.id, &loaded.place, ok, said);
        }
    };
    let shared = review::shared_elsewhere(source, &before, &loaded.mounts).is_some();
    let mut files = before.clone();
    let mut changed = false;
    for found in files.iter_mut().filter(|candidate| candidate.name == file) {
        if let Some(text) = review::add_selinux_label(&found.text, source, shared) {
            found.text = text;
            changed = true;
        }
    }
    if !changed {
        return back(
            &loaded.machine.id,
            &loaded.place,
            true,
            words::NO_CHANGES.to_string(),
        );
    }
    let draft = Draft {
        template: None,
        account: who.account_id().get(),
        machine: loaded.machine.id.clone(),
        place: loaded.place.clone(),
        before,
        files,
        remove: Vec::new(),
        expect: loaded.marks(),
        source: Source::Hand,
        stop_first: Vec::new(),
        git: None,
    };
    match drafts::keep(draft) {
        Some(token) => redirect(&[ADMIN_STACK_REVIEW, "?draft=", &token].concat()),
        None => back(
            &loaded.machine.id,
            &loaded.place,
            false,
            words::DRAFT_GONE.to_string(),
        ),
    }
}

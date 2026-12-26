//! Copy a stack to another machine (C5 Task 13): the files are read from
//! this machine and sent to the review page for the other one, as a new
//! stack there. Nothing is written from here: the target machine's own
//! checks and review come first. The `.env` file stays behind unless both
//! machines allow showing hidden values (decision 2); its text lives only
//! in the draft and on the machines.

use axum::response::Response;
use ghostship_proto::stacks::check::{stack_name_ok, stack_name_reserved};
use ghostship_proto::stacks::{
    Engine, FolderRole, StackFile, StackFileMark, StackKind, StackPlace,
};
use maud::html;

use crate::machines::{self, Machine};
use crate::stacks::drafts::{self, Draft};
use crate::stacks::review::place_from_query;
use crate::stacks::store::Source;
use crate::stacks::words;
use crate::web::confirm::Confirmed;
use crate::web::pages::admin_stack::{Loaded, back, load, place_fields};
use crate::web::pages::common::{ADMIN_STACK_COPY, ADMIN_STACK_REVIEW, MACHINES, redirect};
use crate::web::pages::machines_stacks::stack_address;
use crate::web::ui::{Ui, page_titled};
use crate::web::{Context, Posted};

/// Whether both machines allow showing hidden values (decision 2): then
/// the `.env` files may travel with the stack.
pub(crate) fn env_may_travel(from: &Machine, to: &Machine) -> bool {
    let allows = |machine: &Machine| {
        machine
            .allowed
            .iter()
            .any(|word| word == ghostship_proto::reveal::WORD)
    };
    allows(from) && allows(to)
}

/// The files that go. Where both machines may show hidden values
/// (`keep_env`) everything goes as it is; otherwise the `.env` files stay
/// here and each secret [`crate::stacks::secrets`] recognises is left
/// empty. A Kubernetes Secret file always stops the copy.
pub(crate) fn travelling(
    files: Vec<StackFile>,
    keep_env: bool,
) -> Result<Vec<StackFile>, &'static str> {
    if files
        .iter()
        .any(|file| crate::stacks::secrets::holds_kube_secret(&file.text))
    {
        return Err(crate::stacks::words::SECRET_KIND_REFUSED);
    }
    if keep_env {
        return Ok(files);
    }
    crate::stacks::secrets::strip(&files, crate::stacks::secrets::Fill::Blank)
        .map(|stripped| stripped.files)
}

/// What the target machine's engine runs: compose stacks on Docker,
/// quadlets on Podman.
pub(crate) fn fits_engine(kind: StackKind, engine: Engine) -> Result<(), &'static str> {
    match (kind, engine) {
        (StackKind::Compose, Engine::Docker) | (StackKind::Quadlet, Engine::Podman) => Ok(()),
        (StackKind::Compose, _) => Err(words::COPY_COMPOSE_NEEDS_DOCKER),
        (StackKind::Quadlet, _) => Err(words::COPY_QUADLET_NEEDS_PODMAN),
    }
}

/// The new stack's place on the target machine.
pub(crate) fn target_place(kind: StackKind, name: &str) -> StackPlace {
    StackPlace {
        kind,
        role: if kind == StackKind::Compose {
            FolderRole::ComposeStacks
        } else {
            FolderRole::Stacks
        },
        folder: 0,
        name: name.to_string(),
    }
}

/// The draft the review page shows: for the target machine, a new stack.
pub(crate) fn copy_draft(
    account: i64,
    target: &str,
    place: StackPlace,
    expect: Vec<StackFileMark>,
    files: Vec<StackFile>,
) -> Draft {
    Draft {
        template: None,
        account,
        machine: target.to_string(),
        place,
        before: Vec::new(),
        // A stack of that name already there: its marks, so a clash is refused.
        expect,
        files,
        remove: Vec::new(),
        source: Source::Hand,
        stop_first: Vec::new(),
        git: None,
    }
}

#[allow(clippy::result_large_err)]
async fn source_for(
    context: &Context,
    who: &crate::auth::TwoStepAdminSession,
    get: impl Fn(&str) -> Option<String>,
) -> Result<Loaded, Response> {
    let pairs: Vec<(String, String)> = ["machine", "kind", "role", "folder", "name"]
        .iter()
        .filter_map(|name| Some(((*name).to_string(), get(name)?)))
        .collect();
    let place = place_from_query(|name| {
        pairs
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    });
    let Some((machine, place)) = place else {
        return Err(redirect(MACHINES));
    };
    let loaded = load(context, who.account_id(), machine, place).await?;
    if !loaded.allows("stack_read") {
        return Err(back(
            &loaded.machine.id,
            &loaded.place,
            false,
            words::COPY_NEEDS_READ.to_string(),
        ));
    }
    Ok(loaded)
}

/// Machines that could take the stack: every other one that writes stacks.
async fn targets(context: &Context, from: &str) -> Vec<Machine> {
    let all = context
        .state
        .db
        .read(machines::list)
        .await
        .unwrap_or_default();
    all.into_iter()
        .filter(|machine| {
            machine.id != from && ghostship_proto::stacks::powers::writes_stacks(&machine.allowed)
        })
        .collect()
}

/// `GET /admin/stack/copy?…`: pick the machine and the name.
pub async fn show(who: crate::auth::TwoStepAdminSession, context: Context) -> Response {
    let loaded = match source_for(&context, &who, |name| {
        context.query.get(name).map(str::to_string)
    })
    .await
    {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    let others = targets(&context, &loaded.machine.id).await;
    let title = words::copy_heading(&loaded.place.name);
    let main = html! {
        h1 { (title) }
        @if others.is_empty() {
            p { (words::COPY_NONE) }
        } @else {
            p.hint { (words::COPY_ABOUT) }
            form.stack-edit method="post" action=(ADMIN_STACK_COPY) {
                (place_fields(&loaded.machine.id, &loaded.place))
                div.field {
                    label for="copy-target" { (words::COPY_TARGET) }
                    select #copy-target name="target" required {
                        @for machine in &others { option value=(machine.id) { (machine.name) } }
                    }
                }
                div.field {
                    label for="stack-name" { (words::NAME_LABEL) }
                    p.hint #stack-name-hint { (words::NAME_HINT) }
                    input.text-input #stack-name type="text" name="stack" value=(loaded.place.name) maxlength="40" required pattern="[a-z0-9][a-z0-9_\\-]{0,39}" autocomplete="off" aria-describedby="stack-name-hint";
                }
                span.checkbox-row {
                    input #copy-env type="checkbox" name="env" value="yes" aria-describedby="copy-env-hint";
                    label for="copy-env" { (words::COPY_ENV) }
                }
                p.hint #copy-env-hint { (words::COPY_ENV_HINT) }
                p.notice.notice-important { (words::COPY_CHECK_FILES) }
                button.button type="submit" { (words::COPY_REVIEW) }
            }
        }
        p { a href=(stack_address(&loaded.machine.id, &loaded.place)) { (words::CANCEL) } }
    };
    page_titled(&Ui::current(), &title, false, main)
}

/// `POST /admin/stack/copy`: read the files here, review them there.
pub async fn post(who: crate::auth::TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let source =
        match source_for(&context, &who, |name| answers.get(name).map(str::to_string)).await {
            Ok(loaded) => loaded,
            Err(response) => return response,
        };
    let fail = |said: &str| back(&source.machine.id, &source.place, false, said.to_string());
    let stack = answers.get("stack").unwrap_or("").trim().to_string();
    if !stack_name_ok(&stack) || stack_name_reserved(&stack) {
        return fail(words::BAD_NAME);
    }
    let target_id = answers.get("target").unwrap_or("").to_string();
    if target_id == source.machine.id {
        return fail(words::COPY_SAME_MACHINE);
    }
    let place = target_place(source.place.kind, &stack);
    // The target's own owner rule, engine and allow words.
    let target = match load(&context, who.account_id(), target_id, place).await {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    if let Err(why) = fits_engine(source.place.kind, target.engine) {
        return fail(why);
    }
    if !target.can_change() {
        return fail(words::WRITE_OFF);
    }
    let hub = machines::Hub::new(context.state.db.clone());
    let files = match hub.stack_files(&source.machine.id, &source.place).await {
        Ok(files) => files,
        Err(answer) => {
            let (ok, said) = crate::machines::words::answer(&answer);
            return back(&source.machine.id, &source.place, ok, said);
        }
    };
    let keep_env =
        answers.get("env") == Some("yes") && env_may_travel(&source.machine, &target.machine);
    let files = match travelling(files, keep_env) {
        Ok(files) => files,
        Err(why) => return fail(why),
    };
    if files.is_empty() {
        return fail(words::COPY_NOTHING);
    }
    let draft = copy_draft(
        who.account_id().get(),
        &target.machine.id,
        target.place.clone(),
        target.marks(),
        files,
    );
    match drafts::keep(draft) {
        Some(token) => redirect(&[ADMIN_STACK_REVIEW, "?draft=", &token].concat()),
        None => fail(words::DRAFT_GONE),
    }
}

#[cfg(test)]
#[path = "../admin_stack_copy_tests.rs"]
mod tests;

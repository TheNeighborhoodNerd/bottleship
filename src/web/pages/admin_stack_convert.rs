//! A compose stack as quadlets (containers C3, plan Task 10): the
//! converted files, notes and refusals are shown first; then the admin
//! edits them or sends them to the review as a new quadlet stack. Never
//! written from here: the review and its checks come first. The `.env` text
//! carried over lives only in the draft and on the machine.

use axum::response::Response;
use ghostship_proto::stacks::files::file_kind;
use ghostship_proto::stacks::{FolderRole, StackKind, StackPlace, check::stack_name_ok};
use maud::{Markup, html};

use crate::machines;
use crate::stacks::convert::{Converted, convert};
use crate::stacks::drafts::{self, Draft};
use crate::stacks::review::place_from_query;
use crate::stacks::store::Source;
use crate::stacks::words;
use crate::web::confirm::Confirmed;
use crate::web::pages::admin_stack::{Loaded, back, load, place_fields};
use crate::web::pages::admin_stack_edit::editor_form;
use crate::web::pages::common::{ADMIN_STACK_CONVERT, ADMIN_STACK_REVIEW, MACHINES, redirect};
use crate::web::pages::machines_stacks::stack_address;
use crate::web::ui::{Ui, hidden_field, page_titled};
use crate::web::{Context, Posted};

/// A quadlet stack name from a compose project's: lower case, other
/// letters made `-`, at most 40.
pub fn stack_name_for(project: &str) -> String {
    let name: String = project
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '-'
            }
        })
        .take(40)
        .collect();
    let name = name.trim_matches('-').to_string();
    if stack_name_ok(&name) {
        name
    } else {
        "converted".to_string()
    }
}

/// The new stack's place.
fn new_place(name: &str) -> StackPlace {
    StackPlace {
        kind: StackKind::Quadlet,
        role: FolderRole::Stacks,
        folder: 0,
        name: name.to_string(),
    }
}

/// Reads the compose project and converts it.
#[allow(clippy::result_large_err)]
async fn converted(
    context: &Context,
    loaded: &Loaded,
    stack: &str,
    auto_update: bool,
) -> Result<Converted, Response> {
    let hub = machines::Hub::new(context.state.db.clone());
    let files = match hub.stack_files(&loaded.machine.id, &loaded.place).await {
        Ok(files) => files,
        Err(answer) => {
            let (ok, said) = crate::machines::words::answer(&answer);
            return Err(back(&loaded.machine.id, &loaded.place, ok, said));
        }
    };
    let Some(compose) = files
        .iter()
        .find(|file| file_kind(&file.name) == Some("compose"))
    else {
        return Err(back(
            &loaded.machine.id,
            &loaded.place,
            false,
            words::CONVERT_NO_COMPOSE_FILE.to_string(),
        ));
    };
    let env = files
        .iter()
        .find(|file| file.name == ".env")
        .map(|file| file.text.as_str());
    let rootless = {
        let id = loaded.machine.id.clone();
        context
            .state
            .db
            .read(move |db| crate::stacks::store::seat_of(db, &id))
            .await
            .ok()
            .flatten()
            .is_some_and(|seat| seat.rootless)
    };
    Ok(convert(
        &loaded.place.name,
        stack,
        &compose.text,
        env,
        rootless,
        auto_update,
    ))
}

/// The compose project's containers, to stop first when ticked.
fn old_containers(loaded: &Loaded) -> Vec<String> {
    loaded
        .summary
        .as_ref()
        .map(|summary| summary.containers.clone())
        .unwrap_or_default()
}

fn stop_fields(names: &[String]) -> Markup {
    html! { @for name in names { input type="hidden" name="stop-first" value=(name); } }
}

fn shown(converted: &Converted) -> Markup {
    html! {
        @if !converted.refused.is_empty() {
            div.notice.notice-important role="alert" {
                p { (words::convert_refused(&converted.refused.join(crate::machines::words::SEMICOLON))) }
            }
        }
        @if !converted.notes.is_empty() {
            h2 { (words::CONVERT_NOTES) }
            ul.plain-list { @for note in &converted.notes { li { (note) } } }
        }
        @for file in &converted.files {
            section.stack-file {
                h2 { code { (file.name) } }
                pre.stack-files tabindex="0" aria-label=(words::file_text(&file.name)) { code { (file.text) } }
            }
        }
    }
}

#[allow(clippy::result_large_err)]
async fn loaded_for(
    context: &Context,
    who: &crate::auth::TwoStepAdminSession,
    get: impl Fn(&str) -> Option<String>,
) -> Result<Loaded, Response> {
    let wanted = |name: &str| get(name);
    let place = {
        let pairs: Vec<(String, String)> = ["machine", "kind", "role", "folder", "name"]
            .iter()
            .filter_map(|name| Some(((*name).to_string(), wanted(name)?)))
            .collect();
        place_from_query(|name| {
            pairs
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.as_str())
        })
    };
    let Some((machine, place)) = place else {
        return Err(redirect(MACHINES));
    };
    let loaded = load(context, who.account_id(), machine, place).await?;
    if !loaded.can_convert() {
        return Err(back(
            &loaded.machine.id,
            &loaded.place,
            false,
            words::CONVERT_ONLY_PODMAN.to_string(),
        ));
    }
    Ok(loaded)
}

/// `GET /admin/stack/convert?…` (a compose stack on Podman).
pub async fn show(who: crate::auth::TwoStepAdminSession, context: Context) -> Response {
    let loaded = match loaded_for(&context, &who, |name| {
        context.query.get(name).map(str::to_string)
    })
    .await
    {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    let stack = stack_name_for(&loaded.place.name);
    let result = match converted(&context, &loaded, &stack, false).await {
        Ok(result) => result,
        Err(response) => return response,
    };
    let ui = Ui::current();
    let title = words::convert_heading(&loaded.place.name);
    let old = old_containers(&loaded);
    let main = html! {
        h1 { (title) }
        (shown(&result))
        @if result.refused.is_empty() {
            form.stack-edit method="post" action=(ADMIN_STACK_CONVERT) {
                (place_fields(&loaded.machine.id, &loaded.place))
                div.field {
                    label for="stack-name" { (words::NAME_LABEL) }
                    p.hint #stack-name-hint { (words::NAME_HINT) }
                    input.text-input #stack-name type="text" name="stack" value=(stack) maxlength="40" required pattern="[a-z0-9][a-z0-9_\\-]{0,39}" autocomplete="off" aria-describedby="stack-name-hint";
                }
                span.checkbox-row {
                    input #auto-update type="checkbox" name="auto_update" value="yes";
                    label for="auto-update" { (words::CONVERT_AUTO_UPDATE) }
                }
                @if !old.is_empty() && loaded.allows("stop") {
                    span.checkbox-row {
                        input #stop-old type="checkbox" name="stop_old" value="yes";
                        label for="stop-old" { (words::CONVERT_STOP_OLD) }
                    }
                }
                div.stack-buttons {
                    button.button type="submit" name="do" value="write" { (words::CONVERT_WRITE) }
                    button.button.button-secondary type="submit" name="do" value="edit" { (words::CONVERT_EDIT) }
                }
            }
        }
        p { a href=(stack_address(&loaded.machine.id, &loaded.place)) { (words::CANCEL) } }
    };
    page_titled(&ui, &title, !result.refused.is_empty(), main)
}

/// `POST /admin/stack/convert`: `do=write` sends the converted files to the
/// review as a new quadlet stack; `do=edit` opens them in the editor.
pub async fn post(who: crate::auth::TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let loaded =
        match loaded_for(&context, &who, |name| answers.get(name).map(str::to_string)).await {
            Ok(loaded) => loaded,
            Err(response) => return response,
        };
    let stack = answers.get("stack").unwrap_or("").trim().to_string();
    if !stack_name_ok(&stack) || ghostship_proto::stacks::check::stack_name_reserved(&stack) {
        return back(
            &loaded.machine.id,
            &loaded.place,
            false,
            words::BAD_NAME.to_string(),
        );
    }
    let auto_update = answers.get("auto_update") == Some("yes");
    let result = match converted(&context, &loaded, &stack, auto_update).await {
        Ok(result) => result,
        Err(response) => return response,
    };
    if !result.refused.is_empty() {
        return back(
            &loaded.machine.id,
            &loaded.place,
            false,
            words::convert_refused(&result.refused.join(crate::machines::words::SEMICOLON)),
        );
    }
    let stop_first = if answers.get("stop_old") == Some("yes") && loaded.allows("stop") {
        old_containers(&loaded)
    } else {
        Vec::new()
    };
    let place = new_place(&stack);
    if answers.get("do") == Some("edit") {
        let ui = Ui::current();
        let title =
            crate::machines::words::titled(words::EDIT, words::convert_heading(&loaded.place.name));
        let extra = html! {
            (hidden_field("source", "convert"))
            (stop_fields(&stop_first))
        };
        let main = html! {
            h1 { (title) }
            (editor_form(&loaded.machine.id, &place, &result.files, &[], extra))
        };
        return page_titled(&ui, &title, false, main);
    }
    let draft = Draft {
        template: None,
        account: who.account_id().get(),
        machine: loaded.machine.id.clone(),
        place,
        before: Vec::new(),
        files: result.files,
        remove: Vec::new(),
        expect: Vec::new(),
        source: Source::Convert,
        stop_first,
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

#[cfg(test)]
#[path = "../admin_stack_convert_tests.rs"]
mod tests;

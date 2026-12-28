//! App templates (containers C4, plan Task 13): pick an app, fill in its
//! few fields, and the stack goes to the same review as a hand-written one.
//! Nothing is written from here. Made passwords live only in the in-memory
//! draft and, once written, on the machine.

use std::collections::BTreeMap;

use axum::response::Response;
use ghostship_proto::stacks::check::stack_name_ok;
use ghostship_proto::stacks::powers::Limits;
use ghostship_proto::stacks::{FolderRole, StackKind, StackPlace};
use maud::{Markup, html};

use crate::stacks::drafts::{self, Draft};
use crate::stacks::store::Source;
use crate::stacks::templates::{self, Field, FieldKind, Template};
use crate::stacks::words;
use crate::web::confirm::Confirmed;
use crate::web::form::percent_encode;
use crate::web::pages::admin_stack::{Loaded, load};
use crate::web::pages::admin_stack_edit::problem_page;
use crate::web::pages::common::{
    ADMIN_STACK_REVIEW, ADMIN_TEMPLATES, ADMIN_TEMPLATES_CUSTOM, ADMIN_TEMPLATES_USE,
    CONTAINERS_TEMPLATES, MACHINES_ONE, redirect,
};
use crate::web::ui::{Ui, hidden_field, page_titled};
use crate::web::{Context, Posted};

/// Where a template's stack goes on this machine.
fn place_for(kind: StackKind, name: &str) -> StackPlace {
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

/// The machine, loaded as for a new stack.
#[allow(clippy::result_large_err)]
async fn machine(
    context: &Context,
    who: &crate::auth::TwoStepAdminSession,
    machine: String,
    kind: StackKind,
    name: &str,
) -> Result<Loaded, Response> {
    let loaded = load(context, who.account_id(), machine, place_for(kind, name)).await?;
    if !loaded.can_change() {
        return Err(problem_page(words::TEMPLATES, words::WRITE_OFF));
    }
    Ok(loaded)
}

/// A built-in template, or the machine's own of that key (C5 Task 14),
/// read from the machine for this page and never kept.
pub(crate) async fn template_for(
    context: &Context,
    machine: &crate::machines::Machine,
    key: &str,
) -> Result<Template, String> {
    if let Some(built_in) = templates::find(key) {
        return Ok(built_in.clone());
    }
    // A machine that keeps no templates of its own has none of that key.
    if !ghostship_proto::custom_templates::key_ok(key) || !keeps_templates(machine) {
        return Err(words::TEMPLATE_GONE.to_string());
    }
    let hub = crate::machines::Hub::new(context.state.db.clone());
    let text = hub
        .template_text(&machine.id, key)
        .await
        .map_err(|answer| crate::machines::words::answer(&answer).1)?;
    templates::parse_custom(key, &text).map_err(str::to_string)
}

/// Whether the machine keeps an admin's own templates.
pub(crate) fn keeps_templates(machine: &crate::machines::Machine) -> bool {
    machine
        .features
        .iter()
        .any(|word| word == ghostship_proto::custom_templates::FEATURE_CUSTOM_TEMPLATES)
        && machine
            .allowed
            .iter()
            .any(|word| word == ghostship_proto::custom_templates::WORD)
}

pub(crate) fn custom_address(machine: &str, key: &str) -> String {
    let mut address = [
        ADMIN_TEMPLATES_CUSTOM,
        "?machine=",
        &percent_encode(machine),
    ]
    .concat();
    if !key.is_empty() {
        address.push_str("&key=");
        address.push_str(&percent_encode(key));
    }
    address
}

/// The machine's own templates, beside the built-in ones.
async fn mine(context: &Context, loaded: &Loaded, search: &str) -> Markup {
    if !keeps_templates(&loaded.machine) {
        return html! {};
    }
    let hub = crate::machines::Hub::new(context.state.db.clone());
    let listed = hub.templates_list(&loaded.machine.id).await;
    let search = search.trim().to_lowercase();
    html! {
        section.templates-mine {
            h2 { (words::TEMPLATES_MINE) }
            @match &listed {
                Err(answer) => p.hint { (crate::machines::words::answer(answer).1) },
                Ok(listed) => {
                    @let shown: Vec<_> = listed.iter().filter(|one| search.is_empty() || one.name.to_lowercase().contains(&search) || one.description.to_lowercase().contains(&search)).collect();
                    @if shown.is_empty() {
                        p { (words::TEMPLATES_MINE_NONE) }
                    } @else {
                        ul.template-grid {
                            @for one in shown {
                                li.template-card {
                                    h2 { (one.name) }
                                    @if !one.category.is_empty() { p.pill { (one.category) } }
                                    p { (one.description) }
                                    a.button href=(use_address(&loaded.machine.id, &one.key)) { (words::template_use(&one.name)) }
                                    a href=(custom_address(&loaded.machine.id, &one.key)) { (words::template_edit(&one.name)) }
                                }
                            }
                        }
                    }
                }
            }
            p { a.button.button-secondary href=(custom_address(&loaded.machine.id, "")) { (words::TEMPLATE_WRITE) } }
        }
    }
}

fn use_address(machine: &str, key: &str) -> String {
    [
        ADMIN_TEMPLATES_USE,
        "?machine=",
        &percent_encode(machine),
        "&template=",
        &percent_encode(key),
    ]
    .concat()
}

/// Machines a template can go to: `stack_write` allowed by the machine and
/// a Ghostship that writes stacks. `(id, name)`.
fn able(machines: &[crate::machines::Machine]) -> Vec<(String, String)> {
    machines
        .iter()
        .filter(|machine| ghostship_proto::stacks::powers::writes_stacks(&machine.allowed))
        .filter(|machine| {
            machine
                .features
                .iter()
                .any(|word| word == ghostship_proto::stacks::FEATURE_STACK_FILES)
        })
        .map(|machine| (machine.id.clone(), machine.name.clone()))
        .collect()
}

/// `GET /admin/templates` with no machine: which machine to add an app to.
async fn pick_machine(context: &Context, inside: bool) -> Response {
    let machines = match context.state.db.read(crate::machines::list).await {
        Ok(machines) => machines,
        Err(error) => {
            return crate::web::pages::common::server_error(crate::auth::AuthError::Db(error));
        }
    };
    let able = able(&machines);
    let ui = Ui::current();
    let body = html! {
        (heading(inside, words::TEMPLATES))
        p { (words::TEMPLATES_INTRO) }
        @if able.is_empty() {
            p.notice role="note" { (words::TEMPLATE_NO_MACHINE) }
        } @else {
            h2 { (words::TEMPLATE_PICK_MACHINE) }
            ul.plain-list {
                @for (id, name) in &able {
                    li { a href=([list_path(inside), "?machine=", &percent_encode(id)].concat()) { (name) } }
                }
            }
        }
    };
    let main = placed(context, inside, None, body).await;
    page_titled(&ui, words::TEMPLATES, false, main)
}

fn list_path(inside: bool) -> &'static str {
    if inside {
        CONTAINERS_TEMPLATES
    } else {
        ADMIN_TEMPLATES
    }
}

/// Inside the Containers section its own heading is the page's first.
fn heading(inside: bool, text: &str) -> Markup {
    html! {
        @if inside { h2 { (text) } } @else { h1 { (text) } }
    }
}

async fn placed(context: &Context, inside: bool, host: Option<&str>, body: Markup) -> Markup {
    use crate::web::pages::containers_section as section;
    if inside {
        section::framed(context, section::Part::Templates, host, body).await
    } else {
        body
    }
}

/// `GET /admin/templates?machine=…&q=…&category=…`
pub async fn list(who: crate::auth::TwoStepAdminSession, context: Context) -> Response {
    shown(who, context, false).await
}

/// `GET /containers/templates`: the same page inside the Containers section.
pub async fn list_inside(who: crate::auth::TwoStepAdminSession, context: Context) -> Response {
    shown(who, context, true).await
}

async fn shown(who: crate::auth::TwoStepAdminSession, context: Context, inside: bool) -> Response {
    let id = context.query.get("machine").unwrap_or("").to_string();
    if id.is_empty() {
        return pick_machine(&context, inside).await;
    }
    let host = id.clone();
    let loaded = match machine(&context, &who, id, StackKind::Quadlet, "new").await {
        Ok(loaded) => loaded,
        // A host that can't write stacks says so inside the section too.
        Err(_) if inside => {
            let body = html! {
                (heading(true, words::TEMPLATES))
                p.notice role="note" { (words::WRITE_OFF) }
            };
            let main = placed(&context, true, Some(&host), body).await;
            return page_titled(&Ui::current(), words::TEMPLATES, false, main);
        }
        Err(response) => return response,
    };
    let search = context.query.get("q").unwrap_or("").to_string();
    let category = context.query.get("category").unwrap_or("").to_string();
    let found = templates::matching(&search, &category);
    let own = mine(&context, &loaded, &search).await;
    let ui = Ui::current();
    let title = crate::machines::words::titled(words::TEMPLATES, &loaded.machine.name);
    let body = html! {
        (heading(inside, &title))
        (crate::web::pages::admin_stack::notice(&context))
        p { (words::TEMPLATES_INTRO) }
        form.template-search method="get" action=(list_path(inside)) role="search" {
            (hidden_field("machine", &loaded.machine.id))
            div.field {
                label for="template-q" { (words::TEMPLATE_SEARCH) }
                input.text-input #template-q type="search" name="q" value=(search) maxlength="60" autocomplete="off";
            }
            div.field {
                label for="template-category" { (words::TEMPLATE_CATEGORY) }
                select #template-category name="category" {
                    option value="" selected[category.is_empty()] { (words::TEMPLATE_ANY_CATEGORY) }
                    @for one in templates::categories() {
                        option value=(one) selected[one == category] { (one) }
                    }
                }
            }
            button.button.button-secondary type="submit" { (words::TEMPLATE_FIND) }
        }
        @if found.is_empty() {
            p { (words::TEMPLATES_NONE) }
        } @else {
            ul.template-grid {
                @for template in &found {
                    li.template-card {
                        h2 { (template.name) }
                        p.pill { (template.category) }
                        p { (template.description) }
                        @if template.kind_for(loaded.engine).is_some() {
                            a.button href=(use_address(&loaded.machine.id, &template.key)) {
                                (words::template_use(&template.name))
                            }
                        } @else {
                            p.hint { (words::TEMPLATE_NOT_HERE) }
                        }
                    }
                }
            }
        }
        (own)
        p { a href=([MACHINES_ONE, "?id=", &percent_encode(&loaded.machine.id), "&tab=stacks"].concat()) { (words::BACK_TO_MACHINE) } }
    };
    let main = placed(&context, inside, Some(&loaded.machine.id), body).await;
    page_titled(&ui, &title, false, main)
}

/// The site's time zone name, for a time zone field with no default.
async fn site_zone(context: &Context) -> Option<String> {
    context
        .state
        .db
        .read(|db| {
            crate::uptime::maintenance::site_zone(db)
                .map(|zone| zone.iana_name().map(str::to_string))
        })
        .await
        .ok()
        .flatten()
}

fn field_input(field: &Field, value: &str, limits: &Limits) -> Markup {
    let id = format!("field-{}", field.key);
    let name = format!("f-{}", field.key);
    let hint_id = format!("{id}-hint");
    let hint = match field.kind {
        FieldKind::Password => Some(words::TEMPLATE_PASSWORD_HINT.to_string()),
        FieldKind::Folder => Some(words::template_folder_hint(limits)),
        _ => field.help.clone(),
    };
    html! {
        div.field {
            label for=(id) { (field.label) }
            @if let Some(hint) = &hint { p.hint id=(hint_id) { (hint) } }
            @match field.kind {
                FieldKind::Choice => {
                    select id=(id) name=(name) aria-describedby=[hint.as_ref().map(|_| &hint_id)] {
                        @for option in &field.options {
                            option value=(option) selected[option == value] { (option) }
                        }
                    }
                }
                FieldKind::Port => {
                    input.text-input.number id=(id) name=(name) type="number" min="1" max="65535" value=(value) required[field.required] aria-describedby=[hint.as_ref().map(|_| &hint_id)];
                }
                FieldKind::Password => {
                    input.text-input id=(id) name=(name) type="password" minlength="8" autocomplete="new-password" aria-describedby=(hint_id);
                }
                _ => {
                    input.text-input id=(id) name=(name) type="text" value=(value) maxlength="200" required[field.required] autocomplete="off" spellcheck="false" aria-describedby=[hint.as_ref().map(|_| &hint_id)];
                }
            }
        }
    }
}

fn use_form(
    loaded: &Loaded,
    template: &Template,
    stack: &str,
    values: &BTreeMap<String, String>,
    failed: &[String],
) -> Markup {
    html! {
        @if !failed.is_empty() {
            div.notice.notice-important role="alert" {
                p { (words::template_failed(&failed.join(crate::machines::words::COMMA))) }
            }
        }
        p { (template.description) }
        @if let Some(note) = &template.note { div.notice { p { (note) } } }
        form.stack-edit method="post" action=(ADMIN_TEMPLATES_USE) {
            (hidden_field("machine", &loaded.machine.id))
            (hidden_field("template", &template.key))
            div.field {
                label for="stack-name" { (words::NAME_LABEL) }
                p.hint #stack-name-hint { (words::NAME_HINT) }
                input.text-input #stack-name type="text" name="stack" value=(stack) maxlength="40" required pattern="[a-z0-9][a-z0-9_\\-]{0,39}" autocomplete="off" aria-describedby="stack-name-hint";
            }
            @let limits = loaded.limits();
            @for field in &template.fields {
                (field_input(field, values.get(&field.key).map_or("", String::as_str), &limits))
            }
            div.stack-buttons {
                button.button type="submit" { (words::REVIEW) }
                a href=([ADMIN_TEMPLATES, "?machine=", &percent_encode(&loaded.machine.id)].concat()) { (words::CANCEL) }
            }
        }
    }
}

/// `GET /admin/templates/use?machine=…&template=…`
pub async fn use_form_page(who: crate::auth::TwoStepAdminSession, context: Context) -> Response {
    let id = context.query.get("machine").unwrap_or("").to_string();
    let key = context.query.get("template").unwrap_or("").to_string();
    // The owner rule first: a custom template is read from the machine.
    let probe = match machine(&context, &who, id.clone(), StackKind::Quadlet, "new").await {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    let template = match template_for(&context, &probe.machine, &key).await {
        Ok(template) => template,
        Err(why) => return problem_page(words::TEMPLATES, &why),
    };
    let template = &template;
    let first = match machine(
        &context,
        &who,
        id.clone(),
        StackKind::Quadlet,
        &template.key,
    )
    .await
    {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    let Some(kind) = template.kind_for(first.engine) else {
        return problem_page(words::TEMPLATES, words::TEMPLATE_NOT_HERE);
    };
    let loaded = if kind == StackKind::Quadlet {
        first
    } else {
        match machine(&context, &who, id, kind, &template.key).await {
            Ok(loaded) => loaded,
            Err(response) => return response,
        }
    };
    let zone = site_zone(&context).await;
    let values = templates::starting_values(template, zone.as_deref());
    let ui = Ui::current();
    let title =
        crate::machines::words::titled(words::template_use(&template.name), &loaded.machine.name);
    let main = html! {
        h1 { (title) }
        (use_form(&loaded, template, &template.key, &values, &[]))
    };
    page_titled(&ui, &title, false, main)
}

/// `POST /admin/templates/use`: fills the template in and sends it to the
/// review as a new stack. A field that fails shows the form again, with
/// what was typed (never a password).
pub async fn use_post(
    who: crate::auth::TwoStepAdminSession,
    Confirmed(posted): Confirmed,
) -> Response {
    let Posted { context, answers } = posted;
    let stack = answers.get("stack").unwrap_or("").trim().to_string();
    let id = answers.get("machine").unwrap_or("").to_string();
    let probe = match machine(&context, &who, id.clone(), StackKind::Quadlet, "new").await {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    let template = match template_for(
        &context,
        &probe.machine,
        answers.get("template").unwrap_or(""),
    )
    .await
    {
        Ok(template) => template,
        Err(why) => return problem_page(words::TEMPLATES, &why),
    };
    let template = &template;
    let Some(kind) = template.kind_for(probe.engine) else {
        return problem_page(words::TEMPLATES, words::TEMPLATE_NOT_HERE);
    };
    let name_ok =
        stack_name_ok(&stack) && !ghostship_proto::stacks::check::stack_name_reserved(&stack);
    let loaded = match machine(
        &context,
        &who,
        id,
        kind,
        if name_ok { stack.as_str() } else { "new" },
    )
    .await
    {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    let values: BTreeMap<String, String> = template
        .fields
        .iter()
        .filter_map(|field| {
            Some((
                field.key.clone(),
                answers.get(&format!("f-{}", field.key))?.to_string(),
            ))
        })
        .collect();
    let mut failed = Vec::new();
    if !name_ok {
        failed.push(words::NAME_LABEL.to_string());
    } else if loaded.summary.is_some() {
        failed.push(words::template_name_taken(&stack));
    }
    let rootless = {
        let machine = loaded.machine.id.clone();
        context
            .state
            .db
            .read(move |db| crate::stacks::store::seat_of(db, &machine))
            .await
            .ok()
            .flatten()
            .is_some_and(|seat| seat.rootless)
    };
    let rendered = if failed.is_empty() {
        templates::render(
            template,
            loaded.engine,
            rootless,
            loaded.selinux == Some(true),
            &stack,
            &values,
            &loaded.limits(),
        )
        .map_err(|labels| failed.extend(labels))
        .ok()
    } else {
        None
    };
    let Some(rendered) = rendered else {
        // Typed passwords are never sent back to the page.
        let shown: BTreeMap<String, String> = template
            .fields
            .iter()
            .filter(|field| field.kind != FieldKind::Password)
            .filter_map(|field| Some((field.key.clone(), values.get(&field.key)?.clone())))
            .collect();
        let ui = Ui::current();
        let title = crate::machines::words::titled(
            words::template_use(&template.name),
            &loaded.machine.name,
        );
        let main = html! {
            h1 { (title) }
            (use_form(&loaded, template, &stack, &shown, &failed))
        };
        return page_titled(&ui, &title, true, main);
    };
    let draft = Draft {
        account: who.account_id().get(),
        machine: loaded.machine.id.clone(),
        place: place_for(rendered.kind, &stack),
        before: Vec::new(),
        files: rendered.files,
        remove: Vec::new(),
        expect: Vec::new(),
        source: Source::Template,
        // Only a built-in one is named: an admin's own may change or go.
        template: templates::find(&template.key).map(|built_in| built_in.key.clone()),
        stop_first: Vec::new(),
        git: None,
    };
    match drafts::keep(draft) {
        Some(token) => {
            let mut address = [ADMIN_STACK_REVIEW, "?draft=", &token].concat();
            if !rendered.made_passwords.is_empty() {
                address.push_str("&made=yes");
            }
            redirect(&address)
        }
        None => problem_page(words::TEMPLATES, words::DRAFT_GONE),
    }
}

#[cfg(test)]
#[path = "../admin_templates_tests.rs"]
mod tests;

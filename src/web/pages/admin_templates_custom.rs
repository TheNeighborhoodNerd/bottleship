//! An admin's own app templates (C5 Task 14): written by hand here, or
//! made from a stack on its page, and kept as files on a chosen machine.
//! Bottleship reads one for the page that shows it and never keeps it.
//! The text is checked here as strictly as a built-in template (and
//! again by Ghostship before it is written); using one goes through the
//! usual fill-in form and stack review.

use axum::response::Response;
use ghostship_proto::custom_templates::{TemplateAct, key_ok};
use ghostship_proto::stacks::StackKind;
use maud::html;

use crate::auth::{Event, TwoStepAdminSession, record_admin_change};
use crate::machines::{self, Machine};
use crate::stacks::review::place_from_query;
use crate::stacks::templates;
use crate::stacks::words;
use crate::web::confirm::Confirmed;
use crate::web::form::percent_encode;
use crate::web::pages::admin_stack::{back, load, place_fields};
use crate::web::pages::admin_stack_convert::stack_name_for;
use crate::web::pages::admin_stack_edit::problem_page;
use crate::web::pages::admin_templates::keeps_templates;
use crate::web::pages::common::{
    ADMIN_STACK_TEMPLATE, ADMIN_TEMPLATES, ADMIN_TEMPLATES_CUSTOM, MACHINES, redirect,
};
use crate::web::pages::machines_stacks::stack_address;
use crate::web::ui::{Ui, hidden_field, page_titled};
use crate::web::{Context, Posted, now};

fn list_address(machine: &str) -> String {
    [ADMIN_TEMPLATES, "?machine=", &percent_encode(machine)].concat()
}

fn answered(machine: &str, ok: bool, said: String) -> Response {
    let token = machines::keep_answer(ok, said);
    redirect(&[list_address(machine).as_str(), "&answer=", &token].concat())
}

/// The machine, if this admin may keep templates on it.
async fn keeping(
    context: &Context,
    who: &TwoStepAdminSession,
    id: &str,
) -> Result<Machine, &'static str> {
    if crate::web::pages::admin_machines::owners_machine_for_co_admin(context, who.account_id(), id)
        .await
        .unwrap_or(true)
    {
        return Err(crate::machines::words::LOGS_OWNER_ONLY);
    }
    let lookup = id.to_string();
    match context
        .state
        .db
        .read(move |db| machines::get(db, &lookup))
        .await
    {
        Ok(Some(machine)) if keeps_templates(&machine) => Ok(machine),
        Ok(Some(_)) => Err(words::TEMPLATES_MINE_OFF),
        _ => Err(words::TEMPLATE_GONE),
    }
}

async fn log(context: &Context, who: &TwoStepAdminSession, machine: &Machine, line: String) {
    let (admin, from, at, name) = (who.as_admin(), context.from, now(), machine.name.clone());
    let recorded = context
        .state
        .db
        .call(move |db| {
            record_admin_change(
                db,
                at,
                &admin,
                Event::SettingChanged,
                crate::machines::words::LOG_SUBJECT,
                Some((&name, &line)),
                from,
            )
        })
        .await;
    if let Err(error) = recorded {
        crate::web::log_problem(&crate::auth::AuthError::Db(error));
    }
}

/// `GET /admin/templates/custom?machine=…&key=…`: write one, or change it.
pub async fn form(who: TwoStepAdminSession, context: Context) -> Response {
    let id = context.query.get("machine").unwrap_or("").to_string();
    let key = context.query.get("key").unwrap_or("").to_string();
    let machine = match keeping(&context, &who, &id).await {
        Ok(machine) => machine,
        Err(why) => return problem_page(words::TEMPLATES, why),
    };
    let text = if key.is_empty() {
        templates::to_file(&templates::starter())
    } else {
        let hub = machines::Hub::new(context.state.db.clone());
        match hub.template_text(&machine.id, &key).await {
            Ok(text) => text,
            Err(answer) => {
                return problem_page(words::TEMPLATES, &crate::machines::words::answer(&answer).1);
            }
        }
    };
    let title = crate::machines::words::titled(
        if key.is_empty() {
            words::TEMPLATE_WRITE
        } else {
            words::TEMPLATE_CHANGE
        },
        &machine.name,
    );
    let main = html! {
        h1 { (title) }
        p.hint #template-text-hint { (words::TEMPLATE_WRITE_HINT) }
        form.stack-edit method="post" action=(ADMIN_TEMPLATES_CUSTOM) {
            (hidden_field("machine", &machine.id))
            @if !key.is_empty() {
                (hidden_field("key", &key))
            }
            div.field {
                label for="template-text" { (words::TEMPLATE_TEXT) }
                textarea.text-input.stack-text #template-text name="text" rows="24" spellcheck="false" aria-describedby="template-text-hint" { (text) }
            }
            div.stack-buttons {
                button.button type="submit" name="do" value="save" { (words::TEMPLATE_SAVE) }
                a href=(list_address(&machine.id)) { (words::CANCEL) }
            }
        }
        @if !key.is_empty() {
            details.stack-remove {
                summary.button.button-secondary { (words::REMOVE) }
                form method="post" action=(ADMIN_TEMPLATES_CUSTOM) {
                    (hidden_field("machine", &machine.id))
                    (hidden_field("key", &key))
                    button.button type="submit" name="do" value="remove" { (words::TEMPLATE_REMOVE) }
                }
            }
        }
    };
    page_titled(&Ui::current(), &title, false, main)
}

/// `POST /admin/templates/custom`: `do=save` or `do=remove`.
pub async fn post(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let id = answers.get("machine").unwrap_or("").to_string();
    // A new one is named by the key in its own text.
    let text = answers.get("text").unwrap_or("").replace("\r\n", "\n");
    let key = match answers.get("key").map(str::trim) {
        Some(key) if !key.is_empty() => key.to_string(),
        _ => templates::key_in(&text).unwrap_or_default(),
    };
    let machine = match keeping(&context, &who, &id).await {
        Ok(machine) => machine,
        Err(why) => return problem_page(words::TEMPLATES, why),
    };
    if !key_ok(&key) {
        return problem_page(words::TEMPLATES, words::TEMPLATE_BAD_KEY);
    }
    let (act, line) = if answers.get("do") == Some("remove") {
        (
            TemplateAct::Remove { key: key.clone() },
            words::template_removed_log(&key),
        )
    } else {
        if let Err(why) = templates::parse_custom(&key, &text) {
            return problem_page(words::TEMPLATES, why);
        }
        (
            TemplateAct::Write {
                key: key.clone(),
                text,
            },
            words::template_saved_log(&key),
        )
    };
    let hub = machines::Hub::new(context.state.db.clone());
    let came = hub.template_change(&machine.id, act).await;
    log(
        &context,
        &who,
        &machine,
        crate::machines::words::outcome_log(&line, &came),
    )
    .await;
    let (ok, said) = crate::machines::words::answer(&came);
    answered(&machine.id, ok, said)
}

/// Every machine this admin could keep the template on: the stack's own first.
async fn keepers(context: &Context, first: &Machine) -> Vec<Machine> {
    let all = context
        .state
        .db
        .read(machines::list)
        .await
        .unwrap_or_default();
    let mut able: Vec<Machine> = all
        .into_iter()
        .filter(|machine| keeps_templates(machine) && machine.id != first.id)
        .collect();
    if keeps_templates(first) {
        able.insert(0, first.clone());
    }
    able
}

#[allow(clippy::result_large_err)]
async fn stack_for(
    context: &Context,
    who: &TwoStepAdminSession,
    get: impl Fn(&str) -> Option<String>,
) -> Result<crate::web::pages::admin_stack::Loaded, Response> {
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

/// `GET /admin/stack/template?…`: save a stack as a template.
pub async fn from_stack_form(who: TwoStepAdminSession, context: Context) -> Response {
    let loaded = match stack_for(&context, &who, |name| {
        context.query.get(name).map(str::to_string)
    })
    .await
    {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    let keepers = keepers(&context, &loaded.machine).await;
    let title = words::template_from_stack_heading(&loaded.place.name);
    let key = stack_name_for(&loaded.place.name).replace('_', "-");
    let main = html! {
        h1 { (title) }
        @if keepers.is_empty() {
            p { (words::TEMPLATES_MINE_OFF) }
        } @else {
            p.hint { (words::TEMPLATE_FROM_STACK_ABOUT) }
            p.notice.notice-important { (words::TEMPLATE_CHECK_FILES) }
            form.stack-edit method="post" action=(ADMIN_STACK_TEMPLATE) {
                (place_fields(&loaded.machine.id, &loaded.place))
                div.field {
                    label for="template-name" { (words::TEMPLATE_NAME) }
                    input.text-input #template-name type="text" name="title" value=(loaded.place.name) maxlength="100" required autocomplete="off";
                }
                div.field {
                    label for="template-key" { (words::TEMPLATE_KEY) }
                    p.hint #template-key-hint { (words::TEMPLATE_KEY_HINT) }
                    input.text-input #template-key type="text" name="key" value=(key) maxlength="40" required pattern="[a-z0-9][a-z0-9\\-]{0,39}" autocomplete="off" spellcheck="false" aria-describedby="template-key-hint";
                }
                div.field {
                    label for="template-keeper" { (words::TEMPLATE_KEPT_ON) }
                    select #template-keeper name="keeper" required {
                        @for machine in &keepers { option value=(machine.id) { (machine.name) } }
                    }
                }
                button.button type="submit" { (words::TEMPLATE_SAVE) }
            }
        }
        p { a href=(stack_address(&loaded.machine.id, &loaded.place)) { (words::CANCEL) } }
    };
    page_titled(&Ui::current(), &title, false, main)
}

/// `POST /admin/stack/template`: the stack's files read here, made a
/// template with no secrets, and kept on the chosen machine.
pub async fn from_stack_post(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let loaded = match stack_for(&context, &who, |name| answers.get(name).map(str::to_string)).await
    {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    let fail = |said: &str| back(&loaded.machine.id, &loaded.place, false, said.to_string());
    let key = answers.get("key").unwrap_or("").trim().to_string();
    let title: String = answers
        .get("title")
        .unwrap_or("")
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(100)
        .collect();
    if !key_ok(&key) || templates::find(&key).is_some() {
        return fail(words::TEMPLATE_BAD_KEY);
    }
    if title.is_empty() {
        return fail(words::TEMPLATE_NOT_ONE);
    }
    let keeper = match keeping(&context, &who, answers.get("keeper").unwrap_or("")).await {
        Ok(machine) => machine,
        Err(why) => return fail(why),
    };
    let hub = machines::Hub::new(context.state.db.clone());
    let files = match hub.stack_files(&loaded.machine.id, &loaded.place).await {
        Ok(files) => files,
        Err(answer) => {
            let (ok, said) = crate::machines::words::answer(&answer);
            return back(&loaded.machine.id, &loaded.place, ok, said);
        }
    };
    let kind: StackKind = loaded.place.kind;
    let made = match templates::from_stack(&key, &title, kind, &files) {
        Ok(made) => made,
        Err(why) => return fail(why),
    };
    let text = templates::to_file(&made);
    if let Err(why) = templates::parse_custom(&key, &text) {
        return fail(why);
    }
    let came = hub
        .template_change(
            &keeper.id,
            TemplateAct::Write {
                key: key.clone(),
                text,
            },
        )
        .await;
    log(
        &context,
        &who,
        &keeper,
        crate::machines::words::outcome_log(&words::template_saved_log(&key), &came),
    )
    .await;
    let (ok, said) = crate::machines::words::answer(&came);
    if ok {
        answered(&keeper.id, ok, said)
    } else {
        back(&loaded.machine.id, &loaded.place, ok, said)
    }
}

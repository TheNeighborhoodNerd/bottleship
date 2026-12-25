//! A machine's registry logins on its Settings page (containers C2 task 12,
//! spec 4.5). The list is what the machine's Ghostship last sent: it never
//! holds a password. A password typed here goes into one sealed request to
//! the machine and nowhere else: not into the database, the Activity log,
//! an answer token, or back into any page (the "Confirm it's you" page
//! repeats a form's fields, so it is never given this one).

use axum::response::Response;
use ghostship_proto::registries::{
    FEATURE_REGISTRIES, MAX_PASSWORD, MAX_REGISTRY, MAX_USERNAME, normal_registry,
};
use maud::{Markup, html};

use crate::auth::{Event, TwoStepAdminSession, record_admin_change};
use crate::machines::{self, Machine, words};
use crate::web::Posted;
use crate::web::form::FormAnswers;
use crate::web::pages::admin_machines::owners_machine_for_co_admin;
use crate::web::pages::common::{
    ADMIN_MACHINE, ADMIN_MACHINES, ADMIN_MACHINES_REGISTRY_ADD, ADMIN_MACHINES_REGISTRY_REMOVE,
    answer, redirect,
};
use crate::web::pages::machines_shared::shown_time;
use crate::web::ui::hidden_field;

/// The form field the password comes in. Never repeated into a page.
const PASSWORD: &str = "password";

fn allows(machine: &Machine, word: &str) -> bool {
    machine.allowed.iter().any(|given| given == word)
}

fn has_feature(machine: &Machine, feature: &str) -> bool {
    machine.features.iter().any(|given| given == feature)
}

fn code_field(id: &str) -> Markup {
    html! {
        label for=(id) { (words::REGISTRIES_FIELD_CODE) }
        input.text-input id=(id) type="text" name="code" inputmode="numeric" pattern=(crate::machines::words::CODE_PATTERN)
            maxlength="7" autocomplete="one-time-code" aria-describedby=(format!("{id}-hint"));
        p.hint id=(format!("{id}-hint")) {
            (words::REGISTRIES_CODE_HINT) (' ')
            a href=(crate::web::pages::common::ADMIN_MACHINES_CODES) { (words::HOST_CODE_LINK) }
        }
    }
}

/// The section, under What this host allows.
pub fn section(machine: &Machine) -> Markup {
    if !machine.paired {
        return html! {};
    }
    html! {
        section.registry-logins aria-labelledby="registries" {
            h2 #registries { (words::REGISTRIES_HEADING) }
            p { (words::REGISTRIES_INTRO) }
            // Not allowed comes first: like the machine page's other update
            // lines, "update Ghostship" is only asked for what it allows.
            @if !allows(machine, "registries") {
                p.notice { (words::REGISTRIES_OFF) }
            } @else if !has_feature(machine, FEATURE_REGISTRIES) {
                p.notice { (words::REGISTRIES_OLDER) }
            } @else {
                @match machines::registries::listed(&machine.id) {
                    None => p.notice { (words::REGISTRIES_NOT_SENT) },
                    Some((_, logins)) if logins.is_empty() => p { (words::REGISTRIES_NONE) },
                    Some((_, logins)) => {
                        div.table-scroll {
                            table.container-table.registries-table {
                                thead {
                                    tr {
                                        th scope="col" { (words::REGISTRIES_COL_REGISTRY) }
                                        th scope="col" { (words::REGISTRIES_COL_USER) }
                                        th scope="col" { (words::REGISTRIES_COL_FROM) }
                                        th scope="col" { (words::REGISTRIES_COL_USED) }
                                        td {}
                                    }
                                }
                                tbody {
                                    @for login in &logins {
                                        tr {
                                            th scope="row" { code { (login.registry) } }
                                            td { (login.username) }
                                            td {
                                                @if login.from_host_file { (words::REGISTRIES_FROM_FILE) } @else { (words::REGISTRIES_FROM_HERE) }
                                                @if let Some(result) = &login.last_result { br; span.muted { (result) } }
                                            }
                                            td { (shown_time(login.last_used_at)) }
                                            td.row-actions {
                                                @if !login.from_host_file {
                                                    form.registry-remove method="post" action=(ADMIN_MACHINES_REGISTRY_REMOVE) {
                                                        (hidden_field("id", &machine.id))
                                                        (hidden_field("registry", &login.registry))
                                                        (code_field(&format!("remove-code-{}", login.registry.replace([':', '.'], "-"))))
                                                        button.button.button-danger type="submit" { (words::REGISTRIES_REMOVE) }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                form.registry-add method="post" action=(ADMIN_MACHINES_REGISTRY_ADD) autocomplete="off" {
                    (hidden_field("id", &machine.id))
                    div.field {
                        label for="registry-host" { (words::REGISTRIES_FIELD_REGISTRY) }
                        input.text-input #registry-host type="text" name="registry" required
                            maxlength=(MAX_REGISTRY) autocomplete="off" spellcheck="false" aria-describedby="registry-host-hint";
                        p.hint #registry-host-hint { (words::REGISTRIES_FIELD_REGISTRY_HINT) }
                    }
                    div.field {
                        label for="registry-user" { (words::REGISTRIES_FIELD_USER) }
                        input.text-input #registry-user type="text" name="username" required
                            maxlength=(MAX_USERNAME) autocomplete="off" spellcheck="false";
                    }
                    div.field {
                        label for="registry-password" { (words::REGISTRIES_FIELD_PASSWORD) }
                        input.text-input #registry-password type="password" name=(PASSWORD) required
                            maxlength=(MAX_PASSWORD) autocomplete="new-password";
                    }
                    div.field { (code_field("registry-code")) }
                    button.button type="submit" { (words::REGISTRIES_ADD) }
                }
            }
        }
    }
}

fn back(id: &str, ok: bool, said: String) -> Response {
    let token = machines::keep_answer(ok, said);
    redirect(&[ADMIN_MACHINE, "?id=", id, "&answer=", &token, "#registries"].concat())
}

/// Six digits (spaces aside), none, or refused here so a typing slip
/// doesn't use up one of the machine's wrong-code tries.
fn code_of(answers: &FormAnswers) -> Result<Option<String>, ()> {
    let code: String = answer(answers, "code")
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if code.is_empty() {
        Ok(None)
    } else if code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit()) {
        Ok(Some(code))
    } else {
        Err(())
    }
}

/// The form's fields without the password.
fn without_password(answers: &FormAnswers) -> FormAnswers {
    FormAnswers::from_pairs(
        answers
            .pairs()
            .filter(|(name, _)| *name != PASSWORD)
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect(),
    )
}

async fn log(
    context: &crate::web::Context,
    admin: crate::auth::AdminSession,
    id: &str,
    what: String,
) {
    let (from, at, machine) = (context.from, crate::web::now(), id.to_string());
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

/// `POST /admin/machines/registry-add`.
pub async fn add(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    // Take the password out first: "Confirm it's you" sees only the rest.
    let password = answer(&answers, PASSWORD).to_string();
    let rest = Posted {
        context,
        answers: without_password(&answers),
    };
    let Posted { context, answers } =
        match crate::web::confirm::confirmed(rest, ADMIN_MACHINES_REGISTRY_ADD).await {
            Ok(posted) => posted,
            Err(page) => return page,
        };
    let admin = who.as_admin();
    let id = answer(&answers, "id").to_string();
    if owners_machine_for_co_admin(&context, admin.account_id(), &id)
        .await
        .unwrap_or(true)
    {
        return redirect(&[ADMIN_MACHINES, "?notice=owner_only"].concat());
    }
    let user = answer(&answers, "username").trim().to_string();
    let typed = answer(&answers, "registry").trim().to_string();
    if password.is_empty() || user.is_empty() || typed.is_empty() {
        // Also after "Confirm it's you", which never carries the password.
        return back(&id, false, words::REGISTRIES_MISSING.to_string());
    }
    let Ok(code) = code_of(&answers) else {
        return back(&id, false, words::CODE_BAD.to_string());
    };
    // Shown and logged as Ghostship will keep it.
    let registry = normal_registry(&typed).unwrap_or(typed);
    let hub = machines::Hub::new(context.state.db.clone());
    let came = hub
        .registry_login(
            &id,
            code.as_deref(),
            registry.clone(),
            user.clone(),
            password,
        )
        .await;
    let what = words::outcome_log(&words::registry_added_log(&registry, &user), &came);
    log(&context, admin, &id, what).await;
    let (ok, said) = words::answer(&came);
    back(&id, ok, said)
}

/// `POST /admin/machines/registry-remove`.
pub async fn remove(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } =
        match crate::web::confirm::confirmed(posted, ADMIN_MACHINES_REGISTRY_REMOVE).await {
            Ok(posted) => posted,
            Err(page) => return page,
        };
    let admin = who.as_admin();
    let id = answer(&answers, "id").to_string();
    if owners_machine_for_co_admin(&context, admin.account_id(), &id)
        .await
        .unwrap_or(true)
    {
        return redirect(&[ADMIN_MACHINES, "?notice=owner_only"].concat());
    }
    let Some(registry) = normal_registry(answer(&answers, "registry")) else {
        return back(&id, false, words::REGISTRIES_MISSING.to_string());
    };
    let Ok(code) = code_of(&answers) else {
        return back(&id, false, words::CODE_BAD.to_string());
    };
    let hub = machines::Hub::new(context.state.db.clone());
    let came = hub
        .registry_forget(&id, code.as_deref(), registry.clone())
        .await;
    let what = words::outcome_log(&words::registry_removed_log(&registry), &came);
    log(&context, admin, &id, what).await;
    let (ok, said) = words::answer(&came);
    back(&id, ok, said)
}

#[cfg(test)]
#[path = "../machine_registries_tests.rs"]
mod tests;

//! A container's console (C5 Task 8, decision 1).
//!
//! - `GET` the form (two-step): exec a command (a shell, or another) as a
//!   user, or attach to the container's own process.
//! - `POST` it (two-step, password confirmed): a one-use ticket and the
//!   terminal page. Only this page loosens the content policy, for the
//!   styles xterm.js makes; scripts stay Bottleship's own files.
//! - The page's WebSocket ([`super::container_console_socket`]) hands the
//!   ticket back and is relayed to the machine. One per admin per
//!   container. Opening and closing are logged, never what was typed.

use axum::response::Response;
use ghostship_proto::terminal::{FEATURE_CONSOLE, SHELLS, TerminalKind, WORD, user_ok};
use maud::{Markup, html};

use crate::auth::{AccountId, TwoStepAdminSession};
use crate::machines::consoles::{self, Asked};
use crate::machines::{self, Machine, words};
use crate::web::Posted;
use crate::web::confirm::Confirmed;
use crate::web::pages::admin_machines::owners_machine_for_co_admin;
use crate::web::pages::common::{
    ADMIN_MACHINES, ADMIN_MACHINES_CONSOLE, ADMIN_MACHINES_CONSOLE_SOCKET, answer, redirect,
};
use crate::web::pages::container_page::container_address;
use crate::web::request::Context;
use crate::web::ui::{Ui, hidden_field, page_titled};

/// Whether the console is offered for this container.
pub fn offered(
    machine: &Machine,
    container: &ghostship_proto::Container,
) -> Result<(), &'static str> {
    if !machine.allowed.iter().any(|word| word == WORD)
        || !machine
            .features
            .iter()
            .any(|feature| feature == FEATURE_CONSOLE)
    {
        return Err(words::CONSOLE_OFF);
    }
    if container.protected {
        return Err(words::CONSOLE_PROTECTED);
    }
    if container.state != "running" {
        return Err(words::CONSOLE_NOT_RUNNING);
    }
    Ok(())
}

pub(crate) fn console_address(machine: &str, container: &str) -> String {
    [
        ADMIN_MACHINES_CONSOLE,
        "?id=",
        &crate::web::form::percent_encode(machine),
        "&name=",
        &crate::web::form::percent_encode(container),
    ]
    .concat()
}

/// The Console button in a container's page head.
pub fn button(machine: &Machine, container: &ghostship_proto::Container) -> Markup {
    if offered(machine, container).is_err() {
        return html! {};
    }
    html! { a.button.button-secondary href=(console_address(&machine.id, &container.name)) { (words::CONSOLE) } }
}

#[allow(clippy::result_large_err)]
async fn load(
    context: &Context,
    account: AccountId,
    id: &str,
    name: &str,
) -> Result<(Machine, ghostship_proto::Container), Response> {
    if !words::container_name_ok(name) {
        return Err(redirect(ADMIN_MACHINES));
    }
    if owners_machine_for_co_admin(context, account, id)
        .await
        .unwrap_or(true)
    {
        return Err(redirect(&[ADMIN_MACHINES, "?notice=owner_only"].concat()));
    }
    let lookup = id.to_string();
    let Ok(Some(machine)) = context
        .state
        .db
        .read(move |db| machines::get(db, &lookup))
        .await
    else {
        return Err(redirect(ADMIN_MACHINES));
    };
    let Some(container) = machine
        .containers
        .iter()
        .find(|found| found.name == name)
        .cloned()
    else {
        return Err(redirect(ADMIN_MACHINES));
    };
    Ok((machine, container))
}

fn problem(title: &str, said: &str, back: &str) -> Response {
    let ui = Ui::current();
    let main = html! {
        h1 { (title) }
        p.notice.notice-important role="alert" { (said) }
        p { a href=(back) { (words::CONTAINER_BACK) } }
    };
    page_titled(&ui, title, false, main)
}

/// `GET /admin/machines/console?id=&name=`: the form.
pub async fn form(who: TwoStepAdminSession, context: Context) -> Response {
    let id = context.query.get("id").unwrap_or("").to_string();
    let name = context.query.get("name").unwrap_or("").to_string();
    let (machine, container) = match load(&context, who.account_id(), &id, &name).await {
        Ok(found) => found,
        Err(response) => return response,
    };
    let title = words::titled(words::CONSOLE, &container.name);
    let back = container_address(&machine.id, &container.name, None);
    if let Err(said) = offered(&machine, &container) {
        return problem(&title, said, &back);
    }
    let ui = Ui::current();
    let main = html! {
        h1 { (title) }
        p { (words::CONSOLE_INTRO) }
        (start_form(&machine, &container))
        p { a href=(back) { (words::CONTAINER_BACK) } }
    };
    page_titled(&ui, &title, false, main)
}

/// The form that starts a console: how, which shell, as whom. Its button asks for the
/// password and goes on to the terminal page. On the full console page, and in the container
/// page's Console tab.
pub fn start_form(machine: &Machine, container: &ghostship_proto::Container) -> Markup {
    html! {
        form.console-form method="post" action=(ADMIN_MACHINES_CONSOLE) {
            (hidden_field("id", &machine.id))
            (hidden_field("name", &container.name))
            fieldset {
                legend { (words::CONSOLE_KIND) }
                div.choice {
                    input #console-exec type="radio" name="kind" value="exec" checked;
                    label for="console-exec" { (words::CONSOLE_EXEC) }
                }
                div.choice {
                    input #console-attach type="radio" name="kind" value="attach" aria-describedby="console-attach-hint";
                    label for="console-attach" { (words::CONSOLE_ATTACH) }
                }
                p.hint #console-attach-hint { (words::CONSOLE_ATTACH_SAYS) }
            }
            div.field {
                label for="console-shell" { (words::CONSOLE_COMMAND) }
                select #console-shell name="shell" {
                    @for shell in SHELLS { option value=(shell) { (shell) } }
                }
            }
            div.field {
                label for="console-other" { (words::CONSOLE_OTHER) }
                p.hint #console-other-hint { (words::CONSOLE_OTHER_HINT) }
                input.text-input #console-other type="text" name="other" maxlength="1024" autocomplete="off" spellcheck="false" aria-describedby="console-other-hint";
            }
            div.field {
                label for="console-user" { (words::CONSOLE_USER) }
                p.hint #console-user-hint { (words::CONSOLE_USER_HINT) }
                input.text-input #console-user type="text" name="user" maxlength="64" autocomplete="off" spellcheck="false" aria-describedby="console-user-hint";
            }
            button.button type="submit" { (words::CONSOLE_OPEN) }
        }
    }
}

/// The form's request, or `None` if it doesn't read.
pub fn asked_from(
    account: AccountId,
    machine: &str,
    container: &str,
    answers: &crate::web::form::FormAnswers,
) -> Option<Asked> {
    let attach = answer(answers, "kind") == "attach";
    let user = answer(answers, "user").trim().to_string();
    let other = answer(answers, "other").trim();
    let command = if attach {
        Vec::new()
    } else if other.is_empty() {
        let shell = answer(answers, "shell");
        vec![SHELLS.iter().find(|known| **known == shell)?.to_string()]
    } else {
        ghostship_proto::create::split_command(other)?
    };
    let open = ghostship_proto::terminal::TerminalOpen {
        id: 0,
        at: 0,
        session: "0".repeat(32),
        container: container.to_string(),
        kind: if attach {
            TerminalKind::Attach
        } else {
            TerminalKind::Exec
        },
        command,
        user: if attach { String::new() } else { user },
        rows: 0,
        cols: 0,
    };
    if ghostship_proto::terminal::problem(&open).is_some() || !user_ok(&open.user) {
        return None;
    }
    Some(Asked {
        account,
        machine: machine.to_string(),
        container: open.container,
        kind: open.kind,
        command: open.command,
        user: open.user,
    })
}

/// `POST /admin/machines/console`: a ticket and the terminal page.
pub async fn open(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let id = answer(&answers, "id").to_string();
    let name = answer(&answers, "name").to_string();
    let (machine, container) = match load(&context, who.account_id(), &id, &name).await {
        Ok(found) => found,
        Err(response) => return response,
    };
    let title = words::titled(words::CONSOLE, &container.name);
    let back = container_address(&machine.id, &container.name, None);
    if let Err(said) = offered(&machine, &container) {
        return problem(&title, said, &back);
    }
    let Some(asked) = asked_from(who.account_id(), &machine.id, &container.name, &answers) else {
        return problem(
            &title,
            words::CONSOLE_BAD,
            &console_address(&machine.id, &container.name),
        );
    };
    let Some(ticket) = consoles::issue(asked) else {
        return problem(&title, words::CONSOLE_GONE, &back);
    };
    let ui = Ui::current();
    // The ticket goes as the socket's first message, never in an address
    // (where proxies and logs would keep it).
    let socket = ADMIN_MACHINES_CONSOLE_SOCKET;
    let main = html! {
        div.console-page {
            header.console-head {
                h1 { (title) }
                p.console-state #console-state role="status" aria-live="polite" { (words::CONSOLE_CONNECTING) }
                button.button.button-secondary #console-close type="button" hidden { (words::CONSOLE_CLOSE) }
                a.button.button-secondary #console-again href=(console_address(&machine.id, &container.name)) hidden { (words::CONSOLE_AGAIN) }
                a href=(back) { (words::CONTAINER_BACK) }
            }
            noscript { p.notice.notice-important { (words::CONSOLE_NEEDS_SCRIPT) } }
            div.console-screen #console data-socket=(socket) data-ticket=(ticket) data-ended=(words::CONSOLE_ENDED) {}
            link rel="stylesheet" href=(crate::web::assets::XTERM_STYLE_PATH);
            script src=(crate::web::assets::XTERM_SCRIPT_PATH) defer {}
            script src=(crate::web::assets::XTERM_FIT_SCRIPT_PATH) defer {}
            script src=(crate::web::assets::CONSOLE_SCRIPT_PATH) defer {}
        }
    };
    let mut response = page_titled(&ui, &title, false, main);
    if let Some(policy) = crate::web::page_policy_for_console() {
        response
            .headers_mut()
            .insert(axum::http::header::CONTENT_SECURITY_POLICY, policy);
        response.extensions_mut().insert(crate::web::OwnPolicy);
    }
    // The ticket is in the page: never kept by the browser or a proxy.
    response.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    response
}

#[cfg(test)]
#[path = "../container_console_tests.rs"]
mod tests;

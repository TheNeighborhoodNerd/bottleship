//! Renaming and removing a container (C5 Task 2): the two forms on the
//! container page and `POST /admin/machines/change`. The machine must allow
//! the word and its Ghostship must read the request (`more_actions`);
//! Ghostship checks it all again, and refuses quadlets (their file is in
//! Stacks), protected containers and a running one for remove.

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{Event, TwoStepAdminSession, record_admin_change};
use crate::machines::{self, Machine, words};
use crate::web::confirm::Confirmed;
use crate::web::pages::admin_machines::owners_machine_for_co_admin;
use crate::web::pages::common::{ADMIN_MACHINES, ADMIN_MACHINES_CHANGE, answer, redirect};
use crate::web::pages::container_page::container_address;
use crate::web::pages::containers_section::{self, Part};
use crate::web::ui::hidden_field;
use crate::web::{Posted, now};
use ghostship_proto::inspect::ContainerDetails;
use ghostship_proto::{Container, ContainerChange, RESTART_POLICIES, network_name_ok};

/// The Rename and Remove forms, each only where it can be used: allowed,
/// read by the machine's Ghostship, not protected; Remove only when stopped.
pub fn forms(machine: &Machine, container: &Container) -> Markup {
    let rename = machine.can_change("rename") && !container.protected;
    let stopped = container.state != "running" && container.state != "paused";
    let remove = machine.can_change("remove") && !container.protected && stopped;
    if !rename && !remove {
        return html! {};
    }
    html! {
        section.container-changes aria-labelledby="container-changes" {
            h2 #container-changes { (words::CHANGES_HEADING) }
            @if rename {
                form.inline-form method="post" action=(ADMIN_MACHINES_CHANGE) {
                    (hidden_field("id", &machine.id))
                    (hidden_field("container", &container.name))
                    (hidden_field("change", "rename"))
                    label for="rename-to" { (words::RENAME_LABEL) }
                    input.text-input #rename-to type="text" name="to" value=(container.name)
                        maxlength="128" required pattern=(words::CONTAINER_NAME_PATTERN)
                        autocomplete="off" spellcheck="false" aria-describedby="rename-hint";
                    p.hint #rename-hint { (words::RENAME_HINT) }
                    button.button.button-secondary type="submit" { (words::RENAME_BUTTON) }
                }
            }
            @if remove {
                form.inline-form method="post" action=(ADMIN_MACHINES_CHANGE) {
                    (hidden_field("id", &machine.id))
                    (hidden_field("container", &container.name))
                    (hidden_field("change", "remove"))
                    div.choice {
                        input #remove-volumes type="checkbox" name="unnamed_volumes" value="yes" aria-describedby="remove-hint";
                        label for="remove-volumes" { (words::REMOVE_VOLUMES_LABEL) }
                    }
                    p.hint #remove-hint { (words::REMOVE_HINT) }
                    button.button.button-danger type="submit" { (words::remove_button(&container.name)) }
                }
            }
        }
    }
}

/// C5 Task 3: the restart policy and the networks of a container, changed
/// while it runs. Not for a quadlet (its file in Stacks says both).
pub fn settings_forms(machine: &Machine, details: &ContainerDetails) -> Markup {
    if !machine.can_change("reconfigure") {
        return html! {};
    }
    if details.quadlet_unit.is_some() {
        return html! { p.hint { (words::SETTINGS_QUADLET) } };
    }
    // The engine's own modes can't be joined or left.
    let own_mode = matches!(details.network_mode.as_str(), "host" | "none")
        || details.network_mode.starts_with("container:");
    let joined: Vec<&str> = details
        .networks
        .iter()
        .map(|network| network.network.name.as_str())
        .collect();
    let current = details.restart_policy.as_str();
    html! {
        section.container-changes aria-labelledby="container-settings" {
            h2 #container-settings { (words::SETTINGS_HEADING) }
            form.inline-form method="post" action=(ADMIN_MACHINES_CHANGE) {
                (hidden_field("id", &machine.id))
                (hidden_field("container", &details.name))
                (hidden_field("change", "restart_policy"))
                label for="restart-policy" { (words::RESTART_POLICY_LABEL) }
                select #restart-policy name="policy" {
                    @for policy in RESTART_POLICIES {
                        option value=(policy) selected[policy == current || (current.is_empty() && policy == "no")] {
                            (words::restart_policy_words(policy))
                        }
                    }
                }
                button.button.button-secondary type="submit" { (words::RESTART_POLICY_BUTTON) }
            }
            @if own_mode {
                p.hint { (words::NETWORK_OWN_MODE) }
            } @else {
                form.inline-form method="post" action=(ADMIN_MACHINES_CHANGE) {
                    (hidden_field("id", &machine.id))
                    (hidden_field("container", &details.name))
                    (hidden_field("change", "join_network"))
                    label for="join-network" { (words::JOIN_NETWORK_LABEL) }
                    input.text-input #join-network type="text" name="network" maxlength="128" required
                        pattern=(words::CONTAINER_NAME_PATTERN) autocomplete="off" spellcheck="false";
                    button.button.button-secondary type="submit" { (words::JOIN_NETWORK_BUTTON) }
                }
                // Leaving the only network cuts the container off: that one
                // asks first (`last`).
                @for network in &joined {
                    form.inline-form method="post" action=(ADMIN_MACHINES_CHANGE) {
                        (hidden_field("id", &machine.id))
                        (hidden_field("container", &details.name))
                        (hidden_field("change", "leave_network"))
                        (hidden_field("network", network))
                        @if joined.len() == 1 { (hidden_field("last", "yes")) }
                        button.button.button-secondary type="submit" { (words::leave_network_button(network)) }
                    }
                }
            }
        }
    }
}

/// The page before a container leaves its only network: it can't be
/// reached afterwards, by other containers or through its ports.
fn leave_last_page(machine: &str, container: &str, network: &str) -> Response {
    let ui = crate::web::ui::Ui::current();
    let heading = words::leave_last_heading(container, network);
    let main = html! {
        h1 { (heading) }
        p { (words::LEAVE_LAST_SAYS) }
        form.inline-form method="post" action=(ADMIN_MACHINES_CHANGE) {
            (hidden_field("id", machine))
            (hidden_field("container", container))
            (hidden_field("change", "leave_network"))
            (hidden_field("network", network))
            (hidden_field("last", "yes"))
            (hidden_field("sure", "yes"))
            button.button.button-danger type="submit" { (words::leave_network_button(network)) }
        }
        a.button.button-secondary
            href=(container_address(machine, container, Some(crate::web::pages::container_page::Tab::Details.key())))
            { (words::CANCEL) }
    };
    crate::web::ui::page_titled(&ui, &heading, false, main)
}

/// The change a form asked for, or `None` when it isn't one.
pub fn asked(answers: &crate::web::form::FormAnswers) -> Option<ContainerChange> {
    match answer(answers, "change") {
        "rename" => {
            let to = answer(answers, "to").trim().to_string();
            words::container_name_ok(&to).then_some(ContainerChange::Rename { to })
        }
        "remove" => Some(ContainerChange::Remove {
            unnamed_volumes: answer(answers, "unnamed_volumes") == "yes",
        }),
        "restart_policy" => {
            let policy = answer(answers, "policy");
            RESTART_POLICIES
                .contains(&policy)
                .then(|| ContainerChange::RestartPolicy {
                    policy: policy.to_string(),
                })
        }
        "join_network" | "leave_network" => {
            let network = answer(answers, "network").trim().to_string();
            if !network_name_ok(&network) {
                return None;
            }
            Some(if answer(answers, "change") == "join_network" {
                ContainerChange::JoinNetwork { network }
            } else {
                ContainerChange::LeaveNetwork { network }
            })
        }
        _ => None,
    }
}

/// `POST /admin/machines/change`: rename or remove a container. Logged like
/// an action; the answer is shown on the container's page (its new name's
/// after a rename), or on the machine's containers after a remove.
pub async fn change(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let admin = who.as_admin();
    let Posted { context, answers } = posted;
    let id = answer(&answers, "id").to_string();
    // On the Admin's machine, the Admin's alone (#211).
    if owners_machine_for_co_admin(&context, admin.account_id(), &id)
        .await
        .unwrap_or(true)
    {
        return redirect(&[ADMIN_MACHINES, "?notice=owner_only"].concat());
    }
    let container = answer(&answers, "container").to_string();
    let Some(change) = asked(&answers) else {
        return redirect(&container_address(&id, &container, None));
    };
    if !words::container_name_ok(&container) {
        return redirect(ADMIN_MACHINES);
    }
    let lookup = id.clone();
    let word = change.word();
    let allows = context
        .state
        .db
        .read(move |db| machines::get(db, &lookup))
        .await
        .ok()
        .flatten()
        .is_some_and(|machine| machine.can_change(word));
    if let ContainerChange::LeaveNetwork { network } = &change
        && answer(&answers, "last") == "yes"
        && answer(&answers, "sure") != "yes"
    {
        return leave_last_page(&id, &container, network);
    }
    if !allows {
        let (ok, said) = words::answer(&machines::Answer::Refused(words::not_allowed(word)));
        let token = machines::keep_answer(ok, said);
        return redirect(
            &[
                container_address(&id, &container, None).as_str(),
                "&answer=",
                &token,
            ]
            .concat(),
        );
    }
    let db = context.state.db.clone();
    let (from, machine) = (context.from, id.clone());
    let (acted_on, asked_change) = (container.clone(), change.clone());
    let done = tokio::spawn(async move {
        let hub = machines::Hub::new(db.clone());
        let came = hub.change(&machine, &acted_on, asked_change.clone()).await;
        let what = words::outcome_log(&words::change_log(&asked_change, &acted_on), &came);
        let at = now();
        let logged = db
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
        if let Err(error) = logged {
            crate::web::log_problem(&crate::auth::AuthError::Db(error));
        }
        came
    })
    .await;
    let came = done.unwrap_or(machines::Answer::NoAnswer);
    let worked = matches!(came, machines::Answer::Done(_));
    let (ok, said) = words::answer(&came);
    let token = machines::keep_answer(ok, said);
    let back = match (&change, worked) {
        // The new name may not be in the host's list yet.
        (ContainerChange::Rename { to }, true) => [
            container_address(&id, to, None).as_str(),
            crate::web::pages::container_page::AFTER_ACTION,
        ]
        .concat(),
        (ContainerChange::Remove { .. }, true) => {
            let tab = containers_section::address(Part::Containers, Some(&id));
            return redirect(&[tab.as_str(), "&answer=", &token].concat());
        }
        (
            ContainerChange::RestartPolicy { .. }
            | ContainerChange::JoinNetwork { .. }
            | ContainerChange::LeaveNetwork { .. },
            _,
        ) => container_address(
            &id,
            &container,
            Some(crate::web::pages::container_page::Tab::Details.key()),
        ),
        _ => container_address(&id, &container, None),
    };
    redirect(&[back.as_str(), "&answer=", &token].concat())
}

#[cfg(test)]
#[path = "../container_changes_tests.rs"]
mod tests;

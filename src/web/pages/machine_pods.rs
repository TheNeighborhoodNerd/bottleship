//! A machine's pods (C5 Task 2b, from the Cockpit study): on its
//! Containers tab, each pod with its containers under it and the actions
//! that fit its state, and `POST /admin/machines/pod`. Removing a pod first
//! lists the containers that go with it. Ghostship checks everything again
//! (protected members, quadlet pods through systemd, remove only stopped).

use axum::response::Response;
use ghostship_proto::podman::{Pod, PodAction};
use maud::{Markup, html};

use crate::auth::{Event, TwoStepAdminSession, record_admin_change};
use crate::machines::{self, Machine, words};
use crate::web::confirm::Confirmed;
use crate::web::pages::admin_machines::owners_machine_for_co_admin;
use crate::web::pages::common::{
    ADMIN_MACHINES, ADMIN_MACHINES_POD, ADMIN_MACHINES_POD_CREATE, ADMIN_STACK_NEW, answer,
    redirect,
};
use crate::web::pages::container_page::container_address;
use crate::web::pages::containers_section::{self, Part};
use crate::web::ui::{Ui, hidden_field, page_titled};
use crate::web::{Posted, now};

/// Whether the machine shows its pods: it allows `pods` and its Ghostship
/// can list them.
pub fn shown(machine: &Machine) -> bool {
    machine.allowed.iter().any(|word| word == "pods")
        && machine
            .features
            .iter()
            .any(|feature| feature == ghostship_proto::podman::FEATURE_PODS)
}

/// How a pod can be added here: a `.pod` file through Stacks where
/// Bottleship writes stacks (decision 3), otherwise through the engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddPod {
    Quadlet,
    Engine,
    No,
}

pub fn add_pod(machine: &Machine) -> AddPod {
    let allows = |word: &str| machine.allowed.iter().any(|given| given == word);
    let has = |feature: &str| machine.features.iter().any(|given| given == feature);
    if ghostship_proto::stacks::powers::writes_stacks(&machine.allowed)
        && has(ghostship_proto::stacks::FEATURE_STACKS)
    {
        AddPod::Quadlet
    } else if allows("create") && has(ghostship_proto::podman::FEATURE_POD_CREATE) {
        AddPod::Engine
    } else {
        AddPod::No
    }
}

fn add_pod_part(machine: &Machine) -> Markup {
    match add_pod(machine) {
        AddPod::No => html! { p.hint { (words::PODS_ADD_HINT) } },
        AddPod::Quadlet => html! {
            p {
                a.button.button-secondary href=([ADMIN_STACK_NEW, "?machine=", &crate::web::form::percent_encode(&machine.id), "&starter=pod"].concat()) {
                    (words::POD_ADD)
                }
            }
        },
        AddPod::Engine => html! {
            details.add-pod {
                summary { (words::POD_ADD) }
                form method="post" action=(ADMIN_MACHINES_POD_CREATE) {
                    (hidden_field("id", &machine.id))
                    div.field {
                        label for="pod-name" { (words::POD_NAME_LABEL) }
                        input.text-input #pod-name type="text" name="name" maxlength="64" required
                            pattern=(words::CONTAINER_NAME_PATTERN) autocomplete="off" spellcheck="false";
                    }
                    div.field {
                        label for="pod-ports" { (words::POD_PORTS_LABEL) }
                        p.hint #pod-ports-hint { (words::POD_PORTS_HINT) }
                        textarea.text-input #pod-ports name="ports" rows="3" aria-describedby="pod-ports-hint" {}
                    }
                    p.hint { (words::POD_ENGINE_HINT) }
                    button.button type="submit" { (words::POD_ADD_BUTTON) }
                }
            }
        },
    }
}

/// The Pods section. `pods`: what the machine answered (`Err`: why not).
/// `locked`: a Co-Admin on the Admin's machine (the list only).
pub fn section(
    machine: &Machine,
    pods: &Result<Vec<Pod>, machines::Answer>,
    locked: bool,
) -> Markup {
    html! {
        section.machine-pods aria-labelledby="pods-heading" {
            h2 #pods-heading { (words::PODS_HEADING) }
            p.hint { (words::PODS_INTRO) }
            @if !locked { (add_pod_part(machine)) }
            @match pods {
                Err(why) => p.notice { (words::answer(why).1) },
                Ok(pods) if pods.is_empty() => p { (words::PODS_NONE) },
                Ok(pods) => {
                    ul.pod-list {
                        @for pod in pods {
                            li.pod { (pod_card(machine, pod, locked)) }
                        }
                    }
                }
            }
        }
    }
}

fn pod_card(machine: &Machine, pod: &Pod, locked: bool) -> Markup {
    let quadlet = pod.unit.is_some();
    let actions: Vec<PodAction> = PodAction::ALL
        .into_iter()
        .filter(|action| !locked && machine.allowed.iter().any(|word| word == action.word()))
        .filter(|action| action.fits(&pod.state, quadlet))
        .collect();
    html! {
        div.pod-head {
            h3 { (pod.name) }
            span.muted { (pod.state) @if quadlet { (words::DOT) (words::POD_QUADLET) } }
            @if !pod.ports.is_empty() {
                span.muted {
                    (words::DOT)
                    @for (index, port) in pod.ports.iter().enumerate() {
                        @if index > 0 { (words::COMMA) }
                        (port.host_port) "/" (port.protocol)
                    }
                }
            }
            div.pod-actions {
                @for action in &actions {
                    form.inline-form method="post" action=(ADMIN_MACHINES_POD) {
                        (hidden_field("id", &machine.id))
                        (hidden_field("pod", &pod.name))
                        (hidden_field("action", action.word()))
                        @if *action == PodAction::Remove {
                            button.button.button-danger type="submit" { (words::pod_button(*action)) }
                        } @else {
                            button.button.button-secondary type="submit" { (words::pod_button(*action)) }
                        }
                    }
                }
            }
        }
        @if pod.members.is_empty() {
            p.muted { (words::POD_NO_MEMBERS) }
        } @else {
            ul.pod-members {
                @for member in &pod.members {
                    li {
                        @if words::container_name_ok(&member.name) {
                            a href=(container_address(&machine.id, &member.name, None)) { (member.name) }
                        } @else {
                            (member.name)
                        }
                        span.muted { (words::DOT) (member.state) }
                    }
                }
            }
        }
    }
}

/// The page before a pod is removed: the containers that go with it.
fn remove_page(machine: &Machine, pod: &Pod) -> Response {
    let ui = Ui::current();
    let heading = words::pod_remove_heading(&pod.name);
    let main = html! {
        h1 { (heading) }
        @if pod.members.is_empty() {
            p { (words::POD_REMOVE_NOTHING) }
        } @else {
            p { (words::POD_REMOVE_LIST) }
            ul { @for member in &pod.members { li { code { (member.name) } } } }
        }
        form.inline-form method="post" action=(ADMIN_MACHINES_POD) {
            (hidden_field("id", &machine.id))
            (hidden_field("pod", &pod.name))
            (hidden_field("action", PodAction::Remove.word()))
            (hidden_field("sure", "yes"))
            button.button.button-danger type="submit" { (words::pod_remove_button(&pod.name, pod.members.len())) }
        }
        a.button.button-secondary href=(containers_section::address(Part::Containers, Some(&machine.id))) { (words::CANCEL) }
    };
    page_titled(&ui, &heading, false, main)
}

/// `POST /admin/machines/pod`: start, stop, restart or remove a pod.
/// Remove shows its containers first and only goes ahead with `sure`.
pub async fn action(who: TwoStepAdminSession, posted: Posted) -> Response {
    // Everyday, except removing one (#636).
    let safe = PodAction::from_word(answer(&posted.answers, "action")) != Some(PodAction::Remove);
    let posted = match crate::web::confirm::confirmed_unless(posted, safe).await {
        Ok(posted) => posted,
        Err(page) => return page,
    };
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
    let pod = answer(&answers, "pod").to_string();
    let Some(action) = PodAction::from_word(answer(&answers, "action")) else {
        return redirect(&containers_section::address(Part::Containers, Some(&id)));
    };
    if !words::container_name_ok(&pod) {
        return redirect(ADMIN_MACHINES);
    }
    let back = |ok: bool, said: String| {
        let token = machines::keep_answer(ok, said);
        redirect(
            &[
                containers_section::address(Part::Containers, Some(&id)).as_str(),
                "&answer=",
                &token,
            ]
            .concat(),
        )
    };
    let lookup = id.clone();
    let Ok(Some(machine)) = context
        .state
        .db
        .read(move |db| machines::get(db, &lookup))
        .await
    else {
        return redirect(ADMIN_MACHINES);
    };
    let hub = machines::Hub::new(context.state.db.clone());
    if action == PodAction::Remove && answer(&answers, "sure") != "yes" {
        return match hub.pods(&id).await {
            Ok(pods) => match pods.into_iter().find(|found| found.name == pod) {
                Some(found) => remove_page(&machine, &found),
                None => back(false, words::POD_REMOVE_GONE.to_string()),
            },
            Err(why) => {
                let (ok, said) = words::answer(&why);
                back(ok, said)
            }
        };
    }
    let db = context.state.db.clone();
    let (from, machine_id, name) = (context.from, id.clone(), pod.clone());
    let done = tokio::spawn(async move {
        let came = hub.pod_action(&machine_id, &name, action).await;
        let what = words::outcome_log(&words::pod_log(action.word(), &name), &came);
        let at = now();
        let logged = db
            .call(move |db| {
                let machine = machines::get(db, &machine_id)?
                    .map(|m| m.name)
                    .unwrap_or_default();
                record_admin_change(
                    db,
                    at,
                    &admin,
                    Event::SettingChanged,
                    words::LOG_SUBJECT,
                    Some((&machine, &what)),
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
    let (ok, said) = words::answer(&came);
    back(ok, said)
}

/// `POST /admin/machines/pod/create`: an empty pod through the engine,
/// where there is no quadlet folder to write one in.
pub async fn create(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let admin = who.as_admin();
    let Posted { context, answers } = posted;
    let id = answer(&answers, "id").to_string();
    if owners_machine_for_co_admin(&context, admin.account_id(), &id)
        .await
        .unwrap_or(true)
    {
        return redirect(&[ADMIN_MACHINES, "?notice=owner_only"].concat());
    }
    let back = |ok: bool, said: String| {
        let token = machines::keep_answer(ok, said);
        redirect(
            &[
                containers_section::address(Part::Containers, Some(&id)).as_str(),
                "&answer=",
                &token,
            ]
            .concat(),
        )
    };
    let name = answer(&answers, "name").trim().to_string();
    let Some(ports) = ghostship_proto::podman::parse_pod_ports(answer(&answers, "ports")) else {
        return back(false, words::POD_PORTS_BAD.to_string());
    };
    if !ghostship_proto::podman::pod_name_ok(&name) {
        return back(false, words::POD_NAME_BAD.to_string());
    }
    let hub = machines::Hub::new(context.state.db.clone());
    let came = hub.pod_create(&id, &name, ports).await;
    let what = words::outcome_log(&words::pod_log("create", &name), &came);
    let (db, from, at, machine_id) = (context.state.db.clone(), context.from, now(), id.clone());
    let logged = db
        .call(move |db| {
            let machine = machines::get(db, &machine_id)?
                .map(|m| m.name)
                .unwrap_or_default();
            record_admin_change(
                db,
                at,
                &admin,
                Event::SettingChanged,
                words::LOG_SUBJECT,
                Some((&machine, &what)),
                from,
            )
        })
        .await;
    if let Err(error) = logged {
        crate::web::log_problem(&crate::auth::AuthError::Db(error));
    }
    let (ok, said) = words::answer(&came);
    back(ok, said)
}

#[cfg(test)]
#[path = "../machine_pods_tests.rs"]
mod tests;

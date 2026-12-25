//! Add volume and Add network on a machine's storage page (C5 Task 10).
//! Both are a folded form above the table; Ghostship checks everything
//! again (the word `storage_create`, names, folders inside the bind roots,
//! macvlan's interface).

use axum::response::Response;
use ghostship_proto::stacks::powers::Limits;
use ghostship_proto::storage_create::{
    FEATURE_STORAGE_CREATE, Made, NetworkDriver, NetworkSpec, VolumeSpec, WORD, parse_pairs,
    problem,
};
use maud::{Markup, html};

use crate::auth::{Event, TwoStepAdminSession, record_admin_change};
use crate::machines::{self, Machine, words};
use crate::web::confirm::Confirmed;
use crate::web::form::FormAnswers;
use crate::web::pages::common::{ADMIN_MACHINES, ADMIN_MACHINES_STORAGE_CREATE, answer, redirect};
use crate::web::pages::machine_storage::{Part, storage_address};
use crate::web::ui::hidden_field;
use crate::web::{Posted, now};

/// Whether the machine makes volumes and networks for Bottleship.
pub fn offered(machine: &Machine) -> bool {
    machine.allowed.iter().any(|word| word == WORD)
        && machine
            .features
            .iter()
            .any(|feature| feature == FEATURE_STORAGE_CREATE)
}

/// The folded form for the part (Volumes or Networks).
pub fn add_form(machine: &Machine, part: Part) -> Markup {
    if !offered(machine) {
        return html! { p.hint { (words::STORAGE_CREATE_OFF) } };
    }
    html! {
        details.storage-add {
            @match part {
                Part::Networks => {
                    summary.button.button-secondary { (words::NETWORK_ADD) }
                    (network_fields(machine))
                }
                _ => {
                    summary.button.button-secondary { (words::VOLUME_ADD) }
                    (volume_fields(machine))
                }
            }
        }
    }
}

fn volume_fields(machine: &Machine) -> Markup {
    html! {
        form.storage-add-form method="post" action=(ADMIN_MACHINES_STORAGE_CREATE) {
            (hidden_field("id", &machine.id))
            (hidden_field("kind", "volume"))
            div.field {
                label for="volume-name" { (words::STORAGE_NAME) }
                input.text-input #volume-name type="text" name="name" required maxlength="64" autocomplete="off" spellcheck="false";
            }
            div.field {
                label for="volume-options" { (words::VOLUME_OPTIONS) }
                p.hint #volume-options-hint { (words::VOLUME_OPTIONS_HINT) }
                textarea.text-input #volume-options name="options" rows="3" aria-describedby="volume-options-hint" {}
            }
            div.field {
                label for="volume-labels" { (words::FORM_LABELS) }
                p.hint #volume-labels-hint { (words::FORM_LABELS_HINT) }
                textarea.text-input #volume-labels name="labels" rows="3" aria-describedby="volume-labels-hint" {}
            }
            button.button type="submit" { (words::VOLUME_MAKE) }
        }
    }
}

fn network_fields(machine: &Machine) -> Markup {
    html! {
        form.storage-add-form method="post" action=(ADMIN_MACHINES_STORAGE_CREATE) {
            (hidden_field("id", &machine.id))
            (hidden_field("kind", "network"))
            div.field {
                label for="network-name" { (words::STORAGE_NAME) }
                input.text-input #network-name type="text" name="name" required maxlength="64" autocomplete="off" spellcheck="false";
            }
            div.field {
                label for="network-driver" { (words::NETWORK_DRIVER) }
                select #network-driver name="driver" aria-describedby="network-driver-hint" {
                    @for driver in NetworkDriver::ALL { option value=(driver.word()) { (driver.word()) } }
                }
                p.hint #network-driver-hint { (words::NETWORK_DRIVER_HINT) }
            }
            div.field {
                label for="network-parent" { (words::NETWORK_PARENT) }
                input.text-input #network-parent type="text" name="parent" maxlength="15" autocomplete="off" spellcheck="false";
            }
            div.field {
                label for="network-subnet" { (words::NETWORK_SUBNET) }
                p.hint #network-subnet-hint { (words::NETWORK_SUBNET_HINT) }
                input.text-input #network-subnet type="text" name="subnet" maxlength="64" autocomplete="off" spellcheck="false" aria-describedby="network-subnet-hint";
            }
            div.field {
                label for="network-gateway" { (words::NETWORK_GATEWAY) }
                input.text-input #network-gateway type="text" name="gateway" maxlength="64" autocomplete="off" spellcheck="false";
            }
            div.field {
                label for="network-range" { (words::NETWORK_RANGE) }
                input.text-input #network-range type="text" name="ip_range" maxlength="64" autocomplete="off" spellcheck="false";
            }
            div.choice {
                input #network-internal type="checkbox" name="internal" value="yes";
                label for="network-internal" { (words::NETWORK_INTERNAL) }
            }
            div.field {
                label for="network-labels" { (words::FORM_LABELS) }
                textarea.text-input #network-labels name="labels" rows="3" {}
            }
            button.button type="submit" { (words::NETWORK_MAKE) }
        }
    }
}

/// The form's request, or which words to say.
pub fn made_from(answers: &FormAnswers) -> Result<Made, &'static str> {
    let name = answer(answers, "name").trim().to_string();
    let labels = parse_pairs(answer(answers, "labels")).ok_or(words::FORM_BAD_LABELS)?;
    if answer(answers, "kind") == "network" {
        let driver =
            NetworkDriver::from_word(answer(answers, "driver")).ok_or(words::NETWORK_BAD)?;
        let text = |field: &str| answer(answers, field).trim().to_string();
        Ok(Made::Network(NetworkSpec {
            name,
            driver,
            subnet: text("subnet"),
            gateway: text("gateway"),
            ip_range: text("ip_range"),
            internal: answer(answers, "internal") == "yes",
            parent: if driver == NetworkDriver::Bridge {
                String::new()
            } else {
                text("parent")
            },
            labels,
        }))
    } else {
        let options = parse_pairs(answer(answers, "options")).ok_or(words::VOLUME_BAD_OPTIONS)?;
        Ok(Made::Volume(VolumeSpec {
            name,
            options,
            labels,
        }))
    }
}

/// `POST /admin/machines/storage/create`.
pub async fn create(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let id = answer(&answers, "id").to_string();
    let part = if answer(&answers, "kind") == "network" {
        Part::Networks
    } else {
        Part::Volumes
    };
    let back = |ok: bool, said: String| {
        let token = machines::keep_answer(ok, said);
        redirect(&[storage_address(&id, part).as_str(), "&answer=", &token].concat())
    };
    if crate::web::pages::admin_machines::owners_machine_for_co_admin(
        &context,
        who.account_id(),
        &id,
    )
    .await
    .unwrap_or(true)
    {
        return back(false, words::LOGS_OWNER_ONLY.to_string());
    }
    let lookup = id.clone();
    let Ok(Some(machine)) = context
        .state
        .db
        .read(move |db| machines::get(db, &lookup))
        .await
    else {
        return redirect(ADMIN_MACHINES);
    };
    let made = match made_from(&answers) {
        Ok(made) => made,
        Err(said) => return back(false, said.to_string()),
    };
    // Checked here for everything but the folder, which the machine checks
    // against its own bind roots (Bottleship doesn't know them all).
    let any_folder = Limits::new(
        &[ghostship_proto::stacks::powers::ALLOW_STACK_POWERS.to_string()],
        &[],
    );
    if let Some(why) = problem(&made, &any_folder) {
        return back(false, why);
    }
    let what = match &made {
        Made::Volume(volume) => words::volume_made_log(&volume.name),
        Made::Network(network) => words::network_made_log(&network.name, network.driver.word()),
    };
    let hub = machines::Hub::new(context.state.db.clone());
    let came = hub.storage_create(&machine.id, made).await;
    let logged = words::outcome_log(&what, &came);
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
                words::LOG_SUBJECT,
                Some((&name, &logged)),
                from,
            )
        })
        .await;
    if let Err(error) = recorded {
        crate::web::log_problem(&crate::auth::AuthError::Db(error));
    }
    let (ok, said) = words::answer(&came);
    back(ok, said)
}

#[cfg(test)]
#[path = "../storage_create_tests.rs"]
mod tests;

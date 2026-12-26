//! The Import page's parts for what other apps keep besides apps and status
//! checks (2026-12-14): stacks from Portainer, container alerts from
//! Dozzle and device names from Scanopy. Each file is read in memory and
//! shown first; nothing is kept between the pages but what the next form
//! itself sends back, which is checked as if it were typed by hand.

use axum::response::Response;
use ghostship_proto::app_files::App;
use ghostship_proto::stacks::{Engine, FolderRole, StackFile, StackKind, StackPlace};
use maud::{Markup, html};

use crate::auth::{AdminSession, Event, TwoStepAdminSession, record_admin_change};
use crate::imports::{dozzle, homelable, portainer, scanopy, words};
use crate::machines::alert_rules::Rule;
use crate::machines::alert_rules_form::describe;
use crate::network;
use crate::stacks::convert::convert;
use crate::stacks::words as stack_words;
use crate::web::confirm::Confirmed;
use crate::web::pages::admin_import_host::OnHosts;
use crate::web::pages::admin_stack::load;
use crate::web::pages::admin_stack_convert::stack_name_for;
use crate::web::pages::admin_stack_edit::{editor_form, problem_page};
use crate::web::pages::common::{
    ADMIN_IMPORT, ADMIN_IMPORT_ALERTS, ADMIN_IMPORT_ALERTS_CONFIRM, ADMIN_IMPORT_DEVICES,
    ADMIN_IMPORT_DEVICES_CONFIRM, ADMIN_IMPORT_HOMELABLE, ADMIN_IMPORT_HOMELABLE_CONFIRM,
    ADMIN_IMPORT_STACKS, ADMIN_IMPORT_STACKS_OPEN, ADMIN_NETWORK_MAP, answer, redirect,
    server_error,
};
use crate::web::text::Text;
use crate::web::ui::{Ui, hidden_field, page_titled, section_titled};
use crate::web::{Context, Posted, PostedList, Uploaded, now};

/// The rest of a form around a file: the other boxes and the boundaries.
const AROUND: usize = 16 * 1024;
pub const ALERTS_UPLOAD: usize = dozzle::MAX_BYTES + AROUND;
pub const DEVICES_UPLOAD: usize = scanopy::MAX_BYTES + AROUND;
pub const HOMELABLE_UPLOAD: usize = homelable::MAX_BYTES + AROUND;
pub const STACKS_UPLOAD: usize = portainer::MAX_UPLOAD + AROUND;
/// Every alert Bottleship keeps, as the form sends them back.
pub const ALERTS_FORM: usize = 128 * 1024;

/// One app's part of the Import page: a file to upload.
struct Part {
    /// What a host is asked for, if its file has a name of its own
    /// ([`super::admin_import_known`]).
    known: Option<&'static str>,
    id: &'static str,
    heading: &'static str,
    lead: &'static str,
    how: &'static str,
    to: &'static str,
    label: &'static str,
    hint: Option<&'static str>,
    accept: &'static str,
}

const PARTS: [Part; 4] = [
    Part {
        id: "import-stacks",
        known: Some("stacks"),
        heading: words::STACKS,
        lead: words::STACKS_LEAD,
        how: words::STACKS_HOW,
        to: ADMIN_IMPORT_STACKS,
        label: words::STACKS_FILE,
        hint: Some(words::STACKS_FILE_HINT),
        accept: ".gz,.tgz,.yml,.yaml",
    },
    Part {
        id: "import-alerts",
        known: Some("alerts"),
        heading: words::ALERTS,
        lead: words::ALERTS_LEAD,
        how: words::ALERTS_HOW,
        to: ADMIN_IMPORT_ALERTS,
        label: words::ALERTS_FILE,
        hint: None,
        accept: ".yml,.yaml",
    },
    Part {
        id: "import-devices",
        known: None,
        heading: words::DEVICES,
        lead: words::DEVICES_LEAD,
        how: words::DEVICES_HOW,
        to: ADMIN_IMPORT_DEVICES,
        label: words::DEVICES_FILE,
        hint: Some(words::DEVICES_FILE_HINT),
        accept: ".json,application/json",
    },
    Part {
        id: "import-homelable",
        known: Some("homelable"),
        heading: words::HOMELABLE,
        lead: words::HOMELABLE_LEAD,
        how: words::HOMELABLE_HOW,
        to: ADMIN_IMPORT_HOMELABLE,
        label: words::HOMELABLE_FILE,
        hint: None,
        accept: ".db,.yaml,.yml",
    },
];

fn upload(ui: &Ui, part: &Part, problem: Option<&str>) -> Markup {
    crate::web::ui::section_explained(
        ui,
        part.id,
        part.heading,
        html! { (part.how) },
        None,
        html! {
            p { (part.lead) }
            (file_form(part, problem))
        },
    )
}

fn file_form(part: &Part, problem: Option<&str>) -> Markup {
    let file = [part.id, "-file"].concat();
    let hint_id = [part.id, "-hint"].concat();
    let problem_id = [part.id, "-problem"].concat();
    let described_by = problem
        .map(|_| problem_id.as_str())
        .or(part.hint.map(|_| hint_id.as_str()));
    html! {
        form method="post" action=(part.to) enctype="multipart/form-data" novalidate {
            div.field.file-drop.field-has-problem[problem.is_some()] {
                label.label for=(file) { (part.label) }
                @if let Some(hint) = part.hint { p.hint id=(hint_id) { (hint) } }
                @if let Some(problem) = problem {
                    p.notice.notice-important id=(problem_id) role="alert" { (problem) }
                }
                input.file-input type="file" id=(file) name="file" accept=(part.accept) autocomplete="off" aria-describedby=[described_by] aria-invalid=[problem.map(|_| "true")];
            }
            @if let Some(what) = part.known { (super::admin_import_known::button(what)) }
            button.button type="submit" { (words::OPEN) }
        }
    }
}

/// The parts, on the Import page.
pub(super) fn parts(ui: &Ui, on_hosts: &OnHosts) -> Markup {
    html! {
        @for (part, (from, app)) in PARTS.iter().zip(FROM_OF_PARTS) {
            (piece(ui, from, part.id, part.heading, html! { (part.how) }, html! {
                p { (part.lead) }
                @if let Some(app) = app { (on_hosts.headed(ui, app)) }
                (file_form(part, None))
            }))
        }
    }
}

/// Which choice of the list each of [`PARTS`] belongs to, and the app its
/// file can be brought from.
const FROM_OF_PARTS: [(&str, Option<App>); PARTS.len()] = [
    ("portainer", Some(App::Portainer)),
    ("dozzle", Some(App::Dozzle)),
    // Its list is in a database server.
    ("scanopy", None),
    ("homelable", Some(App::Homelable)),
];

/// What one choice of the "Import from" list shows (`from`: its word, or
/// several with spaces between), under its heading.
pub(super) fn piece(
    ui: &Ui,
    from: &str,
    id: &str,
    heading: &str,
    how: Markup,
    body: Markup,
) -> Markup {
    html! {
        div.import-piece data-from=(from) role="group" aria-labelledby=(id) {
            (crate::web::ui::h2_explained(ui, id, heading, how))
            (body)
        }
    }
}

/// One part by itself, saying why its file can't be used.
fn refused(to: &str, problem: &str) -> Response {
    let ui = Ui::current();
    let part = PARTS.iter().find(|part| part.to == to);
    let main = html! {
        (back_link())
        h1 { (ui.t(Text::ImportPageTitle)) }
        @if let Some(part) = part { (upload(&ui, part, Some(problem))) }
    };
    page_titled(&ui, &ui.t(Text::ImportPageTitle), true, main)
}

fn back_link() -> Markup {
    html! { p { a href=(ADMIN_IMPORT) { (words::BACK) } } }
}

// ------------------------------------------------------- container alerts

/// `POST /admin/import/alerts`: what Dozzle's alerts become.
pub async fn alerts(_who: TwoStepAdminSession, uploaded: Uploaded) -> Response {
    let Some(file) = uploaded.file else {
        return refused(
            ADMIN_IMPORT_ALERTS,
            &if uploaded.too_big {
                words::too_big(
                    words::ALERTS_FROM,
                    None,
                    crate::imports::dozzle::MAX_BYTES as u64,
                )
            } else {
                words::NO_FILE.to_string()
            },
        );
    };
    alerts_found(file.bytes).await
}

/// What these alerts become, from an uploaded file or a copy from a host.
pub(super) async fn alerts_found(bytes: Vec<u8>) -> Response {
    let read = tokio::task::spawn_blocking(move || {
        std::str::from_utf8(&bytes)
            .map_err(|_| words::ALERTS_NOT_READ)
            .and_then(dozzle::read)
    })
    .await;
    let found = match read {
        Ok(Ok(found)) => found,
        Ok(Err(why)) => return refused(ADMIN_IMPORT_ALERTS, why),
        Err(_) => return server_error(crate::auth::AuthError::Interrupted),
    };
    let left_out = found.iter().any(|alert| alert.becomes.is_err());
    let coming = found.iter().any(|alert| alert.becomes.is_ok());
    let main = html! {
        (back_link())
        h1 { (words::ALERTS_TITLE) }
        @if coming {
            p { (words::ALERTS_INTRO) }
            form method="post" action=(ADMIN_IMPORT_ALERTS_CONFIRM) {
                @for (index, alert) in found.iter().enumerate() {
                    @if let Ok(rule) = &alert.becomes {
                        @let id = format!("alert-{index}");
                        div.choice {
                            input type="checkbox" id=(id) name="alert" value=(dozzle::sent(rule, alert.paused)) checked autocomplete="off";
                            label for=(id) {
                                strong { (alert.name) }
                                span.rule-sentence { (describe(rule, str::to_owned)) }
                                @if alert.paused { span.hint { (words::ALERTS_PAUSED) } }
                            }
                        }
                    }
                }
                button.button type="submit" { (words::ALERTS_ADD) }
            }
        }
        @if left_out {
            h2 { (words::ALERTS_LEFT_OUT) }
            p { a href=(super::admin_container_alerts::PAGE) { (words::ALERTS_LEFT_OUT_HINT) } }
            ul {
                @for alert in &found {
                    @if let Err(why) = &alert.becomes { li { (words::alert_not_added(&alert.name, why)) } }
                }
            }
        }
    };
    page_titled(&Ui::current(), words::ALERTS_TITLE, false, main)
}

/// `POST /admin/import/alerts/confirm`: adds the ticked alerts.
pub async fn alerts_confirm(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let rules: Vec<(Rule, bool)> = answers.all("alert").filter_map(dozzle::from_sent).collect();
    if rules.is_empty() {
        return refused(ADMIN_IMPORT_ALERTS, words::ALERTS_NONE_TICKED);
    }
    let (added, problems) =
        match super::admin_container_alerts::bring_over(&context, who.as_admin(), rules).await {
            Ok(done) => done,
            Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        };
    let main = html! {
        h1 { (words::ALERTS) }
        p.notice role="status" { (words::alerts_added(added)) }
        @if !problems.is_empty() {
            h2 { (words::ALERTS_LEFT_OUT) }
            ul { @for problem in &problems { li { (problem) } } }
        }
        p { a href=(super::admin_container_alerts::PAGE) { (super::admin_container_alerts::title()) } }
        (back_link())
    };
    page_titled(&Ui::current(), words::ALERTS, false, main)
}

// ----------------------------------------------------------- device names

/// `POST /admin/import/devices`: which devices get which name.
pub async fn devices(_who: AdminSession, uploaded: Uploaded) -> Response {
    let Uploaded {
        context,
        file,
        too_big,
        ..
    } = uploaded;
    let Some(file) = file else {
        return refused(
            ADMIN_IMPORT_DEVICES,
            &if too_big {
                words::too_big(words::DEVICES_FROM, None, scanopy::MAX_BYTES as u64)
            } else {
                words::NO_FILE.to_string()
            },
        );
    };
    let hosts = match tokio::task::spawn_blocking(move || scanopy::read(&file.bytes)).await {
        Ok(Ok(hosts)) => hosts,
        Ok(Err(why)) => return refused(ADMIN_IMPORT_DEVICES, why),
        Err(_) => return server_error(crate::auth::AuthError::Interrupted),
    };
    let found = context
        .state
        .db
        .read(move |db| Ok(scanopy::matched(&hosts, &network::list(db, None)?)))
        .await;
    let found = match found {
        Ok(found) => found,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let main = html! {
        (back_link())
        h1 #devices-found { (words::DEVICES_TITLE) }
        @if found.names.is_empty() {
            p { (words::DEVICES_NONE) }
        } @else {
            p { (words::DEVICES_INTRO) }
        }
        @if found.kept > 0 { p { (words::devices_kept(found.kept)) } }
        @if found.missing > 0 { p { (words::devices_missing(found.missing)) } }
        @if found.more { p { (words::devices_more(scanopy::MOST)) } }
        @if !found.names.is_empty() {
            form method="post" action=(ADMIN_IMPORT_DEVICES_CONFIRM) {
                (super::admin::table_box("devices-found", html! {
                    table.import-preview {
                        thead {
                            tr {
                                th scope="col" { (words::DEVICE_KEEP) }
                                th scope="col" { (words::DEVICE_NEW) }
                                th scope="col" { (words::DEVICE_NOW) }
                                th scope="col" { (words::DEVICE_COLUMN) }
                            }
                        }
                        tbody {
                            @for one in &found.names {
                                tr {
                                    td { input type="checkbox" name="device" value=(device_sent(one)) checked autocomplete="off" aria-label=(words::use_name(&one.name)); }
                                    th scope="row" { (one.name) }
                                    td { (one.now.as_deref().unwrap_or_default()) }
                                    td { code { (one.mac) } }
                                }
                            }
                        }
                    }
                }))
                button.button type="submit" { (words::DEVICES_ADD) }
            }
        }
    };
    page_titled(&Ui::current(), words::DEVICES_TITLE, false, main)
}

/// A device and its name as one short answer of the form.
fn device_sent(one: &scanopy::Named) -> String {
    [&one.mac.replace(':', ""), "-", &one.name].concat()
}

/// `POST /admin/import/devices/confirm`: names the ticked devices that still
/// have no name of their own.
pub async fn devices_confirm(who: AdminSession, posted: PostedList) -> Response {
    let PostedList { context, answers } = posted;
    let names: Vec<(String, String)> = answers
        .all("device")
        .take(scanopy::MOST)
        .filter_map(|value| {
            let (mac, name) = value.split_once('-')?;
            Some((crate::integrations::devices::mac(mac)?, name.to_owned()))
        })
        .collect();
    let (from, at) = (context.from, now());
    let saved = context
        .state
        .db
        .call(move |db| {
            let db = db.transaction()?;
            let mut count = 0usize;
            for (mac, name) in &names {
                let Some(device) = network::list(&db, Some(mac))?.into_iter().next() else {
                    continue;
                };
                let place = device.place.as_deref().unwrap_or_default();
                if device.name.is_none() && network::save(&db, mac, name, place, device.known)? {
                    count += 1;
                }
            }
            if count > 0 {
                let words = words::log_devices(count);
                record_admin_change(
                    &db,
                    at,
                    &who,
                    Event::SettingChanged,
                    network::LOG_SUBJECT,
                    Some(("", &words)),
                    from,
                )?;
                crate::auth::tell_admin(&db, who.account_id(), at, |co_admin| {
                    network::co_admin_words(co_admin, &words)
                })?;
            }
            db.commit()?;
            Ok(count)
        })
        .await;
    match saved {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(0) => redirect(ADMIN_NETWORK_MAP),
        Ok(_) => redirect(&[ADMIN_NETWORK_MAP, "?notice=saved"].concat()),
    }
}

// ----------------------------------------------------------------- stacks

/// `POST /admin/import/stacks`: the stacks in the file, each with a form
/// that opens it in the stack editor. Nothing is written.
pub async fn stacks(who: TwoStepAdminSession, uploaded: Uploaded) -> Response {
    let Uploaded {
        context,
        file,
        too_big,
        ..
    } = uploaded;
    let Some(file) = file else {
        return refused(
            ADMIN_IMPORT_STACKS,
            &if too_big {
                words::too_big(words::STACKS_FROM, None, portainer::MAX_UPLOAD as u64)
            } else {
                words::NO_FILE.to_string()
            },
        );
    };
    // Unpacking is CPU work: off the request threads.
    let read =
        tokio::task::spawn_blocking(move || portainer::read(&file.file_name, &file.bytes)).await;
    let found = match read {
        Ok(Ok(found)) => found,
        Ok(Err(why)) => return refused(ADMIN_IMPORT_STACKS, why),
        Err(_) => return server_error(crate::auth::AuthError::Interrupted),
    };
    stacks_found(&who, &context, &found).await
}

/// The same for a copy of Portainer's folder from its host.
pub(super) async fn stacks_copy(
    who: &TwoStepAdminSession,
    context: &Context,
    path: std::path::PathBuf,
) -> Response {
    let read = tokio::task::spawn_blocking(move || {
        let file = std::fs::File::open(path).map_err(|_| words::STACKS_NONE)?;
        portainer::read_copy(std::io::BufReader::new(file))
    })
    .await;
    match read {
        Ok(Ok(found)) => stacks_found(who, context, &found).await,
        Ok(Err(why)) => refused(ADMIN_IMPORT_STACKS, why),
        Err(_) => server_error(crate::auth::AuthError::Interrupted),
    }
}

/// The same for one compose file found on a host.
pub(super) async fn stacks_file(
    who: &TwoStepAdminSession,
    context: &Context,
    path: &str,
    bytes: Vec<u8>,
) -> Response {
    // Its own folder says which one it is.
    let name = path.rsplitn(3, '/').take(2).collect::<Vec<_>>();
    let name = name.into_iter().rev().collect::<Vec<_>>().join("/");
    match tokio::task::spawn_blocking(move || portainer::read(&name, &bytes)).await {
        Ok(Ok(found)) => stacks_found(who, context, &found).await,
        Ok(Err(why)) => refused(ADMIN_IMPORT_STACKS, why),
        Err(_) => server_error(crate::auth::AuthError::Interrupted),
    }
}

async fn stacks_found(
    who: &TwoStepAdminSession,
    context: &Context,
    found: &[portainer::Found],
) -> Response {
    let hosts = match hosts(context, who).await {
        Ok(hosts) => hosts,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let main = html! {
        (back_link())
        h1 { (words::STACKS_TITLE) }
        @if hosts.is_empty() {
            p.notice.notice-important { (words::STACKS_NO_HOST) }
        } @else {
            p { (words::STACKS_INTRO) }
            p { (words::STACKS_STOP_OLD) }
        }
        @for (index, stack) in found.iter().enumerate() {
            (section_titled(&format!("stack-{index}"), &words::stack_heading(&stack.from), None, html! {
                @if !stack.services.is_empty() { p { (words::services(&stack.services)) } }
                @if stack.too_big {
                    p { (words::STACK_TOO_BIG) }
                } @else if !hosts.is_empty() {
                    (stack_form(&Asked {
                        index,
                        name: &stack_name_for(&stack.name),
                        machine: "",
                        compose: &stack.compose,
                        env: &stack.env,
                        show_text: false,
                    }, &hosts))
                }
            }))
        }
    };
    page_titled(&Ui::current(), words::STACKS_TITLE, false, main)
}

/// What one stack's form holds.
struct Asked<'a> {
    index: usize,
    name: &'a str,
    machine: &'a str,
    compose: &'a str,
    env: &'a str,
    /// The compose file in a text box, to change it; else it is only sent.
    show_text: bool,
}

fn stack_form(asked: &Asked<'_>, hosts: &[(String, String)]) -> Markup {
    let id = |part: &str| format!("stack-{}-{part}", asked.index);
    html! {
        form.stack-edit method="post" action=(ADMIN_IMPORT_STACKS_OPEN) {
            div.field {
                label for=(id("name")) { (words::STACK_NAME) }
                input.text-input id=(id("name")) type="text" name="stack" value=(asked.name) maxlength="40" required pattern="[a-z0-9][a-z0-9_\\-]{0,39}" autocomplete="off";
            }
            div.field {
                label for=(id("host")) { (words::STACK_HOST) }
                select id=(id("host")) name="machine" autocomplete="off" {
                    @for (host, name) in hosts { option value=(host) selected[host == asked.machine] { (name) } }
                }
            }
            @if asked.show_text {
                div.field {
                    label for=(id("text")) { (words::STACK_TEXT) }
                    textarea.text-input.stack-text id=(id("text")) name="compose" rows="16" spellcheck="false" autocomplete="off" wrap="off" { (asked.compose) }
                }
            } @else {
                (hidden_field("compose", asked.compose))
            }
            details open[asked.show_text] {
                summary { (words::STACK_VARIABLES) }
                div.field {
                    label.visually-hidden for=(id("env")) { (words::STACK_VARIABLES) }
                    p.hint id=(id("env-hint")) { (words::STACK_VARIABLES_HINT) }
                    textarea.text-input.stack-text id=(id("env")) name="env" rows="5" spellcheck="false" autocomplete="off" wrap="off" aria-describedby=(id("env-hint")) { (asked.env) }
                }
            }
            button.button type="submit" { (words::STACK_OPEN) }
        }
    }
}

/// The hosts this admin may write stacks on: their id and name.
async fn hosts(
    context: &Context,
    who: &TwoStepAdminSession,
) -> Result<Vec<(String, String)>, crate::db::DbError> {
    let all = context.state.db.read(crate::machines::list).await?;
    let mut able = Vec::new();
    for machine in all {
        let writes = ghostship_proto::stacks::powers::writes_stacks(&machine.allowed)
            && machine.allowed.iter().any(|word| word == "stack_read")
            && machine
                .features
                .iter()
                .any(|word| word == ghostship_proto::stacks::FEATURE_STACK_FILES);
        if writes
            && !super::admin_machines::owners_machine_for_co_admin(
                context,
                who.account_id(),
                &machine.id,
            )
            .await
            .unwrap_or(true)
        {
            able.push((machine.id, machine.name));
        }
    }
    Ok(able)
}

fn typed(text: &str) -> String {
    text.replace("\r\n", "\n")
}

/// `POST /admin/import/stacks/open`: the stack in the editor of the chosen
/// host, as a compose stack where Docker runs, converted to quadlets where
/// Podman does. The editor's own review and checks come after it.
pub async fn stacks_open(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let name = answer(&answers, "stack").trim().to_owned();
    if !ghostship_proto::stacks::check::stack_name_ok(&name)
        || ghostship_proto::stacks::check::stack_name_reserved(&name)
    {
        return problem_page(words::STACKS, stack_words::BAD_NAME);
    }
    let machine = answer(&answers, "machine").to_owned();
    let (compose, env) = (
        typed(answer(&answers, "compose")),
        typed(answer(&answers, "env")),
    );
    if compose.len() + env.len() > portainer::MAX_FILE {
        return problem_page(words::STACKS, stack_words::TOO_BIG);
    }
    let place = |kind: StackKind| StackPlace {
        kind,
        role: if kind == StackKind::Compose {
            FolderRole::ComposeStacks
        } else {
            FolderRole::Stacks
        },
        folder: 0,
        name: name.clone(),
    };
    let mut loaded = match load(
        &context,
        who.account_id(),
        machine.clone(),
        place(StackKind::Quadlet),
    )
    .await
    {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    let docker = loaded.engine == Engine::Docker;
    if docker {
        loaded = match load(
            &context,
            who.account_id(),
            machine,
            place(StackKind::Compose),
        )
        .await
        {
            Ok(loaded) => loaded,
            Err(response) => return response,
        };
    }
    if !loaded.can_change() {
        return problem_page(words::STACKS, stack_words::WRITE_OFF);
    }
    if loaded.summary.is_some() {
        return problem_page(words::STACKS, words::STACK_NAME_TAKEN);
    }
    let title = crate::machines::words::titled(stack_words::NEW_STACK, &loaded.machine.name);
    let ui = Ui::current();
    if docker {
        let mut files = vec![StackFile {
            name: "compose.yaml".to_owned(),
            text: compose,
        }];
        if !env.trim().is_empty() {
            files.push(StackFile {
                name: ".env".to_owned(),
                text: env,
            });
        }
        let main = html! {
            h1 { (title) }
            p { (words::STACKS_STOP_OLD) }
            (editor_form(&loaded.machine.id, &loaded.place, &files, &[], html! {}))
        };
        return page_titled(&ui, &title, false, main);
    }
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
    let kept_env = Some(env.as_str()).filter(|env| !env.trim().is_empty());
    let converted = convert(&name, &name, &compose, kept_env, rootless, false);
    let main = html! {
        h1 { (title) }
        @if converted.refused.is_empty() {
            p { (words::STACKS_STOP_OLD) }
            @if !converted.notes.is_empty() {
                h2 { (stack_words::CONVERT_NOTES) }
                ul.plain-list { @for note in &converted.notes { li { (note) } } }
            }
            (editor_form(&loaded.machine.id, &loaded.place, &converted.files, &[], hidden_field("source", "convert")))
        } @else {
            div.notice.notice-important role="alert" {
                p { (stack_words::convert_refused(&converted.refused.join(crate::machines::words::SEMICOLON))) }
            }
            p { (words::STACK_REFUSED_HINT) }
            (stack_form(&Asked {
                index: 0,
                name: &name,
                machine: &loaded.machine.id,
                compose: &compose,
                env: &env,
                show_text: true,
            }, &[(loaded.machine.id.clone(), loaded.machine.name.clone())]))
        }
    };
    page_titled(&ui, &title, !converted.refused.is_empty(), main)
}

// ---------------------------------------------------------- Homelable's map

/// `POST /admin/import/homelable`: what the map would add.
pub async fn homelable(_who: AdminSession, uploaded: Uploaded) -> Response {
    let Uploaded {
        context,
        file,
        too_big,
        ..
    } = uploaded;
    let Some(file) = file else {
        return refused(
            ADMIN_IMPORT_HOMELABLE,
            &if too_big {
                words::too_big(words::HOMELABLE_APP, None, homelable::MAX_BYTES as u64)
            } else {
                words::NO_FILE.to_string()
            },
        );
    };
    homelable_found(&context, file.bytes.to_vec()).await
}

/// The preview, from an upload or a copy from a host. Nothing is saved.
pub(super) async fn homelable_found(context: &Context, bytes: Vec<u8>) -> Response {
    let map = match tokio::task::spawn_blocking(move || homelable::read(&bytes)).await {
        Ok(Ok(map)) => map,
        Ok(Err(why)) => return refused(ADMIN_IMPORT_HOMELABLE, why),
        Err(_) => return server_error(crate::auth::AuthError::Interrupted),
    };
    let found = context
        .state
        .db
        .read(move |db| {
            let devices = network::list(db, None)?;
            let mut notes = std::collections::HashMap::new();
            for device in &devices {
                if let Some(text) = network::own::notes(db, &device.mac)? {
                    notes.insert(device.mac.clone(), text);
                }
            }
            Ok(homelable::matched(
                &map,
                &devices,
                &network::diagram::list(db)?,
                &notes,
                &network::own::links(db)?,
            ))
        })
        .await;
    let found = match found {
        Ok(found) => found,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let ui = Ui::current();
    let left = words::homelable_left(&found);
    let main = html! {
        (back_link())
        h1 #homelable-found { (words::HOMELABLE_TITLE) }
        @if found.changes.is_empty() && found.links.is_empty() {
            p { (words::HOMELABLE_NONE) }
        } @else {
            p { (words::DEVICES_INTRO) }
        }
        @if !left.is_empty() { ul { @for line in &left { li { (line) } } } }
        @if found.more { p { (words::homelable_more(found.changes.len())) } }
        @if !found.changes.is_empty() || !found.links.is_empty() {
            form method="post" action=(ADMIN_IMPORT_HOMELABLE_CONFIRM) {
                @if !found.changes.is_empty() {
                (super::admin::table_box("homelable-found", html! {
                    table.import-preview {
                        thead {
                            tr {
                                th scope="col" { (words::DEVICE_KEEP) }
                                th scope="col" { (words::DEVICE_COLUMN) }
                                th scope="col" { (words::DEVICE_NOW) }
                                th scope="col" { (words::HOMELABLE_NAME) }
                                th scope="col" { (words::HOMELABLE_TYPE) }
                                th scope="col" { (words::HOMELABLE_PLACE) }
                                th scope="col" { (words::HOMELABLE_LABEL) }
                                th scope="col" { (words::HOMELABLE_NOTES) }
                            }
                        }
                        tbody {
                            @for one in &found.changes {
                                tr {
                                    td { input type="checkbox" name="device" value=(one.sent()) checked autocomplete="off" aria-label=(words::use_name(one.name.as_deref().or(one.now.as_deref()).unwrap_or(&one.mac))); }
                                    th scope="row" { code { (one.mac) } }
                                    td { (one.now.as_deref().unwrap_or_default()) }
                                    td { (one.name.as_deref().unwrap_or_default()) }
                                    td { @if let Some(kind) = one.kind { (ui.t(super::network_diagram::type_text(kind))) } }
                                    td { @if one.at.is_some() { (words::HOMELABLE_PLACED) } }
                                    td { (one.label.as_deref().unwrap_or_default()) }
                                    td {
                                        @if let (Some(notes), Some(sent)) = (&one.notes, one.sent_notes()) {
                                            bdi { (words::homelable_note(notes)) }
                                            input type="hidden" name="notes" value=(sent);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }))
                }
                @if !found.links.is_empty() {
                    h2 #homelable-links { (words::HOMELABLE_LINKS) }
                    (super::admin::table_box("homelable-links", html! {
                        table.import-preview {
                            thead {
                                tr {
                                    th scope="col" { (words::HOMELABLE_BRING) }
                                    th scope="col" { (words::HOMELABLE_FROM) }
                                    th scope="col" { (words::HOMELABLE_TO) }
                                    th scope="col" { (words::HOMELABLE_LINK_LABEL) }
                                }
                            }
                            tbody {
                                @for one in &found.links {
                                    tr {
                                        td { input type="checkbox" name="link" value=(one.sent()) checked autocomplete="off" aria-label=(words::homelable_link(&one.from, &one.to)); }
                                        th scope="row" { bdi { (one.from) } }
                                        td { bdi { (one.to) } }
                                        td { bdi { (one.link.label.as_deref().unwrap_or_default()) } }
                                    }
                                }
                            }
                        }
                    }))
                }
                button.button type="submit" { (words::HOMELABLE_ADD) }
            }
        }
    };
    page_titled(&ui, words::HOMELABLE_TITLE, false, main)
}

/// `POST /admin/import/homelable/confirm`: fills what is still unset on the
/// ticked devices.
pub async fn homelable_confirm(who: AdminSession, posted: PostedList) -> Response {
    let PostedList { context, answers } = posted;
    let notes: std::collections::HashMap<String, String> = answers
        .all("notes")
        .take(homelable::MOST)
        .filter_map(homelable::notes_from_sent)
        .collect();
    let changes: Vec<homelable::Change> = answers
        .all("device")
        .take(homelable::MOST)
        .filter_map(homelable::Change::from_sent)
        .map(|mut change| {
            change.notes = notes.get(&change.mac).cloned();
            change
        })
        .collect();
    let links: Vec<_> = answers
        .all("link")
        .take(homelable::MOST)
        .filter_map(homelable::link_from_sent)
        .collect();
    let (from, at) = (context.from, now());
    let saved = context
        .state
        .db
        .call(move |db| {
            let db = db.transaction()?;
            let count = homelable::save(&db, &changes)?;
            let drawn = homelable::save_links(&db, &links)?;
            if count > 0 || drawn > 0 {
                let words = words::log_homelable(count, drawn);
                record_admin_change(
                    &db,
                    at,
                    &who,
                    Event::SettingChanged,
                    network::LOG_SUBJECT,
                    Some(("", &words)),
                    from,
                )?;
            }
            db.commit()?;
            Ok::<_, rusqlite::Error>(())
        })
        .await;
    match saved {
        Ok(()) => redirect(ADMIN_NETWORK_MAP),
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
    }
}

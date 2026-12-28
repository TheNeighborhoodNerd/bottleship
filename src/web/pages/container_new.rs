//! Add container, Duplicate, Edit and Recreate (C5 Task 4).
//!
//! - On Podman where Bottleship writes stacks, Add and Duplicate become a
//!   `.container` file in Stacks' review (decision 3), whose checks and
//!   power review apply.
//! - Otherwise (Docker, or no stacks), the engine makes it, with `create`.
//!   Anything that gives it power over the machine is listed for a second
//!   press first, and only goes ahead where the machine allows
//!   `stack_powers`; Ghostship checks it all again.
//! - Edit makes it again in its place and puts the old one back if the new
//!   one fails; Recreate does the same from its own settings.

use axum::response::Response;
use ghostship_proto::create::{
    ContainerSpec, FEATURE_CREATE, FEATURE_EDIT_KEEPS, FEATURE_PORT_ADDRESSES, WORD, more_power,
    quadlet_text, spec_problem,
};
use ghostship_proto::stacks::Engine;
use ghostship_proto::stacks::powers::{Limits, writes_stacks};
use ghostship_proto::stacks::reach::holds_engine_data;
use maud::{Markup, html};

use crate::auth::{Event, TwoStepAdminSession, record_admin_change};
use crate::machines::{self, Answer, Machine, words};
use crate::web::confirm::Confirmed;
use crate::web::pages::admin_machines::owners_machine_for_co_admin;
use crate::web::pages::common::{
    ADMIN_MACHINES, ADMIN_MACHINES_CONTAINER_NEW, ADMIN_MACHINES_RECREATE, answer, redirect,
};
use crate::web::pages::container_form::{Fields, fields, from_this_form, shows_addresses};
use crate::web::pages::containers_section::{self, Part};
use crate::web::request::Context;
use crate::web::ui::{Ui, hidden_field, page_titled};
use crate::web::{Posted, now};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Add,
    Duplicate,
    Edit,
}

impl Mode {
    pub fn from_key(key: &str) -> Self {
        match key {
            "duplicate" => Mode::Duplicate,
            "edit" => Mode::Edit,
            _ => Mode::Add,
        }
    }

    fn key(self) -> &'static str {
        match self {
            Mode::Add => "add",
            Mode::Duplicate => "duplicate",
            Mode::Edit => "edit",
        }
    }
}

/// How a machine makes containers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ways {
    /// A `.container` file through Stacks.
    pub quadlet: bool,
    /// The engine, with `create`.
    pub engine: bool,
    pub podman: bool,
}

pub fn ways(machine: &Machine, engine: Engine) -> Ways {
    let podman = engine == Engine::Podman;
    Ways {
        quadlet: podman && writes_stacks(&machine.allowed),
        engine: machine.allowed.iter().any(|word| word == WORD)
            && machine
                .features
                .iter()
                .any(|feature| feature == FEATURE_CREATE),
        podman,
    }
}

/// [`ways`] with the engine the machine's stacks report says.
pub async fn ways_for(context: &Context, machine: &Machine) -> Ways {
    let lookup = machine.id.clone();
    let engine = context
        .state
        .db
        .read(move |db| crate::stacks::store::get(db, &lookup))
        .await
        .ok()
        .flatten()
        .map_or(Engine::Unknown, |stored| stored.engine);
    ways(machine, engine)
}

pub fn new_address(machine: &str, mode: Mode, from: Option<&str>) -> String {
    let mut address = [
        ADMIN_MACHINES_CONTAINER_NEW,
        "?id=",
        &crate::web::form::percent_encode(machine),
    ]
    .concat();
    if let Some(from) = from {
        address.push_str("&mode=");
        address.push_str(mode.key());
        address.push_str("&from=");
        address.push_str(&crate::web::form::percent_encode(from));
    }
    address
}

/// Add container, in the list's head: one button when one host can, a menu
/// of hosts when several can, nothing when none can.
pub fn add_menu(hosts: &[(&Machine, Ways)]) -> Markup {
    let able: Vec<&Machine> = hosts
        .iter()
        .filter(|(_, ways)| ways.quadlet || ways.engine)
        .map(|(machine, _)| *machine)
        .collect();
    html! {
        @if let [machine] = able.as_slice() {
            a.button.ct-add href=(new_address(&machine.id, Mode::Add, None)) { (words::FORM_ADD) }
        } @else if !able.is_empty() {
            details.ct-drop.ct-add-menu {
                summary.button.ct-add { (words::FORM_ADD) }
                ul {
                    @for machine in able {
                        li { a href=(new_address(&machine.id, Mode::Add, None)) { (machine.name) } }
                    }
                }
            }
        }
    }
}

/// Duplicate, Edit and Recreate on a container's Details tab. `quadlet`:
/// its details say systemd runs it (Edit and Recreate are its file's, in
/// Stacks; Ghostship refuses them too).
pub fn buttons(
    machine: &Machine,
    container: &ghostship_proto::Container,
    ways: Ways,
    quadlet: bool,
) -> Markup {
    let engine_only = ways.engine && !container.protected;
    html! {
        @if (ways.quadlet || ways.engine) && !container.protected {
            div.container-remake {
                a.button.button-secondary href=(new_address(&machine.id, Mode::Duplicate, Some(&container.name))) { (words::FORM_DUPLICATE) }
                @if engine_only && !quadlet {
                    a.button.button-secondary href=(new_address(&machine.id, Mode::Edit, Some(&container.name))) { (words::FORM_EDIT) }
                    form.inline-form method="post" action=(ADMIN_MACHINES_RECREATE) {
                        (hidden_field("id", &machine.id))
                        (hidden_field("container", &container.name))
                        div.choice {
                            input #recreate-pull type="checkbox" name="pull" value="yes";
                            label for="recreate-pull" { (words::FORM_RECREATE_PULL) }
                        }
                        button.button.button-secondary type="submit" { (words::FORM_RECREATE) }
                    }
                }
            }
        }
    }
}

pub(super) struct Loaded {
    pub(super) machine: Machine,
    ways: Ways,
    bind_roots: Vec<String>,
    /// The engine wasn't known, and the host was asked and didn't answer.
    engine_silent: bool,
}

/// How long to wait for the engine: `limit` for a form that would be there
/// without the answer, and the full time where only a Podman host has one.
fn engine_wait(
    limit: Option<std::time::Duration>,
    machine: &Machine,
) -> Option<std::time::Duration> {
    let without = ways(machine, Engine::Unknown);
    limit.filter(|_| without.engine || !writes_stacks(&machine.allowed))
}

/// How long the blank Add form waits to hear which engine a host runs. It
/// fills nothing from the host; every other step waits for the answer. So
/// does the form on a host where only the answer says whether there is one.
const ENGINE_WAIT: std::time::Duration = std::time::Duration::from_secs(4);

#[allow(clippy::result_large_err)]
pub(super) async fn load(
    context: &Context,
    who: &TwoStepAdminSession,
    id: &str,
    wait: Option<std::time::Duration>,
) -> Result<Loaded, Response> {
    if owners_machine_for_co_admin(context, who.account_id(), id)
        .await
        .unwrap_or(true)
    {
        return Err(redirect(&[ADMIN_MACHINES, "?notice=owner_only"].concat()));
    }
    let lookup = id.to_string();
    let found = context
        .state
        .db
        .read(move |db| {
            let machine = machines::get(db, &lookup)?;
            let stored = crate::stacks::store::get(db, &lookup)?;
            Ok((machine, stored))
        })
        .await;
    let Ok((Some(machine), stored)) = found else {
        return Err(redirect(ADMIN_MACHINES));
    };
    let engine = stored
        .as_ref()
        .map_or(Engine::Unknown, |stored| stored.engine);
    let bind_roots = stored.map(|stored| stored.bind_roots).unwrap_or_default();
    let mut how = ways(&machine, engine);
    // Before the first stacks report, or after one that took too long, the
    // engine isn't known: it is asked. A Podman host taken for Docker has an
    // ordinary port written as 0.0.0.0, and saving would close it to IPv6.
    let mut engine_silent = false;
    if engine == Engine::Unknown {
        let hub = machines::Hub::new(context.state.db.clone());
        let asking = hub.engine_info(&machine.id);
        let asked = match engine_wait(wait, &machine) {
            // Past the limit the page goes on without an answer.
            Some(limit) => tokio::time::timeout(limit, asking).await.ok(),
            None => Some(asking.await),
        };
        match asked {
            Some(Ok(info)) if info.engine.eq_ignore_ascii_case("podman") => {
                how = ways(&machine, Engine::Podman);
            }
            // Only an answer that didn't come may come another time. A
            // refusal (not allowed, too old, not connected) is not "silent".
            None | Some(Err(machines::Answer::NoAnswer)) => engine_silent = true,
            Some(_) => {}
        }
    }
    Ok(Loaded {
        ways: how,
        machine,
        bind_roots,
        engine_silent,
    })
}

fn heading(mode: Mode, machine: &str) -> String {
    let what = match mode {
        Mode::Add => words::FORM_ADD,
        Mode::Duplicate => words::FORM_DUPLICATE,
        Mode::Edit => words::FORM_EDIT,
    };
    words::titled(what, machine)
}

/// Which hidden values an Edit needs typed again, said before it is saved.
fn retype_note(retype: &str) -> Markup {
    let variables: Vec<&str> = retype
        .lines()
        .filter_map(|line| line.trim().strip_prefix("env:"))
        .collect();
    let places: Vec<&str> = retype
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("env:"))
        .collect();
    html! {
        @if !variables.is_empty() {
            p.hint { (words::retype_variables(&variables.join(words::COMMA))) }
        }
        @if !places.is_empty() {
            p.hint { (words::retype_elsewhere(&places.join(words::COMMA))) }
        }
    }
}

fn form_page(
    loaded: &Loaded,
    mode: Mode,
    from: Option<&str>,
    form: &Fields,
    was: Option<&Fields>,
    said: Option<&str>,
) -> Response {
    let ui = Ui::current();
    let title = heading(mode, &loaded.machine.name);
    let to_stacks = loaded.ways.quadlet && mode != Mode::Edit;
    let main = html! {
        h1 { (title) }
        @if let Some(said) = said { p.notice.notice-important role="alert" { (said) } }
        @if to_stacks { p.hint { (words::FORM_QUADLET_SAYS) } }
        @if mode == Mode::Edit { p.hint { (words::FORM_EDIT_SAYS) } }
        @if mode == Mode::Edit && loaded.ways.podman { p.hint { (words::FORM_EDIT_UNSEEN) } }
        @if form.env.lines().chain(form.labels.lines()).any(|line| !line.contains('=') && !line.trim().is_empty()) {
            p.hint { (words::FORM_KEPT_SAYS) }
        }
        @if mode == Mode::Edit { (retype_note(&form.retype)) }
        form method="post" action=(ADMIN_MACHINES_CONTAINER_NEW) {
            (hidden_field("id", &loaded.machine.id))
            (hidden_field("mode", mode.key()))
            (shows_addresses())
            @if let Some(from) = from { (hidden_field("from", from)) }
            @if let Some(was) = was { (was.was_hidden()) }
            (fields(form, loaded.ways.podman))
            button.button type="submit" {
                @if to_stacks { (words::FORM_TO_STACKS) } @else { (words::FORM_MAKE) }
            }
        }
    };
    page_titled(&ui, &title, false, main)
}

/// `GET /admin/machines/container/new`: the form, filled from `from` for
/// Duplicate and Edit.
pub async fn new_form(who: TwoStepAdminSession, context: Context) -> Response {
    let id = context.query.get("id").unwrap_or("").to_string();
    let mode = Mode::from_key(context.query.get("mode").unwrap_or(""));
    let from = context
        .query
        .get("from")
        .filter(|name| words::container_name_ok(name))
        .map(str::to_string);
    let blank = mode == Mode::Add || from.is_none();
    let loaded = match load(&context, &who, &id, blank.then_some(ENGINE_WAIT)).await {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    if !loaded.ways.quadlet && !loaded.ways.engine || (mode == Mode::Edit && !loaded.ways.engine) {
        // Not "off" where the host only didn't say which engine it runs.
        let why = if loaded.engine_silent && writes_stacks(&loaded.machine.allowed) {
            words::FORM_ENGINE_SILENT
        } else {
            words::FORM_OFF
        };
        return crate::web::pages::admin_stack_edit::problem_page(
            &heading(mode, &loaded.machine.name),
            why,
        );
    }
    if let Some(why) = copying_off(mode, from.as_deref(), &loaded.machine.features) {
        return crate::web::pages::admin_stack_edit::problem_page(
            &heading(mode, &loaded.machine.name),
            why,
        );
    }
    let form = match (&from, mode) {
        (Some(from), Mode::Duplicate | Mode::Edit) => {
            let hub = machines::Hub::new(context.state.db.clone());
            match hub.inspect(&id, from).await {
                Ok(details)
                    if ports_unread(
                        &details.state,
                        loaded.ways.podman,
                        &loaded.machine.features,
                    ) =>
                {
                    return crate::web::pages::admin_stack_edit::problem_page(
                        &heading(mode, &loaded.machine.name),
                        words::FORM_STOPPED_OLD,
                    );
                }
                Ok(details) => {
                    let mut form = if mode == Mode::Edit {
                        Fields::for_edit(&details, loaded.ways.podman)
                    } else {
                        Fields::from_details(&details, loaded.ways.podman)
                    };
                    if mode == Mode::Duplicate {
                        form.name = words::copy_name(from);
                    }
                    form
                }
                Err(why) => {
                    return crate::web::pages::admin_stack_edit::problem_page(
                        &heading(mode, &loaded.machine.name),
                        &words::answer(&why).1,
                    );
                }
            }
        }
        _ => Fields {
            start: true,
            ..Fields::default()
        },
    };
    let said = unnumbered(&form).then_some(words::FORM_PORT_UNNUMBERED);
    let was = (mode == Mode::Edit).then_some(&form);
    form_page(&loaded, mode, from.as_deref(), &form, was, said)
}

/// Whether a port is written with 0: one that had no fixed number.
fn unnumbered(form: &Fields) -> bool {
    form.ports.lines().any(|line| {
        let ports = line.split('/').next().unwrap_or_default();
        ports.rsplit(':').nth(1) == Some("0")
    })
}

fn review(
    loaded: &Loaded,
    mode: Mode,
    from: Option<&str>,
    form: &Fields,
    was: Option<&Fields>,
    power: &[String],
    allowed: bool,
) -> Response {
    let back = new_address(&loaded.machine.id, mode, from);
    let asked = super::container_new_review::Asked {
        machine: &loaded.machine.id,
        mode: mode.key(),
        from,
        back: &back,
    };
    super::container_new_review::page(&asked, form, was, power, allowed)
}

pub(super) async fn log(
    context: &Context,
    who: &TwoStepAdminSession,
    machine: &Machine,
    what: String,
) {
    let (admin, from, at, name) = (who.as_admin(), context.from, now(), machine.name.clone());
    let logged = context
        .state
        .db
        .call(move |db| {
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
}

/// Why saving from an existing container is off here, or `None` where it is
/// on. A copy is made from the form alone (by Ghostship, or as a `.container`
/// file written here), so Duplicate is off everywhere. Edit is on where the
/// host's Ghostship keeps the settings the form doesn't show.
fn copying_off(mode: Mode, from: Option<&str>, features: &[String]) -> Option<&'static str> {
    match mode {
        Mode::Add if from.is_none() => None,
        Mode::Edit if features.iter().any(|word| word == FEATURE_EDIT_KEEPS) => None,
        Mode::Edit => Some(words::FORM_EDIT_OFF),
        Mode::Add | Mode::Duplicate => Some(words::FORM_COPY_OFF),
    }
}

/// Whether the form would be filled without this container's ports: an older
/// Ghostship lists none for a stopped container on Docker.
fn ports_unread(state: &str, podman: bool, features: &[String]) -> bool {
    !podman
        && !matches!(state, "running" | "paused")
        && !features.iter().any(|word| word == FEATURE_PORT_ADDRESSES)
}

/// Says "every address" for each port that names none, where the host's
/// Ghostship understands it. Where it doesn't, a port that names an address
/// can't be sent: says so.
fn say_addresses(spec: &mut ContainerSpec, features: &[String]) -> Option<&'static str> {
    if features.iter().any(|word| word == FEATURE_PORT_ADDRESSES) {
        for port in &mut spec.ports {
            port.host_ip.get_or_insert_default();
        }
    } else if spec.ports.iter().any(|port| port.host_ip.is_some()) {
        return Some(words::FORM_PORT_ADDRESS_OLD);
    }
    None
}

/// `POST /admin/machines/container/new`: check, review power, then make it
/// (or hand a `.container` file to Stacks).
pub async fn new_post(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let id = answer(&answers, "id").to_string();
    let mode = Mode::from_key(answer(&answers, "mode"));
    let from = Some(answer(&answers, "from"))
        .filter(|name| words::container_name_ok(name))
        .map(str::to_string);
    let loaded = match load(&context, &who, &id, None).await {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    // Also for a form that was already open, or a request made by hand.
    if let Some(why) = copying_off(mode, from.as_deref(), &loaded.machine.features) {
        return crate::web::pages::admin_stack_edit::problem_page(
            &heading(mode, &loaded.machine.name),
            why,
        );
    }
    if mode != Mode::Add && !from_this_form(&answers) {
        return crate::web::pages::admin_stack_edit::problem_page(
            &heading(mode, &loaded.machine.name),
            words::FORM_REOPEN,
        );
    }
    let form = Fields::from_answers(&answers);
    // An Edit says what was changed, so that nothing else is touched.
    let was = (mode == Mode::Edit)
        .then(|| Fields::was_from(&answers))
        .flatten();
    if mode == Mode::Edit && was.is_none() {
        return crate::web::pages::admin_stack_edit::problem_page(
            &heading(mode, &loaded.machine.name),
            words::FORM_REOPEN,
        );
    }
    let was = was.as_ref();
    let again = |said: &str| form_page(&loaded, mode, from.as_deref(), &form, was, Some(said));
    let (mut spec, edit) = match was {
        Some(was) => match form.edit(was) {
            Ok(edit) => (edit.spec, Some((edit.changed, edit.removed))),
            Err(said) => return again(said),
        },
        None => match form.spec() {
            Ok(spec) => (spec, None),
            Err(said) => return again(said),
        },
    };
    if let Some(problem) = spec_problem(&spec) {
        return again(&problem);
    }
    if loaded.ways.quadlet && mode != Mode::Edit {
        let file = [spec.name.as_str(), ".container"].concat();
        return crate::web::pages::admin_stack_edit::new_form_with(
            &who,
            &context,
            id,
            &file,
            &quadlet_text(&spec),
        )
        .await;
    }
    if !loaded.ways.engine {
        return again(words::FORM_OFF);
    }
    let limits = Limits::new(&loaded.machine.allowed, &loaded.bind_roots);
    let mut power = more_power(&spec, &limits);
    // What the container already has isn't asked for again.
    if let Some(had) = was.and_then(|was| was.unlisted().spec().ok()) {
        let had = more_power(&had, &limits);
        power.retain(|one| !had.contains(one));
    }
    // A folder new to it that may hold Ghostship's own data is said so.
    let over: Vec<String> = spec
        .binds
        .iter()
        .map(|bind| bind.source.as_str())
        .filter(|folder| {
            holds_engine_data(folder) && power.iter().any(|one| one.ends_with(*folder))
        })
        .map(words::over_engine_data)
        .collect();
    power.extend(over);
    if !power.is_empty() && (answer(&answers, "sure") != "yes" || !limits.powers) {
        return review(
            &loaded,
            mode,
            from.as_deref(),
            &form,
            was,
            &power,
            limits.powers,
        );
    }
    if let Some(said) = say_addresses(&mut spec, &loaded.machine.features) {
        return again(said);
    }
    let hub = machines::Hub::new(context.state.db.clone());
    let name = spec.name.clone();
    let came = hub.create(&id, spec, from.clone(), edit, form.start).await;
    log(
        &context,
        &who,
        &loaded.machine,
        words::outcome_log_with_reason(&words::create_log(mode == Mode::Edit, &name), &came),
    )
    .await;
    let (ok, said) = words::answer(&came);
    // A refused Edit changed nothing: the boxes keep what was typed.
    if mode == Mode::Edit && matches!(came, Answer::Refused(_) | Answer::NotConnected) {
        return again(&said);
    }
    let token = machines::keep_answer(ok, said);
    redirect(
        &[
            containers_section::address(Part::Containers, Some(&id)).as_str(),
            "&answer=",
            &token,
        ]
        .concat(),
    )
}

#[cfg(test)]
#[path = "../container_new_tests.rs"]
mod tests;

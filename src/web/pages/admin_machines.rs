//! Settings → Host settings (step 44a): adding a machine and pairing its
//! Ghostship, each machine's settings (what it allows, alert limits, update
//! window, address, watching), and removing one. The live numbers, graphs
//! and containers are on the host's own page (`/machines/one`). Two-step admins only; adding, a new code and removing also ask
//! "Confirm it's you". The WebSocket ends Ghostship dials are here too.

use std::collections::HashMap;

use axum::extract::ws::WebSocketUpgrade;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use maud::{Markup, html};

use crate::auth::{AdminSession, Event, TwoStepAdminSession, record_admin_change};
use crate::machines::{self, AddRefused, Machine, bulk, host_file, words};
use crate::security;
use crate::web::clock::Moment;
use crate::web::confirm::Confirmed;
use crate::web::pages::common::{
    ADMIN_MACHINE, ADMIN_MACHINES, ADMIN_MACHINES_ALLOW, ADMIN_MACHINES_ALLOW_PASSKEY,
    ADMIN_MACHINES_CARD_HIDE, ADMIN_MACHINES_CODE, ADMIN_MACHINES_CODES, ADMIN_MACHINES_EXPECTED,
    ADMIN_MACHINES_LIMITS, ADMIN_MACHINES_REACH, ADMIN_MACHINES_RECHECK, ADMIN_MACHINES_REMOVE,
    ADMIN_MACHINES_STAND_IN, ADMIN_MACHINES_UNIT, ADMIN_MACHINES_WATCHER, ADMIN_SECURITY,
    DASHBOARDS, MACHINES_BULK, answer, is_owner, problem_for, redirect, server_error,
};
use crate::web::pages::common::{MACHINES, MACHINES_ONE};
use crate::web::pages::machines_shared::{machines_table, row_state, shown_time, state_words};
use crate::web::text::Text;
use crate::web::ui::{
    InputKind, NoticeKind, Problem, TextField, Ui, hidden_field, notice, page, page_titled,
    problem_list, secondary_button, submit_button, text_field, text_field_as,
};
use crate::web::{Context, Posted, now};
use ghostship_proto::ContainerAction;
use ghostship_proto::units::UnitAction;

/// `GET /ghostship/pair` (WebSocket): pairing with a code.
pub async fn pair(ws: WebSocketUpgrade, context: Context) -> Response {
    let Some(keys) = context.state.auth.ghostship_keys() else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    // "Try later" now if there's no place; the place itself is taken once
    // the WebSocket is open (an upgrade that never finishes holds none).
    let (from, at_home) = (context.from, context.at_home);
    if !machines::handshake_place_free(from, at_home) {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let db = context.state.db.clone();
    ws.max_message_size(machines::MAX_MESSAGE)
        .max_frame_size(machines::MAX_MESSAGE)
        .read_buffer_size(16 * 1024)
        .write_buffer_size(16 * 1024)
        .on_upgrade(move |socket| machines::serve_pairing(socket, db, keys, from, at_home))
}

/// `GET /ghostship/connect` (WebSocket): a paired Ghostship's channel.
pub async fn connect(ws: WebSocketUpgrade, context: Context) -> Response {
    let Some(keys) = context.state.auth.ghostship_keys() else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    // "Try later" now if there's no place; the place itself is taken once
    // the WebSocket is open (an upgrade that never finishes holds none).
    let (from, at_home) = (context.from, context.at_home);
    if !machines::handshake_place_free(from, at_home) {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let db = context.state.db.clone();
    let sealer = context.state.auth.git_sealer();
    ws.max_message_size(machines::MAX_MESSAGE)
        .max_frame_size(machines::MAX_MESSAGE)
        .read_buffer_size(16 * 1024)
        .write_buffer_size(16 * 1024)
        .on_upgrade(move |socket| machines::serve_session(socket, db, keys, from, at_home, sealer))
}

/// The address this request came to, as a starting point for Ghostship's.
pub(super) fn own_address(context: &Context) -> String {
    match &context.host {
        Some(host) => format!("{}://{host}", context.scheme.as_str()),
        None => String::new(),
    }
}

/// `GET /admin/machines/ship-down.html`: the "The ship is down" page as one
/// file, for a second machine to show when this whole machine is down (see
/// docs/TAKEOVER.md). It holds nothing private.
pub async fn stand_in(_who: AdminSession, _context: Context) -> Response {
    use axum::http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE};
    use axum::response::IntoResponse;
    (
        [
            (CONTENT_TYPE, words::STAND_IN_TYPE),
            (CONTENT_DISPOSITION, words::STAND_IN_DISPOSITION),
            (CACHE_CONTROL, "no-store"),
        ],
        crate::maintenance::down_page_html(crate::maintenance::DownPage::Ship),
    )
        .into_response()
}

/// The "Pair a host" card (stage 3), shown while no machine is paired: on
/// Settings → Host settings (no "Not now"), and on Overview until an admin puts
/// it away (`not_now`).
pub fn pair_card(ui: &Ui, not_now: bool) -> Markup {
    let add = if not_now {
        [ADMIN_MACHINES, "#add"].concat()
    } else {
        "#add".to_string()
    };
    html! {
        section.pair-card aria-labelledby="pair-card-heading" {
            h2 #pair-card-heading { (ui.t(Text::PairCardTitle)) }
            p { (ui.t(Text::PairCardBody)) }
            div.pair-card-actions {
                a.button href=(add) { (ui.t(Text::PairCardButton)) }
                @if not_now {
                    form method="post" action=(ADMIN_MACHINES_CARD_HIDE) {
                        (secondary_button(ui, Text::PairCardNotNow, None))
                    }
                }
            }
        }
    }
}

/// `POST /admin/machines/card/hide`: "Not now" on Overview's card (on the
/// list of dashboards), for this admin for good; back to that list.
pub async fn hide_card(who: AdminSession, posted: Posted) -> Response {
    let account = who.account_id().get();
    let hidden = posted
        .context
        .state
        .db
        .call(move |db| machines::card::hide(db, account, now()))
        .await;
    match hidden {
        Ok(()) => redirect(&[DASHBOARDS, "?all=1"].concat()),
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
    }
}

/// `GET /admin/machines`.
pub async fn show(_who: AdminSession, context: Context) -> Response {
    let message = match context.query.get("notice") {
        Some("removed") => Some((NoticeKind::Done, Text::MachineRemovedNotice)),
        Some("last_removed") => Some((NoticeKind::Done, Text::MachinesLastRemoved)),
        // A refusal is never styled as done.
        Some("owner_only") => Some((NoticeKind::Important, Text::MachineOwnerOnlyNotice)),
        Some("limits_all_saved") => Some((NoticeKind::Done, Text::MachineLimitsAllSaved)),
        Some("limits_refused") => Some((NoticeKind::Important, Text::MachineLimitsAllRefused)),
        _ => None,
    };
    let address = own_address(&context);
    list_page(
        &context,
        message,
        &[],
        "",
        &address,
        &words::FIRST_ALLOW,
        false,
    )
    .await
}

async fn list_page(
    context: &Context,
    message: Option<(NoticeKind, Text)>,
    problems: &[Problem],
    name: &str,
    address: &str,
    ticked: &[&str],
    passkey: bool,
) -> Response {
    let has_passkey = !own_keys(context).await.is_empty();
    let viewer = context
        .session
        .as_ref()
        .map(crate::auth::Session::account_id);
    let found = context
        .state
        .db
        .read(move |db| {
            let list = machines::list(db)?;
            let not_theirs = super::machines_own_update::not_theirs(db, viewer, &list)?;
            let mut latest = Vec::with_capacity(list.len());
            let mut limits = Vec::with_capacity(list.len());
            for machine in &list {
                latest.push(machines::latest(db, &machine.id)?);
                limits.push(machines::limits::get(db, &machine.id)?);
            }
            let going = super::machines_own_update::going(db)?;
            Ok::<_, rusqlite::Error>((
                list.into_iter()
                    .zip(latest)
                    .zip(limits)
                    .map(|((machine, reading), limits)| (machine, reading, limits))
                    .collect::<Vec<_>>(),
                going,
                not_theirs,
            ))
        })
        .await;
    let (found, going, not_theirs) = match found {
        Ok(found) => found,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let hub = machines::Hub::new(context.state.db.clone());
    let ui = Ui::current();
    let view =
        machines::table::View::from_query(|name| context.query.get(name).map(str::to_string));
    let rows: Vec<machines::table::Row<'_>> = found
        .iter()
        .map(|(machine, reading, limits)| machines::table::Row {
            machine,
            reading: reading.as_ref(),
            state: row_state(&hub, machine),
            limits: *limits,
            services: None,
        })
        .collect();
    let can_change = crate::web::pages::common::two_step(context);
    let main = html! {
        (problem_list(&ui, problems))
        (crate::web::ui::page_head(&ui, words::SETTINGS_TITLE, crate::web::ui::PageHead::lead(words::INTRO).more(words::INTRO_MORE)))
        @if let Some((kind, message)) = message { (notice(&ui, kind, message)) }
        @if !can_change {
            (crate::web::ui::two_factor_gate(&ui, Text::MachinesNeedTwoStep))
        }
        // Stage 3: while nothing is paired (a machine added but never paired
        // included), one card says what pairing brings.
        @if !found.iter().any(|(machine, ..)| machine.paired) {
            (pair_card(&ui, false))
        }
        @if !found.is_empty() {
            @if can_change { (super::machines_own_update::all_hosts(&hub, found.iter().map(|(machine, ..)| machine).filter(|machine| !not_theirs.contains(&machine.id)), going.as_deref())) }
            (machines_table(rows, &view, |machine| [ADMIN_MACHINE, "?id=", machine.id.as_str()].concat(), true, html! {}, None))
            (crate::web::ui::gated(&ui, can_change, limits_all_form(&ui, None)))
            p { a href=(ADMIN_MACHINES_STAND_IN) { (words::STAND_IN_LINK) } (' ') (words::STAND_IN_HINT) }
        }
        (super::admin_portainer_hosts::ways(false))
        (crate::web::ui::gated(&ui, can_change, html! {
        form method="post" action=(ADMIN_MACHINES) novalidate {
            (text_field(&ui, &TextField {
                name: "name",
                label: Text::MachineNameLabel,
                hint: Some(Text::MachineNameHint),
                value: name,
                problem: problem_for(problems, "name"),
                autocomplete: "off",
                input: InputKind::Text,
            }))
            (text_field(&ui, &TextField {
                name: "address",
                label: Text::MachineAddressLabel,
                hint: Some(Text::MachineAddressHint),
                value: address,
                problem: problem_for(problems, "address"),
                autocomplete: "off",
                input: InputKind::Text,
            }))
            (add_allow(ticked))
            @if has_passkey {
                div.perm.add-passkey {
                    input type="checkbox" name="passkey" value="on" id="new-passkey" checked[passkey];
                    label for="new-passkey" { (words::ADD_PASSKEY) }
                }
                p.hint { (words::ADD_PASSKEY_HINT) }
            }
            (submit_button(&ui, Text::MachineAddButton))
        }
        }))
    };
    page(&ui, Text::AdminMachinesLink, !problems.is_empty(), main)
}

/// The tick list under "Add a host" (#610): what the start command will
/// allow.
fn add_allow(ticked: &[&str]) -> Markup {
    let tick = |word: &str| {
        let field = ["new-", word].concat();
        html! {
            div.perm {
                input type="checkbox" name="allow" value=(word) id=(field) checked[ticked.contains(&word)];
                label for=(field) title=(words::allow_word(word)) { (words::allow_short(word)) }
                @if let Some(needs) = words::allow_needs(word) { small.add-needs { (needs) } }
            }
        }
    };
    let powerful: Vec<&str> = words::powerful().collect();
    let choices = [
        (
            "choice-look",
            words::ADD_CHOICE_LOOK,
            words::FIRST_ALLOW.to_vec(),
        ),
        (
            "choice-care",
            words::ADD_CHOICE_CARE,
            [&words::FIRST_ALLOW[..], &words::CARE_ALLOW[..]].concat(),
        ),
    ];
    let same = |words: &[&str]| {
        words.len() == ticked.len() && words.iter().all(|word| ticked.contains(word))
    };
    let any = choices.iter().any(|(_, _, words)| same(words));
    html! {
        fieldset.add-allow {
            legend { (words::ADD_ALLOW_HEADING) }
            // Ready-made choices (#629): shell.js shows them and ticks the
            // boxes, which are all that is sent. Without it, only the boxes.
            div.allow-choice hidden {
                div.pick {
                    @for (id, said, words) in choices {
                        input type="radio" name="choice" id=(id) value=(words.join(",")) autocomplete="off" checked[same(&words)];
                        label for=(id) { (said) }
                    }
                    input type="radio" name="choice" id="choice-each" value="" autocomplete="off" checked[!any];
                    label for="choice-each" { (words::ADD_CHOICE_EACH) }
                }
                p.hint { (words::ADD_CHOICE_HINT) }
            }
            p.hint { (words::ADD_ALLOW_HINT) }
            div.perm-grid {
                @for (title, group) in ALLOW_GROUPS {
                    div.perm-group {
                        h3 { (title) }
                        @for word in group { (tick(word)) }
                    }
                }
            }
            details open[powerful.iter().any(|word| ticked.contains(word))] {
                summary { (words::ADD_ALLOW_POWER) }
                p.hint { (words::ADD_ALLOW_POWER_HINT) }
                div.perm-grid {
                    @for word in &powerful { (tick(word)) }
                }
            }
        }
    }
}

/// This account's passkeys as a host takes them: (credential id, `pk1:` line).
async fn own_keys(context: &Context) -> Vec<(String, String)> {
    let Some(account) = context
        .session
        .as_ref()
        .map(crate::auth::Session::account_id)
    else {
        return Vec::new();
    };
    context
        .state
        .auth
        .passkey_lines(account)
        .await
        .unwrap_or_else(|error| {
            crate::web::log_problem(&error);
            Vec::new()
        })
}

/// The keys as the start command writes them.
fn key_list(keys: &[(String, String)]) -> String {
    keys.iter()
        .take(ghostship_proto::passkey::MAX_KEYS)
        .map(|(_, line)| line.as_str())
        .collect::<Vec<_>>()
        .join(",")
}

/// The ticked words as the command writes them: only words Bottleship knows,
/// in the list's order, so nothing typed into the form reaches the command.
pub(super) fn allow_list<S: AsRef<str>>(ticked: &[S]) -> String {
    ALLOW_GROUPS
        .iter()
        .flat_map(|(_, group)| group.iter())
        .copied()
        .chain(words::powerful())
        .filter(|word| ticked.iter().any(|one| one.as_ref() == *word))
        .collect::<Vec<_>>()
        .join(",")
}

pub(super) fn address_ok(address: &str) -> bool {
    let rest = address
        .strip_prefix("https://")
        .or_else(|| address.strip_prefix("http://"));
    rest.is_some_and(|rest| {
        !rest.is_empty()
            && rest.len() <= 200
            && rest
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || ".-:[]_/".contains(c))
    })
}

/// `POST /admin/machines` (confirm it's you): adds a machine and shows its
/// pairing code, once.
pub async fn add(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let admin = who.as_admin();
    let Posted { context, answers } = posted;
    let name = answer(&answers, "name").trim().to_string();
    let address = answer(&answers, "address")
        .trim()
        .trim_end_matches('/')
        .to_string();
    let ticked: Vec<&str> = answers.all("allow").collect();
    // Off unless ticked: a passkey is weaker than a code if Bottleship is
    // taken over (docs/GHOSTSHIP.md).
    let passkey = answer(&answers, "passkey") == "on";
    if !address_ok(&address) {
        let problems = [Problem {
            field: "address",
            text: Text::MachineAddressBad,
        }];
        return list_page(&context, None, &problems, &name, &address, &ticked, passkey).await;
    }
    let (from, at) = (context.from, now());
    let added_name = name.clone();
    let made = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let made = machines::add_by(&transaction, &added_name, Some(admin.account_id()), at)?;
            if made.is_ok() {
                record_admin_change(
                    &transaction,
                    at,
                    &admin,
                    Event::SettingChanged,
                    words::LOG_SUBJECT,
                    Some(("", &added_name)),
                    from,
                )?;
            }
            transaction.commit()?;
            Ok(made)
        })
        .await;
    match made {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(Err(refused)) => {
            let (field, text) = match refused {
                AddRefused::NameMissing => ("name", Text::MachineNameMissing),
                AddRefused::NameTooLong => ("name", Text::MachineNameTooLong),
                AddRefused::TooMany => ("name", Text::MachineTooMany),
            };
            list_page(
                &context,
                None,
                &[Problem { field, text }],
                &name,
                &address,
                &ticked,
                passkey,
            )
            .await
        }
        Ok(Ok((id, code))) => {
            let keys = if passkey {
                key_list(&own_keys(&context).await)
            } else {
                String::new()
            };
            code_page(
                &id,
                &name,
                &address,
                &code.shown(),
                &allow_list(&ticked),
                Some(&keys),
            )
        }
    }
}

/// `keys` is `None` when the host may hold passkeys Bottleship can't read.
fn code_page(
    id: &str,
    name: &str,
    address: &str,
    code: &str,
    allow: &str,
    keys: Option<&str>,
) -> Response {
    let ui = Ui::current();
    let ticked: Vec<&str> = allow.split(',').collect();
    let (allow, added) = host_file::words_asked(&ticked);
    let wanted = host_file::Wanted {
        own: None,
        address: address.to_string(),
        code: code.to_string(),
        keys: keys.unwrap_or_default().to_string(),
        subnet: host_file::subnet_guess(address),
        allow,
        ..host_file::Wanted::default()
    };
    let main = html! {
        h1 { (words::code_heading(name)) }
        p { (words::CODE_INTRO) }
        p.pairing-code { strong { (code) } }
        h2 { (words::HOW_LEGEND) }
        p { (words::HOW_NOT_SURE) }
        pre.snippet { code {
            (words::HOW_NOT_SURE_ROOT) "\n" (words::HOW_NOT_SURE_USER) "\n"
            (words::HOW_NOT_SURE_DOCKER)
        } }
        p { (words::CODE_FULL_CONTROL) }
        @if keys.is_none() { p { strong { (words::FILE_KEYS_UNKNOWN) } } }
        (super::machines_file::before_you_start(&wanted, &added))
        (super::machines_file::ways(&wanted))
        p { (words::CODE_THEN) }
        // #444: a raced code shows as another machine's name there.
        p { (words::CODE_CHECK) }
        p { a href=([ADMIN_MACHINE, "?id=", id].concat()) { (words::CODE_CHECK_LINK) } }
        (super::machines_file::socket_note())
        p { a href=(ADMIN_MACHINES) { (words::BACK) } }
    };
    page_titled(&ui, words::CODE_TITLE, false, main)
}

/// Whether `account` is a Co-Admin and `id` a machine the Admin added. Its
/// containers, logs, services and allowances are then the Admin's alone
/// (the rank rule: #125, #211).
pub(crate) async fn owners_machine_for_co_admin(
    context: &Context,
    account: crate::auth::AccountId,
    id: &str,
) -> Result<bool, crate::db::DbError> {
    let id = id.to_string();
    context
        .state
        .db
        .read(move |db| {
            Ok(crate::auth::co_admin_name(db, account)?.is_some()
                && machines::made_by_owner(db, &id)? == Some(true))
        })
        .await
}

/// `POST /admin/machines/code` (confirm it's you): a new pairing code.
pub async fn new_code(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let admin = who.as_admin();
    let Posted { context, answers } = posted;
    let id = answer(&answers, "id").to_string();
    let address = answer(&answers, "address")
        .trim()
        .trim_end_matches('/')
        .to_string();
    // The fallback (from the request's Host) is checked like a typed one.
    let address = Some(address)
        .filter(|address| address_ok(address))
        .or_else(|| Some(own_address(&context)).filter(|address| address_ok(address)))
        .unwrap_or_default();
    let (from, at) = (context.from, now());
    let id_for_page = id.clone();
    let made = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let co_admin = crate::auth::co_admin_name(&transaction, admin.account_id())?;
            if co_admin.is_some() && machines::made_by_owner(&transaction, &id)? == Some(true) {
                return Ok(Err(()));
            }
            let machine = machines::get(&transaction, &id)?;
            // A new command allows what the host allows now.
            let allow = match &machine {
                Some(machine) if !machine.allowed.is_empty() => allow_list(&machine.allowed),
                _ => words::FIRST_ALLOW_LIST.to_string(),
            };
            let name = machine.map(|m| m.name);
            let code = machines::new_pairing_code(&transaction, &id, at)?;
            if let Some(name) = &name {
                // A new code lets a new Ghostship take the machine's place.
                crate::auth::tell_admin(&transaction, admin.account_id(), at, |co_admin| {
                    words::co_admin_new_code(co_admin, name)
                })?;
                record_admin_change(
                    &transaction,
                    at,
                    &admin,
                    Event::SettingChanged,
                    words::LOG_SUBJECT,
                    Some(("", name)),
                    from,
                )?;
            }
            transaction.commit()?;
            Ok(Ok(name.zip(code).map(|(name, code)| (name, code, allow))))
        })
        .await;
    match made {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(Err(())) => redirect(&[ADMIN_MACHINES, "?notice=owner_only"].concat()),
        Ok(Ok(None)) => redirect(ADMIN_MACHINES),
        Ok(Ok(Some((name, code, allow)))) => {
            // The passkeys this host already takes, and no other: adding one
            // is a choice.
            let keys = machines::host_file::held_keys(
                machines::Hub::new(context.state.db.clone())
                    .passkeys(&id_for_page)
                    .as_ref(),
            );
            code_page(
                &id_for_page,
                &name,
                &address,
                &code.shown(),
                &allow,
                keys.as_deref(),
            )
        }
    }
}

/// `POST /admin/machines/remove` (confirm it's you).
pub async fn remove(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let admin = who.as_admin();
    let Posted { context, answers } = posted;
    let id = answer(&answers, "id").to_string();
    // The rank rule (#125): a Co-Admin never removes the Admin's machine.
    match owners_machine_for_co_admin(&context, admin.account_id(), &id).await {
        Ok(true) => return redirect(&[ADMIN_MACHINES, "?notice=owner_only"].concat()),
        Ok(false) => {}
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    }
    let any_paired = || async {
        context
            .state
            .db
            .read(machines::reach::any_paired)
            .await
            .unwrap_or(true)
    };
    // Stage 3: when the last paired machine goes, its pages hide again; the
    // page says so once (and that nothing was deleted).
    let paired_before = any_paired().await;
    let hub = machines::Hub::new(context.state.db.clone());
    let removed = match hub.remove(&id).await {
        Ok(removed) => removed,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    if let Some(name) = removed {
        let (from, at) = (context.from, now());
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
                    Some((&name, "")),
                    from,
                )?;
                crate::auth::tell_admin(db, admin.account_id(), at, |co_admin| {
                    words::co_admin_removed(co_admin, &name)
                })?;
                Ok(())
            })
            .await;
        if let Err(error) = logged {
            crate::web::log_problem(&crate::auth::AuthError::Db(error));
        }
    }
    if paired_before && !any_paired().await {
        return redirect(&[ADMIN_MACHINES, "?notice=last_removed"].concat());
    }
    redirect(&[ADMIN_MACHINES, "?notice=removed"].concat())
}

/// What Suricata saw at each open door (#75): for every watchdog warning
/// that an app can be opened around the gate, by its subject, the port and
/// the summary (`None`: Suricata never reported from this machine).
fn open_doors(
    db: &rusqlite::Connection,
    machine: &str,
    conditions: &[machines::conditions::Condition],
    at: i64,
) -> rusqlite::Result<HashMap<String, (u16, Option<security::OpenDoor>)>> {
    let mut doors = HashMap::new();
    let mut names = None;
    for condition in conditions {
        if condition.kind != machines::conditions::Kind::Container.key()
            || !condition
                .subject
                .starts_with(machines::conditions::WATCHDOG)
        {
            continue;
        }
        let Some(port) = words::around_gate_port(&condition.detail) else {
            continue;
        };
        // The network map's names, read once and only when needed.
        let names = match &mut names {
            Some(names) => names,
            empty => empty.insert(security::names(db)?),
        };
        let door = security::open_door(db, machine, port, names, at)?;
        doors.insert(condition.subject.clone(), (port, door));
    }
    Ok(doors)
}

/// The summary under an open door's warning: calm, and only what Suricata
/// flagged (Bottleship keeps no record of connections).
fn open_door(ui: &Ui, port: u16, door: Option<&security::OpenDoor>) -> Markup {
    let link = [ADMIN_SECURITY, "?port=", &port.to_string()].concat();
    html! {
        div.open-door {
            @match door {
                None => { p.hint { (ui.t(Text::OpenDoorNotWatching)) } }
                Some(door) if door.times == 0 => {
                    p { (ui.t(Text::OpenDoorNothing { port })) }
                    p.hint { (ui.t(Text::OpenDoorRuleHint)) }
                }
                Some(door) => {
                    p {
                        (ui.t(Text::OpenDoorSeen { times: door.times, port, devices: door.devices }))
                        @if let Some(last) = door.last_at {
                            (' ') (ui.t(Text::OpenDoorLast)) (' ')
                            @let moment = Moment::in_zone(last, &ui.time_zone);
                            time datetime=(moment.machine) { (moment.shown) }
                        }
                    }
                    @if !door.top.is_empty() {
                        p { (ui.t(Text::OpenDoorMostFrom)) }
                        ul {
                            @for device in &door.top {
                                li {
                                    @if let Some(name) = &device.name {
                                        strong { (name) } (' ')
                                    }
                                    code { (device.ip) } (' ')
                                    (ui.t(Text::OpenDoorAlerts { times: device.times }))
                                }
                            }
                        }
                    }
                    p { a href=(link) { (ui.t(Text::OpenDoorLink { port })) } }
                }
            }
        }
    }
}

/// `GET /admin/machine?id=…`.
pub async fn machine(who: AdminSession, context: Context) -> Response {
    let id = context.query.get("id").unwrap_or("").to_string();
    let owner = is_owner(&context, who.account_id()).await;
    // Socket facts are for a login that passed the second step; a password alone sees the sentence only.
    let two_step = matches!(context.session, Some(crate::auth::Session::TwoStepAdmin(_)));
    let locked = match owners_machine_for_co_admin(&context, who.account_id(), &id).await {
        Ok(locked) => locked,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let found = context
        .state
        .db
        .read(move |db| {
            let Some(machine) = machines::get(db, &id)? else {
                return Ok(None);
            };
            let conditions = machines::conditions::list(db, &id)?;
            // No open-door summary, and no link to the Security page, while
            // intrusion alerts are switched off (#301).
            let doors = if crate::features::Features::read(db)?.security {
                open_doors(db, &id, &conditions, now())?
            } else {
                HashMap::new()
            };
            let services = machines::units::list(db, &id)?;
            // C2 task 14: its update window and what waits for it.
            let window = (
                machines::update_window::get(db, &id)?,
                machines::update_window::waiting(db, &id)?,
                crate::uptime::maintenance::site_zone(db)?,
            );
            let own_update = machines::own_update::newest(db, &id)?;
            Ok::<_, rusqlite::Error>(Some((
                machine, conditions, doors, services, window, own_update,
            )))
        })
        .await;
    let (machine, conditions, doors, services, window, own_update) = match found {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok(None) => {
            let ui = Ui::current();
            let main =
                html! { h1 { (words::NOT_FOUND) } p { a href=(ADMIN_MACHINES) { (words::BACK) } } };
            return page_titled(&ui, words::NOT_FOUND, false, main);
        }
        Ok(Some(found)) => found,
    };
    let hub = machines::Hub::new(context.state.db.clone());
    let ui = Ui::current();
    let address = own_address(&context);
    // An answer to the permissions form is shown beside its Save button;
    // any other answer, up here.
    let answered = context.query.get("answer").and_then(machines::take_answer);
    let from_allow = context.query.get("from") == Some("allow");
    let (shown, allow_said) = if from_allow {
        (None, answered)
    } else {
        (answered, None)
    };
    let ticked: Option<Vec<String>> = context.query.get("ticked").map(|list| {
        list.split(',')
            .filter(|word| is_editable(word))
            .map(str::to_string)
            .collect()
    });
    let asked_id = context.query.get("id").unwrap_or("").to_string();
    let passkey = host_passkey(&context, &asked_id).await;
    let expected_notice = match context.query.get("expected") {
        Some("done") => Some((true, words::HOST_EXPECTED_DONE)),
        Some("gone") => Some((false, words::HOST_EXPECTED_GONE)),
        Some("admin") => Some((false, words::HOST_EXPECTED_ADMIN_ONLY)),
        _ => None,
    };
    let main = html! {
        header.host-head {
            h1 { span.host-dot aria-hidden="true" {} (machine.name) }
            p.host-meta {
                span { (words::state_line(state_words(&hub, &machine), &shown_time(machine.last_seen))) }
                span { (words::VERSION) (' ') (machine.version) }
                span { (words::system_line(&machine.os, &machine.arch)) }
                span { (machine.hostname) }
            }
            p.host-go {
                a.button href=([MACHINES_ONE, "?id=", machine.id.as_str()].concat()) { (words::HOST_OPEN) }
                a href=([crate::web::pages::common::ADMIN_CONTAINERS, "?machine=", machine.id.as_str()].concat()) { (words::MAP_MACHINE_LINK) }
                small { (words::HOST_OPEN_HINT) }
            }
        }
        @if let Some((done, said)) = expected_notice {
            p.notice.(if done { "notice-done" } else { "notice-important" }) role="status" { (said) }
        }
        @if let Some((ok, said)) = &shown {
            p.notice.(if *ok { "notice-done" } else { "notice-important" }) role="status" {
                strong.notice-label { (ui.t(if *ok { Text::NoticeDone } else { Text::NoticeImportant })) }
                (' ')
                (said)
            }
        }
        (super::machines_cards::apparmor(&machine))
        (old_file_notice(&machine, locked, two_step))
        (containers_notice(&ui, &machine, locked, two_step, hub.is_connected(&machine.id)))
        @if !conditions.is_empty() {
            h2 { (words::CONDITIONS_HEADING) }
            ul.conditions {
                @for condition in &conditions {
                    li.notice {
                        strong.notice-label {
                            (if condition.level == machines::conditions::Level::Critical { words::CRITICAL } else { words::WARNING })
                        }
                        (' ')
                        (condition.detail)
                        (' ')
                        small { (words::CONDITION_SINCE) (' ') (shown_time(Some(condition.first_seen))) }
                        // Did anyone use the open door? (#75)
                        @if let Some((port, door)) = (condition.kind == machines::conditions::Kind::Container.key())
                            .then(|| doors.get(&condition.subject))
                            .flatten()
                        {
                            (open_door(&ui, *port, door.as_ref()))
                        }
                        // Host watch (step 51c): an admin can say it's expected.
                        @if condition.kind == "host"
                            && machines::hostwatch::Subject::parse(&condition.subject)
                                .is_some_and(|subject| subject.can_be_expected())
                        {
                            form.inline-form method="post" action=(ADMIN_MACHINES_EXPECTED) {
                                (hidden_field("id", &machine.id))
                                (hidden_field("subject", &condition.subject))
                                (secondary_button(&ui, Text::MachineHostExpected, None))
                            }
                        }
                    }
                }
            }
        }
        @if !locked { (super::machines_own_update::section(&ui, &hub, &machine, own_update.as_ref(), two_step)) }
        (update_lines(&ui, &machine))
        @if locked {
            p.hint { (ui.t(Text::MachineOwnerOnlyHint)) }
        }
        nav.host-jump aria-label=(words::HOST_JUMP_LABEL) {
            a href="#allow" { (words::HOST_JUMP_ALLOW) }
            a href="#limits" { (words::HOST_JUMP_LIMITS) }
            a href="#reach" { (words::HOST_JUMP_REACH) }
            a href="#watcher" { (words::HOST_JUMP_WATCH) }
            a href="#danger" { (words::HOST_JUMP_DANGER) }
        }
        div.host-grid {
            div.host-left {
                @if !locked { (allow_form(&ui, &machine, ticked.as_deref(), allow_said.as_ref(), &passkey, hub.code_ready(&machine.id), hub.by_code(&machine.id).as_deref())) }
                @if !locked && machine.paired {
                    div.host-sec #limits {
                        h2 { (words::LIMITS_HEADING) }
                        p { (words::LIMITS_MOVED) (' ') a href=(panel_address(MACHINES_ONE, &machine.id, false, None)) { (words::LIMITS_MOVED_LINK) } }
                    }
                }
            }
            div.host-side {
                @if !locked { div.host-sec { (crate::web::pages::machine_window::section(&machine, window.0.as_ref(), &window.1, &window.2)) } }
                @if !locked { div.host-sec { (crate::web::pages::machine_registries::section(&machine)) } }
                @if !locked { div.host-sec { (reach_form(&ui, &machine, context.query.get("reach"))) } }
                @if owner { div.host-sec { (watcher_form(&ui, &machine)) } }
                div.host-sec { (system_services(&ui, &machine, &services, locked)) }
                @if !locked {
                    div.host-sec id="danger" {
                        h2 { (words::HOST_DANGER_HEADING) }
                        div.setting-rows {
                            div.setting-row {
                                div.setting-words { b { (words::NEW_CODE_HEADING) } p.hint { (words::NEW_CODE_BODY) } }
                                div.setting-control {
                                    form method="post" action=(ADMIN_MACHINES_CODE) {
                                        (hidden_field("id", &machine.id))
                                        (hidden_field("address", &address))
                                        (secondary_button(&ui, Text::MachineNewCodeButton, Some((Text::ForName, machine.name.as_str()))))
                                    }
                                }
                            }
                            div.setting-row {
                                div.setting-words { b { (words::REMOVE_HEADING) } p.hint { (words::REMOVE_BODY) } }
                                div.setting-control {
                                    form method="post" action=(ADMIN_MACHINES_REMOVE) {
                                        (hidden_field("id", &machine.id))
                                        (secondary_button(&ui, Text::MachineRemoveButton, Some((Text::ForName, machine.name.as_str()))))
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        p { a href=(ADMIN_MACHINES) { (words::BACK) } }
    };
    page_titled(&ui, &machine.name, false, main)
}

/// This host's Ghostship runs with an old file, and the way to the new one.
fn old_file_notice(machine: &Machine, locked: bool, two_step: bool) -> Markup {
    html! {
        @if machine.old_file() {
            div.notice.notice-important role="status" {
                p { strong { (words::OLD_FILE) } }
                p { (words::OLD_FILE_WHY) }
                // Its page asks for the second step, and a Co-Admin can't
                // open the Admin's.
                @if two_step && !locked {
                    p {
                        a.button.button-secondary href=(super::machines_file::link(machine)) { (words::OLD_FILE_SHOW) }
                    }
                    p.hint { (words::PROBLEM_FILE_HINT) }
                }
            }
        }
    }
}

/// Why the container list may be wrong (#520): never an empty list with no
/// reason. Only the notice: the list itself is on the host's own page. What Ghostship found at a
/// refused socket (path, account, groups, mode) is for a two-step admin session only; a password-only
/// admin gets the sentence and the one fix.
fn containers_notice(
    ui: &Ui,
    machine: &Machine,
    locked: bool,
    two_step: bool,
    connected: bool,
) -> Markup {
    if !machine.allowed.iter().any(|word| word == "containers") {
        return html! {};
    }
    let Some(why) = machine.containers_problem.as_deref() else {
        return html! {};
    };
    let reason = ghostship_proto::trouble::known(why);
    let facts = reason.and_then(|reason| {
        machine
            .containers_problem_facts
            .as_deref()
            .and_then(ghostship_proto::trouble::facts_from_json)
            .or_else(|| ghostship_proto::trouble::facts(why, reason))
    });
    // A socket that is missing or closed to it is put right in its own file.
    let in_its_file = matches!(
        reason,
        Some(ghostship_proto::trouble::REFUSED | ghostship_proto::trouble::NO_SOCKET)
    );
    html! {
        div.notice role="status" {
            p { strong { (words::CONTAINERS_PROBLEM) } }
            // Not connected: it may have been put right since.
            @if !connected {
                p { strong { (words::problem_not_connected(&shown_time(machine.last_seen))) } }
            } @else if let Some(running) = facts.as_ref().and_then(|facts| facts.running) {
                p { (words::problem_found(&shown_time(Some(running.found)), &shown_time(Some(running.started)))) }
                @if running.reload == Some(true) {
                    p { strong { (words::PROBLEM_RELOAD) } }
                } @else if let Some(at) = running.changed {
                    p { strong { (words::problem_file_changed(&shown_time(Some(at)), running.reload.is_some())) } }
                }
            }
            @if let Some(reason) = reason {
                // A reason Ghostship knows: its one fix, and what the engine said folded away.
                p { (reason) }
                // A refused socket also says what Ghostship found at it (#549).
                @if two_step
                    && reason == ghostship_proto::trouble::REFUSED
                    && let Some(facts) = &facts
                {
                    (socket_refused(ui, facts, words::needs_own_user(machine.allowed.iter().map(String::as_str))))
                }
                // Its page asks for the second step, and a Co-Admin can't
                // open the Admin's.
                @if in_its_file && two_step && !locked {
                    p {
                        a.button.button-secondary href=(super::machines_file::link(machine)) { (words::PROBLEM_FILE) }
                    }
                    p.hint { (words::PROBLEM_FILE_HINT) }
                }
                @let detail = ghostship_proto::trouble::detail(why, reason);
                @if !detail.is_empty() {
                    details {
                        summary { (words::CONTAINERS_PROBLEM_DETAIL) }
                        p { code { (detail) } }
                    }
                }
            } @else {
                p { (words::CONTAINERS_PROBLEM_FIX) code { (why) } }
                p { (words::CONTAINERS_PROBLEM_HELP) }
            }
            p {
                @if let Some(at) = machine.containers_at {
                    (words::CONTAINERS_OLD) (shown_time(Some(at)))
                } @else {
                    (words::CONTAINERS_NEVER)
                }
            }
            @if !locked && machine.features.iter().any(|word| word == ghostship_proto::trouble::FEATURE_CONTAINERS_NOW) {
                form method="post" action=(ADMIN_MACHINES_RECHECK) {
                    (hidden_field("id", &machine.id))
                    (secondary_button(ui, Text::MachineCheckAgainButton, Some((Text::ForName, machine.name.as_str()))))
                }
            }
        }
    }
}

/// `text` with each `{}` replaced, in order, by the next of `values`. The
/// values are put in as they are, never searched for `{}` themselves.
fn fill(text: &str, values: &[&str]) -> String {
    let mut out = String::new();
    let mut values = values.iter();
    for (position, piece) in text.split("{}").enumerate() {
        if position > 0 {
            out.push_str(values.next().copied().unwrap_or(""));
        }
        out.push_str(piece);
    }
    out
}

/// What Ghostship found at a socket it may not open (#549): the path, its
/// own account and the file's owner, group and mode, then what to do about
/// it. Where it couldn't read them, "unknown" and no guessing. A socket that
/// is root's alone (Podman's default) never gets "join the group root":
/// Ghostship runs as root there, or, with `own_user`, the socket is opened to
/// its group.
fn socket_refused(
    ui: &Ui,
    facts: &ghostship_proto::trouble::SocketFacts,
    own_user: bool,
) -> Markup {
    use ghostship_proto::trouble::Reach;
    let account = facts.account.as_ref().map(|account| {
        let user = match &account.user.name {
            Some(name) => fill(
                &ui.t(Text::SocketUserNamed),
                &[name, &account.user.id.to_string()],
            ),
            None => fill(&ui.t(Text::SocketUserBare), &[&account.user.id.to_string()]),
        };
        let groups: Vec<String> = account
            .groups
            .iter()
            .map(ghostship_proto::trouble::Id::shown)
            .collect();
        let in_groups = fill(
            &ui.t(if groups.len() == 1 {
                Text::SocketInGroup
            } else {
                Text::SocketInGroups
            }),
            &[&groups.join(&ui.t(Text::SocketListJoin))],
        );
        fill(&ui.t(Text::SocketUserAndGroups), &[&user, &in_groups])
    });
    let file = facts.file.as_ref().map(|file| {
        fill(
            &ui.t(Text::SocketFileCell),
            &[&file.owner.shown(), &file.group.shown(), &file.mode_text()],
        )
    });
    html! {
        @if let (Some(account), Some(file), Some(reach), Some(on_file)) =
            (&account, &file, facts.reach(), &facts.file)
        {
            table.socket-facts {
                tbody {
                    tr { th scope="row" { (ui.t(Text::SocketRowTried)) } td { code { (facts.socket) } } }
                    tr { th scope="row" { (ui.t(Text::SocketRowAccount)) } td { (account) } }
                    tr { th scope="row" { (ui.t(Text::SocketRowFile)) } td { (file) } }
                }
            }
            @let owner = on_file.owner.name.clone().unwrap_or_else(|| {
                fill(&ui.t(Text::SocketUserBare), &[&on_file.owner.id.to_string()])
            });
            @let group = on_file.group.shown();
            p {
                @match reach {
                    Reach::Neither if on_file.group.id == 0 => {
                        (ui.t(if own_user { Text::SocketFixRootOwnUser } else { Text::SocketFixRoot }))
                    }
                    Reach::Neither => { (fill(&ui.t(Text::SocketFixNeither), &[&owner, &group, &group])) }
                    Reach::Blocked => { (ui.t(Text::SocketFixBlocked)) }
                    Reach::LooksAllowed => { (ui.t(Text::SocketFixAllowed)) }
                }
            }
            @if on_file.group.id == 0 && facts.socket.ends_with("/docker.sock") {
                p.hint { (ui.t(Text::SocketDockerName)) }
            }
            @if reach == Reach::Neither && on_file.group.id != 0 && on_file.group.name.is_none() {
                p.hint { (fill(&ui.t(Text::SocketGroupHint), &[&group, &group])) }
            }
        } @else {
            @let unknown = ui.t(Text::SocketUnknown);
            p {
                (fill(
                    &ui.t(Text::SocketUnknownLine),
                    &[
                        &facts.socket,
                        file.as_deref().unwrap_or(&unknown),
                        account.as_deref().unwrap_or(&unknown),
                    ],
                ))
            }
        }
        p.hint { (fill(&ui.t(Text::SocketAllowSeparate), &[words::ALLOW_HEADING])) }
    }
}

/// The machine's system services (step 49d-2): their state, and, when the
/// machine's host allows control, buttons to start, stop or restart.
fn system_services(
    ui: &Ui,
    machine: &Machine,
    services: &[machines::units::Row],
    locked: bool,
) -> Markup {
    if !machine.allowed.iter().any(|word| word == "units") {
        return html! {
            h2 { (words::SERVICES_HEADING) }
            p { (words::SERVICES_OFF) }
        };
    }
    let controlled = !locked && machine.allowed.iter().any(|word| word == "unit_control");
    html! {
        h2 { (words::SERVICES_HEADING) }
        @if services.is_empty() {
            p { (words::NO_SERVICES) }
        } @else {
            div.table-wrap tabindex="0" role="region" aria-label=(words::SERVICES_HEADING) {
                table {
                    thead { tr {
                        th scope="col" { (words::COL_SERVICE) }
                        th scope="col" { (words::COL_STATE) }
                        th scope="col" { (words::COL_SINCE) }
                        @if controlled { th scope="col" { (words::COL_ACTIONS) } }
                    } }
                    tbody {
                        @for service in services {
                            @let running = matches!(service.active.as_str(), "active" | "activating" | "reloading");
                            @let there = !matches!(service.load.as_str(), "not-found" | "masked");
                            tr {
                                th scope="row" {
                                    (service.name)
                                    @if !service.description.is_empty() {
                                        br;
                                        small { (service.description) }
                                    }
                                }
                                td { (words::unit_state(&service.load, &service.active)) }
                                td { @if service.since > 0 { (shown_time(Some(service.since))) } }
                                @if controlled {
                                    td {
                                        @if there {
                                            @for action in UnitAction::ALL {
                                                // Start for one that isn't running; stop and restart for one that is.
                                                @if (action == UnitAction::Start) != running {
                                                    form.inline-form method="post" action=(ADMIN_MACHINES_UNIT) {
                                                        (hidden_field("id", &machine.id))
                                                        (hidden_field("unit", &service.name))
                                                        (hidden_field("action", action.word()))
                                                        (secondary_button(ui, unit_button(action), Some((Text::ForName, service.name.as_str()))))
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
            }
            @if !controlled && !locked {
                p { (words::SERVICES_NOT_CONTROLLED) }
            }
        }
    }
}

/// The button for one container action (used by the container page too).
pub(crate) fn action_button(action: ContainerAction) -> Text {
    match action {
        ContainerAction::Start => Text::MachineStartButton,
        ContainerAction::Stop => Text::MachineStopButton,
        ContainerAction::Restart => Text::MachineRestartButton,
        ContainerAction::Update => Text::MachineUpdateButton,
        ContainerAction::Kill => Text::MachineKillButton,
        ContainerAction::Pause => Text::MachinePauseButton,
        ContainerAction::Resume => Text::MachineResumeButton,
        ContainerAction::HealthCheck => Text::MachineHealthCheckButton,
    }
}

fn unit_button(action: UnitAction) -> Text {
    match action {
        UnitAction::Start => Text::MachineStartButton,
        UnitAction::Stop => Text::MachineStopButton,
        UnitAction::Restart => Text::MachineRestartButton,
    }
}

/// "Watch Bottleship": this machine tells the owner when Bottleship stops
/// answering (step 44f).
/// "Address for its apps": what apps found on this machine are added at.
fn reach_form(ui: &Ui, machine: &Machine, said: Option<&str>) -> Markup {
    if !machine.paired {
        return html! {};
    }
    html! {
        h2 #reach { (words::REACH_HEADING) }
        p { (words::REACH_INTRO) }
        @match said {
            Some("saved") => p role="status" { (words::REACH_SAVED) },
            Some("refused") => p role="alert" { (words::REACH_REFUSED) },
            _ => {}
        }
        form method="post" action=(ADMIN_MACHINES_REACH) {
            (hidden_field("id", &machine.id))
            // The heading is already `#reach`, so the box has an id of its own.
            (text_field_as(ui, &TextField {
                name: "reach",
                label: Text::MachineReachLabel,
                hint: None,
                value: &machine.reach,
                problem: None,
                autocomplete: "off",
                input: InputKind::Username,
            }, Some(ui.t(Text::MachineReachHint).into_owned()), "reach-address"))
            (secondary_button(ui, Text::MachineReachSave, None))
        }
    }
}

fn watcher_form(ui: &Ui, machine: &Machine) -> Markup {
    if !machine.paired {
        return html! {};
    }
    let allowed = machine.allowed.iter().any(|word| word == "watch");
    html! {
        h2 #watcher { (words::WATCHER_HEADING) }
        p { (words::WATCHER_INTRO) }
        @if !allowed && !machine.watcher {
            p { (words::WATCHER_NOT_ALLOWED) }
        } @else {
        p { (if machine.watcher { words::WATCHER_ON } else { words::WATCHER_OFF }) }
        @if machine.watcher && !allowed {
            p { (words::WATCHER_NOT_ALLOWED_NOW) }
        }
        form method="post" action=(ADMIN_MACHINES_WATCHER) {
            (hidden_field("id", &machine.id))
            (hidden_field("on", if machine.watcher { "0" } else { "1" }))
            @if machine.watcher {
                (secondary_button(ui, Text::MachineWatcherStop, None))
            } @else {
                (secondary_button(ui, Text::MachineWatcherStart, None))
            }
        }
        }
    }
}

/// `POST /admin/machines/watcher`: makes this machine the watcher (and no
/// other), or stops it watching; tells the machines whose watching changed.
pub async fn watcher(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let admin = who.as_admin();
    let Posted { context, answers } = posted;
    // The watcher gets the Admin's notification tokens and takes watching
    // from the Admin's machine: the Admin's choice alone (#208).
    if !is_owner(&context, who.account_id()).await {
        return redirect(&[ADMIN_MACHINES, "?notice=owner_only"].concat());
    }
    let id = answer(&answers, "id").to_string();
    let on = answer(&answers, "on") == "1";
    let (from, at) = (context.from, now());
    let sealer = context.state.auth.git_sealer();
    let machine = id.clone();
    let done = context
        .state
        .db
        .call(move |db| {
            let db = db.transaction()?;
            let Some(found) = machines::get(&db, &machine)? else {
                return Ok(None);
            };
            // Only a machine that allows it (an older Ghostship never does).
            if !found.paired || (on && !found.allowed.iter().any(|word| word == "watch")) {
                return Ok(None);
            }
            let changed = machines::set_watcher(&db, &machine, on)?;
            record_admin_change(
                &db,
                at,
                &admin,
                Event::SettingChanged,
                words::LOG_SUBJECT,
                Some((&found.name, words::watcher_log(on))),
                from,
            )?;
            // It copies the owner's notification settings to a machine.
            crate::auth::tell_admin(&db, admin.account_id(), at, |co_admin| {
                words::co_admin_watcher(co_admin, &found.name, on)
            })?;
            let mut requests = Vec::new();
            for changed in changed {
                let request = machines::watch_request(&db, &sealer, &changed, at)?;
                requests.push((changed, request));
            }
            db.commit()?;
            Ok(Some(requests))
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(None) => redirect(ADMIN_MACHINES),
        Ok(Some(requests)) => {
            let hub = machines::Hub::new(context.state.db.clone());
            for (machine, request) in requests {
                // Connected now: told at once; otherwise when it connects.
                hub.send(&machine, ghostship_proto::ToGhostship::Watch(request));
            }
            redirect(&[ADMIN_MACHINE, "?id=", &id, "#watcher"].concat())
        }
    }
}

/// `POST /admin/machines/reach`: keeps the address apps found on a machine
/// are added at.
pub async fn reach(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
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
    let wanted = answer(&answers, "reach").to_string();
    let (from, at) = (context.from, now());
    let machine = id.clone();
    let done = context
        .state
        .db
        .call(move |db| {
            let db = db.transaction()?;
            let Some(found) = machines::get(&db, &machine)? else {
                return Ok(None);
            };
            if !machines::set_reach(&db, &machine, &wanted)? {
                return Ok(Some(false));
            }
            record_admin_change(
                &db,
                at,
                &admin,
                Event::SettingChanged,
                words::LOG_SUBJECT,
                Some((&found.name, words::REACH_LOG)),
                from,
            )?;
            db.commit()?;
            Ok(Some(true))
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(None) => redirect(ADMIN_MACHINES),
        Ok(Some(saved)) => redirect(
            &[
                ADMIN_MACHINE,
                "?id=",
                &id,
                if saved {
                    "&reach=saved"
                } else {
                    "&reach=refused"
                },
                "#reach",
            ]
            .concat(),
        ),
    }
}

/// "Alert limits": a warning and a critical number for disk use,
/// temperature, processor use and memory use. Shown on the host's own page
/// (its Overview), where you look at the host when deciding.
pub(crate) fn limits_form(
    ui: &Ui,
    machine: &Machine,
    limits: &machines::limits::Limits,
    said: Option<&str>,
    back: &str,
) -> Markup {
    use machines::limits::Limits;
    if !machine.paired {
        return html! {};
    }
    let own = *limits != Limits::standard();
    html! {
        h2 #limits { (words::LIMITS_HEADING) }
        p { (words::LIMITS_INTRO) }
        @match said {
            Some("saved") => p role="status" { (words::LIMITS_SAVED) },
            Some("refused") => p role="alert" { (words::LIMITS_REFUSED) },
            _ => {}
        }
        p { (if own { words::LIMITS_OWN } else { words::LIMITS_STANDARD }) }
        form method="post" action=(ADMIN_MACHINES_LIMITS) {
            (hidden_field("id", &machine.id))
            (hidden_field("back", back))
            (limits_table(limits))
            (secondary_button(ui, Text::MachineLimitsSave, None))
        }
        @if own {
            form method="post" action=(ADMIN_MACHINES_LIMITS) {
                (hidden_field("id", &machine.id))
                (hidden_field("back", back))
                (hidden_field("reset", "1"))
                (secondary_button(ui, Text::MachineLimitsReset, None))
            }
        }
    }
}

/// The numbers of the limits form: a warning, a critical and the minutes
/// each kind is held, for each kind.
fn limits_table(limits: &machines::limits::Limits) -> Markup {
    use machines::limits::Kind;
    html! {
        table {
            thead {
                tr {
                    th scope="col" { }
                    th scope="col" { (words::LIMITS_WARNING) }
                    th scope="col" { (words::LIMITS_CRITICAL) }
                    th scope="col" { (words::LIMITS_MINUTES) }
                }
            }
            tbody {
                @for kind in Kind::ALL {
                    @let pair = limits.get(kind);
                    tr {
                        th scope="row" { (words::limit_label(kind)) }
                        @for (part, value, label) in [
                            ("warning", pair.warning, words::LIMITS_WARNING),
                            ("critical", pair.critical, words::LIMITS_CRITICAL),
                        ] {
                            td {
                                input.text-input type="number" inputmode="decimal" min="1"
                                    max=(kind.highest()) step="any" required
                                    name=(format!("{}_{part}", kind.key()))
                                    value=(value)
                                    aria-label=(words::limit_field(kind, label));
                            }
                        }
                        td {
                            @if kind == Kind::Disk {
                                (words::LIMITS_AT_ONCE)
                            } @else {
                                input.text-input type="number" inputmode="numeric" min="1"
                                    max=(Kind::MOST_MINUTES) step="1" required
                                    name=(format!("{}_minutes", kind.key()))
                                    value=(limits.minutes(kind))
                                    aria-label=(words::limit_field(kind, words::LIMITS_MINUTES));
                            }
                        }
                    }
                }
            }
        }
    }
}

/// "Alert limits for every machine", on the list of machines.
pub(crate) fn limits_all_form(ui: &Ui, shown_for: Option<(&str, &str)>) -> Markup {
    html! {
        h2 #limits-all { (words::LIMITS_ALL_HEADING) }
        p { (words::LIMITS_ALL_INTRO) }
        form method="post" action=(ADMIN_MACHINES_LIMITS) {
            (hidden_field("all", "1"))
            // From a host's alerts panel: back to it afterwards.
            @if let Some((id, back)) = shown_for {
                (hidden_field("id", id))
                (hidden_field("back", back))
            }
            (limits_table(&machines::limits::Limits::standard()))
            (secondary_button(ui, Text::MachineLimitsAll, None))
        }
    }
}

/// `POST /admin/machines/limits`: keeps this machine's alert limits (all or
/// none), or puts the standard ones back.
pub async fn limits(who: TwoStepAdminSession, posted: Posted) -> Response {
    use machines::limits::{Kind, Pair};
    let admin = who.as_admin();
    let Posted { context, answers } = posted;
    let id = answer(&answers, "id").to_string();
    let every = answer(&answers, "all") == "1";
    // On the Admin's machine, the Admin's alone (#211). Every machine is
    // the same rule, machine by machine, below.
    if !every
        && owners_machine_for_co_admin(&context, admin.account_id(), &id)
            .await
            .unwrap_or(true)
    {
        return redirect(&[ADMIN_MACHINES, "?notice=owner_only"].concat());
    }
    let reset = answer(&answers, "reset") == "1";
    // The panel it was sent from, if it was sent from one.
    let back = match answer(&answers, "back") {
        "list" => Some(MACHINES),
        "host" => Some(MACHINES_ONE),
        _ => None,
    };
    let panel = |said: &str| back.map(|page| panel_address(page, &id, every, Some(said)));
    // Read every number first: one bad one means none is kept.
    let number = |name: &str| -> Option<f64> {
        answer(&answers, name)
            .trim()
            .replace(',', ".")
            .parse::<f64>()
            .ok()
    };
    let mut chosen = Vec::new();
    if !reset {
        for kind in Kind::ALL {
            let pair = number(&format!("{}_warning", kind.key()))
                .zip(number(&format!("{}_critical", kind.key())))
                .map(|(warning, critical)| Pair { warning, critical });
            // The minutes held: none for disk use, and a whole number for the rest.
            let minutes = if kind == Kind::Disk {
                Some(0)
            } else {
                answer(&answers, &format!("{}_minutes", kind.key()))
                    .trim()
                    .parse::<u32>()
                    .ok()
                    .filter(|minutes| machines::limits::allowed_minutes(kind, *minutes))
            };
            match (pair, minutes) {
                (Some(pair), Some(minutes)) if machines::limits::allowed(kind, pair) => {
                    chosen.push((kind, pair, minutes));
                }
                _ => {
                    let to = panel("refused").unwrap_or_else(|| {
                        if every {
                            [ADMIN_MACHINES, "?notice=limits_refused#limits-all"].concat()
                        } else {
                            panel_address(MACHINES_ONE, &id, false, Some("refused"))
                        }
                    });
                    return redirect(&to);
                }
            }
        }
    }
    let (from, at) = (context.from, now());
    let machine = id.clone();
    let account = admin.account_id();
    // A Co-Admin can't change the Admin's own machines (#211), so for every
    // machine those are left as they are.
    let co_admin = context
        .state
        .db
        .read(move |db| crate::auth::co_admin_name(db, account))
        .await
        .map(|name| name.is_some())
        .unwrap_or(true);
    let done = context
        .state
        .db
        .call(move |db| {
            let db = db.transaction()?;
            let targets: Vec<machines::Machine> = if every {
                machines::list(&db)?
                    .into_iter()
                    .filter(|m| m.paired)
                    .filter(|m| {
                        !(co_admin
                            && machines::made_by_owner(&db, &m.id).ok().flatten() == Some(true))
                    })
                    .collect()
            } else {
                match machines::get(&db, &machine)? {
                    Some(found) => vec![found],
                    None => return Ok(false),
                }
            };
            for found in &targets {
                if reset {
                    machines::limits::reset(&db, &found.id)?;
                }
                for (kind, pair, minutes) in &chosen {
                    machines::limits::set_with(&db, &found.id, *kind, *pair, *minutes)?;
                }
            }
            let subject = if every {
                words::LIMITS_ALL_SUBJECT.to_string()
            } else {
                targets.first().map(|m| m.name.clone()).unwrap_or_default()
            };
            record_admin_change(
                &db,
                at,
                &admin,
                Event::SettingChanged,
                words::LOG_SUBJECT,
                Some((
                    &subject,
                    if reset {
                        words::LIMITS_RESET_LOG
                    } else if every {
                        words::LIMITS_ALL_LOG
                    } else {
                        words::LIMITS_LOG
                    },
                )),
                from,
            )?;
            crate::auth::tell_admin(&db, admin.account_id(), at, |co_admin| {
                words::co_admin_limits(co_admin, &subject)
            })?;
            db.commit()?;
            Ok(true)
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(false) => redirect(ADMIN_MACHINES),
        Ok(true) => redirect(&panel("saved").unwrap_or_else(|| {
            if every {
                [ADMIN_MACHINES, "?notice=limits_all_saved"].concat()
            } else {
                panel_address(MACHINES_ONE, &id, false, Some("saved"))
            }
        })),
    }
}

/// The page `page` with a host's alerts panel open over it.
pub(crate) fn panel_address(page: &str, id: &str, every: bool, said: Option<&str>) -> String {
    let key = if page == MACHINES {
        "?alerts="
    } else {
        "?alerts=1&id="
    };
    let mut address = [page, key, &crate::web::form::percent_encode(id)].concat();
    if every {
        address.push_str("&every=1");
    }
    if let Some(said) = said {
        address.push_str("&limits=");
        address.push_str(said);
    }
    address
}

/// `POST /admin/machines/drive`: keeps a drive's name, or archives or
/// brings back a drive. A Co-Admin can't on the Admin's own host (#211).
pub async fn drive(who: TwoStepAdminSession, posted: Posted) -> Response {
    let admin = who.as_admin();
    let Posted { context, answers } = posted;
    let id = answer(&answers, "id").to_string();
    let (device, model) = (
        answer(&answers, "device").to_string(),
        answer(&answers, "model").to_string(),
    );
    let back = |said: &str| {
        redirect(
            &[
                MACHINES_ONE,
                "?id=",
                &crate::web::form::percent_encode(&id),
                "&tab=drives",
                said,
                "#drive-names",
            ]
            .concat(),
        )
    };
    if owners_machine_for_co_admin(&context, admin.account_id(), &id)
        .await
        .unwrap_or(true)
    {
        return redirect(&[ADMIN_MACHINES, "?notice=owner_only"].concat());
    }
    // Only a drive the host has reported, or one already noted, can be named:
    // nothing else is kept.
    let label = machines::drive_notes::tidy(answer(&answers, "label"));
    let archive = answer(&answers, "archive") == "1";
    // A name form keeps the archive mark; the Archive button sets it; the
    // Bring back form (it sends no `archive` and no change to the name)
    // clears it.
    let bring_back = answer(&answers, "unarchive") == "1";
    let (at, from) = (now(), context.from);
    let account = admin.account_id();
    let machine_id = id.clone();
    let done = context
        .state
        .db
        .call(move |db| {
            let db = db.transaction()?;
            let Some(found) = machines::get(&db, &machine_id)? else {
                return Ok(false);
            };
            let notes = machines::drive_notes::all(&db, &machine_id)?;
            let known = notes.iter().any(|n| n.device == device && n.model == model)
                || machines::latest(&db, &machine_id)?.is_some_and(|reading| {
                    reading
                        .drives
                        .iter()
                        .any(|d| d.device == device && d.model == model)
                });
            if !known {
                return Ok(false);
            }
            let was = notes
                .iter()
                .find(|n| n.device == device && n.model == model)
                .is_some_and(|n| n.archived);
            let archived = if bring_back { false } else { archive || was };
            machines::drive_notes::set(&db, &machine_id, &device, &model, &label, archived)?;
            record_admin_change(
                &db,
                at,
                &admin,
                Event::SettingChanged,
                words::LOG_SUBJECT,
                Some((
                    &found.name,
                    if bring_back {
                        words::DRIVE_LOG_BACK
                    } else if archive {
                        words::DRIVE_LOG_ARCHIVED
                    } else {
                        words::DRIVE_LOG_NAMED
                    },
                )),
                from,
            )?;
            crate::auth::tell_admin(&db, account, at, |co_admin| {
                words::co_admin_drive(co_admin, &found.name)
            })?;
            db.commit()?;
            Ok(true)
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(false) => redirect(ADMIN_MACHINES),
        Ok(true) => back(""),
    }
}

/// `POST /admin/machines/drive-limit`: sets, changes or removes an admin's
/// own limit for one SMART reading of one drive (#593). A Co-Admin can't on
/// the Admin's own host (#211).
pub async fn drive_limit(who: TwoStepAdminSession, posted: Posted) -> Response {
    use crate::machines::drive_limits::{self, Key, Refused};
    let admin = who.as_admin();
    let Posted { context, answers } = posted;
    let id = answer(&answers, "id").to_string();
    if owners_machine_for_co_admin(&context, admin.account_id(), &id)
        .await
        .unwrap_or(true)
    {
        return redirect(&[ADMIN_MACHINES, "?notice=owner_only"].concat());
    }
    let (device, model) = (
        answer(&answers, "device").to_string(),
        answer(&answers, "model").to_string(),
    );
    let key = Key {
        id: answer(&answers, "attribute").parse().unwrap_or(0),
        name: answer(&answers, "name").to_string(),
    };
    let remove = answer(&answers, "remove") == "1";
    // Not a whole number counts as 0, which is refused with the least it can be.
    let most: u64 = answer(&answers, "most").trim().parse().unwrap_or(0);
    let reason = answer(&answers, "reason").to_string();
    let (at, from) = (now(), context.from);
    let account = admin.account_id();
    let (machine_id, drive_device) = (id.clone(), device.clone());
    let done = context
        .state
        .db
        .call(move |db| {
            let db = db.transaction()?;
            let Some(found) = machines::get(&db, &machine_id)? else {
                return Ok(None);
            };
            let changed = if remove {
                drive_limits::remove(&db, &machine_id, &device, &model, &key)?
            } else {
                // Only for a drive in the newest reading, as it is now.
                let drive = machines::latest(&db, &machine_id)?.and_then(|reading| {
                    reading
                        .drives
                        .into_iter()
                        .find(|d| d.device == device && d.model == model)
                });
                let answer = match &drive {
                    None => Err(Refused::NothingToWatch),
                    Some(drive) => drive_limits::set(
                        &db,
                        &machine_id,
                        drive,
                        &key,
                        most,
                        &reason,
                        account.get(),
                        at,
                    )?,
                };
                if let Err(why) = answer {
                    return Ok(Some(why.to_word()));
                }
                true
            };
            if changed {
                record_admin_change(
                    &db,
                    at,
                    &admin,
                    Event::SettingChanged,
                    words::LOG_SUBJECT,
                    Some((
                        &found.name,
                        &words::drive_limit_log(
                            &words::reading_name(key.id, &key.name),
                            &device,
                            (!remove).then_some(most),
                        ),
                    )),
                    from,
                )?;
                crate::auth::tell_admin(&db, account, at, |co_admin| {
                    words::co_admin_drive(co_admin, &found.name)
                })?;
            }
            db.commit()?;
            Ok(Some(if remove { "removed" } else { "saved" }.to_string()))
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(None) => redirect(ADMIN_MACHINES),
        Ok(Some(said)) => redirect(
            &[
                MACHINES_ONE,
                "?id=",
                &crate::web::form::percent_encode(&id),
                "&tab=drives&drive=",
                &crate::web::form::percent_encode(&drive_device),
                "&limit=",
                &said,
                "#drive-limits",
            ]
            .concat(),
        ),
    }
}

/// "What this host allows": the list, a code from the authenticator, Save.
/// Stage 3: one line per thing this machine allows but its Ghostship is too
/// old to do, instead of a button that would fail. Security alerts only
/// while Bottleship's Security feature is on.
fn update_lines(ui: &Ui, machine: &Machine) -> Markup {
    let missing: Vec<Text> = machines::reach::needs_update(machine)
        .into_iter()
        .filter(|word| *word != "suricata" || ui.shell.features.security)
        .filter_map(|word| match word {
            "hostwatch" => Some(Text::GhostshipFeatureHostwatch),
            "services" => Some(Text::GhostshipFeatureServices),
            "wake" => Some(Text::GhostshipFeatureWake),
            "suricata" => Some(Text::GhostshipFeatureSuricata),
            "units" => Some(Text::GhostshipFeatureUnits),
            "unit_control" => Some(Text::GhostshipFeatureUnitControl),
            _ => None,
        })
        .collect();
    html! {
        @for what in missing {
            p.hint { (ui.t_with(Text::GhostshipUpdateFor, &ui.t(what))) }
        }
    }
}

/// The words the permissions form changes, in groups. Everything Ghostship
/// only lets its host set is listed after them, greyed.
pub(super) const ALLOW_GROUPS: [(&str, &[&str]); 4] = [
    (
        words::ALLOW_GROUP_READ,
        &[
            "stats",
            "temperatures",
            "disks",
            "gpus",
            "drives",
            "units",
            "containers",
            "events",
            "processes",
            "images",
            "system_logs",
            "disks_read",
            "network_read",
            "accounts_read",
            "vms",
        ],
    ),
    (
        words::ALLOW_GROUP_ACT,
        &[
            "start",
            "stop",
            "restart",
            "pause",
            "kill",
            "logs",
            "inspect",
            "update",
            "rename",
            "remove",
            "healthcheck",
            "reconfigure",
            "update_ghostship",
        ],
    ),
    (
        words::ALLOW_GROUP_BIGGER,
        &["pods", "create", "storage_create", "prune", "registries"],
    ),
    (
        words::ALLOW_GROUP_NETWORK,
        &[
            "devices",
            "wake",
            "watch",
            "sweep",
            "services",
            "identify",
            "lldp",
            "snmp",
            "hostwatch",
            "suricata",
        ],
    ),
];

/// Whether the form may ever change this word (the rest are kept as they
/// are).
fn is_editable(word: &str) -> bool {
    ALLOW_GROUPS.iter().any(|(_, group)| group.contains(&word))
}

/// Whether the host's own code can change this word on that host. `by_code`:
/// what the host says ([`machines::Hub::by_code`]).
pub(super) fn code_changes(word: &str, by_code: Option<&[String]>) -> bool {
    is_editable(word)
        && (!ghostship_proto::CODE_ONLY_WORDS.contains(&word)
            || by_code.is_some_and(|words| words.iter().any(|one| one == word)))
}

/// The permissions form (#548): every word in groups, the code and Save in
/// one bar, and what came of the last Save beside that bar.
/// `ticked` is what the person ticked when a change was refused, so they
/// can try again without ticking it all again.
fn allow_form(
    ui: &Ui,
    machine: &Machine,
    ticked: Option<&[String]>,
    said: Option<&(bool, String)>,
    passkey: &HostPasskey,
    code_ready: Option<bool>,
    by_code: Option<&[String]>,
) -> Markup {
    if !machine.paired {
        return html! {};
    }
    let unlocked = machine.unlocked_until.filter(|until| *until > now());
    let is_on = |word: &str| match ticked {
        Some(list) => list.iter().any(|ticked| ticked == word),
        None => machine.allowed.iter().any(|allowed| allowed == word),
    };
    let words = || {
        ALLOW_GROUPS
            .iter()
            .flat_map(|(_, group)| group.iter())
            .filter(|word| code_changes(word, by_code))
    };
    let all = words().count();
    let on = words().filter(|word| is_on(word)).count();
    // The passkey hides the code's box, and these need the code.
    let marked = |word: &str| {
        *passkey == HostPasskey::Ready && ghostship_proto::CODE_ONLY_WORDS.contains(&word)
    };
    html! {
        section.host-sec.host-allow {
            h2 #allow { (words::ALLOW_HEADING) span.host-count { (words::allow_count(on, all)) } }
            p.hint { (words::ALLOW_SHORT) }
            details.host-how {
                summary { (words::ALLOW_HOW) }
                p { (words::ALLOW_INTRO) }
                @if code_ready != Some(false) {
                    p { (words::HOST_CODE_SET_UP) }
                    (qr_commands())
                }
            }
            // Before the ticks, not after saving them (#622).
            @match code_ready {
                Some(false) if *passkey != HostPasskey::Ready => {
                    div.notice.notice-important {
                        p { strong { (words::HOST_CODE_NOT_YET) } }
                        p { (words::HOST_CODE_SET_UP) }
                        (qr_commands())
                        p { (words::HOST_CODE_WHY) (' ') a href=(ADMIN_MACHINES_CODES) { (words::HOST_CODE_LINK) } }
                    }
                }
                ready => {
                    p.hint {
                        @if ready == Some(true) { (words::HOST_CODE_READY) (' ') }
                        (words::HOST_CODE_WHY) (' ') a href=(ADMIN_MACHINES_CODES) { (words::HOST_CODE_LINK) }
                    }
                }
            }
            form method="post" action=(ADMIN_MACHINES_ALLOW) novalidate {
                (hidden_field("id", &machine.id))
                div.perm-grid {
                    @for (title, group) in ALLOW_GROUPS {
                        div.perm-group {
                            h3 { (title) }
                            @for word in group.iter().filter(|word| code_changes(word, by_code)) {
                                @let field = ["allow-", *word].concat();
                                div.perm {
                                    input type="checkbox" name="allow" value=(word) id=(field) checked[is_on(word)];
                                    label for=(field) title=(words::allow_word(word)) { (words::allow_short(word)) }
                                    @if marked(word) { small.add-needs { (words::ALLOW_CODE_ONLY) } }
                                }
                            }
                        }
                    }
                }
                @if let HostPasskey::Unknown(commands) = passkey {
                    div.passkey-unknown {
                        p { strong { (words::PASSKEY_UNKNOWN) } }
                        p { (words::PASSKEY_RUN_ONCE) }
                        @for command in commands { pre.snippet { code { (command) } } }
                    }
                }
                p.hint id="allow-code-hint" { (ui.t(Text::MachineCodeHint)) }
                div.save-bar {
                    @if *passkey == HostPasskey::Ready { (passkey_approve(ui, machine)) }
                    label.code-box for="allow-code" { (ui.t(Text::MachineCodeLabel)) }
                    input.text-input id="allow-code" type="text" name="code" inputmode="numeric" autocomplete="one-time-code" aria-describedby=(words::ALLOW_CODE_DESCRIBED);
                    p.save-bar-note id="allow-note" role="status" {
                        @if let Some((ok, text)) = said {
                            span.save-ok[*ok].save-bad[!*ok] {
                                strong { (ui.t(if *ok { Text::NoticeDone } else { Text::NoticeImportant })) }
                            }
                            (' ') (text)
                            @if !*ok && ticked.is_some() { (' ') (words::ALLOW_TICKS_KEPT) }
                        } @else if let Some(until) = unlocked {
                            (words::ALLOW_UNLOCKED) (' ') (shown_time(Some(until)))
                        }
                    }
                    (submit_button(ui, Text::MachineAllowButton))
                }
            }
            (super::machines_file::host_group(machine, by_code))
        }
    }
}

/// The command that shows the host's own code, for each way Ghostship runs.
fn qr_commands() -> Markup {
    html! {
        @for (how, command) in words::QR_COMMANDS {
            p { (how) }
            pre.snippet { code { (command) } }
        }
    }
}

/// `GET /admin/machines/codes`: the two codes, told apart (#622).
pub async fn codes(_who: AdminSession, _context: Context) -> Response {
    let ui = Ui::current();
    let main = html! {
        h1 { (words::CODES_TITLE) }
        p { (words::CODES_INTRO) }
        div.table-wrap tabindex="0" role="region" aria-label=(words::CODES_TITLE) {
            table {
                thead { tr {
                    th scope="col" { (words::CODES_COL_WHICH) }
                    th scope="col" { (words::CODES_COL_FOR) }
                    th scope="col" { (words::CODES_COL_SET_UP) }
                } }
                tbody {
                    tr {
                        th scope="row" { (words::CODES_OWN) }
                        td { (words::CODES_OWN_FOR) }
                        td { a href=(crate::web::pages::common::ACCOUNT) { (words::CODES_OWN_SET_UP) } }
                    }
                    tr {
                        th scope="row" { (words::CODES_HOST) }
                        td { (words::CODES_HOST_FOR) }
                        td { (words::CODES_HOST_SET_UP) }
                    }
                }
            }
        }
        h2 { (words::CODES_WHY) }
        p { (words::HOST_CODE_WHY) }
        h2 { (words::CODES_SET_UP) }
        p { (words::HOST_CODE_SET_UP) }
        (qr_commands())
        h2 { (words::CODES_LASTS) }
        p { (words::CODES_LASTS_BODY) }
        h2 { (words::CODES_WITHOUT) }
        p { (words::CODES_WITHOUT_UNLOCK) }
        p { (words::CODES_WITHOUT_PASSKEY) }
        p { a href=(ADMIN_MACHINES) { (words::BACK) } }
    };
    page_titled(&ui, words::CODES_TITLE, false, main)
}

/// Whether this account's passkey can approve a change on this host (#610).
#[derive(Debug, PartialEq, Eq)]
enum HostPasskey {
    /// No passkey here, or a Ghostship that can't check one: codes only.
    No,
    /// The host knows none of this account's: the command that adds one.
    Unknown(Vec<String>),
    Ready,
}

async fn host_passkey(context: &Context, machine: &str) -> HostPasskey {
    let hub = machines::Hub::new(context.state.db.clone());
    let Some(host) = hub.passkeys(machine) else {
        return HostPasskey::No;
    };
    let mine = own_keys(context).await;
    if mine.is_empty() {
        HostPasskey::No
    } else if mine.iter().any(|(_, line)| host.keys.contains(line)) {
        HostPasskey::Ready
    } else {
        HostPasskey::Unknown(
            mine.iter()
                .map(|(_, line)| words::passkey_add_command(line))
                .collect(),
        )
    }
}

/// The button, its dialog and the fields the passkey's answer goes into.
/// The script shows them and hides the code box; without it, codes work.
fn passkey_approve(ui: &Ui, machine: &Machine) -> Markup {
    let _ = ui;
    html! {
        div.passkey data-approve=(ADMIN_MACHINES_ALLOW_PASSKEY) data-nothing=(words::PASSKEY_NOTHING) hidden {
            input type="hidden" name="authenticator_data";
            input type="hidden" name="client_data";
            input type="hidden" name="signature";
            button.button type="button" data-approve-go { (words::PASSKEY_APPROVE) }
            button.button.button-secondary type="button" data-approve-code { (words::PASSKEY_USE_CODE) }
            p.notice role="status" hidden data-approve-status {}
            dialog.passkey-dialog {
                p.hint { (words::PASSKEY_ASKS) }
                h2 { (words::passkey_change_heading(&machine.name)) }
                p data-approve-allow hidden { (words::PASSKEY_ALLOW) (' ') span {} }
                p data-approve-stop hidden { (words::PASSKEY_STOP) (' ') span {} }
                div.dialog-buttons {
                    button.button type="button" data-approve-yes { (words::PASSKEY_CONTINUE) }
                    button.button.button-secondary type="button" data-approve-no { (words::PASSKEY_CANCEL) }
                }
            }
        }
        script src=(crate::web::assets::SIMPLEWEBAUTHN_SCRIPT_PATH) defer {}
        script src=(crate::web::assets::PASSKEYS_SCRIPT_PATH) defer {}
    }
}

/// The list the permissions form asks for: what was ticked, and every word
/// the form doesn't show, kept as it is (review, 2026-11-19).
async fn asked_list(
    context: &Context,
    answers: &crate::web::form::FormAnswers,
    id: &str,
) -> (Vec<String>, Vec<String>) {
    let by_code = machines::Hub::new(context.state.db.clone()).by_code(id);
    let typed: Vec<String> = answers
        .all("allow")
        .filter(|word| code_changes(word, by_code.as_deref()))
        .map(str::to_string)
        .collect();
    let mut allowed = typed.clone();
    let machine_id = id.to_string();
    let found = context
        .state
        .db
        .read(move |db| machines::get(db, &machine_id))
        .await;
    if let Ok(Some(found)) = found {
        for word in found.allowed {
            if !code_changes(&word, by_code.as_deref()) && !allowed.contains(&word) {
                allowed.push(word);
            }
        }
    }
    (typed, allowed)
}

/// `POST /admin/machines/allow/passkey`: what the browser is asked to sign
/// for the ticked list. Changes nothing.
pub async fn allow_passkey(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    if context
        .fetch_site
        .as_deref()
        .is_some_and(|site| site != "same-origin")
    {
        return axum::http::StatusCode::FORBIDDEN.into_response();
    }
    let id = answer(&answers, "id").to_string();
    let refused = owners_machine_for_co_admin(&context, who.as_admin().account_id(), &id)
        .await
        .unwrap_or(true);
    let (_, allowed) = asked_list(&context, &answers, &id).await;
    // The host refuses these too: only its own code changes them (#628).
    let asked = id.clone();
    let had = context
        .state
        .db
        .read(move |db| machines::get(db, &asked))
        .await
        .ok()
        .flatten()
        .map(|machine| machine.allowed)
        .unwrap_or_default();
    if !refused
        && ghostship_proto::CODE_ONLY_WORDS.iter().any(|word| {
            let among = |list: &[String]| list.iter().any(|one| one == word);
            among(&allowed) != among(&had)
        })
    {
        return crate::web::passkeys::plain_error(words::PASSKEY_NOT_THESE);
    }
    let hub = machines::Hub::new(context.state.db.clone());
    let host = hub.passkeys(&id).filter(|_| !refused);
    let mine = own_keys(&context).await;
    let ready = host.and_then(|host| {
        let ids: Vec<&str> = mine
            .iter()
            .filter(|(_, line)| host.keys.contains(line))
            .map(|(id, _)| id.as_str())
            .collect();
        let line = mine.iter().find(|(_, line)| host.keys.contains(line))?;
        let domain = ghostship_proto::passkey::Key::parse(&line.1)?.domain;
        Some(crate::web::passkeys::approve_options(
            &domain,
            &ghostship_proto::passkey::challenge(&id, &host.once?, &allowed),
            &ids,
        ))
    });
    ready.unwrap_or_else(|| crate::web::passkeys::plain_error(words::PASSKEY_GONE))
}

/// `to` with what the person ticked when the change was refused.
fn back_to(id: &str, token: &str, kept: Option<&[String]>, from: &str) -> Response {
    // Sent from "Update Ghostship": its answer is said above that part.
    if from == super::machines_own_update::BACK_HERE {
        return redirect(&[ADMIN_MACHINE, "?id=", id, "&answer=", token].concat());
    }
    let mut to = [ADMIN_MACHINE, "?id=", id, "&answer=", token, "&from=allow"].concat();
    if let Some(words) = kept {
        to.push_str("&ticked=");
        to.push_str(&words.join(","));
    }
    to.push_str("#allow");
    redirect(&to)
}

/// `POST /admin/machines/action`: start, stop or restart a container. The
/// machine's Ghostship decides; its answer is shown on the machine's page.
/// The request and its activity-log entry run in a task of their own, so a
/// browser that leaves early can't skip the log.
pub async fn action(who: TwoStepAdminSession, posted: Posted) -> Response {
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
    let Some(action) = ContainerAction::from_word(answer(&answers, "action")) else {
        return redirect(ADMIN_MACHINES);
    };
    if !words::container_name_ok(&container) {
        return redirect(ADMIN_MACHINES);
    }
    // Only what the machine allows (an older Ghostship is never sent an
    // action it doesn't know).
    let lookup = id.clone();
    let allows = context
        .state
        .db
        .read(move |db| machines::get(db, &lookup))
        .await
        .ok()
        .flatten()
        .is_some_and(|machine| machine.can_act(action));
    if !allows {
        let (ok, said) = words::answer(&machines::Answer::Refused(words::not_allowed(
            action.allow_word(),
        )));
        let token = machines::keep_answer(ok, said);
        return redirect(&action_back(&answers, &id, &container, &token));
    }
    // #686: an update goes on its own page, which shows how far it is.
    if action == ContainerAction::Update {
        let pick = bulk::Pick {
            machine: id.clone(),
            container: container.clone(),
            refused: None,
        };
        let back = action_back(&answers, &id, &container, "")
            .trim_end_matches("&answer=")
            .to_string();
        let hub = machines::Hub::new(context.state.db.clone());
        let db = context.state.db.clone();
        if let Some(token) = bulk::start(
            hub,
            db,
            admin.clone(),
            context.from,
            bulk::Job::Act(action),
            vec![pick],
            Some(back),
        ) {
            return redirect(&[MACHINES_BULK, "?run=", &token].concat());
        }
        // Too many runs are kept: as before, without the page.
    }
    let db = context.state.db.clone();
    let (from, machine) = (context.from, id.clone());
    let acted_on = container.clone();
    let done = tokio::spawn(async move {
        let container = acted_on;
        let hub = machines::Hub::new(db.clone());
        let came = hub.act(&machine, action, &container).await;
        let what = words::outcome_log(&words::action_log(action.word(), &container), &came);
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
    let (ok, said) = words::answer(&came);
    let token = machines::keep_answer(ok, said);
    redirect(&action_back(&answers, &id, &container, &token))
}

/// `POST /admin/machines/recheck`: ask a machine to read its containers
/// again (#520). It changes nothing on the host, so it asks for no password
/// and is not logged; on the Admin's machine it is the Admin's alone (#211).
pub async fn recheck(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let id = answer(&answers, "id").to_string();
    if owners_machine_for_co_admin(&context, who.account_id(), &id)
        .await
        .unwrap_or(true)
    {
        return redirect(&[ADMIN_MACHINES, "?notice=owner_only"].concat());
    }
    let hub = machines::Hub::new(context.state.db.clone());
    let came = hub.check_containers(&id).await;
    let (ok, said) = words::answer(&came);
    let token = machines::keep_answer(ok, said);
    redirect(&[ADMIN_MACHINE, "?id=", &id, "&answer=", &token].concat())
}

/// Where a container action's answer is shown: the container's own page
/// when it was pressed there, else the machine's settings page.
fn action_back(
    answers: &crate::web::form::FormAnswers,
    id: &str,
    container: &str,
    token: &str,
) -> String {
    if answer(answers, "back") == "container" {
        use crate::web::pages::container_page::{AFTER_ACTION, container_address};
        let page = container_address(id, container, None);
        return [page.as_str(), AFTER_ACTION, "&answer=", token].concat();
    }
    [ADMIN_MACHINE, "?id=", id, "&answer=", token].concat()
}

/// `POST /admin/machines/unit`: start, stop or restart a system service the
/// machine's host named (step 49d-2). Two-factor admins only; the machine
/// must have said it allows `unit_control` (an older Ghostship, or one whose
/// host doesn't, is never sent the request); Ghostship checks it all again.
/// Logged like a container action, and a Co-Admin's use is told to the Admin.
pub async fn unit_action(who: TwoStepAdminSession, posted: Posted) -> Response {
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
    let unit = answer(&answers, "unit").to_string();
    let Some(action) = UnitAction::from_word(answer(&answers, "action")) else {
        return redirect(ADMIN_MACHINES);
    };
    if !ghostship_proto::units::unit_allowed(&unit) {
        return redirect(ADMIN_MACHINES);
    }
    let lookup = id.clone();
    let named = unit.clone();
    let (allows, listed) = context
        .state
        .db
        .read(move |db| {
            let Some(machine) = machines::get(db, &lookup)? else {
                return Ok((false, false));
            };
            let allows = ["units", "unit_control"]
                .iter()
                .all(|word| machine.allowed.iter().any(|allowed| allowed == word));
            let listed = machines::units::list(db, &lookup)?
                .iter()
                .any(|row| row.name == named);
            Ok::<_, rusqlite::Error>((allows, listed))
        })
        .await
        .unwrap_or((false, false));
    // Only a service this machine reported (Ghostship checks again).
    if allows && !listed {
        let (ok, said) = words::answer(&machines::Answer::Refused(words::UNIT_UNKNOWN.to_string()));
        let token = machines::keep_answer(ok, said);
        return redirect(&[ADMIN_MACHINE, "?id=", &id, "&answer=", &token].concat());
    }
    if !allows {
        let (ok, said) = words::answer(&machines::Answer::Refused(words::not_allowed(
            "unit_control",
        )));
        let token = machines::keep_answer(ok, said);
        return redirect(&[ADMIN_MACHINE, "?id=", &id, "&answer=", &token].concat());
    }
    let db = context.state.db.clone();
    let (from, machine) = (context.from, id.clone());
    let done = tokio::spawn(async move {
        let hub = machines::Hub::new(db.clone());
        let came = hub.unit_act(&machine, action, &unit).await;
        let what = words::outcome_log(&words::unit_action_log(action.word(), &unit), &came);
        let changed = matches!(came, machines::Answer::Done(_));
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
                )?;
                if changed {
                    crate::auth::tell_admin(db, admin.account_id(), at, |co_admin| {
                        words::co_admin_unit(co_admin, &name, &what)
                    })?;
                }
                Ok(())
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
    let token = machines::keep_answer(ok, said);
    redirect(&[ADMIN_MACHINE, "?id=", &id, "&answer=", &token].concat())
}

/// `POST /admin/machines/allow`: changes what a machine allows, with a code
/// from its authenticator (or while it is unlocked). Ghostship checks both.
pub async fn allow(who: TwoStepAdminSession, posted: Posted) -> Response {
    // The host checks its own code, or a passkey, itself (#637). With neither
    // (changes there are still unlocked), the password is asked.
    let safe = ["code", "signature"]
        .iter()
        .any(|proof| !answer(&posted.answers, proof).trim().is_empty());
    let posted = match crate::web::confirm::confirmed_unless(posted, safe).await {
        Ok(posted) => posted,
        Err(page) => return page,
    };
    let admin = who.as_admin();
    let Posted { context, answers } = posted;
    let id = answer(&answers, "id").to_string();
    let from_part = answer(&answers, "back").to_string();
    // On the Admin's machine, the Admin's alone (#211).
    if owners_machine_for_co_admin(&context, admin.account_id(), &id)
        .await
        .unwrap_or(true)
    {
        return redirect(&[ADMIN_MACHINES, "?notice=owner_only"].concat());
    }
    let (typed, allowed) = asked_list(&context, &answers, &id).await;
    let approval =
        (!answer(&answers, "signature").is_empty()).then(|| ghostship_proto::passkey::Approval {
            authenticator_data: answer(&answers, "authenticator_data").to_string(),
            client_data: answer(&answers, "client_data").to_string(),
            signature: answer(&answers, "signature").to_string(),
        });
    // Exactly six digits (spaces aside), or none: anything else is refused
    // here rather than use up one of the machine's wrong-code tries.
    let code: String = answer(&answers, "code")
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if !code.is_empty() && !(code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit())) {
        let token = machines::keep_answer(false, words::CODE_BAD.to_string());
        return back_to(&id, &token, Some(&typed), &from_part);
    }
    let db = context.state.db.clone();
    let (from, machine) = (context.from, id.clone());
    let done = tokio::spawn(async move {
        let hub = machines::Hub::new(db.clone());
        let came = match approval {
            Some(approval) => {
                hub.set_allowed_approved(&machine, approval, allowed.clone())
                    .await
            }
            None => {
                hub.set_allowed(
                    &machine,
                    (!code.is_empty()).then_some(code.as_str()),
                    allowed.clone(),
                )
                .await
            }
        };
        let what = words::outcome_log(&words::list(&allowed), &came);
        let changed = matches!(came, machines::Answer::Done(_));
        let shown_list = words::list(&allowed);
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
                )?;
                // A Co-Admin changing what a machine allows: the Admin is told.
                if changed {
                    crate::auth::tell_admin(db, admin.account_id(), at, |co_admin| {
                        words::co_admin_allowed(co_admin, &name, &shown_list)
                    })?;
                }
                Ok(())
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
    let token = machines::keep_answer(ok, said);
    back_to(&id, &token, (!ok).then_some(typed.as_slice()), &from_part)
}

/// The machine and container a logs page is for, checked: the machine
/// exists and allows logs (checked here too, so an older Ghostship that
/// doesn't know logs is never asked), and the name is a container name.
async fn logs_target(
    context: &Context,
    account: crate::auth::AccountId,
) -> Result<(Machine, String), &'static str> {
    let id = context.query.get("id").unwrap_or("").to_string();
    let container = context.query.get("container").unwrap_or("").to_string();
    if !words::container_name_ok(&container) {
        return Err(words::NOT_FOUND);
    }
    // Logs often hold tokens: on the Admin's machine, the Admin's (#211).
    if owners_machine_for_co_admin(context, account, &id)
        .await
        .unwrap_or(true)
    {
        return Err(words::LOGS_OWNER_ONLY);
    }
    let machine = context
        .state
        .db
        .read(move |db| machines::get(db, &id))
        .await
        .ok()
        .flatten()
        .ok_or(words::NOT_FOUND)?;
    if !machine.allowed.iter().any(|word| word == "logs") {
        return Err(words::LOGS_OFF);
    }
    Ok((machine, container))
}

/// The newest line's time (the machine's clock: the next request asks for
/// lines after it).
fn newest(lines: &[ghostship_proto::LogLine]) -> i64 {
    lines.iter().map(|line| line.at_ns).max().unwrap_or(0)
}

/// `GET /admin/machines/logs?id=…&container=…`: the old logs page's
/// address, kept for bookmarks: the Logs tab of the container's page.
pub async fn logs(_who: TwoStepAdminSession, context: Context) -> Response {
    let id = context.query.get("id").unwrap_or("");
    let container = context.query.get("container").unwrap_or("");
    if !words::container_name_ok(container) {
        return redirect(ADMIN_MACHINES);
    }
    redirect(&crate::web::pages::container_page::container_address(
        &crate::web::form::percent_encode(id),
        container,
        Some("logs"),
    ))
}

/// How many older lines one scroll up loads.
const OLDER_PAGE: u32 = 200;

/// `GET /admin/machines/logs/lines?id=…&container=…&since=…`: new lines as
/// JSON, for the page's script (same-site requests only). Kept nowhere.
pub async fn log_lines(who: TwoStepAdminSession, context: Context) -> Response {
    use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
    // Only this page's own script: a request another site's page started
    // (even a sibling subdomain's) is refused.
    if context
        .fetch_site
        .as_deref()
        .is_some_and(|site| site != "same-origin")
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let since_ns: i64 = context
        .query
        .get("since")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    // Plugins' explanations first, then the built-in ones (#31); the
    // built-in ones alone if the database can't be read just now.
    let explanations = context
        .state
        .db
        .read(crate::log_help::all)
        .await
        .unwrap_or_else(|_| crate::log_help::built_in().to_vec());
    // `before=<ns>`: one page of the lines older than that (scrolling up), not new ones.
    let before_ns: Option<i64> = context
        .query
        .get("before")
        .and_then(|s| s.parse().ok())
        .filter(|at| *at > 0);
    let body = match logs_target(&context, who.account_id()).await {
        Err(why) => serde_json::json!({ "error": why }),
        Ok((machine, container)) => {
            let hub = machines::Hub::new(context.state.db.clone());
            let asked = match before_ns {
                None => hub
                    .logs(&machine.id, &container, since_ns, 200)
                    .await
                    .map(|lines| (lines, false)),
                Some(before) => hub
                    .logs_range(
                        &machine.id,
                        machines::asks::LogsAsk {
                            container: container.clone(),
                            since_ns: 0,
                            until_ns: before.saturating_sub(1),
                            contains: String::new(),
                            most: OLDER_PAGE.min(ghostship_proto::MAX_LOG_LINES),
                            regex: false,
                            bars: 0,
                            invert: false,
                            stream: ghostship_proto::logs::STREAM_BOTH,
                        },
                    )
                    .await
                    .map(|found| (found.lines, found.cut)),
            };
            match asked {
                Ok((lines, more)) => {
                    let next = newest(&lines).max(since_ns);
                    // C6 Task 8: entries as the page draws them (stack traces grouped, repeats
                    // folded within this batch, readable unless asked raw).
                    let readable = context.query.get("style") != Some("raw");
                    let fold = context.query.get("fold") != Some("0");
                    let shown: Vec<serde_json::Value> =
                        crate::web::pages::container_logs_lines::entries(&lines, fold)
                            .iter()
                            .map(|entry| {
                                let first =
                                    entry.lines.first().map(String::as_str).unwrap_or_default();
                                let help =
                                    crate::log_help::explain(&explanations, first).map(|help| {
                                        serde_json::json!({
                                            "title": help.title,
                                            "means": help.means,
                                            "try": help.to_try,
                                        })
                                    });
                                let mut json = crate::web::pages::container_logs_lines::entry_json(
                                    entry, readable,
                                );
                                json["help"] = help.unwrap_or(serde_json::Value::Null);
                                // For merging several containers' lines by time.
                                json["at"] = entry.at_ns.to_string().into();
                                json
                            })
                            .collect();
                    // As text: a number this big loses digits in JavaScript.
                    let oldest = lines.iter().map(|line| line.at_ns).min().unwrap_or(0);
                    serde_json::json!({
                        "lines": shown,
                        "since": next.to_string(),
                        "oldest": oldest.to_string(),
                        "more": more,
                    })
                }
                Err(answer) => serde_json::json!({ "error": words::answer(&answer).1 }),
            }
        }
    };
    (
        [
            (CONTENT_TYPE, "application/json"),
            (CACHE_CONTROL, "no-store"),
        ],
        body.to_string(),
    )
        .into_response()
}

/// `POST /admin/machines/expected` (step 51c): marks a host watch finding
/// the machine has now as expected. Only the Admin may for the container
/// socket or privileged mode; a Co-Admin's is told to the owner.
pub async fn expected(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let admin = who.as_admin();
    let Posted { context, answers } = posted;
    let id = answer(&answers, "id").to_string();
    let subject: String = answer(&answers, "subject").chars().take(100).collect();
    let (from, at) = (context.from, now());
    let machine = id.clone();
    let done = context
        .state
        .db
        .call(move |db| {
            let db = db.transaction()?;
            let Some(found) = machines::get(&db, &machine)? else {
                return Ok(None);
            };
            let co_admin = crate::auth::co_admin_name(&db, admin.account_id())?;
            let marked = machines::hostwatch::mark_expected(
                &db,
                &machine,
                &subject,
                admin.account_id().get(),
                co_admin.is_none(),
                at,
            )?;
            if marked.is_ok() {
                record_admin_change(
                    &db,
                    at,
                    &admin,
                    Event::SettingChanged,
                    words::LOG_SUBJECT,
                    Some((&found.name, &words::expected_log(&subject))),
                    from,
                )?;
                crate::auth::tell_admin(&db, admin.account_id(), at, |co_admin| {
                    words::co_admin_expected(co_admin, &found.name, &subject)
                })?;
            }
            db.commit()?;
            Ok(Some(marked))
        })
        .await;
    let back =
        |result: &str| redirect(&[ADMIN_MACHINE, "?id=", &id, "&expected=", result].concat());
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(None) => redirect(ADMIN_MACHINES),
        Ok(Some(Ok(_))) => back("done"),
        Ok(Some(Err(machines::hostwatch::NotExpected::NotFound))) => back("gone"),
        Ok(Some(Err(machines::hostwatch::NotExpected::AdminOnly))) => back("admin"),
    }
}

/// What a refused container socket says on the host page (#549); its words are in a file of their own.
#[cfg(test)]
#[path = "../machine_socket_tests.rs"]
mod socket_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_limits_form_shows_every_limit_and_offers_the_standard_ones_back_only_when_changed() {
        use crate::machines::limits::{Kind, Limits, Pair};
        let ui = Ui::current();
        let machine = machine_allowing(&[]);
        let standard = Limits::standard();
        let page = limits_form(&ui, &machine, &standard, None, "host").into_string();
        for kind in Kind::ALL {
            assert!(page.contains(words::limit_label(kind)));
            assert!(page.contains(&format!("name=\"{}_warning\"", kind.key())));
            assert!(page.contains(&format!("name=\"{}_critical\"", kind.key())));
        }
        assert!(page.contains(words::LIMITS_STANDARD));
        assert!(!page.contains("name=\"reset\""));
        let mut own = standard;
        own.disk = Pair {
            warning: 70.0,
            critical: 80.0,
        };
        let page = limits_form(&ui, &machine, &own, Some("saved"), "host").into_string();
        assert!(page.contains("value=\"70\"") && page.contains("value=\"80\""));
        assert!(page.contains("name=\"reset\""));
        assert!(page.contains(words::LIMITS_SAVED));
        let page = limits_form(&ui, &machine, &own, Some("refused"), "host").into_string();
        assert!(page.contains(words::LIMITS_REFUSED));
    }

    fn machine_allowing(words: &[&str]) -> Machine {
        Machine {
            id: "m1".into(),
            name: "media".into(),
            paired: true,
            hostname: "media".into(),
            version: "1".into(),
            os: "linux".into(),
            arch: "x86_64".into(),
            allowed: words.iter().map(|w| (*w).to_string()).collect(),
            made_at: 0,
            paired_at: Some(0),
            last_seen: Some(0),
            containers: Vec::new(),
            containers_at: None,
            containers_problem: None,
            containers_problem_facts: None,
            unlocked_until: None,
            watcher: false,
            reach: String::new(),
            features: Vec::new(),
        }
    }

    #[test]
    fn a_host_with_an_old_file_is_shown_the_way_to_the_new_one() {
        let mut machine = machine_allowing(&["stats"]);
        assert!(
            old_file_notice(&machine, false, true)
                .into_string()
                .is_empty()
        );
        machine.features = vec![ghostship_proto::FEATURE_OLD_FILE.to_string()];
        let shown = old_file_notice(&machine, false, true).into_string();
        assert!(
            shown.contains(words::OLD_FILE)
                && shown.contains(crate::web::pages::common::ADMIN_MACHINES_FILE)
        );
        // Without the second step, or on the Admin's host, the page is closed.
        for (locked, two_step) in [(true, true), (false, false)] {
            let shown = old_file_notice(&machine, locked, two_step).into_string();
            assert!(
                shown.contains(words::OLD_FILE)
                    && !shown.contains(crate::web::pages::common::ADMIN_MACHINES_FILE)
            );
        }
    }

    #[test]
    fn a_container_problem_is_said_and_never_an_empty_list_with_no_reason() {
        let ui = Ui::current();
        let mut machine = machine_allowing(&["containers"]);
        // Nothing wrong: nothing to say.
        let plain = containers_notice(&ui, &machine, false, true, true).into_string();
        assert!(plain.is_empty());
        // Wrong and never read: says why, and that empty is not "none".
        machine.containers_problem = Some("socket<b>".into());
        let never = containers_notice(&ui, &machine, false, true, true).into_string();
        assert!(
            never.contains(words::CONTAINERS_PROBLEM) && never.contains(words::CONTAINERS_NEVER)
        );
        assert!(never.contains("socket&lt;b&gt;"));
        // Wrong after a good read: says when the list was last right.
        machine.containers_at = Some(5);
        let old = containers_notice(&ui, &machine, false, true, true).into_string();
        assert!(old.contains(words::CONTAINERS_OLD) && !old.contains(words::CONTAINERS_NEVER));
    }

    #[test]
    fn a_known_reason_shows_its_one_fix_and_folds_the_engines_words_away() {
        let ui = Ui::current();
        let mut machine = machine_allowing(&["containers"]);
        let reason = ghostship_proto::trouble::NO_SOCKET;
        machine.containers_problem = Some(format!("{reason}(<script>x</script>)"));
        let page = containers_notice(&ui, &machine, false, true, true).into_string();
        // The fix once, the engine's words escaped and folded, and none of the generic help.
        assert_eq!(page.matches(reason).count(), 1);
        assert!(page.contains(words::CONTAINERS_PROBLEM_DETAIL));
        assert!(page.contains("&lt;script&gt;x&lt;/script&gt;") && !page.contains("<script>"));
        assert!(!page.contains(words::CONTAINERS_PROBLEM_HELP));
        // A reason with nothing after it has no fold.
        machine.containers_problem = Some(reason.to_string());
        let bare = containers_notice(&ui, &machine, false, true, true).into_string();
        assert!(bare.contains(reason) && !bare.contains("<details"));
        // "Check again" only for a Ghostship that lists it, and not on the Admin's own machine.
        assert!(!bare.contains(words::CHECK_AGAIN_BUTTON));
        machine
            .features
            .push(ghostship_proto::trouble::FEATURE_CONTAINERS_NOW.to_string());
        let with = containers_notice(&ui, &machine, false, true, true).into_string();
        assert!(with.contains(words::CHECK_AGAIN_BUTTON) && with.contains(ADMIN_MACHINES_RECHECK));
        let locked = containers_notice(&ui, &machine, true, true, true).into_string();
        assert!(!locked.contains(words::CHECK_AGAIN_BUTTON));
        // Not one of ours: shown as before, with the general help.
        machine.containers_problem = Some("boom".into());
        let other = containers_notice(&ui, &machine, false, true, true).into_string();
        assert!(other.contains("boom") && other.contains(words::CONTAINERS_PROBLEM_HELP));
    }

    fn service(name: &str, active: &str) -> machines::units::Row {
        machines::units::Row {
            name: name.into(),
            description: "media".into(),
            load: "loaded".into(),
            active: active.into(),
            sub: "x".into(),
            since: 100,
        }
    }

    #[test]
    fn system_services_show_state_and_buttons_only_with_control() {
        let ui = Ui::current();
        let rows = [
            service("jellyfin.service", "active"),
            service("caddy.service", "failed"),
        ];
        // Not allowed: only the explanation.
        let off = system_services(&ui, &machine_allowing(&["stats"]), &rows, false).into_string();
        assert!(
            off.contains(&html! { (words::SERVICES_OFF) }.into_string())
                && !off.contains("jellyfin.service")
        );
        // Read only: states, no buttons, and why.
        let read = system_services(&ui, &machine_allowing(&["units"]), &rows, false).into_string();
        assert!(read.contains("jellyfin.service") && read.contains("running"));
        assert!(read.contains("failed"));
        assert!(!read.contains(ADMIN_MACHINES_UNIT));
        assert!(read.contains("unit_control"));
        // With control: stop and restart for the running one, start for the failed one.
        let both = system_services(
            &ui,
            &machine_allowing(&["units", "unit_control"]),
            &rows,
            false,
        )
        .into_string();
        assert_eq!(both.matches(ADMIN_MACHINES_UNIT).count(), 3);
        assert!(both.contains(r#"value="stop""#) && both.contains(r#"value="start""#));
        assert!(!both.contains(r#"value="update""#));
    }
}

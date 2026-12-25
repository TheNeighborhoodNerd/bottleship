//! Changing a host from its System tab (0.0.6): the forms, and sending
//! what they ask. Each needs the host's own word, two-factor sign-in, "Confirm
//! it's you" and a new code from the host's authenticator; Ghostship checks
//! the word and the code again and decides on what the host says then.

use axum::response::Response;
use ghostship_proto::host_changes::{
    self as changes, AccountAsk, CardAsk, FormatAsk, FormatKind, SystemChange, TRIAL_SECONDS,
};
use ghostship_proto::host_sheets::{AccountSheet, DiskSheet, NetworkSheet, Person};
use maud::{Markup, html};

use crate::auth::{Event, TwoStepAdminSession, record_admin_change};
use crate::machines::{self, Machine, crypt, system_words as words};
use crate::web::form::{FormAnswers, percent_encode};
use crate::web::pages::admin_machines::owners_machine_for_co_admin;
use crate::web::pages::common::{ADMIN_MACHINES, MACHINES_SYSTEM_CHANGE, answer, redirect};
use crate::web::pages::machines_system::Part;
use crate::web::system_bits as bits;
use crate::web::ui::hidden_field;
use crate::web::{Posted, now};

/// Seconds a host needs to be on its new settings. Before that, a page that
/// can be read says nothing about them, so Keep isn't offered yet.
const SETTLING: u32 = 3;

/// Seconds the page still waits for the host once the trial is over.
const WAY_BACK: i64 = 30;

/// What can be changed on this host, and what the address asks to.
#[derive(Debug, Clone, Copy)]
pub struct Changing<'a> {
    pub machine: &'a Machine,
    pub part: Part,
    /// The host has the word, and its Ghostship knows how.
    pub allowed: bool,
    pub what: &'a str,
    pub on: &'a str,
}

impl Changing<'_> {
    /// A button that opens a form on this page.
    pub fn button(&self, what: &str, on: &str, label: &str, danger: bool) -> Markup {
        let href = [
            &self.part.address(&self.machine.id),
            "&do=",
            what,
            "&on=",
            &percent_encode(on),
            "#sys-form",
        ]
        .concat();
        html! { a.button.button-secondary.button-danger[danger] href=(href) { (label) } }
    }

    fn asks(&self, what: &str) -> bool {
        self.allowed && self.what == what
    }

    fn form(&self, title: &str, what: &str, press: &str, danger: bool, inside: &Markup) -> Markup {
        html! {
            section.card.sys-card #sys-form {
                h2 { (title) }
                form.sys-form method="post" action=(MACHINES_SYSTEM_CHANGE) autocomplete="off" {
                    (hidden_field("id", &self.machine.id))
                    (hidden_field(bits::DO, what))
                    (hidden_field(bits::ON, self.on))
                    (inside)
                    div.sys-field.sys-wide {
                        label for="sys-code" { (words::CODE) }
                        input.text-input #sys-code type="text" name="code" inputmode="numeric" required
                            pattern=(machines::words::CODE_PATTERN) maxlength="7" autocomplete="one-time-code" aria-describedby="sys-code-how";
                        p.hint #sys-code-how {
                            (words::CODE_HOW) (' ')
                            a href=(crate::web::pages::common::ADMIN_MACHINES_CODES) { (machines::words::HOST_CODE_LINK) }
                        }
                    }
                    div.sys-wide.sys-press {
                        button.button.button-danger[danger] type="submit" { (press) }
                        a.button.button-secondary href=(self.part.address(&self.machine.id)) { (words::CANCEL) }
                    }
                }
            }
        }
    }

    /// Under a list that can't be changed: what the host would need.
    pub fn how(&self, word: &str) -> Markup {
        html! { @if !self.allowed { p.hint { (words::how_to_change(word)) } } }
    }
}

fn field(id: &'static str, label: &str, input: &Markup) -> Markup {
    html! { div.sys-field { label for=(id) { (label) } (input) } }
}

/// The disks' form the address asks for, if it still can be.
pub fn disks(changing: &Changing<'_>, sheet: &DiskSheet) -> Markup {
    let on = changing.on;
    if changing.asks(bits::MOUNT) && changes::may_mount(sheet, on).is_ok() {
        let title = words::titled(words::MOUNT, on);
        let how = html! { p.sys-wide { (words::MOUNT_HOW) } };
        return changing.form(&title, bits::MOUNT, words::MOUNT, false, &how);
    }
    if changing.asks(bits::UNMOUNT) && changes::may_unmount(sheet, on).is_ok() {
        let title = words::titled(words::UNMOUNT, on);
        let how = html! { p.sys-wide { (words::UNMOUNT_HOW) } };
        return changing.form(&title, bits::UNMOUNT, words::UNMOUNT, false, &how);
    }
    let disk = sheet.disks.iter().find(|disk| disk.device == on);
    let Some(disk) = disk.filter(|_| changing.asks(bits::FORMAT)) else {
        return html! {};
    };
    if changes::may_format(sheet, on).is_err() {
        return html! {};
    }
    let size = machines::words::capacity(disk.size);
    let inside = html! {
        p.sys-wide { strong { (words::format_what(&disk.model, &size, on, &disk.serial)) } (' ') (words::FORMAT_GONE) }
        (hidden_field("size", &disk.size.to_string()))
        (hidden_field("model", &disk.model))
        (hidden_field("disk", &disk.id))
        (field("sys-kind", words::FIELD_KIND, &html! {
            select.text-input #sys-kind name="kind" { @for kind in FormatKind::ALL { option value=(kind.word()) { (kind.word()) } } }
        }))
        (field("sys-label", words::FIELD_LABEL, &html! { input.text-input #sys-label type="text" name="label" maxlength="64" spellcheck="false"; }))
        div.sys-field.sys-wide {
            label for="sys-typed" { (words::type_to_confirm(on)) }
            input.text-input #sys-typed type="text" name="typed" required maxlength="64" autocapitalize="none" spellcheck="false";
        }
    };
    let title = words::titled(words::FORMAT, on);
    html! {
        (changing.form(&title, bits::FORMAT, words::FORMAT_NOW, true, &inside))
        p.hint { (words::FORMAT_WHO) }
    }
}

/// The form for one network card.
pub fn card(changing: &Changing<'_>, sheet: &NetworkSheet) -> Markup {
    let Some(card) = sheet.cards.iter().find(|card| {
        changing.asks(bits::CARD) && card.name == changing.on && changes::may_change_card(card)
    }) else {
        return html! {};
    };
    let fixed = card.automatic == Some(false);
    let four = card
        .addresses
        .iter()
        .find(|address| address.contains('.'))
        .and_then(|address| address.split_once('/'));
    let (address, prefix) = four.unwrap_or_default();
    // Those of the router aren't set here: typing them in would fix them.
    let servers: Vec<String> = card
        .name_servers
        .iter()
        .filter(|server| fixed && !server.contains(':'))
        .cloned()
        .collect();
    let text = |id: &'static str, name: &'static str, value: &str, numeric: bool| {
        html! { input.text-input id=(id) type="text" name=(name) value=(value) maxlength="100" spellcheck="false" inputmode=[numeric.then_some("numeric")]; }
    };
    let inside = html! {
        div.sys-field.sys-wide {
            label for="sys-from" { (words::FIELD_ADDRESS_FROM) }
            select.text-input #sys-from name="from" {
                option value="fixed" selected[fixed] { (words::FROM_FIXED) }
                option value="router" selected[!fixed] { (words::FROM_ROUTER) }
            }
        }
        (field("sys-ip", words::FIELD_IP, &text("sys-ip", "address", address, false)))
        (field("sys-prefix", words::FIELD_PREFIX, &text("sys-prefix", "prefix", prefix, true)))
        (field("sys-router", words::FIELD_ROUTER, &text("sys-router", "router", &card.router, false)))
        (field("sys-servers", words::FIELD_SERVERS, &text("sys-servers", "servers", &words::together(&servers), false)))
        p.hint.sys-wide { (words::SERVERS_HOW) }
        p.sys-wide { (words::TRY_HOW) }
    };
    let title = words::titled(words::CHANGE, &card.name);
    changing.form(&title, bits::CARD, words::TRY, false, &inside)
}

fn trial_box(machine: &Machine, left: u32, waiting: bool) -> Markup {
    let press = |what: &str, label: &str, second: bool| {
        html! {
            form method="post" action=(MACHINES_SYSTEM_CHANGE) {
                (hidden_field("id", &machine.id))
                (hidden_field(bits::DO, what))
                (hidden_field(bits::TRIAL, &(now() + i64::from(left)).to_string()))
                button.button.button-secondary[second] type="submit" { (label) }
            }
        }
    };
    html! {
        div.card.sys-trial #sys-trial data-left=(left) data-waiting=(waiting) {
            span.sys-left aria-hidden="true" { (bits::left(left)) }
            div role="status" {
                @if waiting { strong { (words::TRIAL_WAITING) } p { (words::TRIAL_WAITING_HOW) } }
                @else { strong { (words::TRIAL) } p { (words::TRIAL_HOW) } }
            }
            @if !waiting { (press(bits::KEEP, words::KEEP, false)) (press(bits::UNDO, words::UNDO, true)) }
        }
        script src=(crate::web::assets::HOST_SYSTEM_SCRIPT_PATH) defer {}
    }
}

/// The settings on trial, with Keep; or why they didn't start.
pub fn trial(changing: &Changing<'_>, sheet: &NetworkSheet) -> Markup {
    html! {
        @if let Some(left) = sheet.trial.filter(|_| changing.allowed) { (trial_box(changing.machine, left, left + SETTLING > TRIAL_SECONDS)) }
        @if let Some(why) = &sheet.trial_failed { p.notice.notice-important { (words::TRIAL_FAILED) (' ') (why) } }
    }
}

/// While the host moves to its new settings it can't be read: wait for it,
/// as long as the trial runs, and a little longer for the way back.
pub fn waiting(machine: &Machine, until: Option<&str>) -> Option<Markup> {
    let left = until?.parse::<i64>().ok()?.checked_sub(now())?;
    (-WAY_BACK..=i64::from(TRIAL_SECONDS))
        .contains(&left)
        .then(|| trial_box(machine, u32::try_from(left).unwrap_or(0), true))
}

/// The buttons in a person's row.
pub fn person_buttons(changing: &Changing<'_>, sheet: &AccountSheet, person: &Person) -> Markup {
    if !changing.allowed {
        return html! {};
    }
    let name = || person.name.clone();
    let may = |change: SystemChange| changes::account_ok(sheet, &change).is_ok();
    let same = SystemChange::SaveAccount(AccountAsk {
        name: name(),
        full_name: String::new(),
        admin: person.admin,
        password_hash: None,
    });
    html! {
        @if may(same) { (changing.button(bits::SAVE, &person.name, words::CHANGE, false)) } @else { span.muted { (words::SHOWN_ONLY) } }
        @if person.locked {
            @if may(SystemChange::UnlockAccount { name: name() }) { (changing.button(bits::UNLOCK, &person.name, words::UNLOCK, false)) }
        } @else if may(SystemChange::LockAccount { name: name() }) {
            (changing.button(bits::LOCK, &person.name, words::LOCK, false))
        }
        @if may(SystemChange::RemoveAccount { name: name() }) { (changing.button(bits::REMOVE, &person.name, words::REMOVE, true)) }
    }
}

fn person_fields(person: Option<&Person>) -> Markup {
    let how = if person.is_some() {
        words::PASSWORD_LEAVE
    } else {
        words::PASSWORD_NEW
    };
    html! {
        @if person.is_none() {
            (field("sys-name", words::FIELD_ACCOUNT, &html! { input.text-input #sys-name type="text" name="name" required maxlength="32" autocapitalize="none" spellcheck="false" autocomplete="off"; }))
        }
        (field("sys-full", words::FIELD_FULL_NAME, &html! { input.text-input #sys-full type="text" name="full_name" value=(person.map_or("", |p| p.full_name.as_str())) maxlength="64" autocomplete="off"; }))
        @if person.is_some() { span {} }
        (field("sys-password", words::FIELD_PASSWORD, &html! { input.text-input #sys-password type="password" name=(bits::PASSWORD) required[person.is_none()] maxlength=(crypt::LONGEST) autocomplete="new-password" aria-describedby="sys-password-how"; }))
        (field("sys-again", words::FIELD_AGAIN, &html! { input.text-input #sys-again type="password" name=(bits::AGAIN) required[person.is_none()] maxlength=(crypt::LONGEST) autocomplete="new-password"; }))
        p.hint.sys-wide #sys-password-how { (how) }
        label.sys-wide.sys-check { input type="checkbox" name="admin" value="1" checked[person.is_some_and(|p| p.admin)]; (' ') (words::FIELD_ADMIN) }
    }
}

/// The accounts' form the address asks for.
pub fn account(changing: &Changing<'_>, sheet: &AccountSheet) -> Markup {
    if changing.asks(bits::ADD) {
        return changing.form(
            words::ADD_ACCOUNT,
            bits::ADD,
            words::ADD_ACCOUNT,
            false,
            &person_fields(None),
        );
    }
    let Some(person) = sheet
        .people
        .iter()
        .find(|person| changing.allowed && person.name == changing.on)
    else {
        return html! {};
    };
    let plain = |label: &str, what: &str, press: &str, how: &str, danger: bool| {
        let title = words::titled(label, &person.name);
        changing.form(&title, what, press, danger, &html! { p.sys-wide { (how) } })
    };
    match changing.what {
        bits::SAVE => changing.form(
            &words::titled(words::CHANGE, &person.name),
            bits::SAVE,
            words::SAVE,
            false,
            &person_fields(Some(person)),
        ),
        bits::LOCK => plain(words::LOCK, bits::LOCK, words::LOCK, words::LOCK_HOW, false),
        bits::UNLOCK => plain(
            words::UNLOCK,
            bits::UNLOCK,
            words::UNLOCK,
            words::UNLOCK_HOW,
            false,
        ),
        bits::REMOVE => plain(
            words::REMOVE,
            bits::REMOVE,
            words::REMOVE_NOW,
            words::REMOVE_HOW,
            true,
        ),
        _ => html! {},
    }
}

/// The passwords, taken out of the form before anything repeats it.
struct Typed {
    password: String,
    again: String,
}

fn take_passwords(answers: &FormAnswers) -> (Typed, FormAnswers) {
    let typed = Typed {
        password: answer(answers, bits::PASSWORD).to_string(),
        again: answer(answers, bits::AGAIN).to_string(),
    };
    let mut rest: Vec<(String, String)> = answers
        .pairs()
        .filter(|(name, _)| ![bits::PASSWORD, bits::AGAIN, bits::PASSWORD_TYPED].contains(name))
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect();
    // So a change isn't sent without its password after "Confirm it's you".
    if !typed.password.is_empty()
        || !typed.again.is_empty()
        || !answer(answers, bits::PASSWORD_TYPED).is_empty()
    {
        rest.push((bits::PASSWORD_TYPED.to_string(), "1".to_string()));
    }
    (typed, FormAnswers::from_pairs(rest))
}

/// The part of the tab a change belongs to.
fn part_of(what: &str) -> Part {
    match what {
        bits::MOUNT | bits::UNMOUNT | bits::FORMAT => Part::Disks,
        bits::CARD | bits::KEEP | bits::UNDO => Part::Network,
        _ => Part::Accounts,
    }
}

async fn password_hash(
    answers: &FormAnswers,
    typed: Typed,
) -> Result<Option<String>, &'static str> {
    if typed.password.is_empty() && typed.again.is_empty() {
        return if answer(answers, bits::PASSWORD_TYPED).is_empty() {
            Ok(None)
        } else {
            Err(words::PASSWORD_AGAIN)
        };
    }
    if typed.password != typed.again {
        return Err(words::PASSWORDS_DIFFER);
    }
    if !crypt::password_ok(&typed.password) {
        return Err(words::PASSWORD_BAD);
    }
    tokio::task::spawn_blocking(move || crypt::hash(&typed.password))
        .await
        .ok()
        .flatten()
        .map(Some)
        .ok_or(words::BAD_FORM)
}

/// The change a form asks for, or what is wrong with the form.
async fn asked(answers: &FormAnswers, typed: Typed) -> Result<SystemChange, &'static str> {
    let on = answer(answers, bits::ON).to_string();
    let text = |name: &str| answer(answers, name).trim().to_string();
    let person = |name: String, password_hash| AccountAsk {
        name,
        full_name: text("full_name"),
        admin: !text("admin").is_empty(),
        password_hash,
    };
    Ok(match answer(answers, bits::DO) {
        bits::MOUNT => SystemChange::Mount { device: on },
        bits::UNMOUNT => SystemChange::Unmount { device: on },
        bits::FORMAT => SystemChange::Format(FormatAsk {
            device: on,
            size: text("size").parse().map_err(|_| words::BAD_FORM)?,
            model: answer(answers, "model").to_string(),
            id: answer(answers, "disk").to_string(),
            kind: FormatKind::from_word(&text("kind")).ok_or(words::BAD_FORM)?,
            label: text("label"),
            typed: text("typed"),
        }),
        bits::CARD => {
            let automatic = text("from") == "router";
            let fixed = |name: &str| if automatic { String::new() } else { text(name) };
            SystemChange::Card(CardAsk {
                card: on,
                automatic,
                address: fixed("address"),
                prefix: fixed("prefix").trim_start_matches('/').parse().unwrap_or(0),
                router: fixed("router"),
                name_servers: text("servers")
                    .split([',', ' '])
                    .filter(|server| !server.is_empty())
                    .map(ToString::to_string)
                    .collect(),
            })
        }
        bits::KEEP => SystemChange::KeepCard,
        bits::UNDO => SystemChange::UndoCard,
        bits::ADD => {
            let hash = password_hash(answers, typed).await?;
            SystemChange::AddAccount(person(text("name"), hash))
        }
        bits::SAVE => {
            let hash = password_hash(answers, typed).await?;
            SystemChange::SaveAccount(person(on, hash))
        }
        bits::LOCK => SystemChange::LockAccount { name: on },
        bits::UNLOCK => SystemChange::UnlockAccount { name: on },
        bits::REMOVE => SystemChange::RemoveAccount { name: on },
        _ => return Err(words::BAD_FORM),
    })
}

/// `POST /machines/system/change`: one change to the host itself. Logged
/// whatever came of it, and a Co-Admin's is told to the Admin.
pub async fn act(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let (typed, answers) = take_passwords(&answers);
    // No password of Bottleship's: the host checks a new code of its own for
    // every change, except Keep and Go back, which only end a trial (#637).
    let what = answer(&answers, bits::DO).to_string();
    let admin = who.as_admin();
    let id = answer(&answers, "id").to_string();
    if owners_machine_for_co_admin(&context, admin.account_id(), &id)
        .await
        .unwrap_or(true)
    {
        return redirect(&[ADMIN_MACHINES, "?notice=owner_only"].concat());
    }
    let page = part_of(&what).address(&id);
    let back = |ok: bool, said: String, more: &str| {
        let token = machines::keep_answer(ok, said);
        redirect(&[page.as_str(), more, "&said=", &token].concat())
    };
    // A form with something to put right is shown again.
    let again = [
        "&do=",
        &percent_encode(&what),
        "&on=",
        &percent_encode(answer(&answers, bits::ON)),
    ]
    .concat();
    let change = match asked(&answers, typed).await {
        Ok(change) => change,
        Err(why) => return back(false, why.to_string(), &again),
    };
    let code: String = answer(&answers, "code")
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if change.needs_code() && !(code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit())) {
        return back(false, machines::words::CODE_BAD.to_string(), &again);
    }
    let trial = matches!(change, SystemChange::Card(_));
    let log = change.log();
    let (db, from, machine) = (context.state.db.clone(), context.from, id.clone());
    // Goes on, and is logged, even if the browser is gone.
    let came = tokio::spawn(async move {
        let hub = machines::Hub::new(db.clone());
        let came = hub.system_change(&machine, code, change).await;
        let what = machines::words::outcome_log(&log, &came);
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
                    machines::words::LOG_SUBJECT,
                    Some((&name, &what)),
                    from,
                )?;
                if changed {
                    crate::auth::tell_admin(db, admin.account_id(), at, |co_admin| {
                        words::co_admin_did(co_admin, &name, &what)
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
    .await
    .unwrap_or(machines::Answer::NoAnswer);
    let until = if trial && matches!(came, machines::Answer::Done(_)) {
        Some((now() + i64::from(TRIAL_SECONDS)).to_string())
    } else if what == bits::UNDO && matches!(came, machines::Answer::Done(_)) {
        Some(now().to_string())
    } else if matches!(
        came,
        machines::Answer::NotConnected | machines::Answer::NoAnswer
    ) {
        // Pressed while the host was moving: the page waits for it again.
        Some(answer(&answers, bits::TRIAL).to_string()).filter(|until| !until.is_empty())
    } else {
        None
    };
    let more = until.map(|until| ["&trial=", &percent_encode(&until)].concat());
    match &came {
        machines::Answer::Refused(why) => back(false, words::refused(why), &again),
        machines::Answer::NoAnswer => back(
            false,
            words::NO_ANSWER.to_string(),
            more.as_deref().unwrap_or(""),
        ),
        came => {
            let (ok, said) = machines::words::answer(came);
            back(ok, said, more.as_deref().unwrap_or(""))
        }
    }
}

#[cfg(test)]
#[path = "../machines_system_changes_tests.rs"]
mod tests;

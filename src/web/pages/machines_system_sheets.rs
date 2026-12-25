//! The System tab's lists of a host's disks, network settings and accounts
//! (0.0.6), drawn from what its own services said.

use ghostship_proto::host_changes::{self, may_change_card, may_format, may_mount, may_unmount};
use ghostship_proto::host_sheets::{
    AccountSheet, CardKind, CardState, DiskSheet, NetworkCard, NetworkSheet, PasswordState, Person,
    Volume,
};
use maud::{Markup, html};

use crate::machines::system_words as words;
use crate::machines::words as host_words;
use crate::web::pages::machines_system_changes::{self as changing, Changing};
use crate::web::pages::machines_tabs::{One, Tab, tab_address, verdict_chip};
use crate::web::pieces::chips::{self, State};
use crate::web::system_bits as bits;

/// The shares at which a place counts as filling up and as full.
const FILLING: f64 = 85.0;
const FULL: f64 = 95.0;

fn used(volume: &Volume) -> Markup {
    #[allow(clippy::cast_precision_loss)]
    let share = volume
        .used
        .filter(|_| volume.size > 0)
        .map(|used| used as f64 * 100.0 / volume.size as f64);
    html! {
        @if let Some(share) = share {
            (chips::bar(share, &host_words::percent(share), chips::level_of(share, FILLING, FULL)))
        }
    }
}

/// Its disks, where the space is, and disks that work as one.
pub fn disks(one: &One<'_>, sheet: &DiskSheet, changes: &Changing<'_>) -> Markup {
    let drive = |device: &str| {
        one.latest.and_then(|reading| {
            reading
                .drives
                .iter()
                .find(|drive| drive.device.trim_start_matches("/dev/") == device)
        })
    };
    if sheet.disks.is_empty() && sheet.volumes.is_empty() {
        return html! { p.empty-what { (words::NO_DISKS) } };
    }
    html! {
            section.card.sys-card {
                h2 { (words::DISKS) }
                div.table-wrap {
                    table.machine-table {
                        thead { tr {
                            @for title in [words::COL_DISK, words::COL_SIZE, words::COL_KIND, words::COL_HEALTH, words::COL_PARTS] { th scope="col" { (title) } }
                            th scope="col" { span.visually-hidden { (words::COL_ACTIONS) } }
                        } }
                        tbody {
                            @for disk in &sheet.disks {
                                @let known = drive(&disk.device);
                                tr {
                                    th scope="row" {
                                        bdi { @if disk.model.is_empty() { (disk.device) } @else { (disk.model) } }
                                        @if !disk.model.is_empty() || !disk.serial.is_empty() { br; small.muted { (words::disk_names(&disk.device, &disk.serial)) } }
                                        @if !disk.machine.is_empty() { br; small.muted { (words::used_by_machine(&disk.machine)) } }
                                    }
                                    td { (host_words::capacity(disk.size)) }
                                    td { (words::disk_kind(disk.kind)) }
                                    td { @if let Some(known) = known { (verdict_chip(one, known)) } @else { span.muted { (words::NOT_READ) } } }
                                    td { (disk.parts) }
                                    td.sys-actions {
                                        @if let Some(known) = known {
                                            a.button.button-secondary href=([tab_address(&one.machine.id, Tab::Drives).as_str(), "&drive=", &crate::web::form::percent_encode(&known.device)].concat()) { (words::OPEN_DRIVE) }
                                        }
    @if changes.allowed && may_format(sheet, &disk.device).is_ok() { (changes.button(bits::FORMAT, &disk.device, words::FORMAT, true)) }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            section.card.sys-card {
                h2 { (words::PLACES) }
                div.table-wrap {
                    table.machine-table {
                        thead { tr {
                            @for title in [words::COL_PLACE, words::COL_ON, words::COL_KIND, words::COL_SIZE, words::COL_USED, words::COL_FREE] { th scope="col" { (title) } }
                            th scope="col" { span.visually-hidden { (words::COL_ACTIONS) } }
                        } }
                        tbody {
                            @for volume in &sheet.volumes {
                                tr {
                                    th scope="row" {
                                        @if volume.mounts.is_empty() { span.muted { (words::NOT_MOUNTED) } br; }
                                        @for place in &volume.mounts { bdi { (place) } br; }
                                        @if !volume.label.is_empty() { small.muted { (volume.label) } }
                                    }
                                    td { (volume.device) }
                                    td { (words::holds(&volume.kind)) }
                                    td { (host_words::capacity(volume.size)) }
                                    td { (used(volume)) }
                                    td { @if let Some(used) = volume.used { (host_words::capacity(volume.size.saturating_sub(used))) } }
                                    td.sys-actions {
                                        @if volume.system { span.muted { (words::SYSTEMS) } }
                                        @else if changes.allowed && may_unmount(sheet, &volume.device).is_ok() { (changes.button(bits::UNMOUNT, &volume.device, words::UNMOUNT, false)) }
                                        @else if changes.allowed && may_mount(sheet, &volume.device).is_ok() { (changes.button(bits::MOUNT, &volume.device, words::MOUNT, false)) }
                                    }
                                }
                            }
                        }
                    }
                }
                p.hint { (words::USED_HOW) }
                (changes.how(host_changes::WORD_DISKS))
            }
            (changing::disks(changes, sheet))
            @if !sheet.groups.is_empty() {
                section.card.sys-card {
                    h2 { (words::GROUPS) }
                    div.table-wrap {
                        table.machine-table {
                            thead { tr {
                                @for title in [words::COL_GROUP, words::COL_KIND, words::COL_DISKS, words::COL_STATE] { th scope="col" { (title) } }
                            } }
                            tbody {
                                @for group in &sheet.groups {
                                    tr {
                                        th scope="row" { bdi { (group.name) } }
                                        td { (group.kind) }
                                        td { (words::together(&group.devices)) }
                                        td {
                                            @if group.missing > 0 { (chips::state(State::Problem, &words::missing_disks(group.missing))) }
                                            @else { (chips::state(State::Good, words::ALL_WORKING)) }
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

fn cards_table(cards: &[&NetworkCard], changes: &Changing<'_>) -> Markup {
    html! {
        div.table-wrap {
            table.machine-table {
                thead { tr {
                    @for title in [words::COL_CARD, words::COL_STATE, words::COL_ADDRESS, words::COL_ROUTER, words::COL_SERVERS] { th scope="col" { (title) } }
                    th scope="col" { span.visually-hidden { (words::COL_ACTIONS) } }
                } }
                tbody {
                    @for card in cards {
                        @let state = match card.state {
                            CardState::Connected => State::Good,
                            CardState::Connecting => State::Warning,
                            CardState::Failed => State::Problem,
                            CardState::Off => State::Stopped,
                            CardState::NotManaged => State::Unknown,
                        };
                        tr {
                            th scope="row" { bdi { (card.name) } br; small.muted { (words::card_about(card.kind, card.speed)) } }
                            td { (chips::state(state, words::card_state(card.state))) }
                            td {
                                @for address in &card.addresses { (address) br; }
                                @if let Some(automatic) = card.automatic { @if !card.addresses.is_empty() {
                                    small.muted { @if automatic { (words::AUTOMATIC) } @else { (words::FIXED) } }
                                } }
                            }
                            td { (card.router) }
                            td { @for server in &card.name_servers { (server) br; } }
                            td.sys-actions {
                                @if changes.allowed {
                                    @if may_change_card(card) { (changes.button(bits::CARD, &card.name, words::CHANGE, false)) }
                                    @else { span.muted { (words::SHOWN_ONLY) } }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Its network cards, and its names.
pub fn network(sheet: &NetworkSheet, changes: &Changing<'_>) -> Markup {
    let (made, own): (Vec<&NetworkCard>, Vec<&NetworkCard>) = sheet
        .cards
        .iter()
        .partition(|card| card.kind == CardKind::Containers);
    html! {
        (changing::trial(changes, sheet))
        section.card.sys-card {
            h2 { (words::CARDS) }
            @if own.is_empty() { p { (words::NO_CARDS) } } @else { (cards_table(&own, changes)) }
            @if !made.is_empty() {
                details { summary { (words::MADE_BY_CONTAINERS) (' ') span.choice-count { (made.len()) } } (cards_table(&made, changes)) }
            }
            (changes.how(host_changes::WORD_NETWORK))
        }
        (changing::card(changes, sheet))
        section.card.sys-card {
            h2 { (words::HOST_ITSELF) }
            dl.sys-facts {
                dt { (words::HOST_NAME) } dd { bdi { (sheet.host_name) } }
                @if !sheet.search_names.is_empty() { dt { (words::SEARCH_NAMES) } dd { (words::together(&sheet.search_names)) } }
                dt { (words::MANAGED_BY) } dd { (words::NETWORK_MANAGER) }
                @if !sheet.firewall.is_empty() { dt { (words::FIREWALL) } dd { (words::firewall(&sheet.firewall)) } }
            }
        }
    }
}

fn person_row(person: &Person, now: i64, sheet: &AccountSheet, changes: &Changing<'_>) -> Markup {
    html! {
        tr {
            th scope="row" { bdi { (person.name) } @if !person.full_name.is_empty() { br; small.muted { (person.full_name) } } }
            td { @if person.admin { (words::ADMINISTRATOR) } @else { (words::NORMAL) } }
            td { @if person.last_sign_in == 0 { (words::NEVER) } @else { (host_words::ago_words(now - person.last_sign_in)) } }
            td {
                @if person.locked { (chips::state(State::Stopped, words::LOCKED)) }
                @else if person.password == PasswordState::None { (chips::state(State::Warning, words::password(person.password))) }
                @else { (words::password(person.password)) }
            }
            td.sys-actions { (changing::person_buttons(changes, sheet, person)) }
        }
    }
}

/// The people with an account.
pub fn accounts(sheet: &AccountSheet, now: i64, changes: &Changing<'_>) -> Markup {
    html! {
        @if changes.allowed { p { (changes.button(bits::ADD, "", words::ADD_ACCOUNT, false)) } }
        section.card.sys-card {
            h2 { (words::PEOPLE) }
            @if sheet.people.is_empty() { p { (words::NO_PEOPLE) } }
            @else {
                div.table-wrap {
                    table.machine-table {
                        thead { tr {
                            @for title in [words::COL_ACCOUNT, words::COL_CAN, words::COL_LAST, words::COL_PASSWORD] { th scope="col" { (title) } }
                            th scope="col" { span.visually-hidden { (words::COL_ACTIONS) } }
                        } }
                        tbody { @for person in &sheet.people { (person_row(person, now, sheet, changes)) } }
                    }
                }
            }
            p.hint { (words::PEOPLE_NOTE) }
            (changes.how(host_changes::WORD_ACCOUNTS))
        }
        (changing::account(changes, sheet))
        @if changes.allowed {
            section.card.sys-card {
                h2 { (words::NEVER_DOES) }
                ul { @for line in words::NEVER_LIST { li { (line) } } }
            }
        }
    }
}

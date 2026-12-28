//! The Stacks tabs (containers C3, view only): one machine's stacks, and
//! every machine's grouped by the machine they run on, then the account.
//! Drawn from the stored list only: nothing is asked of a machine here.

use ghostship_proto::stacks::{
    FEATURE_STACKS, FolderRole, LOOSE_FILES, StackKind, StackPlace, StackSummary,
};
use maud::{Markup, html};

use crate::machines::Machine;
use crate::stacks::store::{StoredStacks, kind_word, role_word};
use crate::web::form::percent_encode;
use crate::web::pages::common::{
    ADMIN_STACK, ADMIN_STACK_NEW, ADMIN_TEMPLATES, CONTAINERS, MACHINES_ONE,
};
use crate::web::text::Text;
use crate::web::ui::Ui;

/// The groups a machine's stacks are shown in, in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Own,
    Other,
    Pods,
    Compose,
    Loose,
}

impl Group {
    pub const ALL: [Group; 5] = [
        Group::Own,
        Group::Other,
        Group::Pods,
        Group::Compose,
        Group::Loose,
    ];

    fn heading(self) -> Text {
        match self {
            Group::Own => Text::StacksGroupOwn,
            Group::Other => Text::StacksGroupOther,
            Group::Pods => Text::StacksGroupPods,
            Group::Compose => Text::StacksGroupCompose,
            Group::Loose => Text::StacksGroupLoose,
        }
    }
}

/// Which group a stack is shown in.
pub fn group_of(stack: &StackSummary) -> Group {
    let place = &stack.place;
    if place.role.writable() {
        Group::Own
    } else if place.kind == StackKind::Compose {
        Group::Compose
    } else if place.name == LOOSE_FILES {
        Group::Loose
    } else if place.role == FolderRole::Quadlets
        && stack.files.iter().any(|file| file.kind == "pod")
    {
        Group::Pods
    } else {
        Group::Other
    }
}

/// The address of one stack's page.
pub fn stack_address(machine: &str, place: &StackPlace) -> String {
    [
        ADMIN_STACK,
        "?machine=",
        &percent_encode(machine),
        "&kind=",
        kind_word(place.kind),
        "&role=",
        role_word(place.role),
        "&folder=",
        &place.folder.to_string(),
        "&name=",
        &percent_encode(&place.name),
    ]
    .concat()
}

fn allows(machine: &Machine, word: &str) -> bool {
    machine.allowed.iter().any(|given| given == word)
}

/// Whether the machine's Stacks tab is shown: it allows `containers` and
/// its Ghostship lists `stacks`.
pub fn shown(machine: &Machine) -> bool {
    allows(machine, "containers") && lists_stacks(machine)
}

fn lists_stacks(machine: &Machine) -> bool {
    machine.features.iter().any(|word| word == FEATURE_STACKS)
}

/// "{up} of {all} running" from the stack's units; its containers' count
/// when it has no units (compose).
fn running(ui: &Ui, stack: &StackSummary) -> String {
    if stack.units.is_empty() {
        return stack.containers.len().to_string();
    }
    let up = stack
        .units
        .iter()
        .filter(|unit| unit.active == "active")
        .count();
    ui.t(Text::StacksRunning {
        up,
        all: stack.units.len(),
    })
    .to_string()
}

fn shown_name(ui: &Ui, place: &StackPlace) -> String {
    if place.name == LOOSE_FILES {
        ui.t(Text::StacksGroupLoose).to_string()
    } else {
        place.name.clone()
    }
}

fn kind_text(kind: StackKind) -> Text {
    match kind {
        StackKind::Quadlet => Text::StackKindQuadlet,
        StackKind::Compose => Text::StackKindCompose,
    }
}

/// One group's table. `machine_column`: the all-machines tab names the
/// machine on each row.
fn table(ui: &Ui, rows: &[(&Machine, &StackSummary)], machine_column: bool) -> Markup {
    html! {
        div.table-scroll.ct-scroll {
            table.container-table.stack-list.ct-list {
                thead {
                    tr {
                        th scope="col" { (ui.t(Text::StacksColName)) }
                        @if machine_column { th scope="col" { (ui.t(Text::StacksColMachine)) } }
                        th scope="col" { (ui.t(Text::StacksColKind)) }
                        th scope="col" { (crate::machines::words::ALL_TAB_CONTAINERS) }
                        th scope="col" { (ui.t(Text::StacksColServices)) }
                        th scope="col" { (ui.t(Text::StacksColWarnings)) }
                        td {}
                    }
                }
                tbody {
                    @for (machine, stack) in rows {
                        tr {
                            th scope="row" {
                                a href=(stack_address(&machine.id, &stack.place)) { (shown_name(ui, &stack.place)) }
                            }
                            @if machine_column { td { (machine.name) } }
                            td { (ui.t(kind_text(stack.place.kind))) }
                            td.cell-number { (stack.containers.len()) }
                            td.cell-number { (running(ui, stack)) }
                            td {
                                @if stack.warnings.is_empty() {
                                    span.muted { "-" }
                                } @else {
                                    span.stack-warning { (ui.t(Text::StacksWarnings { count: stack.warnings.len() })) }
                                }
                            }
                            td {
                                a href=(stack_address(&machine.id, &stack.place)) {
                                    (ui.t(Text::StackOpen))
                                    span.visually-hidden { (crate::machines::words::SPACE) (shown_name(ui, &stack.place)) }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// `nested`: under a machine's own heading (the all-machines tab).
fn groups(ui: &Ui, machine: &Machine, stacks: &[StackSummary], nested: bool) -> Markup {
    html! {
        @for group in Group::ALL {
            @let rows: Vec<(&Machine, &StackSummary)> = stacks
                .iter()
                .filter(|stack| group_of(stack) == group)
                .map(|stack| (machine, stack))
                .collect();
            @if !rows.is_empty() {
                section.stack-group {
                    @if nested {
                        h4 { (ui.t(group.heading())) }
                    } @else {
                        h2 { (ui.t(group.heading())) }
                    }
                    (table(ui, &rows, false))
                }
            }
        }
    }
}

/// The other Ghostships on the same machine (other accounts), linked.
fn other_users(
    ui: &Ui,
    machine: &Machine,
    others: &[(String, String, ghostship_proto::stacks::Seat)],
) -> Markup {
    let others: Vec<_> = others.iter().filter(|(id, ..)| *id != machine.id).collect();
    html! {
        @if !others.is_empty() {
            p.stack-others {
                (ui.t(Text::StacksOtherUsers)) (crate::machines::words::SPACE)
                @for (index, (id, name, seat)) in others.iter().enumerate() {
                    @if index > 0 { (crate::machines::words::COMMA) }
                    a href=([MACHINES_ONE, "?id=", &percent_encode(id), "&tab=stacks"].concat()) {
                        (crate::machines::words::named_with(&seat.account, name))
                    }
                    @if seat.rootless { (crate::machines::words::SPACE) span.muted { (ui.t(Text::StacksRootless)) } }
                }
            }
        }
    }
}

/// One machine's Stacks tab. `others`: every machine on the same host
/// (this one included; it is left out here).
pub fn stacks_tab(
    ui: &Ui,
    machine: &Machine,
    stored: Option<&StoredStacks>,
    others: &[(String, String, ghostship_proto::stacks::Seat)],
) -> Markup {
    if !allows(machine, "containers") {
        return crate::web::pages::machines_tabs::empty(
            &crate::web::pages::machines_tabs::Missing::NotAllowed("containers"),
        );
    }
    if !lists_stacks(machine) {
        return crate::web::pages::machines_tabs::empty(
            &crate::web::pages::machines_tabs::Missing::OldGhostship,
        );
    }
    // Writing needs stack_powers too (0.0.4): it is root on the machine.
    let writes = ghostship_proto::stacks::powers::writes_stacks(&machine.allowed);
    html! {
        (other_users(ui, machine, others))
        @if !writes {
            p.notice role="note" { (ui.t(Text::StacksWriteOff)) }
        } @else {
            p.notice role="note" { (crate::stacks::words::WRITE_IS_ROOT) }
        }
        @match stored {
            None => p.muted { (ui.t(Text::StacksNotYet)) },
            Some(stored) => {
                @if stored.selinux.is_none() && stored.engine == ghostship_proto::stacks::Engine::Podman {
                    p.muted { (ui.t(Text::StacksSelinuxUnknown)) }
                }
                @if writes {
                    (make_buttons(ui, machine))
                }
                @if stored.stacks.is_empty() {
                    p { (ui.t(Text::StacksNone)) }
                    (crate::web::ui::import_link(crate::imports::words::LINK_STACKS, &[crate::web::pages::common::ADMIN_IMPORT, "?from=portainer"].concat()))
                } @else {
                    (groups(ui, machine, &stored.stacks, false))
                }
            }
        }
    }
}

/// "New stack" and "Add app" for a host that lets stacks be written.
fn make_buttons(ui: &Ui, machine: &Machine) -> Markup {
    let host = percent_encode(&machine.id);
    html! {
        p.stack-buttons {
            a.button href=([ADMIN_STACK_NEW, "?machine=", &host].concat()) { (ui.t(Text::StackNew)) }
            a.button.button-secondary href=([ADMIN_TEMPLATES, "?machine=", &host].concat()) { (crate::stacks::words::ADD_APP) }
        }
    }
}

/// Whether a stack matches the search (its name, a file's name, a
/// container's name, or its machine's name; case ignored).
pub fn matches(search: &str, machine: &Machine, stack: &StackSummary) -> bool {
    let wanted = search.trim().to_lowercase();
    if wanted.is_empty() {
        return true;
    }
    let has = |text: &str| text.to_lowercase().contains(&wanted);
    has(&stack.place.name)
        || has(&machine.name)
        || stack.files.iter().any(|file| has(&file.name))
        || stack.containers.iter().any(|name| has(name))
}

/// One row of the all-machines tab: a machine, its seat and its stacks.
pub struct Row {
    pub machine: Machine,
    pub seat: Option<ghostship_proto::stacks::Seat>,
    pub stored: Option<StoredStacks>,
}

/// The all-machines Stacks tab: grouped by the machine they run on (the
/// seat's host), then the account; machines without a seat on their own.
/// `host` is the one host the view is narrowed to, which a search keeps.
pub fn all_stacks(ui: &Ui, rows: &[Row], search: &str, host: Option<&str>) -> Markup {
    // Before the loop below, which has a `host` of its own.
    let narrowed = host;
    let mut rows: Vec<&Row> = rows.iter().filter(|row| shown(&row.machine)).collect();
    rows.sort_by(|a, b| {
        let host = |row: &Row| {
            row.seat
                .as_ref()
                .map(|seat| (seat.host.clone(), seat.account.clone()))
        };
        (host(a).is_none(), host(a), a.machine.name.to_lowercase()).cmp(&(
            host(b).is_none(),
            host(b),
            b.machine.name.to_lowercase(),
        ))
    });
    // Each machine with the stacks that match, grouped by host.
    #[allow(clippy::type_complexity)]
    let mut hosts: Vec<(Option<String>, Vec<(&Row, Vec<StackSummary>)>)> = Vec::new();
    for row in rows {
        let host = row.seat.as_ref().map(|seat| seat.host.clone());
        let stacks: Vec<StackSummary> = row
            .stored
            .as_ref()
            .map(|stored| {
                stored
                    .stacks
                    .iter()
                    .filter(|stack| matches(search, &row.machine, stack))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        match hosts.last_mut() {
            Some((last, members)) if *last == host => members.push((row, stacks)),
            _ => hosts.push((host, vec![(row, stacks)])),
        }
    }
    let any = hosts
        .iter()
        .any(|(_, members)| members.iter().any(|(_, stacks)| !stacks.is_empty()));
    // A host that lets stacks be written has its buttons here, also with
    // none yet; a search lists only what it found.
    let makes = |row: &Row| {
        row.stored.is_some() && ghostship_proto::stacks::powers::writes_stacks(&row.machine.allowed)
    };
    let searching = !search.trim().is_empty();
    let listed =
        |row: &Row, stacks: &[StackSummary]| !stacks.is_empty() || (!searching && makes(row));
    let shows_hosts = hosts
        .iter()
        .any(|(_, members)| members.iter().any(|(row, stacks)| listed(row, stacks)));
    let body = html! {
        @for (host, members) in &hosts {
            @if members.iter().any(|(row, stacks)| listed(row, stacks)) { section.stack-host.ct-box {
                h2 {
                    @match host {
                        Some(_) => {
                            @let names: Vec<&str> = members.iter().map(|(row, _)| row.machine.name.as_str()).collect();
                            (names.join(crate::machines::words::DOT))
                        }
                        None => (ui.t(Text::StacksAlone)),
                    }
                }
                @for (row, stacks) in members {
                    @if listed(row, stacks) {
                        h3 {
                            a href=([MACHINES_ONE, "?id=", &percent_encode(&row.machine.id), "&tab=stacks"].concat()) { (row.machine.name) }
                            @if let Some(seat) = &row.seat {
                                (crate::machines::words::SPACE) span.muted { (seat.account) @if seat.rootless { (crate::machines::words::DOT) (ui.t(Text::StacksRootless)) } }
                            }
                        }
                        @if makes(row) {
                            (make_buttons(ui, &row.machine))
                        }
                        (groups(ui, &row.machine, stacks, true))
                    }
                }
            } }
        }
    };
    html! {
        form.table-bar method="get" action=(CONTAINERS) role="search" {
            input type="hidden" name="part" value="stacks";
            @if let Some(id) = narrowed { input type="hidden" name="host" value=(id); }
            label for="stacks-q" { (ui.t(Text::StacksSearchLabel)) }
            input.text-input #stacks-q type="search" name="q" value=(search) maxlength="60" autocomplete="off";
            button.button type="submit" { (ui.t(Text::StacksSearchButton)) }
        }
        @if !any && !searching {
            p { (ui.t(if narrowed.is_some() { Text::StacksNone } else { Text::StacksNoneAnyHost })) }
            (crate::web::ui::import_link(crate::imports::words::LINK_STACKS, &[crate::web::pages::common::ADMIN_IMPORT, "?from=portainer"].concat()))
        }
        @if shows_hosts {
            (body)
        } @else if searching {
            p { (ui.t(Text::StacksNoneFound)) }
        }
    }
}

#[cfg(test)]
#[path = "../machines_stacks_tests.rs"]
mod tests;

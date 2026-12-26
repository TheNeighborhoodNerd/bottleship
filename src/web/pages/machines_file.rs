//! `/admin/machines/file` (#624): Ghostship's whole file for a host, with
//! what was ticked under "Set on the host only". It only shows text: the
//! host's owner puts the file in place. The page that adds a host shows the
//! same steps.

use axum::response::Response;
use ghostship_proto::own_file::OwnFile;
use ghostship_proto::self_update::WORD_UPDATE_GHOSTSHIP;
use maud::{Markup, html};

use super::admin_machines::{address_ok, code_changes, own_address, owners_machine_for_co_admin};
use crate::auth::TwoStepAdminSession;
use crate::machines::host_file::{self, Kind, Wanted};
use crate::machines::{self, Machine, words};
use crate::web::Context;
use crate::web::pages::common::{
    ADMIN_MACHINE, ADMIN_MACHINES, ADMIN_MACHINES_FILE, problem_for, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{
    InputKind, Problem, TextField, Ui, hidden_field, page_titled, submit_button, text_field,
};

/// The permissions only the host can give, on the host's page: ticked as
/// they are now, and a button that shows the file. A form of its own, so the
/// permissions form above never sends them.
pub(super) fn host_group(machine: &Machine, by_code: Option<&[String]>) -> Markup {
    let words: Vec<&str> = file_words(machine, by_code).collect();
    let looks = words
        .iter()
        .any(|word| ghostship_proto::CODE_ONLY_WORDS.contains(word));
    html! {
        form.host-only method="get" action=(ADMIN_MACHINES_FILE) {
            h3 { (words::ALLOW_GROUP_HOST) }
            p.hint { (words::ALLOW_HOST_WHY) }
            @if looks { p.hint { (words::ALLOW_HOST_LOOKS) } }
            (hidden_field("id", &machine.id))
            div.perm-grid {
                @for word in words {
                    @let field = ["host-", word].concat();
                    div.perm {
                        input type="checkbox" name="word" value=(word) id=(field) checked[machine.allowed.iter().any(|allowed| allowed == word)];
                        label for=(field) title=(words::allow_word(word)) { (words::allow_short(word)) }
                        @if let Some(needs) = words::allow_needs(word) { small.add-needs { (needs) } }
                    }
                }
            }
            button.button.button-secondary type="submit" { (words::ALLOW_HOST_SHOW) }
        }
    }
}

/// The words only this host's file changes: the powerful ones, and what its
/// code can't turn on there yet ([`machines::Hub::by_code`], #628).
/// Updating Ghostship itself is left out for one that doesn't know the word:
/// it wouldn't start with it.
fn file_words(machine: &Machine, by_code: Option<&[String]>) -> impl Iterator<Item = &'static str> {
    let knows = machines::own_update_run::has_it(machine);
    ghostship_proto::CODE_ONLY_WORDS
        .into_iter()
        .filter(move |word| knows || *word != WORD_UPDATE_GHOSTSHIP)
        .filter(move |word| !code_changes(word, by_code))
        .chain(words::powerful())
}

/// The page with the file for what the host allows now (#623).
pub(super) fn link(machine: &Machine) -> String {
    let mut link = [ADMIN_MACHINES_FILE, "?id=", machine.id.as_str()].concat();
    for word in file_words(machine, None) {
        if machine.allowed.iter().any(|allowed| allowed == word) {
            link.push_str("&word=");
            link.push_str(word);
        }
    }
    link
}

/// `GET /admin/machines/file?id=…&word=…`.
pub async fn show(who: TwoStepAdminSession, context: Context) -> Response {
    let id = context.query.get("id").unwrap_or("").to_string();
    // What the Admin's machine allows is the Admin's alone (#211).
    if owners_machine_for_co_admin(&context, who.as_admin().account_id(), &id)
        .await
        .unwrap_or(true)
    {
        return redirect(&[ADMIN_MACHINES, "?notice=owner_only"].concat());
    }
    let asked = id.clone();
    let machine = match context
        .state
        .db
        .read(move |db| machines::get(db, &asked))
        .await
    {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok(None) => return redirect(ADMIN_MACHINES),
        Ok(Some(machine)) => machine,
    };
    let by_code = machines::Hub::new(context.state.db.clone()).by_code(&id);
    let host_words: Vec<&str> = file_words(&machine, by_code.as_deref()).collect();
    let host_only = |word: &str| host_words.contains(&word);
    // The rest stays as the host has it: its code changes those.
    let ticked: Vec<&str> = context
        .query
        .all("word")
        .filter(|word| host_only(word))
        .chain(
            machine
                .allowed
                .iter()
                .map(String::as_str)
                .filter(|word| !host_only(word)),
        )
        .collect();
    let (allow, added) = host_file::words_asked(&ticked);
    let typed = |name: &str| context.query.get(name).map(|text| text.trim().to_string());
    let mut problems = Vec::new();

    let address = typed("address").map(|text| text.trim_end_matches('/').to_string());
    let address_shown = address.unwrap_or_else(|| own_address(&context));
    let address = if address_ok(&address_shown) {
        address_shown.clone()
    } else {
        problems.push(Problem {
            field: "address",
            text: Text::MachineAddressBad,
        });
        String::new()
    };
    let subnet_shown = typed("subnet").unwrap_or_else(|| host_file::subnet_guess(&address));
    let subnet = host_file::subnets_ok(&subnet_shown).unwrap_or_default();
    if host_file::needs_subnet(&allow) && subnet.is_empty() && !subnet_shown.is_empty() {
        problems.push(Problem {
            field: "subnet",
            text: Text::MachineSubnetBad,
        });
    }
    let units_shown = typed("units").unwrap_or_default();
    let units = host_file::units_ok(&units_shown).unwrap_or_else(|| {
        problems.push(Problem {
            field: "units",
            text: Text::MachineUnitsBad,
        });
        Vec::new()
    });

    // The passkeys this host already takes, and no other: adding one is a
    // choice.
    let keys = host_file::held_keys(
        machines::Hub::new(context.state.db.clone())
            .passkeys(&id)
            .as_ref(),
    );
    let keys_unknown = keys.is_none();

    let asked = id.clone();
    let reading = context
        .state
        .db
        .read(move |db| machines::latest(db, &asked))
        .await;
    let disks: Vec<String> = match reading {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok(None) => Vec::new(),
        Ok(Some(reading)) => reading.disks.into_iter().map(|disk| disk.name).collect(),
    };

    // #685: what the host was started with, so the new file keeps it.
    let own = machines::Hub::new(context.state.db.clone())
        .own_file(&machine)
        .await;

    let to_copy = host_file::disks_with_a_line(&disks);
    let wanted = Wanted {
        disks: host_file::disks_known(&disks),
        address,
        code: String::new(),
        keys: keys.unwrap_or_default(),
        before: machine.allowed.clone(),
        allow,
        subnet,
        units,
        own,
    };
    let ui = Ui::current();
    let field = |name, label, hint, value: &str| {
        text_field(
            &ui,
            &TextField {
                name,
                label,
                hint: Some(hint),
                value,
                problem: problem_for(&problems, name),
                autocomplete: "off",
                input: InputKind::Text,
            },
        )
    };
    let chosen: Vec<&str> = wanted
        .allow
        .iter()
        .map(String::as_str)
        .filter(|word| host_only(word))
        .collect();
    let main = html! {
        h1 { (words::file_heading(&machine.name)) }
        p { (words::FILE_INTRO) }
        @if wanted.own.as_ref().is_none_or(|own| own.lines.is_empty()) {
            p { (words::FILE_OWN_LINES) }
        }
        (kept(wanted.own.as_ref()))
        @if !to_copy.is_empty() && wanted.allow.iter().any(|word| word == "disks") {
            p.notice.notice-important { (words::file_disks_to_copy(&to_copy)) }
        }
        @if chosen.is_empty() {
            p { (words::FILE_ALLOWS_NONE) }
        } @else {
            p { (words::FILE_ALLOWS) (' ') (words::allow_names(&chosen)) }
        }
        p { strong { (words::FILE_ADDRESS) } }
        @if keys_unknown { p { strong { (words::FILE_KEYS_UNKNOWN) } } }
        form method="get" action=(ADMIN_MACHINES_FILE) novalidate {
            (hidden_field("id", &id))
            @for word in context.query.all("word").filter(|word| host_only(word)) {
                (hidden_field("word", word))
            }
            (field("address", Text::MachineAddressLabel, Text::MachineAddressHint, &address_shown))
            @if host_file::needs_subnet(&wanted.allow) {
                (field("subnet", Text::MachineSubnetLabel, Text::MachineSubnetHint, &subnet_shown))
            }
            @if host_file::needs_units(&wanted.allow) {
                (field("units", Text::MachineUnitsLabel, Text::MachineUnitsHint, &units_shown))
            }
            (submit_button(&ui, Text::MachineFileUpdate))
        }
        // No file with a wrong address in it: it would cut the host off.
        @if !wanted.address.is_empty() {
            (before_you_start(&wanted, &added))
            h2 { (words::HOW_LEGEND) }
            p { (words::HOW_NOT_SURE) }
            pre.snippet { code {
                (words::HOW_NOT_SURE_ROOT) "\n" (words::HOW_NOT_SURE_USER) "\n"
                (words::HOW_NOT_SURE_DOCKER)
            } }
            (ways(&wanted))
            (socket_note())
        }
        p { a href=([ADMIN_MACHINE, "?id=", id.as_str(), "#allow"].concat()) { (words::FILE_BACK) } }
    };
    page_titled(&ui, words::FILE_TITLE, !problems.is_empty(), main)
}

/// What the new file keeps of the host's own, what it can't, and how to keep
/// a copy (#685).
fn kept(own: Option<&OwnFile>) -> Markup {
    html! {
        @match own {
            None => p.notice.notice-important { (words::FILE_NOT_READ) },
            Some(own) => {
                @match (host_file::data_source(own), &own.data) {
                    (Some(folder), _) if folder.starts_with('/') => p.notice.notice-important { (words::file_keeps_folder(folder)) },
                    (Some(volume), _) => p { (words::file_keeps_data(volume)) },
                    (None, Some(odd)) => p.notice.notice-important { (words::file_data_odd(odd)) },
                    (None, None) => p.notice.notice-important { (words::FILE_DATA_UNKNOWN) },
                }
                @if host_file::auto_update(own).is_some() { p { (words::FILE_KEEPS_UPDATE) } }
                @if own.lines.is_empty() { p { (words::FILE_NO_LINES) } }
            },
        }
        p { (words::FILE_COPY_FIRST) }
        pre.snippet { code { (words::FILE_COPY_ROOT) "\n" (words::FILE_COPY_OWN) "\n" (words::FILE_COPY_DOCKER) } }
    }
}

/// The settings of the host's own file that this one leaves out (#685).
fn left_out_of(own: Option<&OwnFile>, file: &str) -> Markup {
    let lines = own
        .filter(|own| !own.lines.is_empty())
        .map(|own| host_file::yours_left_out(own, file))
        .unwrap_or_default();
    let compare = own
        .map(|own| host_file::yours_to_compare(own, file))
        .unwrap_or_default();
    html! {
        @if !compare.is_empty() {
            p.hint { (words::file_compare(&compare)) }
        }
        @if !lines.is_empty() {
            div.notice.notice-important {
                p { (words::FILE_YOURS) }
                pre.snippet { code { @for line in &lines { (line) "\n" } } }
                @if lines.iter().any(|line| line.contains('…')) {
                    p.hint { (words::FILE_VALUES_UNSEEN) }
                }
            }
        }
    }
}

/// What was added to the ticks, and what the host must have before the file
/// starts.
pub(super) fn before_you_start(wanted: &Wanted, added: &[&'static str]) -> Markup {
    let first = host_file::first(wanted);
    html! {
        @if !added.is_empty() {
            p { (words::FILE_ADDED) (' ') (words::allow_names(added)) }
        }
        @if !first.is_empty() {
            h2 { (words::FILE_FIRST) }
            ul { @for line in first { li { (line) } } }
        }
    }
}

/// What the container socket means, and which lines a host that only gives
/// readings can do without.
pub(super) fn socket_note() -> Markup {
    html! {
        p { (words::CODE_SOCKET_NOTE) }
        p { (words::READINGS_ONLY) }
        // In a div: straight under main, a list's items share a row.
        div {
            ul {
                li { (words::READINGS_ONLY_ROOT) }
                li { (words::READINGS_ONLY_OWN) }
                li { (words::READINGS_ONLY_DOCKER) }
            }
        }
        p { (words::READINGS_ONLY_LATER) }
    }
}

/// The three ways to run Ghostship, one open at a time (#520), each with the
/// finished file and only the steps it needs.
pub(super) fn ways(wanted: &Wanted) -> Markup {
    let new = !wanted.code.is_empty();
    let root = host_file::steps(Kind::RootPodman, wanted);
    let own = host_file::steps(Kind::OwnPodman, wanted);
    let docker = host_file::steps(Kind::Docker, wanted);
    let block = |text: &str| html! { pre.snippet { code { (text) } } };
    let apparmor = |file: &str| {
        html! {
            @if file.contains("apparmor=unconfined") { p.hint { (words::APPARMOR_DEFAULT) } }
        }
    };
    let disks = |kind: Kind| {
        html! {
            @if wanted.allow.iter().any(|word| word == "disks") {
                p {
                    (if !wanted.disks.is_empty() { words::FILE_DISKS_IN }
                        else if kind == Kind::Docker { words::CODE_DOCKER_DISKS }
                        else { words::CODE_PODMAN_DISKS })
                }
                (block(if kind == Kind::Docker { words::DOCKER_DISK_LINE } else { words::PODMAN_DISK_LINE }))
                @if kind == Kind::OwnPodman { p.hint { (words::DISK_INSIDE_DISK) } }
            }
        }
    };
    html! {
        p { (words::LOOKS_IN_FILE) }
        // In a div: straight under main, a list's items share a row.
        div {
            ul {
                li { (words::LOOKS_LOGS) }
                li { (words::LOOKS_SURICATA) }
                li { (words::LOOKS_BUS) }
            }
        }
        details name="how" {
            summary { (words::HOW_ROOTFUL) }
            @if !root.prepare.is_empty() {
                p { (words::FILE_PREPARE_ROOT) }
                (block(&root.prepare))
            }
            p { (if new { words::CODE_ROOTFUL_FILE } else { words::FILE_ROOT_PUT }) }
            (left_out_of(wanted.own.as_ref(), &root.file))
            (block(&root.file))
            (apparmor(&root.file))
            (disks(Kind::RootPodman))
            p { (if new { words::CODE_ROOTFUL_START } else { words::FILE_START_ROOT }) }
            (block(&root.start))
            @if new {
                p { (words::CODE_SOCKET_CHECK) }
                (block(words::ROOTFUL_STATUS_COMMAND))
            } @else {
                p { (words::FILE_CHECK) }
                (block(words::ROOTFUL_STATUS_COMMAND))
                (block(words::FILE_LOG_ROOT))
            }
        }
        details name="how" {
            summary { (words::HOW_ROOTLESS) }
            @if !own.left_out.is_empty() {
                p { (words::FILE_LEFT_OUT) (' ') (words::allow_names(&own.left_out)) }
            }
            @if new {
                p { (words::CODE_PODMAN_SOCKET) }
                (block(words::PODMAN_SOCKET_COMMAND))
                p { (words::CODE_PODMAN_BUS) }
            }
            @if !own.prepare.is_empty() {
                p { (words::FILE_PREPARE_OWN) }
                (block(&own.prepare))
            }
            p { (if new { words::CODE_PODMAN_FILE } else { words::FILE_OWN_PUT }) }
            (left_out_of(wanted.own.as_ref(), &own.file))
            (block(&own.file))
            (apparmor(&own.file))
            @if !own.disks_left_out.is_empty() {
                p { (words::disks_left_out(&own.disks_left_out)) }
            }
            (disks(Kind::OwnPodman))
            @if new { p { (words::CODE_PODMAN_SAME_MACHINE) } }
            p { (if new { words::CODE_PODMAN_START } else { words::FILE_START_OWN }) }
            (block(&own.start))
            @if new {
                p { (words::CODE_PODMAN_LINGER) }
                p { (words::CODE_PAIR) }
                (block(&words::podman_pair_command(&wanted.code)))
                p { (words::CODE_SOCKET_CHECK) }
                (block(words::PODMAN_STATUS_COMMAND))
            } @else {
                p { (words::FILE_CHECK) }
                (block(words::PODMAN_STATUS_COMMAND))
                (block(words::FILE_LOG_OWN))
            }
        }
        details name="how" {
            summary { (words::CODE_DOCKER) }
            @if !docker.prepare.is_empty() {
                p { (words::FILE_PREPARE_ROOT) }
                (block(&docker.prepare))
            }
            @if !new {
                p { (words::FILE_DOCKER_LINES) }
                (block(words::FILE_DOCKER_LINES_COMMAND))
                p { (words::FILE_DOCKER_PUT) }
            }
            (block(&docker.file))
            (apparmor(&docker.file))
            (disks(Kind::Docker))
            @if new {
                p { (words::CODE_PAIR) }
                (block(&words::pair_command(&wanted.code)))
                p { (words::CODE_SOCKET_CHECK) }
                (block(words::DOCKER_STATUS_COMMAND))
            } @else {
                p.hint { (words::FILE_DOCKER_COMPOSE) }
                p { (words::FILE_CHECK) }
                (block(words::DOCKER_STATUS_COMMAND))
                (block(words::FILE_LOG_DOCKER))
            }
        }
    }
}

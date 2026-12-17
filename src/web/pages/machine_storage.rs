//! `GET /machines/storage?id=…&part=images|volumes|networks`: one machine's
//! images, volumes and networks with disk use, and safe removal
//! (containers spec 3.4). Ghostship decides what may go (`kept_reason`);
//! Bottleship only asks and shows why something stays.
//!
//! Desktop first: one full-width table per part with its own search and
//! Unused filter, the totals as one short row of meters above it, and the
//! removal buttons in the table's head row (Portainer's one-line panel
//! head, studied at 1440 and 1920).

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{Event, TwoStepAdminSession, record_admin_change};
use crate::machines::asks::Storage;
use crate::machines::{self, Machine, words};
use crate::web::confirm::Confirmed;
use crate::web::pages::common::{
    ADMIN_MACHINES_PRUNE, MACHINES_STORAGE, answer, redirect, server_error,
};
use crate::web::pages::machines_shared::{TableBar, shown_time, table_bar};
use crate::web::pages::machines_tabs::{Tab, tab_address};
use crate::web::pages::not_found;
use crate::web::ui::{Ui, hidden_field, page_titled};
use crate::web::{Context, Posted};
use ghostship_proto::storage::{
    FEATURE_PRUNE, FEATURE_STORAGE, ImageUse, NetworkUse, PruneWhat, VolumeUse,
};

/// The parts under a machine's Containers tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Containers,
    Images,
    Volumes,
    Networks,
    /// The engine's events (C5 Task 11).
    Events,
    /// The engine itself (C5 Task 12).
    Engine,
}

impl Part {
    pub const ALL: [Part; 6] = [
        Part::Containers,
        Part::Images,
        Part::Volumes,
        Part::Networks,
        Part::Events,
        Part::Engine,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Part::Containers => "containers",
            Part::Images => "images",
            Part::Volumes => "volumes",
            Part::Networks => "networks",
            Part::Events => "events",
            Part::Engine => "engine",
        }
    }

    /// An unknown part on the storage page is Images.
    pub fn from_key(key: &str) -> Self {
        Part::ALL
            .into_iter()
            .find(|part| part.key() == key && *part != Part::Containers)
            .unwrap_or(Part::Images)
    }

    fn name(self) -> &'static str {
        match self {
            Part::Containers => words::STORAGE_CONTAINERS,
            Part::Images => words::STORAGE_IMAGES,
            Part::Volumes => words::STORAGE_VOLUMES,
            Part::Networks => words::STORAGE_NETWORKS,
            Part::Events => words::EVENTS_PART,
            Part::Engine => words::ENGINE_PART,
        }
    }
}

/// `/machines/storage?id=…&part=…`.
pub fn storage_address(machine: &str, part: Part) -> String {
    match part {
        Part::Containers => tab_address(machine, Tab::Containers),
        _ => [MACHINES_STORAGE, "?id=", machine, "&part=", part.key()].concat(),
    }
}

/// Containers · Images · Volumes · Networks, at the top of the Containers
/// tab and of this page.
pub fn engine_nav(machine: &str, current: Part) -> Markup {
    html! {
        nav.engine-nav aria-label=(words::STORAGE_NAV) {
            ul {
                @for part in Part::ALL {
                    li {
                        @if part == current {
                            a href=(storage_address(machine, part)) aria-current="page" { (part.name()) }
                        } @else {
                            a href=(storage_address(machine, part)) { (part.name()) }
                        }
                    }
                }
            }
        }
    }
}

fn allows(machine: &Machine, word: &str) -> bool {
    machine.allowed.iter().any(|given| given == word)
}

fn has_feature(machine: &Machine, feature: &str) -> bool {
    machine.features.iter().any(|given| given == feature)
}

fn bytes(value: u64) -> String {
    words::size(i64::try_from(value).unwrap_or(i64::MAX))
}

/// `sha256:0123456789ab…` → `0123456789ab`.
fn short_id(id: &str) -> String {
    id.rsplit(':')
        .next()
        .unwrap_or(id)
        .chars()
        .take(12)
        .collect()
}

/// A volume the engine named itself: 64 hex characters.
fn is_anonymous(name: &str) -> bool {
    name.len() == 64 && name.chars().all(|c| c.is_ascii_hexdigit())
}

/// What the page's search and filter keep.
struct Filter {
    search: String,
    unused_only: bool,
}

impl Filter {
    fn keeps(&self, names: &[&str], containers: u32) -> bool {
        if self.unused_only && containers > 0 {
            return false;
        }
        self.search.is_empty()
            || names
                .iter()
                .any(|name| name.to_lowercase().contains(&self.search))
    }
}

/// `GET /machines/storage`.
pub async fn show(who: TwoStepAdminSession, context: Context) -> Response {
    if let Some(answer) = crate::web::pages::pair_first::needs(&context, Some("containers")).await {
        return answer;
    }
    let part = Part::from_key(context.query.get("part").unwrap_or(""));
    if part == Part::Events {
        return crate::web::pages::machine_events::show(who, context).await;
    }
    let id = context.query.get("id").unwrap_or("").to_string();
    let filter = Filter {
        search: context
            .query
            .get("q")
            .unwrap_or("")
            .trim()
            .chars()
            .take(60)
            .collect::<String>()
            .to_lowercase(),
        unused_only: context.query.get("show") == Some("unused"),
    };
    let lookup = id.clone();
    let machine = match context
        .state
        .db
        .read(move |db| machines::get(db, &lookup))
        .await
    {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok(None) => return not_found::missing(&context).await,
        Ok(Some(machine)) => machine,
    };
    let locked = crate::web::pages::admin_machines::owners_machine_for_co_admin(
        &context,
        who.account_id(),
        &machine.id,
    )
    .await
    .unwrap_or(true);
    let asked = if allows(&machine, "containers") && has_feature(&machine, FEATURE_STORAGE) {
        Some(
            machines::Hub::new(context.state.db.clone())
                .storage(&machine.id)
                .await,
        )
    } else {
        None
    };
    let info = if part == Part::Engine
        && allows(&machine, "containers")
        && has_feature(&machine, ghostship_proto::engine_info::FEATURE_ENGINE_INFO)
    {
        Some(
            machines::Hub::new(context.state.db.clone())
                .engine_info(&machine.id)
                .await,
        )
    } else {
        None
    };
    let said = context.query.get("answer").and_then(machines::take_answer);
    let ui = Ui::current();
    let title = words::storage_title(&machine.name);
    let main = html! {
        div.storage-page {
            p.view-choice { a href=(tab_address(&machine.id, Tab::Containers)) { (words::CONTAINER_BACK) } }
            h1 { (title) }
            (engine_nav(&machine.id, part))
            @if let Some((ok, said)) = &said {
                @if *ok { p.notice role="status" { (said) } } @else { p.notice.notice-important role="status" { (said) } }
            }
            @if !allows(&machine, "containers") {
                p.notice { (words::STORAGE_OFF) }
            } @else if !has_feature(&machine, FEATURE_STORAGE) {
                p.notice { (words::STORAGE_UPDATE) }
            } @else {
                @match &asked {
                    None => {}
                    Some(Err(answer)) => p.notice.notice-important role="status" { (words::answer(answer).1) },
                    Some(Ok(storage)) if part == Part::Engine => {
                        (crate::web::pages::machine_engine::section(info.as_ref(), &storage.totals))
                    }
                    Some(Ok(storage)) => (drawn(&machine, part, &filter, storage, locked)),
                }
            }
        }
    };
    page_titled(&ui, &title, false, main)
}

fn drawn(
    machine: &Machine,
    part: Part,
    filter: &Filter,
    storage: &Storage,
    locked: bool,
) -> Markup {
    let can_prune = !locked && allows(machine, "prune") && has_feature(machine, FEATURE_PRUNE);
    let can_prune_volumes =
        !locked && allows(machine, "prune_volumes") && has_feature(machine, FEATURE_PRUNE);
    let totals = &storage.totals;
    let bar = TableBar {
        action: Some(MACHINES_STORAGE),
        id: "storage",
        search: &filter.search,
        choices: vec![
            ("all", words::STORAGE_SHOW_ALL),
            ("unused", words::STORAGE_SHOW_UNUSED),
        ],
        chosen: if filter.unused_only { "unused" } else { "all" },
        hidden: vec![("id", machine.id.as_str()), ("part", part.key())],
        button: words::SEARCH_BUTTON.to_string(),
    };
    html! {
        section.storage-totals aria-label=(words::STORAGE_DISK_USE) {
            dl.fact-grid {
                div.fact { dt { (words::STORAGE_TOTAL_IMAGES) } dd { (words::storage_total(totals.images, Some(totals.reclaimable_images))) } }
                div.fact { dt { (words::STORAGE_TOTAL_VOLUMES) } dd { (words::storage_total(totals.volumes, Some(totals.reclaimable_volumes))) } }
                div.fact { dt { (words::STORAGE_TOTAL_CONTAINERS) } dd { (bytes(totals.containers)) } }
                div.fact { dt { (words::STORAGE_TOTAL_BUILD_CACHE) } dd { (bytes(totals.build_cache)) } }
            }
        }
        @if storage.truncated { p.notice { (words::STORAGE_TRUNCATED) } }
        div.storage-head {
            (table_bar(&bar))
            div.storage-actions {
                @match part {
                    Part::Images if can_prune => {
                        (prune_button(machine, "untagged", "", words::PRUNE_UNTAGGED))
                        (prune_button(machine, "images", "", words::PRUNE_IMAGES))
                    }
                    Part::Networks if can_prune => (prune_button(machine, "networks", "", words::PRUNE_NETWORKS)),
                    _ => {}
                }
            }
        }
        @if !locked && !allows(machine, "prune") && part != Part::Volumes {
            p.hint { (words::PRUNE_OFF) }
        }
        @if !locked && matches!(part, Part::Volumes | Part::Networks) {
            (crate::web::pages::storage_create::add_form(machine, part))
        }
        @if !locked && part == Part::Images {
            (crate::web::pages::machine_images::tools(machine))
        }
        @match part {
            Part::Images => (images_table(machine, filter, &storage.images, can_prune, !locked && crate::web::pages::machine_images::offered(machine))),
            Part::Volumes => {
                @if can_prune_volumes {
                    (volumes_form(machine))
                } @else if !locked {
                    p.hint { (words::PRUNE_VOLUMES_MACHINE_ONLY) }
                }
                (volumes_table(machine, filter, &storage.volumes, can_prune_volumes))
            }
            Part::Networks | Part::Containers | Part::Engine | Part::Events => (networks_table(machine, filter, &storage.networks, can_prune)),
        }
    }
}

fn prune_button(machine: &Machine, what: &str, name: &str, label: &str) -> Markup {
    html! {
        form.inline-form method="post" action=(ADMIN_MACHINES_PRUNE) {
            (hidden_field("id", &machine.id))
            (hidden_field("what", what))
            @if !name.is_empty() { (hidden_field("name", name)) }
            button.button.button-secondary type="submit" { (label) }
        }
    }
}

fn volumes_form(machine: &Machine) -> Markup {
    html! {
        form.prune-volumes method="post" action=(ADMIN_MACHINES_PRUNE) {
            (hidden_field("id", &machine.id))
            (hidden_field("what", "volumes"))
            p { (words::PRUNE_VOLUMES_CONFIRM) }
            label for="prune-confirm" { (words::PRUNE_VOLUMES_NAME) }
            input.text-input #prune-confirm type="text" name="confirm" autocomplete="off" spellcheck="false" required;
            button.button.button-danger type="submit" { (words::PRUNE_VOLUMES) }
        }
    }
}

fn used_cell(containers: u32) -> Markup {
    html! {
        td.number {
            @if containers == 0 { span.pill.pill-quiet { (words::STORAGE_UNUSED) } } @else { (containers) }
        }
    }
}

fn kept_cell(kept: Option<&str>) -> Markup {
    html! { td { @if let Some(why) = kept { (why) } } }
}

fn remove_cell(
    machine: &Machine,
    can: bool,
    unused: bool,
    kept: Option<&str>,
    what: &str,
    name: &str,
) -> Markup {
    html! {
        td.row-actions {
            @if can && unused && kept.is_none() {
                (prune_button(machine, what, name, words::PRUNE_ONE))
            }
        }
    }
}

fn images_table(
    machine: &Machine,
    filter: &Filter,
    images: &[ImageUse],
    can: bool,
    tools: bool,
) -> Markup {
    let rows: Vec<&ImageUse> = images
        .iter()
        .filter(|image| {
            let mut names: Vec<&str> = image.tags.iter().map(String::as_str).collect();
            names.push(&image.id);
            filter.keeps(&names, image.containers)
        })
        .collect();
    html! {
        @if rows.is_empty() { p { (words::STORAGE_NONE) } } @else {
            div.table-wrap tabindex="0" role="region" aria-label=(words::STORAGE_IMAGES) {
                table.machine-table.storage-table {
                    thead { tr {
                        th scope="col" { (words::STORAGE_COL_TAGS) }
                        th scope="col" { (crate::machines::words::ID_HEADING) }
                        th.number scope="col" { (words::STORAGE_COL_SIZE) }
                        th.number scope="col" { (words::STORAGE_COL_SHARED) }
                        th.number scope="col" { (words::STORAGE_COL_USED_BY) }
                        th scope="col" { (words::STORAGE_COL_MADE) }
                        th scope="col" { (words::STORAGE_COL_KEPT) }
                        @if can { th scope="col" { span.visually-hidden { (words::STORAGE_COL_REMOVE) } } }
                        @if tools { th scope="col" { span.visually-hidden { (words::IMAGE_TOOLS) } } }
                    } }
                    tbody {
                        @for image in rows {
                            tr {
                                th scope="row" {
                                    @if image.tags.is_empty() { span.muted { (words::STORAGE_UNTAGGED) } }
                                    @for tag in &image.tags { code { (tag) } br; }
                                }
                                td { code { (short_id(&image.id)) } }
                                td.number { (bytes(image.size)) }
                                td.number { @if let Some(shared) = image.shared_size { (bytes(shared)) } }
                                (used_cell(image.containers))
                                td { (shown_time(Some(image.created))) }
                                (kept_cell(image.kept.as_deref()))
                                @if can { (remove_cell(machine, can, image.containers == 0, image.kept.as_deref(), "image", &image.id)) }
                                @if tools { (crate::web::pages::machine_images::row_tools(machine, image.tags.first().unwrap_or(&image.id))) }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn volumes_table(machine: &Machine, filter: &Filter, volumes: &[VolumeUse], can: bool) -> Markup {
    let rows: Vec<&VolumeUse> = volumes
        .iter()
        .filter(|volume| {
            let mut names = vec![volume.name.as_str()];
            if let Some(project) = &volume.project {
                names.push(project);
            }
            filter.keeps(&names, volume.containers)
        })
        .collect();
    html! {
        @if rows.is_empty() { p { (words::STORAGE_NONE) } } @else {
            div.table-wrap tabindex="0" role="region" aria-label=(words::STORAGE_VOLUMES) {
                table.machine-table.storage-table {
                    thead { tr {
                        th scope="col" { (words::STORAGE_COL_NAME) }
                        th scope="col" { (words::STORAGE_COL_PROJECT) }
                        th scope="col" { (words::STORAGE_COL_DRIVER) }
                        th.number scope="col" { (words::STORAGE_COL_SIZE) }
                        th.number scope="col" { (words::STORAGE_COL_USED_BY) }
                        th scope="col" { (words::STORAGE_COL_MOUNT_POINT) }
                        th scope="col" { (words::STORAGE_COL_KEPT) }
                        @if can { th scope="col" { span.visually-hidden { (words::STORAGE_COL_REMOVE) } } }
                    } }
                    tbody {
                        @for volume in rows {
                            tr {
                                th scope="row" {
                                    @if is_anonymous(&volume.name) {
                                        code title=(volume.name) { (short_id(&volume.name)) } (crate::machines::words::SPACE) span.muted { (words::STORAGE_ANONYMOUS) }
                                    } @else {
                                        code.wrap-anywhere { (volume.name) }
                                    }
                                }
                                td { (volume.project.as_deref().unwrap_or("")) }
                                td { (volume.driver) }
                                td.number {
                                    @match volume.size { Some(size) => (bytes(size)), None => span.muted { (words::STORAGE_NOT_MEASURED) } }
                                }
                                (used_cell(volume.containers))
                                td.cell-path { code.wrap-anywhere { (volume.mountpoint) } }
                                (kept_cell(volume.kept.as_deref()))
                                @if can { (remove_cell(machine, can, volume.containers == 0, volume.kept.as_deref(), "volume", &volume.name)) }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn networks_table(
    machine: &Machine,
    filter: &Filter,
    networks: &[NetworkUse],
    can: bool,
) -> Markup {
    let rows: Vec<&NetworkUse> = networks
        .iter()
        .filter(|network| filter.keeps(&[network.name.as_str()], network.containers))
        .collect();
    html! {
        @if rows.is_empty() { p { (words::STORAGE_NONE) } } @else {
            div.table-wrap tabindex="0" role="region" aria-label=(words::STORAGE_NETWORKS) {
                table.machine-table.storage-table {
                    thead { tr {
                        th scope="col" { (words::STORAGE_COL_NAME) }
                        th scope="col" { (words::STORAGE_COL_DRIVER) }
                        th scope="col" { (words::STORAGE_COL_SUBNETS) }
                        th.number scope="col" { (words::STORAGE_COL_USED_BY) }
                        th scope="col" { (words::STORAGE_COL_KEPT) }
                        @if can { th scope="col" { span.visually-hidden { (words::STORAGE_COL_REMOVE) } } }
                    } }
                    tbody {
                        @for network in rows {
                            tr {
                                th scope="row" { (network.name) }
                                td { (network.driver) (crate::machines::words::SPACE) span.muted { (network.scope) } }
                                td { @for subnet in &network.subnets { code { (subnet) } br; } }
                                (used_cell(network.containers))
                                (kept_cell(network.kept.as_deref()))
                                @if can { (remove_cell(machine, can, network.containers == 0, network.kept.as_deref(), "network", &network.name)) }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// What a removal form asks for, or why not.
pub fn prune_what(what: &str, name: &str) -> Option<(PruneWhat, Part)> {
    let name = name.trim();
    let named = !name.is_empty() && name.len() <= 256 && !name.chars().any(char::is_control);
    Some(match what {
        "untagged" => (
            PruneWhat::UnusedImages {
                untagged_only: true,
            },
            Part::Images,
        ),
        "images" => (
            PruneWhat::UnusedImages {
                untagged_only: false,
            },
            Part::Images,
        ),
        "networks" => (PruneWhat::UnusedNetworks, Part::Networks),
        "volumes" => (PruneWhat::UnusedVolumes, Part::Volumes),
        "image" if named => (
            PruneWhat::Image {
                id: name.to_string(),
            },
            Part::Images,
        ),
        "network" if named => (
            PruneWhat::Network {
                name: name.to_string(),
            },
            Part::Networks,
        ),
        "volume" if named => (
            PruneWhat::Volume {
                name: name.to_string(),
            },
            Part::Volumes,
        ),
        _ => return None,
    })
}

/// The answer for a removal: what went and what stayed, and why.
pub fn prune_said(done: &ghostship_proto::storage::Pruned) -> String {
    if done.removed.is_empty() && done.kept.is_empty() {
        return words::PRUNE_NOTHING.to_string();
    }
    let mut said = words::prune_done(done.removed.len(), done.freed);
    if !done.kept.is_empty() {
        said.push(' ');
        said.push_str(words::PRUNE_KEPT_LIST);
        let kept: Vec<String> = done
            .kept
            .iter()
            .take(20)
            .map(|(name, why)| crate::machines::words::named_with(name, why))
            .collect();
        said.push(' ');
        said.push_str(&kept.join(crate::machines::words::SEMICOLON));
    }
    said
}

/// `POST /admin/machines/prune`: removes unused images, networks or
/// volumes, or one of them. Volumes need the machine's name typed.
pub async fn prune(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let admin = who.as_admin();
    let Posted { context, answers } = posted;
    let id = answer(&answers, "id").to_string();
    let Some((what, part)) = prune_what(answer(&answers, "what"), answer(&answers, "name")) else {
        return redirect(&storage_address(&id, Part::Images));
    };
    let back = |ok: bool, said: String| {
        let token = machines::keep_answer(ok, said);
        redirect(&[storage_address(&id, part).as_str(), "&answer=", &token].concat())
    };
    // On the Admin's machine, the Admin's alone (#211).
    if crate::web::pages::admin_machines::owners_machine_for_co_admin(
        &context,
        admin.account_id(),
        &id,
    )
    .await
    .unwrap_or(true)
    {
        return back(false, words::LOGS_OWNER_ONLY.to_string());
    }
    let lookup = id.clone();
    let machine = match context
        .state
        .db
        .read(move |db| machines::get(db, &lookup))
        .await
    {
        Ok(Some(machine)) => machine,
        Ok(None) => return redirect(crate::web::pages::common::ADMIN_MACHINES),
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    if matches!(what, PruneWhat::UnusedVolumes)
        && answer(&answers, "confirm").trim() != machine.name
    {
        return back(false, words::PRUNE_VOLUMES_WRONG_NAME.to_string());
    }
    let hub = machines::Hub::new(context.state.db.clone());
    let word = what.word();
    let done = hub.prune(&machine.id, what).await;
    let (ok, said, logged) = match &done {
        Ok(done) => (
            true,
            prune_said(done),
            words::prune_log(word, done.removed.len(), done.freed),
        ),
        Err(answer) => {
            let (ok, said) = words::answer(answer);
            (ok, said.clone(), words::outcome_log(word, answer))
        }
    };
    let (from, at, name) = (context.from, crate::web::now(), machine.name.clone());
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
    back(ok, said)
}

#[cfg(test)]
#[path = "../machine_storage_tests.rs"]
mod tests;

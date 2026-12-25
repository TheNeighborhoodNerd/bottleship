//! Containers as a view (#323), now the Containers section's Map part (see
//! `containers_section`): what each machine runs, for any admin who
//! signed in with a password. Names, state, image, the way in and warnings
//! only. Mounts and host folders, quadlet files, networks and subnets,
//! ports and every control stay on Settings → Container settings, behind two-step.
//!
//! It shows what Bottleship has stored and never asks a machine for a fresh
//! inventory (that stays on the two-step map). The watchdog's findings are a
//! way in around the gate and are left out, as on the dashboards' machine
//! tiles.

use axum::response::Response;
use maud::{Markup, html};

use crate::access::Access;
use crate::machines::map::{self, Group, MachineMap, MapApp, Placed};
use crate::machines::{self, Machine, conditions, inventory, words};
use crate::web::Context;
use crate::web::pages::common::{ADMIN_CONTAINERS, ADMIN_MACHINE, ADMIN_MACHINES, server_error};
use crate::web::text::Text;
use crate::web::ui::{Ui, empty_state};

fn group_words(group: &Group) -> (String, Option<&'static str>) {
    match group {
        Group::Pod(name) => (name.clone(), Some(words::MAP_POD)),
        Group::Project(name) => (name.clone(), Some(words::MAP_PROJECT)),
        Group::Label(name) => (name.clone(), Some(words::MAP_LABEL_GROUP)),
        Group::Alone => (words::MAP_ALONE.to_string(), None),
    }
}

/// A container's name cell (C6 Task 9): the `name` label's name with its own under it, an
/// "Open" link from the `url` label (http and https only), and the label notes (stopped on
/// purpose, updates off). `own` is the container's own name, linked or not.
pub fn name_cell(c: &Placed, own: Markup) -> Markup {
    use ghostship_proto::labels;
    let shown = labels::get(&c.labels, "name");
    let update_off =
        labels::get(&c.labels, "update").is_some_and(|u| u.eq_ignore_ascii_case("off"));
    html! {
        @if let Some(icon) = &c.icon {
            (crate::web::shell::item_icon(&crate::sidebar::Icon::Selfhst(icon.clone()))) (words::SPACE)
        }
        @if let Some(shown) = shown {
            (shown) br; small { (own) }
        } @else {
            (own)
        }
        @if let Some(url) = labels::url(&c.labels) {
            (words::SPACE) a.container-open href=(url) rel=(crate::web::ui::NEW_TAB_REL) target="_blank" { (words::MAP_LABEL_OPEN) }
        }
        @if labels::kept(&c.labels) { br; small { (words::MAP_LABEL_KEPT) } }
        @if update_off { br; small { (words::MAP_LABEL_UPDATE_OFF) } }
    }
}

/// The image's last part only (`docker.io/jellyfin/jellyfin:10.11` is shown
/// as `jellyfin:10.11`).
fn short_image(image: &str) -> &str {
    image.rsplit('/').next().unwrap_or(image)
}

/// Whether a newer image is waiting for this container, from the machine's
/// last inventory: `None` when that isn't known.
fn newer(map: &MachineMap, container: &Placed) -> Option<bool> {
    let id = &container.detail.as_ref()?.image_id;
    map.images
        .iter()
        .find(|row| !id.is_empty() && row.image.id == *id)
        .and_then(|row| row.image.newer)
}

/// Warnings the view may show: a container's own trouble only, never the
/// watchdog's (a way in around the gate). Kept by kind, so a condition kind
/// added later stays off this page until someone chooses to show it.
fn without_watchdog(found: Vec<conditions::Condition>) -> Vec<conditions::Condition> {
    found
        .into_iter()
        .filter(|condition| {
            condition.kind == conditions::Kind::Container.key()
                && !condition.subject.starts_with(conditions::WATCHDOG)
        })
        .collect()
}

fn table(ui: &Ui, map: &MachineMap) -> Markup {
    html! {
        div.table-wrap tabindex="0" role="region" aria-label=(words::MAP_CONTAINERS) {
            table.wide-table {
                thead { tr {
                    th scope="col" { (words::MAP_COL_CONTAINER) }
                    th scope="col" { (words::MAP_COL_GROUP) }
                    th scope="col" { (words::MAP_COL_STATE) }
                    th scope="col" { (words::MAP_COL_IMAGE) }
                    th scope="col" { (words::MAP_COL_NEWER) }
                    th scope="col" { (words::MAP_COL_WAY_IN) }
                    th scope="col" { (ui.t(Text::ContainersViewWarnings)) }
                } }
                tbody {
                    @for (group, placed) in &map.groups {
                        @for container in placed {
                            (row(group, map, container))
                        }
                    }
                }
            }
        }
    }
}

fn row(group: &Group, map: &MachineMap, c: &Placed) -> Markup {
    let (group_name, group_kind) = group_words(group);
    html! {
        tr {
            th scope="row" { (name_cell(c, html! { (c.name) })) }
            td {
                (group_name)
                @if let Some(kind) = group_kind { br; small { (kind) } }
            }
            td { (map_chip(c)) }
            td { code { (short_image(&c.image)) } }
            td {
                @match newer(map, c) {
                    Some(true) => strong { (words::MAP_NEWER_YES) },
                    Some(false) => (words::MAP_NEWER_NO),
                    None => (words::MAP_NEWER_UNKNOWN),
                }
            }
            td { @for path in &c.paths_in { (words::map_way_in(&path.address, path.open, &path.upstream)) br; } }
            td { @for warning in &c.warnings { (warning) br; } }
        }
    }
}

/// A placed container's state as the same chip as everywhere else.
fn map_chip(c: &Placed) -> Markup {
    // A placed container has no status line, so no exit code to judge.
    let (state, word) =
        crate::web::pages::machines_cards::state_of(&c.state, "", c.health.as_deref(), false);
    crate::web::pieces::chips::state(state, word)
}

/// What the page shows for one machine.
struct Shown {
    machine: Machine,
    map: MachineMap,
}

/// The Containers section's Map part: one section for each paired host
/// (or the one picked), grouped by pod, project and label, from what
/// Bottleship has stored.
#[allow(clippy::result_large_err)]
pub(crate) async fn map_part(context: &Context, host: Option<&str>) -> Result<Markup, Response> {
    // Every site's apps: containers belong to machines, not to a site.
    let apps = match context.state.apps().every_site().await {
        Ok(apps) => apps,
        Err(error) => return Err(server_error(error)),
    };
    let apps: Vec<MapApp> = apps
        .into_iter()
        .map(|app| MapApp {
            open: app.access == Access::Everyone,
            name: app.name,
            address: app.address,
            upstream: app.upstream,
        })
        .collect();
    let host = host.map(str::to_string);
    let found = context
        .state
        .db
        .read(move |db| {
            let mut shown = Vec::new();
            let icons = crate::icons::kept_selfhst(db)?;
            for machine in machines::list(db)? {
                if !machine.paired || host.as_ref().is_some_and(|id| *id != machine.id) {
                    continue;
                }
                let kept = inventory::get(db, &machine.id)?;
                let found = without_watchdog(conditions::list(db, &machine.id)?);
                let mut map = map::build(
                    &machine.containers,
                    kept.as_ref(),
                    &apps,
                    &machine.hostname,
                    &found,
                );
                map::with_icons(&mut map, &icons);
                shown.push(Shown { machine, map });
            }
            Ok::<_, rusqlite::Error>(shown)
        })
        .await;
    let shown = match found {
        Ok(shown) => shown,
        Err(error) => return Err(server_error(crate::auth::AuthError::Db(error))),
    };
    let ui = Ui::current();
    Ok(html! {
        p { a href=(ADMIN_CONTAINERS) { (words::SECTION_MAP_FULL) } }
        @if shown.is_empty() {
            (empty_state(&ui, Text::MachinesViewNone, Text::MachinesViewNoneAdminHow, Some(ADMIN_MACHINES)))
        }
        @for s in &shown {
            section.card.part {
                h2 { a href=([ADMIN_MACHINE, "?id=", s.machine.id.as_str()].concat()) { (s.machine.name) } }
                @if s.map.groups.is_empty() {
                    @if crate::web::pages::machines_cards::read_problem(&s.machine).is_some() {
                        (crate::web::pages::machines_cards::read_problems([&s.machine]))
                    } @else {
                        p { (ui.t(Text::ContainersViewNoContainers)) }
                    }
                } @else {
                    (table(&ui, &s.map))
                }
            }
        }
    })
}

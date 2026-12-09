//! Settings → Containers (step 51, f147 and f148): the container map. Each
//! machine's pods and compose projects, their containers, and the way in
//! through Caddy and the gate for each app, drawn by the server like the
//! network map, with tables of containers, images, networks and quadlet
//! files below. Two-step admins only, as the machine pages: it shows host
//! folders and mounts.

use std::collections::HashSet;

use axum::response::Response;
use maud::{Markup, html};

use crate::access::Access;
use crate::auth::TwoStepAdminSession;
use crate::machines::map::{self, Group, MachineMap, MapApp, OnMap, Placed, Row};
use crate::machines::{self, Machine, inventory, words};
use crate::web::clock::Moment;
use crate::web::pages::common::{ADMIN_CONTAINERS, ADMIN_MACHINE, ADMIN_MACHINES, server_error};
use crate::web::ui::{Ui, page_titled};
use crate::web::{Context, now};

fn shown_time(at: i64) -> String {
    Moment::in_zone(at, &jiff::tz::TimeZone::UTC).shown
}

fn group_words(group: &Group) -> (String, Option<&'static str>) {
    match group {
        Group::Pod(name) => (name.clone(), Some(words::MAP_POD)),
        Group::Project(name) => (name.clone(), Some(words::MAP_PROJECT)),
        Group::Alone => (words::MAP_ALONE.to_string(), None),
    }
}

fn state_line(placed: &Placed) -> String {
    match &placed.health {
        Some(health) => words::map_state(&placed.state, health),
        None => placed.state.clone(),
    }
}

/// The image's tag only (`docker.io/jellyfin/jellyfin:10.11` → `jellyfin:10.11`).
fn short_image(image: &str) -> &str {
    image.rsplit('/').next().unwrap_or(image)
}

fn way_in(path: &map::PathIn) -> String {
    words::map_way_in(&path.address, path.open, &path.upstream)
}

/// The way in after the address: Caddy, the gate or none, the container.
fn way_on(path: &map::PathIn) -> String {
    words::map_way_on(path.open, &path.upstream)
}

fn row_words(row: &Row<'_>) -> (String, Option<String>, bool) {
    match row {
        Row::Machine(name) => ((*name).to_string(), None, true),
        Row::Group(group, count) => {
            let (name, kind) = group_words(group);
            let detail = words::map_group_detail(kind, *count);
            (name, Some(detail), true)
        }
        Row::Container(placed) => {
            let detail = words::map_container_detail(
                short_image(&placed.image),
                &placed.ports,
                !placed.warnings.is_empty(),
            );
            (placed.name.clone(), Some(detail), false)
        }
        Row::Path(path) => (
            words::map_path_row(&path.address),
            Some(way_on(path)),
            false,
        ),
        Row::Folded { count, .. } => (words::map_more(*count), None, true),
    }
}

/// The page's address with one more group opened.
fn open_link(only: Option<&str>, open: &HashSet<String>, more: &str) -> String {
    let mut keys: Vec<&str> = open.iter().map(String::as_str).collect();
    keys.push(more);
    keys.sort_unstable();
    keys.dedup();
    let mut link = [ADMIN_CONTAINERS, "?open=", &keys.join(",")].concat();
    if let Some(machine) = only {
        link.push_str("&machine=");
        link.push_str(machine);
    }
    link.push_str("#map");
    link
}

fn map_view(machines: &[OnMap<'_>], open: &HashSet<String>, only: Option<&str>) -> Markup {
    let rows = map::rows(machines, open);
    // Each folded row with the name of the group it belongs to, for its link.
    let folded: Vec<(usize, String, String)> = rows
        .iter()
        .enumerate()
        .filter_map(|(index, (_, row))| match row {
            Row::Folded { count, key } => {
                let group = rows
                    .get(..index)
                    .unwrap_or(&[])
                    .iter()
                    .rev()
                    .find_map(|(_, above)| match above {
                        Row::Group(group, _) => Some(group_words(group).0),
                        _ => None,
                    })
                    .unwrap_or_default();
                Some((*count, key.clone(), group))
            }
            _ => None,
        })
        .collect();
    let depths: Vec<usize> = rows.iter().map(|(depth, _)| *depth).collect();
    let drawn = crate::outline::geometry(&depths);
    html! {
        p.netmap-show { a href="#map" { (words::MAP_SHOW) } }
        figure.netmap-box #map {
            svg.netmap role="img" aria-label=(words::MAP_LABEL) viewBox=(crate::outline::view_box(rows.len())) {
                @for ((_, row), at) in rows.iter().zip(&drawn) {
                    @if let Some(line) = &at.line {
                        path d=(line) {}
                    }
                    @let (main, detail, group) = row_words(row);
                    circle.netmap-group[group] cx=(at.dot_x) cy=(at.dot_y) r="5" {}
                    text x=(at.text_x) y=(at.text_y) {
                        tspan.netmap-name[group] { (main) }
                        @if let Some(detail) = detail {
                            tspan.netmap-detail dx="10" { (detail) }
                        }
                    }
                }
            }
        }
        @if !folded.is_empty() {
            ul.netmap-open {
                @for (count, key, group) in &folded {
                    li { a href=(open_link(only, open, key)) { (words::map_show_all_of(*count + map::FOLDED_SHOWS, group)) } }
                }
            }
        }
    }
}

fn containers_table(map: &MachineMap) -> Markup {
    html! {
        h3 { (words::MAP_CONTAINERS) }
        div.table-wrap tabindex="0" role="region" aria-label=(words::MAP_CONTAINERS) {
            table.wide-table {
                thead { tr {
                    th scope="col" { (words::MAP_COL_CONTAINER) }
                    th scope="col" { (words::MAP_COL_GROUP) }
                    th scope="col" { (words::MAP_COL_STATE) }
                    th scope="col" { (words::MAP_COL_IMAGE) }
                    th scope="col" { (words::MAP_COL_PORTS) }
                    th scope="col" { (words::MAP_COL_NETWORKS) }
                    th scope="col" { (words::MAP_COL_MOUNTS) }
                    th scope="col" { (words::MAP_COL_DEPENDS) }
                    th scope="col" { (words::MAP_COL_QUADLET) }
                    th scope="col" { (words::MAP_COL_WAY_IN) }
                    th scope="col" { (words::MAP_COL_WARNINGS) }
                } }
                tbody {
                    @for (group, placed) in &map.groups {
                        @for container in placed {
                            (container_row(group, container))
                        }
                    }
                }
            }
        }
    }
}

fn container_row(group: &Group, c: &Placed) -> Markup {
    let (group_name, group_kind) = group_words(group);
    let detail = c.detail.as_ref();
    html! {
        tr {
            th scope="row" { (c.name) }
            td {
                (group_name)
                @if let Some(kind) = group_kind { br; small { (kind) } }
            }
            td { (state_line(c)) }
            td { code { (c.image) } }
            td { @for port in &c.ports { code { (port) } br; } }
            td {
                @if let Some(detail) = detail {
                    @for network in &detail.networks {
                        (network.name)
                        @if let Some(ip) = &network.ipv4 { (' ') code { (ip) } }
                        br;
                    }
                }
            }
            td {
                @if let Some(detail) = detail {
                    @for mount in &detail.mounts {
                        code { (mount.source) } (words::MAP_ARROW) code { (mount.target) }
                        @if mount.read_only { (' ') small { (words::MAP_READ_ONLY) } }
                        @if mount.socket { (' ') strong { (words::MAP_SOCKET) } }
                        br;
                    }
                }
            }
            td {
                @if let Some(detail) = detail {
                    (words::list(&detail.depends_on))
                }
            }
            td {
                @if let Some(file) = &c.quadlet { code { (file) } }
                @if detail.and_then(|d| d.auto_update.as_deref()).is_some_and(|a| a != "disabled") {
                    br; small { (words::MAP_AUTO_UPDATE) }
                }
            }
            td { @for path in &c.paths_in { (way_in(path)) br; } }
            td { @for warning in &c.warnings { (warning) br; } }
        }
    }
}

fn images_table(map: &MachineMap) -> Markup {
    html! {
        h3 { (words::MAP_IMAGES) }
        @if map.images.is_empty() {
            p { (words::MAP_NO_IMAGES) }
        } @else {
            div.table-wrap tabindex="0" role="region" aria-label=(words::MAP_IMAGES) {
                table {
                    thead { tr {
                        th scope="col" { (words::MAP_COL_TAG) }
                        th scope="col" { (words::MAP_COL_ID) }
                        th scope="col" { (words::MAP_COL_SIZE) }
                        th scope="col" { (words::MAP_COL_MADE) }
                        th scope="col" { (words::MAP_COL_USED_BY) }
                        th scope="col" { (words::MAP_COL_NEWER) }
                    } }
                    tbody {
                        @for row in &map.images {
                            tr {
                                th scope="row" {
                                    @if row.dangling() { (words::MAP_DANGLING) }
                                    @for tag in &row.image.tags { code { (tag) } br; }
                                }
                                td { code { (row.short_id()) } }
                                td { (words::size(i64::try_from(row.image.size).unwrap_or(i64::MAX))) }
                                td { (shown_time(row.image.created)) }
                                td {
                                    @if row.unused() { strong { (words::MAP_UNUSED) } }
                                    (words::list(&row.used_by))
                                }
                                td {
                                    @match row.image.newer {
                                        Some(true) => strong { (words::MAP_NEWER_YES) },
                                        Some(false) => (words::MAP_NEWER_NO),
                                        None => (words::MAP_NEWER_UNKNOWN),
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

fn networks_table(map: &MachineMap) -> Markup {
    html! {
        @if !map.networks.is_empty() {
            h3 { (words::MAP_NETWORKS) }
            div.table-wrap tabindex="0" role="region" aria-label=(words::MAP_NETWORKS) {
                table {
                    thead { tr {
                        th scope="col" { (words::MAP_COL_NETWORKS) }
                        th scope="col" { (words::MAP_COL_DRIVER) }
                        th scope="col" { (words::MAP_COL_SUBNETS) }
                        th scope="col" { (words::MAP_CONTAINERS) }
                    } }
                    tbody {
                        @for row in &map.networks {
                            tr {
                                th scope="row" { (row.network.name) }
                                td { (row.network.driver) }
                                td { @for subnet in &row.network.subnets { code { (subnet) } br; } }
                                td { (words::list(&row.containers)) }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn quadlets_table(map: &MachineMap) -> Markup {
    html! {
        h3 { (words::MAP_QUADLETS) }
        @if map.quadlets.is_empty() {
            p { (words::MAP_NO_QUADLETS) }
        } @else {
            div.table-wrap tabindex="0" role="region" aria-label=(words::MAP_QUADLETS) {
                table {
                    thead { tr {
                        th scope="col" { (words::MAP_COL_FILE) }
                        th scope="col" { (words::MAP_COL_KIND) }
                        th scope="col" { (words::MAP_COL_SETTINGS) }
                    } }
                    tbody {
                        @for file in &map.quadlets {
                            tr {
                                th scope="row" { code { (file.name) } }
                                td { (file.kind) }
                                td { @for (key, value) in &file.keys { code { (key) "=" (value) } br; } }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// What the page shows for one machine.
struct Shown {
    machine: Machine,
    map: MachineMap,
    allowed: bool,
}

/// `GET /admin/containers[?machine=…]`.
pub async fn show(_who: TwoStepAdminSession, context: Context) -> Response {
    let only = context.query.get("machine").map(str::to_string);
    // Containers belong to machines, not to a site: every site's apps.
    let apps = match context.state.apps().every_site().await {
        Ok(apps) => apps,
        Err(error) => return server_error(error),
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
    let found = context
        .state
        .db
        .read(move |db| {
            let mut shown = Vec::new();
            for machine in machines::list(db)? {
                if only.as_deref().is_some_and(|id| id != machine.id) || !machine.paired {
                    continue;
                }
                let kept = inventory::get(db, &machine.id)?;
                let conditions = machines::conditions::list(db, &machine.id)?;
                shown.push((machine, kept, conditions));
            }
            Ok::<_, rusqlite::Error>(shown)
        })
        .await;
    let found = match found {
        Ok(found) => found,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    // A stale or missing inventory is asked for again (the connection lets
    // at most one through a minute, and none to an older Ghostship).
    let hub = machines::Hub::new(context.state.db.clone());
    let at = now();
    for (machine, kept, _) in &found {
        let stale = kept
            .as_ref()
            .is_none_or(|kept| at - kept.at > inventory::FRESH_SECONDS);
        if stale && machine.allowed.iter().any(|word| word == "containers") {
            hub.send(&machine.id, inventory::request(at));
        }
    }
    let shown: Vec<Shown> = found
        .into_iter()
        .map(|(machine, kept, conditions)| {
            let allowed = machine.allowed.iter().any(|word| word == "containers");
            let map = map::build(
                &machine.containers,
                kept.as_ref(),
                &apps,
                &machine.hostname,
                &conditions,
            );
            Shown {
                machine,
                map,
                allowed,
            }
        })
        .collect();
    let drawn: Vec<OnMap<'_>> = shown
        .iter()
        .filter(|s| s.allowed)
        .map(|s| OnMap {
            id: &s.machine.id,
            name: &s.machine.name,
            map: &s.map,
        })
        .collect();
    let open = crate::network::map::opened(context.query.get("open").unwrap_or(""));
    let only_id = context.query.get("machine");
    let ui = Ui::current();
    let main = html! {
        (crate::web::ui::page_head(&ui, words::MAP_TITLE, crate::web::ui::PageHead::lead(words::MAP_INTRO).more(words::MAP_INTRO_MORE)))
        @if shown.is_empty() {
            p { (words::MAP_NO_MACHINES) (' ') a href=(ADMIN_MACHINES) { (words::MAP_ADD_MACHINE) } }
        } @else {
            @if context.query.get("machine").is_some() {
                p { a href=(ADMIN_CONTAINERS) { (words::MAP_ALL_MACHINES) } }
            }
            @if !drawn.is_empty() {
                (map_view(&drawn, &open, only_id))
            }
            @for s in &shown {
                h2 { a href=([ADMIN_MACHINE, "?id=", &s.machine.id].concat()) { (s.machine.name) } }
                @if !s.allowed {
                    p { (words::MAP_NOT_ALLOWED) }
                } @else {
                    @match s.map.inventory_at {
                        None => p { (words::MAP_NO_DETAILS) },
                        Some(at) => p.hint { (words::MAP_DETAILS_FROM) (' ') (shown_time(at)) },
                    }
                    @if s.map.truncated {
                        p.notice.notice-important role="status" { (words::MAP_TRUNCATED) }
                    }
                    (containers_table(&s.map))
                    @if s.map.inventory_at.is_some() {
                        (images_table(&s.map))
                        (networks_table(&s.map))
                        (quadlets_table(&s.map))
                        p.hint { (words::MAP_PODMAN_NOTE) }
                    }
                }
            }
        }
    };
    page_titled(&ui, words::MAP_TITLE, false, main)
}

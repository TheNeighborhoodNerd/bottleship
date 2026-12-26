//! Saves planned Homarr boards (#261): everything in one transaction, so a
//! failed import leaves nothing. Apps, connections and search engines that
//! are already here are used, not made again. Connections come without their
//! keys: the admin types each in on the App connections page.

use std::net::IpAddr;

use rusqlite::{Connection as Sql, OptionalExtension, params};
use serde_json::{Map, Value, json};

use super::homarr_db::{App, Engine, Role};
use super::homarr_plan::{BoardPlan, Connection, Parent, What};
use crate::auth::{AdminSession, Event, WidgetSealer, record_admin_change};
use crate::boards::reads::CONNECTIONS;
use crate::hub_site::HubSiteId;
use crate::integrations::Login;
use crate::search::EngineForm;
use crate::uptime::removed::{self, Removed};
use crate::uptime::same_check;
use crate::widgets::Service;

/// What an import made.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Made {
    /// The first board made.
    pub board: Option<i64>,
    pub boards: usize,
    pub items: usize,
    pub apps: usize,
    /// The connections made (those already here aren't).
    pub connections: Vec<NewConnection>,
    pub engines: usize,
    /// The app items made, each with its app's place in the list.
    pub app_items: Vec<(i64, usize)>,
    /// Imported addresses that stay unchecked: their check is off.
    pub stays_off: Vec<Removed>,
}

/// A connection the import made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewConnection {
    pub id: i64,
    pub name: String,
    /// What it still needs before the app answers. `None`: nothing is asked
    /// for, or what it needs came across (a repository's name).
    pub login: Option<Login>,
}

/// Where and by whom.
pub struct Saving<'a> {
    pub sealer: &'a WidgetSealer,
    pub site: HubSiteId,
    pub who: &'a AdminSession,
    pub from: IpAddr,
    pub now: i64,
}

/// Saves the plans. `apps` is every app the plans number.
pub fn write(
    db: &Sql,
    saving: &Saving<'_>,
    plans: &[BoardPlan],
    apps: &[App],
    engines: &[Engine],
) -> rusqlite::Result<Made> {
    let mut made = Made::default();
    let mut app_ids: Vec<Option<i64>> = vec![None; apps.len()];
    let mut used: Vec<i64> = Vec::new();
    for plan in plans {
        let board = add_board(db, saving, plan)?;
        made.board.get_or_insert(board);
        made.boards += 1;
        let layouts = write_layouts(db, board, plan)?;
        let sections = write_sections(db, board, plan, &layouts)?;
        for (position, item) in plan.items.iter().enumerate() {
            let position = i64::try_from(position).unwrap_or(i64::MAX);
            let tile = match &item.what {
                What::App {
                    app: app_at,
                    options,
                } => {
                    let id = app_id(db, saving, apps, &mut app_ids, *app_at, &mut made)?;
                    let app = &apps[*app_at];
                    let tile = add_tile(
                        db,
                        board,
                        position,
                        "app",
                        &cut(&app.name),
                        &app.address,
                        options,
                    )?;
                    db.execute(
                        "UPDATE tiles SET board_app_id = ?1 WHERE id = ?2",
                        params![id, tile],
                    )?;
                    made.app_items.push((tile, *app_at));
                    tile
                }
                What::Item {
                    kind,
                    options,
                    apps: wanted,
                    connections,
                } => {
                    let mut options = options.clone();
                    // Bottleship's own data (checks, machines, containers) starts
                    // for admins only, as when added on the board.
                    let mut private = crate::boards::reads::local_starts_private(kind);
                    if !wanted.is_empty() {
                        let mut ids = Vec::new();
                        for app in wanted {
                            ids.push(app_id(db, saving, apps, &mut app_ids, *app, &mut made)?);
                        }
                        options.insert("apps".to_string(), json!(ids));
                    }
                    if !connections.is_empty() {
                        let mut ids: Vec<i64> = Vec::new();
                        let mut placed = Vec::new();
                        for connection in connections {
                            let id = connection_id(db, saving, connection, &mut made)?;
                            used.push(id);
                            placed.push(id);
                            if !ids.contains(&id) {
                                ids.push(id);
                            }
                            private |= crate::boards::reads::shows_private(kind)
                                || crate::integrations::private_by_default(connection.kind);
                        }
                        options.insert(CONNECTIONS.to_string(), json!(ids));
                        if *kind == "graph" {
                            crate::dashboards::graph::number_readings(&mut options, &placed);
                        }
                    }
                    let tile = add_item(db, board, position, kind, options)?;
                    if private {
                        admins_only(db, tile)?;
                    }
                    tile
                }
                What::Widget { connection, title } => {
                    let tile =
                        add_tile(db, board, position, "widget", &cut(title), "", &Map::new())?;
                    let id = connection_id(db, saving, connection, &mut made)?;
                    used.push(id);
                    db.execute(
                        "INSERT INTO widgets (tile_id, service, fetch_from, connection_id)
                         VALUES (?1, ?2, ?3, ?4)",
                        params![tile, connection.kind, connection.address, id],
                    )?;
                    if crate::integrations::private_by_default(connection.kind) {
                        admins_only(db, tile)?;
                    }
                    tile
                }
            };
            made.items += 1;
            for (layout, rect) in layouts.iter().zip(&item.places) {
                db.execute(
                    "INSERT INTO board_item_places (tile_id, layout_id, section_id, x, y, w, h)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        tile,
                        layout,
                        sections.of(item.parent),
                        rect.x,
                        rect.y,
                        rect.w,
                        rect.h
                    ],
                )?;
            }
        }
        record_admin_change(
            db,
            saving.now,
            saving.who,
            Event::DashboardAdded,
            &plan.name,
            Some(("", "imported from Homarr")),
            saving.from,
        )?;
    }
    for engine in engines {
        let form = EngineForm {
            name: engine.name.clone(),
            keyword: engine.keyword.clone(),
            template: engine.template.clone(),
            is_default: false,
        };
        // One Bottleship can't use, or whose keyword is taken, is left out.
        if let Ok(form) = crate::search::check(&form)
            && crate::search::write(db, None, &form)? == Ok(true)
        {
            made.engines += 1;
        }
    }
    made.stays_off = stays_off(db, &app_ids, &used)?;
    Ok(made)
}

/// Of the apps and connections the boards use, those whose check is off: an
/// import doesn't turn on what an admin deleted.
fn stays_off(
    db: &Sql,
    apps: &[Option<i64>],
    connections: &[i64],
) -> rusqlite::Result<Vec<Removed>> {
    let mut here = std::collections::HashSet::new();
    for id in apps.iter().flatten() {
        let (address, ping): (String, String) = db.query_row(
            "SELECT address, ping_address FROM board_apps WHERE id = ?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        here.extend(crate::boards::apps::check_address(&address, &ping).map(|at| same_check(&at)));
    }
    for id in connections {
        let address: String = db.query_row(
            "SELECT address FROM app_connections WHERE id = ?1",
            [id],
            |row| row.get(0),
        )?;
        here.insert(same_check(&address));
    }
    Ok(removed::list(db)?
        .into_iter()
        .filter(|gone| here.contains(&same_check(&gone.address)))
        .collect())
}

fn cut(name: &str) -> String {
    name.trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(crate::dashboards::MAX_NAME_CHARS)
        .collect()
}

/// A new board with the plan's look, for admins only until they open it.
fn add_board(db: &Sql, saving: &Saving<'_>, plan: &BoardPlan) -> rusqlite::Result<i64> {
    let name = if plan.name.is_empty() {
        "Homarr"
    } else {
        plan.name.as_str()
    };
    let board = crate::boards::next_number(db)?;
    crate::boards::keep_number(db, board)?;
    db.execute(
        "INSERT INTO dashboards (id, name, position, created_at, hub_site_id)
         VALUES (?4, ?1, (SELECT COALESCE(MAX(position), 0) + 1 FROM dashboards WHERE hub_site_id = ?3),
                 ?2, ?3)",
        params![name, saving.now, saving.site, board],
    )?;
    crate::boards::set_up_new_board(db, board, name)?;
    crate::boards::look::write(db, board, &plan.look)?;
    if let Some(picture) = &plan.picture {
        crate::boards::pictures::write(db, board, picture)?;
    }
    Ok(board)
}

/// The plan's layouts instead of the new board's own two. Their numbers, in
/// the plan's order.
fn write_layouts(db: &Sql, board: i64, plan: &BoardPlan) -> rusqlite::Result<Vec<i64>> {
    db.execute("DELETE FROM board_layouts WHERE dashboard_id = ?1", [board])?;
    let mut ids = Vec::new();
    for layout in &plan.layouts {
        let role = match layout.role {
            Role::Mobile => "mobile",
            Role::Base => "base",
            Role::Custom => "custom",
        };
        db.execute(
            "INSERT INTO board_layouts (dashboard_id, name, role, breakpoint, columns, from_base)
             VALUES (?1, ?2, ?3, ?4, ?5, 0)",
            params![board, layout.name, role, layout.breakpoint, layout.columns],
        )?;
        ids.push(db.last_insert_rowid());
    }
    Ok(ids)
}

/// The new board's tabs and containers, by the plan's numbers (#261).
struct Sections {
    tabs: Vec<i64>,
    containers: Vec<i64>,
}

impl Sections {
    fn of(&self, parent: Parent) -> i64 {
        let found = match parent {
            Parent::Tab(at) => self.tabs.get(at),
            Parent::Container(at) => self.containers.get(at),
        };
        // The plan only names what it made; the first tab otherwise.
        found.or(self.tabs.first()).copied().unwrap_or_default()
    }
}

/// The plan's tabs (the new board's own first tab is the first) and its
/// containers, each placed in its parent in every layout.
fn write_sections(
    db: &Sql,
    board: i64,
    plan: &BoardPlan,
    layouts: &[i64],
) -> rusqlite::Result<Sections> {
    let first: i64 = db.query_row(
        "SELECT id FROM board_sections WHERE dashboard_id = ?1 AND kind = 'tab'",
        [board],
        |row| row.get(0),
    )?;
    let mut sections = Sections {
        tabs: vec![first],
        containers: Vec::new(),
    };
    for (position, name) in plan.tabs.iter().enumerate() {
        let name = cut(name);
        if position == 0 {
            if !name.is_empty() {
                db.execute(
                    "UPDATE board_sections SET name = ?1 WHERE id = ?2",
                    params![name, first],
                )?;
            }
            continue;
        }
        db.execute(
            "INSERT INTO board_sections (dashboard_id, kind, name, position) VALUES (?1, 'tab', ?2, ?3)",
            params![board, name, i64::try_from(position).unwrap_or(i64::MAX)],
        )?;
        sections.tabs.push(db.last_insert_rowid());
    }
    let tabs = sections.tabs.len();
    for (index, container) in plan.containers.iter().enumerate() {
        let mut options = json!({ "showLabel": true, "collapsible": container.collapsible });
        if let Some((rotate, seconds)) = container.deck {
            options["deck"] = json!(true);
            options["rotate"] = json!(rotate);
            options["seconds"] = json!(seconds);
        }
        let options = options.to_string();
        db.execute(
            "INSERT INTO board_sections (dashboard_id, kind, name, position, options)
             VALUES (?1, 'container', ?2, ?3, ?4)",
            params![
                board,
                cut(&container.name),
                i64::try_from(tabs + index).unwrap_or(i64::MAX),
                options
            ],
        )?;
        let id = db.last_insert_rowid();
        let parent = sections.of(container.parent);
        for (layout, rect) in layouts.iter().zip(&container.places) {
            db.execute(
                "INSERT INTO board_section_places (section_id, layout_id, parent_id, x, y, w, h)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![id, layout, parent, rect.x, rect.y, rect.w, rect.h],
            )?;
        }
        sections.containers.push(id);
    }
    Ok(sections)
}

fn add_tile(
    db: &Sql,
    board: i64,
    position: i64,
    kind: &str,
    title: &str,
    address: &str,
    options: &Map<String, Value>,
) -> rusqlite::Result<i64> {
    db.execute(
        "INSERT INTO tiles (dashboard_id, position, kind, title, address, options)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            board,
            position,
            kind,
            title,
            address,
            Value::Object(options.clone()).to_string()
        ],
    )?;
    Ok(db.last_insert_rowid())
}

/// An item that is all options; a notebook's words go in its body.
fn add_item(
    db: &Sql,
    board: i64,
    position: i64,
    kind: &str,
    options: Map<String, Value>,
) -> rusqlite::Result<i64> {
    let tile = add_tile(db, board, position, kind, "", "", &Map::new())?;
    crate::boards::store::write_item(db, tile, "", &options)?;
    Ok(tile)
}

fn admins_only(db: &Sql, tile: i64) -> rusqlite::Result<()> {
    // As for every new item that shows a private app's news.
    db.execute(
        "UPDATE tiles SET visibility = 'admins' WHERE id = ?1",
        [tile],
    )?;
    Ok(())
}

/// The app's number here: one with its name and address already on this
/// site, else a new one.
fn app_id(
    db: &Sql,
    saving: &Saving<'_>,
    apps: &[App],
    ids: &mut [Option<i64>],
    at: usize,
    made: &mut Made,
) -> rusqlite::Result<i64> {
    if let Some(id) = ids[at] {
        return Ok(id);
    }
    let app = &apps[at];
    let name = cut(&app.name);
    let name = if name.is_empty() {
        crate::boards::apps::app_name("", &app.address)
    } else {
        name
    };
    let found: Option<i64> = db
        .query_row(
            "SELECT id FROM board_apps WHERE name = ?1 AND address = ?2 AND hub_site_id = ?3
             ORDER BY id LIMIT 1",
            params![name, app.address, saving.site],
            |row| row.get(0),
        )
        .optional()?;
    let id = match found {
        Some(id) => id,
        None => {
            let ping = if app.ping.len() <= 300
                && crate::fetch::AppAddress::parse_connection(&app.ping).is_some()
            {
                app.ping.as_str()
            } else {
                ""
            };
            let description: String = app.description.chars().take(512).collect();
            db.execute(
                "INSERT INTO board_apps (name, description, address, ping_address, created_at, hub_site_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![name, description, app.address, ping, saving.now, saving.site],
            )?;
            made.apps += 1;
            // The imported apps' lights at once (#289).
            crate::uptime::check_soon();
            db.last_insert_rowid()
        }
    };
    ids[at] = Some(id);
    Ok(id)
}

/// The connection's number: one for this app at this address already here,
/// else a new one, without a key (the weather's place excepted).
fn connection_id(
    db: &Sql,
    saving: &Saving<'_>,
    connection: &Connection,
    made: &mut Made,
) -> rusqlite::Result<i64> {
    let found: Option<i64> = match &connection.place {
        // Two places read the same weather service at the same address: only
        // the connection that keeps this very place is the same one.
        Some(place) => {
            let all: Vec<i64> = db
                .prepare(
                    "SELECT id FROM app_connections WHERE kind = ?1 AND address = ?2 ORDER BY id",
                )?
                .query_map(params![connection.kind, connection.address], |row| {
                    row.get(0)
                })?
                .collect::<rusqlite::Result<_>>()?;
            let mut same = None;
            for id in all {
                if let Some((_, Ok(Some(kept)))) =
                    crate::connections::target(db, saving.sealer, id)?
                    && kept == *place
                {
                    same = Some(id);
                    break;
                }
            }
            same
        }
        None => match Service::from_key(connection.kind) {
            Some(service) => {
                crate::connections::connection_for(db, 0, &service, &connection.address, None)?
            }
            None => None,
        },
    };
    if let Some(id) = found {
        return Ok(id);
    }
    let name = crate::connections::free_name(db, &connection_name(&connection.name))?;
    db.execute(
        "INSERT INTO app_connections (name, kind, address, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![name, connection.kind, connection.address, saving.now],
    )?;
    let id = db.last_insert_rowid();
    // Its first reading at once, not at the next beat.
    crate::widgets::read_soon();
    if let Some(place) = &connection.place {
        crate::connections::seal_into(db, saving.sealer, id, place, &connection.address)?;
    }
    record_admin_change(
        db,
        saving.now,
        saving.who,
        Event::SettingChanged,
        "app connection",
        Some(("", name.as_str())),
        saving.from,
    )?;
    let login = if connection.place.is_some() {
        None
    } else {
        crate::integrations::registry::find(db, connection.kind)?
            .filter(|found| {
                !found
                    .ask
                    .as_ref()
                    .is_some_and(|ask| ask.optional || ask.plain)
            })
            .and_then(|found| found.login())
    };
    made.connections.push(NewConnection { id, name, login });
    Ok(id)
}

/// Room for " 2" and so on after it.
fn connection_name(name: &str) -> String {
    let name: String = cut(name).chars().take(50).collect();
    let name = name.trim();
    if name.is_empty() {
        "Homarr".to_string()
    } else {
        name.to_string()
    }
}

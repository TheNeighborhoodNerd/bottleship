//! Reading and writing dashboards, tiles and widgets in the database
//! (#138: split out of `dashboards/mod.rs`, unchanged).

use super::*;

pub(super) fn read_groups(
    db: &Connection,
    table: &str,
    column: &str,
    id: i64,
) -> rusqlite::Result<Vec<GroupId>> {
    db.prepare(&format!(
        "SELECT group_id FROM {table} WHERE {column} = ?1 ORDER BY group_id"
    ))?
    .query_map([id], |row| row.get(0).map(GroupId::new))?
    .collect()
}

pub(super) fn write_groups(
    db: &Connection,
    table: &str,
    column: &str,
    id: i64,
    access: &Access,
) -> rusqlite::Result<()> {
    db.prepare(&format!("DELETE FROM {table} WHERE {column} = ?1"))?
        .execute([id])?;
    if let Access::Groups(groups) = access {
        let mut add = db.prepare(&format!(
            "INSERT OR IGNORE INTO {table} ({column}, group_id) SELECT ?1, id FROM groups WHERE id = ?2"
        ))?;
        for group in groups {
            add.execute((id, group.get()))?;
        }
    }
    Ok(())
}

pub(super) fn write_tile_access(
    db: &Connection,
    tile: TileId,
    access: &TileAccess,
) -> rusqlite::Result<()> {
    // "Same as the dashboard" keeps no groups of its own.
    let (word, min_rank, rule) = match access {
        TileAccess::Same => ("same", "user", &Access::Admins),
        TileAccess::Narrower(rule) => (rule.word(), rule.min_rank_word(), rule),
    };
    db.prepare("UPDATE tiles SET visibility = ?1, min_rank = ?2 WHERE id = ?3")?
        .execute((word, min_rank, tile.get()))?;
    write_groups(db, "tile_groups", "tile_id", tile.get(), rule)
}

/// Dashboards in menu order, with or without their tiles.
pub(super) fn read_dashboards(
    db: &Connection,
    site: HubSiteId,
    only: Option<DashboardId>,
    with_tiles: bool,
) -> rusqlite::Result<Vec<Dashboard>> {
    let rows: Vec<(i64, String, String, String, bool)> = db
        .prepare(
            "SELECT id, name, visibility, min_rank, home_only FROM dashboards
             WHERE hub_site_id = ?2 AND (?1 IS NULL OR id = ?1) ORDER BY position, id",
        )?
        .query_map((only.map(DashboardId::get), site), |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut dashboards = Vec::with_capacity(rows.len());
    for (id, name, word, min_rank, home_only) in rows {
        let groups = read_groups(db, "dashboard_groups", "dashboard_id", id)?;
        let tiles = if with_tiles {
            read_tiles(db, DashboardId::new(id))?
        } else {
            Vec::new()
        };
        dashboards.push(Dashboard {
            id: DashboardId::new(id),
            name,
            access: Access::from_words(&word, &min_rank, groups),
            home_only,
            tiles,
        });
    }
    Ok(dashboards)
}

pub(super) type TileRow = (
    i64,
    String,
    String,
    String,
    String,
    u8,
    u8,
    String,
    String,
    Option<bool>,
    String,
);

/// Icons for app tiles with none of their own: the shared dashboard app's,
/// else that of Bottleship's app at the same address, as its menu entry has it
/// (#673).
fn borrowed_icons(db: &Connection, dashboard: DashboardId) -> rusqlite::Result<Vec<(i64, String)>> {
    db.prepare(
        "SELECT t.id, COALESCE(b.icon, s.icon) AS found
           FROM tiles t
           JOIN dashboards d ON d.id = t.dashboard_id
           LEFT JOIN board_apps b ON b.id = t.board_app_id
           LEFT JOIN apps p ON p.hub_site_id = d.hub_site_id
            AND p.address = rtrim(replace(replace(lower(COALESCE(b.address, t.address)),
                                                  'https://', ''), 'http://', ''), '/')
           LEFT JOIN sidebar_items s ON s.kind = 'app' AND s.target = p.id
            AND s.hub_site_id = p.hub_site_id
          WHERE t.dashboard_id = ?1 AND t.kind = 'app' AND t.icon IS NULL
            AND found IS NOT NULL",
    )?
    .query_map([dashboard.get()], |row| Ok((row.get(0)?, row.get(1)?)))?
    .collect()
}

pub(super) fn read_tiles(db: &Connection, dashboard: DashboardId) -> rusqlite::Result<Vec<Tile>> {
    let rows: Vec<TileRow> = db
        .prepare(
            // An app tile shows its shared app (step 48, 64c): its name,
            // address and light, so changing the app changes every board.
            "SELECT t.id, t.kind, COALESCE(a.name, t.title),
                    CASE WHEN a.id IS NULL THEN t.address ELSE a.address END,
                    CASE WHEN a.id IS NULL THEN t.body ELSE a.description END,
                    t.width, t.height, t.visibility, t.min_rank,
                    CASE WHEN a.id IS NULL THEN t.up ELSE a.up END,
                    COALESCE(a.home_address, '')
             FROM tiles t LEFT JOIN board_apps a ON a.id = t.board_app_id
             WHERE t.dashboard_id = ?1 ORDER BY t.position, t.id",
        )?
        .query_map([dashboard.get()], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
                row.get(8)?,
                row.get(9)?,
                row.get(10)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let machines: std::collections::HashMap<i64, String> = db
        .prepare(
            "SELECT id, machine_id FROM tiles
              WHERE dashboard_id = ?1 AND kind = 'machine' AND machine_id IS NOT NULL",
        )?
        .query_map([dashboard.get()], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut icons: std::collections::HashMap<i64, String> = db
        .prepare("SELECT id, icon FROM tiles WHERE dashboard_id = ?1 AND icon IS NOT NULL")?
        .query_map([dashboard.get()], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (tile, icon) in borrowed_icons(db, dashboard)? {
        icons.entry(tile).or_insert(icon);
    }
    let options: std::collections::HashMap<i64, serde_json::Map<String, serde_json::Value>> = db
        .prepare("SELECT id, options FROM tiles WHERE dashboard_id = ?1 AND options != '{}'")?
        .query_map([dashboard.get()], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?
        .filter_map(|row| {
            let (id, text) = row.ok()?;
            match serde_json::from_str(&text).ok()? {
                serde_json::Value::Object(map) => Some((id, map)),
                _ => None,
            }
        })
        .collect();
    let mut tiles = Vec::with_capacity(rows.len());
    for (id, kind, title, address, body, width, height, word, min_rank, up, home_address) in rows {
        // A kind this version doesn't know is left out rather than guessed.
        let Some(kind) = TileKind::from_key(&kind) else {
            continue;
        };
        let access = tile_access(db, id, &word, &min_rank)?;
        let machine_id = machines.get(&id).cloned();
        let machine = match &machine_id {
            Some(machine) if kind == TileKind::Machine => {
                machine_health(db, machine, admins_only(&access))?
            }
            _ => None,
        };
        let widget = if kind == TileKind::Widget {
            match read_widget(db, id)? {
                Some(widget) => Some(widget),
                // A widget tile without its settings is left out.
                None => continue,
            }
        } else {
            None
        };
        let local = match kind {
            TileKind::Checks => Some(Local::Checks(check_rows(db, admins_only(&access))?)),
            // What runs where is for admins; anyone else gets nothing loaded.
            TileKind::Machines if admins_only(&access) => Some(Local::Machines(machine_rows(db)?)),
            TileKind::Containers if admins_only(&access) => {
                Some(Local::Containers(container_rows(db)?))
            }
            // Everyone's own, whoever may see the item: the page loads them.
            TileKind::Alerts if shows_own_alerts(options.get(&id)) => None,
            TileKind::Alerts if admins_only(&access) => Some(Local::Alerts(alert_rows(db)?)),
            // Its hosts are for admins only; an app's numbers follow the item.
            TileKind::Graph => {
                let chosen = options.get(&id).cloned().unwrap_or_default();
                let now = crate::web::now();
                let hosts = admins_only(&access);
                Some(Local::Graph(graph::read(db, &chosen, now, hosts)?))
            }
            _ => None,
        };
        tiles.push(Tile {
            id: TileId::new(id),
            kind,
            title,
            address_here: address.clone(),
            address,
            home_address,
            width,
            height,
            access,
            up,
            widget,
            icon: icons
                .get(&id)
                .and_then(|word| crate::sidebar::Icon::parse(word))
                .filter(|_| kind.takes_icon()),
            machine_id,
            machine,
            local,
            bookmarks: if kind == TileKind::Bookmarks {
                bookmarks_of(db, dashboard, options.get(&id))?
            } else {
                Vec::new()
            },
            reads: match (kind, options.get(&id)) {
                (kind, Some(options)) if kind.is_connected() => {
                    crate::boards::reads::of_item(db, kind.key(), options)?
                }
                _ => Vec::new(),
            },
            options: {
                let mut options = options.get(&id).cloned().unwrap_or_default();
                crate::boards::store::put_content(kind.key(), &mut options, &body);
                options
            },
            body,
        });
    }
    Ok(tiles)
}

/// A bookmarks item's links: its apps (gone ones left out), then its
/// plain links. Only apps on the board's own site count (step 48b).
pub(super) fn bookmarks_of(
    db: &Connection,
    dashboard: DashboardId,
    options: Option<&serde_json::Map<String, serde_json::Value>>,
) -> rusqlite::Result<Vec<Bookmark>> {
    let mut found = Vec::new();
    let Some(options) = options else {
        return Ok(found);
    };
    for id in options
        .get("apps")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_i64)
    {
        let app: Option<(String, String, Option<i64>)> = db
            .query_row(
                "SELECT a.name, a.address, a.up FROM board_apps a
                 JOIN dashboards d ON d.hub_site_id = a.hub_site_id
                 WHERE a.id = ?1 AND d.id = ?2",
                (id, dashboard.get()),
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        if let Some((name, address, up)) = app {
            found.push(Bookmark {
                name,
                address,
                up: up.map(|up| up == 1),
            });
        }
    }
    for link in options
        .get("links")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_str)
    {
        if let Some((name, address)) = crate::boards::widgets::link_parts(link) {
            found.push(Bookmark {
                name: name.to_string(),
                address: address.to_string(),
                up: None,
            });
        }
    }
    Ok(found)
}

/// The first tile on this dashboard showing a machine that counts as the
/// Admin's to more than admins, if any: its title.
pub(super) fn admins_machine_tile(
    db: &Connection,
    dashboard: DashboardId,
) -> rusqlite::Result<Option<String>> {
    let rows: Vec<(i64, String, String, String, String)> = db
        .prepare(
            "SELECT id, title, machine_id, visibility, min_rank FROM tiles
              WHERE dashboard_id = ?1 AND kind = 'machine' AND machine_id IS NOT NULL
              ORDER BY position, id",
        )?
        .query_map([dashboard.get()], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    for (id, title, machine, word, min_rank) in rows {
        if !admins_only(&tile_access(db, id, &word, &min_rank)?)
            && crate::machines::made_by_owner(db, &machine)? == Some(true)
        {
            return Ok(Some(title));
        }
    }
    Ok(None)
}

/// A tile's own access rule, from its stored words.
pub(super) fn tile_access(
    db: &Connection,
    id: i64,
    word: &str,
    min_rank: &str,
) -> rusqlite::Result<TileAccess> {
    Ok(if word == "same" {
        TileAccess::Same
    } else {
        let groups = read_groups(db, "tile_groups", "tile_id", id)?;
        TileAccess::Narrower(Access::from_words(word, min_rank, groups))
    })
}

/// A machine tile's saved machine and access, before a change.
pub(super) fn stored_machine_tile(
    db: &Connection,
    tile: TileId,
) -> rusqlite::Result<(Option<String>, TileAccess)> {
    let (machine, word, min_rank): (Option<String>, String, String) = db.query_row(
        "SELECT machine_id, visibility, min_rank FROM tiles WHERE id = ?1",
        [tile.get()],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    Ok((machine, tile_access(db, tile.get(), &word, &min_rank)?))
}

/// What a machine tile shows of its machine, from what Bottleship keeps:
/// the latest reading and the warnings now. `None` if it is gone.
///
/// Which warnings: a full disk and running hot, always. A container in
/// trouble names what runs there, so only on an admins-only tile. The
/// watchdog's findings (an app that can be opened around the gate) never:
/// they are a way in, kept for the Hosts page. "Not heard from" isn't a
/// line of its own: the tile says it from `last_seen`.
pub(super) fn machine_health(
    db: &Connection,
    machine: &str,
    for_admins: bool,
) -> rusqlite::Result<Option<MachineHealth>> {
    let Some(found) = crate::machines::get(db, machine)? else {
        return Ok(None);
    };
    let reading = crate::machines::latest(db, machine)?.map(|reading| {
        let whole = |value: f64| {
            if value.is_finite() {
                // Bounded first, so the cast can't wrap.
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let rounded = value.round().clamp(0.0, 100.0) as u64;
                rounded
            } else {
                0
            }
        };
        let mut disks: Vec<(String, u64, u64)> = reading
            .disks
            .iter()
            .filter(|disk| disk.total > 0)
            .map(|disk| (disk.name.clone(), disk.used.min(disk.total), disk.total))
            .collect();
        // Fullest first: what a glance should catch.
        disks.sort_by(|a, b| {
            let share = |(_, used, total): &(String, u64, u64)| {
                u128::from(*used) * 1000 / u128::from(*total)
            };
            share(b).cmp(&share(a))
        });
        let mut temperatures: Vec<(String, i64)> = reading
            .temperatures
            .iter()
            .filter(|sensor| sensor.celsius.is_finite())
            .map(|sensor| {
                #[allow(clippy::cast_possible_truncation)]
                let degrees = f64::from(sensor.celsius).round().clamp(-50.0, 200.0) as i64;
                (sensor.name.clone(), degrees)
            })
            .collect();
        temperatures.sort_by_key(|sensor| std::cmp::Reverse(sensor.1));
        MachineReading {
            at: reading.at,
            cpu: whole(reading.cpu),
            memory_used: u64::try_from(reading.memory_used.min(reading.memory_total)).unwrap_or(0),
            memory_total: u64::try_from(reading.memory_total).unwrap_or(0),
            disks,
            temperatures,
        }
    });
    let warnings = crate::machines::conditions::list(db, machine)?
        .into_iter()
        .filter(|condition| match condition.kind.as_str() {
            "disk" | "temperature" => true,
            "container" => {
                for_admins
                    && !condition
                        .subject
                        .starts_with(crate::machines::conditions::WATCHDOG)
            }
            _ => false,
        })
        .map(|condition| MachineWarning {
            critical: condition.level == crate::machines::conditions::Level::Critical,
            detail: condition.detail,
        })
        .collect();
    let percent = |share: f64| {
        // Bounded first, so the cast can't wrap.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let whole = share.round().clamp(0.0, 100.0) as u8;
        whole
    };
    let since = crate::web::now() - 24 * 60 * 60;
    let day = crate::machines::readings_thinned(db, machine, since, 30 * 60)?
        .into_iter()
        .filter(|reading| reading.cpu.is_finite() && reading.memory_total > 0)
        .map(|reading| {
            #[allow(clippy::cast_precision_loss)]
            let memory = reading.memory_used as f64 * 100.0 / reading.memory_total as f64;
            #[allow(clippy::cast_precision_loss)]
            let disk = reading
                .disks
                .iter()
                .filter(|disk| disk.total > 0)
                .map(|disk| percent(disk.used as f64 * 100.0 / disk.total as f64))
                .max();
            (reading.at, percent(reading.cpu), percent(memory), disk)
        })
        .collect();
    Ok(Some(MachineHealth {
        day,
        name: found.name,
        paired: found.paired,
        last_seen: found.last_seen,
        reading,
        warnings,
    }))
}

/// A widget for the fetcher: tile, service, address, its own sealed key, and
/// its connection.
pub(super) type StoredWidget = (
    i64,
    String,
    String,
    Option<Vec<u8>>,
    Option<i64>,
    Option<i64>,
);

/// A row of `widgets`: service, fetch_from, a key is saved, result, problem.
pub(super) type WidgetRow = (String, String, bool, Option<String>, Option<String>);

pub(super) fn read_widget(db: &Connection, tile: i64) -> rusqlite::Result<Option<Widget>> {
    let row: Option<WidgetRow> = db
        .prepare(
            "SELECT service, fetch_from, secret IS NOT NULL OR EXISTS (
                 SELECT 1 FROM app_connections c WHERE c.id = widgets.connection_id
                     AND c.secret IS NOT NULL AND c.secret_for = widgets.fetch_from),
                 result, problem
             FROM widgets WHERE tile_id = ?1",
        )?
        .query_row([tile], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })
        .optional()?;
    Ok(
        row.and_then(|(service, fetch_from, has_secret, result, problem)| {
            Some(Widget {
                service: Service::from_key(&service)?,
                fetch_from,
                has_secret,
                lines: result.as_deref().map(crate::widgets::from_stored),
                problem: problem.as_deref().map(Problem::from_stored),
            })
        }),
    )
}

/// Saves a widget's settings. A new key is sealed for this tile; a change
/// of app or address forgets the last result, so old news isn't shown as
/// the new app's.
pub(super) fn write_widget(
    db: &Connection,
    sealer: &WidgetSealer,
    tile: TileId,
    form: &WidgetForm,
) -> rusqlite::Result<()> {
    let Some(service) = &form.service else {
        return Ok(());
    };
    let sealed = match &form.secret {
        SecretChange::Set(secret) => Some(
            sealer
                .seal(tile.get(), secret)
                .map_err(|_| rusqlite::Error::InvalidQuery)?,
        ),
        SecretChange::Keep => None,
    };
    let before: Option<(String, String)> = db
        .prepare("SELECT service, fetch_from FROM widgets WHERE tile_id = ?1")?
        .query_row([tile.get()], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?;
    match before {
        None => {
            db.prepare(
                "INSERT INTO widgets (tile_id, service, fetch_from, secret) VALUES (?1, ?2, ?3, ?4)",
            )?
            .execute((tile.get(), service.key(), &form.fetch_from, &sealed))?;
        }
        Some((old_service, old_from)) => {
            if old_service != service.key() || old_from != form.fetch_from {
                // The saved key goes too: it is only for where it was typed
                // (Dashboards::save_tile asks for it again).
                db.prepare(
                    "UPDATE widgets SET service = ?1, fetch_from = ?2, secret = NULL, result = NULL,
                         fetched_at = NULL, problem = NULL WHERE tile_id = ?3",
                )?
                .execute((service.key(), &form.fetch_from, tile.get()))?;
            }
            if let Some(sealed) = sealed {
                db.prepare("UPDATE widgets SET secret = ?1, problem = NULL WHERE tile_id = ?2")?
                    .execute((&sealed, tile.get()))?;
            }
        }
    }
    // Step 29: the tile reads through its app's connection, which keeps the
    // key. A key the tile still holds itself moves there.
    let typed = match &form.secret {
        SecretChange::Set(secret) => Some(secret.clone()),
        SecretChange::Keep => db
            .prepare("SELECT secret FROM widgets WHERE tile_id = ?1")?
            .query_row([tile.get()], |row| row.get::<_, Option<Vec<u8>>>(0))
            .optional()?
            .flatten()
            .and_then(|sealed| sealer.open(tile.get(), &sealed)),
    };
    crate::connections::link_widget(
        db,
        sealer,
        tile.get(),
        crate::connections::Reads {
            service,
            address: &form.fetch_from,
            picked: form.connection,
        },
        typed.as_deref(),
        jiff::Timestamp::now().as_second(),
    )?;
    Ok(())
}

/// Whether this app's integration needs a key (an unknown one is taken to).
pub(super) fn needs_key(db: &Connection, service: &Service) -> rusqlite::Result<bool> {
    Ok(crate::integrations::registry::find(db, service.key())?
        .is_none_or(|integration| integration.needs_key))
}

/// Whether the connection for this app and address holds a key saved for
/// that address.
pub(super) fn connection_has_key(
    db: &Connection,
    service: &Service,
    address: &str,
    picked: Option<i64>,
) -> rusqlite::Result<bool> {
    // A picked connection (#651) answers for itself alone: another one's
    // key at the same address doesn't count.
    Ok(db
        .prepare(
            "SELECT 1 FROM app_connections WHERE kind = ?1 AND address = ?2
                 AND secret IS NOT NULL AND secret_for = address
                 AND (?3 IS NULL OR id = ?3)",
        )?
        .query_row((service.key(), address, picked), |_| Ok(()))
        .optional()?
        .is_some())
}

/// Whether a picked connection (#651) is one this widget may read through:
/// it exists and is this app at this address. Nothing picked always fits.
pub(super) fn picked_fits(db: &Connection, widget: &WidgetForm) -> rusqlite::Result<bool> {
    let (Some(picked), Some(service)) = (widget.connection, &widget.service) else {
        return Ok(widget.connection.is_none());
    };
    Ok(
        crate::connections::connection_for(db, 0, service, &widget.fetch_from, Some(picked))?
            .is_some(),
    )
}

pub(super) fn dashboard_name(
    db: &Connection,
    site: HubSiteId,
    id: DashboardId,
) -> rusqlite::Result<Option<String>> {
    db.prepare("SELECT name FROM dashboards WHERE id = ?1 AND hub_site_id = ?2")?
        .query_row((id.get(), site), |row| row.get(0))
        .optional()
}

/// A board's name, if it is on this site (for the board pages, which name
/// the board by its number; see [`Dashboards::save_board`]).
pub(super) fn board_name(
    db: &Connection,
    site: HubSiteId,
    id: DashboardId,
) -> rusqlite::Result<Option<String>> {
    db.prepare("SELECT name FROM dashboards WHERE id = ?1 AND hub_site_id = ?2")?
        .query_row((id.get(), site), |row| row.get(0))
        .optional()
}

pub(super) fn tile_dashboard(
    db: &Connection,
    site: HubSiteId,
    tile: TileId,
) -> rusqlite::Result<Option<(DashboardId, String)>> {
    db.prepare(
        "SELECT dashboards.id, dashboards.name FROM tiles
         JOIN dashboards ON dashboards.id = tiles.dashboard_id
         WHERE tiles.id = ?1 AND dashboards.hub_site_id = ?2",
    )?
    .query_row((tile.get(), site), |row| {
        Ok((DashboardId::new(row.get(0)?), row.get(1)?))
    })
    .optional()
}

pub(super) fn tile_order(db: &Connection, dashboard: DashboardId) -> rusqlite::Result<Vec<TileId>> {
    db.prepare("SELECT id FROM tiles WHERE dashboard_id = ?1 ORDER BY position, id")?
        .query_map([dashboard.get()], |row| row.get(0).map(TileId::new))?
        .collect()
}

pub(super) fn write_order(db: &Connection, order: &[TileId]) -> rusqlite::Result<()> {
    let mut update = db.prepare("UPDATE tiles SET position = ?1 WHERE id = ?2")?;
    for (position, tile) in (1_i64..).zip(order) {
        update.execute((position, tile.get()))?;
    }
    Ok(())
}

/// A short phrase for the activity log: who may see it, and where from.
pub(super) fn describe(db: &Connection, dashboard: &Dashboard) -> rusqlite::Result<String> {
    let who = match &dashboard.access {
        Access::Everyone => "everyone, even without signing in".to_string(),
        Access::SignedIn => "signed-in people".to_string(),
        Access::RankAndAbove(rank) => format!("{}s and above", rank.name()),
        Access::Admins => "admins only".to_string(),
        Access::Groups(groups) => {
            let mut names = Vec::new();
            for group in groups {
                let name: Option<String> = db
                    .prepare("SELECT name FROM groups WHERE id = ?1")?
                    .query_row([group.get()], |row| row.get(0))
                    .optional()?;
                names.extend(name);
            }
            names.sort();
            if names.is_empty() {
                "no group (admins only)".to_string()
            } else {
                format!("groups: {}", names.join(", "))
            }
        }
    };
    let place = if dashboard.home_only {
        ", home network only"
    } else {
        ""
    };
    Ok(format!("{}: {who}{place}", dashboard.name))
}

/// How many of a check's last results an item draws as bars.
const BARS_SHOWN: usize = 30;

/// The checks a status-checks item shows. An item for admins only shows
/// every check; one an admin opened to others shows only the checks already
/// on the public status page.
fn check_rows(db: &Connection, all: bool) -> rusqlite::Result<Vec<CheckRow>> {
    let now = crate::web::now();
    let monitors = if all {
        crate::uptime::monitors(db, now)?
    } else {
        crate::uptime::listed(db, now)?
    };
    let mut beats: std::collections::HashMap<String, Vec<crate::uptime::Beat>> =
        crate::uptime::recent_beats(db)?.into_iter().collect();
    Ok(monitors
        .into_iter()
        .map(|monitor| {
            let state = if monitor.skip {
                CheckState::Paused
            } else if monitor.maintenance {
                CheckState::Maintenance
            } else {
                match monitor.up {
                    Some(true) if monitor.pending => CheckState::Pending,
                    Some(true) => CheckState::Up,
                    Some(false) => CheckState::Down,
                    None => CheckState::Unknown,
                }
            };
            let (ups, checks) = monitor.month_counts;
            // The marks the Status page draws, for the newest of them.
            let checks_seen = beats.remove(&monitor.address).unwrap_or_default();
            let mut marks: Vec<crate::uptime::pulse::Mark> =
                crate::uptime::pulse::items(&checks_seen, None)
                    .into_iter()
                    .filter_map(|item| match item {
                        crate::uptime::pulse::Item::Beat { mark, .. } => Some(mark),
                        crate::uptime::pulse::Item::Gap { .. } => None,
                    })
                    .collect();
            marks.drain(..marks.len().saturating_sub(BARS_SHOWN));
            CheckRow {
                beats: marks,
                name: monitor.name,
                state,
                last_ms: monitor.last_ms,
                month: (checks > 0).then(|| ups.saturating_mul(10_000) / checks),
            }
        })
        .collect())
}

/// Every paired machine's health, for a machines item.
fn machine_rows(db: &Connection) -> rusqlite::Result<Vec<MachineHealth>> {
    let mut rows = Vec::new();
    for machine in crate::machines::list(db)? {
        if let Some(health) = machine_health(db, &machine.id, true)? {
            rows.push(health);
        }
    }
    Ok(rows)
}

/// Every container Ghostship reports, with what it used at the last reading.
fn container_rows(db: &Connection) -> rusqlite::Result<Vec<ContainerRow>> {
    let mut rows = Vec::new();
    for machine in crate::machines::list(db)? {
        let usage = crate::machines::latest(db, &machine.id)?
            .map(|reading| reading.container_usage)
            .unwrap_or_default();
        for container in &machine.containers {
            let used = usage.iter().find(|used| used.name == container.name);
            rows.push(ContainerRow {
                machine: machine.name.clone(),
                name: container.name.clone(),
                image: container.image.clone(),
                state: container.state.clone(),
                health: container.health.clone(),
                cpu_tenths: used
                    .filter(|used| used.cpu_percent.is_finite())
                    .map(|used| {
                        (f64::from(used.cpu_percent) * 10.0)
                            .round()
                            .clamp(0.0, 1_000_000.0) as i64
                    }),
                memory_used: used.map(|used| used.memory_used),
                problem: machine.containers_problem.clone(),
            });
        }
    }
    Ok(rows)
}

/// An alerts item set to show the person's own alerts.
pub fn shows_own_alerts(options: Option<&serde_json::Map<String, serde_json::Value>>) -> bool {
    options
        .and_then(|options| options.get(super::words::OPTION_ALERTS_SHOW))
        .and_then(serde_json::Value::as_str)
        == Some(super::words::ALERTS_SHOW_OWN)
}

/// What is wrong now: every machine's warnings and every check that is
/// down, worst and oldest first.
fn alert_rows(db: &Connection) -> rusqlite::Result<Vec<AlertRow>> {
    let now = crate::web::now();
    let mut rows = Vec::new();
    for machine in crate::machines::list(db)? {
        for condition in crate::machines::conditions::list(db, &machine.id)? {
            rows.push(AlertRow {
                source: machine.name.clone(),
                detail: condition.detail,
                critical: condition.level == crate::machines::conditions::Level::Critical,
                since: condition.first_seen,
            });
        }
    }
    for monitor in crate::uptime::monitors(db, now)? {
        if monitor.up == Some(false) && !monitor.skip && !monitor.maintenance {
            rows.push(AlertRow {
                source: monitor.name.clone(),
                detail: String::new(),
                critical: true,
                since: monitor.since.unwrap_or(now),
            });
        }
    }
    rows.sort_by_key(|row| (!row.critical, row.since));
    rows.truncate(50);
    Ok(rows)
}

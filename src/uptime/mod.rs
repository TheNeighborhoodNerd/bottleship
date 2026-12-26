//! Uptime monitoring (step 40, `s26`, `f66`).
//!
//! Every minute Bottleship asks each address it knows (app connections, the
//! machine behind each app tile, and websites once online) for its front
//! page through `fetch` (the same rules as widgets). Up: any answer below 500
//! within ten seconds; for an `https` machine with its own certificate and
//! none confirmed, a finished handshake. A check may ask the app's own
//! health page instead ([`health`], issue #60): then only a success counts,
//! with a wanted word if one is set. Down only after two misses in a
//! row, so one lost packet isn't an alert. Going down and coming back are
//! the `app_down` / `app_up` events (Settings → Notifications sends them).
//! Each check is kept a week, a daily summary 90 days. Tile lights come
//! from the same checks. An admin can add TCP and DNS checks too
//! ([`probes`], step 49e).

pub mod badges;
pub mod certificates;
pub mod databases;
pub mod day;
pub mod groups;
pub mod health;
pub mod heartbeats;
pub mod kuma;
pub mod maintenance;
mod mongo;
pub mod on_host;
pub mod probes;
pub mod pulse;
pub mod pulse_shape;
pub mod removed;
pub mod schedule;
mod slow;
pub mod timing;
pub mod web;
pub mod why;
pub mod words;

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::time::{Duration, Instant};

use rusqlite::{Connection, OptionalExtension};

use crate::db::Db;
use crate::fetch::{self, AppAddress};

/// How often every address is checked.
pub const EVERY: Duration = Duration::from_secs(60);
/// Checks at once.
pub const AT_ONCE: usize = 16;
/// Misses in a row before an address counts as down.
pub const MISSES_FOR_DOWN: i64 = 2;
const DAY: i64 = 24 * 60 * 60;

/// What the activity log calls these.
pub const LOG_SUBJECT: &str = "uptime";
pub const STATUS_LOG_SUBJECT: &str = "status page";
/// The event log's words when an incident is marked resolved.
pub const STATUS_LOG_RESOLVED: &str = "incident resolved";

/// How many checks are shown on the public status page.
pub fn on_status_count(db: &rusqlite::Connection) -> rusqlite::Result<i64> {
    let hidden = removed::hidden(db)?;
    let mut count = 0;
    for address in db
        .prepare("SELECT address FROM monitors WHERE on_status = 1")?
        .query_map([], |row| row.get::<_, String>(0))?
    {
        if !hidden.contains(&address?) {
            count += 1;
        }
    }
    Ok(count)
}
/// Reads and writes one settings row.
pub const SETTING_QUERY: &str = "SELECT value FROM settings WHERE key = ?1";
pub const SETTING_UPSERT: &str = "INSERT INTO settings (key, value) VALUES (?1, ?2)
     ON CONFLICT (key) DO UPDATE SET value = excluded.value,
         updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')";

/// One address to check: where, its name, a certificate to trust (an
/// app connection's confirmed one), and the health page to ask (`None`: the
/// front page).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub address: String,
    pub name: String,
    pub trusted: Option<Vec<u8>>,
    pub health: Option<health::Health>,
    /// Its own timing and rules (U2), the defaults until an admin sets them.
    pub timing: timing::Timing,
    /// A web page check (#521): the address is asked exactly as typed, its
    /// query included, not as a front page.
    pub exact: bool,
    /// A database check's account and sealed password.
    pub login: Option<probes::Login>,
}

/// A tile's machine: its scheme, host and port, without the path (a tile's
/// link may hold `#`, `?` or an action path; the check asks for the front
/// page, `/`; review, 2026-11-18).
pub fn front_page(address: &str) -> Option<String> {
    let (host, port) = crate::dashboards::check::target(address)?;
    let scheme = if address.to_ascii_lowercase().starts_with("https://") {
        "https"
    } else {
        "http"
    };
    let host = if host.contains(':') {
        ["[", host.as_str(), "]"].concat()
    } else {
        host
    };
    Some(format!("{scheme}://{host}:{port}"))
}

/// What makes two addresses the same check: `https://name`, `https://NAME/`
/// and `https://name:443` are one. Anything that isn't a web address is
/// only itself.
pub fn same_check(address: &str) -> String {
    let (head, query) = match address.split_once('?') {
        Some((head, query)) => (head, Some(query)),
        None => (address, None),
    };
    let Some(app) = AppAddress::parse_connection(head) else {
        return address.to_string();
    };
    let scheme = if app.secure { "https" } else { "http" };
    let slash = if app.slash && !app.base.is_empty() {
        "/"
    } else {
        ""
    };
    let mut key = format!(
        "{scheme}://{}:{}{}{slash}",
        app.host.to_ascii_lowercase(),
        app.port,
        app.base
    );
    if let Some(query) = query {
        key.push('?');
        key.push_str(query);
    }
    key
}

/// Services on the internet that widgets read. A connection to one isn't
/// something of the owner's to watch.
const PUBLIC_SERVICES: [&str; 5] = [
    "api.open-meteo.com",
    "air-quality-api.open-meteo.com",
    "query1.finance.yahoo.com",
    "api.mcsrvstat.us",
    "api.github.com",
];

fn public_service(address: &str) -> bool {
    AppAddress::parse_connection(address).is_some_and(|app| {
        PUBLIC_SERVICES
            .iter()
            .any(|host| app.host.eq_ignore_ascii_case(host))
    })
}

/// Every address to check, each once: connections, dashboard apps, and
/// websites when `online` (their `https://` address), without the checks
/// that are turned off ([`removed`]).
pub fn targets(db: &Connection, online: bool) -> rusqlite::Result<Vec<Target>> {
    let mut found = every_target(db, online, true, web::list(db)?)?;
    let gone = removed::off(db)?;
    found.retain(|target| !gone.contains(&same_check(&target.address)));
    Ok(found)
}

/// The address each check is asked and kept under, by spelling
/// ([`same_check`]). An app, a tile or a page may have it typed another way.
pub fn kept_addresses(db: &Connection) -> rusqlite::Result<HashMap<String, String>> {
    Ok(targets(db, true)?
        .into_iter()
        .map(|target| (same_check(&target.address), target.address))
        .collect())
}

/// Where the check for `address` is kept, going by [`kept_addresses`].
pub fn kept_as(kept: &HashMap<String, String>, address: String) -> String {
    kept.get(&same_check(&address)).cloned().unwrap_or(address)
}

/// Everything that points at an address, removed checks included. Without
/// `watched_public`, no connection to a public service counts. The admin's
/// own web checks are the ones handed in.
fn every_target(
    db: &Connection,
    online: bool,
    watched_public: bool,
    web_checks: Vec<web::WebCheck>,
) -> rusqlite::Result<Vec<Target>> {
    let mut found: Vec<Target> = Vec::new();
    let mut add = |address: String, name: String, trusted: Option<Vec<u8>>| {
        if AppAddress::parse_connection(&address).is_some()
            && !found.iter().any(|target| target.address == address)
        {
            found.push(Target {
                address,
                name,
                trusted,
                health: None,
                timing: timing::Timing::default(),
                exact: false,
                login: None,
            });
        }
    };
    let connections: Vec<(String, String, Option<Vec<u8>>)> = db
        .prepare("SELECT address, name, certificate FROM app_connections ORDER BY name")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (address, name, trusted) in connections {
        // A public service is watched only if it already was: new ones
        // aren't, and a deleted one stays gone.
        let watched = !public_service(&address)
            || (watched_public
                && db
                    .prepare("SELECT EXISTS (SELECT 1 FROM monitors WHERE address = ?1)")?
                    .query_row([&address], |row| row.get::<_, bool>(0))?);
        if watched {
            add(address, name, trusted);
        }
    }
    let tiles: Vec<(String, String)> = db
        // A tile with an app checks what its app checks (below): never a
        // second address beside it.
        .prepare(
            "SELECT address, title FROM tiles
              WHERE kind = 'app' AND board_app_id IS NULL ORDER BY id",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (address, name) in tiles {
        if let Some(front) = front_page(&address) {
            add(front, name, None);
        }
    }
    // Apps shared by boards (step 48, 64c): their ping address, or their
    // machine's front page.
    let apps: Vec<(String, String, String)> = db
        .prepare("SELECT address, ping_address, name FROM board_apps ORDER BY id")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (address, ping_address, name) in apps {
        if let Some(checked) = crate::boards::apps::check_address(&address, &ping_address) {
            add(checked, name, None);
        }
    }
    if online {
        let sites: Vec<String> = db
            .prepare("SELECT address FROM sites ORDER BY address")?
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for site in sites {
            add(["https://", site.as_str()].concat(), site, None);
        }
    }
    // TCP and DNS checks an admin added (step 49e): their own addresses,
    // which aren't web addresses.
    for check in probes::list(db)? {
        let address = check.probe.address();
        if !found.iter().any(|target| target.address == address) {
            found.push(Target {
                address,
                name: check.name,
                trusted: None,
                health: None,
                timing: timing::Timing::default(),
                exact: false,
                login: check.login,
            });
        }
    }
    // Web page checks an admin typed in (#521).
    for check in web_checks {
        if !found.iter().any(|target| target.address == check.address) {
            found.push(Target {
                address: check.address,
                name: check.name,
                trusted: None,
                health: None,
                timing: timing::Timing::default(),
                exact: true,
                login: None,
            });
        }
    }
    // One check per address, however it is spelled. The spelling with its
    // port is kept: apps and tiles look their lights up by it.
    // Each address is spelled out once: a list this size is read on every
    // page that shows a check.
    let mut one: Vec<Target> = Vec::with_capacity(found.len());
    let mut places: HashMap<String, usize> = HashMap::with_capacity(found.len());
    for target in found {
        match places.entry(same_check(&target.address)) {
            Entry::Occupied(place) => {
                if target.address == *place.key()
                    && let Some(kept) = one.get_mut(*place.get())
                {
                    kept.address = target.address;
                }
            }
            Entry::Vacant(place) => {
                place.insert(one.len());
                one.push(target);
            }
        }
    }
    let mut found = one;
    // Each monitor's own timing (U2).
    let timings = timing::all(db)?;
    for target in &mut found {
        if let Some(seen) = timings.get(&target.address) {
            target.timing = seen.timing.clone();
        }
    }
    // Health pages (issue #60): web addresses only.
    let pages = health::pages(db)?;
    for target in &mut found {
        if probes::Probe::parse(&target.address).is_none() {
            target.health = pages
                .iter()
                .find(|(address, _)| *address == target.address)
                .map(|(_, page)| page.clone());
        }
    }
    Ok(found)
}

/// One check: up or not, and how long it took.
pub async fn check(target: &Target) -> (bool, Option<i64>) {
    let (answered, ms, _) = check_why(target).await;
    (answered, ms)
}

/// [`check`], and why it got no good answer when it didn't (Status, 0.0.5).
pub async fn check_why(target: &Target) -> (bool, Option<i64>, Option<why::Why>) {
    use why::Why;
    if let Some(probe) = probes::Probe::parse(&target.address) {
        if matches!(probe, probes::Probe::Database { .. }) {
            let started = Instant::now();
            return match databases::check(&probe, target.login.as_ref(), target.timing.timeout())
                .await
            {
                Ok(()) => (
                    true,
                    Some(i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX)),
                    None,
                ),
                Err(why) => (false, None, Some(why)),
            };
        }
        return probes::check_within_why(&probe, target.timing.timeout()).await;
    }
    // A web page check asks its address exactly: what follows a `?` is the
    // request's query, which an address itself can't hold.
    let (asked, query) = match target.address.split_once('?') {
        Some((head, rest)) if target.exact => (head, format!("?{rest}")),
        _ => (target.address.as_str(), String::new()),
    };
    let Some(address) = AppAddress::parse_connection(asked) else {
        return (false, None, Some(Why::NoAnswer));
    };
    let started = Instant::now();
    // Only the status line matters unless a word is wanted: a one-byte body
    // limit, so a slow or big page doesn't count against it.
    let json = !target.timing.json_path.is_empty();
    let (path, mut max) = match &target.health {
        Some(page) if page.expect.is_some() => (page.path.as_str(), health::MOST_BODY_BYTES),
        Some(page) => (page.path.as_str(), 1),
        None if target.exact => (query.as_str(), 1),
        None => ("/", 1),
    };
    // A value wanted inside a JSON answer needs the answer (a bigger one than
    // a word does).
    if json {
        max = health::MOST_JSON_BYTES;
    }
    let wait = target.timing.timeout();
    let proxy = fetch::AppAddress::parse(&target.timing.proxy);
    let ask = |path: String| {
        let (address, proxy) = (&address, &proxy);
        async move {
            match proxy {
                Some(proxy) => {
                    fetch::download_via_proxy(
                        proxy,
                        address,
                        &path,
                        max,
                        target.trusted.as_deref(),
                        wait,
                    )
                    .await
                }
                None => {
                    fetch::download(address, &path, &[], max, target.trusted.as_deref(), wait).await
                }
            }
        }
    };
    let mut answer = ask(path.to_string()).await;
    // A health page that moved between the app's versions: its other address
    // is asked, and timed on its own.
    let mut started = started;
    if let Ok(got) = &answer
        && got.status == 404
        && let Some(other) = target
            .health
            .as_ref()
            .and_then(|page| page.or_path.as_deref())
    {
        started = Instant::now();
        answer = ask(other.to_string()).await;
    }
    let ms = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);
    // Status codes an admin chose (U2) decide first; the word, if any, still
    // has to be there.
    if let Ok(got) = &answer
        && let Some(accepted) = target.timing.accepts(got.status)
    {
        let word_ok = target.health.as_ref().is_none_or(|page| {
            page.expect.as_deref().is_none_or(|word| {
                got.body
                    .as_deref()
                    .is_some_and(|body| health::holds_word(body, word))
            })
        });
        return if !accepted {
            (false, None, Some(Why::Status(got.status)))
        } else if !word_ok {
            (false, None, Some(Why::WordMissing))
        } else if value_wrong(target, got.body.as_deref()) {
            (false, None, Some(Why::ValueWrong))
        } else {
            (true, Some(ms), None)
        };
    }
    match (answer, &target.health) {
        (Ok(got), Some(page)) => {
            if health::answered(got.status, got.body.as_deref(), page.expect.as_deref()) {
                if value_wrong(target, got.body.as_deref()) {
                    (false, None, Some(Why::ValueWrong))
                } else {
                    (true, Some(ms), None)
                }
            } else if page.expect.is_some() && got.status < 400 {
                (false, None, Some(Why::WordMissing))
            } else {
                (false, None, Some(Why::HealthSaid))
            }
        }
        // A health page that can't be asked is down: a handshake says
        // nothing about how the app is.
        (Err(_), Some(_)) => (false, None, Some(Why::NoAnswer)),
        (Ok(got), None) if got.status < 500 && value_wrong(target, got.body.as_deref()) => {
            (false, None, Some(Why::ValueWrong))
        }
        (Ok(got), None) if got.status < 500 => (true, Some(ms), None),
        (Ok(got), None) => (false, None, Some(Why::Status(got.status))),
        // An https machine with its own certificate (Proxmox, UniFi, a NAS)
        // and none confirmed: a finished handshake counts as up (review,
        // 2026-11-18). Nothing is sent over it.
        (Err(_), None) if address.secure && target.trusted.is_none() => {
            match fetch::certificate_of(&address).await {
                Ok(_) => (true, Some(ms), None),
                Err(_) => (false, None, Some(Why::NoAnswer)),
            }
        }
        (Err(_), None) => (false, None, Some(Why::NoAnswer)),
    }
}

/// Whether the check wants a value inside a JSON answer and the answer
/// doesn't hold it.
fn value_wrong(target: &Target, body: Option<&[u8]>) -> bool {
    let timing = &target.timing;
    !timing.json_path.is_empty()
        && !body.is_some_and(|body| health::json_holds(body, &timing.json_path, &timing.json_value))
}

/// What changed for an address after a check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    None,
    WentDown,
    CameUp,
}

/// The up/down rule: down after [`MISSES_FOR_DOWN`] misses in a row, up again
/// at the first answer. `was` is `None` before the first check. Gives the new
/// state, the misses, and what changed (a first check that is up changes
/// nothing; one that reaches down is a change).
pub fn next_state(was: Option<bool>, misses: i64, answered: bool) -> (Option<bool>, i64, Change) {
    next_state_with(was, misses, answered, MISSES_FOR_DOWN)
}

/// [`next_state`] with a monitor's own count of misses that make it down
/// (its retries and one; U2). Between the first miss and that, it is
/// pending: still shown as it was, never an alert.
pub fn next_state_with(
    was: Option<bool>,
    misses: i64,
    answered: bool,
    misses_for_down: i64,
) -> (Option<bool>, i64, Change) {
    let misses_for_down = misses_for_down.max(1);
    if answered {
        let change = if was == Some(false) {
            Change::CameUp
        } else {
            Change::None
        };
        return (Some(true), 0, change);
    }
    let misses = misses + 1;
    match was {
        Some(true) if misses >= misses_for_down => (Some(false), misses, Change::WentDown),
        Some(true) => (Some(true), misses, Change::None),
        // Down at the first check, or when found again, or un-skipped while
        // down, is told (Kuma: the first check alerts only if down). Up at
        // the first check stays silent.
        None if misses >= misses_for_down => (Some(false), misses, Change::WentDown),
        other => (other, misses, Change::None),
    }
}

/// Records one round of checks: the monitors, the history and the events.
pub fn record(
    db: &Connection,
    results: &[(Target, bool, Option<i64>)],
    now: i64,
) -> rusqlite::Result<()> {
    let results: Vec<_> = results
        .iter()
        .map(|(target, up, ms)| (target.clone(), *up, *ms, None))
        .collect();
    record_why(db, &results, now)
}

/// [`record`], with why each failed check failed (Status, 0.0.5).
pub fn record_why(
    db: &Connection,
    results: &[(Target, bool, Option<i64>, Option<why::Why>)],
    now: i64,
) -> rusqlite::Result<()> {
    // A TCP or DNS check removed while this round ran isn't brought back
    // (review, 2026-11-20).
    let checks: Vec<String> = probes::list(db)?
        .iter()
        .map(|check| check.probe.address())
        .collect();
    let gone = removed::off(db)?;
    // A public service is only watched while it has a row, so a check of one
    // deleted while this round ran mustn't make itself a new one. What is
    // still pointed at without that row (an app, a check of its own) may.
    let pointed_at = if results
        .iter()
        .any(|(target, ..)| public_service(&target.address))
    {
        removed::pointed_at(db)?
    } else {
        Default::default()
    };
    for (target, answered, ms, why) in results {
        if gone.contains(&same_check(&target.address)) {
            continue;
        }
        if probes::Probe::parse(&target.address).is_some() && !checks.contains(&target.address) {
            continue;
        }
        let was: Option<(Option<bool>, i64, i64)> = db
            .query_row(
                "SELECT up, misses, skip FROM monitors WHERE address = ?1",
                [&target.address],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        if was.is_none()
            && public_service(&target.address)
            && !pointed_at.contains(&same_check(&target.address))
        {
            continue;
        }
        let (was_up, misses, skip) = was.unwrap_or((None, 0, 0));
        if skip == 1 {
            continue;
        }
        let (up, misses, change) =
            next_state_with(was_up, misses, *answered, target.timing.misses_for_down());
        db.execute(
            "INSERT INTO monitors (address, name, up, since, misses, checked_at, last_ms, seen_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?4, ?6, ?4)
             ON CONFLICT (address) DO UPDATE SET up = excluded.up, misses = excluded.misses,
                 checked_at = excluded.checked_at, last_ms = excluded.last_ms,
                 seen_at = excluded.seen_at,
                 since = CASE WHEN monitors.up IS excluded.up THEN monitors.since ELSE excluded.since END",
            (&target.address, &target.name, up.map(i64::from), now, misses, ms),
        )?;
        db.execute(
            "INSERT INTO uptime_checks (address, at, up, ms, reason) VALUES (?1, ?2, ?3, ?4, ?5)",
            (
                &target.address,
                now,
                i64::from(*answered),
                ms,
                why.map(why::Why::code),
            ),
        )?;
        db.execute(
            "INSERT INTO uptime_days (address, day, checks, ups, total_ms) VALUES (?1, ?2, 1, ?3, ?4)
             ON CONFLICT (address, day) DO UPDATE SET checks = checks + 1, ups = ups + excluded.ups,
                 total_ms = total_ms + excluded.total_ms",
            (&target.address, now.div_euclid(DAY), i64::from(*answered), ms.unwrap_or(0)),
        )?;
        let (name, resend): (String, i64) = db.query_row(
            "SELECT name, resend_every FROM monitors WHERE address = ?1",
            [&target.address],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let down_at = target.timing.misses_for_down().max(1);
        // Still down: every `resend_every` misses after the one that made it
        // down (U3; 0: never).
        let still_down = change == Change::None
            && !*answered
            && up == Some(false)
            && resend > 0
            && misses > down_at
            && (misses - down_at) % resend == 0;
        let kind = match change {
            Change::WentDown => Some(crate::events::EventKind::AppDown),
            Change::CameUp => Some(crate::events::EventKind::AppUp),
            Change::None if still_down => Some(crate::events::EventKind::AppStillDown),
            Change::None => None,
        };
        // After an hour in which alerts were held back (a flapping check),
        // the current state is told if it isn't the one last told.
        let owed = crate::alerts::monitors::catch_up(db, &target.address, up, now)?;
        let kind = kind.or(owed.map(|up| {
            if up {
                crate::events::EventKind::AppUp
            } else {
                crate::events::EventKind::AppDown
            }
        }));
        if let Some(kind) = kind {
            crate::events::record_for(db, kind, &name, Some(&target.address), now)?;
        }
    }
    Ok(())
}

/// Every app tile's light, from its machine's monitor; a tile no monitor
/// covers (or a skipped one) shows no light rather than an old one.
pub fn tile_lights(db: &Connection, now: i64) -> rusqlite::Result<()> {
    let tiles: Vec<(i64, String, Option<String>, Option<String>)> = db
        .prepare(
            "SELECT t.id, t.address, a.address, a.ping_address
               FROM tiles t LEFT JOIN board_apps a ON a.id = t.board_app_id
              WHERE t.kind = 'app'",
        )?
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let kept = kept_addresses(db)?;
    for (id, address, app, ping) in tiles {
        let checked = match app {
            Some(app) => {
                crate::boards::apps::check_address(&app, ping.as_deref().unwrap_or_default())
            }
            None => front_page(&address),
        };
        let up: Option<i64> = match checked {
            None => None,
            Some(front) => db
                .query_row(
                    "SELECT up FROM monitors WHERE address = ?1 AND skip = 0",
                    [&kept_as(&kept, front)],
                    |row| row.get::<_, Option<i64>>(0),
                )
                .optional()?
                .flatten(),
        };
        db.execute(
            "UPDATE tiles SET up = ?1, checked_at = ?2 WHERE id = ?3",
            (up, now, id),
        )?;
    }
    Ok(())
}

/// How long each check is kept: the public status page's past incidents and
/// a monitor's ups and downs read this far back (an index on the address and
/// time keeps that fast).
pub const KEEP_CHECKS_DAYS: i64 = 7;

/// A check's response times from `from` to `to`, oldest first, for the
/// response chart: at most `most` points, each the average of an equal
/// stretch, so a week of checks every minute stays a light drawing. Checks
/// that got no answer have no time and are left out (gaps stay gaps).
pub fn response_times(
    db: &Connection,
    address: &str,
    from: i64,
    to: i64,
    most: i64,
) -> rusqlite::Result<Vec<(i64, f64)>> {
    let span = (to - from).max(1);
    let most = most.max(1);
    db.prepare(
        "SELECT CAST(AVG(at) AS INTEGER), AVG(ms) FROM uptime_checks
         WHERE address = ?1 AND at >= ?2 AND at <= ?3 AND ms IS NOT NULL
         GROUP BY (at - ?2) * ?4 / ?5 ORDER BY 1",
    )?
    .query_map((address, from, to, most, span), |row| {
        Ok((row.get(0)?, row.get(1)?))
    })?
    .collect()
}

/// How many days of daily totals are kept: a year, for a check's uptime
/// over the last year (one small row per check and day).
pub const YEAR_DAYS: i64 = 365;

/// Removes old history (checks after a week), and monitors not found for 30
/// days, with the places they chose.
pub fn tidy(db: &Connection, now: i64) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM uptime_checks WHERE at < ?1",
        [now - KEEP_CHECKS_DAYS * DAY],
    )?;
    db.execute(
        "DELETE FROM uptime_days WHERE day < ?1",
        [now.div_euclid(DAY) - YEAR_DAYS],
    )?;
    let gone: Vec<String> = db
        .prepare("SELECT address FROM monitors WHERE seen_at < ?1")?
        .query_map([now - 30 * DAY], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for address in gone {
        db.execute("DELETE FROM monitors WHERE address = ?1", [&address])?;
        db.execute("DELETE FROM uptime_days WHERE address = ?1", [&address])?;
        db.execute("DELETE FROM uptime_checks WHERE address = ?1", [&address])?;
        db.execute(
            "DELETE FROM monitor_alert_places WHERE address = ?1",
            [&address],
        )?;
    }
    removed::tidy(db)
}

/// Marks an address as still found (a skipped one isn't checked, but stays).
fn still_seen(db: &Connection, targets: &[Target], now: i64) -> rusqlite::Result<()> {
    removed::hand_over(db)?;
    // A row no list shows is neither up nor down.
    for hidden in removed::hidden(db)? {
        db.execute(
            "UPDATE monitors SET up = NULL, misses = 0 WHERE address = ?1",
            [hidden],
        )?;
    }
    for target in targets {
        db.execute(
            "UPDATE monitors SET put_away = 0 WHERE address = ?1",
            [&target.address],
        )?;
        db.execute(
            "UPDATE monitors SET seen_at = ?1 WHERE address = ?2",
            (now, &target.address),
        )?;
    }
    Ok(())
}

/// One monitor as Settings → Uptime and the status page show it.
#[derive(Debug, Clone, PartialEq)]
pub struct Monitor {
    pub address: String,
    pub name: String,
    pub up: Option<bool>,
    pub since: Option<i64>,
    pub last_ms: Option<i64>,
    pub skip: bool,
    /// In a maintenance time now: not asked, no alerts, not counted.
    pub maintenance: bool,
    pub on_status: bool,
    /// Missed at least once since it was last up, not yet down (U2: still
    /// up, never an alert, shown as pending).
    pub pending: bool,
    /// Uptime over the last day, 30 days and 90 days: ups and checks.
    pub day_counts: (i64, i64),
    pub month_counts: (i64, i64),
    pub quarter_counts: (i64, i64),
    /// Ups and checks over the last year (from the daily totals).
    pub year_counts: (i64, i64),
    pub average_ms: Option<i64>,
    /// The last 90 days, oldest first: each day's share, `None` with no checks.
    pub days: Vec<Option<f64>>,
}

/// A length of time in words, the largest unit and the next one down when
/// it isn't zero: "1 day", "2 days 4 hours", "30 minutes" (#201: not "1 d").
pub fn duration_words(seconds: i64) -> String {
    const UNITS: [(i64, &str, &str); 4] = [
        (86_400, "day", "days"),
        (3_600, "hour", "hours"),
        (60, "minute", "minutes"),
        (1, "second", "seconds"),
    ];
    if seconds <= 0 {
        return "0 seconds".to_string();
    }
    let word = |count: i64, one: &str, many: &str| {
        format!("{count} {}", if count == 1 { one } else { many })
    };
    let Some(first) = UNITS.iter().position(|(size, ..)| seconds >= *size) else {
        return "0 seconds".to_string();
    };
    let (size, one, many) = UNITS[first];
    let mut said = word(seconds / size, one, many);
    if let Some((next, one, many)) = UNITS.get(first + 1) {
        let rest = (seconds % size) / next;
        if rest > 0 {
            said = [said, word(rest, one, many)].join(" ");
        }
    }
    said
}

/// A share as a percentage with two decimals, rounded down from the
/// counts (no float surprises like 56.99% for 57 of 100).
pub fn percent_text(ups: i64, checks: i64) -> String {
    if checks <= 0 {
        return "–".to_string();
    }
    let hundredths = ups.saturating_mul(10_000) / checks;
    format!("{}.{:02}%", hundredths / 100, hundredths % 100)
}

type MonitorRow = (
    String,
    String,
    Option<bool>,
    Option<i64>,
    Option<i64>,
    bool,
    bool,
    i64,
);

/// Which monitors to read.
enum Scope<'a> {
    All,
    /// The ones listed on the status page.
    Listed,
    /// The ones whose name is one of these keys
    /// ([`crate::content::body::status_key`]); no day counts are read.
    Named(&'a [String]),
}

fn read_monitors(db: &Connection, now: i64, scope: Scope) -> rusqlite::Result<Vec<Monitor>> {
    let listed_only = !matches!(scope, Scope::All);
    let in_maintenance = maintenance::active_addresses(db, now)?;
    let rows: Vec<MonitorRow> = db
        .prepare(
            "SELECT address, name, up, since, last_ms, skip, on_status, misses FROM monitors
             WHERE ?1 = 0 OR on_status = 1
             ORDER BY name COLLATE NOCASE, address",
        )?
        .query_map([i64::from(matches!(scope, Scope::Listed))], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let hidden = removed::hidden(db)?;
    let rows: Vec<MonitorRow> = rows
        .into_iter()
        .filter(|row| !hidden.contains(&row.0))
        .collect();
    let rows: Vec<MonitorRow> = match scope {
        Scope::Named(keys) => rows
            .into_iter()
            .filter(|row| keys.contains(&crate::content::body::status_key(&row.1)))
            .collect(),
        _ => rows,
    };
    let today = now.div_euclid(DAY);
    let mut found = Vec::new();
    for (address, name, up, since, last_ms, skip, on_status, misses) in rows {
        let days: Vec<(i64, i64, i64, i64)> = db
            .prepare(
                "SELECT day, checks, ups, total_ms FROM uptime_days WHERE address = ?1 AND day > ?2",
            )?
            .query_map((&address, today - YEAR_DAYS), |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let counts = |from_day: i64| {
            days.iter()
                .filter(|(day, ..)| *day > from_day)
                .fold((0, 0), |(u, c), (_, checks, ups, _)| (u + ups, c + checks))
        };
        let day_counts: (i64, i64) = if listed_only {
            (0, 0)
        } else {
            db.prepare(
                "SELECT COALESCE(SUM(up), 0), COUNT(*) FROM uptime_checks WHERE address = ?1 AND at > ?2",
            )?
            .query_row((&address, now - DAY), |row| Ok((row.get(0)?, row.get(1)?)))?
        };
        let (ups, total_ms) = days
            .iter()
            .filter(|(day, ..)| *day > today - 90)
            .fold((0, 0), |(u, t), (_, _, ups, ms)| (u + ups, t + ms));
        let strip = (today - 89..=today)
            .map(|day| {
                days.iter()
                    .find(|(d, ..)| *d == day)
                    .filter(|(_, checks, ..)| *checks > 0)
                    .map(|(_, checks, ups, _)| *ups as f64 / *checks as f64)
            })
            .collect();
        let maintenance = in_maintenance.contains(&address);
        found.push(Monitor {
            address,
            name,
            up: if skip { None } else { up },
            since,
            last_ms,
            skip,
            maintenance,
            on_status,
            pending: !skip && up == Some(true) && misses > 0,
            day_counts,
            month_counts: counts(today - 30),
            quarter_counts: counts(today - 90),
            year_counts: counts(today - YEAR_DAYS),
            average_ms: (ups > 0).then(|| total_ms / ups),
            days: strip,
        });
    }
    Ok(found)
}

/// When each address was last asked, from the check history.
pub fn last_checks(db: &Connection) -> rusqlite::Result<Vec<(String, i64)>> {
    let mut newest = db.prepare("SELECT MAX(at) FROM uptime_checks WHERE address = ?1")?;
    let mut found = Vec::new();
    for address in checked_addresses(db)? {
        let at: Option<i64> = newest.query_row([&address], |row| row.get(0))?;
        found.extend(at.map(|at| (address, at)));
    }
    Ok(found)
}

/// Every address with results kept, in order. It steps through the index from
/// one address to the next: with 200 checks a week of results is two million
/// rows, and reading them all to find 200 addresses took seconds.
pub(crate) fn checked_addresses(db: &Connection) -> rusqlite::Result<Vec<String>> {
    db.prepare(
        "WITH RECURSIVE each(address) AS (
             SELECT MIN(address) FROM uptime_checks
             UNION ALL
             SELECT (SELECT MIN(next.address) FROM uptime_checks next
                      WHERE next.address > each.address)
               FROM each WHERE each.address IS NOT NULL)
         SELECT address FROM each WHERE address IS NOT NULL",
    )?
    .query_map([], |row| row.get(0))?
    .collect()
}

/// How many recent checks a monitor's heartbeat bar shows (Uptime Kuma's
/// dashboard bar; dissection K§7.2).
pub const BEATS_SHOWN: i64 = 48;
/// The response-time line: one point per this many seconds, over a day.
pub const SLOT_SECONDS: i64 = 900;

/// A time a listed check was down, found in the week of results kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Incident {
    pub name: String,
    pub since: i64,
    /// How long it was down, or `None` while it still is.
    pub seconds: Option<i64>,
}

/// The most incidents the status page lists.
pub const MOST_INCIDENTS: usize = 20;

/// Stretches the checks listed on the status page were down over the last
/// week, newest first. A stretch starts at a failed check and ends at the
/// next one that passed; checks in a maintenance time or paused are not
/// asked, so they leave no results to count.
pub fn past_incidents(db: &Connection, now: i64) -> rusqlite::Result<Vec<Incident>> {
    let since = now - 7 * 86_400;
    let mut found = Vec::new();
    let mut statement =
        db.prepare("SELECT at, up FROM uptime_checks WHERE address = ?1 AND at >= ?2 ORDER BY at")?;
    for monitor in listed(db, now)? {
        let mut down_since: Option<i64> = None;
        let rows = statement.query_map((&monitor.address, since), |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)? == 1))
        })?;
        for row in rows {
            let (at, up) = row?;
            match (down_since, up) {
                (None, false) => down_since = Some(at),
                (Some(start), true) => {
                    found.push(Incident {
                        name: monitor.name.clone(),
                        since: start,
                        seconds: Some(at - start),
                    });
                    down_since = None;
                }
                _ => {}
            }
        }
        if let Some(start) = down_since {
            found.push(Incident {
                name: monitor.name.clone(),
                since: start,
                seconds: None,
            });
        }
    }
    found.sort_by_key(|incident| std::cmp::Reverse(incident.since));
    found.truncate(MOST_INCIDENTS);
    Ok(found)
}

/// One check, as the heartbeat bar shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Beat {
    pub at: i64,
    pub up: bool,
    pub ms: Option<i64>,
}

/// The last [`BEATS_SHOWN`] checks of every address, oldest first.
pub fn recent_beats(db: &Connection) -> rusqlite::Result<Vec<(String, Vec<Beat>)>> {
    // Address by address, newest first: only the rows shown are read.
    let mut newest = db.prepare(
        "SELECT at, up, ms FROM uptime_checks WHERE address = ?1 ORDER BY at DESC LIMIT ?2",
    )?;
    let mut found = Vec::new();
    for address in checked_addresses(db)? {
        let mut beats: Vec<Beat> = newest
            .query_map((&address, BEATS_SHOWN), |row| {
                Ok(Beat {
                    at: row.get(0)?,
                    up: row.get::<_, i64>(1)? == 1,
                    ms: row.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        beats.reverse();
        found.push((address, beats));
    }
    Ok(found)
}

/// One address's checks of the last day, oldest first, with the few before it
/// that say how the day began.
pub fn day_beats(db: &Connection, address: &str, now: i64) -> rusqlite::Result<Vec<Beat>> {
    db.prepare("SELECT at, up, ms FROM uptime_checks WHERE address = ?1 AND at > ?2 ORDER BY at")?
        .query_map((address, now - DAY - 3_600), |row| {
            Ok(Beat {
                at: row.get(0)?,
                up: row.get::<_, i64>(1)? == 1,
                ms: row.get(2)?,
            })
        })?
        .collect()
}

/// One point of the response-time line: a [`SLOT_SECONDS`] slot's average
/// answer time (`None` when nothing answered) and whether any check in it
/// failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    pub start: i64,
    pub average_ms: Option<i64>,
    pub any_down: bool,
}

/// The last day of one address, slot by slot, oldest first, only the slots
/// that had checks.
pub fn day_slots(db: &Connection, address: &str, now: i64) -> rusqlite::Result<Vec<Slot>> {
    db.prepare(
        "SELECT at / ?3 AS slot, CAST(AVG(ms) AS INTEGER), MIN(up)
         FROM uptime_checks WHERE address = ?1 AND at > ?2
         GROUP BY slot ORDER BY slot",
    )?
    .query_map((address, now - DAY, SLOT_SECONDS), |row| {
        Ok(Slot {
            start: row.get::<_, i64>(0)? * SLOT_SECONDS,
            average_ms: row.get(1)?,
            any_down: row.get::<_, i64>(2)? == 0,
        })
    })?
    .collect()
}

/// Every address's last day, as [`day_slots`] gives one.
pub fn all_day_slots(db: &Connection, now: i64) -> rusqlite::Result<Vec<(String, Vec<Slot>)>> {
    let rows: Vec<(String, Slot)> = db
        .prepare(
            "SELECT address, at / ?2 AS slot, CAST(AVG(ms) AS INTEGER), MIN(up)
             FROM uptime_checks WHERE at > ?1
             GROUP BY address, slot ORDER BY address, slot",
        )?
        .query_map((now - DAY, SLOT_SECONDS), |row| {
            Ok((
                row.get(0)?,
                Slot {
                    start: row.get::<_, i64>(1)? * SLOT_SECONDS,
                    average_ms: row.get(2)?,
                    any_down: row.get::<_, i64>(3)? == 0,
                },
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut found: Vec<(String, Vec<Slot>)> = Vec::new();
    for (address, slot) in rows {
        match found.last_mut() {
            Some((last, slots)) if *last == address => slots.push(slot),
            _ => found.push((address, vec![slot])),
        }
    }
    Ok(found)
}

/// The response-time line's drawing box: a day across, the slowest answer
/// at the top.
pub const SPARK_VIEW_BOX: &str = "0 0 96 24";

/// The response-time line as SVG polyline points for [`SPARK_VIEW_BOX`]:
/// one point per answered slot, a day across ending `now`.
pub fn spark_points(slots: &[Slot], now: i64) -> String {
    let slowest = slots
        .iter()
        .filter_map(|slot| slot.average_ms)
        .max()
        .unwrap_or(1)
        .max(1);
    let start = now - DAY;
    let mut points = Vec::new();
    for slot in slots {
        if let Some(ms) = slot.average_ms {
            let x = ((slot.start - start).max(0) * 96 / DAY).min(96);
            let y = 23 - (ms * 22 / slowest).min(22);
            points.push(format!("{x},{y}"));
        }
    }
    points.join(" ")
}

/// The average of the day's answered slots, in milliseconds.
pub fn day_average(slots: &[Slot]) -> Option<i64> {
    let answered: Vec<i64> = slots.iter().filter_map(|slot| slot.average_ms).collect();
    (!answered.is_empty()).then(|| answered.iter().sum::<i64>() / answered.len() as i64)
}

/// When an address went up or down over the checks kept (a week), newest
/// first: each check whose state differs from the one before it.
pub fn changes(db: &Connection, address: &str) -> rusqlite::Result<Vec<Beat>> {
    let all: Vec<Beat> = db
        .prepare("SELECT at, up, ms FROM uptime_checks WHERE address = ?1 ORDER BY at")?
        .query_map([address], |row| {
            Ok(Beat {
                at: row.get(0)?,
                up: row.get::<_, i64>(1)? == 1,
                ms: row.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut found: Vec<Beat> = all
        .windows(2)
        .filter(|pair| pair[0].up != pair[1].up)
        .map(|pair| pair[1])
        .collect();
    if let Some(first) = all.first() {
        found.insert(0, *first);
    }
    found.reverse();
    Ok(found)
}

/// Why the check of `address` made at `at` failed, if it did and that was
/// kept (checks made before 0.0.5 have no reason).
pub fn reason_at(db: &Connection, address: &str, at: i64) -> rusqlite::Result<Option<why::Why>> {
    let code: Option<Option<String>> = db
        .query_row(
            "SELECT reason FROM uptime_checks WHERE address = ?1 AND at = ?2 AND up = 0 LIMIT 1",
            (address, at),
            |row| row.get(0),
        )
        .optional()?;
    Ok(code.flatten().as_deref().and_then(why::Why::parse))
}

/// Every monitor, by name.
pub fn monitors(db: &Connection, now: i64) -> rusqlite::Result<Vec<Monitor>> {
    read_monitors(db, now, Scope::All)
}

/// The monitors listed on the status page only.
pub fn listed(db: &Connection, now: i64) -> rusqlite::Result<Vec<Monitor>> {
    read_monitors(db, now, Scope::Listed)
}

/// How many monitors are down, as the Status page counts them (paused ones
/// are neither up nor down): the menu turns Status red with this number.
pub fn down_count(db: &Connection) -> rusqlite::Result<usize> {
    let count: i64 = db.query_row(
        "SELECT COUNT(*) FROM monitors WHERE up = 0 AND skip = 0",
        [],
        |row| row.get(0),
    )?;
    Ok(usize::try_from(count).unwrap_or(0))
}

/// A monitor not found by the round for this long no longer has a source.
pub const GONE_AFTER: i64 = 2 * 3600;

/// A monitor a page's status line asks for.
#[derive(Debug, Clone, PartialEq)]
pub struct Named {
    pub monitor: Monitor,
    /// Not seen by a round for over [`GONE_AFTER`]: its source is gone.
    pub gone: bool,
}

/// The monitors whose name matches one of `keys` (see
/// [`crate::content::body::status_key`]), for pages' status lines. Only
/// those are read, and without the day counts. A name two monitors share
/// returns both, so the caller can tell it is not unique.
pub fn named(db: &Connection, keys: &[String], now: i64) -> rusqlite::Result<Vec<Named>> {
    if keys.is_empty() {
        return Ok(Vec::new());
    }
    let mut found = Vec::new();
    for monitor in read_monitors(db, now, Scope::Named(keys))? {
        let seen: Option<i64> = db
            .prepare("SELECT seen_at FROM monitors WHERE address = ?1")?
            .query_row([&monitor.address], |row| row.get(0))
            .optional()?;
        let gone = seen.is_some_and(|at| now - at > GONE_AFTER);
        found.push(Named { monitor, gone });
    }
    Ok(found)
}

/// How a page's status mark is told in the activity log.
pub fn page_mark_entry(name: &str, page_slug: &str) -> String {
    format!("{name} on page {page_slug}")
}

/// Saves an admin's choices for one monitor. A monitor no longer checked
/// shows no light rather than its last one for ever (review, 2026-11-18).
pub fn set_choices(
    db: &Connection,
    address: &str,
    name: &str,
    skip: bool,
    on_status: bool,
) -> rusqlite::Result<bool> {
    let changed = db.execute(
        "UPDATE monitors SET name = ?1, skip = ?2, on_status = ?3,
             up = CASE WHEN ?2 = 1 THEN NULL ELSE up END,
             misses = CASE WHEN ?2 = 1 THEN 0 ELSE misses END
         WHERE address = ?4",
        (name, i64::from(skip), i64::from(on_status), address),
    )? == 1;
    if changed {
        tile_lights(db, jiff::Timestamp::now().as_second())?;
        crate::boards::apps::lights(db, jiff::Timestamp::now().as_second())?;
    }
    Ok(changed)
}

/// Pauses or resumes these checks and nothing else about them (#521, task 4).
/// A paused check shows no light and counts no misses; a resumed one is
/// asked at the next round. The names of those whose state changed. The
/// dashboards' lights follow once, after the last: working them out reads
/// every app and tile.
pub fn set_paused(
    db: &Connection,
    addresses: &[String],
    paused: bool,
) -> rusqlite::Result<Vec<String>> {
    let mut changed = Vec::new();
    for address in addresses {
        let name: Option<String> = db
            .query_row(
                "SELECT name FROM monitors WHERE address = ?1 AND skip != ?2",
                (address, i64::from(paused)),
                |row| row.get(0),
            )
            .optional()?;
        let Some(name) = name else {
            continue;
        };
        db.execute(
            "UPDATE monitors SET skip = ?2,
                 up = CASE WHEN ?2 = 1 THEN NULL ELSE up END,
                 misses = CASE WHEN ?2 = 1 THEN 0 ELSE misses END
             WHERE address = ?1",
            (address, i64::from(paused)),
        )?;
        changed.push(name);
    }
    if !changed.is_empty() {
        let now = jiff::Timestamp::now().as_second();
        tile_lights(db, now)?;
        crate::boards::apps::lights(db, now)?;
    }
    Ok(changed)
}

/// Taken for the length of a round, so rounds never overlap.
static ROUND: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// One round: every address checked (at most [`AT_ONCE`] at a time), then
/// recorded, and the tile lights set from it.
pub async fn check_all(db: &Db, online: bool, now: i64) {
    check_round(db, online, now, false).await;
}

/// One round: every address (`only_due` false, as "Check everything now"),
/// or only those whose own interval has passed and those pending (the
/// minute loop; U2).
pub async fn check_round(db: &Db, online: bool, now: i64, only_due: bool) {
    // One round at a time: the minute loop's and one started by hand never
    // overlap (review, 2026-11-25).
    let _turn = ROUND.lock().await;
    let found = match db.read(move |db| targets(db, online)).await {
        Ok(found) => found,
        Err(error) => {
            eprintln!("Bottleship could not list what to check: {error}");
            return;
        }
    };
    // Paused ones, and the ones in a maintenance time now.
    let skipped: Vec<String> = db
        .read(move |db| {
            let mut paused: Vec<String> = db
                .prepare("SELECT address FROM monitors WHERE skip = 1")?
                .query_map([], |row| row.get(0))?
                .collect::<Result<_, _>>()?;
            paused.extend(maintenance::active_addresses(db, now)?);
            Ok(paused)
        })
        .await
        .unwrap_or_default();
    let not_due: Vec<String> = if only_due {
        db.read(move |db| {
            Ok(timing::all(db)?
                .into_iter()
                .filter(|(_, seen)| !seen.is_due(now))
                .map(|(address, _)| address)
                .collect())
        })
        .await
        .unwrap_or_default()
    } else {
        Vec::new()
    };
    let turns = std::sync::Arc::new(tokio::sync::Semaphore::new(AT_ONCE));
    let mut checks = tokio::task::JoinSet::new();
    for target in found
        .iter()
        .filter(|target| !skipped.contains(&target.address) && !not_due.contains(&target.address))
        .cloned()
    {
        let turns = std::sync::Arc::clone(&turns);
        checks.spawn(async move {
            let _turn = turns.acquire_owned().await.ok();
            let (answered, ms, why) = check_why(&target).await;
            // Upside down (U2): an answer means down, no answer means up.
            let up = answered != target.timing.upside_down;
            let why = match (up, answered) {
                (true, _) => None,
                (false, true) => Some(why::Why::Answered),
                (false, false) => why,
            };
            (target, up, if up { ms } else { None }, why)
        });
    }
    let asked_addresses: Vec<String> = found
        .iter()
        .filter(|target| target.address.starts_with("https://"))
        .map(|target| target.address.clone())
        .collect();
    let mut results = Vec::new();
    while let Some(result) = checks.join_next().await {
        if let Ok(result) = result {
            results.push(result);
        }
    }
    if let Err(error) = db
        .call(move |db| {
            let transaction = db.transaction()?;
            record_why(&transaction, &results, now)?;
            still_seen(&transaction, &found, now)?;
            tile_lights(&transaction, now)?;
            crate::boards::apps::lights(&transaction, now)?;
            transaction.commit()
        })
        .await
    {
        eprintln!("Bottleship could not record its uptime checks: {error}");
    }
    // Certificate dates, at most once a day per check, in the background;
    // only of addresses this round was allowed to ask.
    let asked: Vec<String> = asked_addresses;
    tokio::spawn(certificates::refresh(db.clone(), now, asked));
}

static WAKE: tokio::sync::Notify = tokio::sync::Notify::const_new();

/// The shortest time between two rounds when [`check_soon`] asks for one.
const SOONEST: std::time::Duration = std::time::Duration::from_secs(10);

/// How long an early round waits for the save that asked for it to commit.
const SETTLE: std::time::Duration = std::time::Duration::from_secs(1);

/// Checks soon, not at the next minute: a new app's light shows at once
/// (#289). Asked for more often, the rounds are still 10 seconds apart.
pub fn check_soon() {
    WAKE.notify_one();
}

/// Runs for as long as Bottleship does: a round straight away, then every
/// minute, and soon after [`check_soon`]; history tidied hourly.
pub async fn keep_checking(db: Db, caddy: crate::caddy::Caddy) {
    let mut round: u64 = 0;
    let mut every_minute = tokio::time::interval(EVERY);
    every_minute.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut last_round = tokio::time::Instant::now();
    loop {
        let early = tokio::select! {
            _ = every_minute.tick() => false,
            () = WAKE.notified() => true,
        };
        // Never two rounds within SOONEST, whichever woke this one. An early
        // wake also gives the save that asked for it a moment to commit (the
        // callers ask from inside their transaction), and restarts the minute.
        let mut start = last_round + SOONEST;
        if early {
            start = start.max(tokio::time::Instant::now() + SETTLE);
        }
        tokio::time::sleep_until(start).await;
        if early {
            every_minute.reset();
        }
        last_round = tokio::time::Instant::now();
        let online = caddy
            .settings()
            .await
            .ok()
            .and_then(|settings| settings.domain)
            .is_some();
        let now = jiff::Timestamp::now().as_second();
        check_round(&db, online, now, true).await;
        if let Err(error) = db.call(move |db| slow::look(db, now)).await {
            eprintln!("Bottleship could not look for slow apps: {error}");
        }
        if let Err(error) = db.call(move |db| heartbeats::check(db, now)).await {
            eprintln!("Bottleship could not check its heartbeats: {error}");
        }
        // Early rounds don't count towards the hourly tidy.
        if early {
            continue;
        }
        if round.is_multiple_of(60)
            && let Err(error) = db.call(move |db| tidy(db, now)).await
        {
            eprintln!("Bottleship could not tidy its uptime history: {error}");
        }
        round += 1;
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn beats_slots_and_changes_come_from_the_checks() -> Result<(), Box<dyn std::error::Error>> {
        let mut db = Connection::open_in_memory()?;
        crate::db::migrate(&mut db)?;
        let now = 1_000_000_000;
        for n in 0..60_i64 {
            let up = !(20..23).contains(&n);
            db.execute(
                "INSERT INTO uptime_checks (address, at, up, ms) VALUES ('http://a', ?1, ?2, ?3)",
                (now - (60 - n) * 60, i64::from(up), up.then_some(10 + n)),
            )?;
        }
        let beats = recent_beats(&db)?;
        assert_eq!(beats.len(), 1);
        assert_eq!(beats[0].1.len(), BEATS_SHOWN as usize, "only the last ones");
        assert!(
            beats[0].1.windows(2).all(|pair| pair[0].at < pair[1].at),
            "oldest first"
        );
        let slots = day_slots(&db, "http://a", now)?;
        assert!(slots.iter().any(|slot| slot.any_down));
        assert!(slots.iter().all(|slot| slot.start % SLOT_SECONDS == 0));
        assert_eq!(all_day_slots(&db, now)?[0].1, slots);
        let changes = changes(&db, "http://a")?;
        // Newest first: back up at 23, down at 20, and the first check.
        assert_eq!(changes.len(), 3);
        assert!(changes[0].up && !changes[1].up && changes[2].up);
        Ok(())
    }

    #[test]
    fn each_address_has_its_own_newest_results() -> Result<(), Box<dyn std::error::Error>> {
        let mut db = Connection::open_in_memory()?;
        crate::db::migrate(&mut db)?;
        assert!(recent_beats(&db)?.is_empty() && last_checks(&db)?.is_empty());
        for (address, results) in [("http://a", 3), ("http://b", 60), ("http://c/x", 1)] {
            for n in 0..results {
                db.execute(
                    "INSERT INTO uptime_checks (address, at, up, ms) VALUES (?1, ?2, 1, ?3)",
                    (address, 1_000 + n * 60, n),
                )?;
            }
        }
        let beats = recent_beats(&db)?;
        let counts: Vec<(&str, usize)> = beats
            .iter()
            .map(|(address, beats)| (address.as_str(), beats.len()))
            .collect();
        let shown = usize::try_from(BEATS_SHOWN)?;
        assert_eq!(
            counts,
            [("http://a", 3), ("http://b", shown), ("http://c/x", 1)]
        );
        assert_eq!(beats[1].1.last().map(|beat| beat.at), Some(1_000 + 59 * 60));
        let last = last_checks(&db)?;
        assert_eq!(last[0], ("http://a".to_string(), 1_120));
        assert_eq!(last[1], ("http://b".to_string(), 1_000 + 59 * 60));
        assert_eq!(last.len(), 3);
        Ok(())
    }

    #[test]
    fn past_incidents_are_the_stretches_a_listed_check_was_down()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut db = Connection::open_in_memory()?;
        crate::db::migrate(&mut db)?;
        let now = 1_000_000_000;
        db.execute(
            "INSERT INTO monitors (address, name, up, on_status, seen_at) VALUES
             ('http://a', 'Shop', 0, 1, ?1), ('http://b', 'Secret', 1, 0, ?1)",
            [now],
        )?;
        let results = [
            ("http://a", 100, 1),
            ("http://a", 160, 0),
            ("http://a", 220, 0),
            ("http://a", 280, 1),
            ("http://a", 600, 0),
            ("http://b", 160, 0),
            ("http://b", 220, 1),
        ];
        for (address, at, up) in results {
            db.execute(
                "INSERT INTO uptime_checks (address, at, up) VALUES (?1, ?2, ?3)",
                (address, now - 1000 + at, up),
            )?;
        }
        db.execute(
            "INSERT INTO uptime_checks (address, at, up) VALUES ('http://a', ?1, 0)",
            [now - 8 * 86_400],
        )?;
        let found = past_incidents(&db, now)?;
        // Newest first: the one still going, then the one that ended. The
        // unlisted check and the stretch older than a week are not there.
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!((found[0].name.as_str(), found[0].seconds), ("Shop", None));
        assert_eq!(found[1].seconds, Some(120));
        Ok(())
    }

    #[tokio::test]
    async fn check_soon_wakes_the_rounds_at_most_every_ten_seconds() {
        // Asked for before the loop waits: the wait ends at once (#289).
        check_soon();
        let woke =
            tokio::time::timeout(std::time::Duration::from_millis(200), WAKE.notified()).await;
        assert!(woke.is_ok());
        assert_eq!(SOONEST, std::time::Duration::from_secs(10));
    }

    #[tokio::test]
    async fn a_health_page_that_moved_is_asked_at_its_other_address() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut seen = [0u8; 1024];
                let read = stream.read(&mut seen).await.unwrap();
                let asked = String::from_utf8_lossy(&seen[..read]);
                let status = if asked.starts_with("GET /api/4/status ") {
                    "200 OK"
                } else {
                    "404 Not Found"
                };
                let answer = format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\n\r\n");
                stream.write_all(answer.as_bytes()).await.unwrap();
                stream.shutdown().await.unwrap();
            }
        });
        let mut target = Target {
            address: format!("http://127.0.0.1:{port}"),
            name: "Glances".into(),
            trusted: None,
            health: Some(health::Health {
                path: "/status".into(),
                expect: None,
                or_path: Some("/api/4/status".into()),
            }),
            timing: Default::default(),
            exact: false,
            login: None,
        };
        assert!(check(&target).await.0);
        // Without the other address, "not found" is down.
        target.health = Some(health::Health {
            path: "/status".into(),
            expect: None,
            or_path: None,
        });
        assert!(!check(&target).await.0);
    }

    #[test]
    fn durations_are_words() {
        assert_eq!(duration_words(86_400), "1 day");
        assert_eq!(duration_words(2 * 86_400 + 4 * 3_600), "2 days 4 hours");
        assert_eq!(duration_words(30 * 60), "30 minutes");
        assert_eq!(duration_words(3_600 + 1), "1 hour");
        assert_eq!(duration_words(90), "1 minute 30 seconds");
        assert_eq!(duration_words(0), "0 seconds");
        assert_eq!(duration_words(59), "59 seconds");
        assert_eq!(duration_words(86_399), "23 hours 59 minutes");
        assert_eq!(duration_words(-5), "0 seconds");
    }

    #[test]
    fn percentages_come_from_the_counts_and_tiles_from_their_machine() {
        assert_eq!(percent_text(57, 100), "57.00%");
        assert_eq!(percent_text(1, 3), "33.33%");
        assert_eq!(percent_text(0, 0), "–");
        assert_eq!(
            front_page("http://jellyfin:8096/web/#/home.html").as_deref(),
            Some("http://jellyfin:8096")
        );
        assert_eq!(
            front_page("https://pve:8006").as_deref(),
            Some("https://pve:8006")
        );
        assert_eq!(
            front_page("http://[fd00::5]/x").as_deref(),
            Some("http://[fd00::5]:80")
        );
    }

    #[test]
    fn down_takes_two_misses_and_up_one_answer() {
        assert_eq!(next_state(None, 0, true), (Some(true), 0, Change::None));
        assert_eq!(
            next_state(Some(true), 0, false),
            (Some(true), 1, Change::None)
        );
        assert_eq!(
            next_state(Some(true), 1, false),
            (Some(false), 2, Change::WentDown)
        );
        assert_eq!(
            next_state(Some(false), 2, false),
            (Some(false), 3, Change::None)
        );
        assert_eq!(
            next_state(Some(false), 3, true),
            (Some(true), 0, Change::CameUp)
        );
        // Down at the first check is told (U3); up at the first check is not.
        assert_eq!(
            next_state(None, 1, false),
            (Some(false), 2, Change::WentDown)
        );
        assert_eq!(
            next_state(None, 0, false),
            (None, 1, Change::None),
            "one miss of two: still pending"
        );
        assert_eq!(
            next_state_with(None, 0, false, 1),
            (Some(false), 1, Change::WentDown)
        );
        // A monitor's own retries (U2): none, down at the first miss; three,
        // pending through three misses, down at the fourth.
        assert_eq!(
            next_state_with(Some(true), 0, false, 1),
            (Some(false), 1, Change::WentDown)
        );
        assert_eq!(
            next_state_with(Some(true), 2, false, 4),
            (Some(true), 3, Change::None)
        );
        assert_eq!(
            next_state_with(Some(true), 3, false, 4),
            (Some(false), 4, Change::WentDown)
        );
    }

    fn db() -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        db
    }

    fn target(address: &str, name: &str) -> Target {
        Target {
            address: address.into(),
            name: name.into(),
            trusted: None,
            health: None,
            timing: timing::Timing::default(),
            exact: false,
            login: None,
        }
    }

    fn round(db: &Connection, up: bool, now: i64) {
        record(
            db,
            &[(target("http://app:80", "App"), up, up.then_some(5))],
            now,
        )
        .unwrap();
    }

    fn told(db: &Connection) -> Vec<String> {
        let found = db
            .prepare("SELECT kind FROM event_outbox ORDER BY id")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<Vec<String>, _>>()
            .unwrap();
        db.execute("DELETE FROM event_outbox", []).unwrap();
        found
    }

    #[test]
    fn a_flap_down_up_down_is_told_every_time() {
        let db = db();
        round(&db, true, 100);
        assert!(told(&db).is_empty(), "up at the first check is silent");
        for (n, up) in [(1, false), (2, false), (3, true), (4, false), (5, false)] {
            round(&db, up, 100 + n * 60);
        }
        assert_eq!(told(&db), ["app_down", "app_up", "app_down"]);
    }

    #[test]
    fn down_at_the_first_check_is_told_with_the_monitors_address() {
        let db = db();
        round(&db, false, 100);
        assert!(told(&db).is_empty(), "one miss is pending");
        round(&db, false, 160);
        let (kind, address): (String, Option<String>) = db
            .query_row("SELECT kind, address FROM event_outbox", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        assert_eq!(
            (kind.as_str(), address.as_deref()),
            ("app_down", Some("http://app:80"))
        );
    }

    #[test]
    fn it_tells_again_while_down_every_resend_every_misses() {
        let db = db();
        round(&db, true, 100);
        round(&db, false, 160);
        db.execute("UPDATE monitors SET resend_every = 3", [])
            .unwrap();
        // Down at miss 2; again at misses 5, 8 and 11.
        round(&db, false, 220);
        let mut found = told(&db);
        for n in 3..=11 {
            round(&db, false, 220 + n * 60);
            found.extend(told(&db));
        }
        assert_eq!(
            found,
            [
                "app_down",
                "app_still_down",
                "app_still_down",
                "app_still_down"
            ]
        );
    }

    #[test]
    fn resend_every_zero_never_tells_again() {
        let db = db();
        round(&db, true, 100);
        for n in 1..=20 {
            round(&db, false, 100 + n * 60);
        }
        assert_eq!(told(&db), ["app_down"]);
    }

    #[test]
    fn a_skipped_monitor_never_resends() {
        let db = db();
        round(&db, true, 100);
        round(&db, false, 160);
        round(&db, false, 220);
        told(&db);
        db.execute("UPDATE monitors SET resend_every = 1", [])
            .unwrap();
        set_choices(&db, "http://app:80", "App", true, false).unwrap();
        for n in 3..=10 {
            round(&db, false, 220 + n * 60);
        }
        assert!(told(&db).is_empty());
    }

    #[test]
    fn unskipping_a_monitor_that_is_down_tells_it() {
        let db = db();
        round(&db, true, 100);
        round(&db, false, 160);
        round(&db, false, 220);
        told(&db);
        set_choices(&db, "http://app:80", "App", true, false).unwrap();
        set_choices(&db, "http://app:80", "App", false, false).unwrap();
        round(&db, false, 280);
        assert!(told(&db).is_empty(), "pending again");
        round(&db, false, 340);
        assert_eq!(told(&db), ["app_down"]);
    }

    #[test]
    fn a_check_still_down_when_maintenance_ends_tells_it_then() {
        let db = db();
        round(&db, true, 100);
        let draft = maintenance::Draft {
            name: "Move".into(),
            weekly: false,
            starts_at: Some(150),
            ends_at: Some(300),
            weekdays: 0,
            start_minute: 0,
            length_minutes: 0,
        };
        maintenance::add(&db, &draft, &["http://app:80".to_string()], &[])
            .unwrap()
            .unwrap();
        // During it the round skips the check, so nothing is recorded or told.
        assert!(
            maintenance::active_addresses(&db, 200)
                .unwrap()
                .contains("http://app:80")
        );
        assert!(told(&db).is_empty());
        // When it ends the check is asked again; still down, it is told at
        // the second miss, as any check is.
        assert!(maintenance::active_addresses(&db, 301).unwrap().is_empty());
        round(&db, false, 360);
        assert!(told(&db).is_empty(), "the first miss is a retry");
        round(&db, false, 420);
        assert_eq!(told(&db), ["app_down"]);
    }

    #[test]
    fn tidy_keeps_a_week_of_checks() {
        let db = db();
        let now = 100 * DAY;
        for (days_ago, up) in [(1, 1), (6, 1), (8, 0)] {
            db.execute(
                "INSERT INTO uptime_checks (address, at, up) VALUES ('http://a', ?1, ?2)",
                (now - days_ago * DAY, up),
            )
            .unwrap();
        }
        tidy(&db, now).unwrap();
        let left: Vec<i64> = db
            .prepare("SELECT at FROM uptime_checks ORDER BY at")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(left, [now - 6 * DAY, now - DAY]);
    }

    #[test]
    fn tidy_removes_the_places_a_monitor_chose() {
        let db = db();
        round(&db, true, 100);
        let place = crate::alerts::add(
            &db,
            &crate::alerts::Destination::Email {
                to: "a@example.com".into(),
            },
            &[crate::events::EventKind::AppDown],
            1,
        )
        .unwrap();
        assert!(crate::alerts::monitors::set_places(&db, "http://app:80", &[place]).unwrap());
        tidy(&db, 100 + 31 * DAY).unwrap();
        let rows: i64 = db
            .query_row("SELECT count(*) FROM monitor_alert_places", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(rows, 0);
    }
}

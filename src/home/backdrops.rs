//! Home backdrops (#461): artwork from the Jellyfin and Plex libraries the
//! admin ticked on Settings -> Homepage, for the Sign in template.
//!
//! Bottleship fetches a few pictures once a day through the app connection
//! (with its key, at its address, never following a redirect), lets the
//! server make them screen-sized, checks each is a real JPEG, PNG or WebP of
//! sensible size, and serves them itself at `/home-backdrops/1` to
//! `/home-backdrops/6`. A visitor's browser never contacts Jellyfin or Plex,
//! and none of their addresses or keys reach a page.

use std::time::Duration;

use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;

use crate::auth::WidgetSealer;
use crate::db::{Db, DbError};
use crate::hub_site::HubSiteId;
use crate::widgets::apps::Target;

/// How many backdrops a site keeps (the template shows them in turn).
pub const SLOTS: usize = crate::home::templates::SLIDES;

/// The most one backdrop may weigh.
pub const MAX_BYTES: usize = 1_500_000;

/// How often the backdrops are fetched again.
const REFRESH_EVERY: i64 = 24 * 60 * 60;

/// How long one request may take.
const WAIT: Duration = Duration::from_secs(15);

/// How long listing libraries may take: the Homepage screen waits for it.
const LIST_WAIT: Duration = Duration::from_secs(5);

/// The most a library list or an item list may weigh.
const MAX_LIST_BYTES: usize = 4_000_000;

/// How many items each library offers to choose from.
const PER_LIBRARY: usize = 40;

/// The width asked for: big enough for a screen, small enough to send.
const WIDTH: u32 = 1920;

/// Which app a connection is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Jellyfin,
    Plex,
}

impl Kind {
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "jellyfin" => Some(Self::Jellyfin),
            "plex" => Some(Self::Plex),
            _ => None,
        }
    }

    /// How the key is sent (as the integrations send it).
    fn headers(self, key: &str) -> Vec<(String, String)> {
        let mut headers = vec![("Accept".to_string(), "application/json".to_string())];
        match self {
            Self::Jellyfin => headers.push((
                "Authorization".to_string(),
                format!("MediaBrowser Token=\"{key}\""),
            )),
            Self::Plex => headers.push(("X-Plex-Token".to_string(), key.to_string())),
        }
        headers
    }
}

/// A library one of the connections offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Library {
    pub connection: i64,
    pub connection_name: String,
    pub id: String,
    pub name: String,
}

impl Library {
    /// How the Homepage screen names it: the library, then its connection.
    pub fn label(&self) -> String {
        if self.connection_name.is_empty() {
            self.name.clone()
        } else {
            format!("{} ({})", self.name, self.connection_name)
        }
    }
}

/// A connection that couldn't list its libraries, by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreachable {
    pub connection_name: String,
}

/// A Jellyfin or Plex connection, ready to ask.
struct Reach {
    id: i64,
    name: String,
    kind: Kind,
    target: Target,
    key: String,
}

/// Every Jellyfin and Plex connection with a key that opens.
fn reachable(db: &Connection, sealer: &WidgetSealer) -> rusqlite::Result<Vec<Reach>> {
    let rows: Vec<(i64, String, String)> = db
        .prepare(
            "SELECT id, name, kind FROM app_connections
             WHERE kind IN ('jellyfin', 'plex') ORDER BY name",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut found = Vec::new();
    for (id, name, kind) in rows {
        let Some(kind) = Kind::from_key(&kind) else {
            continue;
        };
        if let Some((target, Ok(Some(key)))) = crate::connections::target(db, sealer, id)? {
            found.push(Reach {
                id,
                name,
                kind,
                target,
                key,
            });
        }
    }
    Ok(found)
}

/// `path` from the connection, as JSON.
async fn json(reach: &Reach, path: &str, wait: Duration) -> Option<Value> {
    let headers = reach.kind.headers(&reach.key);
    let refs: Vec<(&str, &str)> = headers
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    let got = crate::fetch::download(
        &reach.target.address,
        path,
        &refs,
        MAX_LIST_BYTES,
        reach.target.trusted.as_deref(),
        wait,
    )
    .await
    .ok()?;
    match got {
        crate::fetch::Downloaded {
            status: 200,
            body: Some(body),
            ..
        } => serde_json::from_slice(&body).ok(),
        _ => None,
    }
}

/// The libraries of a Jellyfin answer to `/Library/MediaFolders`.
fn jellyfin_libraries(answer: &Value) -> Vec<(String, String)> {
    answer
        .get("Items")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    Some((
                        item.get("Id")?.as_str()?.to_string(),
                        item.get("Name")?.as_str()?.to_string(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The libraries of a Plex answer to `/library/sections`.
fn plex_libraries(answer: &Value) -> Vec<(String, String)> {
    answer
        .pointer("/MediaContainer/Directory")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let key = match item.get("key")? {
                        Value::String(key) => key.clone(),
                        Value::Number(key) => key.to_string(),
                        _ => return None,
                    };
                    Some((key, item.get("title")?.as_str()?.to_string()))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// A library id or name fit to keep: short, and an id only of plain
/// characters (it goes into an address).
fn fits(id: &str, name: &str) -> bool {
    !id.is_empty()
        && id.len() <= 100
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        && !name.trim().is_empty()
        && name.chars().count() <= 200
}

/// Every library the Jellyfin and Plex connections offer, and the
/// connections that didn't answer. Asked when the Homepage screen opens.
pub async fn libraries(
    db: &Db,
    sealer: &WidgetSealer,
) -> Result<(Vec<Library>, Vec<Unreachable>), DbError> {
    let sealer = sealer.clone();
    let reaches = db.read(move |db| reachable(db, &sealer)).await?;
    let mut found = Vec::new();
    let mut unreachable = Vec::new();
    for reach in &reaches {
        let listed = match reach.kind {
            Kind::Jellyfin => json(reach, "/Library/MediaFolders", LIST_WAIT)
                .await
                .map(|answer| jellyfin_libraries(&answer)),
            Kind::Plex => json(reach, "/library/sections", LIST_WAIT)
                .await
                .map(|answer| plex_libraries(&answer)),
        };
        match listed {
            None => unreachable.push(Unreachable {
                connection_name: reach.name.clone(),
            }),
            Some(listed) => {
                for (id, name) in listed {
                    if fits(&id, &name) {
                        found.push(Library {
                            connection: reach.id,
                            connection_name: reach.name.clone(),
                            id,
                            name,
                        });
                    }
                }
            }
        }
    }
    Ok((found, unreachable))
}

/// The ticked libraries: connection, library id and name.
pub fn chosen(db: &Connection, site: HubSiteId) -> rusqlite::Result<Vec<(i64, String, String)>> {
    db.prepare(
        "SELECT connection_id, library, name FROM home_backdrop_sources
         WHERE hub_site_id = ?1 ORDER BY name, library",
    )?
    .query_map([site.get()], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?))
    })?
    .collect()
}

/// Ticks exactly `libraries` (each checked against what the connections
/// offer by the caller). With none, the backdrops go too.
pub fn choose(db: &mut Connection, site: HubSiteId, libraries: &[Library]) -> rusqlite::Result<()> {
    let transaction = db.transaction()?;
    let mut before: Vec<(i64, String)> = transaction
        .prepare("SELECT connection_id, library FROM home_backdrop_sources WHERE hub_site_id = ?1")?
        .query_map([site.get()], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    before.sort();
    let mut after: Vec<(i64, String)> = libraries
        .iter()
        .map(|library| (library.connection, library.id.clone()))
        .collect();
    after.sort();
    after.dedup();
    transaction.execute(
        "DELETE FROM home_backdrop_sources WHERE hub_site_id = ?1",
        [site.get()],
    )?;
    for library in libraries {
        transaction.execute(
            "INSERT OR IGNORE INTO home_backdrop_sources (hub_site_id, connection_id, library, name)
             VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![site.get(), library.connection, library.id, library.name],
        )?;
    }
    // Pictures from libraries no longer ticked aren't shown again, even
    // if the new ones can't be read yet (review, 2026-12-04).
    if before != after {
        transaction.execute(
            "DELETE FROM home_backdrops WHERE hub_site_id = ?1",
            [site.get()],
        )?;
    }
    transaction.commit()
}

/// The backdrop for `slot` (1 to [`SLOTS`]): its kind and bytes. With
/// fewer pictures than slots, the slots take turns over those there are,
/// so the slideshow never fades to nothing.
pub fn stored(
    db: &Connection,
    site: HubSiteId,
    slot: i64,
) -> rusqlite::Result<Option<(String, Vec<u8>)>> {
    let (kept, _) = count(db, site)?;
    if kept == 0 || !(1..=SLOTS as i64).contains(&slot) {
        return Ok(None);
    }
    db.query_row(
        "SELECT kind, bytes FROM home_backdrops WHERE hub_site_id = ?1
         ORDER BY slot LIMIT 1 OFFSET ?2",
        (site.get(), (slot - 1) % kept),
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
}

/// How many backdrops a site has, and when they were fetched.
pub fn count(db: &Connection, site: HubSiteId) -> rusqlite::Result<(i64, Option<i64>)> {
    db.query_row(
        "SELECT count(*), max(fetched_at) FROM home_backdrops WHERE hub_site_id = ?1",
        [site.get()],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
}

/// Puts `pictures` in the slots, in order, in place of the old ones.
fn replace(
    db: &mut Connection,
    site: HubSiteId,
    pictures: &[(&'static str, Vec<u8>)],
    now: i64,
) -> rusqlite::Result<()> {
    let transaction = db.transaction()?;
    transaction.execute(
        "DELETE FROM home_backdrops WHERE hub_site_id = ?1",
        [site.get()],
    )?;
    // Everything unticked while these were fetched: keep nothing.
    let still: i64 = transaction.query_row(
        "SELECT count(*) FROM home_backdrop_sources WHERE hub_site_id = ?1",
        [site.get()],
        |row| row.get(0),
    )?;
    if still == 0 {
        return transaction.commit();
    }
    for (index, (kind, bytes)) in pictures.iter().take(SLOTS).enumerate() {
        transaction.execute(
            "INSERT INTO home_backdrops (hub_site_id, slot, kind, bytes, fetched_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![site.get(), index as i64 + 1, kind, bytes, now],
        )?;
    }
    transaction.commit()
}

/// Shuffles `items` in place, with the system's randomness. Left as it is
/// if there is none.
fn shuffle<T>(items: &mut [T]) {
    let mut random = vec![0u8; items.len() * 4];
    if getrandom::fill(&mut random).is_err() {
        return;
    }
    for index in (1..items.len()).rev() {
        let at = index * 4;
        let number =
            u32::from_le_bytes([random[at], random[at + 1], random[at + 2], random[at + 3]]);
        let other = (number as usize) % (index + 1);
        items.swap(index, other);
    }
}

/// The picture paths a library offers: one backdrop per film or series.
async fn candidates(reach: &Reach, library: &str) -> Vec<String> {
    match reach.kind {
        Kind::Jellyfin => {
            let path = format!(
                "/Items?ParentId={}&Recursive=true&IncludeItemTypes=Movie,Series&ImageTypes=Backdrop&SortBy=Random&Limit={PER_LIBRARY}",
                crate::integrations::template::encode(library)
            );
            let Some(answer) = json(reach, &path, WAIT).await else {
                return Vec::new();
            };
            answer
                .get("Items")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item.get("Id")?.as_str())
                        .filter(|id| fits(id, "x"))
                        .map(|id| {
                            format!("/Items/{id}/Images/Backdrop/0?maxWidth={WIDTH}&quality=80")
                        })
                        .collect()
                })
                .unwrap_or_default()
        }
        Kind::Plex => {
            let path = format!(
                "/library/sections/{}/all?X-Plex-Container-Start=0&X-Plex-Container-Size=300",
                crate::integrations::template::encode(library)
            );
            let Some(answer) = json(reach, &path, WAIT).await else {
                return Vec::new();
            };
            let mut found: Vec<String> = answer
                .pointer("/MediaContainer/Metadata")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item.get("art")?.as_str())
                        // Only the server's own artwork, by its path.
                        .filter(|art| art.starts_with('/') && art.len() <= 300)
                        .map(|art| {
                            format!(
                                "/photo/:/transcode?width={WIDTH}&height=1080&minSize=1&upscale=0&url={}",
                                crate::integrations::template::encode(art)
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            shuffle(&mut found);
            found.truncate(PER_LIBRARY);
            found
        }
    }
}

/// One picture, checked.
async fn picture(reach: &Reach, path: &str) -> Option<(&'static str, Vec<u8>)> {
    let mut headers = reach.kind.headers(&reach.key);
    headers.retain(|(name, _)| name != "Accept");
    headers.push((
        "Accept".to_string(),
        "image/webp,image/jpeg,image/png".to_string(),
    ));
    let refs: Vec<(&str, &str)> = headers
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    let got = crate::fetch::download(
        &reach.target.address,
        path,
        &refs,
        MAX_BYTES,
        reach.target.trusted.as_deref(),
        WAIT,
    )
    .await
    .ok()?;
    match got {
        crate::fetch::Downloaded {
            status: 200,
            body: Some(bytes),
            ..
        } => {
            let kind = crate::boards::line_pictures::kind_of(&bytes)?;
            (bytes.len() <= MAX_BYTES).then_some((kind, bytes))
        }
        _ => None,
    }
}

/// Fetches a fresh set of backdrops for `site` from its ticked libraries,
/// taking turns between them. Keeps the old set when nothing could be
/// fetched (a server switched off for the night shouldn't empty the page).
/// Returns how many it got.
pub async fn refresh(
    db: &Db,
    sealer: &WidgetSealer,
    site: HubSiteId,
    now: i64,
) -> Result<usize, DbError> {
    let sealer = sealer.clone();
    let (reaches, sources) = db
        .read(move |db| Ok((reachable(db, &sealer)?, chosen(db, site)?)))
        .await?;
    let mut lists: Vec<(usize, Vec<String>)> = Vec::new();
    for (connection, library, _) in &sources {
        let Some(at) = reaches.iter().position(|reach| reach.id == *connection) else {
            continue;
        };
        let found = candidates(&reaches[at], library).await;
        if !found.is_empty() {
            lists.push((at, found));
        }
    }
    shuffle(&mut lists);
    // Turn by turn: one from each library, then the next from each.
    let mut order: Vec<(usize, String)> = Vec::new();
    let longest = lists.iter().map(|(_, list)| list.len()).max().unwrap_or(0);
    for turn in 0..longest {
        for (at, list) in &lists {
            if let Some(path) = list.get(turn) {
                order.push((*at, path.clone()));
            }
        }
    }
    let mut pictures: Vec<(&'static str, Vec<u8>)> = Vec::new();
    // A few spare tries for pictures that fail.
    for (at, path) in order.iter().take(SLOTS * 2) {
        if pictures.len() >= SLOTS {
            break;
        }
        if let Some(found) = picture(&reaches[*at], path).await {
            pictures.push(found);
        }
    }
    let got = pictures.len();
    if got > 0 {
        db.call(move |db| replace(db, site, &pictures, now)).await?;
    }
    Ok(got)
}

/// [`refresh`] in the background, right after the admin saved the ticked
/// libraries, so the Homepage screen answers at once.
pub fn refresh_soon(db: Db, sealer: WidgetSealer, site: HubSiteId) {
    tokio::spawn(async move {
        if let Err(error) = refresh(&db, &sealer, site, crate::web::now()).await {
            eprintln!("Home backdrops: couldn't fetch new pictures: {error}");
        }
    });
}

/// Sites whose backdrops are due: some library ticked, and none fetched in
/// the last [`REFRESH_EVERY`].
fn due(db: &Connection, now: i64) -> rusqlite::Result<Vec<HubSiteId>> {
    db.prepare(
        "SELECT DISTINCT s.hub_site_id FROM home_backdrop_sources s
         WHERE NOT EXISTS (
             SELECT 1 FROM home_backdrops b
             WHERE b.hub_site_id = s.hub_site_id AND b.fetched_at > ?1
         )",
    )?
    .query_map([now - REFRESH_EVERY], |row| Ok(HubSiteId(row.get(0)?)))?
    .collect()
}

/// Runs for as long as Bottleship does: once an hour, fetches the backdrops
/// of sites that are due. A failed try waits for the next day like a good
/// one, so a server that is off isn't asked every hour.
pub async fn keep_fresh(db: Db, sealer: WidgetSealer) {
    let mut tried: std::collections::HashMap<i64, i64> = std::collections::HashMap::new();
    loop {
        tokio::time::sleep(Duration::from_secs(60)).await;
        let now = crate::web::now();
        match db.read(move |db| due(db, now)).await {
            Err(error) => eprintln!("Home backdrops: couldn't read what is due: {error}"),
            Ok(sites) => {
                for site in sites {
                    if tried
                        .get(&site.get())
                        .is_some_and(|at| now - at < REFRESH_EVERY)
                    {
                        continue;
                    }
                    tried.insert(site.get(), now);
                    if let Err(error) = refresh(&db, &sealer, site, now).await {
                        eprintln!("Home backdrops: couldn't fetch new pictures: {error}");
                    }
                }
            }
        }
        tokio::time::sleep(Duration::from_secs(59 * 60)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_lists_are_read_from_both_apps_and_odd_ids_are_left_out() {
        let jellyfin = serde_json::json!({"Items": [
            {"Id": "f137a2dd21bbc1b99aa5c0f6bf02a805", "Name": "Movies", "CollectionType": "movies"},
            {"Id": "../etc", "Name": "Odd"},
            {"Name": "No id"}
        ]});
        let listed: Vec<_> = jellyfin_libraries(&jellyfin)
            .into_iter()
            .filter(|(id, name)| fits(id, name))
            .collect();
        assert_eq!(
            listed,
            [(
                "f137a2dd21bbc1b99aa5c0f6bf02a805".to_string(),
                "Movies".to_string()
            )]
        );
        let plex = serde_json::json!({"MediaContainer": {"Directory": [
            {"key": "1", "title": "Films", "type": "movie"},
            {"key": 2, "title": "Shows", "type": "show"},
            {"key": "3", "title": "   "}
        ]}});
        let listed: Vec<_> = plex_libraries(&plex)
            .into_iter()
            .filter(|(id, name)| fits(id, name))
            .collect();
        assert_eq!(
            listed,
            [
                ("1".to_string(), "Films".to_string()),
                ("2".to_string(), "Shows".to_string())
            ]
        );
    }

    #[test]
    fn shuffling_keeps_every_item() {
        let mut items: Vec<u32> = (0..50).collect();
        shuffle(&mut items);
        let mut sorted = items.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, (0..50).collect::<Vec<_>>());
    }
}

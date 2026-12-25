//! Reading a Homarr 1.x database (`db.sqlite`) for the import (#261): its
//! boards as they are laid out, apps, integrations (never their keys) and
//! search engines. Checked with Homarr 1.x's schema of 53 migrations.
//!
//! The file is somebody's upload, so it is hostile until read: it is opened
//! in memory, read-only, with SQLite's defensive settings; it must hold real
//! tables by the names read here (a view or a virtual table by that name is
//! refused); every count and length is capped; and the work is cut short if
//! it takes too long. Only the columns named here are ever read. Accounts,
//! sessions, API keys and the tables of secrets are never opened.

use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::time::{Duration, Instant};

use rusqlite::config::DbConfig;
use rusqlite::limits::Limit;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, MAIN_DB, Row};
use serde_json::{Map, Value};

/// The biggest file read. Homarr keeps its icon list and uploaded pictures
/// in the same file (31 MB in a real one).
pub const MAX_BYTES: usize = 64 * 1024 * 1024;
const MAX_BOARDS: usize = 50;
const MAX_APPS: usize = 1_000;
const MAX_ITEMS: usize = 2_000;
const MAX_LAYOUTS: usize = 200;
const MAX_SECTIONS: usize = 1_000;
const MAX_PLACES: usize = 20_000;
const MAX_INTEGRATIONS: usize = 500;
const MAX_ENGINES: usize = 100;
/// Most integrations one item shows.
const MAX_PER_ITEM: usize = 20;
/// Longest text read from one column, in bytes: an item's options, and
/// everything else (a name, an address).
const MAX_OPTIONS: usize = 32 * 1024;
const MAX_LINE: usize = 2 * 1024;
/// The biggest value read (a picture), and all the pictures of one file.
const MAX_VALUE: i32 = 9 * 1024 * 1024;
const MAX_PICTURES: usize = 24 * 1024 * 1024;
const MAX_TIME: Duration = Duration::from_secs(10);

/// Why a database couldn't be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// Not an SQLite file, or a damaged one.
    NotADatabase,
    /// SQLite, but not Homarr 1.x's.
    NotHomarr,
    /// More in it than any Homarr has, or too slow to read.
    TooMuch,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct App {
    pub name: String,
    pub description: String,
    pub icon: String,
    pub address: String,
    pub ping: String,
}

/// An integration, without its keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Integration {
    /// Homarr's own id, which an item's options may name.
    pub id: String,
    pub name: String,
    pub kind: String,
    pub address: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Engine {
    pub name: String,
    pub keyword: String,
    pub template: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Mobile,
    Base,
    Custom,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub name: String,
    pub role: Role,
    pub columns: i64,
    pub breakpoint: i64,
    /// Columns of the side rails; 0 for none.
    pub left: i64,
    pub right: i64,
}

/// Which part of a board a section is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    LeftRail,
    Main,
    RightRail,
    /// A tab after the first (a root section in the main lane, by its turn).
    Tab,
    /// A box inside a tab or another box (`container`, or the old `dynamic`).
    Container,
    /// Anything else, such as an old category.
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub kind: String,
    pub part: Part,
    /// A tab's name, or a container's title.
    pub name: String,
    /// A container can be folded.
    pub collapsible: bool,
    /// A container's place in each layout, in its parent (#261).
    pub places: Vec<SectionPlace>,
    /// A container showing one card at a time (#583).
    pub deck: Option<Deck>,
}

/// Homarr's card deck: a container's `options.smart`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deck {
    pub rotate: bool,
    pub seconds: u16,
    pub cards: Vec<DeckCard>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeckCard {
    pub name: String,
    /// Homarr's ids for its items, until the items are read.
    ids: Vec<String>,
    /// Its items, by their place in the board's list.
    pub items: Vec<usize>,
}

/// The most cards read from one deck.
const MAX_CARDS: usize = 32;

/// The deck in a container's options, if it has one with cards.
fn deck_of(options: &Map<String, Value>) -> Option<Deck> {
    let smart = options.get("smart")?;
    let flag = |name: &str| smart.get(name).and_then(Value::as_bool);
    if flag("enabled") != Some(true) {
        return None;
    }
    let cards: Vec<DeckCard> = smart
        .get("states")?
        .as_array()?
        .iter()
        .take(MAX_CARDS)
        .map(|state| DeckCard {
            name: state
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .chars()
                .filter(|c| !c.is_control())
                .take(64)
                .collect(),
            ids: state
                .get("itemIds")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .take(128)
                .map(str::to_string)
                .collect(),
            items: Vec::new(),
        })
        .collect();
    if cards.is_empty() {
        return None;
    }
    // Older decks have no `rotate`, only the mode they ran in.
    let rotate = flag("rotate").unwrap_or_else(|| {
        matches!(
            smart.get("mode").and_then(Value::as_str),
            Some("timed" | "smart" | "hybrid")
        )
    });
    let seconds = smart
        .get("intervalSeconds")
        .and_then(Value::as_u64)
        .map_or(10, |seconds| seconds.clamp(3, 3600));
    Some(Deck {
        rotate,
        seconds: u16::try_from(seconds).unwrap_or(10),
        cards,
    })
}

/// Where a container is in one layout: its parent section and its cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SectionPlace {
    pub layout: usize,
    pub parent: usize,
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
}

/// Where an item is in one layout (both by their place in the board's lists).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub layout: usize,
    pub section: usize,
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub kind: String,
    pub options: Map<String, Value>,
    /// An app item's app, or a bookmarks item's (places in [`Homarr::apps`]).
    pub apps: Vec<usize>,
    /// Its integrations (their places in [`Homarr::integrations`]).
    pub integrations: Vec<usize>,
    pub places: Vec<Place>,
}

/// Most feeds one item shows.
const MAX_FEEDS: usize = 10;

impl Item {
    /// A feeds item's addresses.
    pub fn feeds(&self) -> impl Iterator<Item = &str> {
        self.options
            .get("feedUrls")
            .and_then(Value::as_array)
            .filter(|_| self.kind == "rssFeed")
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .take(MAX_FEEDS)
    }

    /// Keeps only the feeds that `wanted` says.
    pub fn keep_feeds(&mut self, wanted: impl Fn(&str) -> bool) {
        if self.kind == "rssFeed" {
            let kept: Vec<Value> = self
                .feeds()
                .filter(|url| wanted(url))
                .map(Value::from)
                .collect();
            self.options
                .insert("feedUrls".to_string(), Value::Array(kept));
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Board {
    pub name: String,
    pub page_title: String,
    pub meta_title: String,
    pub primary: String,
    pub secondary: String,
    pub opacity: i64,
    /// How solid its containers are, where they differ from its items
    /// (Homarr 2.17).
    pub container_opacity: Option<i64>,
    pub radius: String,
    pub status_off: bool,
    /// It has custom CSS (which isn't read).
    pub css: bool,
    /// It has a background picture.
    pub background: bool,
    /// That picture, when it is one kept in Homarr itself and one a board
    /// can have.
    pub picture: Option<Vec<u8>>,
    pub background_attachment: String,
    pub background_repeat: String,
    pub background_size: String,
    pub layouts: Vec<Layout>,
    pub sections: Vec<Section>,
    pub items: Vec<Item>,
}

/// What a Homarr database holds, as far as the import reads it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Homarr {
    pub apps: Vec<App>,
    pub integrations: Vec<Integration>,
    pub engines: Vec<Engine>,
    pub boards: Vec<Board>,
}

/// Whether these bytes look like an SQLite file at all.
pub fn looks_like_sqlite(bytes: &[u8]) -> bool {
    bytes.starts_with(b"SQLite format 3\0")
}

fn problem(error: rusqlite::Error) -> Refused {
    match error.sqlite_error_code() {
        Some(rusqlite::ErrorCode::OperationInterrupted | rusqlite::ErrorCode::TooBig) => {
            Refused::TooMuch
        }
        _ => Refused::NotADatabase,
    }
}

/// Reads a Homarr database. Call off the async threads: it can take a moment.
pub fn read(bytes: &[u8]) -> Result<Homarr, Refused> {
    if !looks_like_sqlite(bytes) {
        return Err(Refused::NotADatabase);
    }
    // SQLite's header is 100 bytes.
    if bytes.len() < 100 {
        return Err(Refused::NotADatabase);
    }
    if bytes.len() > MAX_BYTES {
        return Err(Refused::TooMuch);
    }
    let db = open(bytes).map_err(problem)?;
    has_tables(&db)?;
    let mut homarr = Homarr::default();
    let apps = read_apps(&db, &mut homarr)?;
    let integrations = read_integrations(&db, &mut homarr)?;
    read_engines(&db, &mut homarr)?;
    read_boards(&db, &mut homarr, &apps, &integrations)?;
    Ok(homarr)
}

/// In memory, read-only, with everything off that a crafted file could use.
pub(crate) fn open(bytes: &[u8]) -> rusqlite::Result<Connection> {
    let mut db = Connection::open_in_memory()?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false)?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_VIEW, false)?;
    // Room for a background picture; nothing else read is near it.
    db.set_limit(Limit::SQLITE_LIMIT_LENGTH, MAX_VALUE)?;
    db.set_limit(Limit::SQLITE_LIMIT_ATTACHED, 0)?;
    // A file left in write-ahead mode can't be opened in memory. Its header
    // says which mode (bytes 18 and 19); the pages are the same in both.
    let (head, rest) = bytes.split_at(18);
    let rest = rest.get(2..).unwrap_or(&[]);
    let whole = Cursor::new(head).chain(Cursor::new([1u8, 1])).chain(rest);
    db.deserialize_read_exact(MAIN_DB, whole, bytes.len(), true)?;
    db.pragma_update(None, "cell_size_check", true)?;
    db.pragma_update(None, "query_only", true)?;
    let started = Instant::now();
    db.progress_handler(500, Some(move || started.elapsed() > MAX_TIME))?;
    Ok(db)
}

const TABLES: [&str; 10] = [
    "app",
    "board",
    "integration",
    "integration_item",
    "item",
    "item_layout",
    "layout",
    "search_engine",
    "section",
    "section_layout",
];

/// Whether there is an ordinary table by this name, without computed columns:
/// `None` when there is nothing, `Some(false)` for a view, a virtual table or
/// one with a computed column, which could make reading costly.
pub(crate) fn ordinary_table(db: &Connection, table: &str) -> Result<Option<bool>, Refused> {
    let found: Result<(String, String), _> = db.query_row(
        "SELECT type, COALESCE(substr(sql, 1, 14), '') FROM sqlite_master WHERE name = ?1",
        [table],
        |row| Ok((row.get(0)?, row.get(1)?)),
    );
    match found {
        Ok((kind, sql)) => {
            if kind != "table" || !sql.to_ascii_uppercase().starts_with("CREATE TABLE") {
                return Ok(Some(false));
            }
        }
        Err(rusqlite::Error::QueryReturnedNoRows) => return Ok(None),
        Err(error) => return Err(problem(error)),
    }
    let computed: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM pragma_table_xinfo(?1) WHERE hidden != 0",
            [table],
            |row| row.get(0),
        )
        .map_err(problem)?;
    Ok(Some(computed == 0))
}

/// Whether a table has a column (an older Homarr may not have all).
fn has_column(db: &Connection, table: &str, column: &str) -> Result<bool, Refused> {
    db.query_row(
        "SELECT COUNT(*) FROM pragma_table_info(?1) WHERE name = ?2",
        [table, column],
        |row| row.get::<_, i64>(0),
    )
    .map(|count| count > 0)
    .map_err(problem)
}

/// Every table the import needs.
fn has_tables(db: &Connection) -> Result<(), Refused> {
    for table in TABLES {
        if ordinary_table(db, table)? != Some(true) {
            return Err(Refused::NotHomarr);
        }
    }
    Ok(())
}

/// One column as a line of text, trimmed, whatever type the file gave it;
/// too long reads as "".
fn text(row: &Row<'_>, column: usize) -> rusqlite::Result<String> {
    Ok(match row.get_ref(column)? {
        ValueRef::Text(bytes) if bytes.len() <= MAX_LINE => std::str::from_utf8(bytes)
            .unwrap_or("")
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .collect(),
        ValueRef::Integer(number) => number.to_string(),
        _ => String::new(),
    })
}

/// A column of JSON, as it is.
fn json(row: &Row<'_>, column: usize) -> rusqlite::Result<String> {
    Ok(match row.get_ref(column)? {
        ValueRef::Text(bytes) if bytes.len() <= MAX_OPTIONS => {
            std::str::from_utf8(bytes).unwrap_or("").to_string()
        }
        _ => String::new(),
    })
}

/// One column as a whole number in bounds.
fn number(row: &Row<'_>, column: usize, max: i64) -> rusqlite::Result<i64> {
    Ok(match row.get_ref(column)? {
        ValueRef::Integer(number) => number.clamp(-max, max),
        _ => 0,
    })
}

/// Runs a query and keeps at most `max` rows; more is [`Refused::TooMuch`].
fn rows<T>(
    db: &Connection,
    sql: &str,
    max: usize,
    mut one: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>, Refused> {
    // A column this Homarr doesn't have: another version.
    let sql = format!("{sql} LIMIT {}", max + 1);
    let mut statement = db.prepare(&sql).map_err(|error| match problem(error) {
        Refused::TooMuch => Refused::TooMuch,
        _ => Refused::NotHomarr,
    })?;
    let mut found = Vec::new();
    let mut all = statement.query([]).map_err(problem)?;
    while let Some(row) = all.next().map_err(problem)? {
        if found.len() >= max {
            return Err(Refused::TooMuch);
        }
        found.push(one(row).map_err(problem)?);
    }
    Ok(found)
}

type Ids = HashMap<String, usize>;

fn read_apps(db: &Connection, homarr: &mut Homarr) -> Result<Ids, Refused> {
    let all = rows(
        db,
        "SELECT id, name, description, icon_url, href, ping_url FROM app ORDER BY name, id",
        MAX_APPS,
        |row| {
            Ok((
                text(row, 0)?,
                App {
                    name: text(row, 1)?,
                    description: text(row, 2)?,
                    icon: text(row, 3)?,
                    address: text(row, 4)?,
                    ping: text(row, 5)?,
                },
            ))
        },
    )?;
    let mut ids = Ids::new();
    for (id, app) in all {
        ids.insert(id, homarr.apps.len());
        homarr.apps.push(app);
    }
    Ok(ids)
}

fn read_integrations(db: &Connection, homarr: &mut Homarr) -> Result<Ids, Refused> {
    let all = rows(
        db,
        "SELECT id, name, kind, url FROM integration ORDER BY name, id",
        MAX_INTEGRATIONS,
        |row| {
            let id = text(row, 0)?;
            Ok((
                id.clone(),
                Integration {
                    id,
                    name: text(row, 1)?,
                    kind: text(row, 2)?,
                    address: text(row, 3)?,
                },
            ))
        },
    )?;
    let mut ids = Ids::new();
    for (id, integration) in all {
        ids.insert(id, homarr.integrations.len());
        homarr.integrations.push(integration);
    }
    Ok(ids)
}

fn read_engines(db: &Connection, homarr: &mut Homarr) -> Result<(), Refused> {
    homarr.engines = rows(
        db,
        "SELECT name, short, url_template FROM search_engine WHERE type = 'generic' ORDER BY name",
        MAX_ENGINES,
        |row| {
            Ok(Engine {
                name: text(row, 0)?,
                keyword: text(row, 1)?,
                template: text(row, 2)?,
            })
        },
    )?;
    // Homarr's own "Homarr Docs" is a built-in of Homarr, not the owner's choice.
    homarr
        .engines
        .retain(|engine| !homarrs_own(&engine.template));
    Ok(())
}

/// Whether a search address is on homarr.dev (or a subdomain of it).
fn homarrs_own(template: &str) -> bool {
    url::Url::parse(template)
        .ok()
        .and_then(|url| url.host_str().map(str::to_ascii_lowercase))
        .is_some_and(|host| host == "homarr.dev" || host.ends_with(".homarr.dev"))
}

/// The options Homarr keeps: `{"json": {...}}`.
fn options(stored: &str) -> Map<String, Value> {
    let parsed: Option<Value> = serde_json::from_str(stored).ok();
    match parsed.and_then(|mut value| value.get_mut("json").map(Value::take)) {
        Some(Value::Object(map)) => map,
        _ => Map::new(),
    }
}

fn read_boards(
    db: &Connection,
    homarr: &mut Homarr,
    apps: &Ids,
    integrations: &Ids,
) -> Result<(), Refused> {
    let mut boards: Vec<(String, Board)> = rows(
        db,
        "SELECT id, name, page_title, meta_title, primary_color, secondary_color, opacity,
                item_radius, disable_status, COALESCE(length(custom_css), 0) > 0,
                background_image_url, background_image_attachment, background_image_repeat,
                background_image_size
         FROM board ORDER BY name, id",
        MAX_BOARDS,
        |row| {
            Ok((
                text(row, 0)?,
                Board {
                    name: text(row, 1)?,
                    page_title: text(row, 2)?,
                    meta_title: text(row, 3)?,
                    primary: text(row, 4)?,
                    secondary: text(row, 5)?,
                    opacity: number(row, 6, 100)?.max(0),
                    container_opacity: None,
                    radius: text(row, 7)?,
                    status_off: number(row, 8, 1)? == 1,
                    css: number(row, 9, 1)? == 1,
                    background: !text(row, 10)?.is_empty(),
                    picture: None,
                    background_attachment: text(row, 11)?,
                    background_repeat: text(row, 12)?,
                    background_size: text(row, 13)?,
                    layouts: Vec::new(),
                    sections: Vec::new(),
                    items: Vec::new(),
                },
            ))
        },
    )?;
    let board_of: Ids = boards
        .iter()
        .enumerate()
        .map(|(at, (id, _))| (id.clone(), at))
        .collect();
    // An older Homarr has no such column; unset means as solid as the items.
    if has_column(db, "board", "container_opacity")? {
        for (board, solid) in rows(
            db,
            "SELECT id, container_opacity FROM board
             WHERE container_opacity IS NOT NULL ORDER BY id",
            MAX_BOARDS,
            |row| Ok((text(row, 0)?, number(row, 1, 100)?.max(0))),
        )? {
            if let Some(&at) = board_of.get(&board) {
                boards[at].1.container_opacity = Some(solid);
            }
        }
    }

    // Each id leads to its board and its place in that board's list.
    type In = HashMap<String, (usize, usize)>;
    let mut layout_of = In::new();
    for (id, board, layout) in rows(
        db,
        "SELECT id, board_id, name, role, column_count, breakpoint,
                left_gutter_column_count, right_gutter_column_count
         FROM layout ORDER BY breakpoint, id",
        MAX_LAYOUTS,
        |row| {
            Ok((
                text(row, 0)?,
                text(row, 1)?,
                Layout {
                    name: text(row, 2)?,
                    role: match text(row, 3)?.as_str() {
                        "mobile" => Role::Mobile,
                        "base" => Role::Base,
                        _ => Role::Custom,
                    },
                    columns: number(row, 4, 1_000)?,
                    breakpoint: number(row, 5, 100_000)?,
                    left: number(row, 6, 100)?.max(0),
                    right: number(row, 7, 100)?.max(0),
                },
            ))
        },
    )? {
        if let Some(&at) = board_of.get(&board) {
            layout_of.insert(id, (at, boards[at].1.layouts.len()));
            boards[at].1.layouts.push(layout);
        }
    }

    let mut section_of = In::new();
    for (id, board, section) in rows(
        db,
        &format!(
            "SELECT id, board_id, kind, x_offset, y_offset, name, {} FROM section
             ORDER BY y_offset, x_offset, id",
            if has_column(db, "section", "options")? {
                "options"
            } else {
                "''"
            }
        ),
        MAX_SECTIONS,
        |row| {
            let kind = text(row, 2)?;
            // Rails are nameless sections beside the main one; the main
            // lane's roots are the tabs, in their turn (y).
            let part = match (
                kind.as_str(),
                number(row, 3, 1_000)?,
                number(row, 4, 1_000)?,
            ) {
                ("empty", -1, 0) => Part::LeftRail,
                ("empty", 0, 0) => Part::Main,
                ("empty", 1, 0) => Part::RightRail,
                ("empty", 0, _) => Part::Tab,
                ("container" | "dynamic", ..) => Part::Container,
                _ => Part::Other,
            };
            let options = options(&json(row, 6)?);
            let title = options
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .chars()
                .filter(|c| !c.is_control())
                .take(64)
                .collect::<String>();
            Ok((
                text(row, 0)?,
                text(row, 1)?,
                Section {
                    name: if part == Part::Container {
                        title
                    } else {
                        text(row, 5)?
                    },
                    collapsible: options
                        .get("collapsible")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    deck: deck_of(&options).filter(|_| part == Part::Container),
                    part,
                    kind,
                    places: Vec::new(),
                },
            ))
        },
    )? {
        if let Some(&at) = board_of.get(&board) {
            section_of.insert(id, (at, boards[at].1.sections.len()));
            boards[at].1.sections.push(section);
        }
    }

    // Where each container is, in each layout (#261).
    for (section, parent, layout, place) in rows(
        db,
        "SELECT section_id, parent_section_id, layout_id, x_offset, y_offset, width, height
         FROM section_layout ORDER BY section_id, layout_id",
        MAX_PLACES,
        |row| {
            Ok((
                text(row, 0)?,
                text(row, 1)?,
                text(row, 2)?,
                [
                    number(row, 3, 10_000)?,
                    number(row, 4, 10_000)?,
                    number(row, 5, 1_000)?,
                    number(row, 6, 1_000)?,
                ],
            ))
        },
    )? {
        let (Some(&(board, at)), Some(&(in_board, parent)), Some(&(on_board, layout))) = (
            section_of.get(&section),
            section_of.get(&parent),
            layout_of.get(&layout),
        ) else {
            continue;
        };
        let [x, y, w, h] = place;
        // Mixed boards, no size, or a box inside itself is no place.
        if board == in_board
            && board == on_board
            && at != parent
            && x >= 0
            && y >= 0
            && w > 0
            && h > 0
            && boards[board].1.sections[at].part == Part::Container
        {
            boards[board].1.sections[at].places.push(SectionPlace {
                layout,
                parent,
                x,
                y,
                w,
                h,
            });
        }
    }

    let mut item_of = In::new();
    for (id, board, kind, stored) in rows(
        db,
        "SELECT id, board_id, kind, options FROM item ORDER BY id",
        MAX_ITEMS,
        |row| Ok((text(row, 0)?, text(row, 1)?, text(row, 2)?, json(row, 3)?)),
    )? {
        let Some(&at) = board_of.get(&board) else {
            continue;
        };
        let options = options(&stored);
        let named: Vec<&str> = match kind.as_str() {
            "app" => options
                .get("appId")
                .and_then(Value::as_str)
                .into_iter()
                .collect(),
            "bookmarks" => options
                .get("items")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .take(50)
                .collect(),
            _ => Vec::new(),
        };
        let its_apps = named
            .iter()
            .filter_map(|id| apps.get(*id).copied())
            .collect();
        item_of.insert(id, (at, boards[at].1.items.len()));
        boards[at].1.items.push(Item {
            kind,
            options,
            apps: its_apps,
            integrations: Vec::new(),
            places: Vec::new(),
        });
    }

    // Which items each card of a deck shows (#583).
    for (_, board) in &mut boards {
        for section in &mut board.sections {
            for card in section.deck.iter_mut().flat_map(|deck| &mut deck.cards) {
                card.items = card
                    .ids
                    .iter()
                    .filter_map(|id| item_of.get(id.as_str()))
                    .map(|&(_, at)| at)
                    .collect();
            }
        }
    }

    for (item, integration) in rows(
        db,
        "SELECT item_id, integration_id FROM integration_item ORDER BY item_id, integration_id",
        MAX_PLACES,
        |row| Ok((text(row, 0)?, text(row, 1)?)),
    )? {
        if let (Some(&(board, at)), Some(&integration)) =
            (item_of.get(&item), integrations.get(&integration))
        {
            // Once each, whatever the file says.
            let its = &mut boards[board].1.items[at].integrations;
            if !its.contains(&integration) && its.len() < MAX_PER_ITEM {
                its.push(integration);
            }
        }
    }

    for (item, section, layout, place) in rows(
        db,
        "SELECT item_id, section_id, layout_id, x_offset, y_offset, width, height
         FROM item_layout ORDER BY item_id, layout_id, section_id",
        MAX_PLACES,
        |row| {
            Ok((
                text(row, 0)?,
                text(row, 1)?,
                text(row, 2)?,
                [
                    number(row, 3, 10_000)?,
                    number(row, 4, 10_000)?,
                    number(row, 5, 1_000)?,
                    number(row, 6, 1_000)?,
                ],
            ))
        },
    )? {
        let (Some(&(board, at)), Some(&(in_board, section)), Some(&(on_board, layout))) = (
            item_of.get(&item),
            section_of.get(&section),
            layout_of.get(&layout),
        ) else {
            continue;
        };
        let [x, y, w, h] = place;
        // A place that mixes boards, or has no size, is no place.
        if board == in_board && board == on_board && x >= 0 && y >= 0 && w > 0 && h > 0 {
            boards[board].1.items[at].places.push(Place {
                layout,
                section,
                x,
                y,
                w,
                h,
            });
        }
    }
    read_pictures(db, &mut boards)?;
    homarr.boards = boards.into_iter().map(|(_, board)| board).collect();
    Ok(())
}

/// A row that may not be there.
fn maybe<T>(found: rusqlite::Result<T>) -> Result<Option<T>, Refused> {
    match found {
        Ok(value) => Ok(Some(value)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(error) => Err(problem(error)),
    }
}

/// Each board's background picture, if it is one uploaded to Homarr. Homarr
/// keeps those in a table of their own, which older ones don't have.
fn read_pictures(db: &Connection, boards: &mut [(String, Board)]) -> Result<(), Refused> {
    if ordinary_table(db, "media")? != Some(true) {
        return Ok(());
    }
    let mut left = MAX_PICTURES;
    for (id, board) in boards {
        let address = maybe(db.query_row(
            "SELECT background_image_url FROM board WHERE id = ?1 LIMIT 1",
            [&*id],
            |row| text(row, 0),
        ))?;
        let Some(media) = address
            .as_deref()
            .and_then(|address| address.strip_prefix("/api/user-medias/"))
        else {
            continue;
        };
        let found: Option<Vec<u8>> = maybe(db.query_row(
            "SELECT content FROM media WHERE id = ?1 AND typeof(content) = 'blob'
                AND length(content) <= ?2 LIMIT 1",
            (media, crate::boards::pictures::MAX_BYTES as i64),
            |row| row.get(0),
        ))?;
        if let Some(bytes) = found
            && bytes.len() <= left
            && crate::boards::pictures::kind(&bytes).is_some()
        {
            left -= bytes.len();
            board.picture = Some(bytes);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    /// #583: only a deck that is on and has cards is one.
    #[test]
    fn reads_a_card_deck() {
        let of = |smart: serde_json::Value| {
            super::deck_of(&super::options(
                &serde_json::json!({ "json": { "smart": smart } }).to_string(),
            ))
        };
        assert_eq!(
            of(serde_json::json!({ "enabled": false, "states": [{}] })),
            None
        );
        assert_eq!(
            of(serde_json::json!({ "enabled": true, "states": [] })),
            None
        );
        let deck = of(serde_json::json!({
            "enabled": true,
            "mode": "timed",
            "intervalSeconds": 1,
            "states": [{ "title": " One ", "itemIds": ["a"] }],
        }));
        assert_eq!(
            deck.map(|d| (d.rotate, d.seconds, d.cards[0].name.clone())),
            Some((true, 3, "One".to_string()))
        );
    }

    use super::*;

    /// Homarr 1.x's tables, as its migrations leave them (only what is read,
    /// and one of its secret tables, to show it is left alone).
    const SCHEMA: &str = include_str!("../../tests/data/homarr-1-schema.sql");
    const DATA: &str = include_str!("../../tests/data/homarr-1-data.sql");

    fn made(sql: &str) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let mut db = Connection::open_in_memory()?;
        db.execute_batch(sql)?;
        Ok(db.serialize(MAIN_DB)?.to_vec())
    }

    /// Homarr 2.17 adds the column; boards that never set it stay unset.
    #[test]
    fn a_containers_own_see_through_level_is_read() -> Result<(), Box<dyn std::error::Error>> {
        let older = read(&made(&format!("{SCHEMA}{DATA}"))?).map_err(|e| format!("{e:?}"))?;
        assert_eq!(older.boards[0].container_opacity, None);
        let newer = format!(
            "{SCHEMA}{DATA}ALTER TABLE board ADD container_opacity integer;
             UPDATE board SET container_opacity = 40 WHERE page_title = 'My home';"
        );
        let newer = read(&made(&newer)?).map_err(|e| format!("{e:?}"))?;
        assert_eq!(newer.boards[0].container_opacity, Some(40));
        assert_eq!(newer.boards[1].container_opacity, None);
        Ok(())
    }

    #[test]
    fn homarrs_own_docs_search_is_not_carried_over() {
        assert!(homarrs_own("https://homarr.dev/search?q=%s"));
        assert!(homarrs_own("https://docs.HOMARR.dev/?q=%s"));
        assert!(!homarrs_own("https://notahomarr.dev/?q=%s"));
        assert!(!homarrs_own("https://docs.example/?q=%s&from=homarr.dev"));
        assert!(!homarrs_own("not an address"));
    }

    #[test]
    fn a_homarr_is_read_whole_and_its_secrets_are_not() -> Result<(), Box<dyn std::error::Error>> {
        let homarr = read(&made(&format!("{SCHEMA}{DATA}"))?).map_err(|e| format!("{e:?}"))?;
        assert_eq!(homarr.apps.len(), 2);
        assert_eq!(homarr.apps[0].ping, "http://192.168.113.1:8096");
        assert_eq!(homarr.apps[1].address, "");
        assert_eq!(homarr.integrations[0].kind, "sonarr");
        assert_eq!(homarr.engines.len(), 1, "only engines with an address");
        assert_eq!(homarr.boards.len(), 2);
        let home = &homarr.boards[0];
        assert_eq!((home.page_title.as_str(), home.opacity), ("My home", 60));
        assert!(home.background);
        assert_eq!(homarr.boards[1].opacity, 100, "kept in bounds");
        assert_eq!(home.layouts.len(), 2);
        assert_eq!((home.layouts[1].left, home.layouts[1].right), (1, 1));
        let parts: Vec<Part> = home.sections.iter().map(|section| section.part).collect();
        for part in [Part::LeftRail, Part::Main, Part::RightRail, Part::Container] {
            assert!(parts.contains(&part), "{part:?}");
        }
        let app = &home.items[0];
        assert_eq!(
            app.apps.first().map(|at| homarr.apps[*at].name.as_str()),
            Some("Jellyfin")
        );
        assert_eq!(app.places.len(), 2);
        let rail = app.places.iter().find(|place| place.y == 1).ok_or("rail")?;
        assert_eq!(home.sections[rail.section].part, Part::LeftRail);
        let calendar = &home.items[1];
        assert_eq!(calendar.options["viewMode"], "month");
        assert_eq!(calendar.integrations, [0]);
        assert_eq!(
            calendar.places.len(),
            1,
            "no place in another board or without a size"
        );
        assert!(home.items[2].apps.is_empty() && home.items[3].apps.is_empty());
        assert!(!format!("{homarr:?}").contains("SECRET9"));
        Ok(())
    }

    #[test]
    fn other_files_and_other_databases_are_refused() -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(read(b""), Err(Refused::NotADatabase));
        assert_eq!(read(b"[]"), Err(Refused::NotADatabase));
        assert_eq!(read(b"SQLite format 3\0"), Err(Refused::NotADatabase));
        assert_eq!(read(&made("CREATE TABLE x (y)")?), Err(Refused::NotHomarr));
        // A table missing a column that is read: another version.
        let older = SCHEMA.replace("`ping_url` text", "`other` text");
        assert_eq!(read(&made(&older)?), Err(Refused::NotHomarr));
        // Cut short, or with its middle overwritten: never a panic.
        let whole = made(&format!("{SCHEMA}{DATA}"))?;
        for cut in (0..whole.len()).step_by(997) {
            let _ = read(&whole[..cut]);
            let mut spoilt = whole.clone();
            for byte in spoilt.iter_mut().skip(cut.max(100)).take(64) {
                *byte = 0xff;
            }
            let _ = read(&spoilt);
        }
        Ok(())
    }

    #[test]
    fn only_a_picture_kept_in_homarr_comes() -> Result<(), Box<dyn std::error::Error>> {
        let picture = |more: &str| -> Result<Option<Vec<u8>>, Box<dyn std::error::Error>> {
            let sql = format!(
                "{SCHEMA}{DATA} UPDATE board SET background_image_url = '/api/user-medias/m'; {more}"
            );
            let homarr = read(&made(&sql)?).map_err(|e| format!("{e:?}"))?;
            Ok(homarr.boards[0].picture.clone())
        };
        const MEDIA: &str = "CREATE TABLE media (id text, content blob);";
        const PNG: &str = "X'89504E470D0A1A0A01'";
        assert!(picture(&format!("{MEDIA} INSERT INTO media VALUES ('m', {PNG});"))?.is_some());
        for none in [
            String::new(),
            format!("{MEDIA} INSERT INTO media VALUES ('other', {PNG});"),
            format!("{MEDIA} INSERT INTO media VALUES ('m', X'3C7376673E');"),
            format!("{MEDIA} INSERT INTO media VALUES ('m', 'words');"),
            format!("{MEDIA} INSERT INTO media VALUES ('m', zeroblob(8388609));"),
            format!("CREATE VIEW media AS SELECT 'm' AS id, {PNG} AS content;"),
            format!("CREATE TABLE media (id text, content blob AS ({PNG}));"),
        ] {
            assert_eq!(picture(&none)?, None, "{none}");
        }
        Ok(())
    }

    #[test]
    fn a_crafted_schema_cannot_run_anything() -> Result<(), Box<dyn std::error::Error>> {
        // A view by a table's name, hiding another table's rows.
        let view = SCHEMA.replace(
            "CREATE TABLE `integration_item` (`item_id` text NOT NULL, `integration_id` text NOT NULL);",
            "CREATE VIEW integration_item AS SELECT value AS item_id, value AS integration_id FROM integrationSecret;",
        );
        assert_ne!(view, SCHEMA);
        assert_eq!(read(&made(&view)?), Err(Refused::NotHomarr));
        // An endless view.
        let endless = SCHEMA.replace(
            "CREATE TABLE `integration_item` (`item_id` text NOT NULL, `integration_id` text NOT NULL);",
            "CREATE VIEW integration_item AS WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n) SELECT x AS item_id, x AS integration_id FROM n;",
        );
        assert_eq!(read(&made(&endless)?), Err(Refused::NotHomarr));
        // A computed column could make reading costly, or say what it likes.
        let computed = SCHEMA.replace(
            "`href` text, `ping_url` text);",
            "`href` text, `ping_url` text GENERATED ALWAYS AS (upper(href)) VIRTUAL);",
        );
        assert_ne!(computed, SCHEMA);
        assert_eq!(read(&made(&computed)?), Err(Refused::NotHomarr));
        Ok(())
    }

    #[test]
    fn a_file_in_write_ahead_mode_is_read() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("db.sqlite");
        let db = Connection::open(&path)?;
        db.pragma_update(None, "journal_mode", "wal")?;
        db.execute_batch(&format!("{SCHEMA}{DATA}"))?;
        drop(db);
        let bytes = std::fs::read(&path)?;
        assert_eq!((bytes[18], bytes[19]), (2, 2), "in write-ahead mode");
        let homarr = read(&bytes).map_err(|e| format!("{e:?}"))?;
        assert_eq!(homarr.boards.len(), 2);
        Ok(())
    }

    #[test]
    fn too_much_is_refused() -> Result<(), Box<dyn std::error::Error>> {
        let many = format!(
            "{SCHEMA} WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n WHERE x < 1001)
             INSERT INTO app SELECT x, x, NULL, '', NULL, NULL FROM n;"
        );
        assert_eq!(read(&made(&many)?), Err(Refused::TooMuch));
        let long = format!(
            "{SCHEMA} INSERT INTO app VALUES ('a', 'b', NULL, hex(zeroblob(100000)), NULL, NULL);"
        );
        let homarr = read(&made(&long)?).map_err(|e| format!("{e:?}"))?;
        assert_eq!(homarr.apps[0].icon, "", "too long to be anything");
        Ok(())
    }
}

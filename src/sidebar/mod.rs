//! The sidebar's items and how an admin arranges them (step 24, s47).
//!
//! **Home and Dashboards are fixed** and have no row here. Everything else is
//! a page, a website, an app or a link an admin added.
//!
//! **Who sees an item is never decided here.** The pages, websites and apps
//! that go into the sidebar come from the lists the rest of Bottleship already
//! filters through [`crate::access`], so the sidebar can't show a name the
//! person couldn't open. This module only puts the order, the label and the
//! icon on top. An item with no row yet shows at the end with its own name and
//! the standard icon, so nothing has to be saved for a new page to appear.
//! The Sidebar page writes the rows when an admin arranges them.

pub mod personal;

use std::collections::{HashMap, HashSet};

use rusqlite::Connection;

use crate::access::{Access, Viewer, may_see};
use crate::auth::{AdminSession, AuthError, GroupId};
use crate::db::Db;
use crate::hub_site::HubSiteId;

/// The longest label.
pub const LABEL_MAX: usize = 24;
/// The longest link address.
pub const URL_MAX: usize = 2048;
/// Most links an admin may add.
pub const MAX_LINKS: usize = 50;

/// The Lucide icons in `static/icons/ui.svg` an item may use.
pub const UI_ICONS: &[&str] = &[
    "activity",
    "app-window",
    "arrow-right-left",
    "bell",
    "chart-column",
    "chevron-down",
    "database-backup",
    "external-link",
    "file-text",
    "film",
    "globe",
    "house",
    "image",
    "key-round",
    "layout-dashboard",
    "layout-grid",
    "link",
    "list-ordered",
    "lock",
    "log-out",
    "mail",
    "megaphone",
    "menu",
    "moon",
    "palette",
    "panel-left",
    "plug",
    "server",
    "settings",
    "shield-check",
    "sun",
    "sun-moon",
    "tv",
    "user",
    "user-plus",
    "users",
    "users-round",
    "wrench",
    "x",
];

/// What an item opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Page,
    Site,
    App,
    Dashboard,
    Link,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Self::Page => "page",
            Self::Site => "site",
            Self::App => "app",
            Self::Dashboard => "dashboard",
            Self::Link => "link",
        }
    }

    pub fn from_word(word: &str) -> Option<Self> {
        [
            Self::Page,
            Self::Site,
            Self::App,
            Self::Dashboard,
            Self::Link,
        ]
        .into_iter()
        .find(|kind| kind.word() == word)
    }

    /// The icon an item has until an admin picks another.
    pub fn default_icon(self) -> &'static str {
        match self {
            Self::Page => "file-text",
            Self::Site => "globe",
            Self::App => "app-window",
            Self::Dashboard => "layout-dashboard",
            Self::Link => "link",
        }
    }
}

/// Something that could be in the sidebar, as the rest of Bottleship lists it
/// for one person (already checked against their access).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub kind: Kind,
    pub target: i64,
    pub name: String,
    pub href: String,
    /// The icon it has somewhere else ([`borrowed_app_icons`]), shown when
    /// its menu entry has none of its own.
    pub icon: Option<Icon>,
}

/// One saved row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub id: i64,
    pub kind: Kind,
    pub target: Option<i64>,
    pub url: Option<String>,
    /// What an admin typed. `None` means the item's own name, as it is now.
    pub label: Option<String>,
    pub icon: Option<String>,
    pub position: i64,
    pub shown: bool,
    /// Who sees a link. Pages, websites and apps follow their own access,
    /// so this is only read for a link.
    pub access: Access,
}

/// One line of the sidebar, ready to draw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub kind: Kind,
    pub href: String,
    pub label: String,
    pub icon: Icon,
    /// Leads off Bottleship (a link an admin typed): opens with `rel` set.
    pub external: bool,
}

/// A picture for an item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Icon {
    /// One of [`UI_ICONS`].
    Ui(String),
    /// A downloaded app icon, by its selfh.st name.
    Selfhst(String),
    /// An uploaded picture, by number.
    Upload(i64),
}

impl Icon {
    /// Reads `ui:house`, `selfhst:plex` or `upload:4`. Anything else is
    /// `None`, so a damaged row falls back to the standard icon.
    pub fn parse(text: &str) -> Option<Self> {
        let (kind, value) = text.split_once(':')?;
        match kind {
            "ui" => UI_ICONS
                .contains(&value)
                .then(|| Self::Ui(value.to_string())),
            "selfhst" => slug_ok(value).then(|| Self::Selfhst(value.to_string())),
            "upload" => value.parse().ok().map(Self::Upload),
            _ => None,
        }
    }

    pub fn word(&self) -> String {
        match self {
            Self::Ui(name) => format!("ui:{name}"),
            Self::Selfhst(slug) => format!("selfhst:{slug}"),
            Self::Upload(id) => format!("upload:{id}"),
        }
    }
}

/// A selfh.st name: lowercase letters, digits and hyphens, at most 64.
pub fn slug_ok(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= 64
        && slug
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// A label shortened to [`LABEL_MAX`] characters (for a page's own title).
pub fn shortened(name: &str) -> String {
    let name = name.trim();
    if name.chars().count() <= LABEL_MAX {
        name.to_string()
    } else {
        let mut short: String = name.chars().take(LABEL_MAX - 1).collect();
        short.push('\u{2026}');
        short
    }
}

/// May this be an item's name? One to [`LABEL_MAX`] characters, with no
/// control characters and no invisible or direction-changing ones (the
/// same care as a page's title).
pub fn label_ok(label: &str) -> bool {
    let count = label.chars().count();
    (1..=LABEL_MAX).contains(&count)
        && !label
            .chars()
            .any(|c| c.is_control() || crate::announcements::is_invisible(c))
}

/// Puts what a person may see in order: saved rows by position, then
/// anything with no row yet in the order it was listed. A row whose target
/// isn't in `candidates` (deleted, hidden, or not for this person) is left
/// out, and so is a row switched off.
pub fn assemble(candidates: &[Candidate], rows: &[Row], viewer: &Viewer) -> Vec<Entry> {
    let mut placed: Vec<(i64, usize, Entry)> = Vec::new();
    let mut seen: HashSet<(Kind, i64)> = HashSet::new();
    for (order, row) in rows.iter().enumerate() {
        let icon = row.icon.as_deref().and_then(Icon::parse);
        match (row.kind, row.target) {
            (Kind::Link, _) => {
                // A visitor sees no sidebar; a link is for the people its
                // access names, and for no one else.
                let (true, Some(url)) = (
                    *viewer != Viewer::Anonymous && may_see(&row.access.visibility(), viewer),
                    row.url.as_deref(),
                ) else {
                    continue;
                };
                if row.shown && link_ok(url) {
                    placed.push((
                        row.position,
                        order,
                        Entry {
                            kind: Kind::Link,
                            href: url.to_string(),
                            label: row.label.clone().unwrap_or_default(),
                            icon: icon.unwrap_or_else(|| Icon::Ui("link".into())),
                            external: true,
                        },
                    ));
                }
            }
            (kind, Some(target)) => {
                seen.insert((kind, target));
                let Some(found) = candidates
                    .iter()
                    .find(|candidate| candidate.kind == kind && candidate.target == target)
                else {
                    continue;
                };
                if row.shown {
                    placed.push((
                        row.position,
                        order,
                        Entry {
                            kind,
                            href: found.href.clone(),
                            label: row.label.clone().unwrap_or_else(|| shortened(&found.name)),
                            icon: icon
                                .or_else(|| found.icon.clone())
                                .unwrap_or_else(|| Icon::Ui(kind.default_icon().into())),
                            external: false,
                        },
                    ));
                }
            }
            (_, None) => {}
        }
    }
    placed.sort_by_key(|(position, order, _)| (*position, *order));
    let mut entries: Vec<Entry> = placed.into_iter().map(|(_, _, entry)| entry).collect();
    for candidate in candidates {
        if !seen.contains(&(candidate.kind, candidate.target)) {
            entries.push(Entry {
                kind: candidate.kind,
                href: candidate.href.clone(),
                label: shortened(&candidate.name),
                icon: candidate
                    .icon
                    .clone()
                    .unwrap_or_else(|| Icon::Ui(candidate.kind.default_icon().into())),
                external: false,
            });
        }
    }
    entries
}

/// May this be a link in the sidebar? Only `http` and `https`, no spaces or
/// control characters, and not absurdly long: never `javascript:` or `data:`.
pub fn link_ok(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"));
    let Some(rest) = rest else {
        return false;
    };
    url.len() <= URL_MAX
        && !rest.is_empty()
        && !rest.starts_with('/')
        && !url.chars().any(|c| c.is_control() || c.is_whitespace())
}

/// A link to add with [`Sidebar::add_links`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewLink {
    pub label: String,
    pub url: String,
    pub access: Access,
    /// An icon word (`selfhst:sonarr`), used if Bottleship keeps that icon.
    pub icon: Option<String>,
}

/// Why an arrangement was not saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// No label, or more than [`LABEL_MAX`] characters.
    Label,
    /// Not an `http` or `https` address.
    Url,
    /// Not an icon Bottleship has.
    Icon,
    /// There is no such item.
    Missing,
    /// Too many links.
    TooManyLinks,
}

/// The sidebar's rows, kept in the same database.
#[derive(Clone)]
pub struct Sidebar {
    db: Db,
    /// The site being shown or edited: the main site unless [`Self::in_site`].
    site: HubSiteId,
}

impl Sidebar {
    pub fn new(db: Db) -> Self {
        Self {
            db,
            site: HubSiteId::MAIN,
        }
    }

    /// The same, for one site of the hub.
    pub fn in_site(mut self, site: HubSiteId) -> Self {
        self.site = site;
        self
    }

    pub async fn rows(&self) -> Result<Vec<Row>, AuthError> {
        let site = self.site;
        self.db
            .read(move |db| read_rows(db, site))
            .await
            .map_err(AuthError::Db)
    }

    /// Makes a row for every item in `visible` that has none (at the end),
    /// and removes the rows of things that no longer exist (`exist` is every
    /// page, website and app, hidden or not, so hiding one keeps its row).
    /// Called when an admin opens the Sidebar page.
    pub async fn sync(
        &self,
        _who: &AdminSession,
        visible: Vec<Candidate>,
        exist: Vec<(Kind, i64)>,
    ) -> Result<(), AuthError> {
        let site = self.site;
        self.db
            .call(move |db| {
                let transaction = db.transaction()?;
                let gone: Vec<i64> = read_rows(&transaction, site)?
                    .into_iter()
                    .filter(|row| {
                        row.kind != Kind::Link
                            && row
                                .target
                                .is_some_and(|target| !exist.contains(&(row.kind, target)))
                    })
                    .map(|row| row.id)
                    .collect();
                for id in gone {
                    transaction.execute(
                        "DELETE FROM sidebar_items WHERE id = ?1 AND hub_site_id = ?2",
                        (id, site),
                    )?;
                }
                for candidate in &visible {
                    let has: bool = transaction
                        .prepare(
                            "SELECT EXISTS (SELECT 1 FROM sidebar_items
                             WHERE kind = ?1 AND target = ?2 AND hub_site_id = ?3)",
                        )?
                        .query_row((candidate.kind.word(), candidate.target, site), |row| {
                            row.get(0)
                        })?;
                    if !has {
                        let next = next_position(&transaction, site)?;
                        transaction.execute(
                            "INSERT INTO sidebar_items (kind, target, position, hub_site_id)
                             VALUES (?1, ?2, ?3, ?4)",
                            (candidate.kind.word(), candidate.target, next, site),
                        )?;
                    }
                }
                transaction.commit()
            })
            .await
            .map_err(AuthError::Db)
    }

    /// Changes one row's label, icon and whether it shows. A `label` of
    /// `None` means "use the item's own name" (a link has no other name, so
    /// it must have one).
    pub async fn update(
        &self,
        _who: &AdminSession,
        id: i64,
        label: Option<&str>,
        icon: Option<&str>,
        shown: bool,
    ) -> Result<Result<(), Refused>, AuthError> {
        let label = label.map(|label| label.trim().to_string());
        if label.as_deref().is_some_and(|label| !label_ok(label)) {
            return Ok(Err(Refused::Label));
        }
        let icon = match icon.filter(|icon| !icon.is_empty()) {
            None => None,
            Some(text) => match Icon::parse(text) {
                Some(icon) => Some(icon.word()),
                None => return Ok(Err(Refused::Icon)),
            },
        };
        let site = self.site;
        self.db
            .call(move |db| {
                if let Some(word) = &icon
                    && !icon_exists(db, word)?
                {
                    return Ok(Err(Refused::Icon));
                }
                if label.is_none() {
                    let is_link: bool = db
                        .prepare(
                            "SELECT EXISTS (SELECT 1 FROM sidebar_items
                             WHERE id = ?1 AND kind = 'link' AND hub_site_id = ?2)",
                        )?
                        .query_row((id, site), |row| row.get(0))?;
                    if is_link {
                        return Ok(Err(Refused::Label));
                    }
                }
                let changed = db.execute(
                    "UPDATE sidebar_items SET label = ?1, icon = ?2, shown = ?3
                     WHERE id = ?4 AND hub_site_id = ?5",
                    (&label, &icon, i64::from(shown), id, site),
                )?;
                Ok(if changed == 0 {
                    Err(Refused::Missing)
                } else {
                    Ok(())
                })
            })
            .await
            .map_err(AuthError::Db)
    }

    /// Sets one row's icon (`None`: the standard one). The icon must be a
    /// built-in one, or one Bottleship has kept.
    pub async fn set_icon(
        &self,
        _who: &AdminSession,
        id: i64,
        icon: Option<&str>,
    ) -> Result<Result<(), Refused>, AuthError> {
        let icon = match icon.filter(|icon| !icon.is_empty()) {
            None => None,
            Some(text) => match Icon::parse(text) {
                Some(icon) => Some(icon.word()),
                None => return Ok(Err(Refused::Icon)),
            },
        };
        let site = self.site;
        self.db
            .call(move |db| {
                if let Some(word) = &icon
                    && !icon_exists(db, word)?
                {
                    return Ok(Err(Refused::Icon));
                }
                let changed = db.execute(
                    "UPDATE sidebar_items SET icon = ?1 WHERE id = ?2 AND hub_site_id = ?3",
                    (&icon, id, site),
                )?;
                // The standard icon chosen for an app: none is looked for.
                if icon.is_none() {
                    db.execute(
                        "UPDATE apps SET letter_chosen = 1
                          WHERE hub_site_id = ?2 AND id = (SELECT target FROM sidebar_items
                                WHERE id = ?1 AND hub_site_id = ?2 AND kind = 'app')",
                        (id, site),
                    )?;
                }
                Ok(if changed == 0 {
                    Err(Refused::Missing)
                } else {
                    Ok(())
                })
            })
            .await
            .map_err(AuthError::Db)
    }

    /// Moves a row up, down or to a place among the rows.
    pub async fn move_row(
        &self,
        _who: &AdminSession,
        id: i64,
        step: crate::order::Step,
    ) -> Result<bool, AuthError> {
        let site = self.site;
        self.db
            .call(move |db| {
                let transaction = db.transaction()?;
                let rows = read_rows(&transaction, site)?;
                let Some(at) = rows.iter().position(|row| row.id == id) else {
                    return Ok(false);
                };
                // Positions are rewritten 1..n so equal ones can't stick.
                let mut order: Vec<i64> = rows.iter().map(|row| row.id).collect();
                if !step.apply(&mut order, at) {
                    return Ok(true);
                }
                for (place, row_id) in order.iter().enumerate() {
                    transaction.execute(
                        "UPDATE sidebar_items SET position = ?1 WHERE id = ?2 AND hub_site_id = ?3",
                        (i64::try_from(place + 1).unwrap_or(i64::MAX), row_id, site),
                    )?;
                }
                transaction.commit()?;
                Ok(true)
            })
            .await
            .map_err(AuthError::Db)
    }

    /// Adds a link to somewhere else, at the end.
    pub async fn add_link(
        &self,
        _who: &AdminSession,
        label: &str,
        url: &str,
        access: &Access,
    ) -> Result<Result<i64, Refused>, AuthError> {
        let site = self.site;
        let label = label.trim().to_string();
        if !label_ok(&label) {
            return Ok(Err(Refused::Label));
        }
        let access = link_access(access);
        let url = url.trim().to_string();
        if !link_ok(&url) {
            return Ok(Err(Refused::Url));
        }
        self.db
            .call(move |db| {
                let links: i64 = db
                    .prepare(
                        "SELECT COUNT(*) FROM sidebar_items
                         WHERE kind = 'link' AND hub_site_id = ?1",
                    )?
                    .query_row([site], |row| row.get(0))?;
                if usize::try_from(links).unwrap_or(usize::MAX) >= MAX_LINKS {
                    return Ok(Err(Refused::TooManyLinks));
                }
                let next = next_position(db, site)?;
                db.execute(
                    "INSERT INTO sidebar_items (kind, url, label, position, visibility, min_rank, hub_site_id)
                     VALUES ('link', ?1, ?2, ?3, ?4, ?5, ?6)",
                    (
                        &url,
                        &label,
                        next,
                        access.word(),
                        access.min_rank_word(),
                        site,
                    ),
                )?;
                let id = db.last_insert_rowid();
                write_groups(db, id, &access)?;
                Ok(Ok(id))
            })
            .await
            .map_err(AuthError::Db)
    }

    /// Adds several links at the end, in order, all or none (#481: an
    /// import's apps). Each is checked as [`Self::add_link`] checks one; an
    /// icon that isn't kept is left off rather than refusing the lot.
    pub async fn add_links(
        &self,
        _who: &AdminSession,
        links: Vec<NewLink>,
    ) -> Result<Result<Vec<i64>, Refused>, AuthError> {
        let mut checked = Vec::with_capacity(links.len());
        for link in links {
            let label = link.label.trim().to_string();
            if !label_ok(&label) {
                return Ok(Err(Refused::Label));
            }
            let url = link.url.trim().to_string();
            if !link_ok(&url) {
                return Ok(Err(Refused::Url));
            }
            let icon = link
                .icon
                .as_deref()
                .and_then(Icon::parse)
                .map(|icon| icon.word());
            checked.push((label, url, link_access(&link.access), icon));
        }
        let site = self.site;
        self.db
            .call(move |db| {
                let transaction = db.transaction()?;
                let links: i64 = transaction
                    .prepare(
                        "SELECT COUNT(*) FROM sidebar_items
                         WHERE kind = 'link' AND hub_site_id = ?1",
                    )?
                    .query_row([site], |row| row.get(0))?;
                let had = usize::try_from(links).unwrap_or(usize::MAX);
                if had.saturating_add(checked.len()) > MAX_LINKS {
                    return Ok(Err(Refused::TooManyLinks));
                }
                let mut made = Vec::with_capacity(checked.len());
                for (label, url, access, icon) in &checked {
                    let icon = match icon {
                        Some(word) if icon_exists(&transaction, word)? => Some(word),
                        _ => None,
                    };
                    let next = next_position(&transaction, site)?;
                    transaction.execute(
                        "INSERT INTO sidebar_items
                         (kind, url, label, icon, position, visibility, min_rank, hub_site_id)
                         VALUES ('link', ?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                        (
                            url,
                            label,
                            icon,
                            next,
                            access.word(),
                            access.min_rank_word(),
                            site,
                        ),
                    )?;
                    let id = transaction.last_insert_rowid();
                    write_groups(&transaction, id, access)?;
                    made.push(id);
                }
                transaction.commit()?;
                Ok(Ok(made))
            })
            .await
            .map_err(AuthError::Db)
    }

    /// Sets who sees a link. Never "everyone": a visitor sees no sidebar.
    pub async fn set_link_access(
        &self,
        _who: &AdminSession,
        id: i64,
        access: &Access,
    ) -> Result<Result<(), Refused>, AuthError> {
        let site = self.site;
        let access = link_access(access);
        self.db
            .call(move |db| {
                let transaction = db.transaction()?;
                let changed = transaction.execute(
                    "UPDATE sidebar_items SET visibility = ?1, min_rank = ?2
                     WHERE id = ?3 AND kind = 'link' AND hub_site_id = ?4",
                    (access.word(), access.min_rank_word(), id, site),
                )?;
                if changed == 0 {
                    return Ok(Err(Refused::Missing));
                }
                write_groups(&transaction, id, &access)?;
                transaction.commit()?;
                Ok(Ok(()))
            })
            .await
            .map_err(AuthError::Db)
    }

    /// Removes a link. Pages, websites and apps can't be removed here: they
    /// are hidden instead, and go when the thing itself is deleted.
    pub async fn delete_link(&self, _who: &AdminSession, id: i64) -> Result<bool, AuthError> {
        let site = self.site;
        self.db
            .call(move |db| {
                Ok(db.execute(
                    "DELETE FROM sidebar_items
                     WHERE id = ?1 AND kind = 'link' AND hub_site_id = ?2",
                    (id, site),
                )? > 0)
            })
            .await
            .map_err(AuthError::Db)
    }
}

/// What a link may be set to: a visitor sees no sidebar, so "everyone" is
/// read as the narrowest rule.
fn link_access(access: &Access) -> Access {
    match access {
        Access::Everyone => Access::Admins,
        other => other.clone(),
    }
}

fn write_groups(db: &Connection, id: i64, access: &Access) -> rusqlite::Result<()> {
    db.execute("DELETE FROM sidebar_item_groups WHERE item_id = ?1", [id])?;
    if let Access::Groups(groups) = access {
        for group in groups {
            db.execute(
                "INSERT OR IGNORE INTO sidebar_item_groups (item_id, group_id)
                 SELECT ?1, id FROM groups WHERE id = ?2",
                (id, group.get()),
            )?;
        }
    }
    Ok(())
}

fn next_position(db: &Connection, site: HubSiteId) -> rusqlite::Result<i64> {
    db.prepare("SELECT COALESCE(MAX(position), 0) + 1 FROM sidebar_items WHERE hub_site_id = ?1")?
        .query_row([site], |row| row.get(0))
}

/// An app that moves to another site takes its place in the menu with it, at
/// the end of that site's menu; shown or not stays as it was.
pub fn move_app_place(db: &Connection, app: i64, to: HubSiteId) -> rusqlite::Result<()> {
    let at = next_position(db, to)?;
    db.execute(
        "UPDATE sidebar_items SET hub_site_id = ?1, position = ?2 WHERE kind = 'app' AND target = ?3",
        (to, at, app),
    )?;
    Ok(())
}

/// Gives an app its place in the menu: shown, or out of sight if it had no
/// place yet. An icon an admin picked stays.
pub fn place_app(
    db: &Connection,
    site: HubSiteId,
    app: i64,
    icon: Option<&str>,
    shown: bool,
) -> rusqlite::Result<()> {
    let icon = match icon {
        Some(word) if icon_exists(db, word)? => Some(word),
        _ => None,
    };
    let there = db.execute(
        "UPDATE sidebar_items SET icon = COALESCE(icon, ?1), shown = MAX(shown, ?2)
         WHERE kind = 'app' AND target = ?3 AND hub_site_id = ?4",
        (icon, shown, app, site),
    )?;
    if there == 0 {
        let next = next_position(db, site)?;
        db.execute(
            "INSERT INTO sidebar_items (kind, target, icon, position, shown, hub_site_id)
             VALUES ('app', ?1, ?2, ?3, ?4, ?5)",
            (app, icon, next, shown, site),
        )?;
    }
    Ok(())
}

/// The icons apps have on dashboards, by the app's number: that of the
/// dashboard app at the same address. An app set up in both places is one app
/// to the people using it, whichever place got the icon (#673).
pub fn borrowed_app_icons(
    db: &Connection,
    site: HubSiteId,
) -> rusqlite::Result<HashMap<i64, Icon>> {
    let mut statement = db.prepare(
        "SELECT a.id, b.icon FROM apps a
           JOIN board_apps b ON b.hub_site_id = a.hub_site_id
            AND rtrim(replace(replace(lower(b.address), 'https://', ''), 'http://', ''), '/') = a.address
          WHERE a.hub_site_id = ?1 AND b.icon IS NOT NULL
          ORDER BY b.id",
    )?;
    let mut icons = HashMap::new();
    let rows = statement.query_map([site], |row| {
        Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
    })?;
    for row in rows {
        let (app, word) = row?;
        if let Some(icon) = Icon::parse(&word) {
            icons.entry(app).or_insert(icon);
        }
    }
    Ok(icons)
}

/// Whether an app shows an icon: its menu entry's, or one it borrows.
pub fn app_has_icon(db: &Connection, site: HubSiteId, app: i64) -> rusqlite::Result<bool> {
    let own: bool = db
        .prepare(
            "SELECT EXISTS (SELECT 1 FROM sidebar_items
             WHERE kind = 'app' AND target = ?1 AND hub_site_id = ?2 AND icon IS NOT NULL)",
        )?
        .query_row((app, site), |row| row.get(0))?;
    Ok(own || borrowed_app_icons(db, site)?.contains_key(&app))
}

/// Gives an app's menu entry an icon Bottleship has, unless it has one.
/// Whether the entry is shown stays as it was; a new one is shown, as an app
/// with no entry yet is. An app deleted while its icon was looked for gets
/// none: a new entry would pass to a later app with the same number (#673).
pub fn give_app_icon(
    db: &Connection,
    site: HubSiteId,
    app: i64,
    word: &str,
) -> rusqlite::Result<()> {
    let app_there: bool = db
        .prepare("SELECT EXISTS (SELECT 1 FROM apps WHERE id = ?1 AND hub_site_id = ?2)")?
        .query_row((app, site), |row| row.get(0))?;
    if !app_there {
        return Ok(());
    }
    let there: bool = db
        .prepare(
            "SELECT EXISTS (SELECT 1 FROM sidebar_items
             WHERE kind = 'app' AND target = ?1 AND hub_site_id = ?2)",
        )?
        .query_row((app, site), |row| row.get(0))?;
    place_app(db, site, app, Some(word), !there)
}

/// Whether an icon can be used: built in, or kept.
pub fn icon_exists(db: &Connection, word: &str) -> rusqlite::Result<bool> {
    match Icon::parse(word) {
        Some(Icon::Ui(_)) => Ok(true),
        Some(Icon::Selfhst(slug)) => db
            .prepare("SELECT EXISTS (SELECT 1 FROM icons WHERE source = 'selfhst' AND slug = ?1)")?
            .query_row([slug], |row| row.get(0)),
        Some(Icon::Upload(id)) => db
            .prepare("SELECT EXISTS (SELECT 1 FROM icons WHERE source = 'upload' AND id = ?1)")?
            .query_row([id], |row| row.get(0)),
        None => Ok(false),
    }
}

fn read_rows(db: &Connection, site: HubSiteId) -> rusqlite::Result<Vec<Row>> {
    let mut statement = db.prepare(
        "SELECT id, kind, target, url, label, icon, position, shown, visibility, min_rank
         FROM sidebar_items WHERE hub_site_id = ?1 ORDER BY position, id",
    )?;
    let rows = statement
        .query_map([site], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<i64>>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, i64>(6)?,
                row.get::<_, i64>(7)?,
                row.get::<_, String>(8)?,
                row.get::<_, String>(9)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut groups = db
        .prepare("SELECT group_id FROM sidebar_item_groups WHERE item_id = ?1 ORDER BY group_id")?;
    let mut out = Vec::new();
    for (id, kind, target, url, label, icon, position, shown, word, min_rank) in rows {
        let Some(kind) = Kind::from_word(&kind) else {
            continue;
        };
        let ticked = groups
            .query_map([id], |row| row.get::<_, i64>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter()
            .map(GroupId::new)
            .collect();
        out.push(Row {
            id,
            kind,
            target,
            url,
            label,
            icon,
            position,
            shown: shown == 1,
            access: Access::from_words(&word, &min_rank, ticked),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn member() -> Viewer {
        Viewer::Member {
            rank: crate::auth::Rank::User,
            groups: Vec::new(),
        }
    }

    fn candidate(kind: Kind, target: i64, name: &str) -> Candidate {
        Candidate {
            kind,
            target,
            name: name.to_string(),
            href: format!("/{}/{target}", kind.word()),
            icon: None,
        }
    }

    #[test]
    fn a_borrowed_icon_shows_until_the_entry_has_its_own() {
        let mut app = candidate(Kind::App, 1, "Lidarr");
        app.icon = Some(Icon::Selfhst("lidarr".into()));
        let shown = |rows: &[Row]| {
            assemble(std::slice::from_ref(&app), rows, &Viewer::Admin)[0]
                .icon
                .word()
        };
        assert_eq!(shown(&[]), "selfhst:lidarr");
        let mut saved = row(1, Kind::App, 1, "Lidarr", 1, true);
        assert_eq!(shown(std::slice::from_ref(&saved)), "selfhst:lidarr");
        saved.icon = Some("ui:bell".into());
        assert_eq!(shown(&[saved]), "ui:bell");
    }

    #[test]
    fn an_app_borrows_from_the_dashboard_app_at_its_address_only()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut db = Connection::open_in_memory()?;
        crate::db::migrate(&mut db)?;
        db.execute_batch(
            "INSERT INTO apps (id, name, address, created_at) VALUES
                 (1, 'Lidarr', 'lidarr.example.com', 1), (2, 'Bazarr', 'bazarr.example.com', 1);
             INSERT INTO board_apps (name, address, icon, created_at) VALUES
                 ('Lidarr', 'https://Lidarr.example.com/', 'selfhst:lidarr', 1),
                 ('Other', 'https://bazarr.example.com/sub', 'selfhst:sonarr', 1);",
        )?;
        let site = HubSiteId::MAIN;
        let icons = borrowed_app_icons(&db, site)?;
        assert_eq!(icons.get(&1), Some(&Icon::Selfhst("lidarr".into())));
        assert_eq!(icons.get(&2), None);
        assert!(app_has_icon(&db, site, 1)?);
        assert!(!app_has_icon(&db, site, 2)?);
        Ok(())
    }

    #[test]
    fn giving_an_icon_leaves_a_hidden_entry_hidden() -> Result<(), Box<dyn std::error::Error>> {
        let mut db = Connection::open_in_memory()?;
        crate::db::migrate(&mut db)?;
        db.execute_batch(
            "INSERT INTO apps (id, name, address, created_at) VALUES
                 (1, 'Lidarr', 'lidarr.example.com', 1), (2, 'Bazarr', 'bazarr.example.com', 1);
             INSERT INTO sidebar_items (kind, target, position, shown) VALUES ('app', 1, 99, 0);",
        )?;
        for app in [1, 2] {
            give_app_icon(&db, HubSiteId::MAIN, app, "ui:bell")?;
        }
        let entry = |app: i64| {
            db.query_row(
                "SELECT shown, icon FROM sidebar_items WHERE kind = 'app' AND target = ?1",
                [app],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
            )
        };
        assert_eq!(entry(1)?, (0, "ui:bell".to_string()));
        // An app that is gone gets no entry.
        give_app_icon(&db, HubSiteId::MAIN, 9, "ui:bell")?;
        assert!(entry(9).is_err());
        assert_eq!(entry(2)?, (1, "ui:bell".to_string()));
        Ok(())
    }

    fn row(id: i64, kind: Kind, target: i64, label: &str, position: i64, shown: bool) -> Row {
        Row {
            id,
            kind,
            target: Some(target),
            url: None,
            label: Some(label.to_string()),
            icon: None,
            position,
            shown,
            access: Access::Admins,
        }
    }

    #[test]
    fn a_new_item_shows_at_the_end_with_its_own_name() {
        let entries = assemble(
            &[
                candidate(Kind::Page, 1, "Help"),
                candidate(Kind::Site, 2, "blog.example.com"),
            ],
            &[],
            &Viewer::Admin,
        );
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].label, "Help");
        assert_eq!(entries[0].icon, Icon::Ui("file-text".into()));
        assert_eq!(entries[1].icon, Icon::Ui("globe".into()));
    }

    #[test]
    fn saved_rows_set_order_label_icon_and_hiding() {
        let candidates = [
            candidate(Kind::Page, 1, "Help"),
            candidate(Kind::Page, 2, "News"),
            candidate(Kind::Page, 3, "Secret"),
            candidate(Kind::Page, 4, "Fresh"),
        ];
        let mut renamed = row(11, Kind::Page, 2, "Latest", 1, true);
        renamed.icon = Some("ui:bell".into());
        let rows = [
            row(10, Kind::Page, 1, "Help", 2, true),
            renamed,
            row(12, Kind::Page, 3, "Secret", 3, false),
        ];
        let entries = assemble(&candidates, &rows, &Viewer::Admin);
        let labels: Vec<&str> = entries.iter().map(|entry| entry.label.as_str()).collect();
        // News came first, Secret is switched off, Fresh has no row yet.
        assert_eq!(labels, ["Latest", "Help", "Fresh"]);
        assert_eq!(entries[0].icon, Icon::Ui("bell".into()));
    }

    #[test]
    fn a_row_for_something_this_person_cannot_see_adds_nothing() {
        // Item 5 is not among the candidates: deleted, or not for them.
        let rows = [row(10, Kind::Page, 5, "Staff only", 1, true)];
        let entries = assemble(&[candidate(Kind::Page, 1, "Help")], &rows, &Viewer::Admin);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].label, "Help");
        assert!(!entries.iter().any(|entry| entry.label == "Staff only"));
    }

    #[test]
    fn links_show_only_to_people_who_are_signed_in() {
        let link = Row {
            id: 1,
            kind: Kind::Link,
            target: None,
            url: Some("https://example.com/".into()),
            label: Some("Docs".into()),
            icon: None,
            position: 1,
            shown: true,
            access: Access::SignedIn,
        };
        assert_eq!(
            assemble(&[], std::slice::from_ref(&link), &member()).len(),
            1
        );
        assert!(assemble(&[], &[link], &Viewer::Anonymous).is_empty());
    }

    #[test]
    fn a_link_shows_only_to_the_people_its_access_names() {
        let mut link = Row {
            id: 1,
            kind: Kind::Link,
            target: None,
            url: Some("https://example.com/".into()),
            label: Some("Docs".into()),
            icon: None,
            position: 1,
            shown: true,
            access: Access::Admins,
        };
        let rows = |link: &Row| assemble(&[], std::slice::from_ref(link), &member()).len();
        assert_eq!(rows(&link), 0, "admins only is the start");
        assert_eq!(assemble(&[], &[link.clone()], &Viewer::Admin).len(), 1);
        link.access = Access::SignedIn;
        assert_eq!(rows(&link), 1);
        link.access = Access::RankAndAbove(crate::auth::Rank::PowerUser);
        assert_eq!(rows(&link), 0);
        link.access = Access::Groups(Vec::new());
        assert_eq!(rows(&link), 0);
    }

    #[test]
    fn a_row_with_no_label_follows_the_items_current_name() {
        let mut one = row(10, Kind::Page, 1, "Old name", 1, true);
        one.label = None;
        let entries = assemble(
            &[candidate(Kind::Page, 1, "New name")],
            &[one],
            &Viewer::Admin,
        );
        assert_eq!(entries[0].label, "New name");
    }

    #[test]
    fn labels_refuse_control_and_direction_characters() {
        assert!(label_ok("Help"));
        for bad in [
            "",
            "a\0b",
            "a\nb",
            "a\u{202e}b",
            "a\u{200b}b",
            &"x".repeat(25),
        ] {
            assert!(!label_ok(bad), "{bad:?}");
        }
    }

    #[test]
    fn a_damaged_link_row_never_reaches_the_page() {
        let link = Row {
            id: 1,
            kind: Kind::Link,
            target: None,
            url: Some("javascript:alert(1)".into()),
            label: Some("Bad".into()),
            icon: None,
            position: 1,
            shown: true,
            access: Access::SignedIn,
        };
        assert!(assemble(&[], &[link], &member()).is_empty());
    }

    #[test]
    fn only_http_and_https_links_are_taken() {
        assert!(link_ok("https://example.com/path?q=1"));
        assert!(link_ok("HTTP://nas.lan:8080"));
        for bad in [
            "javascript:alert(1)",
            "data:text/html,hi",
            "//example.com",
            "ftp://example.com",
            "https://",
            "https:///x",
            "https://exa mple.com",
            "https://example.com/\n",
            "",
        ] {
            assert!(!link_ok(bad), "{bad:?}");
        }
        assert!(!link_ok(&format!(
            "https://example.com/{}",
            "a".repeat(URL_MAX)
        )));
    }

    #[test]
    fn icons_are_read_back_only_when_they_are_ours() {
        assert_eq!(Icon::parse("ui:house"), Some(Icon::Ui("house".into())));
        assert_eq!(Icon::parse("ui:nope"), None);
        assert_eq!(
            Icon::parse("selfhst:plex"),
            Some(Icon::Selfhst("plex".into()))
        );
        assert_eq!(Icon::parse("selfhst:../x"), None);
        assert_eq!(Icon::parse("selfhst:Plex"), None);
        assert_eq!(Icon::parse("upload:7"), Some(Icon::Upload(7)));
        assert_eq!(Icon::parse("upload:x"), None);
        assert_eq!(Icon::parse("http://evil/x.png"), None);
    }

    #[test]
    fn long_names_are_shortened_to_fit() {
        let long = "A very long page title indeed";
        let short = shortened(long);
        assert_eq!(short.chars().count(), LABEL_MAX);
        assert!(short.ends_with('\u{2026}'));
        assert_eq!(shortened("Help"), "Help");
    }

    #[test]
    fn every_ui_icon_is_in_the_sprite() {
        let sprite = include_str!("../../static/icons/ui.svg");
        for name in UI_ICONS {
            assert!(sprite.contains(&format!("<symbol id=\"{name}\"")), "{name}");
        }
    }
}

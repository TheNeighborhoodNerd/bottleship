//! The themes admins make in the browser (0.0.5, stage 1): kept per site,
//! at most [`MAX_TEMPLATES`]. Anyone may read the live one, as every page is
//! drawn in it; listing and changing them needs an [`AdminSession`].

use std::net::IpAddr;

use rusqlite::{Connection, OptionalExtension, Row};

use super::AdminSession;
use super::activity::{self, Event, Record};
use super::looks::Picture;
use super::service::{Auth, AuthError};
use crate::hub_site::HubSiteId;
use crate::theme::manifest::Manifest;
use crate::theme::template::picture::{Drawn, KIND, Shades};
use crate::theme::template::{self, Side};

pub const MAX_TEMPLATES: i64 = 10;
/// The most a picture can be dimmed by choice.
pub const MAX_DIMMING: u8 = 95;

/// A template without its pictures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    pub key: String,
    pub manifest: Manifest,
    /// The shades of each side's picture, when it has one.
    pub light: Option<Shades>,
    pub dark: Option<Shades>,
    pub behind_pages: bool,
    pub dimming: u8,
    pub version: i64,
}

/// A template to add: new, copied, or read from a package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewTemplate {
    /// Its key is replaced by one of our own.
    pub manifest: Manifest,
    pub light: Option<Drawn>,
    pub dark: Option<Drawn>,
    pub behind_pages: bool,
    pub dimming: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemplateRefused {
    /// [`MAX_TEMPLATES`] already.
    Full,
    NotFound,
    /// The colours or the name don't pass the checks of a `theme.json`.
    Unfit,
}

const COLUMNS: &str = "key, manifest, light_shades, dark_shades, behind_pages, dimming, version";

/// A row, or `None` for one whose colours no longer read as a theme.
fn read(row: &Row<'_>) -> rusqlite::Result<Option<Template>> {
    let manifest: String = row.get(1)?;
    let shades = |at: usize| -> rusqlite::Result<Option<Shades>> {
        Ok(row
            .get::<_, Option<String>>(at)?
            .and_then(|text| Shades::read(&text)))
    };
    let (light, dark) = (shades(2)?, shades(3)?);
    let (key, behind_pages, dimming, version) =
        (row.get(0)?, row.get(4)?, row.get(5)?, row.get(6)?);
    Ok(Manifest::parse(manifest.as_bytes())
        .ok()
        .map(|manifest| Template {
            key,
            manifest,
            light,
            dark,
            behind_pages,
            dimming,
            version,
        }))
}

pub(super) fn find(
    db: &Connection,
    site: HubSiteId,
    key: &str,
) -> rusqlite::Result<Option<Template>> {
    Ok(db
        .prepare(&format!(
            "SELECT {COLUMNS} FROM theme_templates WHERE hub_site_id = ?1 AND key = ?2"
        ))?
        .query_row((site, key), read)
        .optional()?
        .flatten())
}

/// The manifest as it is kept, under `key`; `None` when it fails the checks
/// a `theme.json` gets, so nothing unreadable is ever stored.
fn kept(mut manifest: Manifest, key: &str) -> Option<String> {
    manifest.key = key.to_string();
    manifest.name = manifest.name.trim().to_string();
    manifest.description = manifest.description.trim().to_string();
    let json = serde_json::to_string(&manifest).ok()?;
    Manifest::parse(json.as_bytes()).ok().map(|_| json)
}

/// Browsers fetch the stylesheet again when the live look's version moves.
fn touch(db: &Connection, site: HubSiteId, key: &str) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE site_looks SET version = version + 1 WHERE hub_site_id = ?1 AND theme = ?2",
        (site, key),
    )?;
    Ok(())
}

fn picture_of(
    db: &Connection,
    site: HubSiteId,
    key: &str,
    side: Side,
) -> rusqlite::Result<Option<Picture>> {
    let column = match side {
        Side::Light => "light_picture",
        Side::Dark => "dark_picture",
    };
    Ok(db
        .prepare(&format!(
            "SELECT {column} FROM theme_templates WHERE hub_site_id = ?1 AND key = ?2"
        ))?
        .query_row((site, key), |row| row.get::<_, Option<Vec<u8>>>(0))
        .optional()?
        .flatten()
        .map(|data| Picture {
            content_type: KIND.to_string(),
            data,
        }))
}

fn insert(
    db: &Connection,
    site: HubSiteId,
    new: NewTemplate,
    now: i64,
) -> Result<Result<String, TemplateRefused>, AuthError> {
    let have: i64 = db.query_row(
        "SELECT COUNT(*) FROM theme_templates WHERE hub_site_id = ?1",
        [site],
        |row| row.get(0),
    )?;
    if have >= MAX_TEMPLATES {
        return Ok(Err(TemplateRefused::Full));
    }
    let key = template::new_key().ok_or(AuthError::Random)?;
    let Some(manifest) = kept(new.manifest, &key) else {
        return Ok(Err(TemplateRefused::Unfit));
    };
    let split = |drawn: Option<Drawn>| match drawn {
        Some(drawn) => (Some(drawn.jpeg), Some(drawn.shades.stored())),
        None => (None, None),
    };
    let (light, light_shades) = split(new.light);
    let (dark, dark_shades) = split(new.dark);
    db.execute(
        "INSERT INTO theme_templates
             (hub_site_id, key, manifest, light_picture, light_shades, dark_picture, dark_shades,
              behind_pages, dimming, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        (
            site,
            &key,
            manifest,
            light,
            light_shades,
            dark,
            dark_shades,
            new.behind_pages,
            new.dimming.min(MAX_DIMMING),
            now,
        ),
    )?;
    Ok(Ok(key))
}

impl Auth {
    /// This site's templates, oldest first.
    pub async fn templates(&self) -> Result<Vec<Template>, AuthError> {
        let site = self.site();
        self.read(move |db, _| {
            Ok(db
                .prepare(&format!(
                    "SELECT {COLUMNS} FROM theme_templates
                     WHERE hub_site_id = ?1 ORDER BY created_at, key"
                ))?
                .query_map([site], read)?
                .collect::<rusqlite::Result<Vec<_>>>()?
                .into_iter()
                .flatten()
                .collect())
        })
        .await
    }

    /// One of this site's templates.
    pub async fn template(&self, key: &str) -> Result<Option<Template>, AuthError> {
        if !template::is_key(key) {
            return Ok(None);
        }
        let site = self.site();
        let key = key.to_string();
        self.read(move |db, _| Ok(find(db, site, &key)?)).await
    }

    /// A template's picture, for its editor and its package.
    pub async fn template_picture(
        &self,
        _who: &AdminSession,
        key: &str,
        side: Side,
    ) -> Result<Option<Picture>, AuthError> {
        let site = self.site();
        let key = key.to_string();
        self.read(move |db, _| Ok(picture_of(db, site, &key, side)?))
            .await
    }

    /// The picture of the template that is live, for anyone.
    pub async fn live_template_picture(&self, side: Side) -> Result<Option<Picture>, AuthError> {
        let site = self.site();
        self.read(move |db, _| {
            let theme: Option<String> = db
                .prepare("SELECT theme FROM site_looks WHERE hub_site_id = ?1 AND id = 1")?
                .query_row([site], |row| row.get(0))
                .optional()?;
            Ok(match theme {
                Some(key) => picture_of(db, site, &key, side)?,
                None => None,
            })
        })
        .await
    }

    /// Adds a template and gives its key. It isn't live until it is applied.
    pub async fn add_template(
        &self,
        who: &AdminSession,
        new: NewTemplate,
        from: IpAddr,
        now: i64,
    ) -> Result<Result<String, TemplateRefused>, AuthError> {
        let site = self.site();
        let actor = who.account_id();
        self.run(move |db, _| {
            let name = new.manifest.name.clone();
            let added = insert(db, site, new, now)?;
            if added.is_ok() {
                record(db, now, actor, from, ("", &name))?;
            }
            Ok(added)
        })
        .await
    }

    /// Changes a template's name, colours, font, corners and picture choices.
    /// When it is live, everyone sees the change at once.
    #[allow(clippy::too_many_arguments)]
    pub async fn save_template(
        &self,
        who: &AdminSession,
        key: &str,
        manifest: Manifest,
        behind_pages: bool,
        dimming: u8,
        from: IpAddr,
        now: i64,
    ) -> Result<Result<(), TemplateRefused>, AuthError> {
        let site = self.site();
        let actor = who.account_id();
        let key = key.to_string();
        self.run(move |db, _| {
            let Some(before) = find(db, site, &key)? else {
                return Ok(Err(TemplateRefused::NotFound));
            };
            let name = manifest.name.clone();
            let Some(json) = kept(manifest, &key) else {
                return Ok(Err(TemplateRefused::Unfit));
            };
            db.execute(
                "UPDATE theme_templates SET manifest = ?3, behind_pages = ?4, dimming = ?5,
                     version = version + 1
                 WHERE hub_site_id = ?1 AND key = ?2",
                (site, &key, json, behind_pages, dimming.min(MAX_DIMMING)),
            )?;
            touch(db, site, &key)?;
            record(db, now, actor, from, (&before.manifest.name, &name))?;
            Ok(Ok(()))
        })
        .await
    }

    /// Sets or takes away one side's picture.
    pub async fn set_template_picture(
        &self,
        who: &AdminSession,
        key: &str,
        side: Side,
        drawn: Option<Drawn>,
        from: IpAddr,
        now: i64,
    ) -> Result<Result<(), TemplateRefused>, AuthError> {
        let site = self.site();
        let actor = who.account_id();
        let key = key.to_string();
        self.run(move |db, _| {
            let Some(before) = find(db, site, &key)? else {
                return Ok(Err(TemplateRefused::NotFound));
            };
            let (picture, shades) = match side {
                Side::Light => ("light_picture", "light_shades"),
                Side::Dark => ("dark_picture", "dark_shades"),
            };
            let (data, found) = match drawn {
                Some(drawn) => (Some(drawn.jpeg), Some(drawn.shades.stored())),
                None => (None, None),
            };
            db.execute(
                &format!(
                    "UPDATE theme_templates SET {picture} = ?3, {shades} = ?4,
                         version = version + 1
                     WHERE hub_site_id = ?1 AND key = ?2"
                ),
                (site, &key, data, found),
            )?;
            touch(db, site, &key)?;
            let name = &before.manifest.name;
            record(db, now, actor, from, (name, name))?;
            Ok(Ok(()))
        })
        .await
    }

    /// A second template like this one, under `name`.
    pub async fn copy_template(
        &self,
        who: &AdminSession,
        key: &str,
        name: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<Result<String, TemplateRefused>, AuthError> {
        let site = self.site();
        let actor = who.account_id();
        let (key, name) = (key.to_string(), name.to_string());
        self.run(move |db, _| {
            let Some(original) = find(db, site, &key)? else {
                return Ok(Err(TemplateRefused::NotFound));
            };
            let drawn = |side, shades: Option<Shades>| -> rusqlite::Result<Option<Drawn>> {
                Ok(picture_of(db, site, &key, side)?
                    .zip(shades)
                    .map(|(picture, shades)| Drawn {
                        jpeg: picture.data,
                        shades,
                    }))
            };
            let copy = NewTemplate {
                light: drawn(Side::Light, original.light)?,
                dark: drawn(Side::Dark, original.dark)?,
                manifest: Manifest {
                    name: name.clone(),
                    ..original.manifest
                },
                behind_pages: original.behind_pages,
                dimming: original.dimming,
            };
            let added = insert(db, site, copy, now)?;
            if added.is_ok() {
                record(db, now, actor, from, ("", &name))?;
            }
            Ok(added)
        })
        .await
    }

    /// Deletes a template. If it is live the site goes back to Default, and
    /// Undo can't bring back a look that used it.
    pub async fn delete_template(
        &self,
        who: &AdminSession,
        key: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<bool, AuthError> {
        let site = self.site();
        let actor = who.account_id();
        let key = key.to_string();
        self.run(move |db, _| {
            let before = find(db, site, &key)?;
            let gone = db.execute(
                "DELETE FROM theme_templates WHERE hub_site_id = ?1 AND key = ?2",
                (site, &key),
            )?;
            if gone == 0 {
                return Ok(false);
            }
            db.execute(
                "DELETE FROM site_looks WHERE hub_site_id = ?1 AND id = 2 AND theme = ?2",
                (site, &key),
            )?;
            db.execute(
                "UPDATE site_looks SET theme = 'standard', version = version + 1
                 WHERE hub_site_id = ?1 AND id = 1 AND theme = ?2",
                (site, &key),
            )?;
            let name = before.map(|before| before.manifest.name).unwrap_or(key);
            record(db, now, actor, from, (&name, ""))?;
            Ok(true)
        })
        .await
    }
}

fn record(
    db: &Connection,
    now: i64,
    who: super::AccountId,
    from: IpAddr,
    change: (&str, &str),
) -> Result<(), AuthError> {
    activity::record(
        db,
        now,
        Record::new(Event::SettingChanged, Some(who), Some(from))
            .subject("theme_template")
            .change(change.0, change.1),
    )?;
    Ok(())
}

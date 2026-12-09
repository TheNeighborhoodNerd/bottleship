//! The site's logo and its "page not found" page (roadmap step 21, f30 and
//! f29). Both are chosen by an admin on the Settings page.
//!
//! The logo is public (it is on the sign-in screen anyway), so anyone may
//! read it. It is checked by its first bytes, never trusted by its name, and
//! SVG is refused because it can hold scripts.

use std::net::IpAddr;

use crate::hub_site::HubSiteId;
use rusqlite::OptionalExtension;

use super::AdminSession;
use super::activity::{self, Event, Record};
use super::service::{Auth, AuthError};
use super::settings;

/// The newest logo version ever handed out (a setting, so it survives
/// removing the logo).
const LOGO_VERSION_SETTING: &str = "logo_version";

/// The biggest logo, in bytes: 1 MB.
pub const MAX_LOGO_BYTES: usize = 1024 * 1024;

/// The logo, as served.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Logo {
    pub content_type: String,
    pub data: Vec<u8>,
    pub version: i64,
}

/// Why a logo was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogoRefused {
    TooBig,
    /// Not a PNG, JPEG, GIF or WebP picture (SVG included).
    NotAPicture,
}

impl Auth {
    /// The logo, if there is one. Anyone may read it.
    pub async fn logo(&self) -> Result<Option<Logo>, AuthError> {
        let site = self.site();
        self.read(move |db, _| {
            Ok(db
                .prepare(
                    "SELECT content_type, data, version FROM site_logo WHERE hub_site_id = ?1",
                )?
                .query_row([site], |row| {
                    Ok(Logo {
                        content_type: row.get(0)?,
                        data: row.get(1)?,
                        version: row.get(2)?,
                    })
                })
                .optional()?)
        })
        .await
    }

    /// Saves a new logo, replacing any other. The version goes up so
    /// browsers fetch the new picture.
    pub async fn set_logo(
        &self,
        who: &AdminSession,
        bytes: Vec<u8>,
        from: IpAddr,
        now: i64,
    ) -> Result<Result<(), LogoRefused>, AuthError> {
        let site = self.site();
        if bytes.len() > MAX_LOGO_BYTES {
            return Ok(Err(LogoRefused::TooBig));
        }
        let Some(kind) = crate::content::picture_kind(&bytes) else {
            return Ok(Err(LogoRefused::NotAPicture));
        };
        let actor = who.account_id();
        self.run(move |db, _| {
            // Never goes back, even after "Remove the logo": a browser that
            // kept version 3 must not be handed a different picture that is
            // also called version 1 and 2.
            let last: i64 = settings::read_site_value(db, site, LOGO_VERSION_SETTING)?
                .and_then(|text| text.parse().ok())
                .unwrap_or(0);
            let kept: i64 = db
                .prepare("SELECT COALESCE(MAX(version), 0) FROM site_logo WHERE hub_site_id = ?1")?
                .query_row([site], |row| row.get(0))?;
            let version = last.max(kept) + 1;
            settings::write_site_value(db, site, LOGO_VERSION_SETTING, &version.to_string())?;
            db.prepare(
                "INSERT INTO site_logo (hub_site_id, content_type, data, version) VALUES (?4, ?1, ?2, ?3)
                 ON CONFLICT (hub_site_id) DO UPDATE SET
                     content_type = excluded.content_type, data = excluded.data,
                     version = excluded.version",
            )?
            .execute((kind, &bytes, version, site))?;
            activity::record(
                db,
                now,
                Record::new(Event::LogoChanged, Some(actor), Some(from))
                    .subject(kind)
                    .change("", &format!("{} KB", bytes.len().div_ceil(1024))),
            )?;
            Ok(Ok(()))
        })
        .await
    }

    /// Removes the logo. Returns false if there was none.
    pub async fn remove_logo(
        &self,
        who: &AdminSession,
        from: IpAddr,
        now: i64,
    ) -> Result<bool, AuthError> {
        let site = self.site();
        let actor = who.account_id();
        self.run(move |db, _| {
            let removed = db.execute("DELETE FROM site_logo WHERE hub_site_id = ?1", [site])? > 0;
            if removed {
                activity::record(
                    db,
                    now,
                    Record::new(Event::LogoChanged, Some(actor), Some(from)).change("logo", "none"),
                )?;
            }
            Ok(removed)
        })
        .await
    }

    /// The page chosen as the "page not found" page, by number. `None` when
    /// none is chosen, or the chosen one was deleted or is no longer open to
    /// everyone (so a private page is never shown to strangers by this).
    pub async fn not_found_page(&self) -> Result<Option<i64>, AuthError> {
        let site = self.site();
        self.read(move |db, _| Ok(read_not_found_page(db, site)?))
            .await
    }

    /// Chooses the "page not found" page (`None`: Bottleship's own). Only a page
    /// open to everyone and not a draft may be chosen. Returns false for
    /// any other.
    pub async fn set_not_found_page(
        &self,
        who: &AdminSession,
        page: Option<i64>,
        from: IpAddr,
        now: i64,
    ) -> Result<bool, AuthError> {
        let site = self.site();
        let actor = who.account_id();
        self.run(move |db, _| {
            if let Some(id) = page {
                let open: bool = db
                    .prepare(
                        "SELECT EXISTS (SELECT 1 FROM pages
                         WHERE id = ?1 AND hub_site_id = ?2
                           AND visibility = 'everyone' AND draft = 0)",
                    )?
                    .query_row((id, site), |row| row.get(0))?;
                if !open {
                    return Ok(false);
                }
            }
            let before = read_not_found_page(db, site)?;
            if before != page {
                let text = |id: Option<i64>| id.map_or_else(String::new, |id| id.to_string());
                settings::write_site_value(
                    db,
                    site,
                    settings::NOT_FOUND_PAGE_SETTING,
                    &text(page),
                )?;
                activity::record(
                    db,
                    now,
                    Record::new(Event::SettingChanged, Some(actor), Some(from))
                        .subject(settings::NOT_FOUND_PAGE_SETTING)
                        .change(&text(before), &text(page)),
                )?;
            }
            Ok(true)
        })
        .await
    }
}

/// The chosen page, only while it is still open to everyone.
fn read_not_found_page(
    db: &rusqlite::Connection,
    site: HubSiteId,
) -> rusqlite::Result<Option<i64>> {
    let chosen = settings::read_site_value(db, site, settings::NOT_FOUND_PAGE_SETTING)?;
    let Some(id) = chosen.and_then(|text| text.parse::<i64>().ok()) else {
        return Ok(None);
    };
    let open: bool = db
        .prepare(
            "SELECT EXISTS (SELECT 1 FROM pages
             WHERE id = ?1 AND hub_site_id = ?2
                   AND visibility = 'everyone' AND draft = 0)",
        )?
        .query_row((id, site), |row| row.get(0))?;
    Ok(open.then_some(id))
}

//! The owner's look, theme packages and people's own accessibility switches
//! (roadmap step 24, `s32`).
//!
//! The live look is row 1 of `site_looks`; row 2 is the look as it was
//! before the last Apply, which Undo puts back (2026-11-20: no preview or
//! draft any more). Anyone may read the live look. Changing anything needs an
//! [`AdminSession`]. Values are checked by the web page and again by the
//! table's `CHECK`s, so a colour that isn't exactly `#rrggbb` can't be stored.

use std::net::IpAddr;

use crate::hub_site::HubSiteId;
use crate::theme::template::Side;
use crate::theme::template::picture::{KIND, Shades};
use rusqlite::{Connection, OptionalExtension};

use super::activity::{self, Event, Record};
use super::service::{Auth, AuthError};
use super::settings::{self, Look};
use super::{AccountId, AdminSession};

/// A look the owner is choosing: everything but the picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LookChoice {
    pub theme: String,
    pub accent: Option<String>,
    pub font: Option<String>,
    pub corners: Option<String>,
    /// A colour set of the theme's scene (step 26), or `None` for its own.
    pub colour_set: Option<String>,
    /// `Some("one")`: Default's icons on one colour, not many
    /// (2026-11-29). `None`: many.
    pub icons: Option<String>,
    /// The top bar's way of naming its items (`crate::theme::top_bar`):
    /// `Some("letter")`, `Some("name")`, or `None` for letter and name.
    pub top_bar: Option<String>,
    /// Cyberpunk's board strengths (`crate::theme::board::Board::stored`),
    /// or `None` for the defaults (2026-12-03).
    pub board: Option<String>,
    /// Default's globe (`crate::theme::globe::Globe::stored`), or `None`
    /// for the defaults (2026-12-19).
    pub globe: Option<String>,
    /// How pages move (`crate::theme::manifest::Motion`), or `None` for the
    /// theme's own (#547).
    pub motion: Option<String>,
}

/// What an Apply does with the background picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackgroundChange {
    /// Keep the live look's picture.
    Keep,
    Remove,
    /// A new picture; `kind` is its checked media type.
    Set {
        kind: &'static str,
        bytes: Vec<u8>,
    },
}

/// An installed theme package, without its files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageInfo {
    pub key: String,
    /// The checked `theme.json`.
    pub manifest: String,
    pub has_preview: bool,
    pub has_font: bool,
    pub has_background: bool,
    pub installed_at: i64,
}

/// A picture, as served.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub content_type: String,
    pub data: Vec<u8>,
}

/// One person's own switches: they change nothing for anyone else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PersonalLook {
    pub high_contrast: bool,
    pub larger_text: bool,
    pub less_motion: bool,
    /// Rows a page in lists; `None`: each list's own number.
    pub rows: Option<usize>,
}

/// The stored number for [`PersonalLook::rows`]: 0 is all.
fn rows_kept(rows: Option<usize>) -> Option<i64> {
    match rows {
        Some(crate::web::user_table::ALL) => Some(0),
        rows => rows.and_then(|rows| i64::try_from(rows).ok()),
    }
}

/// And back.
fn rows_read(kept: Option<i64>) -> Option<usize> {
    match kept? {
        0 => Some(crate::web::user_table::ALL),
        rows => usize::try_from(rows).ok(),
    }
}

/// Reads row `id` of `site_looks`.
pub(super) fn read_row(
    db: &Connection,
    site: HubSiteId,
    id: i64,
) -> rusqlite::Result<Option<Look>> {
    let row = db
        .prepare(
            "SELECT theme, accent, font, corners, version, background IS NOT NULL, colour_set, icons, board, top_bar, globe, motion
             FROM site_looks WHERE hub_site_id = ?1 AND id = ?2",
        )?
        .query_row((site, id), |row| {
            Ok(Look {
                theme: row.get(0)?,
                accent: row.get(1)?,
                font: row.get(2)?,
                corners: row.get(3)?,
                version: row.get(4)?,
                has_background: row.get(5)?,
                colour_set: row.get(6)?,
                icons: row.get(7)?,
                board: row.get(8)?,
                top_bar: row.get(9)?,
                globe: row.get(10)?,
                motion: row.get(11)?,
                ..Look::default()
            })
        })
        .optional()?;
    let Some(mut look) = row else {
        return Ok(None);
    };
    // A look saved with a retired theme after its migration ran, such as
    // from an older backup's settings: Kraken and Bloodtide are Pirate's two
    // sides; Paper, Plain and the eight themes once folded into Plain are
    // Default (2026-12-20). None of them has a colour set now.
    // Once one of them has been downloaded (0.0.6) it can be picked again, so
    // it is read as saved. A choice from before the download was forgotten
    // then (`keep_downloaded_theme`).
    if let Some(theme) = crate::theme::builtin::retired(&look.theme)
        && !db
            .prepare("SELECT EXISTS (SELECT 1 FROM downloaded_themes WHERE key = ?1)")?
            .query_row([&look.theme], |row| row.get::<_, bool>(0))?
    {
        look.theme = theme.to_string();
        look.colour_set = None;
    }
    if !look.has_background {
        (look.has_background, look.package_shades) = db
            .prepare(
                "SELECT background IS NOT NULL OR background_dark IS NOT NULL,
                        background_shades, background_dark_shades
                 FROM theme_packages WHERE key = ?1",
            )?
            .query_row([&look.theme], |row| {
                let shades = |at| -> rusqlite::Result<Option<Shades>> {
                    let stored: Option<String> = row.get(at)?;
                    Ok(stored.and_then(|text| Shades::read(&text)))
                };
                Ok((row.get(0)?, [shades(1)?, shades(2)?]))
            })
            .optional()?
            .unwrap_or_default();
    }
    Ok(Some(look))
}

fn log(
    db: &Connection,
    now: i64,
    who: AccountId,
    from: IpAddr,
    subject: &str,
    change: (&str, &str),
) -> Result<(), AuthError> {
    activity::record(
        db,
        now,
        Record::new(Event::SettingChanged, Some(who), Some(from))
            .subject(subject)
            .change(change.0, change.1),
    )?;
    Ok(())
}

impl Auth {
    /// The live look. Anyone may read it: every page, signed in or not, is
    /// drawn in it.
    pub async fn look(&self) -> Result<Look, AuthError> {
        let site = self.site();
        self.read(move |db, _| Ok(settings::read_look(db, site)?))
            .await
    }

    /// Whether there is a look to go back to (row 2: the look as it was
    /// before the last Apply), for the Look page's Undo.
    pub async fn has_previous_look(&self) -> Result<bool, AuthError> {
        let site = self.site();
        self.read(move |db, _| Ok(read_row(db, site, 2)?.is_some()))
            .await
    }

    /// The live background picture. The look's own picture wins over its
    /// theme package's.
    pub async fn background(&self) -> Result<Option<Picture>, AuthError> {
        let site = self.site();
        self.read(move |db, _| {
            let own: Option<(Option<String>, Option<Vec<u8>>, String)> = db
                .prepare("SELECT background_type, background, theme FROM site_looks WHERE hub_site_id = ?1 AND id = 1")?
                .query_row([site], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
                .optional()?;
            let Some((kind, data, theme)) = own else {
                return Ok(None);
            };
            if let (Some(content_type), Some(data)) = (kind, data) {
                return Ok(Some(Picture { content_type, data }));
            }
            Ok(db
                .prepare("SELECT background_type, background FROM theme_packages WHERE key = ?1")?
                .query_row([theme], |row| {
                    Ok((
                        row.get::<_, Option<String>>(0)?,
                        row.get::<_, Option<Vec<u8>>>(1)?,
                    ))
                })
                .optional()?
                .and_then(|(kind, data)| {
                    Some(Picture {
                        content_type: kind?,
                        data: data?,
                    })
                }))
        })
        .await
    }

    /// One side's picture of the live look's theme package. The dark side
    /// without one of its own shows the other.
    pub async fn package_picture(&self, side: Side) -> Result<Option<Picture>, AuthError> {
        let site = self.site();
        self.read(move |db, _| {
            let found = db
                .prepare(
                    "SELECT p.background_type, p.background, p.background_dark
                     FROM site_looks l JOIN theme_packages p ON p.key = l.theme
                     WHERE l.hub_site_id = ?1 AND l.id = 1",
                )?
                .query_row([site], |row| {
                    Ok((
                        row.get::<_, Option<String>>(0)?,
                        row.get::<_, Option<Vec<u8>>>(1)?,
                        row.get::<_, Option<Vec<u8>>>(2)?,
                    ))
                })
                .optional()?;
            Ok(found.and_then(|(kind, light, dark)| {
                if let (Side::Dark, Some(data)) = (side, dark) {
                    let content_type = KIND.to_string();
                    return Some(Picture { content_type, data });
                }
                Some(Picture {
                    content_type: kind?,
                    data: light?,
                })
            }))
        })
        .await
    }

    /// The `font.woff2` of the live look's theme package.
    pub async fn own_font(&self) -> Result<Option<Vec<u8>>, AuthError> {
        let site = self.site();
        self.read(move |db, _| {
            Ok(db
                .prepare(
                    "SELECT p.font FROM site_looks l JOIN theme_packages p ON p.key = l.theme
                     WHERE l.hub_site_id = ?1 AND l.id = 1",
                )?
                .query_row([site], |row| row.get::<_, Option<Vec<u8>>>(0))
                .optional()?
                .flatten())
        })
        .await
    }

    /// Makes the form the live look at once (2026-11-20: no preview or
    /// draft). The look it replaces is kept as row 2, so Undo can put it
    /// back. The caller has checked every value.
    pub async fn apply_look(
        &self,
        who: &AdminSession,
        choice: LookChoice,
        background: BackgroundChange,
        from: IpAddr,
        now: i64,
    ) -> Result<(), AuthError> {
        let site = self.site();
        let actor = who.account_id();
        self.run(move |db, _| {
            let before = read_row(db, site, 1)?.unwrap_or_default();
            // The look as it is now becomes the one Undo puts back.
            db.execute(
                "DELETE FROM site_looks WHERE hub_site_id = ?1 AND id = 2",
                [site],
            )?;
            db.execute(
                "INSERT INTO site_looks
                     (hub_site_id, id, theme, accent, font, corners, background_type, background, version, colour_set, icons, board, top_bar, globe, motion)
                 SELECT hub_site_id, 2, theme, accent, font, corners, background_type, background, version, colour_set, icons, board, top_bar, globe, motion
                   FROM site_looks WHERE hub_site_id = ?1 AND id = 1",
                [site],
            )?;
            let (kind, data): (Option<String>, Option<Vec<u8>>) = match background {
                BackgroundChange::Keep => db
                    .prepare(
                        "SELECT background_type, background FROM site_looks
                         WHERE hub_site_id = ?1 AND id = 1",
                    )?
                    .query_row([site], |row| Ok((row.get(0)?, row.get(1)?)))
                    .optional()?
                    .unwrap_or((None, None)),
                BackgroundChange::Remove => (None, None),
                BackgroundChange::Set { kind, bytes } => (Some(kind.to_string()), Some(bytes)),
            };
            db.prepare(
                "INSERT INTO site_looks
                     (hub_site_id, id, theme, accent, font, corners, background_type, background, version, colour_set, icons, board, top_bar, globe, motion)
                 VALUES (?8, 1, ?1, ?2, ?3, ?4, ?5, ?6, 1, ?7, ?9, ?10, ?11, ?12, ?13)
                 ON CONFLICT (hub_site_id, id) DO UPDATE SET
                     theme = excluded.theme, accent = excluded.accent, font = excluded.font,
                     corners = excluded.corners, background_type = excluded.background_type,
                     background = excluded.background, colour_set = excluded.colour_set,
                     icons = excluded.icons, board = excluded.board, top_bar = excluded.top_bar,
                     globe = excluded.globe, motion = excluded.motion,
                     version = site_looks.version + 1",
            )?
            .execute((
                &choice.theme,
                &choice.accent,
                &choice.font,
                &choice.corners,
                &kind,
                &data,
                &choice.colour_set,
                site,
                &choice.icons,
                &choice.board,
                &choice.top_bar,
                &choice.globe,
                &choice.motion,
            ))?;
            log(db, now, actor, from, "look", (&before.theme, &choice.theme))?;
            Ok(())
        })
        .await
    }

    /// Puts back the look from before the last Apply. False when there is
    /// none. Undo is used up: a second Undo has nothing to go back to.
    pub async fn undo_look(
        &self,
        who: &AdminSession,
        from: IpAddr,
        now: i64,
    ) -> Result<bool, AuthError> {
        let site = self.site();
        let actor = who.account_id();
        // `run` holds one transaction around all of it.
        self.run(move |db, _| {
            let Some(previous) = read_row(db, site, 2)? else {
                return Ok(false);
            };
            let before = read_row(db, site, 1)?.unwrap_or_default();
            db.execute(
                "UPDATE site_looks SET
                     theme = p.theme, accent = p.accent, font = p.font, corners = p.corners,
                     background = p.background, background_type = p.background_type,
                     colour_set = p.colour_set, icons = p.icons, board = p.board, top_bar = p.top_bar,
                     globe = p.globe, motion = p.motion,
                     version = site_looks.version + 1
                 FROM (SELECT * FROM site_looks WHERE hub_site_id = ?1 AND id = 2) AS p
                 WHERE site_looks.hub_site_id = ?1 AND site_looks.id = 1",
                [site],
            )?;
            db.execute(
                "DELETE FROM site_looks WHERE hub_site_id = ?1 AND id = 2",
                [site],
            )?;
            log(
                db,
                now,
                actor,
                from,
                "look",
                (&before.theme, &previous.theme),
            )?;
            Ok(true)
        })
        .await
    }

    /// The installed packages, by key.
    pub async fn packages(&self) -> Result<Vec<PackageInfo>, AuthError> {
        self.read(move |db, _| {
            Ok(db
                .prepare(
                    "SELECT key, manifest, preview IS NOT NULL, font IS NOT NULL,
                            background IS NOT NULL, installed_at
                     FROM theme_packages
                     WHERE plugin IS NULL OR plugin IN (SELECT key FROM plugins WHERE enabled = 1)
                     ORDER BY key",
                )?
                .query_map([], |row| {
                    Ok(PackageInfo {
                        key: row.get(0)?,
                        manifest: row.get(1)?,
                        has_preview: row.get(2)?,
                        has_font: row.get(3)?,
                        has_background: row.get(4)?,
                        installed_at: row.get(5)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?)
        })
        .await
    }

    /// One package's checked `theme.json`.
    pub async fn package_manifest(&self, key: &str) -> Result<Option<String>, AuthError> {
        let key = key.to_string();
        self.read(move |db, _| {
            Ok(db
                .prepare("SELECT manifest FROM theme_packages WHERE key = ?1")?
                .query_row([key], |row| row.get(0))
                .optional()?)
        })
        .await
    }

    /// One package's preview picture.
    pub async fn package_preview(&self, key: &str) -> Result<Option<Picture>, AuthError> {
        let key = key.to_string();
        self.read(move |db, _| {
            Ok(db
                .prepare("SELECT preview_type, preview FROM theme_packages WHERE key = ?1")?
                .query_row([key], |row| {
                    Ok((
                        row.get::<_, Option<String>>(0)?,
                        row.get::<_, Option<Vec<u8>>>(1)?,
                    ))
                })
                .optional()?
                .and_then(|(kind, data)| {
                    Some(Picture {
                        content_type: kind?,
                        data: data?,
                    })
                }))
        })
        .await
    }

    /// Back to the Default theme with no choices on top, no draft and no
    /// custom CSS, from the server's own command line (`bottleship theme
    /// reset`), for a look that has made Bottleship unusable. Installed
    /// packages stay installed. The linter keeps this away from web pages.
    pub async fn reset_look_from_server_shell(&self, now: i64) -> Result<(), AuthError> {
        let site = self.site();
        self.run(move |db, _| {
            let before = read_row(db, site, 1)?.unwrap_or_default().theme;
            db.execute(
                "DELETE FROM site_looks WHERE hub_site_id = ?1 AND id = 2",
                [site],
            )?;
            db.execute(
                "INSERT INTO site_looks (hub_site_id, id, theme, version) VALUES (?1, 1, 'standard', 1)
                 ON CONFLICT (hub_site_id, id) DO UPDATE SET
                     theme = 'standard', accent = NULL, font = NULL, corners = NULL,
                     background = NULL, background_type = NULL, colour_set = NULL,
                     icons = NULL, board = NULL, top_bar = NULL, globe = NULL, motion = NULL, version = version + 1",
                [site],
            )?;
            settings::write_custom_css(db, site, None)?;
            activity::record(
                db,
                now,
                Record::new(Event::SettingChanged, None, None)
                    .subject("look")
                    .change(&before, "standard (reset on the server)"),
            )?;
            Ok(())
        })
        .await
    }

    /// A person's own switches. Read on every page for someone signed in.
    pub async fn personal_look(&self, who: AccountId) -> Result<PersonalLook, AuthError> {
        self.read(move |db, _| {
            Ok(db
                .prepare(
                    "SELECT high_contrast, larger_text, less_motion, rows_a_page FROM accounts
                     WHERE id = ?1",
                )?
                .query_row([who.get()], |row| {
                    Ok(PersonalLook {
                        high_contrast: row.get(0)?,
                        larger_text: row.get(1)?,
                        less_motion: row.get(2)?,
                        rows: rows_read(row.get(3)?),
                    })
                })
                .optional()?
                .unwrap_or_default())
        })
        .await
    }

    /// Saves a person's own switches. Only their own session can ask.
    /// A person's own colour set for the fun themes (step 26), or `None`
    /// for the site's choice. Read on every page for someone signed in.
    pub async fn personal_colour_set(&self, who: AccountId) -> Result<Option<String>, AuthError> {
        self.read(move |db, _| {
            Ok(db
                .prepare("SELECT colour_set FROM accounts WHERE id = ?1")?
                .query_row([who.get()], |row| row.get::<_, Option<String>>(0))
                .optional()?
                .flatten())
        })
        .await
    }

    /// Saves a person's own colour set. The caller checked it is one of the
    /// live theme's sets (or `None`); the database refuses anything but
    /// `a-z` and `-`.
    pub async fn set_personal_colour_set(
        &self,
        who: &super::UserSession,
        set: Option<String>,
    ) -> Result<(), AuthError> {
        let id = who.account_id();
        self.run(move |db, _| {
            db.execute(
                "UPDATE accounts SET colour_set = ?2 WHERE id = ?1",
                (id.get(), set),
            )?;
            Ok(())
        })
        .await
    }

    pub async fn set_personal_look(
        &self,
        who: &super::UserSession,
        look: PersonalLook,
    ) -> Result<(), AuthError> {
        let id = who.account_id();
        self.run(move |db, _| {
            db.execute(
                "UPDATE accounts SET high_contrast = ?2, larger_text = ?3, less_motion = ?4,
                     rows_a_page = ?5
                 WHERE id = ?1",
                (
                    id.get(),
                    look.high_contrast,
                    look.larger_text,
                    look.less_motion,
                    rows_kept(look.rows),
                ),
            )?;
            Ok(())
        })
        .await
    }
}

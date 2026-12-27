//! What the page shell needs from the account and the settings (step 24,
//! s47): each person's light/dark and fold choices, and Branding (the
//! tagline and the square icon).

use std::net::IpAddr;

use rusqlite::{Connection, OptionalExtension};

use super::activity::{self, Event, Record};
use super::service::{Auth, AuthError};
use super::settings;
use super::{AccountId, AdminSession, Logo};

/// What Bottleship says it is, until an admin writes their own.
pub const DEFAULT_TAGLINE: &str = "The Website in a Bottle";
/// The longest tagline, in characters.
pub const TAGLINE_MAX: usize = 80;
/// The biggest square icon, in bytes: 1 MB.
pub const MAX_ICON_BYTES: usize = 1024 * 1024;

const TAGLINE_KEY: &str = "tagline";
const ICON_VERSION_KEY: &str = "icon_version";
const ICON_DOWNLOADS_KEY: &str = "icon_downloads";

/// "Download app icons" is on, for work that already has the database.
pub fn icon_downloads_on_in(db: &Connection) -> rusqlite::Result<bool> {
    Ok(settings::read_value(db, ICON_DOWNLOADS_KEY)?.as_deref() != Some("off"))
}

/// Light, dark, or whatever the device says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewMode {
    #[default]
    Auto,
    Light,
    Dark,
}

impl ViewMode {
    /// The word stored and sent in forms and cookies.
    pub fn word(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    /// Reads a word back. Anything else is `None`.
    pub fn from_word(word: &str) -> Option<Self> {
        [Self::Auto, Self::Light, Self::Dark]
            .into_iter()
            .find(|mode| mode.word() == word)
    }
}

/// One person's view choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewPrefs {
    pub mode: ViewMode,
    pub folded: bool,
    /// Pages and subdomains in the top bar (on until the person turns it off).
    pub top_tabs: bool,
    /// A sound for new alerts (off until the person turns it on, #587).
    pub alert_sound: bool,
}

impl Default for ViewPrefs {
    fn default() -> Self {
        Self {
            mode: ViewMode::default(),
            folded: false,
            top_tabs: true,
            alert_sound: false,
        }
    }
}

/// Why a tagline was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaglineRefused {
    TooLong,
}

/// Why an icon was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconRefused {
    TooBig,
    /// Not a PNG, WebP or ICO picture (SVG included).
    NotAPicture,
}

/// The type of a square icon, from its first bytes: PNG, WebP or ICO.
pub fn icon_kind(bytes: &[u8]) -> Option<&'static str> {
    match crate::content::picture_kind(bytes) {
        Some(kind @ ("image/png" | "image/webp")) => Some(kind),
        Some(_) => None,
        None if bytes.starts_with(&[0, 0, 1, 0]) => Some("image/x-icon"),
        None => None,
    }
}

/// A tagline tidied: runs of spaces and line breaks become one space.
pub fn clean_tagline(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Auth {
    /// One person's view choices (`auto`, not folded, until they choose).
    pub async fn view_prefs(&self, account: AccountId) -> Result<ViewPrefs, AuthError> {
        self.read(move |db, _| {
            let found: Option<(String, i64, i64, i64)> = db
                .prepare(
                    "SELECT view_mode, sidebar_folded, pages_in_top, alert_sound \
                     FROM accounts WHERE id = ?1",
                )?
                .query_row([account.get()], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                })
                .optional()?;
            Ok(
                found.map_or_else(ViewPrefs::default, |(mode, folded, top, sound)| ViewPrefs {
                    mode: ViewMode::from_word(&mode).unwrap_or_default(),
                    folded: folded == 1,
                    top_tabs: top == 1,
                    alert_sound: sound == 1,
                }),
            )
        })
        .await
    }

    /// What the page shell needs about a signed-in person: their name for the
    /// account menu, and their view choices. `None` if the account is gone.
    pub async fn shell_account(
        &self,
        account: AccountId,
    ) -> Result<Option<(String, ViewPrefs)>, AuthError> {
        self.read(move |db, _| {
            let found: Option<(String, String, i64, i64, i64)> = db
                .prepare(
                    "SELECT username, view_mode, sidebar_folded, pages_in_top, alert_sound \
                     FROM accounts WHERE id = ?1",
                )?
                .query_row([account.get()], |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                })
                .optional()?;
            Ok(found.map(|(name, mode, folded, top, sound)| {
                (
                    name,
                    ViewPrefs {
                        mode: ViewMode::from_word(&mode).unwrap_or_default(),
                        folded: folded == 1,
                        top_tabs: top == 1,
                        alert_sound: sound == 1,
                    },
                )
            }))
        })
        .await
    }

    /// Turns this person's sound for new alerts on or off.
    pub async fn set_alert_sound(&self, account: AccountId, on: bool) -> Result<(), AuthError> {
        self.run(move |db, _| {
            db.execute(
                "UPDATE accounts SET alert_sound = ?1 WHERE id = ?2",
                (i64::from(on), account.get()),
            )?;
            Ok(())
        })
        .await
    }

    /// Saves the choices that are given (`None` leaves one as it is).
    pub async fn set_view_prefs(
        &self,
        account: AccountId,
        mode: Option<ViewMode>,
        folded: Option<bool>,
        top_tabs: Option<bool>,
    ) -> Result<(), AuthError> {
        self.run(move |db, _| {
            if let Some(mode) = mode {
                db.execute(
                    "UPDATE accounts SET view_mode = ?1 WHERE id = ?2",
                    (mode.word(), account.get()),
                )?;
            }
            if let Some(folded) = folded {
                db.execute(
                    "UPDATE accounts SET sidebar_folded = ?1 WHERE id = ?2",
                    (i64::from(folded), account.get()),
                )?;
            }
            if let Some(top_tabs) = top_tabs {
                db.execute(
                    "UPDATE accounts SET pages_in_top = ?1 WHERE id = ?2",
                    (i64::from(top_tabs), account.get()),
                )?;
            }
            Ok(())
        })
        .await
    }

    /// The tagline under the name. Public: it is on every page.
    pub async fn tagline(&self) -> Result<String, AuthError> {
        let site = self.site();
        self.read(move |db, _| {
            Ok(settings::read_site_value(db, site, TAGLINE_KEY)?
                .map(|text| clean_tagline(&text))
                .filter(|text| text.chars().count() <= TAGLINE_MAX)
                .unwrap_or_else(|| DEFAULT_TAGLINE.to_string()))
        })
        .await
    }

    /// Saves the tagline (empty means none).
    pub async fn set_tagline(
        &self,
        who: &AdminSession,
        text: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<Result<(), TaglineRefused>, AuthError> {
        let site = self.site();
        let text = clean_tagline(text);
        if text.chars().count() > TAGLINE_MAX {
            return Ok(Err(TaglineRefused::TooLong));
        }
        let actor = who.account_id();
        self.run(move |db, _| {
            let before = settings::read_site_value(db, site, TAGLINE_KEY)?;
            if before.as_deref() != Some(text.as_str()) {
                settings::write_site_value(db, site, TAGLINE_KEY, &text)?;
                activity::record(
                    db,
                    now,
                    Record::new(Event::SettingChanged, Some(actor), Some(from))
                        .subject(TAGLINE_KEY),
                )?;
            }
            Ok(Ok(()))
        })
        .await
    }

    /// May Bottleship download app icons from selfh.st? On unless an admin
    /// switched it off (for networks with no internet).
    pub async fn icon_downloads_on(&self) -> Result<bool, AuthError> {
        self.read(move |db, _| Ok(icon_downloads_on_in(db)?)).await
    }

    pub async fn set_icon_downloads(
        &self,
        who: &AdminSession,
        on: bool,
        from: IpAddr,
        now: i64,
    ) -> Result<(), AuthError> {
        let actor = who.account_id();
        self.run(move |db, _| {
            let word = if on { "on" } else { "off" };
            let before = settings::read_value(db, ICON_DOWNLOADS_KEY)?;
            if before.as_deref().unwrap_or("on") != word {
                settings::write_value(db, ICON_DOWNLOADS_KEY, word)?;
                activity::record(
                    db,
                    now,
                    Record::new(Event::SettingChanged, Some(actor), Some(from))
                        .subject(ICON_DOWNLOADS_KEY)
                        .change(before.as_deref().unwrap_or("on"), word),
                )?;
                // Back on: the apps added meanwhile are looked for now.
                if on {
                    crate::icons::queue::want_bare(db)?;
                }
            }
            Ok(())
        })
        .await
    }

    /// The square icon, if an admin set one. Public (the browser tab asks).
    pub async fn site_icon(&self) -> Result<Option<Logo>, AuthError> {
        let site = self.site();
        self.read(move |db, _| {
            Ok(db
                .prepare(
                    "SELECT content_type, data, version FROM site_icon WHERE hub_site_id = ?1",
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

    /// Only the version of the square icon (for the address of its picture),
    /// so a page doesn't read the picture's bytes just to draw a link.
    pub async fn site_icon_version(&self) -> Result<Option<i64>, AuthError> {
        let site = self.site();
        self.read(move |db, _| {
            Ok(db
                .prepare("SELECT version FROM site_icon WHERE hub_site_id = ?1")?
                .query_row([site], |row| row.get(0))
                .optional()?)
        })
        .await
    }

    /// Saves a new square icon, replacing any other.
    pub async fn set_site_icon(
        &self,
        who: &AdminSession,
        bytes: Vec<u8>,
        from: IpAddr,
        now: i64,
    ) -> Result<Result<(), IconRefused>, AuthError> {
        let site = self.site();
        if bytes.len() > MAX_ICON_BYTES {
            return Ok(Err(IconRefused::TooBig));
        }
        let Some(kind) = icon_kind(&bytes) else {
            return Ok(Err(IconRefused::NotAPicture));
        };
        let actor = who.account_id();
        self.run(move |db, _| {
            // Never goes back, so a browser that kept version 3 is never
            // handed a different picture that is also called 1 or 2.
            let last: i64 = settings::read_site_value(db, site, ICON_VERSION_KEY)?
                .and_then(|text| text.parse().ok())
                .unwrap_or(0);
            let kept: i64 = db
                .prepare("SELECT COALESCE(MAX(version), 0) FROM site_icon WHERE hub_site_id = ?1")?
                .query_row([site], |row| row.get(0))?;
            let version = last.max(kept) + 1;
            settings::write_site_value(db, site, ICON_VERSION_KEY, &version.to_string())?;
            db.prepare(
                "INSERT INTO site_icon (hub_site_id, content_type, data, version) VALUES (?4, ?1, ?2, ?3)
                 ON CONFLICT (hub_site_id) DO UPDATE SET
                     content_type = excluded.content_type, data = excluded.data,
                     version = excluded.version",
            )?
            .execute((kind, &bytes, version, site))?;
            activity::record(
                db,
                now,
                Record::new(Event::SettingChanged, Some(actor), Some(from)).subject("site_icon"),
            )?;
            Ok(Ok(()))
        })
        .await
    }

    /// Removes the square icon (the built-in bottle comes back).
    pub async fn remove_site_icon(
        &self,
        who: &AdminSession,
        from: IpAddr,
        now: i64,
    ) -> Result<bool, AuthError> {
        let site = self.site();
        let actor = who.account_id();
        self.run(move |db, _| {
            let removed = db.execute("DELETE FROM site_icon WHERE hub_site_id = ?1", [site])? > 0;
            if removed {
                activity::record(
                    db,
                    now,
                    Record::new(Event::SettingChanged, Some(actor), Some(from))
                        .subject("site_icon")
                        .change("icon", "none"),
                )?;
            }
            Ok(removed)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn modes_go_both_ways_and_refuse_odd_words() {
        for mode in [ViewMode::Auto, ViewMode::Light, ViewMode::Dark] {
            assert_eq!(ViewMode::from_word(mode.word()), Some(mode));
        }
        assert_eq!(ViewMode::from_word("blue"), None);
        assert_eq!(ViewMode::from_word(""), None);
    }

    #[test]
    fn icons_are_checked_by_their_first_bytes() {
        assert_eq!(icon_kind(b"\x89PNG\r\n\x1a\nrest"), Some("image/png"));
        assert_eq!(icon_kind(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(icon_kind(&[0, 0, 1, 0, 1, 0]), Some("image/x-icon"));
        assert_eq!(
            icon_kind(b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>"),
            None
        );
        assert_eq!(icon_kind(b"GIF89a"), None);
        assert_eq!(icon_kind(&[0xFF, 0xD8, 0xFF, 0xE0]), None);
        assert_eq!(icon_kind(b""), None);
    }

    #[test]
    fn taglines_are_tidied() {
        assert_eq!(clean_tagline("  a \n b\t c "), "a b c");
    }
}

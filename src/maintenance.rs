//! Maintenance (roadmap step 22, f16): switch a website, an app behind the
//! login gate, or the whole site to a friendly "back soon" page.
//!
//! A place in maintenance answers visitors with status 503 and the admin's
//! short message (and, if given, when it should be back: `Retry-After`).
//! Admins and Co-Admins still get in where Bottleship can tell who they are: on
//! Bottleship's own pages, on private websites, and on apps that need a sign-in.
//! Bottleship's sign-in, two-factor, account and admin pages are never put in
//! maintenance, so an admin can always sign in and switch it off.
//!
//! The expected end time is only shown (and sent as `Retry-After`); Bottleship
//! does not switch maintenance off by itself, so nothing reopens by surprise.
//!
//! This file also holds the words of the pages that are drawn outside
//! Bottleship's own screens: the one at a website's address, and the one Caddy
//! shows when an app is down.

use rusqlite::OptionalExtension;

use crate::apps::AppId;
use crate::auth::{AdminSession, AuthError};
use crate::db::Db;
use crate::sites::SiteId;

/// Where maintenance can be switched on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Place {
    /// Bottleship's own pages, its dashboards, and every website and app.
    Site,
    Website(SiteId),
    App(AppId),
}

impl Place {
    /// The stored word: `site`, `website:3`, `app:7`.
    pub fn key(self) -> String {
        match self {
            Self::Site => "site".to_string(),
            Self::Website(id) => format!("website:{}", id.get()),
            Self::App(id) => format!("app:{}", id.get()),
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        if key == "site" {
            return Some(Self::Site);
        }
        let (kind, number) = key.split_once(':')?;
        let number: i64 = number.parse().ok()?;
        match kind {
            "website" => Some(Self::Website(SiteId::new(number))),
            "app" => Some(Self::App(AppId::new(number))),
            _ => None,
        }
    }
}

/// How the activity log names a place: "the whole site", "subdomain
/// blog.example.com", "app Jellyfin". `name` is the website's address or the
/// app's name (not needed for the whole site).
pub fn log_name(place: Place, name: &str) -> String {
    match place {
        Place::Site => "the whole site".to_string(),
        Place::Website(_) => format!("subdomain {name}"),
        Place::App(_) => format!("app {name}"),
    }
}

/// An app as the Maintenance page lists it: its name and address.
pub fn app_label(name: &str, address: &str) -> String {
    format!("{name} ({address})")
}

/// What a place in maintenance says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    /// The admin's words; may be empty.
    pub message: String,
    /// When it is expected to be over, if the admin said.
    pub until: Option<i64>,
}

/// Why a switch was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    MessageTooLong,
    UntilBad,
    UntilInThePast,
    /// The website or app is gone.
    NoSuchPlace,
}

/// The seconds a browser is told to wait before trying again: until the
/// expected end, but at least a minute and at most a day.
pub fn retry_after(until: Option<i64>, now: i64) -> Option<i64> {
    until.map(|until| (until - now).clamp(60, 24 * 60 * 60))
}

/// The maintenance switches, kept in the same database.
#[derive(Clone)]
pub struct Maintenance {
    db: Db,
}

impl Maintenance {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    /// Switches a place on, or changes what it says. `until` is `Err` when
    /// the admin typed something that isn't a date.
    pub async fn switch_on(
        &self,
        who: &AdminSession,
        place: Place,
        message: &str,
        until: Result<Option<i64>, ()>,
        now: i64,
    ) -> Result<Result<(), Refused>, AuthError> {
        let message = crate::announcements::tidy_message(message);
        if message.chars().count() > crate::announcements::MAX_MESSAGE_CHARS {
            return Ok(Err(Refused::MessageTooLong));
        }
        let until = match until {
            Err(()) => return Ok(Err(Refused::UntilBad)),
            Ok(Some(until)) if until <= now => return Ok(Err(Refused::UntilInThePast)),
            Ok(until) => until,
        };
        let maker = who.account_id().get();
        self.db
            .call(move |connection| {
                let transaction = connection.transaction()?;
                let exists = match place {
                    Place::Site => true,
                    Place::Website(id) => transaction
                        .query_row("SELECT 1 FROM sites WHERE id = ?1", [id.get()], |_| Ok(()))
                        .optional()?
                        .is_some(),
                    Place::App(id) => transaction
                        .query_row("SELECT 1 FROM apps WHERE id = ?1", [id.get()], |_| Ok(()))
                        .optional()?
                        .is_some(),
                };
                if !exists {
                    return Ok(Err(Refused::NoSuchPlace));
                }
                transaction
                    .prepare(
                        "INSERT INTO maintenance (place, message, until, switched_by, switched_at)
                         VALUES (?1, ?2, ?3, ?4, ?5)
                         ON CONFLICT (place) DO UPDATE SET
                             message = excluded.message,
                             until = excluded.until,
                             switched_by = excluded.switched_by,
                             switched_at = excluded.switched_at",
                    )?
                    .execute((place.key(), &message, until, maker, now))?;
                transaction.commit()?;
                Ok(Ok(()))
            })
            .await
            .map_err(AuthError::Db)
    }

    /// Switches a place off. `false` if it wasn't on.
    pub async fn switch_off(&self, place: Place) -> Result<bool, AuthError> {
        self.db
            .call(move |connection| {
                let removed = connection
                    .prepare("DELETE FROM maintenance WHERE place = ?1")?
                    .execute([place.key()])?;
                Ok(removed > 0)
            })
            .await
            .map_err(AuthError::Db)
    }

    /// What the first of these places that is in maintenance says. Put the
    /// widest place first (`Place::Site`), so it wins.
    pub async fn first_on(&self, places: &[Place]) -> Result<Option<Notice>, AuthError> {
        let keys: Vec<String> = places.iter().map(|place| place.key()).collect();
        self.db
            .read(move |connection| {
                let mut ask = connection
                    .prepare("SELECT message, until FROM maintenance WHERE place = ?1")?;
                for key in &keys {
                    let found = ask
                        .query_row([key], |row| {
                            Ok(Notice {
                                message: row.get(0)?,
                                until: row.get(1)?,
                            })
                        })
                        .optional()?;
                    if found.is_some() {
                        return Ok(found);
                    }
                }
                Ok(None)
            })
            .await
            .map_err(AuthError::Db)
    }

    /// Every place in maintenance now.
    pub async fn all(&self) -> Result<Vec<(Place, Notice)>, AuthError> {
        self.db
            .read(|connection| {
                let rows = connection
                    .prepare("SELECT place, message, until FROM maintenance ORDER BY place")?
                    .query_map([], |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            Notice {
                                message: row.get(1)?,
                                until: row.get(2)?,
                            },
                        ))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(rows
                    .into_iter()
                    .filter_map(|(key, notice)| Place::from_key(&key).map(|place| (place, notice)))
                    .collect())
            })
            .await
            .map_err(AuthError::Db)
    }

    /// Forgets switches for websites and apps that were deleted.
    pub async fn tidy(&self) -> Result<(), AuthError> {
        self.db
            .call(|connection| {
                connection.execute(
                    "DELETE FROM maintenance
                     WHERE (place LIKE 'website:%'
                            AND CAST(substr(place, 9) AS INTEGER) NOT IN (SELECT id FROM sites))
                        OR (place LIKE 'app:%'
                            AND CAST(substr(place, 5) AS INTEGER) NOT IN (SELECT id FROM apps))",
                    [],
                )?;
                Ok(())
            })
            .await
            .map_err(AuthError::Db)
    }
}

// ----- pages drawn outside Bottleship's own screens ---------------------------------

/// The words of the "back soon" pages at a website's or app's address.
pub const BACK_SOON_TITLE: &str = "Back soon";
pub const BACK_SOON_DEFAULT: &str = "This is being looked after right now. Please try again soon.";
pub const BACK_SOON_UNTIL: &str = "It should be back by";
pub const DOWN_TITLE: &str = "Back soon";
pub const DOWN_BODY: &str = "This app isn't answering right now. Try again in a minute.";

/// A short page that stands alone, for a website's address. Bottleship doesn't
/// add anything to a website's own pages, so this has its own tiny style,
/// which follows the visitor's light or dark setting.
pub fn site_page_html(message: &str, until_shown: Option<&str>) -> String {
    let words = if message.is_empty() {
        BACK_SOON_DEFAULT
    } else {
        message
    };
    let style = "html{color-scheme:light dark}\
        body{font-family:system-ui,sans-serif;max-width:38rem;margin:0 auto;padding:2.5rem 1rem;line-height:1.6;font-size:1.125rem}\
        h1{font-size:1.75rem}";
    maud::html! {
        (maud::DOCTYPE)
        html lang="en" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                meta name="robots" content="noindex";
                title { (BACK_SOON_TITLE) }
                style { (style) }
            }
            body {
                main {
                    h1 { (BACK_SOON_TITLE) }
                    p role="status" { (words) }
                    @if let Some(until) = until_shown {
                        p { (BACK_SOON_UNTIL) " " (until) }
                    }
                }
            }
        }
    }
    .into_string()
}

/// Bottleship's own address, or a website it hosts, isn't answering (step
/// 44f, `f120`).
pub const SHIP_DOWN_TITLE: &str = "The ship is down";
pub const SHIP_DOWN_BODY: &str = "Send help (and snacks). Bottleship isn't answering right now; it should be back soon. Try again in a minute.";

/// Which "not answering" page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownPage {
    /// An app behind the gate.
    App,
    /// Bottleship itself, or a website it hosts.
    Ship,
}

/// The page Caddy shows when an app, or Bottleship itself, doesn't answer
/// (502, 503 or 504): one line of HTML for a Caddyfile's `respond`. It
/// stands entirely alone (Bottleship may be the thing that's down), with its
/// look in `style` attributes: a Caddyfile treats braces as its own, so
/// there is no stylesheet.
pub fn down_page_html(kind: DownPage) -> String {
    let (title, body) = match kind {
        DownPage::App => (DOWN_TITLE, DOWN_BODY),
        DownPage::Ship => (SHIP_DOWN_TITLE, SHIP_DOWN_BODY),
    };
    let page = maud::html! {
        (maud::DOCTYPE)
        html lang="en" style="color-scheme:light dark" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                meta name="robots" content="noindex";
                title { (title) }
            }
            body style="font-family:system-ui,sans-serif;max-width:38rem;margin:0 auto;padding:2.5rem 1rem;line-height:1.6;font-size:1.125rem" {
                main {
                    p style="font-weight:600;opacity:0.7" { "Bottleship" }
                    h1 style="font-size:1.75rem;margin:0.5rem 0 1rem" { (title) }
                    p role="status" { (body) }
                }
            }
        }
    }
    .into_string();
    // One line, with nothing a Caddyfile would read as its own.
    page.replace(['\n', '`', '{', '}'], " ")
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn places_go_to_words_and_back() {
        for place in [
            Place::Site,
            Place::Website(SiteId::new(3)),
            Place::App(AppId::new(7)),
        ] {
            assert_eq!(Place::from_key(&place.key()), Some(place));
        }
        for bad in ["", "other", "app:x", "website:", "site:1"] {
            assert_eq!(Place::from_key(bad), None, "{bad}");
        }
    }

    #[test]
    fn browsers_are_told_to_wait_between_a_minute_and_a_day() {
        assert_eq!(retry_after(None, 1000), None);
        assert_eq!(retry_after(Some(1010), 1000), Some(60));
        assert_eq!(retry_after(Some(1000 + 3600), 1000), Some(3600));
        assert_eq!(retry_after(Some(1000 + 10 * 86_400), 1000), Some(86_400));
        assert_eq!(retry_after(Some(500), 1000), Some(60));
    }

    #[test]
    fn the_website_page_holds_the_message_as_text_only() {
        let page = site_page_html("<script>alert(1)</script>", Some("2026-11-20 18:00 UTC"));
        assert!(!page.contains("<script>"));
        assert!(page.contains("&lt;script&gt;"));
        assert!(page.contains("2026-11-20 18:00 UTC"));
        assert!(site_page_html("", None).contains(BACK_SOON_DEFAULT));
    }

    #[test]
    fn the_down_page_is_one_line_safe_for_a_caddyfile() {
        for kind in [DownPage::App, DownPage::Ship] {
            let page = down_page_html(kind);
            assert!(!page.contains(['\n', '`', '{', '}']));
            // Standing alone: nothing loaded from Bottleship, which may be down.
            assert!(!page.contains("stylesheet") && !page.contains("src="));
        }
        assert!(down_page_html(DownPage::Ship).contains(SHIP_DOWN_TITLE));
    }
}

//! Where members signed in from (privacy decision 9, 2026-12-11).
//!
//! Every sign-in to an account (members and admins, every way of signing in)
//! writes one row: the address as the server worked it out, the device, the
//! way in (the "app") and the country. The full row is kept for 30 days, then
//! the address, device and app are blanked; the country stays for 365 days.
//! An admin can shorten either limit and never lengthen it. Failed sign-ins
//! write nothing: visitors' addresses are never stored.

use std::net::IpAddr;

use rusqlite::{Connection, OptionalExtension, params};

const FULL_KEY: &str = "member_full_days";
const PLACE_KEY: &str = "member_place_days";
/// The longest the full address may be kept, and the default.
pub const MAX_FULL_DAYS: i64 = 30;
/// The longest the country may be kept, and the default.
pub const MAX_PLACE_DAYS: i64 = 365;
const DAY: i64 = 86_400;
/// Most rows one person is shown.
const SHOWN: usize = 200;

/// What the sign-in looked like from the other end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    pub device: String,
    /// One word for the way in: "Password", "Passkey", "Plex", "Jellyfin",
    /// "Other login".
    pub app: &'static str,
    pub country: Option<String>,
}

/// The activity log's subject for a change to the limits.
pub const LOG_SUBJECT: &str = "privacy notice";

/// The activity log's words for the two limits.
pub fn limits_words(full: i64, place: i64) -> String {
    format!("sign-in addresses {full} days, countries {place} days")
}

/// The way a person signed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Password,
    Passkey,
    Plex,
    Jellyfin,
    OtherLogin,
}

impl Way {
    /// The word kept and shown for it.
    pub fn word(self) -> &'static str {
        match self {
            Self::Password => "Password",
            Self::Passkey => "Passkey",
            Self::Plex => "Plex",
            Self::Jellyfin => "Jellyfin",
            Self::OtherLogin => "Other login",
        }
    }
}

/// One kept sign-in. Fields are `None` once blanked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub at: i64,
    pub address: Option<String>,
    pub device: Option<String>,
    pub app: Option<String>,
    pub country: Option<String>,
}

/// Why a limit was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    FullTooLong,
    PlaceTooLong,
    PlaceShorterThanFull,
    NotADay,
}

fn clip(text: &str, most: usize) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(most)
        .collect()
}

/// Whether a sign-in comes from somewhere new for this account, from what is
/// kept anyway (nothing is kept longer for it). Asked before [`note`] writes
/// the new row. Its first sign-in isn't new. When every address kept has been
/// blanked by now, only another country is.
pub fn is_new(
    db: &Connection,
    account: i64,
    from: IpAddr,
    country: Option<&str>,
) -> rusqlite::Result<bool> {
    let kept: Vec<(Option<String>, Option<String>)> = db
        .prepare("SELECT DISTINCT address, country FROM member_places WHERE account_id = ?1")?
        .query_map([account], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut addresses = kept
        .iter()
        .filter_map(|(address, _)| address.as_deref()?.parse::<IpAddr>().ok())
        .peekable();
    if addresses.peek().is_some() {
        let here = crate::auth::counted_address(from);
        return Ok(!addresses.any(|address| crate::auth::counted_address(address) == here));
    }
    let mut countries = kept
        .iter()
        .filter_map(|(_, country)| country.as_deref())
        .peekable();
    Ok(country.is_some_and(|here| {
        countries.peek().is_some() && !countries.any(|country| country == here)
    }))
}

/// Writes one sign-in.
pub fn note(
    db: &Connection,
    account: i64,
    from: IpAddr,
    seen: &Seen,
    at: i64,
) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO member_places (account_id, at, address, device, app, country)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            account,
            at,
            from.to_string(),
            clip(&seen.device, 80),
            clip(seen.app, 40),
            seen.country
                .as_deref()
                .filter(|code| code.len() == 2 && code.is_ascii()),
        ],
    )?;
    Ok(())
}

fn days(db: &Connection, key: &str, most: i64) -> rusqlite::Result<i64> {
    let stored: Option<String> = db
        .query_row("SELECT value FROM settings WHERE key = ?1", [key], |row| {
            row.get(0)
        })
        .optional()?;
    Ok(stored
        .and_then(|value| value.parse::<i64>().ok())
        .filter(|days| (1..=most).contains(days))
        .unwrap_or(most))
}

/// How many days the full address, and the country, are kept.
pub fn limits(db: &Connection) -> rusqlite::Result<(i64, i64)> {
    let full = days(db, FULL_KEY, MAX_FULL_DAYS)?;
    let place = days(db, PLACE_KEY, MAX_PLACE_DAYS)?.max(full);
    Ok((full, place))
}

/// Saves new limits. Only shorter than the defaults (30 and 365 days) and the
/// country is kept at least as long as the full address.
pub fn set_limits(
    db: &Connection,
    full_days: i64,
    place_days: i64,
) -> rusqlite::Result<Result<(), Refused>> {
    if full_days < 1 || place_days < 1 {
        return Ok(Err(Refused::NotADay));
    }
    if full_days > MAX_FULL_DAYS {
        return Ok(Err(Refused::FullTooLong));
    }
    if place_days > MAX_PLACE_DAYS {
        return Ok(Err(Refused::PlaceTooLong));
    }
    if place_days < full_days {
        return Ok(Err(Refused::PlaceShorterThanFull));
    }
    for (key, value) in [(FULL_KEY, full_days), (PLACE_KEY, place_days)] {
        db.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            params![key, value.to_string()],
        )?;
    }
    Ok(Ok(()))
}

/// Blanks the address, device and app of rows older than the full limit and
/// deletes rows older than the place limit. Gives (blanked, deleted).
pub fn sweep(db: &Connection, now: i64) -> rusqlite::Result<(usize, usize)> {
    let (full, place) = limits(db)?;
    let deleted = db.execute(
        "DELETE FROM member_places WHERE at < ?1",
        [now - place * DAY],
    )?;
    let blanked = db.execute(
        "UPDATE member_places SET address = NULL, device = NULL, app = NULL
         WHERE at < ?1 AND (address IS NOT NULL OR device IS NOT NULL OR app IS NOT NULL)",
        [now - full * DAY],
    )?;
    Ok((blanked, deleted))
}

/// A person's kept sign-ins, newest first.
pub fn of(db: &Connection, account: i64) -> rusqlite::Result<Vec<Place>> {
    db.prepare(
        "SELECT at, address, device, app, country FROM member_places
         WHERE account_id = ?1 ORDER BY at DESC, id DESC LIMIT ?2",
    )?
    .query_map(params![account, SHOWN as i64], |row| {
        Ok(Place {
            at: row.get(0)?,
            address: row.get(1)?,
            device: row.get(2)?,
            app: row.get(3)?,
            country: row.get(4)?,
        })
    })?
    .collect()
}

/// One sign-in for the Map: who, when, the way in (until it is blanked).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub account: i64,
    pub person: String,
    pub at: i64,
    pub app: Option<String>,
}

/// Where sign-ins came from, for the Map (admins only). Only the country: the
/// address and device stay on the person's own page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OnMap {
    /// Sign-ins per country, most first.
    pub countries: Vec<(String, i64)>,
    /// Everyone with a kept sign-in in this time, by name.
    pub people: Vec<(i64, String)>,
    /// The chosen country's sign-ins, newest first.
    pub shown: Vec<Shown>,
}

/// Sign-ins since `since` with a known country, of everyone or one `person`,
/// and the list for one `country`.
pub fn on_map(
    db: &Connection,
    since: i64,
    person: Option<i64>,
    country: Option<&str>,
) -> rusqlite::Result<OnMap> {
    let countries = db
        .prepare(
            "SELECT country, COUNT(*) AS times FROM member_places
             WHERE at >= ?1 AND country IS NOT NULL AND (?2 IS NULL OR account_id = ?2)
             GROUP BY country ORDER BY times DESC, country",
        )?
        .query_map(params![since, person], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let people = db
        .prepare(
            "SELECT DISTINCT a.id, a.username FROM member_places p
             JOIN accounts a ON a.id = p.account_id
             WHERE p.at >= ?1 AND p.country IS NOT NULL ORDER BY a.username_key",
        )?
        .query_map([since], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let shown = match country {
        None => Vec::new(),
        Some(country) => db
            .prepare(
                "SELECT a.id, a.username, p.at, p.app FROM member_places p
                 JOIN accounts a ON a.id = p.account_id
                 WHERE p.at >= ?1 AND p.country = ?3 AND (?2 IS NULL OR p.account_id = ?2)
                 ORDER BY p.at DESC, p.id DESC LIMIT ?4",
            )?
            .query_map(params![since, person, country, SHOWN as i64], |row| {
                Ok(Shown {
                    account: row.get(0)?,
                    person: row.get(1)?,
                    at: row.get(2)?,
                    app: row.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?,
    };
    Ok(OnMap {
        countries,
        people,
        shown,
    })
}

#[cfg(test)]
#[path = "places_tests.rs"]
mod tests;

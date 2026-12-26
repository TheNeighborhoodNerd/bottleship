//! Site settings changed in the browser (f10).
//!
//! Each setting is a row in the `settings` table. A missing or unreadable
//! value falls back to its default, so a damaged row can't stop Bottleship from
//! starting or showing its pages.

use crate::hub_site::HubSiteId;
use crate::theme::template::picture::Shades;
use rusqlite::{Connection, OptionalExtension};

/// The name shown at the top of every page, in the browser tab, and in
/// people's authenticator apps.
pub const DEFAULT_SITE_NAME: &str = "Bottleship";
pub const SITE_NAME_MAX: usize = 60;
/// The longest site description (for link previews and search engines).
pub const SITE_DESCRIPTION_MAX: usize = 200;

/// How long the activity log keeps entries, in days: the choices offered.
/// Fixed choices rather than any number, so nobody keeps a log of people's
/// sign-ins for years by a slip of the keyboard.
pub const ACTIVITY_DAY_CHOICES: [i64; 4] = [7, 30, 90, 365];
pub const DEFAULT_ACTIVITY_DAYS: i64 = 90;

/// The time zone times are shown in, by its IANA name (`Europe/Berlin`).
pub const DEFAULT_TIME_ZONE: &str = "UTC";

const SITE_NAME_KEY: &str = "site_name";
const SITE_DESCRIPTION_KEY: &str = "site_description";
const NOT_FOUND_PAGE_KEY: &str = "not_found_page";
const TIME_ZONE_KEY: &str = "time_zone";
const ACTIVITY_DAYS_KEY: &str = "activity_days";

/// The settings an admin can change in the browser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteSettings {
    pub site_name: String,
    /// One or two sentences for link previews and search engines.
    pub description: String,
    pub activity_days: i64,
    /// An IANA name from the list bundled into Bottleship (see [`time_zones`]).
    pub time_zone: String,
}

/// Every time zone Bottleship knows, by name, in alphabetical order.
pub fn time_zones() -> Vec<String> {
    let mut names: Vec<String> = jiff::tz::db()
        .available()
        .map(|name| name.to_string())
        .collect();
    names.sort();
    names
}

/// The zone for a name, or `None` for a name Bottleship doesn't know.
pub fn time_zone(name: &str) -> Option<jiff::tz::TimeZone> {
    jiff::tz::db().get(name).ok()
}

impl Default for SiteSettings {
    fn default() -> Self {
        Self {
            site_name: DEFAULT_SITE_NAME.to_string(),
            description: String::new(),
            activity_days: DEFAULT_ACTIVITY_DAYS,
            time_zone: DEFAULT_TIME_ZONE.to_string(),
        }
    }
}

/// Why new settings were not saved. Several can apply at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsRefused {
    SiteNameMissing,
    SiteNameTooLong,
    /// Another site of the hub already has this name (step 48a).
    SiteNameTaken,
    DescriptionTooLong,
    /// Not one of [`ACTIVITY_DAY_CHOICES`]. Only a hand-made form can send one.
    ActivityDaysNotAChoice,
    /// Not a zone in Bottleship's list. Only a hand-made form can send one.
    TimeZoneNotKnown,
}

/// Checks new settings. The site name is trimmed first; spaces alone don't
/// count as a name, and length is counted in characters, not bytes.
pub fn check(settings: &SiteSettings) -> Result<SiteSettings, Vec<SettingsRefused>> {
    let site_name = settings.site_name.trim();
    let mut refused = Vec::new();
    if site_name.is_empty() {
        refused.push(SettingsRefused::SiteNameMissing);
    } else if site_name.chars().count() > SITE_NAME_MAX {
        refused.push(SettingsRefused::SiteNameTooLong);
    }
    let description = crate::content::clean_description(&settings.description);
    if description.chars().count() > SITE_DESCRIPTION_MAX {
        refused.push(SettingsRefused::DescriptionTooLong);
    }
    if !ACTIVITY_DAY_CHOICES.contains(&settings.activity_days) {
        refused.push(SettingsRefused::ActivityDaysNotAChoice);
    }
    if time_zone(&settings.time_zone).is_none() {
        refused.push(SettingsRefused::TimeZoneNotKnown);
    }
    if refused.is_empty() {
        Ok(SiteSettings {
            site_name: site_name.to_string(),
            description,
            activity_days: settings.activity_days,
            time_zone: settings.time_zone.clone(),
        })
    } else {
        Err(refused)
    }
}

pub(super) fn read_value(db: &Connection, key: &str) -> rusqlite::Result<Option<String>> {
    db.prepare("SELECT value FROM settings WHERE key = ?1")?
        .query_row([key], |row| row.get(0))
        .optional()
}

pub(super) fn write_value(db: &Connection, key: &str, value: &str) -> rusqlite::Result<()> {
    db.prepare(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET
             value = excluded.value,
             updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')",
    )?
    .execute((key, value))?;
    Ok(())
}

/// A setting of one site (`hub_site_settings`), as `read_value` is for the
/// hub-wide ones.
pub(super) fn read_site_value(
    db: &Connection,
    site: HubSiteId,
    key: &str,
) -> rusqlite::Result<Option<String>> {
    db.prepare("SELECT value FROM hub_site_settings WHERE hub_site_id = ?1 AND key = ?2")?
        .query_row((site, key), |row| row.get(0))
        .optional()
}

pub(super) fn write_site_value(
    db: &Connection,
    site: HubSiteId,
    key: &str,
    value: &str,
) -> rusqlite::Result<()> {
    db.prepare(
        "INSERT INTO hub_site_settings (hub_site_id, key, value) VALUES (?1, ?2, ?3)
         ON CONFLICT (hub_site_id, key) DO UPDATE SET
             value = excluded.value,
             updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')",
    )?
    .execute((site, key, value))?;
    Ok(())
}

pub(super) fn read_site_settings(
    db: &Connection,
    site: HubSiteId,
) -> rusqlite::Result<SiteSettings> {
    let defaults = SiteSettings::default();
    let site_name = read_site_value(db, site, SITE_NAME_KEY)?
        .filter(|name| {
            let name = name.trim();
            !name.is_empty() && name.chars().count() <= SITE_NAME_MAX
        })
        .unwrap_or(defaults.site_name);
    let description = read_site_value(db, site, SITE_DESCRIPTION_KEY)?
        .map(|text| crate::content::clean_description(&text))
        .filter(|text| text.chars().count() <= SITE_DESCRIPTION_MAX)
        .unwrap_or_default();
    let activity_days = read_value(db, ACTIVITY_DAYS_KEY)?
        .and_then(|days| days.parse::<i64>().ok())
        .filter(|days| ACTIVITY_DAY_CHOICES.contains(days))
        .unwrap_or(defaults.activity_days);
    let time_zone = read_value(db, TIME_ZONE_KEY)?
        .filter(|name| time_zone(name).is_some())
        .unwrap_or(defaults.time_zone);
    Ok(SiteSettings {
        site_name,
        description,
        activity_days,
        time_zone,
    })
}

/// Saves settings already passed through [`check`].
pub(super) fn write_site_settings(
    db: &Connection,
    site: HubSiteId,
    settings: &SiteSettings,
) -> rusqlite::Result<()> {
    write_site_value(db, site, SITE_NAME_KEY, &settings.site_name)?;
    // The main site's name is kept in step by a trigger; another site's
    // name in `hub_sites` (the menu, Details) is kept in step here.
    if site != HubSiteId::MAIN {
        db.execute(
            "UPDATE hub_sites SET name = ?2 WHERE id = ?1",
            (site, &settings.site_name),
        )?;
    }
    write_site_value(db, site, SITE_DESCRIPTION_KEY, &settings.description)?;
    write_value(db, ACTIVITY_DAYS_KEY, &settings.activity_days.to_string())?;
    write_value(db, TIME_ZONE_KEY, &settings.time_zone)
}

/// The live look: the theme and the owner's choices on top of it, and what
/// else every page needs to know to draw itself.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Look {
    /// A built-in theme's key or an installed package's.
    pub theme: String,
    /// `#rrggbb`, or `None` for the theme's own.
    pub accent: Option<String>,
    pub font: Option<String>,
    pub corners: Option<String>,
    /// The fun theme's colour set the site shows (step 26), or `None` for
    /// the theme's own.
    pub colour_set: Option<String>,
    /// `Some("one")`: Default's icons on one colour (2026-11-29).
    pub icons: Option<String>,
    /// How the top bar's strip names its items (`crate::theme::top_bar`):
    /// `Some("letter")`, `Some("name")`, or `None` for letter and name.
    pub top_bar: Option<String>,
    /// Cyberpunk's board strengths, as stored (`crate::theme::board`), or
    /// `None` for the defaults (2026-12-03).
    pub board: Option<String>,
    /// Default's globe, as stored (`crate::theme::globe`), or `None` for
    /// the defaults (2026-12-19).
    pub globe: Option<String>,
    /// How pages move, or `None` for the theme's own (#547).
    pub motion: Option<String>,
    /// Goes up with every change, so browsers fetch the new stylesheet.
    pub version: i64,
    /// A background picture is set (the owner's, or the theme package's).
    pub has_background: bool,
    /// The shades of the theme package's pictures, light then dark, when
    /// they were drawn again (0.0.6) and the owner has no picture of their
    /// own.
    pub package_shades: [Option<Shades>; 2],
    /// A fingerprint of the admin's own CSS, when there is some.
    pub custom_css_version: Option<String>,
    /// The switched-on plugins with CSS, by key, and the time each was
    /// installed (its stylesheet's address carries it). Each is served as a
    /// stylesheet of its own, so one can't swallow another or the admin's.
    pub plugin_css: Vec<(String, i64)>,
    /// The logo's version, when there is one (the address carries it).
    pub logo_version: Option<i64>,
}

const CUSTOM_CSS_KEY: &str = "custom_css";
const CUSTOM_CSS_VERSION_KEY: &str = "custom_css_version";
pub(super) const CUSTOM_CSS_SETTING: &str = CUSTOM_CSS_KEY;

pub(super) fn read_look(db: &Connection, site: HubSiteId) -> rusqlite::Result<Look> {
    // A site with no look of its own yet (a new one) has the Default look.
    let mut look = super::looks::read_row(db, site, 1)?.unwrap_or_else(|| Look {
        theme: crate::theme::builtin::STANDARD.to_string(),
        version: 1,
        ..Look::default()
    });
    look.custom_css_version =
        read_site_value(db, site, CUSTOM_CSS_VERSION_KEY)?.filter(|version| !version.is_empty());
    look.plugin_css = db
        .prepare(
            "SELECT p.key, p.installed_at FROM plugins p
             JOIN plugin_files f ON f.plugin = p.key AND f.kind = 'css'
             WHERE p.enabled = 1 ORDER BY p.key",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    look.logo_version = db
        .prepare("SELECT version FROM site_logo WHERE hub_site_id = ?1")?
        .query_row([site], |row| row.get(0))
        .optional()?;
    Ok(look)
}

pub(super) fn read_custom_css(
    db: &Connection,
    site: HubSiteId,
) -> rusqlite::Result<Option<String>> {
    Ok(read_site_value(db, site, CUSTOM_CSS_KEY)?.filter(|css| !css.is_empty()))
}

/// Saves the admin's CSS, or removes it with `None`.
pub(super) fn write_custom_css(
    db: &Connection,
    site: HubSiteId,
    css: Option<&str>,
) -> rusqlite::Result<()> {
    use sha2::{Digest, Sha256};
    let css = css.unwrap_or("");
    let version: String = if css.is_empty() {
        String::new()
    } else {
        super::hex(&Sha256::digest(css.as_bytes())[..8])
    };
    write_site_value(db, site, CUSTOM_CSS_KEY, css)?;
    write_site_value(db, site, CUSTOM_CSS_VERSION_KEY, &version)
}

/// What `/` shows each kind of person, and Bottleship Home's own text
/// (the homepage plan, 2026-11-17). The choices are stored as words
/// (`signin`, `builtin`, `custom`, `page:3`, `dashboard:4`, `app:2`,
/// `site:5`); `crate::home::Choice` reads them, and a word it doesn't know
/// falls back to the audience's default.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeSettings {
    pub visitors: String,
    pub users: String,
    pub power_users: String,
    pub super_users: String,
    pub admins: String,
    /// The admin's welcome message on Bottleship Home (plain text).
    pub welcome: String,
    /// Which tile groups Bottleship Home shows, as a comma list of
    /// `apps`, `sites`, `pages`, `dashboards`.
    pub tiles: String,
}

/// The longest welcome message, in characters.
pub const HOME_WELCOME_MAX_CHARS: usize = 2000;

/// The tile groups Bottleship Home shows until an admin changes it.
pub const DEFAULT_HOME_TILES: &str = "apps,sites,pages,dashboards";

pub(super) const HOME_KEYS: [&str; 7] = [
    "home_visitors",
    "home_users",
    "home_power_users",
    "home_super_users",
    "home_admins",
    "home_welcome",
    "home_tiles",
];

/// Set once an admin has chosen a homepage (or saved what was there). Until
/// then Home asks them to (`crate::web::pages::home`).
pub(super) const HOME_CHOSEN_KEY: &str = "home_chosen";

impl HomeSettings {
    /// Whether an admin has already made the homepage theirs: a rank is given
    /// something other than the built-in Home, or that Home has its own
    /// welcome or lists. Sites from before [`HOME_CHOSEN_KEY`] are told by
    /// this. The visitors' choice is the landing page, not the homepage.
    pub fn homepage_was_tended(&self) -> bool {
        [
            &self.users,
            &self.power_users,
            &self.super_users,
            &self.admins,
        ]
        .into_iter()
        .any(|word| word != "builtin")
            || !self.welcome.is_empty()
            || self.tiles != DEFAULT_HOME_TILES
    }

    pub(super) fn values(&self) -> [&str; 7] {
        [
            &self.visitors,
            &self.users,
            &self.power_users,
            &self.super_users,
            &self.admins,
            &self.welcome,
            &self.tiles,
        ]
    }
}

pub(super) fn read_home(db: &Connection, site: HubSiteId) -> rusqlite::Result<HomeSettings> {
    let mut values = Vec::with_capacity(HOME_KEYS.len());
    for key in HOME_KEYS {
        values.push(read_site_value(db, site, key)?);
    }
    let mut values = values.into_iter();
    let mut next = |default: &str| {
        values
            .next()
            .flatten()
            .unwrap_or_else(|| default.to_string())
    };
    Ok(HomeSettings {
        visitors: next("signin"),
        users: next("builtin"),
        power_users: next("builtin"),
        super_users: next("builtin"),
        admins: next("builtin"),
        welcome: next(""),
        tiles: next(DEFAULT_HOME_TILES),
    })
}

/// The admin's message on the sign-in screen (setting `sign_in_message`).
pub(super) const SIGN_IN_MESSAGE_KEY: &str = "sign_in_message";

/// The longest sign-in message, in characters: a few short paragraphs.
pub const MAX_SIGN_IN_MESSAGE_CHARS: usize = 2000;

pub(super) fn read_sign_in_message(db: &Connection) -> rusqlite::Result<String> {
    Ok(read_value(db, SIGN_IN_MESSAGE_KEY)?.unwrap_or_default())
}

/// Where Bottleship itself is reached; see `Auth::bottleship_address`.
pub(super) const BOTTLESHIP_ADDRESS_SETTING: &str = "bottleship_address";

pub(super) fn read_bottleship_address(db: &Connection) -> rusqlite::Result<Option<String>> {
    Ok(read_value(db, BOTTLESHIP_ADDRESS_SETTING)?.filter(|address| !address.is_empty()))
}

/// The stored names of the settings, for the activity log.
pub(super) const SITE_NAME_SETTING: &str = SITE_NAME_KEY;
pub(super) const SITE_DESCRIPTION_SETTING: &str = SITE_DESCRIPTION_KEY;
pub(super) const NOT_FOUND_PAGE_SETTING: &str = NOT_FOUND_PAGE_KEY;
pub(super) const ACTIVITY_DAYS_SETTING: &str = ACTIVITY_DAYS_KEY;
pub(super) const TIME_ZONE_SETTING: &str = TIME_ZONE_KEY;

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn settings(name: &str, days: i64) -> SiteSettings {
        SiteSettings {
            site_name: name.to_string(),
            description: String::new(),
            activity_days: days,
            time_zone: "Europe/Berlin".to_string(),
        }
    }

    #[test]
    fn good_settings_are_tidied_and_accepted() {
        assert_eq!(
            check(&settings("  My lab  ", 30)),
            Ok(settings("My lab", 30))
        );
        // Counted in characters: 60 accented letters are fine.
        let accented = "é".repeat(SITE_NAME_MAX);
        assert!(check(&settings(&accented, 90)).is_ok());
    }

    #[test]
    fn the_description_is_tidied_and_limited() {
        let mut wanted = settings("Lab", 30);
        wanted.description = "  Our\nlab,\tin   words. ".to_string();
        assert_eq!(check(&wanted).unwrap().description, "Our lab, in words.");
        wanted.description = "a".repeat(SITE_DESCRIPTION_MAX + 1);
        assert_eq!(
            check(&wanted),
            Err(vec![SettingsRefused::DescriptionTooLong])
        );
    }

    #[test]
    fn every_problem_is_reported_at_once() {
        assert_eq!(
            check(&settings("   ", 12)),
            Err(vec![
                SettingsRefused::SiteNameMissing,
                SettingsRefused::ActivityDaysNotAChoice
            ])
        );
        let mut made_up = settings("Lab", 7);
        made_up.time_zone = "Mars/Olympus_Mons".to_string();
        assert_eq!(
            check(&made_up),
            Err(vec![SettingsRefused::TimeZoneNotKnown])
        );
        let long = "a".repeat(SITE_NAME_MAX + 1);
        assert_eq!(
            check(&settings(&long, 7)),
            Err(vec![SettingsRefused::SiteNameTooLong])
        );
    }
}

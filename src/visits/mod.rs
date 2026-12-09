//! Private visitor counts (roadmap step 22, f17).
//!
//! What is counted, for each day and each page: **views**, **signed-in
//! visitors** (distinct accounts) and **other visitors** (distinct
//! fingerprints). No cookies, and nothing personal is stored:
//!
//! - A visitor who isn't signed in is told apart by a fingerprint: a SHA-256
//!   of the day's random **salt**, their address (as the guessing limits see
//!   it) and their browser's `User-Agent`. A signed-in visitor is a SHA-256
//!   of the salt and their account number, so not even "who" is kept.
//! - The salt is 32 random bytes **kept only in memory**, replaced at
//!   midnight in Bottleship's time zone, and never written to disk, a backup or a
//!   log. Yesterday's fingerprints can't be linked to anyone, and they are
//!   gone from memory too. (A restart starts a new salt, so a returning
//!   visitor may count twice that day.)
//! - Only daily totals reach the database, once a minute: day, place, path,
//!   and three numbers. They are deleted after 13 months.
//! - Memory is bounded: 200,000 fingerprints a day, and 10,000 different
//!   pages a day (more are counted under "(other)"), so random addresses
//!   can't fill it or the database.
//!
//! Not counted: robots (a `User-Agent` naming a bot, crawler, spider or
//! slurp), and anything but a successful page view (callers count only
//! answers with status 200 to a `GET`).

use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::sync::{Arc, Mutex, PoisonError};

use jiff::tz::TimeZone;
use sha2::{Digest, Sha256};

use crate::auth::AuthError;
use crate::db::Db;

pub mod country;
pub mod details;

/// The most fingerprints kept in memory for one day.
pub const MAX_VISITORS: usize = 200_000;
/// The most different pages counted for one day.
pub const MAX_PAGES: usize = 10_000;
/// How long daily totals are kept, in months.
pub const KEEP_MONTHS: i64 = 13;
/// Where pages beyond the limit are counted.
pub const OTHER_PATH: &str = "(other)";
/// The longest page address kept.
const MAX_PATH_CHARS: usize = 200;
/// The longest `User-Agent` mixed into a fingerprint.
const MAX_AGENT_BYTES: usize = 512;

/// The place name for Bottleship's own pages.
pub const PLACE_BOTTLESHIP: &str = "bottleship";
/// The row that holds each day's totals across every page.
const TOTAL: &str = "*";

/// The most different values one breakdown keeps for one place in a day;
/// more are counted under [`OTHER_PATH`] (#460).
pub const MAX_DETAIL_VALUES: usize = 500;

/// What a visitor's arrival is broken down by (#460): each counts a visitor
/// once a day per place, by the first visit's value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Facet {
    /// The referring site's name, or "(direct)".
    Source,
    UtmSource,
    UtmCampaign,
    Browser,
    System,
    Device,
    /// The first page seen.
    Entry,
    /// A two-letter country code, "(home)" for the home network, or
    /// "(unknown)".
    Country,
}

impl Facet {
    pub const ALL: [Self; 8] = [
        Self::Source,
        Self::UtmSource,
        Self::UtmCampaign,
        Self::Browser,
        Self::System,
        Self::Device,
        Self::Entry,
        Self::Country,
    ];

    /// How it is stored.
    pub fn key(self) -> &'static str {
        match self {
            Self::Source => "source",
            Self::UtmSource => "utm_source",
            Self::UtmCampaign => "utm_campaign",
            Self::Browser => "browser",
            Self::System => "system",
            Self::Device => "device",
            Self::Entry => "entry",
            Self::Country => "country",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|facet| facet.key() == key)
    }
}

/// The value for a visit with no referring site and no `utm_source`.
pub const DIRECT: &str = "(direct)";
/// The country of a visitor on the home network.
pub const HOME: &str = "(home)";
/// A country that couldn't be told.
pub const UNKNOWN: &str = "(unknown)";

/// What one request says about its visit, read by the caller from the
/// request (#460). Nothing here is kept: only what [`Facts`] makes of it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Seen<'a> {
    pub agent: &'a str,
    pub referer: Option<&'a str>,
    /// The page's query, for `utm_` values.
    pub query: Option<&'a str>,
    /// The visitor's address, for the country only.
    pub address: Option<IpAddr>,
    /// Whether that address is on the home network.
    pub at_home: bool,
    /// Names of this Bottleship (its domain, its sites): a visit from one of
    /// them isn't a source.
    pub own: &'a [&'a str],
}

/// The breakdown values of one visit, worked out before counting.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts(Vec<(Facet, String)>);

impl Facts {
    /// Works the values out of what a request said. `country` names the
    /// country of an address (none while no country list is there).
    pub fn of(seen: &Seen<'_>, country: impl Fn(IpAddr) -> Option<String>) -> Self {
        let site = details::referring_site(seen.referer, seen.own);
        let utm_source = details::campaign_value(seen.query, "source");
        let utm_campaign = details::campaign_value(seen.query, "campaign");
        let mut facts = vec![
            (
                Facet::Source,
                site.or_else(|| utm_source.clone())
                    .unwrap_or_else(|| DIRECT.to_string()),
            ),
            (Facet::Browser, details::browser(seen.agent).to_string()),
            (Facet::System, details::system(seen.agent).to_string()),
            (Facet::Device, details::device(seen.agent).to_string()),
        ];
        if let Some(value) = utm_source {
            facts.push((Facet::UtmSource, value));
        }
        if let Some(value) = utm_campaign {
            facts.push((Facet::UtmCampaign, value));
        }
        let place = match seen.address {
            _ if seen.at_home => HOME.to_string(),
            Some(address) => country(address).unwrap_or_else(|| UNKNOWN.to_string()),
            None => UNKNOWN.to_string(),
        };
        facts.push((Facet::Country, place));
        Self(facts)
    }

    pub fn values(&self) -> &[(Facet, String)] {
        &self.0
    }
}

/// Who made a visit.
#[derive(Debug, Clone, Copy)]
pub enum Who<'a> {
    /// Someone signed in: their account number.
    Account(i64),
    /// Anyone else: where they came from and their browser's name.
    Stranger { address: IpAddr, agent: &'a str },
}

/// Whether a `User-Agent` names a robot.
pub fn is_robot(agent: &str) -> bool {
    let agent = agent.to_ascii_lowercase();
    ["bot", "crawl", "spider", "slurp"]
        .iter()
        .any(|word| agent.contains(word))
}

#[derive(Debug, Clone, Default)]
struct Page {
    place: String,
    path: String,
    views: i64,
    signed_in: i64,
    others: i64,
    /// What was already written to the database.
    saved: (i64, i64, i64),
}

/// One day's totals for one page, ready to be added to the database.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Row {
    day: String,
    place: String,
    path: String,
    views: i64,
    signed_in: i64,
    others: i64,
}

/// One day's count for one breakdown value, ready to be added (#460).
#[derive(Debug, Clone, PartialEq, Eq)]
struct DetailRow {
    day: String,
    place: String,
    facet: Facet,
    value: String,
    visitors: i64,
}

struct State {
    zone: TimeZone,
    day: String,
    /// Never written anywhere.
    salt: String,
    pages: Vec<Page>,
    index: HashMap<(String, String), usize>,
    seen: HashSet<(usize, [u8; 16])>,
    /// More visitors came than fit: new ones are no longer counted.
    capped: bool,
    /// Totals of earlier days that are not yet in the database.
    pending: Vec<Row>,
    /// Visitors already broken down today, by place (#460).
    place_seen: HashSet<(String, [u8; 16])>,
    /// Today's breakdowns: visitors, and how many were already written.
    details: HashMap<(String, Facet, String), (i64, i64)>,
    /// How many values each place's breakdown holds today.
    detail_values: HashMap<(String, Facet), usize>,
    pending_details: Vec<DetailRow>,
}

impl State {
    fn new(zone: TimeZone) -> Self {
        Self {
            zone,
            day: String::new(),
            salt: fresh_salt(""),
            pages: Vec::new(),
            index: HashMap::new(),
            seen: HashSet::new(),
            capped: false,
            pending: Vec::new(),
            place_seen: HashSet::new(),
            details: HashMap::new(),
            detail_values: HashMap::new(),
            pending_details: Vec::new(),
        }
    }

    /// Starts a new day (new salt, empty memory) if the day has changed.
    fn roll_over(&mut self, now: i64) {
        let today = day_name(now, &self.zone);
        if today == self.day {
            return;
        }
        let unsaved = self.take_unsaved();
        self.pending.extend(unsaved);
        let unsaved = self.take_unsaved_details();
        self.pending_details.extend(unsaved);
        self.place_seen.clear();
        self.details.clear();
        self.detail_values.clear();
        self.pages.clear();
        self.index.clear();
        self.seen.clear();
        self.capped = false;
        self.salt = fresh_salt(&self.salt);
        self.day = today;
    }

    /// What was counted since the last time, as rows to add.
    fn take_unsaved(&mut self) -> Vec<Row> {
        let day = self.day.clone();
        self.pages
            .iter_mut()
            .filter_map(|page| {
                let now = (page.views, page.signed_in, page.others);
                let (views, signed_in, others) = (
                    now.0 - page.saved.0,
                    now.1 - page.saved.1,
                    now.2 - page.saved.2,
                );
                page.saved = now;
                (views > 0 || signed_in > 0 || others > 0).then(|| Row {
                    day: day.clone(),
                    place: page.place.clone(),
                    path: page.path.clone(),
                    views,
                    signed_in,
                    others,
                })
            })
            .collect()
    }

    /// Breakdown counts since the last time, as rows to add.
    fn take_unsaved_details(&mut self) -> Vec<DetailRow> {
        let day = self.day.clone();
        self.details
            .iter_mut()
            .filter_map(|((place, facet, value), (visitors, saved))| {
                let more = *visitors - *saved;
                *saved = *visitors;
                (more > 0).then(|| DetailRow {
                    day: day.clone(),
                    place: place.clone(),
                    facet: *facet,
                    value: value.clone(),
                    visitors: more,
                })
            })
            .collect()
    }

    /// Counts a visitor's first arrival today at `place` by each of `facts`
    /// (and the page they came in on). Later visits add nothing.
    fn break_down(&mut self, place: &str, entry: &str, fingerprint: [u8; 16], facts: &Facts) {
        if self.place_seen.len() >= MAX_VISITORS
            || !self.place_seen.insert((place.to_string(), fingerprint))
        {
            return;
        }
        let entry = (Facet::Entry, entry.to_string());
        for (facet, value) in facts.values().iter().chain(std::iter::once(&entry)) {
            let key = (place.to_string(), *facet, value.clone());
            let key = if self.details.contains_key(&key) {
                key
            } else {
                let held = self
                    .detail_values
                    .entry((place.to_string(), *facet))
                    .or_insert(0);
                if *held >= MAX_DETAIL_VALUES {
                    (place.to_string(), *facet, OTHER_PATH.to_string())
                } else {
                    *held += 1;
                    key
                }
            };
            self.details.entry(key).or_insert((0, 0)).0 += 1;
        }
    }

    fn page(&mut self, place: &str, path: &str) -> usize {
        let key = (place.to_string(), path.to_string());
        if let Some(found) = self.index.get(&key) {
            return *found;
        }
        // Past the limit, new pages are counted together.
        let key = if self.pages.len() >= MAX_PAGES && place != TOTAL {
            let other = (place.to_string(), OTHER_PATH.to_string());
            if let Some(found) = self.index.get(&other) {
                return *found;
            }
            other
        } else {
            key
        };
        let at = self.pages.len();
        self.pages.push(Page {
            place: key.0.clone(),
            path: key.1.clone(),
            ..Page::default()
        });
        self.index.insert(key, at);
        at
    }

    fn fingerprint(&self, who: Who<'_>) -> [u8; 16] {
        let mut hash = Sha256::new();
        hash.update(b"bottleship-visit\0");
        hash.update(self.salt.as_bytes());
        match who {
            Who::Account(id) => {
                hash.update(b"\0account\0");
                hash.update(id.to_le_bytes());
            }
            Who::Stranger { address, agent } => {
                hash.update(b"\0stranger\0");
                hash.update(crate::auth::counted_address(address).as_bytes());
                hash.update(b"\0");
                let agent = agent.as_bytes();
                hash.update(&agent[..agent.len().min(MAX_AGENT_BYTES)]);
            }
        }
        let full = hash.finalize();
        let mut short = [0u8; 16];
        short.copy_from_slice(&full[..16]);
        short
    }

    /// Counts one visit to `page` and to the day's total. With `once`, only
    /// a visitor's first visit to the page counts at all.
    fn record(&mut self, place: &str, path: &str, who: Who<'_>, once: bool, facts: Option<&Facts>) {
        let fingerprint = self.fingerprint(who);
        let signed_in = matches!(who, Who::Account(_));
        let path = tidy_path(path);
        if let Some(facts) = facts {
            self.break_down(place, &path, fingerprint, facts);
        }
        let page = self.page(place, &path);
        let total = self.page(TOTAL, TOTAL);
        let mut first_here = self.seen.contains(&(page, fingerprint));
        let mut first_total = self.seen.contains(&(total, fingerprint));
        first_here = !first_here;
        first_total = !first_total;
        // Room for the new fingerprints, or none are counted as new.
        let needed = usize::from(first_here) + usize::from(first_total);
        if needed > 0 && self.seen.len() + needed > MAX_VISITORS {
            self.capped = true;
            first_here = false;
            first_total = false;
            if once {
                return;
            }
        } else {
            if first_here {
                self.seen.insert((page, fingerprint));
            }
            if first_total {
                self.seen.insert((total, fingerprint));
            }
        }
        if once && !first_here {
            return;
        }
        let bump = |entry: &mut Page, first: bool| {
            entry.views += 1;
            if first {
                if signed_in {
                    entry.signed_in += 1;
                } else {
                    entry.others += 1;
                }
            }
        };
        bump(&mut self.pages[page], first_here);
        bump(&mut self.pages[total], first_total);
    }
}

fn fresh_salt(old: &str) -> String {
    crate::auth::new_token().unwrap_or_else(|_| {
        eprintln!(
            "Bottleship could not get random numbers for the visitor counts; \
             it made the day's mixing value from yesterday's instead."
        );
        // No random numbers: still a new value each day, made from the old
        // one. It is never stored, so the fingerprints stay unlinkable.
        let mut hash = Sha256::new();
        hash.update(b"bottleship-salt\0");
        hash.update(old.as_bytes());
        hash.finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    })
}

/// The day of `now` in `zone`: `2026-11-16`.
pub fn day_name(now: i64, zone: &TimeZone) -> String {
    let moment = jiff::Timestamp::from_second(now).unwrap_or(jiff::Timestamp::UNIX_EPOCH);
    jiff::fmt::strtime::format("%Y-%m-%d", &moment.to_zoned(zone.clone())).unwrap_or_default()
}

/// A page address as it is counted: no query, no fragment, and not longer
/// than a page address needs to be.
fn tidy_path(path: &str) -> String {
    let path = path.split(['?', '#']).next().unwrap_or("");
    let path: String = path
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_PATH_CHARS)
        .collect();
    if path.is_empty() {
        "/".to_string()
    } else {
        path
    }
}

/// The private visitor counts.
#[derive(Clone)]
pub struct Visits {
    state: Arc<Mutex<State>>,
    /// The country list (#460), read once.
    countries: Arc<country::Countries>,
}

impl Default for Visits {
    fn default() -> Self {
        Self::new()
    }
}

impl Visits {
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(State::new(TimeZone::UTC))),
            countries: Arc::new(country::Countries::none()),
        }
    }

    /// Counts visitors' countries from the list at `path` (#460).
    #[must_use]
    pub fn with_countries(mut self, path: &std::path::Path) -> Self {
        self.countries = Arc::new(country::Countries::open(path));
        self
    }

    /// Whether visitors' countries can be told.
    pub fn knows_countries(&self) -> bool {
        self.countries.is_loaded()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The time zone days change in (the site's, a setting).
    pub fn use_zone(&self, zone: TimeZone) {
        self.lock().zone = zone;
    }

    /// Counts a view of a page. Callers count only a successful `GET`.
    pub fn view(&self, now: i64, place: &str, path: &str, who: Who<'_>) {
        self.count(now, place, path, who, false, None);
    }

    /// Counts a page view, and the visitor's first arrival today at `place`
    /// in the breakdowns (#460).
    pub fn view_seen(&self, now: i64, place: &str, path: &str, who: Who<'_>, seen: &Seen<'_>) {
        if is_robot(seen.agent) {
            return;
        }
        let facts = self.facts(seen);
        self.count(now, place, path, who, false, Some(&facts));
    }

    /// Counts a visitor's entry into an app: once a day for each visitor,
    /// however many requests the app gets.
    pub fn entry(&self, now: i64, place: &str, path: &str, who: Who<'_>) {
        self.count(now, place, path, who, true, None);
    }

    /// [`Self::entry`], with the breakdowns (#460).
    pub fn entry_seen(&self, now: i64, place: &str, path: &str, who: Who<'_>, seen: &Seen<'_>) {
        if is_robot(seen.agent) {
            return;
        }
        let facts = self.facts(seen);
        self.count(now, place, path, who, true, Some(&facts));
    }

    /// The breakdown values of a visit, worked out outside the lock.
    fn facts(&self, seen: &Seen<'_>) -> Facts {
        Facts::of(seen, |address| self.countries.of(address))
    }

    fn count(
        &self,
        now: i64,
        place: &str,
        path: &str,
        who: Who<'_>,
        once: bool,
        facts: Option<&Facts>,
    ) {
        if let Who::Stranger { agent, .. } = who
            && is_robot(agent)
        {
            return;
        }
        let mut state = self.lock();
        state.roll_over(now);
        state.record(place, path, who, once, facts);
    }

    /// Whether today's fingerprints filled up, so new visitors aren't counted.
    pub fn is_full(&self) -> bool {
        self.lock().capped
    }

    /// Writes what was counted since the last time into the database, and
    /// deletes totals older than 13 months. Called once a minute.
    pub async fn flush(&self, db: &Db, now: i64) -> Result<(), AuthError> {
        let rows = {
            let mut state = self.lock();
            state.roll_over(now);
            let mut rows = std::mem::take(&mut state.pending);
            rows.extend(state.take_unsaved());
            let mut details = std::mem::take(&mut state.pending_details);
            details.extend(state.take_unsaved_details());
            (rows, details, oldest_kept(now, &state.zone))
        };
        let (rows, details, cutoff) = (rows.0, rows.1, rows.2);
        let kept = rows.clone();
        let kept_details = details.clone();
        let written = db
            .call(move |connection| {
                let transaction = connection.transaction()?;
                {
                    let mut add = transaction.prepare(
                        "INSERT INTO visits_daily (day, place, path, views, signed_in, others)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                         ON CONFLICT (day, place, path) DO UPDATE SET
                             views = views + excluded.views,
                             signed_in = signed_in + excluded.signed_in,
                             others = others + excluded.others",
                    )?;
                    for row in &rows {
                        add.execute((
                            &row.day,
                            &row.place,
                            &row.path,
                            row.views,
                            row.signed_in,
                            row.others,
                        ))?;
                    }
                }
                {
                    let mut add = transaction.prepare(
                        "INSERT INTO visits_details (day, place, facet, value, visitors)
                         VALUES (?1, ?2, ?3, ?4, ?5)
                         ON CONFLICT (day, place, facet, value) DO UPDATE SET
                             visitors = visitors + excluded.visitors",
                    )?;
                    for row in &details {
                        add.execute((
                            &row.day,
                            &row.place,
                            row.facet.key(),
                            &row.value,
                            row.visitors,
                        ))?;
                    }
                }
                transaction
                    .prepare("DELETE FROM visits_daily WHERE day < ?1")?
                    .execute([&cutoff])?;
                transaction
                    .prepare("DELETE FROM visits_details WHERE day < ?1")?
                    .execute([&cutoff])?;
                transaction.commit()
            })
            .await;
        if let Err(error) = written {
            // Keep them for the next minute rather than lose a count.
            let mut state = self.lock();
            state.pending.extend(kept);
            state.pending_details.extend(kept_details);
            drop(state);
            return Err(AuthError::Db(error));
        }
        Ok(())
    }

    /// What the Visitors page shows: the last 30 days, and the top 20 pages
    /// over the last `range_days`.
    pub async fn report(&self, db: &Db, now: i64, range_days: i64) -> Result<Report, AuthError> {
        self.flush(db, now).await?;
        let zone = self.lock().zone.clone();
        let today = day_name(now, &zone);
        let first_day = day_name(now - 29 * 86_400, &zone);
        let first_top = day_name(now - (range_days - 1) * 86_400, &zone);
        let (days, top) = db
            .read(move |connection| {
                let mut by_day: HashMap<String, Totals> = HashMap::new();
                for found in connection
                    .prepare(
                        "SELECT day, views, signed_in, others FROM visits_daily
                         WHERE place = '*' AND path = '*' AND day >= ?1 AND day <= ?2",
                    )?
                    .query_map((&first_day, &today), |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            Totals {
                                views: row.get(1)?,
                                signed_in: row.get(2)?,
                                others: row.get(3)?,
                            },
                        ))
                    })?
                {
                    let (day, totals) = found?;
                    by_day.insert(day, totals);
                }
                let top = connection
                    .prepare(
                        "SELECT place, path, SUM(views) AS v, SUM(signed_in), SUM(others)
                         FROM visits_daily
                         WHERE place != '*' AND day >= ?1 AND day <= ?2
                         GROUP BY place, path ORDER BY v DESC, place, path LIMIT 20",
                    )?
                    .query_map((&first_top, &today), |row| {
                        Ok(TopPage {
                            place: row.get(0)?,
                            path: row.get(1)?,
                            totals: Totals {
                                views: row.get(2)?,
                                signed_in: row.get(3)?,
                                others: row.get(4)?,
                            },
                        })
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok((by_day, top))
            })
            .await
            .map_err(AuthError::Db)?;
        // One line for each of the 30 days, newest first, empty days too.
        let days = (0..30)
            .map(|back| {
                let name = day_name(now - back * 86_400, &zone);
                let totals = days.get(&name).copied().unwrap_or_default();
                DayTotals { day: name, totals }
            })
            .collect();
        Ok(Report {
            days,
            top,
            full: self.is_full(),
        })
    }
}

/// How many values each breakdown shows.
pub const BREAKDOWN_TOP: usize = 10;

/// Where visitors came from and what with, over a range (#460): visitors
/// per value, summed over the days (a visitor on two days counts twice, as
/// in the daily totals).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Breakdown {
    /// Every place counted in the range, for choosing one.
    pub places: Vec<String>,
    /// For each facet with anything counted: its top values, most first.
    pub facets: Vec<(Facet, Vec<(String, i64)>)>,
}

impl Visits {
    /// The breakdowns for the last `range_days`, for one place or all.
    pub async fn breakdown(
        &self,
        db: &Db,
        now: i64,
        range_days: i64,
        place: Option<String>,
    ) -> Result<Breakdown, AuthError> {
        self.flush(db, now).await?;
        let zone = self.lock().zone.clone();
        let today = day_name(now, &zone);
        let first = day_name(now - (range_days - 1) * 86_400, &zone);
        db.read(move |connection| {
            let places = connection
                .prepare(
                    "SELECT DISTINCT place FROM visits_details
                     WHERE day >= ?1 AND day <= ?2 ORDER BY place",
                )?
                .query_map((&first, &today), |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let mut facets = Vec::new();
            for facet in Facet::ALL {
                let mut statement = connection.prepare(
                    "SELECT value, SUM(visitors) AS v FROM visits_details
                     WHERE facet = ?1 AND day >= ?2 AND day <= ?3
                       AND (?4 IS NULL OR place = ?4)
                     GROUP BY value ORDER BY v DESC, value LIMIT ?5",
                )?;
                let top = statement
                    .query_map(
                        (
                            facet.key(),
                            &first,
                            &today,
                            place.as_deref(),
                            BREAKDOWN_TOP as i64,
                        ),
                        |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
                    )?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                if !top.is_empty() {
                    facets.push((facet, top));
                }
            }
            Ok(Breakdown { places, facets })
        })
        .await
        .map_err(AuthError::Db)
    }
}

/// Writes the counts into the database once a minute, and keeps the day
/// changing at midnight in the site's time zone.
pub async fn keep_counting(visits: Visits, db: Db, auth: crate::auth::Auth) {
    let mut every_minute = tokio::time::interval(std::time::Duration::from_secs(60));
    every_minute.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every_minute.tick().await;
        if let Ok(settings) = auth.site_settings().await
            && let Some(zone) = crate::auth::time_zone(&settings.time_zone)
        {
            visits.use_zone(zone);
        }
        let now = jiff::Timestamp::now().as_second();
        if let Err(error) = visits.flush(&db, now).await {
            eprintln!("Bottleship could not save its visitor counts: {error}");
        }
    }
}

/// The Visitors page's address for the top pages of the last `days` days.
pub fn range_link(days: i64) -> String {
    format!("/admin/visits?days={days}")
}

/// The first day still kept: 13 months before today.
fn oldest_kept(now: i64, zone: &TimeZone) -> String {
    let moment = jiff::Timestamp::from_second(now).unwrap_or(jiff::Timestamp::UNIX_EPOCH);
    let here = moment.to_zoned(zone.clone());
    let back = here
        .checked_sub(jiff::Span::new().months(KEEP_MONTHS))
        .unwrap_or(here);
    jiff::fmt::strtime::format("%Y-%m-%d", &back).unwrap_or_default()
}

/// Three numbers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Totals {
    pub views: i64,
    pub signed_in: i64,
    pub others: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayTotals {
    pub day: String,
    pub totals: Totals,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopPage {
    /// `bottleship`, `site:<address>` or `app:<address>`.
    pub place: String,
    pub path: String,
    pub totals: Totals,
}

/// What the Visitors page shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// The last 30 days, today first.
    pub days: Vec<DayTotals>,
    pub top: Vec<TopPage>,
    /// Today's visitor memory filled up, so new visitors aren't counted.
    pub full: bool,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    const NOON: i64 = 1_794_398_400; // 2026-11-11 12:00 UTC

    fn stranger(address: &str, agent: &'static str) -> Who<'static> {
        Who::Stranger {
            address: address.parse().unwrap(),
            agent,
        }
    }

    fn rows(visits: &Visits) -> Vec<Row> {
        let mut state = visits.lock();
        let mut rows = state.take_unsaved();
        rows.sort_by(|a, b| (&a.place, &a.path).cmp(&(&b.place, &b.path)));
        rows
    }

    fn row<'a>(rows: &'a [Row], place: &str, path: &str) -> &'a Row {
        rows.iter()
            .find(|row| row.place == place && row.path == path)
            .unwrap()
    }

    #[test]
    fn two_views_from_one_browser_are_two_views_and_one_visitor() {
        let visits = Visits::new();
        let me = stranger("192.168.1.20", "Firefox");
        visits.view(NOON, "bottleship", "/", me);
        visits.view(NOON + 5, "bottleship", "/", me);
        let rows = rows(&visits);
        let page = row(&rows, "bottleship", "/");
        assert_eq!((page.views, page.signed_in, page.others), (2, 0, 1));
        let total = row(&rows, "*", "*");
        assert_eq!((total.views, total.others), (2, 1));
    }

    #[test]
    fn another_browser_on_the_same_address_is_another_visitor() {
        let visits = Visits::new();
        visits.view(NOON, "bottleship", "/", stranger("192.168.1.20", "Firefox"));
        visits.view(NOON, "bottleship", "/", stranger("192.168.1.20", "Chrome"));
        let rows = rows(&visits);
        assert_eq!(row(&rows, "bottleship", "/").others, 2);
    }

    #[test]
    fn one_account_is_one_signed_in_visitor_at_any_address() {
        let visits = Visits::new();
        visits.view(NOON, "bottleship", "/", Who::Account(7));
        visits.view(NOON, "bottleship", "/", Who::Account(7));
        visits.view(NOON, "bottleship", "/", Who::Account(8));
        let rows = rows(&visits);
        let page = row(&rows, "bottleship", "/");
        assert_eq!((page.views, page.signed_in, page.others), (3, 2, 0));
    }

    #[test]
    fn a_visitor_counts_once_a_day_in_the_total_across_pages() {
        let visits = Visits::new();
        let me = stranger("192.168.104.5", "Firefox");
        visits.view(NOON, "bottleship", "/", me);
        visits.view(NOON, "bottleship", "/sites", me);
        let rows = rows(&visits);
        assert_eq!(row(&rows, "bottleship", "/").others, 1);
        assert_eq!(row(&rows, "bottleship", "/sites").others, 1);
        let total = row(&rows, "*", "*");
        assert_eq!((total.views, total.others), (2, 1));
    }

    #[test]
    fn robots_are_not_counted() {
        let visits = Visits::new();
        for agent in [
            "Googlebot/2.1",
            "AhrefsBot",
            "SomeCrawler 1.0",
            "Yahoo! Slurp",
            "Baiduspider",
        ] {
            visits.view(NOON, "bottleship", "/", stranger("203.0.113.9", agent));
        }
        assert!(rows(&visits).is_empty());
    }

    #[test]
    fn an_app_entry_counts_once_a_day_for_each_visitor() {
        let visits = Visits::new();
        let me = stranger("192.168.104.5", "Firefox");
        for _ in 0..50 {
            visits.entry(NOON, "app:tv.example.com", "/", me);
        }
        visits.entry(NOON, "app:tv.example.com", "/", Who::Account(3));
        let rows = rows(&visits);
        let page = row(&rows, "app:tv.example.com", "/");
        assert_eq!((page.views, page.signed_in, page.others), (2, 1, 1));
    }

    #[test]
    fn after_the_salt_changes_the_same_person_counts_again() {
        let visits = Visits::new();
        let me = stranger("192.168.104.5", "Firefox");
        visits.view(NOON, "bottleship", "/", me);
        let first = visits.lock().fingerprint(me);
        visits.view(NOON + 86_400, "bottleship", "/", me);
        let second = visits.lock().fingerprint(me);
        assert_ne!(first, second);
        let mut state = visits.lock();
        // Yesterday's totals wait to be written, with today's.
        assert_eq!(state.pending.len(), 2);
        let today = state.take_unsaved();
        assert_eq!(
            today
                .iter()
                .find(|r| r.place == "bottleship")
                .unwrap()
                .others,
            1
        );
        assert_ne!(state.pending[0].day, today[0].day);
        // Yesterday's fingerprints are gone from memory.
        assert_eq!(state.seen.len(), 2);
    }

    #[test]
    fn pages_past_the_limit_are_counted_together() {
        let visits = Visits::new();
        for n in 0..(MAX_PAGES + 50) {
            visits.view(NOON, "bottleship", &format!("/p/{n}"), Who::Account(1));
        }
        let state = visits.lock();
        // The limit (the day's total is one of them), and the "(other)" page.
        assert_eq!(state.pages.len(), MAX_PAGES + 1);
        let other = &state.pages[state.index[&("bottleship".to_string(), OTHER_PATH.to_string())]];
        assert!(other.views >= 50);
    }

    #[test]
    fn past_the_fingerprint_limit_views_count_but_new_visitors_do_not() {
        let visits = Visits::new();
        {
            let mut state = visits.lock();
            state.roll_over(NOON);
            for n in 0..MAX_VISITORS {
                state.seen.insert((
                    usize::MAX,
                    [
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                        (n >> 24) as u8,
                        (n >> 16) as u8,
                        (n >> 8) as u8,
                        n as u8,
                    ],
                ));
            }
        }
        visits.view(
            NOON,
            "bottleship",
            "/",
            stranger("192.168.104.5", "Firefox"),
        );
        assert!(visits.is_full());
        let rows = rows(&visits);
        let page = row(&rows, "bottleship", "/");
        assert_eq!((page.views, page.others), (1, 0));
    }

    #[test]
    fn page_addresses_lose_their_query_and_odd_characters() {
        assert_eq!(tidy_path("/dashboard?id=3&x=1"), "/dashboard");
        assert_eq!(tidy_path("/a\u{7}b#top"), "/ab");
        assert_eq!(tidy_path(""), "/");
        assert_eq!(tidy_path(&"x".repeat(500)).chars().count(), MAX_PATH_CHARS);
    }

    #[test]
    fn the_oldest_kept_day_is_thirteen_months_back() {
        assert_eq!(oldest_kept(NOON, &TimeZone::UTC), "2025-10-11");
    }

    #[test]
    fn days_change_at_midnight_in_the_sites_zone() {
        let berlin = TimeZone::get("Europe/Berlin").unwrap();
        // 2026-11-11 23:30 UTC is already the 12th in Berlin.
        let late = NOON + 11 * 3600 + 1800;
        assert_eq!(day_name(late, &TimeZone::UTC), "2026-11-11");
        assert_eq!(day_name(late, &berlin), "2026-11-12");
    }
}

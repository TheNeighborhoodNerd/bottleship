//! The privacy notice, built from what is switched on (job 8, 2026-12-11).
//!
//! - Every kind of data kept about people is a [`Feature`] with a
//!   [`words::Sheet`] (what, why, for how long, who sees it). The notice is
//!   the sheets of the features that are on; nobody writes it by hand.
//! - What is sent to someone else is a [`Share`]; the notice says "nothing"
//!   only when no known connection sends anything.
//! - A person's OK is saved as the **items** of the notice they read (each
//!   item names a feature and a fingerprint of its sentences). A later notice
//!   that has an item they haven't seen (a new thing kept, or its sentences
//!   changed: longer, more people, somewhere new) asks again; one that only
//!   keeps less is covered and asks nothing.
//! - Until a person is covered they get one notification linking to the
//!   notice. Nothing is switched off for them in the meantime because every
//!   feature listed as optional here keeps no personal data (counts and
//!   admin-only records only); when a feature that does arrives, it gets a
//!   Yes / No thanks choice before it applies to that person.
//!
//! Not built yet (see docs/plans/reference/2026-12-privacy-notice.md): data
//! sheets for other apps (Craft Anything research), the 30 / 365 day member
//! addresses, and each member's "your devices and places" page.

use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};

pub mod apps;
pub mod places;
pub mod words;

/// Something Bottleship keeps about people.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Feature {
    /// Having an account (always).
    Account,
    /// The activity log: sign-ins and admin changes (always).
    ActivityLog,
    /// Where admins signed in from (admins only; always).
    AdminPlaces,
    /// The Visits page's counts.
    Visits,
    /// Paired machines' readings.
    Machines,
    /// Devices seen on the home network.
    Network,
    /// Counted links and funnels.
    Funnels,
    /// A table that takes notices from a donation site.
    Notices,
    /// Where each sign-in to an account came from (always).
    MemberPlaces,
    /// Problem reports and ideas members send, with their pictures and
    /// replies (always: any member can send one).
    Reports,
}

impl Feature {
    pub const ALL: [Self; 10] = [
        Self::Account,
        Self::ActivityLog,
        Self::AdminPlaces,
        Self::Visits,
        Self::Machines,
        Self::Network,
        Self::Funnels,
        Self::Notices,
        Self::MemberPlaces,
        Self::Reports,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Account => "account",
            Self::ActivityLog => "activity_log",
            Self::AdminPlaces => "admin_places",
            Self::Visits => "visits",
            Self::Machines => "machines",
            Self::Network => "network",
            Self::Funnels => "funnels",
            Self::Notices => "notices",
            Self::MemberPlaces => "member_places",
            Self::Reports => "reports",
        }
    }

    /// Needed to have an account: told, not asked.
    pub fn required(self) -> bool {
        matches!(
            self,
            Self::Account | Self::ActivityLog | Self::AdminPlaces | Self::MemberPlaces
        )
    }

    /// Only an admin is affected.
    pub fn admins_only(self) -> bool {
        matches!(self, Self::AdminPlaces)
    }

    /// Optional and about the member: they are asked Yes or No thanks, and
    /// nothing applies to them until they say Yes (today only Visits, whose
    /// counts include members as daily totals).
    pub fn asks_members(self) -> bool {
        matches!(self, Self::Visits)
    }

    /// Whether it keeps anything personal about visitors without an account.
    /// None does today (visitors are counted with no address or code kept),
    /// so no visitor pop-up is drawn.
    pub fn about_visitors(self) -> bool {
        false
    }

    /// The word kept in `privacy_choices`.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|feature| feature.key() == key)
    }
}

/// Whether visitors who have no account must be told and asked before
/// anything is kept about them (decision 5). True only when something that
/// is on keeps something personal about visitors. A rule, not a screen: no
/// banner is drawn until a feature makes this true.
pub fn visitors_need_notice(facts: &Facts) -> bool {
    Feature::ALL
        .into_iter()
        .any(|feature| feature.about_visitors() && facts.keeps(feature))
}

/// Something sent to someone else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Share {
    Mail,
    Cloudflare,
    Plex,
    /// Reports copied to a Forgejo repository.
    Forgejo,
}

impl Share {
    pub const ALL: [Self; 4] = [Self::Mail, Self::Cloudflare, Self::Plex, Self::Forgejo];

    pub fn key(self) -> &'static str {
        match self {
            Self::Mail => "mail",
            Self::Cloudflare => "cloudflare",
            Self::Plex => "plex",
            Self::Forgejo => "forgejo",
        }
    }
}

/// What is switched on, read from the settings.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts {
    /// The "Visit counts" switch.
    pub visits: bool,
    /// Days the full sign-in address, and the country, are kept.
    pub member_full_days: i64,
    pub member_place_days: i64,
    pub machines: bool,
    pub network: bool,
    pub funnels: bool,
    /// Viewers' cities are kept (#517).
    pub stream_places: bool,
    pub notices: bool,
    pub mail: bool,
    pub cloudflare: bool,
    pub plex: bool,
    /// Reports are connected to a Forgejo repository.
    pub forgejo: bool,
    /// The apps connected or found running that have a privacy sheet.
    pub apps: Vec<apps::AppOnServer>,
    /// Something runs, or is connected, that has no sheet: the notice says
    /// to ask the admin.
    pub unknown_apps: bool,
    /// The admin's own promise, on unless turned off.
    pub sell_nothing: bool,
    /// The admin's own text, added at the end.
    pub extra: String,
}

impl Facts {
    /// Whether a feature is on.
    pub fn keeps(&self, feature: Feature) -> bool {
        match feature {
            Feature::Account
            | Feature::ActivityLog
            | Feature::AdminPlaces
            | Feature::MemberPlaces
            | Feature::Reports => true,
            Feature::Visits => self.visits,
            Feature::Machines => self.machines,
            Feature::Network => self.network,
            Feature::Funnels => self.funnels,
            Feature::Notices => self.notices,
        }
    }

    pub fn shares(&self, share: Share) -> bool {
        match share {
            Share::Mail => self.mail,
            Share::Cloudflare => self.cloudflare,
            Share::Plex => self.plex,
            Share::Forgejo => self.forgejo,
        }
    }

    /// While something is known to be shared, the "we share nothing" line
    /// can't show, and the sell line stays the admin's to turn off only.
    pub fn shares_anything(&self) -> bool {
        Share::ALL.iter().any(|share| self.shares(*share))
    }
}

const SELL_KEY: &str = "privacy_sell_nothing";
const EXTRA_KEY: &str = "privacy_extra";
pub const MAX_EXTRA: usize = 1000;

fn exists(db: &Connection, sql: &str) -> rusqlite::Result<bool> {
    db.query_row(sql, [], |row| row.get(0))
}

fn setting(db: &Connection, key: &str) -> rusqlite::Result<Option<String>> {
    db.query_row("SELECT value FROM settings WHERE key = ?1", [key], |row| {
        row.get(0)
    })
    .optional()
}

/// Reads what is switched on.
pub fn facts(db: &Connection) -> rusqlite::Result<Facts> {
    Ok(Facts {
        visits: crate::features::Features::read(db)?.visits,
        member_full_days: places::limits(db)?.0,
        member_place_days: places::limits(db)?.1,
        machines: exists(
            db,
            "SELECT EXISTS (SELECT 1 FROM machines WHERE paired_at IS NOT NULL)",
        )?,
        network: exists(db, "SELECT EXISTS (SELECT 1 FROM network_sources)")?,
        stream_places: crate::streams::is_on(db)?,
        funnels: exists(
            db,
            "SELECT EXISTS (SELECT 1 FROM visit_links) OR EXISTS (SELECT 1 FROM visit_funnels)",
        )?,
        notices: exists(db, "SELECT EXISTS (SELECT 1 FROM collection_notices)")?,
        mail: exists(
            db,
            "SELECT EXISTS (SELECT 1 FROM mail_settings WHERE id = 1)",
        )?,
        cloudflare: exists(
            db,
            "SELECT EXISTS (SELECT 1 FROM cloudflare WHERE mode != 'off')",
        )?,
        plex: exists(
            db,
            "SELECT EXISTS (SELECT 1 FROM plex_settings WHERE sealed_owner_token IS NOT NULL)",
        )?,
        forgejo: exists(
            db,
            "SELECT EXISTS (SELECT 1 FROM report_forge WHERE id = 1)",
        )?,
        apps: apps::on_server(db)?
            .into_iter()
            .filter(|app| app.sheet.is_some())
            .collect(),
        unknown_apps: apps::unknown_running(db)?,
        sell_nothing: setting(db, SELL_KEY)?.as_deref() != Some("0"),
        extra: setting(db, EXTRA_KEY)?.unwrap_or_default(),
    })
}

/// What this person is shown: everything for an admin; for a member, only the
/// other apps they have an account in.
pub fn facts_for(db: &Connection, account: i64, admin: bool) -> rusqlite::Result<Facts> {
    let mut facts = facts(db)?;
    if !admin {
        facts.apps = apps::for_member(db, account, &facts.apps)?;
    }
    Ok(facts)
}

/// What the activity log calls the admin's own texts on the privacy page.
pub const LOG_SUBJECT: &str = "privacy page";

/// The admin's own part as it is now: "we sell nothing", and the added text.
pub fn admin_part(db: &Connection) -> rusqlite::Result<(bool, String)> {
    Ok((
        setting(db, SELL_KEY)?.as_deref() != Some("0"),
        setting(db, EXTRA_KEY)?.unwrap_or_default(),
    ))
}

/// The admin's own part: whether to say "we sell nothing", and added text.
pub fn save_admin_part(db: &Connection, sell_nothing: bool, extra: &str) -> rusqlite::Result<()> {
    let extra: String = extra
        .chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .take(MAX_EXTRA)
        .collect();
    for (key, value) in [
        (SELL_KEY, if sell_nothing { "1" } else { "0" }.to_string()),
        (EXTRA_KEY, extra.trim().to_string()),
    ] {
        db.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
    }
    Ok(())
}

fn fingerprint(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    crate::auth::hex(&digest[..4])
}

fn admin_or_all(app: &apps::AppOnServer) -> bool {
    app.sheet.is_some()
}

/// A short fingerprint of an app's sentences, so a change in what it keeps
/// asks members again. The limit read from the app is shown but not part of
/// it: it is read live and may change without the app keeping more.
fn app_fingerprint(app: &apps::AppOnServer) -> String {
    let Some(sheet) = &app.sheet else {
        return String::new();
    };
    let text = [
        sheet.records.join("|"),
        sheet.why.clone(),
        sheet.how_long.clone(),
        sheet.member_accounts.to_string(),
    ]
    .join("||");
    fingerprint(&text)
}

/// The items of the notice a person is told: each feature that is on (not
/// the admin-only ones for a member) and each thing shared, with a short
/// fingerprint of its sentences, so a change in the words is a new item.
pub fn items(facts: &Facts, admin: bool) -> Vec<String> {
    let mut out = Vec::new();
    for feature in Feature::ALL {
        if !facts.keeps(feature) || (feature.admins_only() && !admin) {
            continue;
        }
        let sheet = words::sheet(feature);
        if feature == Feature::MemberPlaces {
            // Compared by its limits: a shorter limit is covered, a longer
            // one is new collection (see `covered`).
            let text = [sheet.what, sheet.why, sheet.who].join("|");
            out.push(format!(
                "{}:{}:{}-{}",
                feature.key(),
                fingerprint(&text),
                facts.member_full_days,
                facts.member_place_days
            ));
            continue;
        }
        let text = [sheet.what, sheet.why, sheet.how_long, sheet.who].join("|");
        out.push(format!("{}:{}", feature.key(), fingerprint(&text)));
    }
    for app in &facts.apps {
        if admin_or_all(app) {
            out.push(format!("app:{}:{}", app.key, app_fingerprint(app)));
        }
    }
    for share in Share::ALL {
        if facts.shares(share) {
            out.push(format!(
                "share-{}:{}",
                share.key(),
                fingerprint(words::share(share))
            ));
        }
    }
    out
}

/// Whether what a person said OK to covers the notice now: nothing in it
/// that they haven't seen.
pub fn covered(acked: &[String], now: &[String]) -> bool {
    now.iter()
        .all(|item| acked.contains(item) || covered_by_longer(acked, item))
}

/// An item with limits (`feature:fingerprint:full-place`) is covered by one
/// that was kept at least as long: shortening asks nobody again.
fn covered_by_longer(acked: &[String], item: &str) -> bool {
    let limits = |text: &str| -> Option<(String, i64, i64)> {
        let (head, days) = text.rsplit_once(':')?;
        let (full, place) = days.split_once('-')?;
        Some((head.to_string(), full.parse().ok()?, place.parse().ok()?))
    };
    let Some((head, full, place)) = limits(item) else {
        return false;
    };
    acked
        .iter()
        .filter_map(|old| limits(old))
        .any(|(old_head, old_full, old_place)| {
            old_head == head && old_full >= full && old_place >= place
        })
}

pub fn acked(db: &Connection, account: i64) -> rusqlite::Result<Option<Vec<String>>> {
    Ok(db
        .query_row(
            "SELECT items FROM privacy_acks WHERE account_id = ?1",
            [account],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .map(|items| items.split(',').map(str::to_string).collect()))
}

/// Saves that this person read and said OK to the notice as it is now.
pub fn acknowledge(db: &Connection, account: i64, admin: bool, at: i64) -> rusqlite::Result<()> {
    let items = items(&facts_for(db, account, admin)?, admin).join(",");
    db.execute(
        "INSERT INTO privacy_acks (account_id, items, at) VALUES (?1, ?2, ?3)
         ON CONFLICT (account_id) DO UPDATE SET items = excluded.items, at = excluded.at",
        params![account, items, at],
    )?;
    Ok(())
}

/// The SHA-256 of the items a person was shown: it names the notice version
/// in `privacy_choices`.
pub fn notice_version(items: &[String]) -> String {
    crate::auth::hex(&Sha256::digest(items.join(",").as_bytes()))
}

/// Saves a member's Yes or No thanks (the last answer wins), with the notice
/// they were shown and the date. An optional feature only.
pub fn choose(
    db: &Connection,
    account: i64,
    feature: Feature,
    yes: bool,
    notice: &str,
    at: i64,
) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO privacy_choices (account_id, feature, yes, notice, at)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (account_id, feature) DO UPDATE SET
             yes = excluded.yes, notice = excluded.notice, at = excluded.at",
        params![account, feature.key(), yes, notice, at],
    )?;
    Ok(())
}

/// The answer a member gave: `None` until they answer.
pub fn answer(db: &Connection, account: i64, feature: Feature) -> rusqlite::Result<Option<bool>> {
    db.query_row(
        "SELECT yes FROM privacy_choices WHERE account_id = ?1 AND feature = ?2",
        params![account, feature.key()],
        |row| row.get(0),
    )
    .optional()
}

/// Whether a feature applies to this member: false until they said Yes.
pub fn allows(db: &Connection, account: i64, feature: Feature) -> rusqlite::Result<bool> {
    Ok(answer(db, account, feature)? == Some(true))
}

/// Each optional feature that is on and asks members, with this member's
/// answer (`None` = not answered).
pub fn choices(db: &Connection, account: i64) -> rusqlite::Result<Vec<(Feature, Option<bool>)>> {
    let facts = facts(db)?;
    let mut out = Vec::new();
    for feature in Feature::ALL {
        if feature.asks_members() && facts.keeps(feature) {
            out.push((feature, answer(db, account, feature)?));
        }
    }
    Ok(out)
}

/// The accounts that said Yes to a feature (loaded into the counter at start).
pub fn said_yes(db: &Connection, feature: Feature) -> rusqlite::Result<Vec<i64>> {
    db.prepare("SELECT account_id FROM privacy_choices WHERE feature = ?1 AND yes = 1")?
        .query_map([feature.key()], |row| row.get(0))?
        .collect()
}

/// Whether this person still has something to read.
pub fn needs_ok(db: &Connection, account: i64, admin: bool) -> rusqlite::Result<bool> {
    let now = items(&facts_for(db, account, admin)?, admin);
    Ok(match acked(db, account)? {
        None => true,
        Some(acked) => !covered(&acked, &now),
    })
}

/// The kind of the notification.
pub const NOTE_KIND: &str = "privacy";
/// Where it leads.
pub const NOTICE_ADDRESS: &str = "/privacy";

/// Gives each person who has something to read one notification (never a
/// second while the first is unread). Run now and then. Gives how many.
pub fn tell_members(db: &Connection, at: i64) -> rusqlite::Result<usize> {
    let facts = facts(db)?;
    let people: Vec<(i64, bool)> = db
        .prepare("SELECT id, role = 'admin' FROM accounts")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut told = 0;
    for (account, admin) in people {
        let shown = if admin {
            facts.clone()
        } else {
            Facts {
                apps: apps::for_member(db, account, &facts.apps)?,
                ..facts.clone()
            }
        };
        let now = items(&shown, admin);
        let covered_already = acked(db, account)?.is_some_and(|acked| covered(&acked, &now));
        if covered_already {
            continue;
        }
        let waiting: bool = db.query_row(
            "SELECT EXISTS (SELECT 1 FROM notifications WHERE account_id = ?1 AND kind = ?2 AND read_at IS NULL)",
            params![account, NOTE_KIND],
            |row| row.get(0),
        )?;
        if waiting {
            continue;
        }
        crate::notifications::add(
            db,
            account,
            NOTE_KIND,
            words::NOTE_TITLE,
            words::NOTE_BODY,
            at,
        )?;
        db.execute(
            "UPDATE notifications SET link = ?1 WHERE id = last_insert_rowid()",
            [NOTICE_ADDRESS],
        )?;
        told += 1;
    }
    Ok(told)
}

/// Tells people now and then, in the background.
pub async fn keep_telling(db: crate::db::Db) {
    let mut every = tokio::time::interval(std::time::Duration::from_secs(600));
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        let at = crate::web::now();
        let _ = db
            .call(move |connection| {
                places::sweep(connection, at)?;
                tell_members(connection, at)
            })
            .await;
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

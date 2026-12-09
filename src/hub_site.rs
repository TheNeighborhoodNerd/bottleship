//! Which site of the hub a thing belongs to (step 48).
//!
//! One Bottleship can hold more than one site. Every site-level table has a
//! `hub_site_id` column; the name `site_id` already means an uploaded website.

use rusqlite::ToSql;
use rusqlite::types::{FromSql, FromSqlResult, ToSqlOutput, ValueRef};

/// A site of the hub, by its row number in `hub_sites`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct HubSiteId(pub i64);

impl Default for HubSiteId {
    fn default() -> Self {
        Self::MAIN
    }
}

impl HubSiteId {
    /// The main site, made when Bottleship first starts. Every query that
    /// shows or changes a site's things takes a site; until sites can be
    /// added, all of them are given this one.
    pub const MAIN: HubSiteId = HubSiteId(1);

    pub fn get(self) -> i64 {
        self.0
    }
}

impl ToSql for HubSiteId {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        self.0.to_sql()
    }
}

impl FromSql for HubSiteId {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        i64::column_result(value).map(HubSiteId)
    }
}

// ----- the sites themselves (step 48a) ------------------------------------

use rusqlite::{Connection, OptionalExtension};

use crate::auth::{AdminSession, AuthError, Event, record_admin_change};
use crate::db::Db;

/// The longest site name, in characters.
pub const NAME_MAX: usize = 60;
/// How many sites one Bottleship holds at most.
pub const MAX_SITES: usize = 20;
/// What the activity log calls this part.
pub const LOG_SUBJECT: &str = "sites";

/// One row of `hub_sites`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubSite {
    pub id: HubSiteId,
    pub name: String,
    /// Lower case; empty for the main site until a domain is set.
    pub domain: String,
}

impl HubSite {
    pub fn is_main(&self) -> bool {
        self.id == HubSiteId::MAIN
    }

    /// Whether Bottleship answers on this site's domain. Until serving other
    /// domains is built (48c and 48d) only the main site is live.
    pub fn is_live(&self) -> bool {
        self.is_main()
    }
}

/// Why a name was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameRefused {
    Empty,
    TooLong,
    /// Another site already has this name (ignoring capitals).
    Taken,
}

/// Why a domain was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DomainProblem {
    /// Not a usable domain (see [`crate::caddy::DomainRefused`]).
    Bad(crate::caddy::DomainRefused),
    /// A website, an app, Bottleship or another site has it already.
    InUse(crate::addresses::InUse),
    /// A subdomain of one of the sites' domains: it belongs in that site's
    /// Pages, under Subdomains.
    SubdomainOfASite,
    /// A parent of an address Bottleship already answers on.
    ParentOfAnAddress,
}

/// What stops a site being added.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AddRefused {
    pub name: Option<NameRefused>,
    pub domain: Option<DomainProblem>,
    /// There are [`MAX_SITES`] already.
    pub too_many: bool,
}

/// What goes with a site when it is removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    pub pages: i64,
    pub dashboards: i64,
    pub websites: i64,
    pub apps: i64,
    pub messages: i64,
}

/// Tidies a typed name: edges trimmed, runs of spaces made one.
pub fn tidy_name(typed: &str) -> String {
    typed.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn check_name(
    db: &Connection,
    name: &str,
    except: Option<HubSiteId>,
) -> rusqlite::Result<Result<String, NameRefused>> {
    let name = tidy_name(name);
    if name.is_empty() {
        return Ok(Err(NameRefused::Empty));
    }
    if name.chars().count() > NAME_MAX {
        return Ok(Err(NameRefused::TooLong));
    }
    let taken: bool = db
        .prepare(
            "SELECT EXISTS (SELECT 1 FROM hub_sites WHERE lower(name) = lower(?1) AND id != ?2)",
        )?
        .query_row((&name, except.map_or(-1, HubSiteId::get)), |row| row.get(0))?;
    Ok(if taken {
        Err(NameRefused::Taken)
    } else {
        Ok(name)
    })
}

fn check_domain(db: &Connection, typed: &str) -> rusqlite::Result<Result<String, DomainProblem>> {
    let domain = match crate::caddy::check_domain(typed) {
        Ok(domain) => domain,
        Err(refused) => return Ok(Err(DomainProblem::Bad(refused))),
    };
    // Every address Bottleship answers on: the sites' domains, its own
    // domain and remembered name, and each website's and app's. A new
    // domain may not sit under one of them (a subdomain belongs in that
    // site's Pages, under Subdomains) nor be a parent of one (it would
    // swallow it), so nesting is refused in both directions.
    let mut owned: Vec<String> = Vec::new();
    for sql in [
        "SELECT domain FROM hub_sites WHERE domain != ''",
        "SELECT address FROM sites",
        "SELECT address FROM apps",
        "SELECT value FROM settings WHERE key IN ('caddy_domain', 'bottleship_address')",
    ] {
        let rows: Vec<String> = db
            .prepare(sql)?
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        owned.extend(rows);
    }
    let owned: Vec<String> = owned
        .iter()
        .filter_map(|address| crate::sites::host_name(address))
        .filter(|address| !address.is_empty())
        .collect();
    if owned
        .iter()
        .any(|other| domain.ends_with(&format!(".{other}")))
    {
        return Ok(Err(DomainProblem::SubdomainOfASite));
    }
    if owned
        .iter()
        .any(|other| other.ends_with(&format!(".{domain}")))
    {
        return Ok(Err(DomainProblem::ParentOfAnAddress));
    }
    // 0 is no site's number, so nothing clashes with itself.
    if let Some(used) = crate::addresses::in_use(db, &domain, crate::addresses::Saving::HubSite(0))?
    {
        return Ok(Err(DomainProblem::InUse(used)));
    }
    Ok(Ok(domain))
}

fn read_site(row: &rusqlite::Row<'_>) -> rusqlite::Result<HubSite> {
    Ok(HubSite {
        id: row.get(0)?,
        name: row.get(1)?,
        domain: row.get(2)?,
    })
}

/// Tells the Admin when a Co-Admin changed the sites, as for other Co-Admin
/// changes. Inside the change's own transaction.
pub(crate) fn tell_the_admin(
    db: &Connection,
    who: &AdminSession,
    at: i64,
    what: &str,
) -> rusqlite::Result<()> {
    crate::auth::tell_admin(db, who.account_id(), at, |co_admin| {
        format!("{co_admin} changed the sites ({what}). See the activity log.")
    })?;
    Ok(())
}

/// The sites of the hub, kept in the same database.
#[derive(Clone)]
pub struct HubSites {
    db: Db,
}

impl HubSites {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    /// Every site, the main one first, then in the order they were added.
    pub async fn list(&self) -> Result<Vec<HubSite>, AuthError> {
        self.db.read(list).await.map_err(AuthError::Db)
    }

    /// One site, if there is one with this number.
    pub async fn get(&self, id: HubSiteId) -> Result<Option<HubSite>, AuthError> {
        self.db
            .read(move |db| {
                db.prepare("SELECT id, name, domain FROM hub_sites WHERE id = ?1")?
                    .query_row([id], read_site)
                    .optional()
            })
            .await
            .map_err(AuthError::Db)
    }

    /// The site, other than the main one, whose domain is exactly `host`
    /// (already lower case, without a port). The main site is matched by
    /// Caddy's domain instead, in the gate.
    pub async fn by_domain(&self, host: &str) -> Result<Option<HubSiteId>, AuthError> {
        let host = host.to_string();
        self.db
            .read(move |db| {
                db.prepare(
                    "SELECT id FROM hub_sites WHERE domain = ?1 AND domain != '' AND id != ?2",
                )?
                .query_row((&host, HubSiteId::MAIN), |row| row.get(0))
                .optional()
            })
            .await
            .map_err(AuthError::Db)
    }

    /// A one-time ticket into another site's domain for the main domain's
    /// login with this fingerprint (step 48d): one minute, this site, this
    /// browser. Only for a site other than the main one.
    pub async fn issue_pass_ticket(
        &self,
        site: HubSiteId,
        session_hash: Vec<u8>,
        return_path: &str,
        bound_to: Vec<u8>,
        now: i64,
    ) -> Result<String, AuthError> {
        use crate::sites::visitors::{TICKET_SECONDS, fingerprint, new_token, safe_return_path};
        let ticket = new_token()?;
        let ticket_hash = fingerprint(&ticket);
        let return_path = safe_return_path(return_path);
        self.db
            .call(move |db| {
                db.prepare("DELETE FROM hub_site_passes WHERE expires_at <= ?1")?
                    .execute([now])?;
                db.prepare(
                    "INSERT INTO hub_site_passes
                         (token_hash, kind, hub_site_id, session_hash, return_path, expires_at, bound_to)
                     VALUES (?1, 'ticket', ?2, ?3, ?4, ?5, ?6)",
                )?
                .execute((
                    &ticket_hash,
                    site,
                    &session_hash,
                    &return_path,
                    now + TICKET_SECONDS,
                    &bound_to,
                ))?;
                Ok(())
            })
            .await
            .map_err(AuthError::Db)?;
        Ok(ticket)
    }

    /// Swaps a ticket for a pass at the site's own domain: once, in time, for
    /// this site, in the browser it was made for. A ticket that comes back
    /// cancels the pass it gave.
    pub async fn redeem_pass_ticket(
        &self,
        site: HubSiteId,
        ticket: &str,
        browser: Option<String>,
        now: i64,
    ) -> Result<Option<crate::sites::visitors::Pass>, AuthError> {
        use crate::sites::visitors::{
            Pass, Redeemed, TicketTable, fingerprint, log_used_twice, new_token, redeem_ticket_in,
        };
        let ticket_hash = fingerprint(ticket);
        let pass = new_token()?;
        let pass_hash = fingerprint(&pass);
        let redeemed = self
            .db
            .call(move |db| {
                redeem_ticket_in(
                    db,
                    TicketTable::HubSites,
                    site.get(),
                    &ticket_hash,
                    browser.as_deref(),
                    &pass_hash,
                    now,
                )
            })
            .await
            .map_err(AuthError::Db)?;
        Ok(match redeemed {
            Redeemed::Pass { return_path } => Some(Pass {
                token: pass,
                return_path,
            }),
            Redeemed::Refused => None,
            Redeemed::UsedTwice => {
                log_used_twice("another site of this Bottleship");
                None
            }
        })
    }

    /// The fingerprint of the main domain's login behind a pass cookie for
    /// `site`, if the pass is good. The caller checks that login is live.
    pub async fn pass_login(
        &self,
        site: HubSiteId,
        pass: &str,
        now: i64,
    ) -> Result<Option<Vec<u8>>, AuthError> {
        let pass_hash = crate::sites::visitors::fingerprint(pass);
        self.db
            .read(move |db| {
                db.prepare(
                    "SELECT session_hash FROM hub_site_passes
                     WHERE token_hash = ?1 AND kind = 'pass' AND hub_site_id = ?2 AND expires_at > ?3",
                )?
                .query_row((&pass_hash, site, now), |row| row.get(0))
                .optional()
            })
            .await
            .map_err(AuthError::Db)
    }

    /// What goes with a site when it is removed.
    pub async fn counts(&self, id: HubSiteId) -> Result<Counts, AuthError> {
        self.db
            .read(move |db| {
                let count = |table: &str| -> rusqlite::Result<i64> {
                    db.prepare(&format!(
                        "SELECT COUNT(*) FROM {table} WHERE hub_site_id = ?1"
                    ))?
                    .query_row([id], |row| row.get(0))
                };
                Ok(Counts {
                    pages: count("pages")?,
                    dashboards: count("dashboards")?,
                    websites: count("sites")?,
                    apps: count("apps")?,
                    messages: count("contact_messages")?,
                })
            })
            .await
            .map_err(AuthError::Db)
    }

    /// Checks a name and a domain without saving anything, for the form.
    pub async fn check_new(
        &self,
        name: &str,
        domain: &str,
    ) -> Result<Result<(String, String), AddRefused>, AuthError> {
        let (name, domain) = (name.to_string(), domain.to_string());
        self.db
            .read(move |db| check_new(db, &name, &domain))
            .await
            .map_err(AuthError::Db)
    }

    /// Adds a site: new sites start with the Default look, an empty
    /// homepage and no pages (their single-row tables get rows when first
    /// saved). Gives its number, or what was wrong. Nothing here touches
    /// DNS or Caddy.
    pub async fn add(
        &self,
        who: &AdminSession,
        name: &str,
        domain: &str,
        from: std::net::IpAddr,
        now: i64,
    ) -> Result<Result<HubSiteId, AddRefused>, AuthError> {
        let (name, domain) = (name.to_string(), domain.to_string());
        let who = who.clone();
        self.db
            .call(move |db| {
                let transaction = db.transaction()?;
                let (name, domain) = match check_new(&transaction, &name, &domain)? {
                    Ok(checked) => checked,
                    Err(refused) => return Ok(Err(refused)),
                };
                transaction.execute(
                    "INSERT INTO hub_sites (name, domain, position, created)
                     VALUES (?1, ?2, (SELECT COALESCE(MAX(position), 0) + 1 FROM hub_sites), ?3)",
                    (&name, &domain, now),
                )?;
                let id = HubSiteId(transaction.last_insert_rowid());
                // The site's own name setting, so Branding shows it too.
                transaction.execute(
                    "INSERT INTO hub_site_settings (hub_site_id, key, value) VALUES (?1, 'site_name', ?2)",
                    (id, &name),
                )?;
                let words = format!("added {name} ({domain})");
                record_admin_change(
                    &transaction,
                    now,
                    &who,
                    Event::SettingChanged,
                    LOG_SUBJECT,
                    Some(("", &words)),
                    from,
                )?;
                tell_the_admin(&transaction, &who, now, "added a site")?;
                transaction.commit()?;
                Ok(Ok(id))
            })
            .await
            .map_err(AuthError::Db)
    }

    /// Renames a site. `Ok(Ok(false))` if there is no such site.
    pub async fn rename(
        &self,
        who: &AdminSession,
        id: HubSiteId,
        name: &str,
        from: std::net::IpAddr,
        now: i64,
    ) -> Result<Result<bool, NameRefused>, AuthError> {
        let name = name.to_string();
        let who = who.clone();
        self.db
            .call(move |db| {
                let transaction = db.transaction()?;
                let name = match check_name(&transaction, &name, Some(id))? {
                    Ok(name) => name,
                    Err(refused) => return Ok(Err(refused)),
                };
                let before: Option<String> = transaction
                    .prepare("SELECT name FROM hub_sites WHERE id = ?1")?
                    .query_row([id], |row| row.get(0))
                    .optional()?;
                let Some(before) = before else {
                    return Ok(Ok(false));
                };
                if before != name {
                    // The site's name setting (Branding) follows; for the
                    // main site a trigger keeps `hub_sites` in step instead.
                    transaction.execute(
                        "INSERT INTO hub_site_settings (hub_site_id, key, value) VALUES (?1, 'site_name', ?2)
                         ON CONFLICT (hub_site_id, key) DO UPDATE SET
                             value = excluded.value,
                             updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')",
                        (id, &name),
                    )?;
                    transaction.execute("UPDATE hub_sites SET name = ?2 WHERE id = ?1", (id, &name))?;
                    record_admin_change(
                        &transaction,
                        now,
                        &who,
                        Event::SettingChanged,
                        LOG_SUBJECT,
                        Some((&before, &name)),
                        from,
                    )?;
                    tell_the_admin(&transaction, &who, now, "renamed a site")?;
                }
                transaction.commit()?;
                Ok(Ok(true))
            })
            .await
            .map_err(AuthError::Db)
    }

    /// Which sites each admin left open in the settings menu.
    pub async fn folds(&self, account: i64) -> Result<Vec<(HubSiteId, bool)>, AuthError> {
        self.db
            .read(move |db| {
                db.prepare("SELECT hub_site_id, open FROM hub_site_folds WHERE account_id = ?1")?
                    .query_map([account], |row| {
                        Ok((row.get(0)?, row.get::<_, i64>(1)? != 0))
                    })?
                    .collect()
            })
            .await
            .map_err(AuthError::Db)
    }

    /// Remembers that this admin opened or folded a site's group. Only for
    /// a site that exists.
    pub async fn set_fold(&self, account: i64, id: HubSiteId, open: bool) -> Result<(), AuthError> {
        self.db
            .call(move |db| {
                db.execute(
                    "INSERT INTO hub_site_folds (account_id, hub_site_id, open)
                     SELECT ?1, id, ?3 FROM hub_sites WHERE id = ?2
                     ON CONFLICT (account_id, hub_site_id) DO UPDATE SET open = excluded.open",
                    (account, id, i64::from(open)),
                )?;
                Ok(())
            })
            .await
            .map_err(AuthError::Db)
    }
}

fn list(db: &Connection) -> rusqlite::Result<Vec<HubSite>> {
    db.prepare("SELECT id, name, domain FROM hub_sites ORDER BY position, id")?
        .query_map([], read_site)?
        .collect()
}

fn check_new(
    db: &Connection,
    name: &str,
    domain: &str,
) -> rusqlite::Result<Result<(String, String), AddRefused>> {
    let mut refused = AddRefused::default();
    let count: i64 = db.query_row("SELECT COUNT(*) FROM hub_sites", [], |row| row.get(0))?;
    refused.too_many = usize::try_from(count).unwrap_or(usize::MAX) >= MAX_SITES;
    let name = match check_name(db, name, None)? {
        Ok(name) => Some(name),
        Err(problem) => {
            refused.name = Some(problem);
            None
        }
    };
    let domain = match check_domain(db, domain)? {
        Ok(domain) => Some(domain),
        Err(problem) => {
            refused.domain = Some(problem);
            None
        }
    };
    match (name, domain) {
        (Some(name), Some(domain)) if !refused.too_many => Ok(Ok((name, domain))),
        _ => Ok(Err(refused)),
    }
}

/// The site a request asked for with `?site=`: the one with that number,
/// else the main site, never an error (old links keep working).
pub fn chosen(sites: &[HubSite], asked: Option<&str>) -> HubSiteId {
    asked
        .and_then(|text| text.trim().parse::<i64>().ok())
        .map(HubSiteId)
        .filter(|id| sites.iter().any(|site| site.id == *id))
        .unwrap_or(HubSiteId::MAIN)
}

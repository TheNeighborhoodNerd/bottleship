//! Apps behind Bottleship's sign-in: the login gate (roadmap step 12: f50, f51,
//! f71).
//!
//! An app (Jellyfin, Sonarr, ...) runs somewhere on the home network and is
//! put online by Caddy at its own address. Before Caddy passes any visit on,
//! it asks Bottleship "may this person open this app?" (Caddy's `forward_auth`,
//! answered in [`crate::web::gate_check`]). Bottleship answers from:
//!
//! - who may open the app: the same rules and the one access check
//!   ([`crate::access::may_see`]) as websites and dashboards;
//! - "home network only", from the visitor's real address (step 11);
//! - the app's own pass cookie, which only that app's address gets, and
//!   which can only answer this question for that app (see
//!   [`crate::web::gate`] and [`Apps::issue_ticket`]).
//!
//! Decided: the gate fails closed. While Bottleship is stopped or broken,
//! nobody can open a gated app.

use std::net::IpAddr;

use rusqlite::{Connection, OptionalExtension};

use crate::access::Access;
use crate::auth::{
    AdminSession, AuthError, Event, GroupId, TwoStepAdminSession, record_admin_change,
};
use crate::db::Db;
use crate::hub_site::HubSiteId;
use crate::sites::visitors::{Pass, TICKET_SECONDS, fingerprint, new_token, safe_return_path};
use crate::sites::{AddressRefused, check_address};

/// An app's number in the database.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AppId(i64);

impl AppId {
    pub fn new(id: i64) -> Self {
        Self(id)
    }

    pub fn get(self) -> i64 {
        self.0
    }
}

/// The longest app name.
pub const MAX_NAME_CHARS: usize = 60;

/// One app, as Bottleship knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    pub id: AppId,
    pub name: String,
    pub address: String,
    /// Where Caddy sends visitors (`localhost:8096`), or empty when the
    /// owner's own Caddyfile has the app's block.
    pub upstream: String,
    pub access: Access,
    pub home_only: bool,
    /// The fingerprint of the app's own API key, if the admin gave it:
    /// requests carrying that key pass the gate (phone apps).
    pub api_key_hash: Option<Vec<u8>>,
    /// The key also counts in the web address (`?apikey=`), not only in the
    /// `X-Api-Key` header (#197). Off unless the admin turns it on.
    pub key_in_address: bool,
    /// The app's manifest and icons pass the gate signed out, for "Add to
    /// home screen" (#499). On unless the admin turns it off, as for an app
    /// that serves people's own files.
    pub home_screen_icons: bool,
}

impl App {
    /// Bottleship writes this app's whole Caddy block (rather than the owner's
    /// Caddyfile having it).
    pub fn caddy_block_by_bottleship(&self) -> bool {
        !self.upstream.is_empty()
    }
}

/// What the admin typed to add or change an app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppForm {
    pub name: String,
    pub address: String,
    pub upstream: String,
    pub access: Access,
    pub home_only: bool,
    pub api_key: ApiKeyChange,
    pub key_in_address: bool,
    pub home_screen_icons: bool,
}

/// A site of a Caddyfile on its way to being an app ([`Apps::bring`]).
#[derive(Debug, Clone)]
pub struct Brought {
    pub name: String,
    pub address: String,
    /// `None`: as it is now, for an app Bottleship has already.
    pub access: Option<Access>,
    /// Caddy asks Bottleship before every visit.
    pub gated: bool,
    /// Its icon's word (`selfhst:sonarr`), kept already.
    pub icon: Option<String>,
    /// Shown in the menu. Adding to a dashboard leaves the menu as it is.
    pub in_menu: bool,
}

/// What the form says about the app's API key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiKeyChange {
    /// Left empty: keep what is saved (none, for a new app).
    Keep,
    /// A key was typed (already tidied).
    Set(String),
    /// "Forget the API key" was ticked.
    Forget,
}

/// The longest API key Bottleship takes. Real ones are 32 hex characters.
const MAX_API_KEY_CHARS: usize = 200;

/// Every problem with an [`AppForm`], so the form can show them at once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppRefused {
    NameMissing,
    NameTooLong,
    Address(AddressRefused),
    /// Another app or a website has this address.
    AddressTaken,
    /// The exact main address of a site: apps go under it, not on it.
    AddressIsMain,
    /// Not a plain `name:port`.
    UpstreamNotPlain,
    /// Caddy's own admin address, or Bottleship's own port: never published.
    UpstreamProtected,
    /// Too short, too long, or with spaces or odd characters.
    ApiKeyOdd,
}

/// Checks a form, tidying what was typed.
pub fn check(form: &AppForm, bottleship_domain: Option<&str>) -> Result<AppForm, Vec<AppRefused>> {
    let mut problems = Vec::new();
    let name = form.name.trim().to_string();
    if name.is_empty() {
        problems.push(AppRefused::NameMissing);
    } else if name.chars().count() > MAX_NAME_CHARS || name.chars().any(char::is_control) {
        problems.push(AppRefused::NameTooLong);
    }
    let address = match check_address(&form.address, bottleship_domain) {
        Ok(address) => address,
        Err(AddressRefused::BottleshipOwnAddress) => {
            problems.push(AppRefused::AddressIsMain);
            String::new()
        }
        Err(refused) => {
            problems.push(AppRefused::Address(refused));
            String::new()
        }
    };
    let upstream = tidy_upstream(&form.upstream);
    if !upstream.is_empty() && !crate::caddy::is_plain_upstream(&upstream) {
        problems.push(AppRefused::UpstreamNotPlain);
    } else if crate::fetch::upstream_is_protected(&upstream) {
        problems.push(AppRefused::UpstreamProtected);
    }
    let api_key = match &form.api_key {
        ApiKeyChange::Set(typed) => {
            let key = typed.trim().to_string();
            if key.is_empty() {
                ApiKeyChange::Keep
            } else if key.len() < 16
                || key.len() > MAX_API_KEY_CHARS
                || !key.chars().all(|c| c.is_ascii_graphic())
            {
                problems.push(AppRefused::ApiKeyOdd);
                ApiKeyChange::Keep
            } else {
                ApiKeyChange::Set(key)
            }
        }
        other => other.clone(),
    };
    if problems.is_empty() {
        Ok(AppForm {
            name,
            address,
            upstream,
            access: form.access.clone(),
            home_only: form.home_only,
            api_key,
            key_in_address: form.key_in_address,
            home_screen_icons: form.home_screen_icons,
        })
    } else {
        Err(problems)
    }
}

/// `http://localhost:8096/` becomes `localhost:8096`.
fn tidy_upstream(typed: &str) -> String {
    let mut text = typed.trim().to_ascii_lowercase();
    for scheme in ["http://", "https://"] {
        if let Some(rest) = text.strip_prefix(scheme) {
            text = rest.to_string();
        }
    }
    text.trim_end_matches('/').to_string()
}

/// The apps Bottleship gates.
#[derive(Clone)]
pub struct Apps {
    db: Db,
    /// The site being shown or edited: the main site unless [`Self::in_site`].
    site: HubSiteId,
}

impl Apps {
    pub fn new(db: Db) -> Self {
        Self {
            db,
            site: HubSiteId::MAIN,
        }
    }

    /// The same, for one site of the hub.
    pub fn in_site(mut self, site: HubSiteId) -> Self {
        self.site = site;
        self
    }

    async fn run<T, F>(&self, work: F) -> Result<T, AuthError>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static,
    {
        self.db
            .call(move |connection| {
                let transaction = connection.transaction()?;
                let result = work(&transaction)?;
                transaction.commit()?;
                Ok(result)
            })
            .await
            .map_err(AuthError::Db)
    }

    /// Like `run`, on a read-only connection that runs alongside other
    /// reads and writes (issue #12). For work that changes nothing.
    async fn read<T, F>(&self, work: F) -> Result<T, AuthError>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static,
    {
        self.db.read(work).await.map_err(AuthError::Db)
    }

    /// The name of the site whose main address this is, if it is one.
    pub async fn main_address_of(&self, address: &str) -> Result<Option<String>, AuthError> {
        let address = address.to_string();
        self.read(move |db| crate::addresses::main_address_of(db, &address))
            .await
    }

    /// What each address looks like (see [`crate::addresses::looks`]), for the
    /// Caddyfile import page: the same order as given.
    pub async fn look_at(
        &self,
        addresses: Vec<String>,
    ) -> Result<Vec<crate::addresses::Looks>, AuthError> {
        self.read(move |db| {
            addresses
                .iter()
                .map(|address| crate::addresses::looks(db, address, &addresses))
                .collect()
        })
        .await
    }

    /// Every app of the main site, by name, for the admin's list. (Bottleship's
    /// Caddy file reads every site's apps itself.)
    pub async fn list(&self) -> Result<Vec<App>, AuthError> {
        let site = self.site;
        self.read(move |db| all(db, site)).await
    }

    /// Every app of every site, by name: for what isn't one site's, such as
    /// matching containers to apps (#182).
    pub async fn every_site(&self) -> Result<Vec<App>, AuthError> {
        self.read(|db| {
            let rows = db
                .prepare(&format!("SELECT {COLUMNS} FROM apps ORDER BY name, id"))?
                .query_map([], row)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            rows.into_iter().map(|found| build(db, found)).collect()
        })
        .await
    }

    /// The app at this address, for the gate. Found on any site: the address
    /// is unique across the hub, and the host decides the site.
    pub async fn at_address(&self, address: String) -> Result<Option<App>, AuthError> {
        self.run(move |db| {
            let id: Option<i64> = db
                .prepare("SELECT id FROM apps WHERE address = ?1")?
                .query_row([&address], |row| row.get(0))
                .optional()?;
            match id {
                None => Ok(None),
                Some(id) => one_any(db, AppId::new(id)),
            }
        })
        .await
    }

    /// A one-time ticket into `app` for the Bottleship login with this
    /// fingerprint, good for one minute. The caller has already checked the
    /// person may open the app ([`crate::web::gate::decide`]).
    pub async fn issue_ticket(
        &self,
        app: AppId,
        session_hash: Vec<u8>,
        return_path: String,
        bound_to: Vec<u8>,
        now: i64,
    ) -> Result<String, AuthError> {
        let ticket = new_token()?;
        let ticket_hash = fingerprint(&ticket);
        let return_path = safe_return_path(&return_path);
        self.run(move |db| {
            db.prepare("DELETE FROM app_passes WHERE expires_at <= ?1")?
                .execute([now])?;
            db.prepare(
                "INSERT INTO app_passes (token_hash, kind, app_id, session_hash, return_path, expires_at, bound_to)
                 VALUES (?1, 'ticket', ?2, ?3, ?4, ?5, ?6)",
            )?
            .execute((&ticket_hash, app.get(), &session_hash, &return_path, now + TICKET_SECONDS, &bound_to))?;
            Ok(())
        })
        .await?;
        Ok(ticket)
    }

    /// Swaps a ticket for the app's pass, at the app's own address. A ticket
    /// works once, for one minute, for the app it was made for.
    pub async fn redeem_ticket(
        &self,
        app: AppId,
        ticket: &str,
        browser: Option<String>,
        now: i64,
    ) -> Result<Option<Pass>, AuthError> {
        let ticket_hash = fingerprint(ticket);
        let pass = new_token()?;
        let pass_hash = fingerprint(&pass);
        let redeemed = self
            .run(move |db| {
                crate::sites::visitors::redeem_ticket_in(
                    db,
                    crate::sites::visitors::TicketTable::Apps,
                    app.get(),
                    &ticket_hash,
                    browser.as_deref(),
                    &pass_hash,
                    now,
                )
            })
            .await?;
        Ok(match redeemed {
            crate::sites::visitors::Redeemed::Pass { return_path } => Some(Pass {
                token: pass,
                return_path,
            }),
            crate::sites::visitors::Redeemed::Refused => None,
            crate::sites::visitors::Redeemed::UsedTwice => {
                crate::sites::visitors::log_used_twice("an app");
                None
            }
        })
    }

    /// The fingerprint of the Bottleship login behind a pass for `app`, if the
    /// pass is good. The caller checks that login is still live.
    pub async fn pass_login(
        &self,
        app: AppId,
        pass: &str,
        now: i64,
    ) -> Result<Option<Vec<u8>>, AuthError> {
        let pass_hash = fingerprint(pass);
        self.run(move |db| {
            db.prepare(
                "SELECT session_hash FROM app_passes
                 WHERE token_hash = ?1 AND kind = 'pass' AND app_id = ?2 AND expires_at > ?3",
            )?
            .query_row((&pass_hash, app.get(), now), |row| row.get(0))
            .optional()
        })
        .await
    }

    pub async fn get(&self, id: AppId) -> Result<Option<App>, AuthError> {
        let site = self.site;
        self.read(move |db| one(db, site, id)).await
    }

    /// Whether an app shows an icon (its menu entry's, or a dashboard's).
    pub async fn has_icon(&self, id: AppId) -> Result<bool, AuthError> {
        let site = self.site;
        self.read(move |db| crate::sidebar::app_has_icon(db, site, id.get()))
            .await
    }

    /// Gives an app an icon Bottleship has kept, unless it has one.
    pub async fn give_icon(
        &self,
        _who: &AdminSession,
        id: AppId,
        word: String,
    ) -> Result<(), AuthError> {
        let site = self.site;
        self.run(move |db| crate::sidebar::give_app_icon(db, site, id.get(), &word))
            .await
    }

    /// Adds an app (already checked with [`check`]). `Ok(None)` if the
    /// address is taken by another app or a website.
    pub async fn add(
        &self,
        who: &TwoStepAdminSession,
        form: AppForm,
        from: IpAddr,
        now: i64,
    ) -> Result<Option<AppId>, AuthError> {
        let site = self.site;
        // What a gated app points at goes into the proxy's settings, so
        // changing it needs two-factor, like the Caddy page (2026-11-13:
        // no online action without two-factor, Co-Admins included).
        let who = who.as_admin();
        self.run(move |db| {
            if address_taken(db, &form.address, None)? {
                return Ok(None);
            }
            db.prepare(
                "INSERT INTO apps (name, address, upstream, visibility, min_rank, home_only, api_key_hash, created_at, hub_site_id, key_in_address, home_screen_icons)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            )?
            .execute((
                &form.name,
                &form.address,
                &form.upstream,
                form.access.word(),
                form.access.min_rank_word(),
                form.home_only,
                key_hash(&form.api_key, None),
                now,
                site,
                form.key_in_address,
                form.home_screen_icons,
            ))?;
            let id = AppId::new(db.last_insert_rowid());
            write_groups(db, id, &form.access)?;
            record_admin_change(db, now, &who, Event::AppAdded, &form.address, None, from)?;
            // Its light at once, not at the next minute (#289).
            crate::uptime::check_soon();
            Ok(Some(id))
        })
        .await
    }

    /// Who may open each app, by address, for those an admin said it of: not
    /// for one found in Caddy that nobody has looked at since.
    pub async fn said_access(
        &self,
    ) -> Result<std::collections::HashMap<String, Access>, AuthError> {
        let site = self.site;
        self.read(move |db| {
            let found: std::collections::HashSet<String> = db
                .prepare("SELECT address FROM apps WHERE hub_site_id = ?1 AND found_in_caddy = 1")?
                .query_map([site], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            Ok(all(db, site)?
                .into_iter()
                .filter(|app| app.access != Access::Admins || !found.contains(&app.address))
                .map(|app| (app.address, app.access))
                .collect())
        })
        .await
    }

    /// Adds the sites of a Caddyfile as apps (2026-12-17), all or none.
    /// One that is an app already keeps all but who may open it, and that
    /// too unless `access` says so. Says which went in or were there: each
    /// address, and `true` when it is a new app (the done page counts both).
    pub async fn bring(
        &self,
        who: &TwoStepAdminSession,
        sites: Vec<Brought>,
        from: IpAddr,
        now: i64,
    ) -> Result<Vec<(String, bool)>, AuthError> {
        let site = self.site;
        let who = who.as_admin();
        self.run(move |db| {
            let mut done = Vec::new();
            for new in &sites {
                let had: Option<i64> = db
                    .prepare("SELECT id FROM apps WHERE address = ?1 AND hub_site_id = ?2")?
                    .query_row((&new.address, site), |row| row.get(0))
                    .optional()?;
                let id = if let Some(id) = had {
                    let id = AppId::new(id);
                    if let Some(access) = &new.access
                        && let Some(before) = one(db, site, id)?
                        && before.access != *access
                    {
                        db.execute(
                            "UPDATE apps SET visibility = ?1, min_rank = ?2 WHERE id = ?3",
                            (access.word(), access.min_rank_word(), id.get()),
                        )?;
                        write_groups(db, id, access)?;
                        let said = |access: &Access| {
                            let key = before.api_key_hash.is_some();
                            describe(access, before.home_only, key, before.key_in_address, before.home_screen_icons)
                        };
                        let (old, after) = (said(&before.access), said(access));
                        let change = Some((old.as_str(), after.as_str()));
                        record_admin_change(db, now, &who, Event::AppChanged, &new.address, change, from)?;
                    }
                    id
                } else {
                    // A website's address, or another site's app.
                    if address_taken(db, &new.address, None)? {
                        continue;
                    }
                    let access = new.access.clone().unwrap_or(Access::Admins);
                    db.execute(
                        "INSERT INTO apps (name, address, upstream, visibility, min_rank, created_at, hub_site_id, found_in_caddy)
                         VALUES (?1, ?2, '', ?3, ?4, ?5, ?6, ?7)",
                        (&new.name, &new.address, access.word(), access.min_rank_word(), now, site, !new.gated),
                    )?;
                    let id = AppId::new(db.last_insert_rowid());
                    write_groups(db, id, &access)?;
                    // Deleting it later must not bring it back by itself.
                    db.execute(
                        "INSERT OR IGNORE INTO caddy_found (address, found_at) VALUES (?1, ?2)",
                        (&new.address, now),
                    )?;
                    record_admin_change(db, now, &who, Event::AppAdded, &new.address, None, from)?;
                    id
                };
                crate::sidebar::place_app(db, site, id.get(), new.icon.as_deref(), new.in_menu)?;
                done.push((new.address.clone(), had.is_none()));
            }
            if !done.is_empty() {
                crate::uptime::check_soon();
            }
            Ok(done)
        })
        .await
    }

    /// Deletes several entries of this site in one step: all or none. Each goes
    /// the way a single Remove does (the same `delete_row`), and each is
    /// written to the Activity log. Gives the addresses that went.
    pub async fn delete_many(
        &self,
        who: &TwoStepAdminSession,
        ids: Vec<AppId>,
        from: IpAddr,
        now: i64,
    ) -> Result<Result<Vec<String>, ManyRefused>, AuthError> {
        let site = self.site;
        let who = who.as_admin();
        self.run(move |db| {
            let Some(chosen) = entries_of(db, site, &ids)? else {
                return Ok(Err(if ids.is_empty() {
                    ManyRefused::NoneChosen
                } else {
                    ManyRefused::NotHere
                }));
            };
            let mut gone = Vec::new();
            for app in chosen {
                delete_row(db, app.id.get())?;
                record_admin_change(db, now, &who, Event::AppDeleted, &app.address, None, from)?;
                gone.push(app.address);
            }
            Ok(Ok(gone))
        })
        .await
    }

    /// Moves several entries of this site to another site in one step: all or
    /// none. An entry keeps its address, who may open it, its passes and its
    /// Caddy block; it leaves this site's menu for the end of the other
    /// site's. Each is written to the Activity log. Gives the addresses moved.
    pub async fn move_many(
        &self,
        who: &TwoStepAdminSession,
        ids: Vec<AppId>,
        to: HubSiteId,
        from: IpAddr,
        now: i64,
    ) -> Result<Result<Vec<String>, ManyRefused>, AuthError> {
        let site = self.site;
        let who = who.as_admin();
        self.run(move |db| {
            let names = |id: HubSiteId| -> rusqlite::Result<Option<String>> {
                db.prepare("SELECT name FROM hub_sites WHERE id = ?1")?
                    .query_row([id], |row| row.get(0))
                    .optional()
            };
            let (Some(to_name), Some(from_name)) = (names(to)?, names(site)?) else {
                return Ok(Err(ManyRefused::NoSuchSite));
            };
            if to == site {
                return Ok(Err(ManyRefused::NoSuchSite));
            }
            let Some(chosen) = entries_of(db, site, &ids)? else {
                return Ok(Err(if ids.is_empty() {
                    ManyRefused::NoneChosen
                } else {
                    ManyRefused::NotHere
                }));
            };
            let mut moved = Vec::new();
            for app in chosen {
                db.prepare("UPDATE apps SET hub_site_id = ?1 WHERE id = ?2")?
                    .execute((to, app.id.get()))?;
                crate::sidebar::move_app_place(db, app.id.get(), to)?;
                let change = Some((from_name.as_str(), to_name.as_str()));
                record_admin_change(db, now, &who, Event::AppChanged, &app.address, change, from)?;
                moved.push(app.address);
            }
            Ok(Ok(moved))
        })
        .await
    }

    /// Changes an app. `Ok(false)` if it is gone or the new address is
    /// taken.
    pub async fn change(
        &self,
        who: &TwoStepAdminSession,
        id: AppId,
        form: AppForm,
        from: IpAddr,
        now: i64,
    ) -> Result<bool, AuthError> {
        let site = self.site;
        // What a gated app points at goes into the proxy's settings, so
        // changing it needs two-factor, like the Caddy page (2026-11-13:
        // no online action without two-factor, Co-Admins included).
        let who = who.as_admin();
        self.run(move |db| {
            let Some(before) = one(db, site, id)? else {
                return Ok(false);
            };
            if address_taken(db, &form.address, Some(id))? {
                return Ok(false);
            }
            db.prepare(
                "UPDATE apps SET name = ?1, address = ?2, upstream = ?3, visibility = ?4,
                        min_rank = ?5, home_only = ?6, api_key_hash = ?7, key_in_address = ?9,
                        home_screen_icons = ?10, found_in_caddy = 0
                 WHERE id = ?8",
            )?
            .execute((
                &form.name,
                &form.address,
                &form.upstream,
                form.access.word(),
                form.access.min_rank_word(),
                form.home_only,
                key_hash(&form.api_key, before.api_key_hash.clone()),
                id.get(),
                form.key_in_address,
                form.home_screen_icons,
            ))?;
            write_groups(db, id, &form.access)?;
            let has_key = key_hash(&form.api_key, before.api_key_hash.clone()).is_some();
            let after = describe(
                &form.access,
                form.home_only,
                has_key,
                form.key_in_address,
                form.home_screen_icons,
            );
            let old = describe(
                &before.access,
                before.home_only,
                before.api_key_hash.is_some(),
                before.key_in_address,
                before.home_screen_icons,
            );
            let change = (old != after).then_some((old.as_str(), after.as_str()));
            record_admin_change(
                db,
                now,
                &who,
                Event::AppChanged,
                &form.address,
                change,
                from,
            )?;
            Ok(true)
        })
        .await
    }

    pub async fn delete(
        &self,
        who: &TwoStepAdminSession,
        id: AppId,
        from: IpAddr,
        now: i64,
    ) -> Result<bool, AuthError> {
        let site = self.site;
        // What a gated app points at goes into the proxy's settings, so
        // changing it needs two-factor, like the Caddy page (2026-11-13:
        // no online action without two-factor, Co-Admins included).
        let who = who.as_admin();
        self.run(move |db| {
            let Some(app) = one(db, site, id)? else {
                return Ok(false);
            };
            delete_row(db, id.get())?;
            record_admin_change(db, now, &who, Event::AppDeleted, &app.address, None, from)?;
            Ok(true)
        })
        .await
    }
}

/// Why several app entries were not deleted or moved. Nothing is changed when
/// one of these comes back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManyRefused {
    /// No entry was chosen.
    NoneChosen,
    /// A number is not an entry of this site (another site's, or gone).
    NotHere,
    /// Moving: the other site is this one, or there is no such site.
    NoSuchSite,
}

/// Removes an app's row. What hangs on it goes the way the database says (who
/// may open it, its pass, and the places that point to it let go). Removing
/// an app and a site taking over its address both come through here.
pub(crate) fn delete_row(db: &Connection, id: i64) -> rusqlite::Result<usize> {
    db.prepare("DELETE FROM apps WHERE id = ?1")?.execute([id])
}

/// A short phrase for the activity log.
/// The fingerprint Bottleship keeps in place of an app's API key. API keys are
/// long and random, so a fast one-way fingerprint is enough (as for Bottleship's
/// own tokens).
pub fn api_key_fingerprint(key: &str) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    Sha256::digest(key.as_bytes()).to_vec()
}

/// The fingerprint to store, given what was saved before.
fn key_hash(change: &ApiKeyChange, before: Option<Vec<u8>>) -> Option<Vec<u8>> {
    match change {
        ApiKeyChange::Keep => before,
        ApiKeyChange::Set(key) => Some(api_key_fingerprint(key)),
        ApiKeyChange::Forget => None,
    }
}

fn describe(
    access: &Access,
    home_only: bool,
    has_api_key: bool,
    key_in_address: bool,
    home_screen_icons: bool,
) -> String {
    let who = match access {
        Access::Groups(groups) => format!(
            "groups {}",
            groups
                .iter()
                .map(|group| group.get().to_string())
                .collect::<Vec<_>>()
                .join(",")
        ),
        other => {
            other.word().to_string()
                + if matches!(other, Access::RankAndAbove(_)) {
                    "+"
                } else {
                    ""
                }
        }
    };
    let mut text = who;
    if home_only {
        text.push_str(", home network only");
    }
    if has_api_key {
        text.push_str(", its API key lets phone apps in");
        if key_in_address {
            text.push_str(" (also in the web address)");
        }
    }
    if !home_screen_icons {
        text.push_str(", no home-screen icons before sign-in");
    }
    text
}

fn address_taken(db: &Connection, address: &str, except: Option<AppId>) -> rusqlite::Result<bool> {
    let saving = crate::addresses::Saving::App(except.map(AppId::get));
    Ok(crate::addresses::in_use(db, address, saving)?.is_some())
}

fn write_groups(db: &Connection, id: AppId, access: &Access) -> rusqlite::Result<()> {
    db.prepare("DELETE FROM app_groups WHERE app_id = ?1")?
        .execute([id.get()])?;
    if let Access::Groups(groups) = access {
        for group in groups {
            db.prepare(
                "INSERT OR IGNORE INTO app_groups (app_id, group_id)
                 SELECT ?1, id FROM groups WHERE id = ?2",
            )?
            .execute((id.get(), group.get()))?;
        }
    }
    Ok(())
}

type Row = (
    i64,
    String,
    String,
    String,
    String,
    String,
    bool,
    Option<Vec<u8>>,
    bool,
    bool,
);

fn row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Row> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
        row.get(8)?,
        row.get(9)?,
    ))
}

const COLUMNS: &str = "id, name, address, upstream, visibility, min_rank, home_only, api_key_hash, key_in_address, home_screen_icons";

fn build(
    db: &Connection,
    (
        id,
        name,
        address,
        upstream,
        word,
        min_rank,
        home_only,
        api_key_hash,
        key_in_address,
        home_screen_icons,
    ): Row,
) -> rusqlite::Result<App> {
    let groups = db
        .prepare("SELECT group_id FROM app_groups WHERE app_id = ?1 ORDER BY group_id")?
        .query_map([id], |row| row.get(0).map(GroupId::new))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    // An unknown word is read as the narrowest rule, admins only.
    let access = match word.as_str() {
        "everyone" | "signed_in" | "groups" => Access::from_words(&word, &min_rank, groups),
        _ => Access::Admins,
    };
    Ok(App {
        id: AppId::new(id),
        name,
        address,
        upstream,
        access,
        home_only,
        api_key_hash,
        key_in_address,
        home_screen_icons,
    })
}

/// An app by number on any site (for the gate, which knows only the address).
fn one_any(db: &Connection, id: AppId) -> rusqlite::Result<Option<App>> {
    let found = db
        .prepare(&format!("SELECT {COLUMNS} FROM apps WHERE id = ?1"))?
        .query_row([id.get()], row)
        .optional()?;
    found.map(|found| build(db, found)).transpose()
}

/// An app of the main site by number, for the admin's edit and delete.
fn one(db: &Connection, site: HubSiteId, id: AppId) -> rusqlite::Result<Option<App>> {
    let found = db
        .prepare(&format!(
            "SELECT {COLUMNS} FROM apps WHERE id = ?1 AND hub_site_id = ?2"
        ))?
        .query_row((id.get(), site), row)
        .optional()?;
    found.map(|found| build(db, found)).transpose()
}

/// The entries of this site with these numbers, each once, in the order
/// given; `None` if there are none or one is not an entry of this site.
fn entries_of(
    db: &Connection,
    site: HubSiteId,
    ids: &[AppId],
) -> rusqlite::Result<Option<Vec<App>>> {
    let mut seen = std::collections::HashSet::new();
    let mut found = Vec::new();
    for id in ids.iter().filter(|id| seen.insert(id.get())) {
        match one(db, site, *id)? {
            Some(app) => found.push(app),
            None => return Ok(None),
        }
    }
    Ok(if found.is_empty() { None } else { Some(found) })
}

fn all(db: &Connection, site: HubSiteId) -> rusqlite::Result<Vec<App>> {
    let rows = db
        .prepare(&format!(
            "SELECT {COLUMNS} FROM apps WHERE hub_site_id = ?1 ORDER BY name, id"
        ))?
        .query_map([site], row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.into_iter().map(|found| build(db, found)).collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn form(name: &str, address: &str, upstream: &str) -> AppForm {
        AppForm {
            name: name.into(),
            address: address.into(),
            upstream: upstream.into(),
            access: Access::SignedIn,
            home_only: false,
            api_key: ApiKeyChange::Keep,
            key_in_address: false,
            home_screen_icons: true,
        }
    }

    #[test]
    fn forms_are_tidied() {
        let good = check(
            &form(
                " Jellyfin ",
                "https://TV.Example.com/",
                "http://LocalHost:8096/",
            ),
            Some("example.com"),
        )
        .unwrap();
        assert_eq!(good.name, "Jellyfin");
        assert_eq!(good.address, "tv.example.com");
        assert_eq!(good.upstream, "localhost:8096");
        // No upstream: the owner's Caddyfile has the block.
        assert_eq!(
            check(&form("Sonarr", "sonarr.example.com", ""), None)
                .unwrap()
                .upstream,
            ""
        );
    }

    #[test]
    fn an_upstream_on_caddys_admin_port_is_refused_but_an_ordinary_one_is_fine() {
        for bad in ["localhost:2019", "http://127.0.0.1:2019", "[::1]:2019"] {
            assert_eq!(
                check(&form("Admin", "admin.example.com", bad), None),
                Err(vec![AppRefused::UpstreamProtected]),
                "{bad}"
            );
        }
        for good in ["localhost:8096", "jellyfin:8096", "caddy:8096"] {
            assert!(
                check(&form("Jellyfin", "jf.example.com", good), None).is_ok(),
                "{good}"
            );
        }
    }

    #[test]
    fn every_problem_is_reported_at_once() {
        assert_eq!(
            check(&form("", "nope", "localhost:8096 {"), None),
            Err(vec![
                AppRefused::NameMissing,
                AppRefused::Address(AddressRefused::NeedsDot),
                AppRefused::UpstreamNotPlain
            ])
        );
        assert_eq!(
            check(&form("Bottleship", "example.com", ""), Some("example.com")),
            Err(vec![AppRefused::AddressIsMain])
        );
    }
}

//! Who may open each hosted website, and Bottleship's menu of them (roadmap step
//! 8: f25 pages, menu and visibility, using f42's groups).
//!
//! Every website says who may open it: everyone, anyone signed in, chosen
//! groups, or admins only (where a new site starts). The answer comes from
//! the one access check, [`crate::access::may_see`], at the site's own
//! address, so a guest can't open a private site even by typing it in.
//!
//! **How a signed-in person gets into a private site.** A site lives on its
//! own address, where Bottleship's login cookie is never sent (that separation is
//! what keeps a site's scripts away from Bottleship's login). So:
//!
//! 1. A visitor with no pass is sent to Bottleship's own address.
//! 2. Bottleship, which can see their login there, checks they may open the site
//!    and hands back a one-time ticket, good for one minute and this one
//!    site.
//! 3. The site swaps the ticket for a pass cookie of its own (unreadable by
//!    the site's scripts), tied to that Bottleship login. Signing out of Bottleship ends
//!    every pass it gave out.
//!
//! The access check runs again on every request, with fresh groups, so
//! taking someone out of a group takes effect at once.

use std::net::IpAddr;

use rusqlite::{Connection, OptionalExtension};
use sha2::{Digest, Sha256};

use super::{SiteId, Sites, VersionId};
use crate::access::{Viewer, may_see};
use crate::auth::{
    AdminSession, AuthError, Event, GroupId, Rank, SESSION_MAX_SECONDS, Session,
    record_admin_change,
};

/// A stored ticket: the login it came from, where it goes, the mark of the
/// browser it was made for (see `crate::web::bind`), when it runs out, when
/// it was used, and the pass it gave.
type TicketRow = (
    Vec<u8>,
    Option<String>,
    Option<Vec<u8>>,
    i64,
    Option<i64>,
    Option<Vec<u8>>,
);

/// Where one-time tickets live: a private website's or a gated app's.
#[derive(Debug, Clone, Copy)]
pub(crate) enum TicketTable {
    Sites,
    Apps,
    /// Another site of the hub (step 48d).
    HubSites,
}

impl TicketTable {
    fn find(self) -> &'static str {
        match self {
            Self::Sites => {
                "SELECT session_hash, return_path, bound_to, expires_at, used_at, issued_pass
                 FROM site_passes WHERE token_hash = ?1 AND kind = 'ticket' AND site_id = ?2"
            }
            Self::Apps => {
                "SELECT session_hash, return_path, bound_to, expires_at, used_at, issued_pass
                 FROM app_passes WHERE token_hash = ?1 AND kind = 'ticket' AND app_id = ?2"
            }
            Self::HubSites => {
                "SELECT session_hash, return_path, bound_to, expires_at, used_at, issued_pass
                 FROM hub_site_passes WHERE token_hash = ?1 AND kind = 'ticket' AND hub_site_id = ?2"
            }
        }
    }
    fn forget(self) -> &'static str {
        match self {
            Self::Sites => "DELETE FROM site_passes WHERE token_hash = ?1",
            Self::Apps => "DELETE FROM app_passes WHERE token_hash = ?1",
            Self::HubSites => "DELETE FROM hub_site_passes WHERE token_hash = ?1",
        }
    }
    fn cancel_pass(self) -> &'static str {
        match self {
            Self::Sites => "DELETE FROM site_passes WHERE token_hash = ?1 AND kind = 'pass'",
            Self::Apps => "DELETE FROM app_passes WHERE token_hash = ?1 AND kind = 'pass'",
            Self::HubSites => "DELETE FROM hub_site_passes WHERE token_hash = ?1 AND kind = 'pass'",
        }
    }
    fn mark_used(self) -> &'static str {
        match self {
            Self::Sites => {
                "UPDATE site_passes SET used_at = ?2, issued_pass = ?3, expires_at = ?4
                 WHERE token_hash = ?1"
            }
            Self::Apps => {
                "UPDATE app_passes SET used_at = ?2, issued_pass = ?3, expires_at = ?4
                 WHERE token_hash = ?1"
            }
            Self::HubSites => {
                "UPDATE hub_site_passes SET used_at = ?2, issued_pass = ?3, expires_at = ?4
                 WHERE token_hash = ?1"
            }
        }
    }
    fn add_pass(self) -> &'static str {
        match self {
            Self::Sites => {
                "INSERT INTO site_passes (token_hash, kind, site_id, session_hash, expires_at)
                 VALUES (?1, 'pass', ?2, ?3, ?4)"
            }
            Self::Apps => {
                "INSERT INTO app_passes (token_hash, kind, app_id, session_hash, expires_at)
                 VALUES (?1, 'pass', ?2, ?3, ?4)"
            }
            Self::HubSites => {
                "INSERT INTO hub_site_passes (token_hash, kind, hub_site_id, session_hash, expires_at)
                 VALUES (?1, 'pass', ?2, ?3, ?4)"
            }
        }
    }
}

/// What came of swapping a ticket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Redeemed {
    /// A pass was stored under the given fingerprint; on to this path.
    Pass { return_path: String },
    /// Unknown, run out, or for another browser: no pass.
    Refused,
    /// Already used once: no pass, and the pass the first use gave (if
    /// any) has been cancelled. The link may have been stolen.
    UsedTwice,
}

/// Swaps a ticket for a pass (stored under `pass_hash`), in one database
/// step. A ticket works once, in time, for its owner (site or app), in the
/// browser it was made for. Whatever happens it is used up; a used ticket
/// is remembered (not deleted) so that if it comes back, the pass it gave
/// is cancelled (OAuth's rule for one-time codes, RFC 6749 4.1.2).
pub(crate) fn redeem_ticket_in(
    db: &Connection,
    table: TicketTable,
    owner: i64,
    ticket_hash: &[u8],
    browser: Option<&str>,
    pass_hash: &[u8],
    now: i64,
) -> rusqlite::Result<Redeemed> {
    let found: Option<TicketRow> = db
        .prepare(table.find())?
        .query_row((ticket_hash, owner), |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
            ))
        })
        .optional()?;
    let Some((session_hash, return_path, bound_to, expires_at, used_at, issued_pass)) = found
    else {
        // Not this owner's (or unknown): used up all the same.
        db.prepare(table.forget())?.execute([ticket_hash])?;
        return Ok(Redeemed::Refused);
    };
    if used_at.is_some() {
        if let Some(issued) = issued_pass {
            db.prepare(table.cancel_pass())?.execute([&issued])?;
        }
        return Ok(Redeemed::UsedTwice);
    }
    // Remembered for as long as a pass it gives could last.
    let keep_until = now + SESSION_MAX_SECONDS;
    let good = expires_at > now && crate::web::bind::matches(browser, bound_to.as_deref());
    if !good {
        db.prepare(table.mark_used())?
            .execute((ticket_hash, now, None::<Vec<u8>>, keep_until))?;
        return Ok(Redeemed::Refused);
    }
    db.prepare(table.add_pass())?.execute((
        pass_hash,
        owner,
        &session_hash,
        now + SESSION_MAX_SECONDS,
    ))?;
    db.prepare(table.mark_used())?
        .execute((ticket_hash, now, pass_hash, keep_until))?;
    Ok(Redeemed::Pass {
        return_path: return_path.unwrap_or_else(|| "/".to_string()),
    })
}

/// Says in Bottleship's log that a sign-in link came back after it was used, and
/// what was done. Not an error a visitor sees: they go back through Bottleship.
pub(crate) fn log_used_twice(what: &str) {
    eprintln!(
        "Bottleship: a sign-in link for {what} was used a second time (it may have been copied); the pass it gave was cancelled."
    );
}

/// How long a ticket from Bottleship to a site lasts. Only long enough for the
/// browser to follow one redirect.
pub const TICKET_SECONDS: i64 = 60;
/// Longest place-on-the-site a ticket may carry back.
const MAX_RETURN_PATH: usize = 2_000;

/// Who may open a website: the same rule dashboards use.
pub use crate::access::Access as SiteAccess;

/// What a request for a site's address needs to know first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Door {
    pub site: SiteId,
    pub address: String,
    pub version: VersionId,
    pub access: SiteAccess,
    /// The outside sites its pages may load files from (#464).
    pub allowed: Vec<String>,
}

/// One line of the menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuEntry {
    pub id: i64,
    pub address: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
}

/// What a ticket is swapped for at the site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pass {
    /// The secret for the site's pass cookie.
    pub token: String,
    /// Where on the site the visitor was going.
    pub return_path: String,
}

impl Sites {
    /// The site at `host` (lower case, no port), if one is live there.
    pub async fn door(&self, host: String) -> Result<Option<Door>, AuthError> {
        self.read(move |db| {
            let found: Option<(i64, String, Option<i64>, String)> = db
                .prepare(
                    "SELECT id, address, live_version, visibility FROM sites WHERE address = ?1",
                )?
                .query_row([&host], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                })
                .optional()?;
            let Some((id, address, Some(version), word)) = found else {
                return Ok(None);
            };
            // One of Bottleship's own names (#466): Bottleship answers, so
            // a Subdomain stored there before this check can't lock
            // everyone out.
            if crate::addresses::is_bottleships_own(db, &address)? {
                return Ok(None);
            }
            let site = SiteId::new(id);
            let allowed = db
                .prepare("SELECT host FROM outside_allowed WHERE site_id = ?1 ORDER BY host")?
                .query_map([id], |row| row.get(0))?
                .collect::<rusqlite::Result<Vec<String>>>()?;
            Ok(Some(Door {
                site,
                address,
                version: VersionId::new(version),
                access: read_access(db, site, &word)?,
                allowed,
            }))
        })
        .await
    }

    /// Who is asking, as the access check understands it. Groups are read
    /// fresh, so a change applies at once.
    pub async fn viewer_for(&self, session: Option<&Session>) -> Result<Viewer, AuthError> {
        let account = match session {
            None => return Ok(Viewer::Anonymous),
            Some(Session::Admin(_) | Session::TwoStepAdmin(_)) => return Ok(Viewer::Admin),
            Some(Session::Member(member)) => member.account_id().get(),
        };
        self.read(move |db| {
            let groups = db
                .prepare("SELECT group_id FROM group_members WHERE account_id = ?1")?
                .query_map([account], |row| row.get(0).map(GroupId::new))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let rank: Option<String> = db
                .prepare("SELECT rank FROM accounts WHERE id = ?1")?
                .query_row([account], |row| row.get(0))
                .optional()?;
            let rank = rank
                .as_deref()
                .and_then(Rank::from_key)
                .filter(|rank| !rank.at_least(Rank::CoAdmin))
                .unwrap_or(Rank::User);
            Ok(Viewer::Member { rank, groups })
        })
        .await
    }

    /// The websites this visitor may open, in menu order, leaving out any
    /// hidden from the menu.
    pub async fn menu(&self, viewer: &Viewer) -> Result<Vec<MenuEntry>, AuthError> {
        let hub = self.hub;
        let viewer = viewer.clone();
        self.read(move |db| {
            let rows = db
                .prepare(
                    "SELECT id, address, visibility FROM sites
                     WHERE hidden = 0 AND live_version IS NOT NULL AND hub_site_id = ?1
                     ORDER BY position, id",
                )?
                .query_map([hub], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let mut entries = Vec::new();
            for (id, address, word) in rows {
                let access = read_access(db, SiteId::new(id), &word)?;
                if may_see(&access.visibility(), &viewer) {
                    entries.push(MenuEntry { id, address });
                }
            }
            Ok(entries)
        })
        .await
    }

    /// The address of a website this viewer may open, for a Home choice that
    /// opens it. Unlike [`Sites::menu`] it doesn't mind a site left out of
    /// the menu, but it still needs a live version and the one access check.
    /// `None` for a site that isn't there or isn't for them.
    pub async fn open_address(
        &self,
        viewer: &Viewer,
        site: SiteId,
    ) -> Result<Option<String>, AuthError> {
        let viewer = viewer.clone();
        self.read(move |db| {
            let found: Option<(String, String)> = db
                .prepare(
                    "SELECT address, visibility FROM sites
                     WHERE id = ?1 AND live_version IS NOT NULL",
                )?
                .query_row([site.get()], |row| Ok((row.get(0)?, row.get(1)?)))
                .optional()?;
            let Some((address, word)) = found else {
                return Ok(None);
            };
            let access = read_access(db, site, &word)?;
            Ok(may_see(&access.visibility(), &viewer).then_some(address))
        })
        .await
    }

    /// Changes who may open a site, and logs before and after. Returns false
    /// if the site is gone. Group numbers that aren't a group are skipped.
    pub async fn set_access(
        &self,
        who: &AdminSession,
        site: SiteId,
        access: SiteAccess,
        from: IpAddr,
        now: i64,
    ) -> Result<bool, AuthError> {
        let hub = self.hub;
        let who = who.clone();
        self.run(move |db| {
            let found: Option<(String, String)> = db
                .prepare(
                    "SELECT address, visibility FROM sites WHERE id = ?1 AND hub_site_id = ?2",
                )?
                .query_row((site.get(), hub), |row| Ok((row.get(0)?, row.get(1)?)))
                .optional()?;
            let Some((address, old_word)) = found else {
                return Ok(false);
            };
            let before = describe(db, &read_access(db, site, &old_word)?)?;
            let min_rank = access.min_rank_word();
            db.prepare("UPDATE sites SET visibility = ?1, min_rank = ?2 WHERE id = ?3")?
                .execute((access.word(), min_rank, site.get()))?;
            db.prepare("DELETE FROM site_groups WHERE site_id = ?1")?
                .execute([site.get()])?;
            if let SiteAccess::Groups(groups) = &access {
                for group in groups {
                    db.prepare(
                        "INSERT OR IGNORE INTO site_groups (site_id, group_id)
                         SELECT ?1, id FROM groups WHERE id = ?2",
                    )?
                    .execute((site.get(), group.get()))?;
                }
            }
            let after = describe(db, &read_access(db, site, access.word())?)?;
            if before != after {
                // Anyone who may no longer open it loses their pass now, not
                // when it would have run out.
                db.prepare("DELETE FROM site_passes WHERE site_id = ?1")?
                    .execute([site.get()])?;
                let change = Some((before.as_str(), after.as_str()));
                record_admin_change(
                    db,
                    now,
                    &who,
                    Event::SiteAccessChanged,
                    &address,
                    change,
                    from,
                )?;
            }
            Ok(true)
        })
        .await
    }

    /// Moves a site one place up or down the menu. At either end nothing
    /// changes. Returns false if the site is gone.
    pub async fn move_in_menu(
        &self,
        who: &AdminSession,
        site: SiteId,
        direction: Direction,
        from: IpAddr,
        now: i64,
    ) -> Result<bool, AuthError> {
        let hub = self.hub;
        let who = who.clone();
        self.run(move |db| {
            let order = db
                .prepare(
                    "SELECT id, address FROM sites WHERE hub_site_id = ?1 ORDER BY position, id",
                )?
                .query_map([hub], |row| {
                    Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let Some(index) = order.iter().position(|(id, _)| *id == site.get()) else {
                return Ok(false);
            };
            let other = match direction {
                Direction::Up => index.checked_sub(1),
                Direction::Down => index.checked_add(1).filter(|next| *next < order.len()),
            };
            let Some(other) = other else {
                return Ok(true);
            };
            let mut ids: Vec<i64> = order.iter().map(|(id, _)| *id).collect();
            ids.swap(index, other);
            // Renumber the whole menu, so positions never tie.
            for (position, id) in ids.iter().enumerate() {
                db.prepare("UPDATE sites SET position = ?1 WHERE id = ?2")?
                    .execute((i64::try_from(position).unwrap_or(i64::MAX), id))?;
            }
            let address = order
                .get(index)
                .map(|(_, address)| address.as_str())
                .unwrap_or("");
            let moved = match direction {
                Direction::Up => "moved up",
                Direction::Down => "moved down",
            };
            record_admin_change(
                db,
                now,
                &who,
                Event::SiteMenuChanged,
                address,
                Some(("", moved)),
                from,
            )?;
            Ok(true)
        })
        .await
    }

    /// Leaves a site out of the menu, or puts it back. Who may open it is
    /// unchanged. Returns false if the site is gone.
    pub async fn set_hidden(
        &self,
        who: &AdminSession,
        site: SiteId,
        hidden: bool,
        from: IpAddr,
        now: i64,
    ) -> Result<bool, AuthError> {
        let hub = self.hub;
        let who = who.clone();
        self.run(move |db| {
            let found: Option<(String, bool)> = db
                .prepare("SELECT address, hidden FROM sites WHERE id = ?1 AND hub_site_id = ?2")?
                .query_row((site.get(), hub), |row| Ok((row.get(0)?, row.get(1)?)))
                .optional()?;
            let Some((address, was_hidden)) = found else {
                return Ok(false);
            };
            if was_hidden != hidden {
                db.prepare("UPDATE sites SET hidden = ?1 WHERE id = ?2")?
                    .execute((hidden, site.get()))?;
                let (before, after) = if hidden {
                    ("in the menu", "hidden from the menu")
                } else {
                    ("hidden from the menu", "in the menu")
                };
                record_admin_change(
                    db,
                    now,
                    &who,
                    Event::SiteMenuChanged,
                    &address,
                    Some((before, after)),
                    from,
                )?;
            }
            Ok(true)
        })
        .await
    }

    /// May this visitor open this site? (Bottleship's side of the handshake.)
    pub async fn may_open(
        &self,
        site: SiteId,
        viewer: &Viewer,
    ) -> Result<Option<String>, AuthError> {
        let viewer = viewer.clone();
        self.read(move |db| {
            let found: Option<(String, String)> = db
                .prepare("SELECT address, visibility FROM sites WHERE id = ?1")?
                .query_row([site.get()], |row| Ok((row.get(0)?, row.get(1)?)))
                .optional()?;
            let Some((address, word)) = found else {
                return Ok(None);
            };
            let access = read_access(db, site, &word)?;
            Ok(may_see(&access.visibility(), &viewer).then_some(address))
        })
        .await
    }

    /// A one-time ticket into `site` for the Bottleship login with this
    /// fingerprint. The caller has already checked [`Sites::may_open`].
    pub async fn issue_ticket(
        &self,
        site: SiteId,
        session_hash: Vec<u8>,
        return_path: String,
        bound_to: Vec<u8>,
        now: i64,
    ) -> Result<String, AuthError> {
        let ticket = new_token()?;
        let ticket_hash = fingerprint(&ticket);
        let return_path = safe_return_path(&return_path);
        self.run(move |db| {
            db.prepare("DELETE FROM site_passes WHERE expires_at <= ?1")?
                .execute([now])?;
            db.prepare(
                "INSERT INTO site_passes (token_hash, kind, site_id, session_hash, return_path, expires_at, bound_to)
                 VALUES (?1, 'ticket', ?2, ?3, ?4, ?5, ?6)",
            )?
            .execute((&ticket_hash, site.get(), &session_hash, &return_path, now + TICKET_SECONDS, &bound_to))?;
            Ok(())
        })
        .await?;
        Ok(ticket)
    }

    /// Swaps a ticket for a pass, at the site. A ticket works once, for one
    /// minute, for the site it was made for, in the browser that asked; one
    /// that comes back cancels the pass it gave (see [`redeem_ticket_in`]).
    pub async fn redeem_ticket(
        &self,
        site: SiteId,
        ticket: &str,
        browser: Option<String>,
        now: i64,
    ) -> Result<Option<Pass>, AuthError> {
        let ticket_hash = fingerprint(ticket);
        let pass = new_token()?;
        let pass_hash = fingerprint(&pass);
        let redeemed = self
            .run(move |db| {
                redeem_ticket_in(
                    db,
                    TicketTable::Sites,
                    site.get(),
                    &ticket_hash,
                    browser.as_deref(),
                    &pass_hash,
                    now,
                )
            })
            .await?;
        Ok(match redeemed {
            Redeemed::Pass { return_path } => Some(Pass {
                token: pass,
                return_path,
            }),
            Redeemed::Refused => None,
            Redeemed::UsedTwice => {
                log_used_twice("a private website");
                None
            }
        })
    }

    /// The fingerprint of the Bottleship login behind a pass cookie for `site`, if
    /// the pass is good. The caller checks that login is still live.
    pub async fn pass_login(
        &self,
        site: SiteId,
        pass: &str,
        now: i64,
    ) -> Result<Option<Vec<u8>>, AuthError> {
        let pass_hash = fingerprint(pass);
        self.run(move |db| {
            db.prepare(
                "SELECT session_hash FROM site_passes
                 WHERE token_hash = ?1 AND kind = 'pass' AND site_id = ?2 AND expires_at > ?3",
            )?
            .query_row((&pass_hash, site.get(), now), |row| row.get(0))
            .optional()
        })
        .await
    }
}

/// Reads a site's access rule from its stored word and its groups. An
/// unknown word is read as the narrowest rule, admins only.
pub(super) fn read_access(
    db: &Connection,
    site: SiteId,
    word: &str,
) -> rusqlite::Result<SiteAccess> {
    Ok(match word {
        "everyone" => SiteAccess::Everyone,
        "signed_in" => {
            let min_rank: String = db
                .prepare("SELECT min_rank FROM sites WHERE id = ?1")?
                .query_row([site.get()], |row| row.get(0))?;
            match min_rank.as_str() {
                "super_user" => SiteAccess::RankAndAbove(Rank::SuperUser),
                "power_user" => SiteAccess::RankAndAbove(Rank::PowerUser),
                _ => SiteAccess::SignedIn,
            }
        }
        "groups" => SiteAccess::Groups(
            db.prepare("SELECT group_id FROM site_groups WHERE site_id = ?1 ORDER BY group_id")?
                .query_map([site.get()], |row| row.get(0).map(GroupId::new))?
                .collect::<rusqlite::Result<Vec<_>>>()?,
        ),
        _ => SiteAccess::Admins,
    })
}

/// A short phrase for the activity log, naming the groups.
fn describe(db: &Connection, access: &SiteAccess) -> rusqlite::Result<String> {
    Ok(match access {
        SiteAccess::Everyone => "everyone".to_string(),
        SiteAccess::SignedIn => "signed-in people".to_string(),
        SiteAccess::RankAndAbove(rank) => format!("{}s and above", rank.name()),
        SiteAccess::Admins => "admins only".to_string(),
        SiteAccess::Groups(groups) => {
            let mut names = Vec::new();
            for group in groups {
                let name: Option<String> = db
                    .prepare("SELECT name FROM groups WHERE id = ?1")?
                    .query_row([group.get()], |row| row.get(0))
                    .optional()?;
                names.extend(name);
            }
            names.sort();
            if names.is_empty() {
                "no group (admins only)".to_string()
            } else {
                format!("groups: {}", names.join(", "))
            }
        }
    })
}

/// A place on the site to come back to: a path on the same site, never a
/// whole other address (`//elsewhere.example` or `/\elsewhere` would send
/// the browser away). Anything doubtful becomes the front page.
pub fn safe_return_path(path: &str) -> String {
    let fine = path.starts_with('/')
        && !path.starts_with("//")
        && !path.starts_with("/\\")
        && path.len() <= MAX_RETURN_PATH
        && !path.chars().any(char::is_control);
    if fine {
        path.to_string()
    } else {
        "/".to_string()
    }
}

pub(crate) fn new_token() -> Result<String, AuthError> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| AuthError::Random)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub(crate) fn fingerprint(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_return_path_never_leaves_the_site() {
        assert_eq!(safe_return_path("/about/?x=1"), "/about/?x=1");
        for bad in [
            "//evil.example/",
            "/\\evil.example",
            "https://evil.example/",
            "",
            "about",
            "/a\nb",
        ] {
            assert_eq!(safe_return_path(bad), "/", "{bad:?}");
        }
    }

    #[test]
    fn admins_only_and_an_emptied_group_rule_both_fail_closed() {
        for access in [SiteAccess::Admins, SiteAccess::Groups(Vec::new())] {
            let rule = access.visibility();
            assert!(!may_see(&rule, &Viewer::Anonymous));
            assert!(!may_see(
                &rule,
                &Viewer::Member {
                    rank: Rank::SuperUser,
                    groups: vec![GroupId::new(1)]
                }
            ));
            assert!(may_see(&rule, &Viewer::Admin));
        }
        assert!(SiteAccess::Everyone.is_public());
        assert!(!SiteAccess::SignedIn.is_public());
    }
}

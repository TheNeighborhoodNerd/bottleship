//! Outside sites an admin allowed (#464, 2026-12-03): one domain at a
//! time, for one page or one subdomain, never all of `https:`.
//! The content rule of each lists only those (see [`content_policy`]);
//! anything else from another site is blocked by the browser.
//!
//! Also the one-time upgrade: subdomains and the own Home could load
//! anything from an `https:` address before, so when Bottleship first starts
//! with this rule (after moving each own Home over as a page, see
//! `super::home`), each subdomain and page is allowed the sites its live
//! upload already uses, and the admins are told.

use std::net::IpAddr;

use rusqlite::{Connection, OptionalExtension};

use super::outside::{self, OutsideSite};
use super::{SiteId, Sites, username};
use crate::auth::{AdminSession, AuthError, Event, record_admin_change};
use crate::hub_site::HubSiteId;

/// Where outside sites are allowed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Page(i64),
    Site(SiteId),
}

impl Place {
    /// As a form sends it: `page:3` or `site:5`.
    pub fn word(self) -> String {
        match self {
            Self::Page(id) => format!("page:{id}"),
            Self::Site(id) => format!("site:{}", id.get()),
        }
    }

    pub fn from_word(word: &str) -> Option<Self> {
        let (kind, id) = word.split_once(':')?;
        let id: i64 = id.parse().ok().filter(|id| *id > 0)?;
        match kind {
            "page" => Some(Self::Page(id)),
            "site" => Some(Self::Site(SiteId::new(id))),
            _ => None,
        }
    }
}

/// The most outside sites one place may allow.
pub const MAX_ALLOWED: usize = 50;

/// Whether `host` is a plain site name that may go in a content rule:
/// letters, digits, hyphens and dots, at least one dot, no empty part.
/// Nothing else ever reaches a rule (no `*`, no spaces, no `;`).
pub fn is_plain_host(host: &str) -> bool {
    host.len() <= 253
        && host.contains('.')
        && host.split('.').all(|part| {
            !part.is_empty()
                && part.len() <= 63
                && !part.starts_with('-')
                && !part.ends_with('-')
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        })
}

/// The content rule for uploaded HTML that may load its own files and the
/// `allowed` sites (over `https` only). `sandbox` comes first when given
/// (a page, on Bottleship's own address); `frame_ancestors`
/// says who may frame it.
pub fn content_policy(sandbox: Option<&str>, allowed: &[String], frame_ancestors: &str) -> String {
    let mut outside = String::new();
    for host in allowed.iter().filter(|host| is_plain_host(host)) {
        outside.push_str(" https://");
        outside.push_str(host);
    }
    let mut policy = String::new();
    if let Some(sandbox) = sandbox {
        policy.push_str("sandbox ");
        policy.push_str(sandbox);
        policy.push_str("; ");
    }
    policy.push_str(&format!(
        "default-src 'self' data: blob:{outside}; \
         script-src 'self' 'unsafe-inline' 'unsafe-eval' blob:{outside}; \
         style-src 'self' 'unsafe-inline'{outside}; \
         object-src 'none'; \
         base-uri 'self'; \
         form-action 'self' https:; \
         frame-ancestors {frame_ancestors}"
    ));
    policy
}

/// What allowing changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Allowed {
    Done,
    /// Not a plain site name.
    BadName,
    /// [`MAX_ALLOWED`] already.
    TooMany,
    /// The page or subdomain is gone, or belongs to another site.
    Gone,
}

impl Sites {
    /// Whether `place` belongs to the site being edited.
    fn owns(db: &Connection, hub: HubSiteId, place: Place) -> rusqlite::Result<bool> {
        match place {
            Place::Page(id) => db
                .prepare("SELECT EXISTS (SELECT 1 FROM pages WHERE id = ?1 AND hub_site_id = ?2)")?
                .query_row((id, hub), |row| row.get(0)),
            Place::Site(id) => db
                .prepare("SELECT EXISTS (SELECT 1 FROM sites WHERE id = ?1 AND hub_site_id = ?2)")?
                .query_row((id.get(), hub), |row| row.get(0)),
        }
    }

    /// The outside sites allowed for `place`, by name.
    pub async fn allowed(&self, place: Place) -> Result<Vec<String>, AuthError> {
        self.read(move |db| allowed_in(db, place)).await
    }

    /// Every outside site allowed anywhere on the site being edited (its
    /// pages and subdomains), by name: what its Privacy page lists.
    pub async fn allowed_everywhere(&self) -> Result<Vec<String>, AuthError> {
        let hub = self.hub;
        self.read(move |db| {
            db.prepare(
                "SELECT DISTINCT a.host FROM outside_allowed a
                 LEFT JOIN pages p ON p.id = a.page_id
                 LEFT JOIN sites s ON s.id = a.site_id
                 WHERE p.hub_site_id = ?1 OR s.hub_site_id = ?1
                 ORDER BY a.host",
            )?
            .query_map([hub], |row| row.get(0))?
            .collect()
        })
        .await
    }

    /// The outside sites allowed for the page whose live files are served
    /// under `secret` (empty when there is none).
    pub async fn allowed_for_secret(&self, secret: String) -> Result<Vec<String>, AuthError> {
        self.read(move |db| {
            db.prepare(
                "SELECT a.host FROM page_versions v
                 JOIN page_live l ON l.version_id = v.id
                 JOIN outside_allowed a ON a.page_id = v.page_id
                 WHERE v.secret = ?1 ORDER BY a.host",
            )?
            .query_map([&secret], |row| row.get(0))?
            .collect()
        })
        .await
    }

    /// Allows `host` for `place`.
    pub async fn allow_outside(
        &self,
        who: &AdminSession,
        place: Place,
        host: String,
        from: IpAddr,
        now: i64,
    ) -> Result<Allowed, AuthError> {
        let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
        if !is_plain_host(&host) {
            return Ok(Allowed::BadName);
        }
        let hub = self.hub;
        let who = who.clone();
        self.run(move |db| {
            if !Self::owns(db, hub, place)? {
                return Ok(Allowed::Gone);
            }
            let already = allowed_in(db, place)?;
            if already.contains(&host) {
                return Ok(Allowed::Done);
            }
            if already.len() >= MAX_ALLOWED {
                return Ok(Allowed::TooMany);
            }
            let by = username(db, who.account_id().get())?;
            insert(db, place, &host, by.as_deref(), now)?;
            let subject = format!("{host} for {}", place_name(db, hub, place)?);
            record_admin_change(db, now, &who, Event::OutsideAllowed, &subject, None, from)?;
            Ok(Allowed::Done)
        })
        .await
    }

    /// Stops allowing `host` for `place`. False if it wasn't allowed.
    pub async fn stop_allowing_outside(
        &self,
        who: &AdminSession,
        place: Place,
        host: String,
        from: IpAddr,
        now: i64,
    ) -> Result<bool, AuthError> {
        let hub = self.hub;
        let who = who.clone();
        self.run(move |db| {
            if !Self::owns(db, hub, place)? {
                return Ok(false);
            }
            let (column, owner) = owner_of(place);
            let removed = db
                .prepare(&format!(
                    "DELETE FROM outside_allowed WHERE {column} = ?1 AND host = ?2"
                ))?
                .execute((owner, &host))?;
            if removed > 0 {
                let subject = format!("{host} for {}", place_name(db, hub, place)?);
                record_admin_change(db, now, &who, Event::OutsideStopped, &subject, None, from)?;
            }
            Ok(removed > 0)
        })
        .await
    }

    /// The outside sites the live upload of `place` asks for (#464), allowed
    /// or not. Empty when it has none, or nothing is uploaded.
    pub async fn outside_of(&self, place: Place) -> Result<Vec<OutsideSite>, AuthError> {
        let hub = self.hub;
        let files = self
            .read(move |db| {
                let sql = match place {
                    Place::Page(_) => {
                        "SELECT f.path, f.hash, b.size, b.data FROM page_live l
                         JOIN page_files f ON f.version_id = l.version_id
                         JOIN site_blobs b ON b.hash = f.hash
                         JOIN pages p ON p.id = l.page_id
                         WHERE l.page_id = ?1 AND p.hub_site_id = ?2"
                    }
                    Place::Site(_) => {
                        "SELECT f.path, f.hash, b.size, b.data FROM sites s
                         JOIN site_files f ON f.version_id = s.live_version
                         JOIN site_blobs b ON b.hash = f.hash
                         WHERE s.id = ?1 AND s.hub_site_id = ?2"
                    }
                };
                let id = match place {
                    Place::Page(id) => id,
                    Place::Site(id) => id.get(),
                };
                live_files(db, sql, id, hub)
            })
            .await?;
        self.read_outside(files).await
    }

    /// Reads stored files for outside sites (on a helper thread: they may
    /// be on disk).
    async fn read_outside(&self, files: Vec<LiveFile>) -> Result<Vec<OutsideSite>, AuthError> {
        let store = self.store.clone();
        tokio::task::spawn_blocking(move || {
            let mut read = Vec::new();
            for (path, hash, size, data) in files {
                if !outside::is_read(&path)
                    || u64::try_from(size).unwrap_or(u64::MAX) > outside::MAX_READ_BYTES
                {
                    continue;
                }
                let bytes = match data {
                    Some(data) => data,
                    None => match std::fs::read(store.path_of(&hash)) {
                        Ok(bytes) => bytes,
                        // A missing file (a backup without subdomain
                        // files): nothing to read, so nothing listed.
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                        Err(error) => return Err(AuthError::Files(error)),
                    },
                };
                read.push((path, bytes));
            }
            Ok(outside::sites_in(
                read.iter()
                    .map(|(path, bytes)| (path.as_str(), bytes.as_slice())),
            ))
        })
        .await
        .map_err(|_| AuthError::Interrupted)?
    }

    /// The one-time upgrade (see the module's notes). Returns how many
    /// subdomains and pages were allowed sites; 0 when already done.
    pub async fn allow_what_uploads_use(&self, now: i64) -> Result<usize, AuthError> {
        let places = self
            .read(|db| {
                let done: Option<i64> = db
                    .prepare("SELECT done_at FROM outside_upgrade WHERE id = 1")?
                    .query_row([], |row| row.get(0))
                    .optional()?
                    .flatten();
                if done.is_some() {
                    return Ok(None);
                }
                let mut places: Vec<(HubSiteId, Place, String)> = db
                    .prepare(
                        "SELECT hub_site_id, id, address FROM sites
                         WHERE live_version IS NOT NULL ORDER BY id",
                    )?
                    .query_map([], |row| {
                        Ok((
                            row.get::<_, HubSiteId>(0)?,
                            Place::Site(SiteId::new(row.get(1)?)),
                            row.get(2)?,
                        ))
                    })?
                    .collect::<rusqlite::Result<_>>()?;
                // Pages: the own Home, moved over just before (see
                // `super::home`), is one now.
                let pages: Vec<(HubSiteId, i64, String)> = db
                    .prepare(
                        "SELECT p.hub_site_id, p.id, p.title FROM page_live l
                         JOIN pages p ON p.id = l.page_id
                         WHERE l.version_id IS NOT NULL ORDER BY p.id",
                    )?
                    .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
                    .collect::<rusqlite::Result<_>>()?;
                for (hub, id, title) in pages {
                    places.push((hub, Place::Page(id), format!("the page {title}")));
                }
                Ok(Some(places))
            })
            .await?;
        let Some(places) = places else {
            return Ok(0);
        };
        let mut found = Vec::new();
        for (hub, place, name) in places {
            let sites = self.clone().in_hub_site(hub).outside_of(place).await?;
            let hosts: Vec<String> = sites
                .into_iter()
                .map(|site| site.host)
                .filter(|host| is_plain_host(host))
                .take(MAX_ALLOWED)
                .collect();
            if !hosts.is_empty() {
                found.push((hub, place, name, hosts));
            }
        }
        let count = found.len();
        self.run(move |db| {
            let done: Option<i64> = db
                .prepare("SELECT done_at FROM outside_upgrade WHERE id = 1")?
                .query_row([], |row| row.get(0))
                .optional()?
                .flatten();
            if done.is_some() {
                return Ok(());
            }
            let mut lines = Vec::new();
            for (_, place, name, hosts) in &found {
                for host in hosts {
                    let (column, owner) = owner_of(*place);
                    let exists: bool = db
                        .prepare(&format!(
                            "SELECT EXISTS (SELECT 1 FROM outside_allowed
                                            WHERE {column} = ?1 AND host = ?2)"
                        ))?
                        .query_row((owner, host), |row| row.get(0))?;
                    if !exists {
                        insert(db, *place, host, None, now)?;
                    }
                }
                lines.push(format!("{name}: {}", hosts.join(", ")));
            }
            db.prepare("UPDATE outside_upgrade SET done_at = ?1 WHERE id = 1")?
                .execute([now])?;
            if !lines.is_empty() {
                let admins: Vec<i64> = db
                    .prepare("SELECT id FROM accounts WHERE role = 'admin'")?
                    .query_map([], |row| row.get(0))?
                    .collect::<rusqlite::Result<_>>()?;
                let body = format!(
                    "Subdomains and pages (your own Home is one now) load files from other sites only when you allow that site, one at a time, so visitors aren't tracked by companies they never chose. So that nothing breaks, Bottleship allowed the sites these already used. You can stop allowing any of them on their settings, or use Keep it local to store the files in Bottleship instead.\n\n{}",
                    lines.join("\n")
                );
                for admin in admins {
                    crate::notifications::add(
                        db,
                        admin,
                        "outside_upgrade",
                        "Outside files are now blocked unless you allow them",
                        &body,
                        now,
                    )?;
                }
            }
            Ok(())
        })
        .await?;
        Ok(count)
    }
}

/// A live file: path, fingerprint, size, and its contents if kept in the
/// database.
pub(super) type LiveFile = (String, Vec<u8>, i64, Option<Vec<u8>>);

fn live_files(
    db: &Connection,
    sql: &str,
    id: i64,
    hub: HubSiteId,
) -> rusqlite::Result<Vec<LiveFile>> {
    db.prepare(sql)?
        .query_map((id, hub), |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect()
}

/// The column of `outside_allowed` that names `place`'s owner, and its id.
fn owner_of(place: Place) -> (&'static str, i64) {
    match place {
        Place::Page(id) => ("page_id", id),
        Place::Site(id) => ("site_id", id.get()),
    }
}

fn allowed_in(db: &Connection, place: Place) -> rusqlite::Result<Vec<String>> {
    let (column, owner) = owner_of(place);
    db.prepare(&format!(
        "SELECT host FROM outside_allowed WHERE {column} = ?1 ORDER BY host"
    ))?
    .query_map([owner], |row| row.get(0))?
    .collect()
}

fn insert(
    db: &Connection,
    place: Place,
    host: &str,
    by: Option<&str>,
    now: i64,
) -> rusqlite::Result<()> {
    let (column, owner) = owner_of(place);
    db.prepare(&format!(
        "INSERT INTO outside_allowed ({column}, host, allowed_at, allowed_by)
         VALUES (?1, ?2, ?3, ?4)"
    ))?
    .execute((owner, host, now, by))?;
    Ok(())
}

/// How the activity log names `place`.
fn place_name(db: &Connection, hub: HubSiteId, place: Place) -> rusqlite::Result<String> {
    Ok(match place {
        Place::Page(id) => db
            .prepare("SELECT title FROM pages WHERE id = ?1 AND hub_site_id = ?2")?
            .query_row((id, hub), |row| row.get::<_, String>(0))
            .optional()?
            .map_or_else(|| format!("page {id}"), |title| format!("the page {title}")),
        Place::Site(id) => db
            .prepare("SELECT address FROM sites WHERE id = ?1 AND hub_site_id = ?2")?
            .query_row((id.get(), hub), |row| row.get::<_, String>(0))
            .optional()?
            .unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_site_names_reach_a_content_rule() {
        for good in ["cdn.example.net", "a-b.example.com", "x1.example.org"] {
            assert!(is_plain_host(good), "{good}");
        }
        for bad in [
            "",
            "example",
            "*.example.com",
            "example.com;script-src *",
            "example.com https:",
            "Example.com",
            "-a.example.com",
            "a..example.com",
            "https://example.com",
            "example.com:443",
        ] {
            assert!(!is_plain_host(bad), "{bad}");
        }
        let policy = content_policy(
            Some("allow-scripts"),
            &["cdn.example.net".into(), "bad name;".into()],
            "'self'",
        );
        assert!(
            policy.starts_with("sandbox allow-scripts; default-src"),
            "{policy}"
        );
        assert!(
            policy.contains(
                "script-src 'self' 'unsafe-inline' 'unsafe-eval' blob: https://cdn.example.net;"
            ),
            "{policy}"
        );
        assert!(!policy.contains("bad name"), "{policy}");
        // Without anything allowed: its own files only.
        let alone = content_policy(None, &[], "'self'");
        assert!(
            !alone
                .replace("form-action 'self' https:", "")
                .contains("https:"),
            "{alone}"
        );
        assert!(!alone.contains('*'));
    }

    #[test]
    fn places_are_read_back_from_their_words() {
        for place in [Place::Page(3), Place::Site(SiteId::new(5))] {
            assert_eq!(Place::from_word(&place.word()), Some(place));
        }
        for bad in [
            "", "home", "page:", "page:-1", "page:0", "site:x", "other:3", "homes",
        ] {
            assert_eq!(Place::from_word(bad), None, "{bad}");
        }
    }
}

/// What "Keep it local" did (#464).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeptLocal {
    /// A new version is live with the copies.
    Kept(super::keep_local::Report),
    /// Nothing blocked that could be kept.
    NothingToKeep,
    /// Nothing could be downloaded; nothing changed.
    NoneDownloaded(super::keep_local::Report),
    /// The new version was turned down (too big for the disk, say).
    Refused(super::UploadRefused),
    /// The page or subdomain is gone, or belongs to another site.
    Gone,
}

/// The largest live upload "Keep it local" reads whole into memory.
const MAX_KEEP_LOCAL_UPLOAD: u64 = 64 * 1024 * 1024;

impl Sites {
    /// Every file of `place`'s live upload, with its contents. `None` when
    /// nothing is live or it is too big to work on in memory.
    async fn live_upload(&self, place: Place) -> Result<Option<Vec<(String, Vec<u8>)>>, AuthError> {
        let hub = self.hub;
        let files = self
            .read(move |db| {
                let sql = match place {
                    Place::Page(_) => {
                        "SELECT f.path, f.hash, b.size, b.data FROM page_live l
                         JOIN page_files f ON f.version_id = l.version_id
                         JOIN site_blobs b ON b.hash = f.hash
                         JOIN pages p ON p.id = l.page_id
                         WHERE l.page_id = ?1 AND p.hub_site_id = ?2"
                    }
                    Place::Site(_) => {
                        "SELECT f.path, f.hash, b.size, b.data FROM sites s
                         JOIN site_files f ON f.version_id = s.live_version
                         JOIN site_blobs b ON b.hash = f.hash
                         WHERE s.id = ?1 AND s.hub_site_id = ?2"
                    }
                };
                let id = match place {
                    Place::Page(id) => id,
                    Place::Site(id) => id.get(),
                };
                live_files(db, sql, id, hub)
            })
            .await?;
        self.contents_of(files).await
    }

    /// The contents of `files` (from the store or the database). `None`
    /// when there are none or they are too big to work on in memory.
    pub(super) async fn contents_of(
        &self,
        files: Vec<LiveFile>,
    ) -> Result<Option<Vec<(String, Vec<u8>)>>, AuthError> {
        let total: u64 = files
            .iter()
            .map(|(_, _, size, _)| u64::try_from(*size).unwrap_or(u64::MAX))
            .fold(0, u64::saturating_add);
        if files.is_empty() || total > MAX_KEEP_LOCAL_UPLOAD {
            return Ok(None);
        }
        let store = self.store.clone();
        tokio::task::spawn_blocking(move || {
            let mut read = Vec::with_capacity(files.len());
            for (path, hash, _, data) in files {
                let bytes = match data {
                    Some(data) => data,
                    None => std::fs::read(store.path_of(&hash)).map_err(AuthError::Files)?,
                };
                read.push((path, bytes));
            }
            Ok(Some(read))
        })
        .await
        .map_err(|_| AuthError::Interrupted)?
    }

    /// "Keep it local" for `place`: downloads what its live upload asks
    /// for from sites that aren't allowed (with `get`), and stores the
    /// result as its next version. `title` names a page in the activity
    /// log.
    pub async fn keep_local<F>(
        &self,
        who: &AdminSession,
        place: Place,
        title: String,
        get: F,
        from: IpAddr,
        now: i64,
    ) -> Result<KeptLocal, AuthError>
    where
        F: Fn(url::Url) -> super::keep_local::Download<'static>,
    {
        let owned = {
            let hub = self.hub;
            self.read(move |db| Self::owns(db, hub, place)).await?
        };
        if !owned {
            return Ok(KeptLocal::Gone);
        }
        let Some(files) = self.live_upload(place).await? else {
            return Ok(KeptLocal::NothingToKeep);
        };
        let allowed = self.allowed(place).await?;
        let Some((files, report)) = super::keep_local::keep_local(files, &allowed, get).await
        else {
            return Ok(KeptLocal::NothingToKeep);
        };
        if report.kept == 0 {
            return Ok(KeptLocal::NoneDownloaded(report));
        }
        let store = self.store.clone();
        let incoming = tokio::task::spawn_blocking(move || {
            let bytes = super::keep_local::zipped(&files)?;
            let mut incoming = store.upload_file()?;
            std::io::Write::write_all(&mut incoming, &bytes)?;
            Ok::<_, std::io::Error>(incoming)
        })
        .await
        .map_err(|_| AuthError::Interrupted)?
        .map_err(AuthError::Files)?;
        let upload = super::Upload {
            file_name: "kept-local.zip".to_string(),
            file: incoming,
            folder: String::new(),
        };
        let refused = match place {
            Place::Page(id) => {
                match self
                    .upload_page_html(who, id, title, upload, from, now)
                    .await?
                {
                    super::pages::PageUploadOutcome::Uploaded(_) => None,
                    super::pages::PageUploadOutcome::PageGone => return Ok(KeptLocal::Gone),
                    super::pages::PageUploadOutcome::Refused(refused) => Some(refused),
                }
            }
            Place::Site(id) => match self.upload(who, id, upload, from, now).await? {
                super::UploadOutcome::Uploaded(_) => None,
                super::UploadOutcome::SiteGone => return Ok(KeptLocal::Gone),
                super::UploadOutcome::Refused(refused) => Some(refused),
            },
        };
        Ok(match refused {
            Some(refused) => KeptLocal::Refused(refused),
            None => KeptLocal::Kept(report),
        })
    }
}

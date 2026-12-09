//! Hosted sites (roadmap step 7: f24 hosting, f26 uploads, f27 undo).
//!
//! An admin uploads a zipped site (or one HTML file) and gives it its own
//! address, such as `blog.example.com`. Bottleship keeps every file in its
//! database and serves the site itself to anyone who asks for that address.
//! Each upload is kept as a numbered version; the newest few are kept, and
//! going back to one is a single button.
//!
//! Names (#463): on screen and in the guides, what this module hosts is a
//! **Subdomain** (uploaded HTML on its own address); a **Site** is everything
//! at one domain (`hub_site`), and a **Page** is read at the site's address.
//! Inside the code the old names stay: `sites`, `SiteId`, `site:` places and
//! "website" in routes and `Text` names all mean a subdomain upload.
//!
//! Sites never share Bottleship's own address, and never live in a folder under
//! it (`example.com/blog`): a site's pages may run scripts, and a separate
//! address means the browser keeps those scripts away from Bottleship's login.

pub mod ai_help;
pub mod allowed;
pub mod home;
pub mod keep_local;
pub mod outside;
pub mod pages;
pub mod store;
pub mod trackers;
pub mod visitors;
pub mod zip;

use std::collections::HashSet;
use std::net::IpAddr;

use rusqlite::{Connection, OptionalExtension};

use crate::auth::{AdminSession, AuthError, Event, record_admin_change};
use crate::db::Db;
use crate::hub_site::HubSiteId;
use store::{FileStore, Incoming};
use visitors::{SiteAccess, read_access};
use zip::{UnpackFailed, ZipRefused};

/// The most entries (files and folders) a zipped site may hold. Not a size
/// limit (the owner dropped those, 2026-11-13): a guard against a zip whose table
/// of contents claims millions of entries.
pub const MAX_SITE_ENTRIES: usize = 200_000;

/// Only one upload or deletion changes the stored files at a time, so a
/// file one upload is about to use is never deleted by another as unused.
static STORE_CHANGES: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Holds website files still: no upload or deletion changes them until the
/// guard is dropped. A backup holds it while it copies the database and
/// notes which files that copy uses.
pub(crate) async fn hold_files_still() -> tokio::sync::MutexGuard<'static, ()> {
    STORE_CHANGES.lock().await
}
/// How many versions of each site are kept, newest first. The live version
/// is always kept too, even if it is older.
pub const KEEP_VERSIONS: i64 = 5;
/// Longest address, in characters (the most the internet's name system allows).
pub const MAX_ADDRESS_CHARS: usize = 253;

/// The page every site must have at its top.
pub const FRONT_PAGE: &str = "index.html";

/// The number that identifies a site. Knowing it proves nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SiteId(i64);

impl SiteId {
    pub fn new(id: i64) -> Self {
        Self(id)
    }

    pub fn get(self) -> i64 {
        self.0
    }
}

/// The number that identifies one upload of a site.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct VersionId(i64);

impl VersionId {
    pub fn new(id: i64) -> Self {
        Self(id)
    }

    pub fn get(self) -> i64 {
        self.0
    }
}

/// One upload of a site, as the admin pages list it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionInfo {
    pub id: VersionId,
    /// 1, 2, 3... per site.
    pub number: i64,
    pub uploaded_at: i64,
    pub uploaded_by: Option<String>,
    pub file_name: String,
    pub file_count: i64,
    pub total_bytes: i64,
}

/// A site, as the admin pages list it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteInfo {
    pub id: SiteId,
    pub address: String,
    pub live: Option<VersionId>,
    /// Newest first.
    pub versions: Vec<VersionInfo>,
    /// Who may open it.
    pub access: SiteAccess,
    /// Left out of the menu.
    pub hidden: bool,
    /// Its address is one of Bottleship's own names (#466), so Bottleship
    /// answers there and this is never shown.
    pub bottleships_own: bool,
}

impl SiteInfo {
    pub fn live_version(&self) -> Option<&VersionInfo> {
        self.versions
            .iter()
            .find(|version| Some(version.id) == self.live)
    }
}

/// Who is uploading a new version of a site.
#[derive(Debug, Clone)]
pub enum Uploader {
    Admin(AdminSession),
    /// A script with an admin token, or Bottleship fetching from Git. Logged
    /// under the admin who made the token or set up Git, with `label` (like
    /// "token: CI" or "Git: owner/repo").
    Script {
        made_by: Option<i64>,
        label: String,
        recheck: Recheck,
    },
}

/// What a script's upload checks again when it is stored (review,
/// 2026-11-18: a long upload outlives its checks).
#[derive(Debug, Clone)]
pub enum Recheck {
    /// The token is still good for this site.
    Token(i64),
    /// The site still has this address (not deleted and made again with the
    /// same number), and the admin who set up Git is still an admin.
    Git {
        address: String,
        set_by: Option<i64>,
    },
}

/// A file a browser sent with a form, written to a temporary file as it
/// arrived (never held whole in memory).
#[derive(Debug)]
pub struct Upload {
    /// The name the file had on the admin's computer.
    pub file_name: String,
    pub file: Incoming,
    /// Only this folder inside the zip is the site (publishing from a Git
    /// repository where the site is in, say, `public/`). Empty: all of it.
    pub folder: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddressRefused {
    Empty,
    TooLong,
    /// Something other than letters, numbers, dots and hyphens.
    BadCharacters,
    /// Just one word, like `blog`. A site needs a full address.
    NeedsDot,
    /// Only numbers, like `192.168.1.5`: that is a computer's number, not a
    /// name, and can't be shared between sites.
    OnlyNumbers,
    /// The address Bottleship itself is being used at right now.
    BottleshipOwnAddress,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UploadRefused {
    NoFile,
    /// Neither a zip nor an HTML file.
    WrongKind,
    Zip(ZipRefused),
    /// No `index.html` at the top of the zip.
    NoFrontPage,
    /// The unpacked files wouldn't fit on the disk (with
    /// [`SPACE_TO_SPARE`] left over). In bytes.
    NoSpace {
        needed: u64,
        free: u64,
    },
}

/// Left free on the disk after unpacking a site, for the database and the
/// logs: a full disk stops every save, not just the upload (the security review's list,
/// issue #2).
pub const SPACE_TO_SPARE: u64 = 64 * 1024 * 1024;

/// Whether files of these sizes fit in `free` bytes with
/// [`SPACE_TO_SPARE`] left over; if not, what they need.
fn needs_more_space(sizes: impl Iterator<Item = u64>, free: u64) -> Option<u64> {
    let needed = sizes
        .fold(0u64, u64::saturating_add)
        .saturating_add(SPACE_TO_SPARE);
    (needed > free).then_some(needed)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewSiteOutcome {
    Added(SiteId),
    AddressTaken,
    AddressRefused(AddressRefused),
    UploadRefused(UploadRefused),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UploadOutcome {
    /// Stored and now live, as this version number.
    Uploaded(i64),
    SiteGone,
    Refused(UploadRefused),
}

/// What a visitor's request for a path on a site finds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    File(SiteFile),
    /// A folder with an `index.html`, asked for without the closing `/`.
    /// The browser is sent to the address with the `/`, so the page's
    /// relative links work.
    Folder,
    /// Nothing there. Holds the site's own `404.html`, if it has one.
    Missing(Option<SiteFile>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteFile {
    /// The path inside the site, which decides the file's type.
    pub path: String,
    /// The SHA-256 of the contents, used as the browser's cache tag.
    pub hash: Vec<u8>,
    /// Its length in bytes.
    pub size: u64,
    pub body: FileBody,
}

/// Where a file's contents are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileBody {
    /// In the database: files uploaded before they moved to disk.
    Stored(Vec<u8>),
    /// In the data folder (see [`store`]).
    OnDisk(std::path::PathBuf),
}

/// An unpacked upload: its files, or why it was turned down, and the
/// fingerprints of every file kept on the way.
type Unpacked = (Result<Vec<StoredFile>, UploadRefused>, Vec<Vec<u8>>);

/// A file of a new version, unpacked into the store.
#[derive(Debug, Clone, PartialEq, Eq)]
struct StoredFile {
    path: String,
    hash: Vec<u8>,
    size: u64,
}

/// The sites Bottleship hosts.
#[derive(Clone)]
pub struct Sites {
    db: Db,
    store: FileStore,
    /// The hub site being shown or edited: the main site unless
    /// [`Self::in_hub_site`].
    hub: HubSiteId,
}

impl Sites {
    pub fn new(db: Db) -> Self {
        let store = FileStore::new(db.data_dir());
        Self {
            db,
            store,
            hub: HubSiteId::MAIN,
        }
    }

    /// The same, for one site of the hub (the by-id rule: an admin only
    /// reaches the websites of the site being edited).
    pub fn in_hub_site(mut self, hub: HubSiteId) -> Self {
        self.hub = hub;
        self
    }

    /// Run when Bottleship starts: deletes what an interrupted upload left behind,
    /// and stored files no version uses.
    pub async fn tidy_files(&self) -> Result<(), AuthError> {
        let _only_one = STORE_CHANGES.lock().await;
        let store = self.store.clone();
        let used = self
            .run(|db| {
                db.prepare("SELECT hash FROM site_blobs WHERE data IS NULL")?
                    .query_map([], |row| row.get::<_, Vec<u8>>(0))?
                    .collect::<rusqlite::Result<HashSet<_>>>()
            })
            .await?;
        tokio::task::spawn_blocking(move || {
            store.clear_incoming()?;
            store.forget_all_but(&used)
        })
        .await
        .map_err(|_| AuthError::Interrupted)?
        .map_err(AuthError::Files)
    }

    /// Runs `work` in one database transaction: all of it happens, or none.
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

    // ----- for visitors ---------------------------------------------------

    /// What a visitor's request for `path` finds in a version of a site.
    /// `path` is decoded, without its leading `/`. A path ending in `/` (or
    /// empty) means that folder's `index.html`.
    pub async fn find(&self, version: VersionId, path: String) -> Result<Found, AuthError> {
        let store = self.store.clone();
        self.read(move |db| {
            let site_file =
                |db: &Connection, version, path: &str| site_file(db, &store, version, path);
            let wanted = if path.is_empty() || path.ends_with('/') {
                format!("{path}{FRONT_PAGE}")
            } else {
                path.clone()
            };
            if let Some(file) = site_file(db, version, &wanted)? {
                return Ok(Found::File(file));
            }
            if !path.is_empty()
                && !path.ends_with('/')
                && site_file(db, version, &format!("{path}/{FRONT_PAGE}"))?.is_some()
            {
                return Ok(Found::Folder);
            }
            Ok(Found::Missing(site_file(db, version, "404.html")?))
        })
        .await
    }

    /// The `.html` files of a version, for a generated sitemap: at most
    /// `limit`, in name order, without `404.html`.
    pub async fn html_paths(
        &self,
        version: VersionId,
        limit: usize,
    ) -> Result<Vec<String>, AuthError> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        self.read(move |db| {
            db.prepare(
                "SELECT path FROM site_files
                 WHERE version_id = ?1 AND path LIKE '%.html' AND path != '404.html'
                 ORDER BY path LIMIT ?2",
            )?
            .query_map((version.get(), limit), |row| row.get(0))?
            .collect()
        })
        .await
    }

    // ----- for the admin --------------------------------------------------

    /// Every site, by address.
    pub async fn list(&self, _who: &AdminSession) -> Result<Vec<SiteInfo>, AuthError> {
        let hub = self.hub;
        self.read(move |db| site_infos(db, hub, None)).await
    }

    pub async fn site(
        &self,
        _who: &AdminSession,
        id: SiteId,
    ) -> Result<Option<SiteInfo>, AuthError> {
        let hub = self.hub;
        self.run(move |db| Ok(site_infos(db, hub, Some(id))?.into_iter().next()))
            .await
    }

    /// Adds a site with its first upload, which goes live straight away.
    ///
    /// `bottleship_host` is the address Bottleship is being used at for this request; a
    /// site may not take it.
    pub async fn add(
        &self,
        who: &AdminSession,
        address: &str,
        bottleship_host: Option<&str>,
        upload: Upload,
        from: IpAddr,
        now: i64,
    ) -> Result<NewSiteOutcome, AuthError> {
        let address = match check_address(address, bottleship_host) {
            Ok(address) => address,
            Err(refused) => return Ok(NewSiteOutcome::AddressRefused(refused)),
        };
        let _only_one = STORE_CHANGES.lock().await;
        let file_name = upload.file_name.clone();
        let (files, kept) = match self.unpack(upload).await? {
            (Ok(files), kept) => (files, kept),
            (Err(refused), kept) => {
                self.forget_unless_used(kept).await?;
                return Ok(NewSiteOutcome::UploadRefused(refused));
            }
        };
        let who = who.clone();
        let hub = self.hub;
        let outcome = self.run(move |db| {
            // Bottleship's own domain, the name it was last opened at by an
            // admin (bottleship.lan, when the admin is using its number), an
            // app or another website: this website would hide it, since
            // websites are answered first.
            match crate::addresses::in_use(db, &address, crate::addresses::Saving::Website)? {
                Some(crate::addresses::InUse::Bottleship) => {
                    return Ok((
                        NewSiteOutcome::AddressRefused(AddressRefused::BottleshipOwnAddress),
                        Vec::new(),
                    ));
                }
                Some(_) => return Ok((NewSiteOutcome::AddressTaken, Vec::new())),
                None => {}
            }
            // A new site goes at the end of the menu, for admins only until
            // the admin says otherwise.
            db.prepare(
                "INSERT INTO sites (address, created_at, position, hub_site_id)
                 VALUES (?1, ?2,
                         (SELECT COALESCE(MAX(position), 0) + 1 FROM sites WHERE hub_site_id = ?3),
                         ?3)",
            )?
            .execute((&address, now, hub))?;
            let site = SiteId::new(db.last_insert_rowid());
            let uploader = username(db, who.account_id().get())?;
            let (_, unused) =
                store_version(db, site, &files, &file_name, uploader.as_deref(), now)?;
            record_admin_change(db, now, &who, Event::SiteAdded, &address, None, from)?;
            Ok((NewSiteOutcome::Added(site), unused))
        });
        // Whatever happened, files nothing uses go: this upload's if it was
        // turned down, older versions' that were let go.
        let (outcome, unused) = match outcome.await {
            Ok((outcome, unused)) => (outcome, unused),
            Err(error) => {
                self.forget_unless_used(kept).await?;
                return Err(error);
            }
        };
        // This upload's files that no version uses: all of them if it was
        // turned down, and, if it went in, any whose content was already
        // in the database from before files moved to disk (served from
        // there, so the copy on disk is never used).
        self.forget_unless_used(kept).await?;
        self.forget_unless_used(unused).await?;
        Ok(outcome)
    }

    /// Stores a new version of a site and makes it live.
    pub async fn upload(
        &self,
        who: &AdminSession,
        site: SiteId,
        upload: Upload,
        from: IpAddr,
        now: i64,
    ) -> Result<UploadOutcome, AuthError> {
        self.upload_by(Uploader::Admin(who.clone()), site, upload, from, now)
            .await
    }

    /// [`Sites::upload`] by a script with an admin token (step 34), or by
    /// Bottleship fetching from Git. The caller has checked the token is for
    /// this site.
    pub async fn upload_by(
        &self,
        by: Uploader,
        site: SiteId,
        upload: Upload,
        from: IpAddr,
        now: i64,
    ) -> Result<UploadOutcome, AuthError> {
        let _only_one = STORE_CHANGES.lock().await;
        let file_name = upload.file_name.clone();
        let (files, kept) = match self.unpack(upload).await? {
            (Ok(files), kept) => (files, kept),
            (Err(refused), kept) => {
                self.forget_unless_used(kept).await?;
                return Ok(UploadOutcome::Refused(refused));
            }
        };
        // An admin's upload stays inside the site being edited; a token or
        // Git fetch is already tied to its one website.
        let hub = matches!(by, Uploader::Admin(_)).then_some(self.hub);
        let outcome = self.run(move |db| {
            let Some(address) = site_address(db, hub, site)? else {
                return Ok((UploadOutcome::SiteGone, Vec::new()));
            };
            let still = match &by {
                Uploader::Admin(_) => true,
                Uploader::Script {
                    recheck: Recheck::Token(token),
                    ..
                } => crate::tokens::still_good(db, *token, site.get(), now)?,
                Uploader::Script {
                    recheck:
                        Recheck::Git {
                            address: expected,
                            set_by,
                        },
                    ..
                } => *expected == address && crate::gitpublish::still_admin(db, *set_by)?,
            };
            if !still {
                return Ok((UploadOutcome::SiteGone, Vec::new()));
            }
            let uploader = match &by {
                Uploader::Admin(who) => username(db, who.account_id().get())?,
                Uploader::Script { label, .. } => Some(label.clone()),
            };
            let before = live_number(db, site)?
                .map(|number| number.to_string())
                .unwrap_or_default();
            let (number, unused) =
                store_version(db, site, &files, &file_name, uploader.as_deref(), now)?;
            let after = number.to_string();
            let change = Some((before.as_str(), after.as_str()));
            match &by {
                Uploader::Admin(who) => {
                    record_admin_change(db, now, who, Event::SiteUploaded, &address, change, from)?;
                }
                Uploader::Script { made_by, label, .. } => {
                    let subject = [address.as_str(), " (", label.as_str(), ")"].concat();
                    crate::auth::record_token_use(
                        db,
                        now,
                        Event::SiteUploaded,
                        *made_by,
                        from,
                        &subject,
                        change,
                    )?;
                }
            }
            Ok((UploadOutcome::Uploaded(number), unused))
        });
        let (outcome, unused) = match outcome.await {
            Ok(done) => done,
            Err(error) => {
                self.forget_unless_used(kept).await?;
                return Err(error);
            }
        };
        // This upload's files that no version uses: all of them if it was
        // turned down, and, if it went in, any whose content was already
        // in the database from before files moved to disk (served from
        // there, so the copy on disk is never used).
        self.forget_unless_used(kept).await?;
        self.forget_unless_used(unused).await?;
        Ok(outcome)
    }

    /// Unpacks an upload into the store, on a helper thread (it is hard
    /// work, and the server keeps answering others meanwhile). Also gives
    /// the fingerprints of every file it kept, so a turned-down upload's
    /// files can be let go.
    async fn unpack(&self, upload: Upload) -> Result<Unpacked, AuthError> {
        let store = self.store.clone();
        let (unpacked, kept) = tokio::task::spawn_blocking(move || {
            let mut kept = Vec::new();
            let unpacked = unpack_to_store(&store, upload, &mut kept);
            (unpacked, kept)
        })
        .await
        .map_err(|_| AuthError::Interrupted)?;
        match unpacked {
            Ok(result) => Ok((result, kept)),
            // The data folder failed part way (a full disk, say): the files
            // already unpacked go too, so a full disk is freed again at once
            // rather than at the next start.
            Err(error) => {
                self.forget_unless_used(kept).await?;
                Err(AuthError::Files(error))
            }
        }
    }

    /// Deletes the stored files with these fingerprints that no version
    /// uses. Called with [`STORE_CHANGES`] held.
    async fn forget_unless_used(&self, hashes: Vec<Vec<u8>>) -> Result<(), AuthError> {
        if hashes.is_empty() {
            return Ok(());
        }
        let unused = self
            .run(move |db| {
                let mut used = db.prepare(
                    "SELECT EXISTS (SELECT 1 FROM site_blobs WHERE hash = ?1 AND data IS NULL)",
                )?;
                let mut unused = Vec::new();
                for hash in hashes {
                    if !used.query_row([&hash], |row| row.get::<_, bool>(0))? {
                        unused.push(hash);
                    }
                }
                Ok(unused)
            })
            .await?;
        let store = self.store.clone();
        tokio::task::spawn_blocking(move || unused.iter().try_for_each(|hash| store.forget(hash)))
            .await
            .map_err(|_| AuthError::Interrupted)?
            .map_err(AuthError::Files)
    }

    /// Makes an earlier (or later) version live again. Returns false if the
    /// site or version is gone.
    pub async fn use_version(
        &self,
        who: &AdminSession,
        site: SiteId,
        version: VersionId,
        from: IpAddr,
        now: i64,
    ) -> Result<bool, AuthError> {
        let who = who.clone();
        let hub = Some(self.hub);
        self.run(move |db| {
            let Some(address) = site_address(db, hub, site)? else {
                return Ok(false);
            };
            let wanted: Option<i64> = db
                .prepare("SELECT number FROM site_versions WHERE id = ?1 AND site_id = ?2")?
                .query_row((version.get(), site.get()), |row| row.get(0))
                .optional()?;
            let Some(wanted) = wanted else {
                return Ok(false);
            };
            let current = live_number(db, site)?;
            if current == Some(wanted) {
                return Ok(true);
            }
            db.prepare("UPDATE sites SET live_version = ?1 WHERE id = ?2")?
                .execute((version.get(), site.get()))?;
            let before = current.map(|number| number.to_string()).unwrap_or_default();
            let after = wanted.to_string();
            let change = Some((before.as_str(), after.as_str()));
            record_admin_change(
                db,
                now,
                &who,
                Event::SiteVersionChanged,
                &address,
                change,
                from,
            )?;
            Ok(true)
        })
        .await
    }

    /// Removes a site of the hub with everything that belongs to it, in one
    /// transaction: its pages, dashboards, menu, websites, apps, notices,
    /// redirects, homepage versions, look, logo, icon and settings (every
    /// table's `hub_site_id` cascades). Stored files nothing uses any more
    /// go afterwards. The main site can't be removed; `Ok(false)` if the site
    /// was already gone.
    pub async fn remove_hub_site(
        &self,
        who: &AdminSession,
        site: HubSiteId,
        from: IpAddr,
        now: i64,
    ) -> Result<bool, AuthError> {
        if site == HubSiteId::MAIN {
            return Ok(false);
        }
        let _only_one = STORE_CHANGES.lock().await;
        let who = who.clone();
        let (removed, unused) = self
            .run(move |db| {
                let name: Option<String> = db
                    .prepare("SELECT name FROM hub_sites WHERE id = ?1")?
                    .query_row([site], |row| row.get(0))
                    .optional()?;
                let Some(name) = name else {
                    return Ok((false, Vec::new()));
                };
                db.execute("DELETE FROM hub_sites WHERE id = ?1", [site])?;
                let unused = remove_unused_contents(db)?;
                record_admin_change(
                    db,
                    now,
                    &who,
                    Event::SettingChanged,
                    crate::hub_site::LOG_SUBJECT,
                    Some((&name, "")),
                    from,
                )?;
                crate::hub_site::tell_the_admin(db, &who, now, "removed a site")?;
                Ok((true, unused))
            })
            .await?;
        self.forget_unless_used(unused).await?;
        Ok(removed)
    }

    /// Deletes a site and every version of it. Returns false if it was
    /// already gone.
    pub async fn delete(
        &self,
        who: &AdminSession,
        site: SiteId,
        from: IpAddr,
        now: i64,
    ) -> Result<bool, AuthError> {
        let _only_one = STORE_CHANGES.lock().await;
        let who = who.clone();
        let hub = Some(self.hub);
        let (deleted, unused) = self
            .run(move |db| {
                let Some(address) = site_address(db, hub, site)? else {
                    return Ok((false, Vec::new()));
                };
                db.prepare("DELETE FROM sites WHERE id = ?1")?
                    .execute([site.get()])?;
                let unused = remove_unused_contents(db)?;
                record_admin_change(db, now, &who, Event::SiteDeleted, &address, None, from)?;
                Ok((true, unused))
            })
            .await?;
        self.forget_unless_used(unused).await?;
        Ok(deleted)
    }
}

// ----- addresses ------------------------------------------------------------

/// The name part of a request's `Host` header: lower case, without the port
/// or a trailing dot. `None` for a header that isn't a plain name or number.
pub fn host_name(host: &str) -> Option<String> {
    let host = host.trim().to_ascii_lowercase();
    let name = if host.starts_with('[') {
        // An IPv6 number, `[::1]:8080`. Never a site's address.
        return host.split(']').next().map(|part| format!("{part}]"));
    } else {
        match host.rsplit_once(':') {
            Some((name, port)) if port.bytes().all(|byte| byte.is_ascii_digit()) => name,
            Some(_) => return None,
            None => host.as_str(),
        }
    };
    let name = name.strip_suffix('.').unwrap_or(name);
    (!name.is_empty()).then(|| name.to_string())
}

/// Checks an address typed by the admin, and returns it the way Bottleship stores
/// it. Forgiving about how it was typed: `https://Blog.Example.com/` becomes
/// `blog.example.com`.
pub fn check_address(typed: &str, bottleship_host: Option<&str>) -> Result<String, AddressRefused> {
    let mut address = typed.trim().to_ascii_lowercase();
    for scheme in ["https://", "http://"] {
        if let Some(rest) = address.strip_prefix(scheme) {
            address = rest.to_string();
        }
    }
    let address = address.trim_end_matches('/');
    let address = address.strip_suffix('.').unwrap_or(address);

    if address.is_empty() {
        return Err(AddressRefused::Empty);
    }
    if address.chars().count() > MAX_ADDRESS_CHARS {
        return Err(AddressRefused::TooLong);
    }
    let labels: Vec<&str> = address.split('.').collect();
    let good_label = |label: &&str| {
        (1..=63).contains(&label.len())
            && label
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
            && !label.starts_with('-')
            && !label.ends_with('-')
    };
    if !labels.iter().all(good_label) {
        return Err(AddressRefused::BadCharacters);
    }
    if labels.len() < 2 {
        return Err(AddressRefused::NeedsDot);
    }
    if labels
        .iter()
        .all(|label| label.bytes().all(|byte| byte.is_ascii_digit()))
    {
        return Err(AddressRefused::OnlyNumbers);
    }
    if bottleship_host.is_some_and(|own| own == address) {
        return Err(AddressRefused::BottleshipOwnAddress);
    }
    Ok(address.to_string())
}

// ----- unpacking ------------------------------------------------------------

/// Turns an upload into the files of a site, in the store: a zip is opened
/// and unpacked file by file, a single HTML file becomes the site's
/// `index.html`. Adds the fingerprint of every file kept on the way to
/// `kept` (to let them go if the upload is turned down or fails part way).
/// An error is a problem with the data folder (a full disk, say), not with
/// the upload.
fn unpack_to_store(
    store: &FileStore,
    mut upload: Upload,
    kept: &mut Vec<Vec<u8>>,
) -> std::io::Result<Result<Vec<StoredFile>, UploadRefused>> {
    use std::io::Read;

    if upload.file.written() == 0 {
        return Ok(Err(UploadRefused::NoFile));
    }
    let mut file = upload.file.reopen()?;
    let mut start = [0u8; 2];
    let is_zip = file.read_exact(&mut start).is_ok() && start == *b"PK";
    // A zip starts "PK"; checking the contents, not just the name, means a
    // renamed file can't sneak through as the other kind.
    if is_zip {
        let limits = zip::Limits {
            max_entries: MAX_SITE_ENTRIES,
        };
        let mut opened = match zip::open(&mut file, limits) {
            Ok(opened) => opened,
            Err(refused) => return Ok(Err(UploadRefused::Zip(refused))),
        };
        if !upload.folder.is_empty() {
            opened.keep_folder(&upload.folder);
        }
        let entries = opened.entries().to_vec();
        if !entries.iter().any(|entry| entry.path == FRONT_PAGE) {
            return Ok(Err(UploadRefused::NoFrontPage));
        }
        // Checked before anything is unpacked, from the sizes the zip
        // claims (unpacking stops at those). Files already stored are
        // counted too: better to ask for a little too much than to fill
        // the disk.
        if let Some(free) = store.free_bytes()?
            && let Some(needed) = needs_more_space(entries.iter().map(|entry| entry.unpacked), free)
        {
            return Ok(Err(UploadRefused::NoSpace { needed, free }));
        }
        let mut files = Vec::with_capacity(entries.len());
        for entry in entries {
            let mut incoming = store.incoming()?;
            match opened.unpack_into(&entry, &mut incoming) {
                Ok(()) => {}
                Err(UnpackFailed::Refused(refused)) => {
                    return Ok(Err(UploadRefused::Zip(refused)));
                }
                Err(UnpackFailed::Storage(error)) => return Err(error),
            }
            let stored = store.keep(incoming)?;
            kept.push(stored.hash.clone());
            // The rules a downloaded page zip carries (#464) are for the
            // AI editing the folder, not for visitors.
            if entry.path == ai_help::RULES_FILE && is_rules_copy(store, &stored.hash)? {
                continue;
            }
            files.push(StoredFile {
                path: entry.path,
                hash: stored.hash,
                size: stored.size,
            });
        }
        store.flush(kept)?;
        return Ok(Ok(files));
    }
    let name = upload.file_name.to_ascii_lowercase();
    if name.ends_with(".html") || name.ends_with(".htm") {
        // The same check as a zip's files (#132).
        if let Some(free) = store.free_bytes()?
            && let Some(needed) = needs_more_space(std::iter::once(upload.file.written()), free)
        {
            return Ok(Err(UploadRefused::NoSpace { needed, free }));
        }
        let mut source = upload.file.reopen()?;
        let mut incoming = store.incoming()?;
        std::io::copy(&mut source, &mut incoming)?;
        let stored = store.keep(incoming)?;
        kept.push(stored.hash.clone());
        let files = vec![StoredFile {
            path: FRONT_PAGE.to_string(),
            hash: stored.hash,
            size: stored.size,
        }];
        store.flush(kept)?;
        return Ok(Ok(files));
    }
    Ok(Err(UploadRefused::WrongKind))
}

/// Whether the stored file `hash` starts as Bottleship's own `AGENTS.md`.
fn is_rules_copy(store: &FileStore, hash: &[u8]) -> std::io::Result<bool> {
    use std::io::Read;
    let mut start = Vec::new();
    std::fs::File::open(store.path_of(hash))?
        .take(256)
        .read_to_end(&mut start)?;
    Ok(ai_help::is_rules_copy(&start))
}

// ----- storage --------------------------------------------------------------

fn username(db: &Connection, account: i64) -> rusqlite::Result<Option<String>> {
    db.prepare("SELECT username FROM accounts WHERE id = ?1")?
        .query_row([account], |row| row.get(0))
        .optional()
}

/// The number of the version visitors see now.
fn live_number(db: &Connection, site: SiteId) -> rusqlite::Result<Option<i64>> {
    db.prepare(
        "SELECT v.number FROM sites s JOIN site_versions v ON v.id = s.live_version
         WHERE s.id = ?1",
    )?
    .query_row([site.get()], |row| row.get(0))
    .optional()
}

/// A website's address. With `hub`, only when the website belongs to that
/// site of the hub (the by-id rule).
fn site_address(
    db: &Connection,
    hub: Option<HubSiteId>,
    site: SiteId,
) -> rusqlite::Result<Option<String>> {
    db.prepare("SELECT address FROM sites WHERE id = ?1 AND (?2 IS NULL OR hub_site_id = ?2)")?
        .query_row((site.get(), hub), |row| row.get(0))
        .optional()
}

/// Stores the files as the site's next version, makes it live, and lets go
/// of versions past [`KEEP_VERSIONS`]. Returns the new version's number.
/// Also gives the fingerprints of stored files no version uses any more,
/// for the caller to delete once this is saved.
fn store_version(
    db: &Connection,
    site: SiteId,
    files: &[StoredFile],
    file_name: &str,
    uploaded_by: Option<&str>,
    now: i64,
) -> rusqlite::Result<(i64, Vec<Vec<u8>>)> {
    let number: i64 = db
        .prepare("SELECT COALESCE(MAX(number), 0) + 1 FROM site_versions WHERE site_id = ?1")?
        .query_row([site.get()], |row| row.get(0))?;
    let total: u64 = files.iter().map(|file| file.size).sum();
    let count = i64::try_from(files.len()).unwrap_or(i64::MAX);
    let total = i64::try_from(total).unwrap_or(i64::MAX);
    db.prepare(
        "INSERT INTO site_versions
            (site_id, number, uploaded_at, uploaded_by, file_name, file_count, total_bytes)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?
    .execute((
        site.get(),
        number,
        now,
        uploaded_by,
        file_name,
        count,
        total,
    ))?;
    let version = db.last_insert_rowid();

    // The contents are in the store already; the database notes them.
    let mut add_blob =
        db.prepare("INSERT OR IGNORE INTO site_blobs (hash, size, data) VALUES (?1, ?2, NULL)")?;
    let mut add_file =
        db.prepare("INSERT INTO site_files (version_id, path, hash) VALUES (?1, ?2, ?3)")?;
    for file in files {
        let size = i64::try_from(file.size).unwrap_or(i64::MAX);
        add_blob.execute((&file.hash, size))?;
        add_file.execute((version, &file.path, &file.hash))?;
    }

    db.prepare("UPDATE sites SET live_version = ?1 WHERE id = ?2")?
        .execute((version, site.get()))?;
    db.prepare(
        "DELETE FROM site_versions
         WHERE site_id = ?1
           AND id <> ?2
           AND id NOT IN (SELECT id FROM site_versions WHERE site_id = ?1
                          ORDER BY number DESC LIMIT ?3)",
    )?
    .execute((site.get(), version, KEEP_VERSIONS))?;
    let unused = remove_unused_contents(db)?;
    Ok((number, unused))
}

/// Forgets file contents no kept version uses any more: no subdomain's, no
/// version of the admin's own Home and no page's HTML (they share the store). Gives the
/// fingerprints of those kept on disk, to be deleted there.
fn remove_unused_contents(db: &Connection) -> rusqlite::Result<Vec<Vec<u8>>> {
    let on_disk = db
        .prepare(
            "SELECT hash FROM site_blobs
             WHERE data IS NULL
               AND hash NOT IN (SELECT hash FROM site_files)
               AND hash NOT IN (SELECT hash FROM home_files)
               AND hash NOT IN (SELECT hash FROM page_files)",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<Vec<u8>>>>()?;
    db.prepare(
        "DELETE FROM site_blobs
         WHERE hash NOT IN (SELECT hash FROM site_files)
           AND hash NOT IN (SELECT hash FROM home_files)
           AND hash NOT IN (SELECT hash FROM page_files)",
    )?
    .execute([])?;
    Ok(on_disk)
}

fn site_file(
    db: &Connection,
    store: &FileStore,
    version: VersionId,
    path: &str,
) -> rusqlite::Result<Option<SiteFile>> {
    db.prepare(
        "SELECT f.hash, b.size, b.data FROM site_files f JOIN site_blobs b ON b.hash = f.hash
         WHERE f.version_id = ?1 AND f.path = ?2",
    )?
    .query_row((version.get(), path), |row| {
        let hash: Vec<u8> = row.get(0)?;
        let size: i64 = row.get(1)?;
        let body = match row.get::<_, Option<Vec<u8>>>(2)? {
            Some(data) => FileBody::Stored(data),
            None => FileBody::OnDisk(store.path_of(&hash)),
        };
        Ok(SiteFile {
            path: path.to_string(),
            hash,
            size: u64::try_from(size).unwrap_or(0),
            body,
        })
    })
    .optional()
}

fn site_infos(
    db: &Connection,
    hub: HubSiteId,
    only: Option<SiteId>,
) -> rusqlite::Result<Vec<SiteInfo>> {
    let mut sites: Vec<SiteInfo> = db
        .prepare(
            "SELECT id, address, live_version, visibility, hidden FROM sites
             WHERE hub_site_id = ?2 AND (?1 IS NULL OR id = ?1) ORDER BY position, id",
        )?
        .query_map((only.map(SiteId::get), hub), |row| {
            Ok((
                SiteId::new(row.get(0)?),
                row.get::<_, String>(1)?,
                row.get::<_, Option<i64>>(2)?.map(VersionId::new),
                row.get::<_, String>(3)?,
                row.get::<_, bool>(4)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .map(|(id, address, live, word, hidden)| {
            Ok(SiteInfo {
                id,
                live,
                versions: Vec::new(),
                access: read_access(db, id, &word)?,
                hidden,
                bottleships_own: crate::addresses::is_bottleships_own(db, &address)?,
                address,
            })
        })
        .collect::<rusqlite::Result<_>>()?;
    let mut versions = db.prepare(
        "SELECT id, number, uploaded_at, uploaded_by, file_name, file_count, total_bytes
         FROM site_versions WHERE site_id = ?1 ORDER BY number DESC",
    )?;
    for site in &mut sites {
        site.versions = versions
            .query_map([site.id.get()], |row| {
                Ok(VersionInfo {
                    id: VersionId::new(row.get(0)?),
                    number: row.get(1)?,
                    uploaded_at: row.get(2)?,
                    uploaded_by: row.get(3)?,
                    file_name: row.get(4)?,
                    file_count: row.get(5)?,
                    total_bytes: row.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
    }
    Ok(sites)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::zip::testing::{Item, zip};
    use super::*;

    #[test]
    fn a_site_too_big_for_the_disk_is_refused_before_unpacking() {
        let mb = 1_000_000;
        // Fits, with room to spare for the database.
        assert_eq!(
            needs_more_space([10 * mb, 5 * mb].into_iter(), 1_000 * mb),
            None
        );
        // Would leave less than SPACE_TO_SPARE.
        assert_eq!(
            needs_more_space([10 * mb].into_iter(), 20 * mb),
            Some(10 * mb + SPACE_TO_SPARE)
        );
        // Claimed sizes that add up past u64 don't wrap round to "fits".
        assert!(needs_more_space([u64::MAX, u64::MAX].into_iter(), u64::MAX - 1).is_some());
    }

    #[test]
    fn addresses_are_tidied_and_checked() {
        let check = |typed| check_address(typed, Some("bottleship.lan"));
        assert_eq!(check("blog.example.com"), Ok("blog.example.com".into()));
        assert_eq!(
            check("  https://Blog.Example.com/ "),
            Ok("blog.example.com".into())
        );
        assert_eq!(check("my-site.home.lan."), Ok("my-site.home.lan".into()));
        assert_eq!(check("blog.localhost"), Ok("blog.localhost".into()));
        assert_eq!(check(""), Err(AddressRefused::Empty));
        assert_eq!(check("https://"), Err(AddressRefused::Empty));
        assert_eq!(check("blog"), Err(AddressRefused::NeedsDot));
        assert_eq!(check("192.168.1.5"), Err(AddressRefused::OnlyNumbers));
        assert_eq!(
            check("bottleship.lan"),
            Err(AddressRefused::BottleshipOwnAddress)
        );
        for bad in [
            "blog.example.com/page",
            "blog.example.com:8080",
            "blog..com",
            "-blog.com",
            "blog-.com",
            "bl og.com",
            "café.com",
            "blog_site.com",
        ] {
            assert_eq!(check(bad), Err(AddressRefused::BadCharacters), "{bad}");
        }
        let long = format!("{}.com", "a.".repeat(130));
        assert_eq!(check(&long), Err(AddressRefused::TooLong));
    }

    #[test]
    fn the_host_header_loses_its_port_and_case() {
        assert_eq!(
            host_name("Blog.Example.com:8585"),
            Some("blog.example.com".into())
        );
        assert_eq!(
            host_name("blog.example.com."),
            Some("blog.example.com".into())
        );
        assert_eq!(host_name("bottleship.lan"), Some("bottleship.lan".into()));
        assert_eq!(host_name("[::1]:8585"), Some("[::1]".into()));
        assert_eq!(host_name("a:b:c"), None);
        assert_eq!(host_name(""), None);
    }

    /// Unpacks `bytes` (named `file_name` on the admin's computer) into a
    /// fresh store: the files' paths and contents, or why it was refused.
    fn unpacked(file_name: &str, bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, UploadRefused> {
        use std::io::Write;
        let folder = tempfile::tempdir().unwrap();
        let store = FileStore::new(folder.path());
        let mut file = store.upload_file().unwrap();
        file.write_all(bytes).unwrap();
        let upload = Upload {
            file_name: file_name.to_string(),
            file,
            folder: String::new(),
        };
        let result = unpack_to_store(&store, upload, &mut Vec::new()).unwrap();
        result.map(|files| {
            files
                .into_iter()
                .map(|file| {
                    let data = std::fs::read(store.path_of(&file.hash)).unwrap();
                    assert_eq!(data.len() as u64, file.size);
                    (file.path, data)
                })
                .collect()
        })
    }

    #[test]
    fn an_upload_is_a_zip_with_a_front_page_or_one_html_file() {
        let site = zip(&[Item::new("index.html", b"hi")]);
        assert_eq!(unpacked("site.zip", &site).unwrap().len(), 1);
        // The contents decide, not the name.
        assert_eq!(unpacked("site.html", &site).unwrap()[0].0, "index.html");

        let page = unpacked("Page.HTML", b"<h1>Hi</h1>").unwrap();
        assert_eq!(page[0].0, "index.html");
        assert_eq!(page[0].1, b"<h1>Hi</h1>");

        assert_eq!(
            unpacked("photo.jpg", b"\xFF\xD8"),
            Err(UploadRefused::WrongKind)
        );
        assert_eq!(unpacked("site.zip", b""), Err(UploadRefused::NoFile));
        let no_front = zip(&[Item::new("about.html", b"hi")]);
        assert_eq!(
            unpacked("site.zip", &no_front),
            Err(UploadRefused::NoFrontPage)
        );
        assert_eq!(
            unpacked("site.zip", b"PK not really"),
            Err(UploadRefused::Zip(ZipRefused::NotAZip))
        );
    }

    #[test]
    fn unpacked_files_are_kept_once_under_their_fingerprint() {
        let folder = tempfile::tempdir().unwrap();
        let store = FileStore::new(folder.path());
        let mut file = store.upload_file().unwrap();
        let site = zip(&[
            Item::new("index.html", b"same"),
            Item::new("copy.html", b"same"),
        ]);
        std::io::Write::write_all(&mut file, &site).unwrap();
        let upload = Upload {
            file_name: "site.zip".to_string(),
            file,
            folder: String::new(),
        };
        let mut kept = Vec::new();
        let result = unpack_to_store(&store, upload, &mut kept).unwrap();
        let files = result.unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].hash, files[1].hash);
        assert_eq!(kept.len(), 2);
        // Nothing left half-written, and the upload's own copy is gone.
        let incoming: Vec<_> = std::fs::read_dir(folder.path().join("site-files/incoming"))
            .unwrap()
            .collect();
        assert!(incoming.is_empty(), "{incoming:?}");
    }

    /// A data folder that fails part way through unpacking (a full disk,
    /// say) is an error, and the files already unpacked don't stay behind
    /// until the next start.
    #[tokio::test]
    async fn files_unpacked_before_the_disk_failed_are_let_go() {
        use sha2::{Digest, Sha256};
        use std::io::Write;

        let folder = tempfile::tempdir().unwrap();
        let config = crate::config::Config::with_data_dir(folder.path().to_path_buf());
        let sites = Sites::new(crate::db::open(&config).await.unwrap());
        let store = FileStore::new(folder.path());

        // The second file's folder can't be made: a plain file sits where
        // it should go. Pick contents whose folders differ from the first.
        let first = b"<h1>first</h1>".to_vec();
        let folder_of = |data: &[u8]| crate::auth::hex(&Sha256::digest(data))[..2].to_string();
        let second = (0u32..)
            .map(|n| format!("second {n}").into_bytes())
            .find(|data| folder_of(data) != folder_of(&first))
            .unwrap();
        let blocked = folder.path().join(store::FOLDER).join(folder_of(&second));
        std::fs::create_dir_all(blocked.parent().unwrap()).unwrap();
        std::fs::write(&blocked, b"in the way").unwrap();

        let site = zip(&[
            Item::new("index.html", &first),
            Item::new("b.html", &second),
        ]);
        let mut file = store.upload_file().unwrap();
        file.write_all(&site).unwrap();
        let upload = Upload {
            file_name: "site.zip".to_string(),
            file,
            folder: String::new(),
        };
        let failed = sites.unpack(upload).await;
        assert!(matches!(failed, Err(AuthError::Files(_))), "{failed:?}");
        let first_path = store.path_of(&Sha256::digest(&first));
        assert!(!first_path.exists(), "the first file was left behind");
    }
}

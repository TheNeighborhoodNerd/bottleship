//! A page's HTML (#464, 2026-12-03: "every page can be HTML").
//!
//! An admin pastes HTML, or uploads one HTML file or a zip holding the HTML
//! plus its pictures, CSS and scripts, on the page's editor. It is kept like
//! a subdomain's upload: numbered versions, the newest [`KEEP_VERSIONS`]
//! kept, and going back is one button. The file contents share the
//! subdomains' store (`site_blobs` and the data folder), so backups carry
//! them, and the upload checks are the subdomains' (zip limits, path checks,
//! an `index.html` at the top).
//!
//! It is shown at the site's address, so **it is always served sandboxed**
//! (see `crate::web::page_files`). Each version's files are served under
//! `/p-files/<secret>/`: a sandboxed page's own requests carry no cookies, so
//! they can't be checked against who is looking, and only a page that passed
//! the access check hands that name out.

use std::net::IpAddr;

use rusqlite::{Connection, OptionalExtension};

use super::{
    FRONT_PAGE, FileBody, Found, KEEP_VERSIONS, STORE_CHANGES, SiteFile, Sites, StoredFile, Upload,
    UploadRefused, VersionId, VersionInfo, remove_unused_contents, username,
};
use crate::auth::{AdminSession, AuthError, Event, record_admin_change};

/// A page's HTML versions, as its editor lists them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PageHtmlInfo {
    pub live: Option<VersionId>,
    /// Newest first.
    pub versions: Vec<VersionInfo>,
}

impl PageHtmlInfo {
    pub fn live_version(&self) -> Option<&VersionInfo> {
        self.versions
            .iter()
            .find(|version| Some(version.id) == self.live)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageUploadOutcome {
    /// Stored and now live, as this version number.
    Uploaded(i64),
    /// The page was deleted meanwhile.
    PageGone,
    Refused(UploadRefused),
}

impl Sites {
    /// The secret folder name of a page's live HTML, if it has one with an
    /// `index.html`.
    pub async fn page_html_secret(&self, page: i64) -> Result<Option<String>, AuthError> {
        self.read(move |db| {
            db.prepare(
                "SELECT v.secret FROM page_live l
                 JOIN page_versions v ON v.id = l.version_id
                 JOIN page_files f ON f.version_id = v.id AND f.path = ?2
                 WHERE l.page_id = ?1",
            )?
            .query_row((page, FRONT_PAGE), |row| row.get(0))
            .optional()
        })
        .await
    }

    /// Every kept HTML version of a page, newest first.
    pub async fn page_html_info(
        &self,
        _who: &AdminSession,
        page: i64,
    ) -> Result<PageHtmlInfo, AuthError> {
        self.read(move |db| page_html_info(db, page)).await
    }

    /// What a request for `path` finds in the live version whose files are
    /// served under `secret`. `path` is decoded, without its leading `/`;
    /// empty or ending in `/` means that folder's `index.html`. `None` when
    /// no live version has that secret (older kept versions are never
    /// served).
    pub async fn page_find(
        &self,
        secret: String,
        path: String,
    ) -> Result<Option<Found>, AuthError> {
        let store = self.store.clone();
        self.read(move |db| {
            let version: Option<i64> = db
                .prepare(
                    "SELECT v.id FROM page_versions v
                     JOIN page_live l ON l.version_id = v.id
                     WHERE v.secret = ?1",
                )?
                .query_row([&secret], |row| row.get(0))
                .optional()?;
            let Some(version) = version.map(VersionId::new) else {
                return Ok(None);
            };
            let file = |path: &str| page_file(db, &store, version, path);
            let wanted = if path.is_empty() || path.ends_with('/') {
                format!("{path}{FRONT_PAGE}")
            } else {
                path.clone()
            };
            if let Some(found) = file(&wanted)? {
                return Ok(Some(Found::File(found)));
            }
            if !path.is_empty()
                && !path.ends_with('/')
                && file(&format!("{path}/{FRONT_PAGE}"))?.is_some()
            {
                return Ok(Some(Found::Folder));
            }
            Ok(Some(Found::Missing(None)))
        })
        .await
    }

    /// Stores an upload (or pasted HTML, as a file) as the next HTML version
    /// of `page` and makes it live. `subject` names the page in the
    /// activity log.
    pub async fn upload_page_html(
        &self,
        who: &AdminSession,
        page: i64,
        subject: String,
        upload: Upload,
        from: IpAddr,
        now: i64,
    ) -> Result<PageUploadOutcome, AuthError> {
        let _only_one = STORE_CHANGES.lock().await;
        let file_name = upload.file_name.clone();
        let (files, kept) = match self.unpack(upload).await? {
            (Ok(files), kept) => (files, kept),
            (Err(refused), kept) => {
                self.forget_unless_used(kept).await?;
                return Ok(PageUploadOutcome::Refused(refused));
            }
        };
        let secret = match crate::auth::random_bytes::<16>().map(|bytes| crate::auth::hex(&bytes)) {
            Ok(secret) => secret,
            Err(unavailable) => {
                self.forget_unless_used(kept).await?;
                return Err(unavailable.into());
            }
        };
        let who = who.clone();
        let hub = self.hub;
        let outcome = self
            .run(move |db| {
                let exists: bool = db
                    .prepare(
                        "SELECT EXISTS (SELECT 1 FROM pages WHERE id = ?1 AND hub_site_id = ?2)",
                    )?
                    .query_row((page, hub), |row| row.get(0))?;
                if !exists {
                    return Ok(None);
                }
                let uploader = username(db, who.account_id().get())?;
                let before = live_number(db, page)?
                    .map(|number| number.to_string())
                    .unwrap_or_default();
                let (number, unused) = store_page_version(
                    db,
                    page,
                    &files,
                    &file_name,
                    uploader.as_deref(),
                    &secret,
                    now,
                )?;
                let after = number.to_string();
                let change = Some((before.as_str(), after.as_str()));
                record_admin_change(
                    db,
                    now,
                    &who,
                    Event::PageHtmlUploaded,
                    &subject,
                    change,
                    from,
                )?;
                Ok(Some((number, unused)))
            })
            .await;
        let done = match outcome {
            Ok(done) => done,
            Err(error) => {
                self.forget_unless_used(kept).await?;
                return Err(error);
            }
        };
        self.forget_unless_used(kept).await?;
        match done {
            None => Ok(PageUploadOutcome::PageGone),
            Some((number, unused)) => {
                self.forget_unless_used(unused).await?;
                Ok(PageUploadOutcome::Uploaded(number))
            }
        }
    }

    /// One kept HTML version of `page` with every file's contents, for a
    /// download: `(its number, the files)`. `None` when the page or the
    /// version is gone (or belongs to another site), or it is too big.
    pub async fn page_html_version_files(
        &self,
        page: i64,
        version: i64,
    ) -> Result<Option<(i64, Vec<(String, Vec<u8>)>)>, AuthError> {
        let hub = self.hub;
        let found = self
            .read(move |db| {
                let number: Option<i64> = db
                    .query_row(
                        "SELECT v.number FROM page_versions v JOIN pages p ON p.id = v.page_id
                         WHERE v.id = ?1 AND v.page_id = ?2 AND p.hub_site_id = ?3",
                        rusqlite::params![version, page, hub],
                        |row| row.get(0),
                    )
                    .optional()?;
                let Some(number) = number else {
                    return Ok(None);
                };
                let files: Vec<super::allowed::LiveFile> = db
                    .prepare(
                        "SELECT f.path, f.hash, b.size, b.data FROM page_files f
                         JOIN site_blobs b ON b.hash = f.hash WHERE f.version_id = ?1
                         ORDER BY f.path",
                    )?
                    .query_map([version], |row| {
                        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                    })?
                    .collect::<rusqlite::Result<_>>()?;
                Ok(Some((number, files)))
            })
            .await?;
        let Some((number, files)) = found else {
            return Ok(None);
        };
        Ok(self.contents_of(files).await?.map(|files| (number, files)))
    }

    /// Makes another kept HTML version of `page` live. False if that version
    /// is gone.
    pub async fn use_page_html_version(
        &self,
        who: &AdminSession,
        page: i64,
        subject: String,
        version: VersionId,
        from: IpAddr,
        now: i64,
    ) -> Result<bool, AuthError> {
        let _only_one = STORE_CHANGES.lock().await;
        let who = who.clone();
        self.run(move |db| {
            let wanted: Option<i64> = db
                .prepare("SELECT number FROM page_versions WHERE id = ?1 AND page_id = ?2")?
                .query_row((version.get(), page), |row| row.get(0))
                .optional()?;
            let Some(wanted) = wanted else {
                return Ok(false);
            };
            let current = live_number(db, page)?;
            if current == Some(wanted) {
                return Ok(true);
            }
            db.prepare(
                "INSERT INTO page_live (page_id, version_id) VALUES (?1, ?2)
                 ON CONFLICT (page_id) DO UPDATE SET version_id = excluded.version_id",
            )?
            .execute((page, version.get()))?;
            let before = current.map(|number| number.to_string()).unwrap_or_default();
            let after = wanted.to_string();
            let change = Some((before.as_str(), after.as_str()));
            record_admin_change(
                db,
                now,
                &who,
                Event::PageHtmlVersionChanged,
                &subject,
                change,
                from,
            )?;
            Ok(true)
        })
        .await
    }

    /// Lets go of file contents nothing uses any more, after a page (and so
    /// its HTML versions) was deleted.
    pub async fn forget_unused_contents(&self) -> Result<(), AuthError> {
        let _only_one = STORE_CHANGES.lock().await;
        let unused = self.run(remove_unused_contents).await?;
        self.forget_unless_used(unused).await
    }
}

fn live_number(db: &Connection, page: i64) -> rusqlite::Result<Option<i64>> {
    db.prepare(
        "SELECT v.number FROM page_live l JOIN page_versions v ON v.id = l.version_id
         WHERE l.page_id = ?1",
    )?
    .query_row([page], |row| row.get(0))
    .optional()
}

fn page_html_info(db: &Connection, page: i64) -> rusqlite::Result<PageHtmlInfo> {
    let live = db
        .prepare("SELECT version_id FROM page_live WHERE page_id = ?1")?
        .query_row([page], |row| row.get::<_, Option<i64>>(0))
        .optional()?
        .flatten()
        .map(VersionId::new);
    let versions = db
        .prepare(
            "SELECT id, number, uploaded_at, uploaded_by, file_name, file_count, total_bytes
             FROM page_versions WHERE page_id = ?1 ORDER BY number DESC",
        )?
        .query_map([page], |row| {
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
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(PageHtmlInfo { live, versions })
}

/// Stores the files as the next version, makes it live, and lets go of
/// versions past [`KEEP_VERSIONS`] (the live one is always kept). Returns
/// the number, and the fingerprints of stored files nothing uses any more.
fn store_page_version(
    db: &Connection,
    page: i64,
    files: &[StoredFile],
    file_name: &str,
    uploaded_by: Option<&str>,
    secret: &str,
    now: i64,
) -> rusqlite::Result<(i64, Vec<Vec<u8>>)> {
    let number: i64 = db
        .prepare("SELECT COALESCE(MAX(number), 0) + 1 FROM page_versions WHERE page_id = ?1")?
        .query_row([page], |row| row.get(0))?;
    let total: u64 = files.iter().map(|file| file.size).sum();
    let count = i64::try_from(files.len()).unwrap_or(i64::MAX);
    let total = i64::try_from(total).unwrap_or(i64::MAX);
    db.prepare(
        "INSERT INTO page_versions
            (page_id, number, uploaded_at, uploaded_by, file_name, file_count, total_bytes, secret)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )?
    .execute((
        page,
        number,
        now,
        uploaded_by,
        file_name,
        count,
        total,
        secret,
    ))?;
    let version = db.last_insert_rowid();

    let mut add_blob =
        db.prepare("INSERT OR IGNORE INTO site_blobs (hash, size, data) VALUES (?1, ?2, NULL)")?;
    let mut add_file =
        db.prepare("INSERT INTO page_files (version_id, path, hash) VALUES (?1, ?2, ?3)")?;
    for file in files {
        let size = i64::try_from(file.size).unwrap_or(i64::MAX);
        add_blob.execute((&file.hash, size))?;
        add_file.execute((version, &file.path, &file.hash))?;
    }

    db.prepare(
        "INSERT INTO page_live (page_id, version_id) VALUES (?1, ?2)
         ON CONFLICT (page_id) DO UPDATE SET version_id = excluded.version_id",
    )?
    .execute((page, version))?;
    db.prepare(
        "DELETE FROM page_versions
         WHERE page_id = ?1 AND id <> ?2
           AND id NOT IN (SELECT id FROM page_versions WHERE page_id = ?1
                          ORDER BY number DESC LIMIT ?3)",
    )?
    .execute((page, version, KEEP_VERSIONS))?;
    let unused = remove_unused_contents(db)?;
    Ok((number, unused))
}

fn page_file(
    db: &Connection,
    store: &super::store::FileStore,
    version: VersionId,
    path: &str,
) -> rusqlite::Result<Option<SiteFile>> {
    db.prepare(
        "SELECT f.hash, b.size, b.data FROM page_files f JOIN site_blobs b ON b.hash = f.hash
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

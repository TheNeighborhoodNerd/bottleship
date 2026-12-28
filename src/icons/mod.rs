//! Pictures for sidebar items (step 24, s47): app icons from selfh.st and
//! pictures an admin uploads.
//!
//! **selfh.st icons are downloaded when an admin picks one**, then kept in the
//! database, so after that they are served by Bottleship itself, work with no
//! internet, and go into backups. Bottleship ships none of them.
//!
//! What keeps the download safe:
//!
//! - Only an admin can start one, and only while the "download app icons"
//!   switch in General is on.
//! - The name is checked as `[a-z0-9-]` **and** looked up in the library's own
//!   index (`index.json`) before any address is built from it, so it can't be
//!   used to reach another address.
//! - The address always starts with the one fixed host and a pinned version
//!   of the library ([`SELFHST_REF`]).
//! - Only the **WebP** file is fetched, never SVG. Its first bytes must say
//!   WebP, and it may be at most [`MAX_ICON_BYTES`].
//! - The download itself uses [`crate::fetch`]'s TLS settings and address
//!   checks, a time limit and a size limit.
//!
//! The icons are by selfh.st (CC BY 4.0); the credit is shown in Settings,
//! Branding.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use http_body_util::Full;
use hyper::body::Bytes;
use hyper::header::{ACCEPT, CONNECTION, HOST, HeaderValue, USER_AGENT};
use rusqlite::OptionalExtension;
use tokio::net::TcpStream;

pub mod favicon;
pub mod mdi;
pub mod queue;
mod svg;
pub mod tone;

use crate::auth::{AdminSession, AuthError};
use crate::db::Db;
use crate::sidebar::slug_ok;

/// The library, pinned to one version so what is downloaded can't change
/// under Bottleship. The library has no tagged releases, so this is a commit
/// (the newest one when this was written, 2026-11-16).
pub const SELFHST_REF: &str = "de83a70dcef0cefff77f66921dec30fa89576274";
/// Where the library is served from (jsDelivr).
pub const SELFHST_HOST: &str = "cdn.jsdelivr.net";
/// The biggest icon, in bytes: 256 KB.
pub const MAX_ICON_BYTES: usize = 256 * 1024;
/// The biggest index Bottleship reads: the real one is about 0.9 MB.
const MAX_INDEX_BYTES: usize = 4 * 1024 * 1024;
/// The longest wait for one download.
const WAIT: Duration = Duration::from_secs(20);
/// How long [`Icons::find`] spends on the library before it turns to the app
/// itself: a firewall that drops outgoing traffic answers nothing at all, and
/// the app's own favicon must still get its turn.
const LIBRARY_WAIT: Duration = Duration::from_secs(6);
/// Most search results shown.
pub const MAX_RESULTS: usize = 30;

/// One icon in the library's index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub slug: String,
    pub name: String,
}

/// Why an icon was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconProblem {
    /// An admin switched downloads off.
    DownloadsOff,
    /// The name isn't written the way selfh.st names are.
    BadName,
    /// The library doesn't have an icon by that name.
    NotInLibrary,
    /// The download didn't work (no internet, no answer, a bad answer).
    Unreachable,
    /// It isn't a WebP picture, or it is too big.
    NotUsable,
    /// An uploaded picture that isn't PNG or WebP, or is too big.
    BadUpload,
    /// A picture's web address that can't be used: not `https://`, not the
    /// usual port, or with a `?`, `#` or a name and password in it.
    BadAddress,
    /// What the web address gave isn't a PNG or WebP picture of 256 KB or less.
    AddressNotAPicture,
    /// Nothing could be fetched from the web address: not on the internet,
    /// no answer, or refused (this machine and the home network never are).
    AddressUnreachable,
    /// A website's address that can't be read (`http://` or `https://`, a
    /// name, a port and a plain path).
    BadWebsite,
    /// The website gave no icon Bottleship can use (#512).
    NoWebsiteIcon,
}

/// What a look in the library for an app's icon came to.
enum InLibrary {
    /// Kept now; its word.
    Found(String),
    NotThere,
    /// No answer: asking again would only wait again.
    Unreachable,
}

/// Where Bottleship gets a file from the library: a path (`/gh/selfhst/...`)
/// in, the body (cut at `max` bytes) out. Real downloads use [`Fetch::Real`];
/// tests use [`Fetch::Fake`] and never touch the network.
#[derive(Clone)]
pub enum Fetch {
    Real,
    Fake(Arc<FakeFetch>),
}

/// A stand-in for the network: gets the path asked for.
pub type FakeFetch = dyn Fn(&str) -> Option<Vec<u8>> + Send + Sync;

type Waiting<'a> = Pin<Box<dyn Future<Output = Option<Vec<u8>>> + Send + 'a>>;

impl Fetch {
    fn get<'a>(&'a self, path: &'a str, max: usize) -> Waiting<'a> {
        Box::pin(async move {
            match self {
                Self::Fake(fake) => fake(path).filter(|body| body.len() <= max),
                Self::Real => real_get(path, max).await,
            }
        })
    }
}

async fn real_get(path: &str, max: usize) -> Option<Vec<u8>> {
    let asked = async {
        let places = crate::fetch::vet(SELFHST_HOST, 443).await.ok()?;
        let tcp = TcpStream::connect(&places[..]).await.ok()?;
        let config = crate::fetch::https_config().ok()?;
        let name = rustls_pki_types::ServerName::try_from(SELFHST_HOST).ok()?;
        let stream = tokio_rustls::TlsConnector::from(config)
            .connect(name, tcp)
            .await
            .ok()?;
        let request = hyper::Request::builder()
            .method(hyper::Method::GET)
            .uri(path.parse::<hyper::Uri>().ok()?)
            .header(HOST, HeaderValue::from_static(SELFHST_HOST))
            .header(CONNECTION, "close")
            .header(ACCEPT, "*/*")
            .header(
                USER_AGENT,
                HeaderValue::from_str(&format!("Bottleship/{}", crate::VERSION)).ok()?,
            )
            .body(Full::new(Bytes::new()))
            .ok()?;
        let (status, body) = crate::fetch::exchange(stream, request, max).await.ok()?;
        answered(status, body.map(|body| body.to_vec()))
    };
    tokio::time::timeout(WAIT, asked).await.ok().flatten()
}

/// What the library's answer gives. A file that isn't there, or is too big,
/// comes back empty and not as silence: the library can be reached, so it is
/// asked for the next one.
fn answered(status: u16, body: Option<Vec<u8>>) -> Option<Vec<u8>> {
    match (status, body) {
        (200, Some(body)) => Some(body),
        (200 | 404, _) => Some(Vec::new()),
        _ => None,
    }
}

/// The path of the library's index.
fn index_path() -> String {
    format!("/gh/selfhst/icons@{SELFHST_REF}/index.json")
}

/// The path of one icon's WebP file. Only call it with a name that passed
/// [`slug_ok`] and is in the index.
fn webp_path(slug: &str) -> String {
    format!("/gh/selfhst/icons@{SELFHST_REF}/webp/{slug}.webp")
}

/// Reads the library's index: every icon that has a WebP file and a name that
/// is safe to use in an address.
pub fn read_index(body: &[u8]) -> Option<Vec<Listed>> {
    #[derive(serde::Deserialize)]
    struct Item {
        #[serde(rename = "Name")]
        name: String,
        #[serde(rename = "Reference")]
        reference: String,
        #[serde(rename = "WebP", default)]
        webp: String,
    }
    let items: Vec<Item> = serde_json::from_slice(body).ok()?;
    Some(
        items
            .into_iter()
            .filter(|item| item.webp == "Yes" && slug_ok(&item.reference))
            .map(|item| Listed {
                slug: item.reference,
                name: item.name,
            })
            .collect(),
    )
}

/// Is this a WebP picture (by its first bytes) of a size we take?
pub fn webp_ok(bytes: &[u8]) -> bool {
    bytes.len() >= 12
        && bytes.len() <= MAX_ICON_BYTES
        && bytes.starts_with(b"RIFF")
        && bytes.get(8..12) == Some(b"WEBP")
}

/// An icon, as served.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    pub content_type: String,
    pub data: Vec<u8>,
}

/// The names this icon may have in the library, best first: from the
/// address of an icon another dashboard showed, else from the app's name.
pub fn names_for(address: &str, app: &str) -> Vec<String> {
    let file = address
        .split(['?', '#'])
        .next()
        .and_then(|address| address.rsplit('/').next())
        .and_then(|file| file.rsplit_once('.').map(|(name, _)| name))
        .unwrap_or("")
        .to_lowercase();
    // The same icon for dark or light pages has its own name there.
    let plain = file
        .strip_suffix("-dark")
        .or_else(|| file.strip_suffix("-light"))
        .unwrap_or(&file)
        .to_string();
    let mut names = Vec::new();
    for name in [plain, file, crate::content::slugify(app)] {
        if slug_ok(&name) && !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// How long a previewed icon is kept in memory.
const PREVIEW_KEPT: Duration = Duration::from_secs(30 * 60);
/// The most previewed icons, and the most bytes of them, held at once.
const PREVIEW_MOST: usize = 120;
const PREVIEW_MOST_BYTES: usize = 8 * 1024 * 1024;

/// Icons fetched only to be looked at, while an admin searches. Held in
/// memory for a short time and never saved: only the icon an admin picks is
/// (by [`Icons::pick`]). Lost when Bottleship restarts, and fetched again.
#[derive(Default)]
struct Previews {
    kept: std::collections::HashMap<String, (std::time::Instant, Arc<Vec<u8>>)>,
    bytes: usize,
}

impl Previews {
    fn get(&mut self, slug: &str, now: std::time::Instant) -> Option<Arc<Vec<u8>>> {
        self.forget_old(now);
        self.kept.get(slug).map(|(_, picture)| Arc::clone(picture))
    }

    fn put(&mut self, slug: &str, picture: Vec<u8>, now: std::time::Instant) {
        self.forget_old(now);
        if let Some((_, old)) = self.kept.remove(slug) {
            self.bytes -= old.len();
        }
        self.bytes += picture.len();
        self.kept.insert(slug.to_string(), (now, Arc::new(picture)));
        // Over a limit: the oldest go first.
        while self.kept.len() > PREVIEW_MOST || self.bytes > PREVIEW_MOST_BYTES {
            let Some(oldest) = self
                .kept
                .iter()
                .min_by_key(|(_, (at, _))| *at)
                .map(|(slug, _)| slug.clone())
            else {
                break;
            };
            if let Some((_, gone)) = self.kept.remove(&oldest) {
                self.bytes -= gone.len();
            }
        }
    }

    fn forget_old(&mut self, now: std::time::Instant) {
        let before = self.kept.len();
        self.kept
            .retain(|_, (at, _)| now.saturating_duration_since(*at) < PREVIEW_KEPT);
        if self.kept.len() != before {
            self.bytes = self.kept.values().map(|(_, picture)| picture.len()).sum();
        }
    }
}

/// The most redirects followed when a picture is fetched by its address.
const MOST_REDIRECTS: usize = 3;

/// Reads a picture's web address: `https://`, a name, the usual port and a
/// plain path. A `?`, a `#` or a name and password in it is refused.
pub fn picture_address(text: &str) -> Option<crate::fetch::AppAddress> {
    let text = text.trim();
    if !text
        .get(..8)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://"))
        || text.contains(['?', '#'])
    {
        return None;
    }
    let address = crate::fetch::AppAddress::parse_connection(text)?;
    (address.secure && address.port == 443).then_some(address)
}

/// The stored icons, and the library's index.
#[derive(Clone)]
pub struct Icons {
    db: Db,
    fetch: Fetch,
    /// The index, read once and kept until Bottleship restarts.
    index: Arc<Mutex<Option<Arc<Vec<Listed>>>>>,
    /// Pictures fetched to be previewed, in memory only.
    previews: Arc<Mutex<Previews>>,
}

impl Icons {
    pub fn new(db: Db) -> Self {
        Self {
            db,
            fetch: Fetch::Real,
            index: Arc::new(Mutex::new(None)),
            previews: Arc::new(Mutex::new(Previews::default())),
        }
    }

    /// Like [`Icons::new`], but downloads come from `fetch` (no network).
    pub fn for_tests(db: Db, fetch: Arc<FakeFetch>) -> Self {
        Self {
            fetch: Fetch::Fake(fetch),
            ..Self::new(db)
        }
    }

    /// The library's index, downloaded the first time it is needed.
    pub async fn library(&self) -> Result<Arc<Vec<Listed>>, IconProblem> {
        if let Ok(kept) = self.index.lock()
            && let Some(index) = kept.as_ref()
        {
            return Ok(Arc::clone(index));
        }
        let body = self
            .fetch
            .get(&index_path(), MAX_INDEX_BYTES)
            .await
            .ok_or(IconProblem::Unreachable)?;
        let index = Arc::new(read_index(&body).ok_or(IconProblem::Unreachable)?);
        if let Ok(mut kept) = self.index.lock() {
            *kept = Some(Arc::clone(&index));
        }
        Ok(index)
    }

    /// Icons whose name or library name contains `query`, up to
    /// [`MAX_RESULTS`]. Downloads nothing but the index.
    pub async fn search(&self, query: &str, on: bool) -> Result<Vec<Listed>, IconProblem> {
        if !on {
            return Err(IconProblem::DownloadsOff);
        }
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let library = self.library().await?;
        Ok(library
            .iter()
            .filter(|item| item.slug.contains(&query) || item.name.to_lowercase().contains(&query))
            .take(MAX_RESULTS)
            .cloned()
            .collect())
    }

    /// The picture of the library icon `slug`, to look at while choosing.
    /// One already kept is read from the database. Any other is fetched on the
    /// admin's behalf (their browser never asks the library, so it can't tell
    /// what they searched for) and held in memory for a short time, never
    /// saved. `None` while downloads are off, or for a name the library
    /// doesn't have or a file that isn't a usable WebP picture.
    pub async fn preview(&self, slug: &str, downloads_on: bool) -> Option<Arc<Vec<u8>>> {
        self.preview_at(slug, downloads_on, std::time::Instant::now())
            .await
    }

    async fn preview_at(
        &self,
        slug: &str,
        downloads_on: bool,
        now: std::time::Instant,
    ) -> Option<Arc<Vec<u8>>> {
        if !slug_ok(slug) {
            return None;
        }
        if let Ok(Some(kept)) = self.stored("selfhst", slug).await {
            return Some(Arc::new(kept.data));
        }
        if let Ok(mut held) = self.previews.lock()
            && let Some(picture) = held.get(slug, now)
        {
            return Some(picture);
        }
        if !downloads_on {
            return None;
        }
        let library = self.library().await.ok()?;
        if !library.iter().any(|item| item.slug == slug) {
            return None;
        }
        let body = self.fetch.get(&webp_path(slug), MAX_ICON_BYTES).await?;
        if !webp_ok(&body) {
            return None;
        }
        let picture = Arc::new(body.clone());
        if let Ok(mut held) = self.previews.lock() {
            held.put(slug, body, now);
        }
        Some(picture)
    }

    /// Downloads and keeps the icon called `slug`. Does nothing for one
    /// already kept. `downloads_on` is the General setting.
    pub async fn pick(
        &self,
        _who: &AdminSession,
        slug: &str,
        downloads_on: bool,
        now: i64,
    ) -> Result<Result<(), IconProblem>, AuthError> {
        self.keep_library(slug, downloads_on, now).await
    }

    async fn keep_library(
        &self,
        slug: &str,
        downloads_on: bool,
        now: i64,
    ) -> Result<Result<(), IconProblem>, AuthError> {
        // The name is checked before any address is built from it.
        if !slug_ok(slug) {
            return Ok(Err(IconProblem::BadName));
        }
        // An icon already kept needs no download, so it can be picked
        // even while downloads are switched off.
        if self.has_selfhst(slug).await? {
            return Ok(Ok(()));
        }
        if !downloads_on {
            return Ok(Err(IconProblem::DownloadsOff));
        }
        let library = match self.library().await {
            Ok(library) => library,
            Err(problem) => return Ok(Err(problem)),
        };
        if !library.iter().any(|item| item.slug == slug) {
            return Ok(Err(IconProblem::NotInLibrary));
        }
        let Some(body) = self.fetch.get(&webp_path(slug), MAX_ICON_BYTES).await else {
            return Ok(Err(IconProblem::Unreachable));
        };
        if !webp_ok(&body) {
            return Ok(Err(IconProblem::NotUsable));
        }
        let slug = slug.to_string();
        let (word, picture) = (format!("selfhst:{slug}"), body.clone());
        self.db
            .call(move |db| {
                db.execute(
                    "INSERT OR IGNORE INTO icons (source, slug, content_type, data, added_at)
                     VALUES ('selfhst', ?1, 'image/webp', ?2, ?3)",
                    (&slug, &body, now),
                )?;
                Ok(())
            })
            .await
            .map_err(AuthError::Db)?;
        let _ = tokio::task::spawn_blocking(move || tone::look_at(&word, &picture)).await;
        Ok(Ok(()))
    }

    /// The library's icon by the first of `names` it has. With `ask` off, or
    /// once it doesn't answer, only icons already kept are looked at.
    async fn ask_library(
        &self,
        names: &[String],
        mut ask: bool,
        now: i64,
    ) -> Result<InLibrary, AuthError> {
        let asked = async {
            let mut silent = false;
            for name in names {
                match self.keep_library(name, ask, now).await? {
                    Ok(()) => {
                        let word = crate::sidebar::Icon::Selfhst(name.clone()).word();
                        return Ok(InLibrary::Found(word));
                    }
                    Err(IconProblem::Unreachable) => (ask, silent) = (false, true),
                    Err(_) => {}
                }
            }
            Ok(if silent {
                InLibrary::Unreachable
            } else {
                InLibrary::NotThere
            })
        };
        tokio::time::timeout(LIBRARY_WAIT, asked)
            .await
            .unwrap_or(Ok(InLibrary::Unreachable))
    }

    /// Finds an icon for an app that has none: the library's, by the first
    /// of `names` it has, else the app's own favicon from the first of
    /// `addresses` that gives one. Gives the kept icon's word. Nothing is
    /// fetched while downloads are off.
    pub async fn find(
        &self,
        _who: &AdminSession,
        names: &[String],
        addresses: &[String],
        downloads_on: bool,
        now: i64,
    ) -> Result<Option<String>, AuthError> {
        self.find_unasked(names, addresses, downloads_on, now).await
    }

    /// The same for [`queue`], where an app was saved but nobody waits.
    async fn find_unasked(
        &self,
        names: &[String],
        addresses: &[String],
        downloads_on: bool,
        now: i64,
    ) -> Result<Option<String>, AuthError> {
        if !downloads_on {
            return Ok(None);
        }
        if let InLibrary::Found(word) = self.ask_library(names, true, now).await? {
            return Ok(Some(word));
        }
        // With a stand-in for the network, no app is asked either.
        let ask_apps = matches!(self.fetch, Fetch::Real);
        for address in addresses
            .iter()
            .filter(|address| ask_apps && !address.is_empty())
        {
            let address = if address.contains("://") {
                address.clone()
            } else {
                ["http://", address].concat()
            };
            if let Ok(id) = self.service_icon(&address, now).await? {
                return Ok(Some(crate::sidebar::Icon::Upload(id).word()));
            }
        }
        Ok(None)
    }

    /// [`Icons::find`] for several apps, each given by its names and its
    /// address. The library is asked about every app before any app is asked
    /// for its favicon, so slow apps can't use up the time. An app not done
    /// by `until` is left without.
    pub async fn find_all(
        &self,
        who: &AdminSession,
        apps: &[(Vec<String>, String)],
        downloads_on: bool,
        until: tokio::time::Instant,
        now: i64,
    ) -> Vec<Option<String>> {
        let mut found: Vec<Option<String>> = vec![None; apps.len()];
        if !downloads_on {
            return found;
        }
        let mut ask = true;
        for (at, (names, _)) in apps.iter().enumerate() {
            let asking = self.ask_library(names, ask, now);
            match tokio::time::timeout_at(until, asking).await {
                Ok(Ok(InLibrary::Found(word))) => found[at] = Some(word),
                Ok(Ok(InLibrary::NotThere)) => {}
                Ok(Ok(InLibrary::Unreachable)) => ask = false,
                Ok(Err(error)) => crate::web::log_problem(&error),
                Err(_) => return found,
            }
        }
        for (at, (_, address)) in apps.iter().enumerate() {
            if found[at].is_some() {
                continue;
            }
            let finding = self.find(who, &[], std::slice::from_ref(address), downloads_on, now);
            match tokio::time::timeout_at(until, finding).await {
                Ok(Ok(word)) => found[at] = word,
                Ok(Err(error)) => crate::web::log_problem(&error),
                Err(_) => return found,
            }
        }
        found
    }

    /// Keeps an uploaded PNG or WebP picture. Gives its number.
    pub async fn upload(
        &self,
        _who: &AdminSession,
        bytes: Vec<u8>,
        now: i64,
    ) -> Result<Result<i64, IconProblem>, AuthError> {
        self.keep_upload(bytes, now).await
    }

    async fn keep_upload(
        &self,
        bytes: Vec<u8>,
        now: i64,
    ) -> Result<Result<i64, IconProblem>, AuthError> {
        let kind = match crate::content::picture_kind(&bytes) {
            Some(kind @ ("image/png" | "image/webp")) if bytes.len() <= MAX_ICON_BYTES => kind,
            _ => return Ok(Err(IconProblem::BadUpload)),
        };
        let picture = bytes.clone();
        let id = self
            .db
            .call(move |db| {
                db.execute(
                    "INSERT INTO icons (source, content_type, data, added_at)
                     VALUES ('upload', ?1, ?2, ?3)",
                    (kind, &bytes, now),
                )?;
                Ok(db.last_insert_rowid())
            })
            .await
            .map_err(AuthError::Db)?;
        let word = format!("upload:{id}");
        let _ = tokio::task::spawn_blocking(move || tone::look_at(&word, &picture)).await;
        Ok(Ok(id))
    }

    /// Downloads a PNG or WebP picture from its web address and keeps it as
    /// an upload, for an admin who gave the address. Only `https://`, on the
    /// usual port, from a service on the internet: an address at home, on
    /// this machine or reserved is refused, judged on the addresses
    /// connected to, like every redirect it follows (at most
    /// [`MOST_REDIRECTS`]). Like the library's, it only runs while downloads
    /// are switched on in General.
    pub async fn from_address(
        &self,
        who: &AdminSession,
        address: &str,
        downloads_on: bool,
        now: i64,
    ) -> Result<Result<i64, IconProblem>, AuthError> {
        if !downloads_on {
            return Ok(Err(IconProblem::DownloadsOff));
        }
        let Some(mut at) = picture_address(address) else {
            return Ok(Err(IconProblem::BadAddress));
        };
        let mut path = String::new();
        let mut hops = 0;
        let body = loop {
            let Ok(got) = crate::fetch::download_public(&at, &path, MAX_ICON_BYTES, WAIT).await
            else {
                return Ok(Err(IconProblem::AddressUnreachable));
            };
            let (status, location, body) = (got.status, got.location, got.body);
            match (status, location) {
                (301 | 302 | 303 | 307 | 308, Some(location)) if hops < MOST_REDIRECTS => {
                    let Some((scheme, rest)) = location.split_once("://") else {
                        return Ok(Err(IconProblem::AddressUnreachable));
                    };
                    let host = rest.split(['/', '?']).next().unwrap_or_default();
                    let next = picture_address(&["https://", host].concat());
                    let (true, Some(next)) = (scheme == "https", next) else {
                        return Ok(Err(IconProblem::AddressUnreachable));
                    };
                    path = rest[host.len()..].to_string();
                    at = next;
                    hops += 1;
                }
                (200, _) => match body {
                    Some(body) => break body,
                    // Cut off: bigger than an icon may be.
                    None => return Ok(Err(IconProblem::AddressNotAPicture)),
                },
                _ => return Ok(Err(IconProblem::AddressUnreachable)),
            }
        };
        match self.upload(who, body, now).await? {
            Err(IconProblem::BadUpload) => Ok(Err(IconProblem::AddressNotAPicture)),
            other => Ok(other),
        }
    }

    async fn has_selfhst(&self, slug: &str) -> Result<bool, AuthError> {
        let slug = slug.to_string();
        self.db
            .read(move |db| {
                db.prepare(
                    "SELECT EXISTS (SELECT 1 FROM icons WHERE source = 'selfhst' AND slug = ?1)",
                )?
                .query_row([slug], |row| row.get(0))
            })
            .await
            .map_err(AuthError::Db)
    }

    /// A kept icon for `source` (`selfhst` with a name, or `upload` with a
    /// number).
    pub async fn stored(&self, source: &str, key: &str) -> Result<Option<Stored>, AuthError> {
        let (source, key) = (source.to_string(), key.to_string());
        self.db
            .read(move |db| {
                let query = match source.as_str() {
                    "selfhst" => {
                        "SELECT content_type, data FROM icons WHERE source = 'selfhst' AND slug = ?1"
                    }
                    "upload" => {
                        "SELECT content_type, data FROM icons WHERE source = 'upload' AND id = ?1"
                    }
                    _ => return Ok(None),
                };
                db.prepare(query)?
                    .query_row([key], |row| {
                        Ok(Stored {
                            content_type: row.get(0)?,
                            data: row.get(1)?,
                        })
                    })
                    .optional()
            })
            .await
            .map_err(AuthError::Db)
    }

    /// The kept icons, as `(icon word, label)`, for the picker: downloaded
    /// ones by name, uploads by number.
    pub async fn kept(&self) -> Result<Vec<(String, String)>, AuthError> {
        self.db
            .read(|db| {
                let mut statement =
                    db.prepare("SELECT source, slug, id FROM icons ORDER BY source, slug, id")?;
                let rows = statement
                    .query_map([], |row| {
                        let source: String = row.get(0)?;
                        let slug: Option<String> = row.get(1)?;
                        let id: i64 = row.get(2)?;
                        Ok(match (source.as_str(), slug) {
                            ("selfhst", Some(slug)) => (format!("selfhst:{slug}"), slug),
                            _ => (format!("upload:{id}"), format!("#{id}")),
                        })
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(rows)
            })
            .await
            .map_err(AuthError::Db)
    }
}

/// The selfh.st icons already kept (downloaded once by an admin): a container's `icon`
/// label (C6, Dozzle's `dev.dozzle.icon`) is drawn only when it names one of these, so a
/// label never makes Bottleship fetch anything.
pub fn kept_selfhst(
    db: &rusqlite::Connection,
) -> rusqlite::Result<std::collections::HashSet<String>> {
    let mut statement = db.prepare("SELECT slug FROM icons WHERE source = 'selfhst'")?;
    let slugs = statement.query_map([], |row| row.get::<_, String>(0))?;
    slugs.collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// The tests that add apps go through [`Icons::find`]: with a stand-in
    /// for the network it must not ask the app for its favicon either.
    #[tokio::test]
    async fn a_stand_in_network_asks_no_app_for_its_favicon() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());
        let (icons, _dir) = icons_with(|_| None).await;
        let admin = admin_of(&icons).await;
        let found = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            icons.find(&admin, &[], &[address], true, 5),
        )
        .await;
        assert!(
            listener.accept().is_err(),
            "something connected to the app's address"
        );
        assert_eq!(found.unwrap().unwrap(), None);
    }

    #[test]
    fn a_missing_picture_is_not_a_silent_library() {
        assert_eq!(answered(404, Some(b"not found".to_vec())), Some(Vec::new()));
        assert_eq!(answered(200, None), Some(Vec::new()));
        assert_eq!(answered(503, Some(Vec::new())), None);
        assert!(!webp_ok(&[]) && read_index(&[]).is_none());
    }

    /// A library that doesn't answer is asked once, not once for every name
    /// and app, so the time is left for the apps' own favicons.
    #[tokio::test]
    async fn a_library_that_does_not_answer_is_asked_once() {
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        let (icons, _dir) = icons_with(move |_| {
            count.fetch_add(1, Ordering::SeqCst);
            None
        })
        .await;
        let admin = admin_of(&icons).await;
        let names = ["plex".to_string(), "sonarr".to_string()];
        let found = icons.find(&admin, &names, &[], true, 5).await.unwrap();
        assert_eq!(found, None);
        assert_eq!(asked.swap(0, Ordering::SeqCst), 1);
        let apps = [
            (names.to_vec(), String::new()),
            (vec!["radarr".to_string()], String::new()),
        ];
        let until = tokio::time::Instant::now() + Duration::from_secs(5);
        let found = icons.find_all(&admin, &apps, true, until, 5).await;
        assert_eq!(found, [None, None]);
        assert_eq!(asked.load(Ordering::SeqCst), 1);
    }

    const INDEX: &str = r#"[
        {"Name":"Plex","Reference":"plex","SVG":"Yes","PNG":"Yes","WebP":"Yes"},
        {"Name":"Evil","Reference":"../evil","SVG":"Yes","PNG":"Yes","WebP":"Yes"},
        {"Name":"No Webp","Reference":"nowebp","SVG":"Yes","PNG":"Yes","WebP":"No"},
        {"Name":"Big","Reference":"big","SVG":"Yes","PNG":"Yes","WebP":"Yes"}
    ]"#;

    fn good_webp() -> Vec<u8> {
        let mut bytes = b"RIFF\x10\0\0\0WEBPVP8 ".to_vec();
        bytes.extend_from_slice(&[0; 32]);
        bytes
    }

    #[test]
    fn the_index_keeps_only_usable_names() {
        let listed = read_index(INDEX.as_bytes()).unwrap();
        let slugs: Vec<&str> = listed.iter().map(|item| item.slug.as_str()).collect();
        assert_eq!(slugs, ["plex", "big"]);
        assert!(read_index(b"not json").is_none());
    }

    #[test]
    fn only_real_small_webp_files_pass() {
        assert!(webp_ok(&good_webp()));
        assert!(!webp_ok(
            b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>"
        ));
        assert!(!webp_ok(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"));
        let mut big = good_webp();
        big.resize(MAX_ICON_BYTES + 1, 0);
        assert!(!webp_ok(&big));
        assert!(!webp_ok(b""));
    }

    #[test]
    fn the_address_is_always_the_pinned_library() {
        assert_eq!(
            webp_path("plex"),
            format!("/gh/selfhst/icons@{SELFHST_REF}/webp/plex.webp")
        );
        assert!(SELFHST_REF.len() == 40 && SELFHST_REF.bytes().all(|b| b.is_ascii_hexdigit()));
    }

    pub(super) async fn icons_with(
        fetch: impl Fn(&str) -> Option<Vec<u8>> + Send + Sync + 'static,
    ) -> (Icons, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::db::open(&crate::config::Config::with_data_dir(dir.path()))
            .await
            .unwrap();
        (Icons::for_tests(db, Arc::new(fetch)), dir)
    }

    #[tokio::test]
    async fn a_failed_download_gives_no_icon_and_a_later_try_gets_it() {
        let up = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let reachable = up.clone();
        let (icons, _dir) = icons_with(move |path| {
            if !reachable.load(std::sync::atomic::Ordering::SeqCst) {
                return None;
            }
            if path.ends_with("index.json") {
                return Some(INDEX.as_bytes().to_vec());
            }
            Some(good_webp())
        })
        .await;
        let admin = admin_of(&icons).await;
        let names = names_for("", "Plex");

        let missed = icons.find(&admin, &names, &[], true, 1).await.unwrap();
        assert_eq!(missed, None);
        up.store(true, std::sync::atomic::Ordering::SeqCst);
        // Off: nothing is fetched, though it could be.
        let off = icons.find(&admin, &names, &[], false, 2).await.unwrap();
        assert_eq!(off, None);
        let got = icons.find(&admin, &names, &[], true, 3).await.unwrap();
        assert_eq!(got.as_deref(), Some("selfhst:plex"));
    }

    #[tokio::test]
    async fn searching_finds_names_and_stops_when_downloads_are_off() {
        let (icons, _dir) = icons_with(|path| {
            path.ends_with("index.json")
                .then(|| INDEX.as_bytes().to_vec())
        })
        .await;
        let found = icons.search("ple", true).await.unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].slug, "plex");
        assert!(icons.search("", true).await.unwrap().is_empty());
        assert_eq!(
            icons.search("plex", false).await,
            Err(IconProblem::DownloadsOff)
        );
    }

    pub(super) async fn admin_of(icons: &Icons) -> AdminSession {
        let auth =
            crate::auth::Auth::new(icons.db.clone(), crate::auth::SecretKey::random().unwrap());
        auth.create_first_admin("Sam", "correct horse battery", 1_800_000_000)
            .await
            .unwrap();
        let crate::auth::LoginOutcome::LoggedIn(done) = auth
            .start_login(
                "Sam",
                "correct horse battery",
                "192.168.1.20".parse().unwrap(),
                1_800_000_000,
            )
            .await
            .unwrap()
        else {
            panic!("expected to be signed in");
        };
        match done.session {
            crate::auth::Session::Admin(admin) => admin,
            other => panic!("expected an admin, got {other:?}"),
        }
    }

    #[test]
    fn only_a_plain_https_address_on_the_usual_port_is_a_picture_address() {
        let ok = picture_address(" https://example.com/icons/app.png ").unwrap();
        assert_eq!(
            (ok.host.as_str(), ok.port, ok.base.as_str()),
            ("example.com", 443, "/icons/app.png")
        );
        for refused in [
            "http://example.com/app.png",
            "https://example.com:8443/app.png",
            "https://example.com/app.png?v=2",
            "https://example.com/app.png#top",
            "https://user:pass@example.com/app.png",
            "ftp://example.com/app.png",
            "example.com/app.png",
            "",
        ] {
            assert!(picture_address(refused).is_none(), "{refused}");
        }
    }

    #[tokio::test]
    async fn an_address_is_only_fetched_while_downloads_are_on_and_never_from_this_machine() {
        let (icons, _dir) = icons_with(|_| None).await;
        let admin = admin_of(&icons).await;
        assert_eq!(
            icons
                .from_address(&admin, "https://example.com/a.png", false, 5)
                .await
                .unwrap(),
            Err(IconProblem::DownloadsOff)
        );
        assert_eq!(
            icons
                .from_address(&admin, "http://example.com/a.png", true, 5)
                .await
                .unwrap(),
            Err(IconProblem::BadAddress)
        );
        // This machine and the home network are refused before anything is sent.
        for local in [
            "https://127.0.0.1/a.png",
            "https://localhost/a.png",
            "https://[::1]/a.png",
        ] {
            assert_eq!(
                icons.from_address(&admin, local, true, 5).await.unwrap(),
                Err(IconProblem::AddressUnreachable),
                "{local}"
            );
        }
        let kept: i64 = icons
            .db
            .read(|db| db.query_row("SELECT COUNT(*) FROM icons", [], |row| row.get(0)))
            .await
            .unwrap();
        assert_eq!(kept, 0);
    }

    #[tokio::test]
    async fn a_preview_is_fetched_once_held_in_memory_and_never_saved() {
        let asked = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&asked);
        let (icons, _dir) = icons_with(move |path| {
            if path.ends_with("index.json") {
                return Some(INDEX.as_bytes().to_vec());
            }
            counter.fetch_add(1, Ordering::SeqCst);
            path.ends_with("plex.webp").then(good_webp)
        })
        .await;
        let begun = std::time::Instant::now();
        let first = icons.preview_at("plex", true, begun).await.unwrap();
        assert_eq!(*first, good_webp());
        // Again: from memory, with no second fetch, even with downloads off.
        assert!(icons.preview_at("plex", false, begun).await.is_some());
        assert_eq!(asked.load(Ordering::SeqCst), 1);
        // Nothing was saved.
        let saved: i64 = icons
            .db
            .read(|db| db.query_row("SELECT COUNT(*) FROM icons", [], |row| row.get(0)))
            .await
            .unwrap();
        assert_eq!(saved, 0);
        // Past its time it is forgotten, and with downloads off not fetched again.
        let later = begun + PREVIEW_KEPT + Duration::from_secs(1);
        assert!(icons.preview_at("plex", false, later).await.is_none());
        assert!(icons.preview_at("plex", true, later).await.is_some());
        assert_eq!(asked.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn a_preview_needs_a_real_library_name_and_a_usable_picture() {
        let asked = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&asked);
        let (icons, _dir) = icons_with(move |path| {
            if path.ends_with("index.json") {
                return Some(INDEX.as_bytes().to_vec());
            }
            counter.fetch_add(1, Ordering::SeqCst);
            Some(b"<svg></svg>".to_vec())
        })
        .await;
        for refused in ["../evil", "Plex Plus", "", "not-in-the-library"] {
            assert!(icons.preview(refused, true).await.is_none(), "{refused}");
        }
        assert_eq!(asked.load(Ordering::SeqCst), 0);
        // In the library, but what came back isn't a WebP picture.
        assert!(icons.preview("plex", true).await.is_none());
        assert_eq!(asked.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn held_previews_stay_within_their_limits() {
        let mut held = Previews::default();
        let begun = std::time::Instant::now();
        for number in 0..(PREVIEW_MOST + 10) {
            held.put(
                &format!("icon-{number}"),
                vec![0; 10],
                begun + Duration::from_millis(number as u64),
            );
        }
        assert_eq!(held.kept.len(), PREVIEW_MOST);
        assert!(held.get("icon-0", begun).is_none(), "the oldest went first");
        assert!(
            held.get(&format!("icon-{}", PREVIEW_MOST + 9), begun)
                .is_some()
        );
        // Big ones: the byte limit holds too.
        let mut held = Previews::default();
        for number in 0..40 {
            held.put(
                &format!("big-{number}"),
                vec![0; MAX_ICON_BYTES],
                begun + Duration::from_millis(number),
            );
        }
        assert!(held.bytes <= PREVIEW_MOST_BYTES);
        assert_eq!(
            held.bytes,
            held.kept.values().map(|(_, p)| p.len()).sum::<usize>()
        );
    }

    #[tokio::test]
    async fn a_bad_name_is_refused_before_any_fetch() {
        let asked = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&asked);
        let (icons, _dir) = icons_with(move |_| {
            counter.fetch_add(1, Ordering::SeqCst);
            None
        })
        .await;
        let admin = admin_of(&icons).await;
        for name in [
            "../etc/passwd",
            "Plex",
            "a/b",
            "a b",
            "",
            "plex.webp",
            "a?b=c",
        ] {
            assert!(!slug_ok(name), "{name:?}");
            assert_eq!(
                icons.pick(&admin, name, true, 1).await.unwrap(),
                Err(IconProblem::BadName),
                "{name:?}"
            );
        }
        assert_eq!(asked.load(Ordering::SeqCst), 0, "nothing may be fetched");
    }

    #[test]
    fn another_dashboards_icon_address_gives_its_name_here() {
        let names = |address, app| names_for(address, app);
        assert_eq!(
            names(
                "https://cdn.jsdelivr.net/gh/homarr-labs/dashboard-icons@master/svg/home-assistant.svg",
                "HA"
            ),
            ["home-assistant", "ha"]
        );
        assert_eq!(
            names("https://x/svg/cliparr-dark.svg?v=2", "Cliparr"),
            ["cliparr", "cliparr-dark"]
        );
        assert_eq!(names("", "Uptime Kuma"), ["uptime-kuma"]);
        assert_eq!(names("/api/user-medias/abc", "Plex"), ["plex"]);
        // Never anything but a plain name.
        for odd in [
            "https://x/../../etc.svg",
            "https://x/a%2fb.svg",
            "https://x/<b>.svg",
        ] {
            for name in names(odd, "") {
                assert!(slug_ok(&name), "{odd}: {name}");
            }
        }
    }

    #[tokio::test]
    async fn a_kept_icon_can_be_picked_while_downloads_are_off() {
        let asked = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&asked);
        let (icons, _dir) = icons_with(move |path| {
            counter.fetch_add(1, Ordering::SeqCst);
            if path.ends_with("index.json") {
                Some(INDEX.as_bytes().to_vec())
            } else {
                Some(good_webp())
            }
        })
        .await;
        let admin = admin_of(&icons).await;
        assert_eq!(
            icons.pick(&admin, "plex", false, 1).await.unwrap(),
            Err(IconProblem::DownloadsOff),
            "not kept yet, so it needs a download"
        );
        assert_eq!(asked.load(Ordering::SeqCst), 0);
        icons.pick(&admin, "plex", true, 1).await.unwrap().unwrap();
        let fetched = asked.load(Ordering::SeqCst);
        assert_eq!(
            icons.pick(&admin, "plex", false, 2).await.unwrap(),
            Ok(()),
            "a kept icon needs no download"
        );
        assert_eq!(asked.load(Ordering::SeqCst), fetched);
    }
}

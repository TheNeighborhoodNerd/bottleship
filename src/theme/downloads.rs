//! Themes to download (0.0.6): the signed list, and getting one from it.
//!
//! `themes.json` names every theme on offer, each version's files with their
//! size and SHA-256, and `themes.json.sig` is its Ed25519 signature, as for
//! the plugin library ([`crate::library`], whose signature check, https-only
//! downloads and guard against an older list are used here). Whoever serves
//! the files never has to be trusted: nothing in the list is read before its
//! signature fits, no file is used before its hash fits, and a theme still
//! has to pass every check of [`super::scene_package`].
//!
//! Bottleship only asks for files. It sends nothing about itself.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde::Deserialize;
use sha2::Digest;

use super::manifest::{DESCRIPTION_MAX, NAME_MAX, is_key};
use super::scene::is_webp;
use super::scene_package::{self, ScenePackage};
use crate::db::Db;
use crate::library::{self, Library, LibraryRefused};

const LIST: &str = "themes.json";
const SIGNATURE: &str = "themes.json.sig";
/// The list's format this Bottleship reads.
const FORMAT: u32 = 1;
const MAX_LIST_BYTES: usize = 1024 * 1024;
const MAX_THEMES: usize = 1000;
const MAX_VERSIONS: usize = 50;
const MAX_PREVIEWS: usize = 40;
const MAX_LICENCE_BYTES: usize = 64 * 1024;
const MAX_PREVIEW_BYTES: usize = 256 * 1024;
/// The settings row holding the highest list number seen from Bottleship's
/// own list. A list of the owner's own has a row per key, so its numbers
/// never make Bottleship's look old.
const SERIAL_SETTING: &str = "themes_serial";

/// The signed list.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct List {
    pub format: u32,
    /// Goes up with every list published.
    pub serial: u64,
    pub made: String,
    pub themes: Vec<Theme>,
}

/// One theme on offer.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Theme {
    pub key: String,
    pub name: String,
    pub description: String,
    pub artist: String,
    pub versions: Vec<Version>,
}

/// One version of a theme. Its files never change once published.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Version {
    pub version: String,
    /// The oldest Bottleship it works with.
    pub needs: String,
    pub published: String,
    /// The package's name, next to the list.
    pub file: String,
    pub bytes: usize,
    pub sha256: String,
    /// The licence's short name.
    pub licence: String,
    pub licence_file: File,
    pub previews: Vec<Preview>,
}

/// A file next to the list.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct File {
    pub file: String,
    pub bytes: usize,
    pub sha256: String,
}

/// A picture of the theme in one of its colour sets.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preview {
    pub name: String,
    pub file: String,
    pub bytes: usize,
    pub sha256: String,
}

/// Why a theme, or the list, couldn't be got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// The list or a file of it, as for the plugin library.
    Files(LibraryRefused),
    /// Every version of it needs a newer Bottleship; holds the oldest one
    /// that would do.
    NeedsNewer(String),
    /// The package isn't one Bottleship can use, and why.
    Package(Vec<String>),
    /// The package calls itself something else than the list does.
    NotAsListed,
    /// The database would not note the list's number, and why.
    NotSaved(String),
}

impl Refused {
    /// What the server's log should say about it, where the page's own words
    /// leave the reason out.
    #[must_use]
    pub fn detail(&self) -> Option<String> {
        let why = match self {
            Self::Files(LibraryRefused::Unreachable(why)) | Self::NotSaved(why) => why.clone(),
            Self::Files(LibraryRefused::Status(status)) => format!("it answered {status}"),
            Self::Package(problems) => problems.join(" "),
            _ => return None,
        };
        Some(format!("themes: {why}"))
    }
}

impl From<LibraryRefused> for Refused {
    fn from(refused: LibraryRefused) -> Self {
        Self::Files(refused)
    }
}

impl Theme {
    /// The newest version `bottleship` (`0.0.6`) can use, whatever order the
    /// list has them in.
    #[must_use]
    pub fn newest_for(&self, bottleship: &str) -> Option<&Version> {
        self.versions
            .iter()
            .filter(|version| !library::older(bottleship, &version.needs))
            .reduce(|best, version| {
                if library::older(&best.version, &version.version) {
                    version
                } else {
                    best
                }
            })
    }

    /// The oldest Bottleship any version of it works with.
    fn needs_at_least(&self) -> String {
        self.versions
            .iter()
            .map(|version| version.needs.as_str())
            .reduce(|least, needs| {
                if library::older(needs, least) {
                    needs
                } else {
                    least
                }
            })
            .unwrap_or_default()
            .to_string()
    }
}

/// Checks the list's signature, then the list.
fn read(list: &[u8], signature: &[u8], keys: &[&str]) -> Result<List, LibraryRefused> {
    if !library::signed_by_any(list, signature, keys) {
        return Err(LibraryRefused::BadSignature);
    }
    let found: List = serde_json::from_slice(list).map_err(|_| LibraryRefused::Unreadable)?;
    let mut keys = BTreeSet::new();
    let fine = found.format == FORMAT
        && found.themes.len() <= MAX_THEMES
        && is_date(&found.made)
        && found
            .themes
            .iter()
            .all(|theme| keys.insert(&theme.key) && theme_fits(theme));
    if fine {
        Ok(found)
    } else {
        Err(LibraryRefused::Unreadable)
    }
}

fn is_line(text: &str, max: usize) -> bool {
    !text.trim().is_empty() && text.chars().count() <= max && !text.chars().any(char::is_control)
}

/// `2026-12-24`.
fn is_date(text: &str) -> bool {
    text.len() == 10
        && text.bytes().enumerate().all(|(at, byte)| match at {
            4 | 7 => byte == b'-',
            _ => byte.is_ascii_digit(),
        })
}

fn file_fits(file: &str, ending: &str, bytes: usize, max: usize, sha256: &str) -> bool {
    file.len() <= 120
        && file
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        && !file.contains("..")
        && file.ends_with(ending)
        && (1..=max).contains(&bytes)
        && sha256.len() == 64
        && sha256
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn theme_fits(theme: &Theme) -> bool {
    let mut versions = BTreeSet::new();
    is_key(&theme.key)
        && is_line(&theme.name, NAME_MAX)
        && theme.description.chars().count() <= DESCRIPTION_MAX
        && !theme.description.chars().any(char::is_control)
        && is_line(&theme.artist, scene_package::MAX_CREDIT)
        && (1..=MAX_VERSIONS).contains(&theme.versions.len())
        && theme
            .versions
            .iter()
            .all(|version| versions.insert(&version.version) && version_fits(version))
}

fn version_fits(version: &Version) -> bool {
    let licence = &version.licence_file;
    scene_package::is_version(&version.version)
        && scene_package::is_version(&version.needs)
        && is_date(&version.published)
        && is_line(&version.licence, scene_package::MAX_CREDIT)
        && file_fits(
            &version.file,
            ".zip",
            version.bytes,
            scene_package::MAX_BYTES,
            &version.sha256,
        )
        && file_fits(
            &licence.file,
            ".txt",
            licence.bytes,
            MAX_LICENCE_BYTES,
            &licence.sha256,
        )
        && version.previews.len() <= MAX_PREVIEWS
        && version.previews.iter().all(|preview| {
            is_line(&preview.name, NAME_MAX)
                && file_fits(
                    &preview.file,
                    ".webp",
                    preview.bytes,
                    MAX_PREVIEW_BYTES,
                    &preview.sha256,
                )
        })
}

/// Where the themes are, and the keys their list is checked with.
#[derive(Debug, Clone)]
pub struct Downloads {
    files: Library,
    /// Where this list's highest number is kept.
    serial: String,
    /// Shared by every request, so a page with ten pictures asks once.
    seen: Arc<Mutex<Seen>>,
    /// Held while the list is asked for, so requests at once ask once.
    asking: Arc<tokio::sync::Mutex<()>>,
}

/// One asking of the site for its list.
#[derive(Debug)]
struct Asked {
    at: Instant,
    /// Why it gave no list.
    failed: Option<Refused>,
}

/// What a page of themes has to show.
#[derive(Debug, Clone)]
pub struct Shown {
    /// The last list that passed the checks; `None` when none has.
    pub list: Option<Arc<List>>,
    /// When that list was got (Unix seconds).
    pub got: Option<i64>,
    /// Why asking the last time gave no list.
    pub failed: Option<Refused>,
}

/// What was fetched a moment ago. Only checked things are kept.
#[derive(Debug, Default)]
struct Seen {
    /// The last list that passed the checks, and when (Unix seconds).
    list: Option<(i64, Arc<List>)>,
    /// The last time the site was asked for the list.
    asked: Option<Asked>,
    /// Licences and pictures by their SHA-256.
    files: BTreeMap<String, Vec<u8>>,
}

/// Where Bottleship's own themes are. The only place this address is named:
/// the pages take the site's name from [`Downloads::site`].
const ADDRESS: &str = "https://bottleship.tech/themes";
/// The keys their list may be signed with: the owner's (2026-12-25), whose
/// private half stays on their own computer.
const KEYS: &[&str] = &["NzAjdmR2Uhe3s5JWglPormJBONJg-5dA6WYAwVm9N9s"];
/// How soon after asking the site may be asked again, so a page's pictures
/// and quick reloads don't ask over and over.
const ASK_GAP: Duration = Duration::from_secs(5);
/// How long "Get more themes" waits for the answer when it has a list to
/// show already.
const KEPT_WAIT: Duration = Duration::from_secs(2);
/// How long the list, its signature, a licence or a picture may take: well
/// inside a page's own time limit, so a site that is away is said to be.
const SMALL_WAIT: Duration = Duration::from_secs(15);
/// How long a theme itself (up to 10 MB) may take on a slow line.
pub const THEME_WAIT: Duration = Duration::from_secs(5 * 60);
/// The most small files kept (at most 256 KB each).
const FILES_KEPT: usize = 64;

impl Downloads {
    /// Themes at `address`, their list signed with any one of `public_keys`.
    #[must_use]
    pub fn new(address: &str, public_keys: &[&str]) -> Self {
        let key = public_keys.first().copied().unwrap_or_default();
        Self {
            files: Library::with_keys(address, public_keys),
            serial: [SERIAL_SETTING, ":", key].concat(),
            seen: Arc::default(),
            asking: Arc::default(),
        }
    }

    /// Bottleship's own themes, or the ones at `address` signed with `key`
    /// (settings). A list of one's own takes both: with only one of them
    /// set, this is `None`.
    #[must_use]
    pub fn configured(address: Option<&str>, key: Option<&str>) -> Option<Self> {
        match (address, key) {
            (Some(address), Some(key)) => Some(Self::new(address, &[key])),
            // A key alone must not have Bottleship ask its own site.
            (None, None) => {
                let mut themes = Self::new(ADDRESS, KEYS);
                themes.serial = SERIAL_SETTING.to_string();
                Some(themes)
            }
            _ => None,
        }
    }

    /// The site's name, for people: the address without `https://` and path.
    #[must_use]
    pub fn site(&self) -> &str {
        let address = self.files.address();
        let bare = address.split_once("://").map_or(address, |(_, rest)| rest);
        bare.split('/').next().unwrap_or(bare)
    }

    fn seen(&self) -> MutexGuard<'_, Seen> {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What "Get more themes" shows: asks now, unless the site was asked
    /// moments ago, and waits for a request that is already under way. With a
    /// list kept it waits only [`KEPT_WAIT`], and the request goes on behind
    /// the page. A site that can't be reached, or a list that is refused,
    /// leaves the last good one.
    pub async fn shown(&self, db: &Db) -> Shown {
        if self.kept().list.is_some() {
            // Out of time is no failure: what is kept says how the last
            // finished request went.
            let _ = tokio::time::timeout(KEPT_WAIT, self.ask(db)).await;
        } else {
            self.ask(db).await;
        }
        self.kept()
    }

    /// Asks behind a page that shows nothing of the answer, so it never waits
    /// for the site.
    pub fn ask_behind(&self, db: &Db) {
        let (themes, db) = (self.clone(), db.clone());
        tokio::spawn(async move { themes.ask(&db).await });
    }

    /// The last good list, for what belongs to a page already open (its
    /// pictures): the site is asked only when there is none.
    pub async fn recent_list(&self, db: &Db) -> Result<Arc<List>, Refused> {
        if let Some(list) = self.kept().list {
            return Ok(list);
        }
        let Shown { list, failed, .. } = self.shown(db).await;
        list.ok_or_else(|| failed.unwrap_or_else(no_answer))
    }

    fn kept(&self) -> Shown {
        let seen = self.seen();
        Shown {
            list: seen.list.as_ref().map(|(_, list)| list.clone()),
            got: seen.list.as_ref().map(|(got, _)| *got),
            failed: seen.asked.as_ref().and_then(|asked| asked.failed.clone()),
        }
    }

    /// One request at a time. It runs on its own task, so a page that is left
    /// before the answer doesn't cut it off.
    async fn ask(&self, db: &Db) {
        let one_at_a_time = self.asking.clone().lock_owned().await;
        let since = self.seen().asked.as_ref().map(|asked| asked.at.elapsed());
        if !due(since) {
            return;
        }
        let (themes, db) = (self.clone(), db.clone());
        let asking = tokio::spawn(async move {
            let _one_at_a_time = one_at_a_time;
            let got = themes.list(&db).await;
            let mut seen = themes.seen();
            let failed = match got {
                Ok(list) => {
                    seen.list = Some((crate::web::now(), Arc::new(list)));
                    None
                }
                Err(refused) => Some(refused),
            };
            seen.asked = Some(Asked {
                at: Instant::now(),
                failed,
            });
        });
        if let Err(error) = asking.await {
            crate::web::log_problem(&error.to_string());
        }
    }

    /// A small file, kept once it was checked.
    async fn small(&self, file: &str, bytes: usize, sha256: &str) -> Result<Vec<u8>, Refused> {
        if let Some(kept) = self.seen().files.get(sha256) {
            return Ok(kept.clone());
        }
        let got = self.file(file, bytes, sha256, SMALL_WAIT).await?;
        let mut seen = self.seen();
        if seen.files.len() >= FILES_KEPT {
            seen.files.clear();
        }
        seen.files.insert(sha256.to_string(), got.clone());
        Ok(got)
    }

    /// Themes from a pretend site ([`Library::for_tests`]).
    #[doc(hidden)]
    #[must_use]
    pub fn for_tests(files: Library) -> Self {
        let key = files.keys().first().copied().unwrap_or_default();
        Self {
            serial: [SERIAL_SETTING, ":", key].concat(),
            files,
            seen: Arc::default(),
            asking: Arc::default(),
        }
    }

    /// The signed list, fetched now.
    pub async fn list(&self, db: &Db) -> Result<List, Refused> {
        let found = match self.fetch_list().await {
            // The list and its signature are two files: one published
            // between the two requests doesn't fit the other.
            Err(LibraryRefused::BadSignature) => self.fetch_list().await?,
            other => other?,
        };
        let newest = library::is_newest(db, &self.serial, found.serial)
            .await
            .map_err(|error| Refused::NotSaved(error.to_string()))?;
        if !newest {
            return Err(LibraryRefused::Older.into());
        }
        Ok(found)
    }

    async fn fetch_list(&self) -> Result<List, LibraryRefused> {
        let list = self
            .files
            .get_within(LIST, MAX_LIST_BYTES, LibraryRefused::Unreadable, SMALL_WAIT)
            .await?;
        let signature = self
            .files
            .get_within(SIGNATURE, 1024, LibraryRefused::BadSignature, SMALL_WAIT)
            .await?;
        read(&list, &signature, &self.files.keys())
    }

    /// One file of the list, exactly as the list says it is.
    async fn file(
        &self,
        file: &str,
        bytes: usize,
        sha256: &str,
        wait: Duration,
    ) -> Result<Vec<u8>, Refused> {
        let got = self
            .files
            .get_within(file, bytes, LibraryRefused::WrongFile, wait)
            .await?;
        if got.len() != bytes || crate::auth::hex(&sha2::Sha256::digest(&got)) != sha256 {
            return Err(LibraryRefused::WrongFile.into());
        }
        Ok(got)
    }

    /// A version's licence, to read before getting it.
    pub async fn licence(&self, version: &Version) -> Result<String, Refused> {
        let file = &version.licence_file;
        let text = self.small(&file.file, file.bytes, &file.sha256).await?;
        String::from_utf8(text).map_err(|_| LibraryRefused::WrongFile.into())
    }

    /// A theme's picture (WebP).
    pub async fn preview(&self, preview: &Preview) -> Result<Vec<u8>, Refused> {
        let picture = self
            .small(&preview.file, preview.bytes, &preview.sha256)
            .await?;
        if !is_webp(&picture) {
            return Err(LibraryRefused::WrongFile.into());
        }
        Ok(picture)
    }

    /// "Get": the newest version of theme `key` this Bottleship can use, by a
    /// list fetched now (never one remembered from an earlier page), checked.
    pub async fn theme(&self, db: &Db, key: &str) -> Result<ScenePackage, Refused> {
        let list = self.list(db).await?;
        let theme = list
            .themes
            .iter()
            .find(|theme| theme.key == key)
            .ok_or(LibraryRefused::NotListed)?;
        let version = theme
            .newest_for(crate::VERSION)
            .ok_or_else(|| Refused::NeedsNewer(theme.needs_at_least()))?;
        let zip = self
            .file(&version.file, version.bytes, &version.sha256, THEME_WAIT)
            .await?;
        let package = tokio::task::spawn_blocking(move || scene_package::read(&zip))
            .await
            .map_err(|_| LibraryRefused::WrongFile)?
            .map_err(|problems| Refused::Package(problems.0))?;
        let about = &package.about;
        let as_listed = package.manifest.key == theme.key
            && about.artist == theme.artist
            && about.version == version.version
            && about.needs == version.needs
            && about.licence == version.licence;
        if !as_listed {
            return Err(Refused::NotAsListed);
        }
        Ok(package)
    }
}

/// Whether to ask the site, `since` after the last time.
fn due(since: Option<Duration>) -> bool {
    since.is_none_or(|since| since >= ASK_GAP)
}

/// A request for the list that ended with nothing to say why.
fn no_answer() -> Refused {
    LibraryRefused::Unreachable("asking for the list did not finish".to_string()).into()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use base64::Engine;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use serde_json::{Value, json};

    fn sample() -> Value {
        let hash = "0".repeat(64);
        let version = |number: &str, needs: &str| {
            json!({
                "version": number, "needs": needs, "published": "2026-12-24",
                "file": "lagoon.zip", "bytes": 4, "sha256": hash, "licence": "All rights reserved",
                "licence_file": { "file": "lagoon.txt", "bytes": 4, "sha256": hash },
                "previews": [{ "name": "Night", "file": "night.webp", "bytes": 4, "sha256": hash }],
            })
        };
        json!({ "format": 1, "serial": 3, "made": "2026-12-24", "themes": [{
            "key": "lagoon", "name": "Lagoon", "description": "", "artist": "Sam",
            "versions": [version("1.0.0", "0.0.6"), version("1.10.0", "0.0.7"), version("1.9.0", "0.0.6")],
        }]})
    }

    fn signed(list: &Value) -> Result<List, LibraryRefused> {
        let pair = Ed25519KeyPair::from_seed_unchecked(&[7u8; 32]).unwrap();
        let public =
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(pair.public_key().as_ref());
        let bytes = list.to_string().into_bytes();
        read(&bytes, pair.sign(&bytes).as_ref(), &[&public])
    }

    #[test]
    fn the_built_in_keys_are_ed25519_public_keys() {
        for key in KEYS {
            let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(key);
            assert_eq!(raw.map(|raw| raw.len()), Ok(32), "{key}");
        }
    }

    /// Themes at `address`, with a good list kept from before.
    async fn with_a_kept_list(address: &str) -> (Downloads, Db, tempfile::TempDir) {
        let folder = tempfile::tempdir().unwrap();
        let config = crate::config::Config::with_data_dir(folder.path().to_path_buf());
        let db = crate::db::open(&config).await.unwrap();
        let themes = Downloads::new(address, KEYS);
        themes.seen().list = Some((1, Arc::new(signed(&sample()).unwrap())));
        (themes, db, folder)
    }

    #[tokio::test]
    async fn a_failed_asking_keeps_the_last_good_list() {
        // Nothing listens there.
        let (themes, db, _folder) = with_a_kept_list("https://127.0.0.1:9").await;
        themes.ask(&db).await;
        let shown = themes.kept();
        assert!(shown.list.is_some());
        assert_eq!(shown.got, Some(1));
        assert!(matches!(
            shown.failed,
            Some(Refused::Files(LibraryRefused::Unreachable(_)))
        ));
    }

    #[tokio::test]
    async fn a_site_that_hangs_does_not_hold_up_a_kept_list() {
        // Takes the connection and never answers.
        let site = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = ["https://", &site.local_addr().unwrap().to_string()].concat();
        let (themes, db, _folder) = with_a_kept_list(&address).await;
        let before = Instant::now();
        let shown = themes.shown(&db).await;
        assert!(before.elapsed() < SMALL_WAIT);
        assert!(shown.list.is_some());
        // Not there yet is no failure.
        assert_eq!(shown.failed, None);
    }

    #[test]
    fn openings_close_together_ask_once() {
        assert!(due(None));
        assert!(!due(Some(Duration::from_secs(1))));
        assert!(due(Some(Duration::from_secs(30))));
    }

    #[test]
    fn a_list_counts_only_with_its_signature() {
        assert_eq!(signed(&sample()).unwrap().themes.len(), 1);
        let bytes = sample().to_string().into_bytes();
        assert_eq!(
            read(&bytes, &[0; 64], &["AAAA"]),
            Err(LibraryRefused::BadSignature)
        );
        assert_eq!(
            read(&bytes, &[0; 64], &[]),
            Err(LibraryRefused::BadSignature)
        );
    }

    #[test]
    fn a_signed_list_still_has_to_make_sense() {
        for (place, value) in [
            ("/format", json!(2)),
            ("/made", json!("yesterday")),
            ("/themes/0/key", json!("Lagoon!")),
            ("/themes/0/name", json!("")),
            ("/themes/0/artist", json!("Sa\u{7}m")),
            ("/themes/0/versions", json!([])),
            ("/themes/0/versions/0/version", json!("one")),
            ("/themes/0/versions/0/version", json!("1.9.0")),
            ("/themes/0/versions/0/file", json!("../lagoon.zip")),
            ("/themes/0/versions/0/file", json!("a/lagoon.zip")),
            ("/themes/0/versions/0/file", json!("lagoon.exe")),
            ("/themes/0/versions/0/bytes", json!(999_999_999)),
            ("/themes/0/versions/0/sha256", json!("0")),
            ("/themes/0/versions/0/licence_file/file", json!("a.html")),
            ("/themes/0/versions/0/previews/0/file", json!("a.svg")),
        ] {
            let mut list = sample();
            *list.pointer_mut(place).unwrap() = value.clone();
            assert_eq!(
                signed(&list),
                Err(LibraryRefused::Unreadable),
                "{place} {value}"
            );
        }
        let mut twice = sample();
        let theme = twice["themes"][0].clone();
        twice["themes"].as_array_mut().unwrap().push(theme);
        assert_eq!(signed(&twice), Err(LibraryRefused::Unreadable));
        let mut unknown = sample();
        unknown["themes"][0]["script"] = json!("a.js");
        assert_eq!(signed(&unknown), Err(LibraryRefused::Unreadable));
    }

    #[test]
    fn an_older_bottleship_gets_the_newest_version_it_can_use() {
        let list = signed(&sample()).unwrap();
        let theme = list.themes.first().unwrap();
        let newest = |bottleship| theme.newest_for(bottleship).map(|v| v.version.as_str());
        assert_eq!(newest("0.0.5"), None);
        assert_eq!(newest("0.0.6"), Some("1.9.0"));
        assert_eq!(newest("0.1.0"), Some("1.10.0"));
        assert_eq!(theme.needs_at_least(), "0.0.6");
    }
}

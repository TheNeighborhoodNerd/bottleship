//! The check for a new Bottleship version (roadmap step 22, f05).
//!
//! Once a day (and once shortly after start-up) Bottleship asks one web address
//! for the newest release: a plain `GET` with `User-Agent: Bottleship/<version>`
//! and nothing else. No id, no counts, no settings. Bottleship never updates
//! itself; it only tells admins (on the admin home) that a newer version is
//! out, with a link to the release notes. An admin can hide the notice until
//! the next version after that one, change the address, or switch the check
//! off, and then nothing is sent at all.
//!
//! The answer is untrusted data: read with `serde_json`, the tag parsed
//! strictly, the link kept only if it is `https://`, the size capped at
//! 256 KB and the wait at 10 seconds, redirects never followed. The address
//! must be `https://`, and a name that leads to a home-network, private or
//! this-machine address is refused, so the check can't be aimed at anything
//! on the inside.

use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use http_body_util::Full;
use hyper::body::Bytes;
use hyper::header::{ACCEPT, CONNECTION, HOST, HeaderValue, USER_AGENT};
use rusqlite::{Connection, OptionalExtension};
use tokio::net::TcpStream;

use crate::auth::{AdminSession, AuthError};
use crate::db::Db;
use crate::net::Network;

/// Where the newest release is asked for, unless an admin chose another.
pub const DEFAULT_ADDRESS: &str =
    "https://api.github.com/repos/TheNeighborhoodNerd/bottleship/releases/latest";
/// The longest address.
pub const MAX_ADDRESS_CHARS: usize = 300;
/// The most of the answer Bottleship reads.
pub const MAX_ANSWER_BYTES: usize = 256 * 1024;
/// The longest Bottleship waits.
pub const WAIT: Duration = Duration::from_secs(10);
/// Checks are at least this far apart (a start-up loop can't hammer it).
const LEAST_BETWEEN: i64 = 60 * 60;
/// How soon after start-up the first check runs.
const FIRST_CHECK_AFTER: Duration = Duration::from_secs(60);
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

const KEY_ON: &str = "update_check";
const KEY_ADDRESS: &str = "update_address";
const KEY_CHECKED: &str = "update_last_checked";
const KEY_OK: &str = "update_last_ok";
const KEY_TAG: &str = "update_latest_tag";
const KEY_URL: &str = "update_latest_url";
const KEY_NAME: &str = "update_latest_name";
const KEY_HIDDEN: &str = "update_hidden_tag";
const KEY_TOLD: &str = "update_told_tag";

// ----- versions ---------------------------------------------------------------

/// A version number: `0.2.0`, `v0.2.0`, `0.1.0-alpha.1`. Numbers are
/// compared part by part, and a pre-release is lower than its release.
/// A release's version, compared by semantic versioning's rules (the
/// `semver` crate, #331): numbers part by part, a release above its own
/// pre-releases, pre-release parts as numbers below words.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(semver::Version);

impl Version {
    /// Reads a release tag strictly: an optional leading `v`, one to three
    /// dotted numbers (`1.0` is `1.0.0`), and an optional `-` with dotted
    /// letters, digits and hyphens. Anything else is not a version.
    pub fn parse(tag: &str) -> Option<Self> {
        let tag = tag.trim();
        if tag.is_empty() || tag.len() > 40 || tag.contains('+') {
            return None;
        }
        let tag = tag.strip_prefix('v').unwrap_or(tag);
        let (core, pre) = match tag.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (tag, None),
        };
        let parts: Vec<&str> = core.split('.').collect();
        let numbers_fit = parts.iter().all(|part| {
            !part.is_empty() && part.len() <= 9 && part.bytes().all(|b| b.is_ascii_digit())
        });
        if !numbers_fit || parts.len() > 3 {
            return None;
        }
        // semver wants exactly three numbers, without leading zeros.
        let mut numbers: Vec<String> = parts
            .iter()
            .map(|part| part.parse::<u64>().map(|number| number.to_string()))
            .collect::<Result<_, _>>()
            .ok()?;
        numbers.resize(3, "0".to_string());
        let mut full = numbers.join(".");
        if let Some(pre) = pre {
            full.push('-');
            full.push_str(pre);
        }
        semver::Version::parse(&full).ok().map(Self)
    }

    /// This build's own version.
    pub fn running() -> Option<Self> {
        Self::parse(crate::VERSION)
    }
}

// ----- the address ------------------------------------------------------------

/// Why an address was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressRefused {
    /// Not `https://` (only encrypted addresses are asked).
    NotHttps,
    /// Too long, or holding characters an address can't have.
    Odd,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Target {
    host: String,
    port: u16,
    /// The path and query, starting with `/`.
    path: String,
}

impl Target {
    fn host_header(&self) -> String {
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        if self.port == 443 {
            host
        } else {
            format!("{host}:{}", self.port)
        }
    }
}

/// Whether `text` is an address new-version checks may ask (`https://` only).
pub fn check_address(text: &str) -> Result<(), AddressRefused> {
    let text = text.trim();
    let text = if text.is_empty() {
        DEFAULT_ADDRESS
    } else {
        text
    };
    parse_address(text).map(|_| ())
}

fn parse_address(text: &str) -> Result<Target, AddressRefused> {
    let text = text.trim();
    if text.len() > MAX_ADDRESS_CHARS {
        return Err(AddressRefused::Odd);
    }
    let Some(rest) = text
        .get(..8)
        .filter(|scheme| scheme.eq_ignore_ascii_case("https://"))
        .map(|_| &text[8..])
    else {
        return Err(AddressRefused::NotHttps);
    };
    if rest.contains(['@', '\\', '#']) || rest.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(AddressRefused::Odd);
    }
    let (authority, path) = match rest.find(['/', '?']) {
        Some(at) => rest.split_at(at),
        None => (rest, "/"),
    };
    let path = if path.starts_with('?') {
        format!("/{path}")
    } else {
        path.to_string()
    };
    let (host, port) = crate::fetch::name_and_port(authority, true).ok_or(AddressRefused::Odd)?;
    let path_ok = path.bytes().all(|byte| {
        byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'/' | b'-' | b'_' | b'.' | b'~' | b'%' | b'?' | b'=' | b'&' | b'+' | b','
            )
    });
    if !path_ok {
        return Err(AddressRefused::Odd);
    }
    Ok(Target { host, port, path })
}

/// Whether an address leads somewhere Bottleship won't ask: this machine, the
/// home network (built in, plus `home` from `BOTTLESHIP_HOME_NETWORKS`), a
/// private or shared range, a link-local or other non-public address, and the
/// reserved ranges that can hide one of those (NAT64, 6to4, "this network",
/// benchmarking and the reserved block).
///
/// These extra ranges live here, not in `net::is_home_address`, because that
/// one also decides who counts as "at home" for sign-in rules.
pub fn is_inside(ip: IpAddr, home: &[Network]) -> bool {
    let ip = ip.to_canonical();
    if crate::net::is_home_address(ip, home) {
        return true;
    }
    // NAT64 (64:ff9b::/96): the embedded IPv4 address may be a home network.
    if let IpAddr::V6(v6) = ip {
        let s = v6.segments();
        if s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
            let [a, b] = s[6].to_be_bytes();
            let [c, d] = s[7].to_be_bytes();
            return is_inside(IpAddr::V4(std::net::Ipv4Addr::new(a, b, c, d)), home);
        }
    }
    !ghostship_proto::net::on_internet(ip)
}

// ----- settings and what was found ---------------------------------------------

/// What an admin chooses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub enabled: bool,
    pub address: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: true,
            address: DEFAULT_ADDRESS.to_string(),
        }
    }
}

/// A release, as the answer described it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub tag: String,
    /// Only ever an `https://` address.
    pub url: Option<String>,
    pub name: String,
}

/// How the last check went, for the Settings page.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Status {
    pub last_checked: Option<i64>,
    /// The last check got an answer it could read.
    pub last_ok: bool,
    pub latest: Option<Release>,
}

/// Why a check found nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckError {
    Off,
    Address(AddressRefused),
    /// The name leads to this machine or the home network.
    Inside,
    Unreachable(String),
    TimedOut,
    /// An answer that isn't a release, or is too big.
    BadAnswer,
}

impl std::fmt::Display for CheckError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Off => write!(f, "the check is switched off"),
            Self::Address(_) => write!(f, "the address isn't an https address"),
            Self::Inside => write!(f, "the address leads to the home network"),
            Self::Unreachable(detail) => write!(f, "nothing answered ({detail})"),
            Self::TimedOut => write!(f, "no answer in time"),
            Self::BadAnswer => write!(f, "the answer wasn't a release"),
        }
    }
}

/// The check, kept with the settings in the same database.
#[derive(Clone)]
pub struct Updates {
    db: Db,
    wait: Duration,
    /// Tests only: connect here, in plain http, instead of the address.
    pretend: Option<SocketAddr>,
    /// Ranges the owner named as their home network
    /// (`BOTTLESHIP_HOME_NETWORKS`); the check never asks these either.
    home: std::sync::Arc<[Network]>,
}

impl Updates {
    pub fn new(db: Db) -> Self {
        Self {
            db,
            wait: WAIT,
            pretend: None,
            home: Vec::new().into(),
        }
    }

    /// Also refuses addresses inside the owner's own home networks.
    #[must_use]
    pub fn with_home_networks(mut self, home: std::sync::Arc<[Network]>) -> Self {
        self.home = home;
        self
    }

    /// Like [`Updates::new`], but every check goes to a pretend server at
    /// `pretend` (plain http, no address check) and gives up after `wait`.
    /// Only for tests.
    #[doc(hidden)]
    pub fn for_tests(db: Db, pretend: SocketAddr, wait: Duration) -> Self {
        Self {
            db,
            wait,
            pretend: Some(pretend),
            home: Vec::new().into(),
        }
    }

    pub async fn settings(&self) -> Result<Settings, AuthError> {
        self.db.read(read_settings).await.map_err(AuthError::Db)
    }

    pub async fn status(&self) -> Result<Status, AuthError> {
        self.db.read(read_status).await.map_err(AuthError::Db)
    }

    /// Saves the settings. `address` empty means the default. Gives what was
    /// wrong with the address, if anything.
    pub async fn save_settings(
        &self,
        _who: &AdminSession,
        enabled: bool,
        address: &str,
    ) -> Result<Result<Settings, AddressRefused>, AuthError> {
        let address = address.trim();
        let address = if address.is_empty() {
            DEFAULT_ADDRESS
        } else {
            address
        };
        if let Err(refused) = parse_address(address) {
            return Ok(Err(refused));
        }
        let saved = Settings {
            enabled,
            address: address.to_string(),
        };
        let write = saved.clone();
        self.db
            .call(move |connection| {
                write_value(connection, KEY_ON, if write.enabled { "on" } else { "off" })?;
                write_value(connection, KEY_ADDRESS, &write.address)
            })
            .await
            .map_err(AuthError::Db)?;
        Ok(Ok(saved))
    }

    /// The release to tell admins about: newer than this build, and newer
    /// than any the admin hid the notice for.
    pub async fn notice(&self) -> Result<Option<Release>, AuthError> {
        let enabled = self.settings().await?.enabled;
        if !enabled {
            return Ok(None);
        }
        let (latest, hidden) = self
            .db
            .read(|connection| {
                Ok((
                    read_status(connection)?.latest,
                    read_value(connection, KEY_HIDDEN)?,
                ))
            })
            .await
            .map_err(AuthError::Db)?;
        let Some(latest) = latest else {
            return Ok(None);
        };
        let Some(found) = Version::parse(&latest.tag) else {
            return Ok(None);
        };
        let newer_than_here = Version::running().is_none_or(|running| found > running);
        let newer_than_hidden = hidden
            .as_deref()
            .and_then(Version::parse)
            .is_none_or(|hidden| found > hidden);
        Ok((newer_than_here && newer_than_hidden).then_some(latest))
    }

    /// Hides the notice until a version newer than the one now known.
    pub async fn hide_notice(&self) -> Result<(), AuthError> {
        self.db
            .call(|connection| {
                if let Some(tag) = read_value(connection, KEY_TAG)? {
                    write_value(connection, KEY_HIDDEN, &tag)?;
                }
                Ok(())
            })
            .await
            .map_err(AuthError::Db)
    }

    /// Asks now, and keeps what was found (or that nothing was).
    pub async fn check_now(&self, now: i64) -> Result<Release, CheckError> {
        let settings = self
            .settings()
            .await
            .map_err(|error| CheckError::Unreachable(error.to_string()))?;
        if !settings.enabled {
            return Err(CheckError::Off);
        }
        let outcome = self.ask(&settings.address).await;
        let kept = outcome.clone();
        let saved = self
            .db
            .call(move |connection| {
                write_value(connection, KEY_CHECKED, &now.to_string())?;
                write_value(connection, KEY_OK, if kept.is_ok() { "1" } else { "0" })?;
                if let Ok(release) = &kept {
                    write_value(connection, KEY_TAG, &release.tag)?;
                    write_value(connection, KEY_URL, release.url.as_deref().unwrap_or(""))?;
                    write_value(connection, KEY_NAME, &release.name)?;
                    tell(connection, &release.tag, Version::running().as_ref(), now)?;
                }
                Ok(())
            })
            .await;
        if let Err(error) = saved {
            eprintln!("Bottleship could not save what the version check found: {error}");
        }
        outcome
    }

    async fn ask(&self, address: &str) -> Result<Release, CheckError> {
        let target = parse_address(address).map_err(CheckError::Address)?;
        let request = request_for(&target).ok_or(CheckError::Address(AddressRefused::Odd))?;
        let asked = async {
            let (status, body) = match self.pretend {
                Some(pretend) => {
                    let tcp = TcpStream::connect(pretend)
                        .await
                        .map_err(|error| CheckError::Unreachable(error.kind().to_string()))?;
                    crate::fetch::exchange(tcp, request, MAX_ANSWER_BYTES).await
                }
                None => {
                    let places = self.places(&target).await?;
                    let tcp = TcpStream::connect(&places[..])
                        .await
                        .map_err(|error| CheckError::Unreachable(error.kind().to_string()))?;
                    let config = crate::fetch::https_config().map_err(CheckError::Unreachable)?;
                    let name = rustls_pki_types::ServerName::try_from(target.host.clone())
                        .map_err(|_| CheckError::Address(AddressRefused::Odd))?;
                    let stream = tokio_rustls::TlsConnector::from(config)
                        .connect(name, tcp)
                        .await
                        .map_err(|error| CheckError::Unreachable(format!("TLS: {error}")))?;
                    crate::fetch::exchange(stream, request, MAX_ANSWER_BYTES).await
                }
            }
            .map_err(|_| CheckError::BadAnswer)?;
            // Cut off or too big: refused, never half-read.
            let body = body.ok_or(CheckError::BadAnswer)?;
            if status != 200 {
                return Err(CheckError::BadAnswer);
            }
            read_release(&body).ok_or(CheckError::BadAnswer)
        };
        tokio::time::timeout(self.wait, asked)
            .await
            .map_err(|_| CheckError::TimedOut)?
    }

    /// The addresses the name leads to, refusing the lot if any is inside.
    async fn places(&self, target: &Target) -> Result<Vec<SocketAddr>, CheckError> {
        let found: Vec<SocketAddr> = tokio::net::lookup_host((target.host.as_str(), target.port))
            .await
            .map_err(|error| CheckError::Unreachable(error.kind().to_string()))?
            .collect();
        if found.is_empty() {
            return Err(CheckError::Unreachable("no address".to_string()));
        }
        if found.iter().any(|place| is_inside(place.ip(), &self.home)) {
            return Err(CheckError::Inside);
        }
        Ok(found)
    }
}

fn request_for(target: &Target) -> Option<hyper::Request<Full<Bytes>>> {
    let uri: hyper::Uri = target.path.parse().ok()?;
    hyper::Request::builder()
        .method(hyper::Method::GET)
        .uri(uri)
        .header(HOST, HeaderValue::from_str(&target.host_header()).ok()?)
        .header(CONNECTION, "close")
        .header(ACCEPT, "application/json")
        .header(
            USER_AGENT,
            HeaderValue::from_str(&format!("Bottleship/{}", crate::VERSION)).ok()?,
        )
        .body(Full::new(Bytes::new()))
        .ok()
}

/// Reads `tag_name`, `html_url` and `name` from a release answer. The tag
/// must be a version number; the link is kept only if it is `https://`.
fn read_release(body: &[u8]) -> Option<Release> {
    let value: serde_json::Value = serde_json::from_slice(body).ok()?;
    let tag = value.get("tag_name")?.as_str()?.trim().to_string();
    Version::parse(&tag)?;
    let url = value
        .get("html_url")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|url| {
            url.starts_with("https://")
                && url.len() <= 300
                && !url.chars().any(|c| c.is_whitespace() || c.is_control())
        })
        .map(str::to_string);
    let name = value
        .get("name")
        .and_then(serde_json::Value::as_str)
        .map(crate::announcements::tidy_message)
        .unwrap_or_default()
        .chars()
        .take(100)
        .collect();
    Some(Release { tag, url, name })
}

// ----- stored values -------------------------------------------------------------

fn read_value(db: &Connection, key: &str) -> rusqlite::Result<Option<String>> {
    db.prepare("SELECT value FROM settings WHERE key = ?1")?
        .query_row([key], |row| row.get(0))
        .optional()
}

fn write_value(db: &Connection, key: &str, value: &str) -> rusqlite::Result<()> {
    db.prepare(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET
             value = excluded.value,
             updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')",
    )?
    .execute((key, value))?;
    Ok(())
}

/// Tells the admins of a release newer than `running`, once for each: not
/// one they were told of, or hid the notice for.
fn tell(db: &Connection, tag: &str, running: Option<&Version>, now: i64) -> rusqlite::Result<()> {
    let (Some(found), Some(running)) = (Version::parse(tag), running) else {
        return Ok(());
    };
    if found <= *running {
        return Ok(());
    }
    for key in [KEY_TOLD, KEY_HIDDEN] {
        let known = read_value(db, key)?;
        if known
            .as_deref()
            .and_then(Version::parse)
            .is_some_and(|known| known >= found)
        {
            return Ok(());
        }
    }
    write_value(db, KEY_TOLD, tag)?;
    crate::events::record(
        db,
        crate::events::EventKind::NewBottleship,
        &new_release_words(tag, crate::VERSION),
        now,
    )
}

/// "Bottleship 0.0.7 is out. You have 0.0.6. ..." (0.0.6): the whole message.
fn new_release_words(tag: &str, running: &str) -> String {
    format!(
        "Bottleship {} is out. You have {running}. The release notes are linked on your admin page.",
        tag.trim_start_matches(['v', 'V'])
    )
}

fn read_settings(db: &Connection) -> rusqlite::Result<Settings> {
    let defaults = Settings::default();
    Ok(Settings {
        enabled: read_value(db, KEY_ON)?.is_none_or(|value| value != "off"),
        address: read_value(db, KEY_ADDRESS)?
            .filter(|address| parse_address(address).is_ok())
            .unwrap_or(defaults.address),
    })
}

fn read_status(db: &Connection) -> rusqlite::Result<Status> {
    let tag = read_value(db, KEY_TAG)?.filter(|tag| Version::parse(tag).is_some());
    let latest = match tag {
        None => None,
        Some(tag) => Some(Release {
            tag,
            url: read_value(db, KEY_URL)?.filter(|url| url.starts_with("https://")),
            name: read_value(db, KEY_NAME)?.unwrap_or_default(),
        }),
    };
    Ok(Status {
        last_checked: read_value(db, KEY_CHECKED)?.and_then(|at| at.parse().ok()),
        last_ok: read_value(db, KEY_OK)?.is_some_and(|ok| ok == "1"),
        latest,
    })
}

/// Checks once shortly after start-up, then once a day.
pub async fn keep_checking(updates: Updates) {
    tokio::time::sleep(FIRST_CHECK_AFTER).await;
    let mut every_day = tokio::time::interval(DAY);
    every_day.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every_day.tick().await;
        let now = jiff::Timestamp::now().as_second();
        let recent = updates
            .status()
            .await
            .ok()
            .and_then(|status| status.last_checked)
            .is_some_and(|at| now - at < LEAST_BETWEEN);
        if recent {
            continue;
        }
        // A failed check is shown on the Settings page, never nagged about.
        let _ = updates.check_now(now).await;
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn v(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    #[test]
    fn versions_compare_part_by_part() {
        assert!(v("0.1.0") < v("0.1.1"));
        assert!(v("0.1.1") < v("0.2.0"));
        assert!(v("0.9.0") < v("0.10.0"));
        assert!(v("1.0") == v("1.0.0"));
        assert!(v("0.2.0") < v("1.0.0"));
    }

    #[test]
    fn a_new_release_is_told_once() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        let here = v("0.0.6");
        let told = |tag: &str| -> i64 {
            tell(&db, tag, Some(&here), 1).unwrap();
            db.query_row(
                "SELECT COUNT(*) FROM event_outbox WHERE kind = 'new_bottleship'",
                [],
                |row| row.get(0),
            )
            .unwrap()
        };
        assert_eq!(told("v0.0.6"), 0, "the one that runs");
        assert_eq!(told("v0.0.5"), 0);
        assert_eq!(told("v0.0.7"), 1);
        assert_eq!(told("v0.0.7"), 1, "the next day");
        assert_eq!(told("v0.0.8"), 2);
        write_value(&db, KEY_HIDDEN, "v0.0.9").unwrap();
        assert_eq!(told("v0.0.9"), 2, "already hidden");
        assert_eq!(
            new_release_words("v0.0.7", "0.0.6"),
            "Bottleship 0.0.7 is out. You have 0.0.6. The release notes are linked on your admin page."
        );
    }

    #[test]
    fn a_leading_v_reads_the_same() {
        assert_eq!(v("v0.2.0"), v("0.2.0"));
    }

    #[test]
    fn a_pre_release_is_lower_than_its_release() {
        assert!(v("0.1.0-alpha.1") < v("0.1.0"));
        assert!(v("0.2.0-pre.1") < v("0.2.0"));
        assert!(v("0.2.0-pre.1") < v("0.2.0-pre.2"));
        assert!(v("0.2.0-pre.2") < v("0.2.0-pre.10"));
        assert!(v("0.2.0-alpha.1") < v("0.2.0-beta.1"));
        assert!(v("0.1.0") < v("0.2.0-pre.1"));
        assert!(v("0.1.0-alpha.1") < v("0.1.0-alpha.1.1"));
    }

    #[test]
    fn odd_tags_are_not_versions() {
        for bad in [
            "",
            "latest",
            "v",
            "1..2",
            "1.2.3.4.5",
            "1.2.3.4",
            "1.2.3+build",
            "1.2.x",
            "0.2.0-",
            "0.2.0-a b",
            "0.2.0+x",
            "-1.0",
            "1.2.3-<b>",
            "99999999999.0",
        ] {
            assert_eq!(Version::parse(bad), None, "{bad}");
        }
        assert!(Version::parse(&"1".repeat(50)).is_none());
    }

    #[test]
    fn the_running_version_is_a_version() {
        assert!(Version::running().is_some());
    }

    #[test]
    fn only_https_addresses_are_read() {
        let target = parse_address("https://example.com/api/v1/releases/latest").unwrap();
        assert_eq!(
            (target.host.as_str(), target.port, target.path.as_str()),
            ("example.com", 443, "/api/v1/releases/latest")
        );
        assert_eq!(
            parse_address("https://Example.com:8443").unwrap().port,
            8443
        );
        assert_eq!(parse_address("https://example.com").unwrap().path, "/");
        assert_eq!(
            parse_address("http://example.com/x"),
            Err(AddressRefused::NotHttps)
        );
        for odd in [
            "https://user@example.com/x",
            "https://exa mple.com/x",
            "https:///x",
            "https://example.com:0/x",
            "https://example.com/<x>",
            "https://example.com/x#top",
        ] {
            assert_eq!(parse_address(odd), Err(AddressRefused::Odd), "{odd}");
        }
        let bracketed = parse_address("https://[2001:db8::5]:8443/x").unwrap();
        assert_eq!(
            (bracketed.host.as_str(), bracketed.port),
            ("2001:db8::5", 8443)
        );
        assert_eq!(
            parse_address("https://2001:db8::5:8443/x"),
            Err(AddressRefused::Odd)
        );
        assert_eq!(parse_address("ftp://x.com"), Err(AddressRefused::NotHttps));
        let long = format!("https://example.com/{}", "a".repeat(400));
        assert_eq!(parse_address(&long), Err(AddressRefused::Odd));
    }

    #[test]
    fn the_inside_is_never_asked() {
        for inside in [
            "127.0.0.1",
            "192.168.114.3",
            "192.168.1.5",
            "172.16.0.9",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "::1",
            "fe80::1",
            "fd00::5",
            "::ffff:192.168.1.5",
            "224.0.0.1",
        ] {
            assert!(is_inside(inside.parse().unwrap(), &[]), "{inside}");
        }
        for outside in ["8.8.8.8", "93.184.216.34", "2606:4700::1111"] {
            assert!(!is_inside(outside.parse().unwrap(), &[]), "{outside}");
        }
    }

    #[test]
    fn reserved_ranges_that_can_hide_the_inside_are_never_asked() {
        for inside in [
            "0.1.2.3",
            "0.255.255.255",
            "192.0.0.9",
            "198.18.0.1",
            "198.19.255.254",
            "240.0.0.1",
            "255.255.255.254",
            "64:ff9b::7f00:1",
            "64:ff9b::c0a8:105",
            "64:ff9b::a9fe:a9fe",
            "2002:c0a8:105::1",
            "2002:808:808::1",
        ] {
            assert!(is_inside(inside.parse().unwrap(), &[]), "{inside}");
        }
        for outside in [
            "198.17.0.1",
            "198.20.0.1",
            "192.0.1.1",
            "64:ff9b::808:808",
            "2001:4860::1",
        ] {
            assert!(!is_inside(outside.parse().unwrap(), &[]), "{outside}");
        }
    }

    #[test]
    fn a_configured_home_network_is_never_asked() {
        let home = [
            Network::parse("2001:4860:1234::/48").unwrap(),
            Network::parse("93.184.216.0/24").unwrap(),
        ];
        assert!(is_inside("2001:4860:1234::5".parse().unwrap(), &home));
        assert!(is_inside("93.184.216.34".parse().unwrap(), &home));
        assert!(!is_inside("2001:4860:9999::5".parse().unwrap(), &home));
        assert!(!is_inside("93.184.217.34".parse().unwrap(), &home));
        // Without them, the same addresses are outside.
        assert!(!is_inside("93.184.216.34".parse().unwrap(), &[]));
    }

    #[test]
    fn githubs_latest_release_answer_is_read() {
        let release = read_release(
            br#"{"url":"https://api.github.com/repos/TheNeighborhoodNerd/bottleship/releases/1","html_url":"https://github.com/TheNeighborhoodNerd/bottleship/releases/tag/v0.0.3","id":1,"author":{"login":"x"},"tag_name":"v0.0.3","name":"Bottleship 0.0.3","draft":false,"prerelease":false,"assets":[],"body":"notes"}"#,
        )
        .unwrap();
        assert_eq!(release.tag, "v0.0.3");
        assert_eq!(
            release.url.as_deref(),
            Some("https://github.com/TheNeighborhoodNerd/bottleship/releases/tag/v0.0.3")
        );
    }

    #[test]
    fn a_release_answer_is_read_strictly() {
        let release = read_release(
            br#"{"tag_name":"v0.2.0","html_url":"https://example.com/r/v0.2.0","name":"Bottleship 0.2.0","body":"long notes"}"#,
        )
        .unwrap();
        assert_eq!(release.tag, "v0.2.0");
        assert_eq!(release.url.as_deref(), Some("https://example.com/r/v0.2.0"));
        // A link that isn't https is dropped, the release is kept.
        let plain =
            read_release(br#"{"tag_name":"0.2.0","html_url":"javascript:alert(1)"}"#).unwrap();
        assert_eq!(plain.url, None);
        let http =
            read_release(br#"{"tag_name":"0.2.0","html_url":"http://example.com/r"}"#).unwrap();
        assert_eq!(http.url, None);
        for bad in [
            &br#"{"tag_name":"nightly"}"#[..],
            br#"{"name":"x"}"#,
            br#"[1,2]"#,
            b"not json",
            br#"{"tag_name":7}"#,
        ] {
            assert_eq!(read_release(bad), None);
        }
    }
}

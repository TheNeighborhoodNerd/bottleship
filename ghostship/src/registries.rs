//! Registry logins kept on the machine (containers C2, spec 4.5).
//!
//! Two kinds: those Bottleship added (kept here in `registries.json` in the
//! data folder, owner-only), and those in the machine's own `auth.json`
//! files (`GHOSTSHIP_REGISTRY_AUTH`, one or two, the first listed wins),
//! which are read, listed and used but never written or forgotten from
//! Bottleship. A password never leaves the machine again: not in a log
//! line, an answer or the list Bottleship is sent.

use std::collections::HashMap;
use std::net::IpAddr;
use std::path::{Path, PathBuf};

use ghostship_proto::registries::{
    MAX_LOGINS, MAX_PASSWORD, MAX_RESULT, MAX_USERNAME, RegistryLogin, normal_registry,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const FILE: &str = "registries.json";
/// The biggest `auth.json` read.
const MAX_HOST_FILE: u64 = 256 * 1024;

/// One login Bottleship added.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Saved {
    registry: String,
    username: String,
    password: String,
    added_at: i64,
    #[serde(default)]
    last_used_at: Option<i64>,
    #[serde(default)]
    last_result: Option<String>,
}

impl std::fmt::Debug for Saved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Saved")
            .field("registry", &self.registry)
            .field("username", &self.username)
            .field("password", &"hidden")
            .finish_non_exhaustive()
    }
}

/// The logins Bottleship added.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Store {
    logins: Vec<Saved>,
}

impl Store {
    fn path(data: &Path) -> PathBuf {
        data.join(FILE)
    }

    /// The saved logins (none when the file is missing or unreadable).
    pub fn load(data: &Path) -> Store {
        std::fs::read(Self::path(data))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Store>(&bytes).ok())
            .unwrap_or_default()
    }

    /// Saved owner-only (0600), through a fresh file renamed into place.
    pub fn save(&self, data: &Path) -> Result<(), String> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let path = Self::path(data);
        let part = path.with_extension("json.part");
        let said =
            |error: std::io::Error| format!("the registry logins couldn't be saved: {error}");
        std::fs::create_dir_all(data).map_err(said)?;
        match std::fs::remove_file(&part) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(said(error)),
            _ => {}
        }
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&part)
            .map_err(said)?;
        let bytes = serde_json::to_vec(self).map_err(|error| said(std::io::Error::other(error)))?;
        file.write_all(&bytes).map_err(said)?;
        file.sync_all().map_err(said)?;
        std::fs::rename(&part, &path).map_err(said)
    }

    /// The user and password for `registry` (already normal).
    pub fn credentials_for(&self, registry: &str) -> Option<(String, String)> {
        self.logins
            .iter()
            .find(|login| login.registry == registry)
            .map(|login| (login.username.clone(), login.password.clone()))
    }

    /// Adds or replaces a login (checked against the registry first, by the
    /// caller). Limits: [`MAX_LOGINS`], [`MAX_USERNAME`], [`MAX_PASSWORD`].
    pub fn add(
        &mut self,
        registry: &str,
        username: &str,
        password: &str,
        now: i64,
    ) -> Result<String, String> {
        let registry = checked(registry, username, password)?;
        let replacing = self.logins.iter().any(|login| login.registry == registry);
        if !replacing && self.logins.len() >= MAX_LOGINS {
            return Err(format!(
                "this machine keeps at most {MAX_LOGINS} registry logins"
            ));
        }
        self.logins.retain(|login| login.registry != registry);
        self.logins.push(Saved {
            registry: registry.clone(),
            username: username.trim().to_string(),
            password: password.to_string(),
            added_at: now,
            last_used_at: None,
            last_result: None,
        });
        Ok(registry)
    }

    /// Forgets a login Bottleship added. One from the machine's own file is
    /// refused: it is changed there.
    pub fn forget(&mut self, registry: &str, host: &[HostLogin]) -> Result<(), String> {
        let registry = normal_registry(registry).ok_or("that isn't a registry address")?;
        let before = self.logins.len();
        self.logins.retain(|login| login.registry != registry);
        if self.logins.len() < before {
            return Ok(());
        }
        if host.iter().any(|login| login.registry == registry) {
            return Err(
                "this login is in the machine's own auth.json: remove it there".to_string(),
            );
        }
        Err("there is no login for that registry".to_string())
    }

    /// Notes when a login was used and how it went (never the password).
    pub fn used(&mut self, registry: &str, now: i64, result: &str) {
        if let Some(login) = self
            .logins
            .iter_mut()
            .find(|login| login.registry == registry)
        {
            login.last_used_at = Some(now);
            login.last_result = Some(result.chars().take(MAX_RESULT).collect());
        }
    }

    /// Every login for Bottleship: those added here, then the host's (a
    /// registry added here hides the host's one).
    pub fn listed(&self, host: &[HostLogin]) -> Vec<RegistryLogin> {
        let mut listed: Vec<RegistryLogin> = self
            .logins
            .iter()
            .map(|login| RegistryLogin {
                registry: login.registry.clone(),
                username: login.username.clone(),
                from_host_file: false,
                added_at: Some(login.added_at),
                last_used_at: login.last_used_at,
                last_result: login.last_result.clone(),
            })
            .collect();
        for login in host {
            if listed.iter().any(|shown| shown.registry == login.registry) {
                continue;
            }
            listed.push(RegistryLogin {
                registry: login.registry.clone(),
                username: login.username.clone(),
                from_host_file: true,
                added_at: None,
                last_used_at: None,
                last_result: login.note.map(str::to_string),
            });
        }
        listed
    }
}

/// One change to the saved logins at a time.
static CHANGING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The list Bottleship is sent.
pub fn report(settings: &crate::config::Settings, now: i64) -> ghostship_proto::FromGhostship {
    let host = read_host_files(&settings.registry_auth);
    ghostship_proto::FromGhostship::Registries {
        at: now,
        logins: Store::load(&settings.data).listed(&host),
    }
}

/// Adds a login after the registry accepted it; the answer never holds the
/// password.
pub async fn login(
    settings: &crate::config::Settings,
    asked: &ghostship_proto::registries::RegistryLoginRequest,
    now: i64,
) -> Result<String, String> {
    let registry = checked(&asked.registry, &asked.username, &asked.password)?;
    let pair = (asked.username.trim().to_string(), asked.password.clone());
    crate::registry::check_login(&registry, &pair, &settings.registry_hosts)
        .await
        .map_err(|why| format!("{registry}: {why}; nothing was saved"))?;
    let _one = CHANGING
        .lock()
        .map_err(|_| "the registry logins are unavailable".to_string())?;
    let mut store = Store::load(&settings.data);
    store.add(&registry, &pair.0, &pair.1, now)?;
    store.used(&registry, now, "logged in");
    store.save(&settings.data)?;
    Ok(format!("saved the login for {registry}"))
}

/// Forgets a login Bottleship added.
pub fn forget(settings: &crate::config::Settings, registry: &str) -> Result<String, String> {
    let _one = CHANGING
        .lock()
        .map_err(|_| "the registry logins are unavailable".to_string())?;
    let host = read_host_files(&settings.registry_auth);
    let mut store = Store::load(&settings.data);
    store.forget(registry, &host)?;
    store.save(&settings.data)?;
    Ok("forgot the login".to_string())
}

/// The registry (normal), or why a login can't be kept.
pub fn checked(registry: &str, username: &str, password: &str) -> Result<String, String> {
    let registry = normal_registry(registry)
        .ok_or("that isn't a registry address: give the host and port only, like registry.example.com:5000")?;
    let username = username.trim();
    if username.is_empty()
        || username.chars().count() > MAX_USERNAME
        || username.chars().any(char::is_control)
    {
        return Err(format!(
            "the user name must be 1 to {MAX_USERNAME} characters"
        ));
    }
    if password.is_empty()
        || password.chars().count() > MAX_PASSWORD
        || password.contains(['\n', '\r', '\0'])
    {
        return Err(format!(
            "the password must be 1 to {MAX_PASSWORD} characters on one line"
        ));
    }
    Ok(registry)
}

/// A login from the machine's own `auth.json`.
#[derive(Clone, PartialEq, Eq)]
pub struct HostLogin {
    pub registry: String,
    pub username: String,
    password: String,
    /// Why it can't be used ("uses a helper: not read").
    pub note: Option<&'static str>,
}

impl std::fmt::Debug for HostLogin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostLogin")
            .field("registry", &self.registry)
            .field("username", &self.username)
            .field("password", &"hidden")
            .finish_non_exhaustive()
    }
}

impl HostLogin {
    pub fn credentials(&self) -> Option<(String, String)> {
        (self.note.is_none() && !self.password.is_empty())
            .then(|| (self.username.clone(), self.password.clone()))
    }
}

/// Reads an `auth.json` (Podman's and Docker's shape): each `auths.<registry>.auth`
/// is base64 of `user:password`; `credHelpers` entries are listed as using
/// a helper, which Ghostship never runs.
pub fn host_file(contents: &[u8]) -> Vec<HostLogin> {
    let Ok(value) = serde_json::from_slice::<Value>(contents) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    if let Some(auths) = value.get("auths").and_then(Value::as_object) {
        for (registry, entry) in auths {
            let Some(registry) = normal_registry(registry) else {
                continue;
            };
            let Some(decoded) = entry
                .get("auth")
                .and_then(Value::as_str)
                .and_then(base64_decode)
            else {
                continue;
            };
            let Ok(decoded) = String::from_utf8(decoded) else {
                continue;
            };
            let Some((username, password)) = decoded.split_once(':') else {
                continue;
            };
            if checked(&registry, username, password).is_err() {
                continue;
            }
            found.push(HostLogin {
                registry,
                username: username.to_string(),
                password: password.to_string(),
                note: None,
            });
        }
    }
    if let Some(helpers) = value.get("credHelpers").and_then(Value::as_object) {
        for registry in helpers.keys() {
            let Some(registry) = normal_registry(registry) else {
                continue;
            };
            if found.iter().any(|login| login.registry == registry) {
                continue;
            }
            found.push(HostLogin {
                registry,
                username: String::new(),
                password: String::new(),
                note: Some("uses a helper: not read"),
            });
        }
    }
    found.truncate(MAX_LOGINS * 2);
    found
}

/// The logins in every file, the first file winning for a registry.
pub fn host_files(contents: &[Vec<u8>]) -> Vec<HostLogin> {
    let mut all: Vec<HostLogin> = Vec::new();
    for file in contents {
        for login in host_file(file) {
            if !all.iter().any(|kept| kept.registry == login.registry) {
                all.push(login);
            }
        }
    }
    all
}

/// Reads the host's files (each a regular file, at most 256 KiB).
pub fn read_host_files(paths: &[PathBuf]) -> Vec<HostLogin> {
    let contents: Vec<Vec<u8>> = paths.iter().filter_map(|path| read_small(path)).collect();
    host_files(&contents)
}

fn read_small(path: &Path) -> Option<Vec<u8>> {
    use rustix::fs::{Mode, OFlags};
    let parent = path.parent()?;
    let name = std::ffi::CString::new(path.file_name()?.as_encoded_bytes()).ok()?;
    let dir = rustix::fs::open(
        parent,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .ok()?;
    let fd = crate::inventory::open_in(&dir, &name, false)?;
    let bytes = crate::inventory::read_at_most(fd, MAX_HOST_FILE + 1)?;
    (bytes.len() as u64 <= MAX_HOST_FILE).then_some(bytes)
}

/// The user and password to use for `registry` (normal): one Bottleship
/// added first, then the host's.
pub fn credentials(store: &Store, host: &[HostLogin], registry: &str) -> Option<(String, String)> {
    store.credentials_for(registry).or_else(|| {
        host.iter()
            .find(|login| login.registry == registry)
            .and_then(HostLogin::credentials)
    })
}

/// The Docker API login for a container's image registry, when the
/// machine has one (to confirm and download an image on update).
pub fn docker_login(
    settings: &crate::config::Settings,
    target: &crate::containers::Target,
) -> Option<bollard::auth::DockerCredentials> {
    docker_login_for(settings, target.images.first()?)
}

/// [`docker_login`] for an image by name (making a container, C5 Task 4).
pub fn docker_login_for(
    settings: &crate::config::Settings,
    image: &str,
) -> Option<bollard::auth::DockerCredentials> {
    let reference = crate::update::reference(image)?;
    let registry = normal_registry(crate::update::registry_of(&reference))?;
    let store = Store::load(&settings.data);
    let host = read_host_files(&settings.registry_auth);
    let (username, password) = credentials(&store, &host, &registry)?;
    Some(bollard::auth::DockerCredentials {
        username: Some(username),
        password: Some(password),
        serveraddress: Some(registry),
        ..Default::default()
    })
}

/// Every usable login by registry, for one round of checks.
pub fn all_credentials(store: &Store, host: &[HostLogin]) -> HashMap<String, (String, String)> {
    let mut all = HashMap::new();
    for login in host {
        if let Some(pair) = login.credentials() {
            all.insert(login.registry.clone(), pair);
        }
    }
    for login in &store.logins {
        all.insert(
            login.registry.clone(),
            (login.username.clone(), login.password.clone()),
        );
    }
    all
}

/// Whether a registry may be connected to at `ip`: a public address, or a
/// private one when the host is named in `GHOSTSHIP_REGISTRY_HOSTS`; never
/// loopback, link-local or unspecified.
pub fn address_ok(ip: IpAddr, host: &str, named_hosts: &[String]) -> bool {
    let ip = match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(IpAddr::V6(v6), IpAddr::V4),
        v4 => v4,
    };
    if ip.is_loopback() || ip.is_unspecified() {
        return false;
    }
    if let IpAddr::V4(v4) = ip
        && (v4.is_link_local() || v4.is_broadcast())
    {
        return false;
    }
    if let IpAddr::V6(v6) = ip
        && (v6.segments()[0] & 0xffc0) == 0xfe80
    {
        return false;
    }
    if crate::registry::public(ip) {
        return true;
    }
    let host = host.split(':').next().unwrap_or(host).to_ascii_lowercase();
    named_hosts
        .iter()
        .any(|named| named.eq_ignore_ascii_case(&host))
}

const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with padding.
pub fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for (place, shift) in [18u32, 12, 6, 0].into_iter().enumerate() {
            if place <= chunk.len() {
                out.push(char::from(TABLE[((n >> shift) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Standard base64, padding optional; `None` for anything else.
pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let text = text.trim().trim_end_matches('=');
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let mut buffer: u32 = 0;
    let mut bits = 0;
    for c in text.bytes() {
        let value = u32::try_from(TABLE.iter().position(|&t| t == c)?).ok()?;
        buffer = (buffer << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(u8::try_from((buffer >> bits) & 0xff).ok()?);
        }
    }
    Some(out)
}

#[cfg(test)]
#[path = "registries_tests.rs"]
mod tests;

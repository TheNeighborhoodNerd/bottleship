//! Host watch (step 51c, f149): Bottleship's half. Ghostship reports what it
//! read about the machine (listening ports, containers' rights, file
//! fingerprints, failed SSH logins); this compares it with what the machine
//! is known to have and raises conditions of the kind `host` through
//! [`conditions::apply`] (raised, worse or fixed; at most 10 alerts an hour a
//! machine).
//!
//! The first report after a machine's host allows `hostwatch` is its
//! baseline: everything in it is known, and nothing is warned about, except
//! containers given the machine's own powers (the socket, privileged mode,
//! the host's network), which are always warned about until an admin marks
//! them expected.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};

use ghostship_proto::conditions::Level;
use ghostship_proto::hostwatch::{HostWatchReport, HostWatchRequest, MAX_SOURCES};
use ghostship_proto::{Container, FromGhostship, KEY_LEN, ToGhostship};
use rusqlite::{Connection, OptionalExtension};

use super::conditions::{self, Found, Kind};
use super::{clean, machine_name, words};

/// Asked this often while connected.
pub const ASK_EVERY_SECONDS: u64 = 300;
/// Known things not seen this long are forgotten.
const FORGET_SECONDS: i64 = 30 * 24 * 60 * 60;
/// Failed SSH logins in the timer's window for a warning, and for critical.
pub const SSH_WARNING: u32 = 20;
pub const SSH_CRITICAL: u32 = 200;
/// The longest key kept.
const MAX_KEY: usize = 200;

/// Ids far from the ones answered requests use, so a refusal's `Result`
/// never answers someone else's request.
static NEXT_ID: AtomicU64 = AtomicU64::new(1 << 62);

/// A new request, and its id (a report is taken only for an id asked).
pub fn request(now: i64) -> (u64, ToGhostship) {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    (id, ToGhostship::HostWatch(HostWatchRequest { id, at: now }))
}

/// The longest key kept whole; longer ones are cut and given a short hash
/// of the whole, so two long names never become one, and every subject
/// (`host network ` + key) fits the 100 characters a condition keeps.
const KEY_WHOLE: usize = 80;

/// `key` as kept and shown: whole if short, else its start, `#` and 8 hex
/// characters of its SHA-256.
pub fn short(key: &str) -> String {
    if key.chars().count() <= KEY_WHOLE {
        return key.to_string();
    }
    use sha2::Digest;
    let hash = sha2::Sha256::digest(key.as_bytes());
    let tail = crate::auth::hex(&hash[..4]);
    let head: String = key.chars().take(KEY_WHOLE - 9).collect();
    format!("{head}#{tail}")
}

/// Whether a Hello says its Ghostship understands host watch and its host
/// allows it.
pub fn wanted(hello: &FromGhostship) -> bool {
    matches!(hello, FromGhostship::Hello { features, allowed, .. }
        if features.iter().take(crate::machines::MAX_FEATURES).any(|w| w == ghostship_proto::inventory::FEATURE_HOSTWATCH)
            && allowed.iter().take(crate::machines::MAX_WORDS).any(|w| w == "hostwatch"))
}

/// Makes a subject from the rest of its text.
type MakeSubject = fn(String) -> Subject;

/// The subjects host watch uses, so "expected" knows what each is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Subject {
    Port(String),
    Container(String),
    Image(String),
    Socket(String),
    Privileged(String),
    HostNetwork(String),
    /// Capabilities as strong as privileged mode (#72).
    StrongRights(String),
    /// Shares the machine's processes.
    HostProcesses(String),
    /// Has devices from the machine.
    Devices(String),
    /// Has the machine's root, `/run` or the engine's folder mounted.
    HostRoot(String),
    File(String),
    Ssh,
}

impl Subject {
    pub fn text(&self) -> String {
        let full = match self {
            Self::Port(key) => format!("port {key}"),
            Self::Container(name) => format!("container {name}"),
            Self::Image(repo) => format!("image {repo}"),
            Self::Socket(name) => format!("socket {name}"),
            Self::Privileged(name) => format!("privileged {name}"),
            Self::HostNetwork(name) => format!("host network {name}"),
            Self::StrongRights(name) => format!("strong rights {name}"),
            Self::HostProcesses(name) => format!("host processes {name}"),
            Self::Devices(name) => format!("devices {name}"),
            Self::HostRoot(name) => format!("host folders {name}"),
            Self::File(path) => format!("file {path}"),
            Self::Ssh => "ssh".to_string(),
        };
        // Keys are already short (see `short`): this never cuts one.
        full.chars().take(100).collect()
    }

    pub fn parse(subject: &str) -> Option<Self> {
        let pairs: [(&str, MakeSubject); 11] = [
            ("port ", Self::Port),
            ("container ", Self::Container),
            ("image ", Self::Image),
            ("socket ", Self::Socket),
            ("privileged ", Self::Privileged),
            ("host network ", Self::HostNetwork),
            ("strong rights ", Self::StrongRights),
            ("host processes ", Self::HostProcesses),
            ("devices ", Self::Devices),
            ("host folders ", Self::HostRoot),
            ("file ", Self::File),
        ];
        if subject == "ssh" {
            return Some(Self::Ssh);
        }
        pairs.iter().find_map(|(prefix, make)| {
            subject
                .strip_prefix(prefix)
                .filter(|rest| !rest.is_empty())
                .map(|rest| make(rest.to_string()))
        })
    }

    /// Only the Admin may mark these expected: they make a container as
    /// strong as the machine.
    pub fn admin_only(&self) -> bool {
        matches!(
            self,
            Self::Socket(_)
                | Self::Privileged(_)
                | Self::StrongRights(_)
                | Self::HostProcesses(_)
                | Self::HostRoot(_)
                | Self::Devices(_)
        )
    }

    /// Whether an admin can mark it expected (failed SSH logins clear by
    /// themselves once they stop).
    pub fn can_be_expected(&self) -> bool {
        !matches!(self, Self::Ssh)
    }
}

/// An image's repository, without tag or digest
/// (`ghcr.io/x/app:1.2@sha256:…` → `ghcr.io/x/app`). A new id for a known
/// repository is an update, not news.
pub fn repository(image: &str) -> String {
    // Run from a bare image id: the id is all there is.
    if image.starts_with("sha256:") {
        return short(&clean(image, MAX_KEY));
    }
    let without_digest = image.split('@').next().unwrap_or(image);
    // A tag is after the last `:` that comes after the last `/` (a registry
    // may have a port: `registry:5000/app:1`).
    let slash = without_digest.rfind('/').map_or(0, |at| at + 1);
    let name = match without_digest.get(slash..).and_then(|tail| tail.rfind(':')) {
        Some(colon) => without_digest
            .get(..slash + colon)
            .unwrap_or(without_digest),
        None => without_digest,
    };
    short(&clean(name, MAX_KEY))
}

type Known = HashMap<(String, String), String>;

fn known(db: &Connection, machine: &str) -> rusqlite::Result<Known> {
    db.prepare("SELECT kind, key, value FROM host_watch_known WHERE machine_id = ?1")?
        .query_map([machine], |row| {
            Ok(((row.get(0)?, row.get(1)?), row.get(2)?))
        })?
        .collect()
}

fn remember(
    db: &Connection,
    machine: &str,
    kind: &str,
    key: &str,
    value: &str,
    by: Option<i64>,
    now: i64,
) -> rusqlite::Result<()> {
    let key: String = key.chars().take(MAX_KEY).collect();
    let value: String = value.chars().take(64).collect();
    if key.is_empty() {
        return Ok(());
    }
    db.execute(
        "INSERT INTO host_watch_known (machine_id, kind, key, value, marked_by, first_seen, last_seen)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)
         ON CONFLICT (machine_id, kind, key) DO UPDATE SET value = excluded.value,
           marked_by = COALESCE(excluded.marked_by, marked_by), last_seen = excluded.last_seen",
        (machine, kind, &key, &value, by, now),
    )?;
    Ok(())
}

fn seen(db: &Connection, machine: &str, kind: &str, key: &str, now: i64) -> rusqlite::Result<()> {
    let key: String = key.chars().take(MAX_KEY).collect();
    db.execute(
        "UPDATE host_watch_known SET last_seen = ?4 WHERE machine_id = ?1 AND kind = ?2 AND key = ?3",
        (machine, kind, &key, now),
    )?;
    Ok(())
}

/// A report, cleaned: names and keys made safe and short, lists capped
/// again. `None`: that part couldn't be read.
struct Read {
    ports: Option<Vec<String>>,
    containers: Option<Vec<Risky>>,
    /// Path and fingerprint; two files whose paths clean to one key are
    /// both kept, so the clash is seen.
    files: Option<Vec<(String, String)>>,
    ssh: Option<(u32, Vec<String>)>,
    truncated: bool,
}

struct Risky {
    name: String,
    image: String,
    socket: bool,
    privileged: bool,
    host_network: bool,
    strong_caps: Vec<String>,
    pid_host: bool,
    devices: Vec<String>,
    dangerous_devices: bool,
    host_roots: Vec<String>,
}

fn read(report: &HostWatchReport) -> Read {
    use ghostship_proto::hostwatch::{MAX_FILES, MAX_LISTENING, MAX_RISKS};
    Read {
        ports: report.listening.as_ref().map(|ports| {
            ports
                .iter()
                .take(MAX_LISTENING)
                .map(|port| short(&clean(&port.key(), 80)))
                .collect()
        }),
        containers: report.containers.as_ref().map(|risks| {
            risks
                .iter()
                .take(MAX_RISKS)
                .filter(|risk| words::container_name_ok(&risk.name))
                .map(|risk| Risky {
                    name: short(&clean(&risk.name, 100)),
                    image: clean(&risk.image, MAX_KEY),
                    socket: risk.socket,
                    privileged: risk.privileged,
                    host_network: risk.host_network,
                    strong_caps: risk
                        .strong_caps
                        .iter()
                        .filter(|cap| {
                            ghostship_proto::hostwatch::STRONG_CAPS.contains(&cap.as_str())
                        })
                        .cloned()
                        .collect(),
                    pid_host: risk.pid_host,
                    devices: risk
                        .devices
                        .iter()
                        .take(ghostship_proto::hostwatch::MAX_LIST)
                        .map(|d| clean(d, ghostship_proto::hostwatch::MAX_PATH))
                        .collect(),
                    dangerous_devices: risk.dangerous_devices,
                    host_roots: risk
                        .host_roots
                        .iter()
                        .take(ghostship_proto::hostwatch::MAX_LIST)
                        .filter_map(|r| ghostship_proto::hostwatch::host_root(r))
                        .map(|r| clean(&r, ghostship_proto::hostwatch::MAX_PATH))
                        .collect(),
                })
                .collect()
        }),
        files: report.files.as_ref().map(|files| {
            files
                .iter()
                .take(MAX_FILES)
                .map(|file| {
                    (
                        short(&clean(&file.path, MAX_KEY)),
                        file.hmac
                            .chars()
                            .filter(char::is_ascii_hexdigit)
                            .take(64)
                            .collect(),
                    )
                })
                .collect()
        }),
        ssh: report.ssh.as_ref().map(|ssh| {
            (
                ssh.failed,
                ssh.sources
                    .iter()
                    .take(MAX_SOURCES)
                    .filter_map(|s| s.parse::<std::net::IpAddr>().ok())
                    .map(|a| a.to_string())
                    .collect(),
            )
        }),
        truncated: report.truncated,
    }
}

/// Ports a container on this machine publishes (the watchdog's business,
/// not news).
fn published(containers: &[Container]) -> HashSet<u16> {
    containers
        .iter()
        .flat_map(|c| c.ports.iter().filter_map(|p| conditions::published(p)))
        .map(|(_, outside, _)| outside)
        .collect()
}

fn port_number(key: &str) -> Option<u16> {
    key.rsplit(':').next()?.parse().ok()
}

/// Takes a report: the baseline if there is none yet, otherwise conditions.
/// False if the machine is gone or paired again.
pub fn record(
    db: &Connection,
    machine: &str,
    key: &[u8; KEY_LEN],
    report: &HostWatchReport,
    now: i64,
) -> rusqlite::Result<bool> {
    let transaction = db.unchecked_transaction()?;
    let found: Option<(String, Option<String>)> = transaction
        .query_row(
            "SELECT allowed, containers FROM machines WHERE id = ?1 AND ghostship_key = ?2",
            (machine, key.as_slice()),
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((allowed, containers)) = found else {
        return Ok(false);
    };
    if !allowed.split(',').any(|word| word == "hostwatch") {
        return Ok(true);
    }
    let containers: Vec<Container> = containers
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default();
    let read = read(report);
    let baselined: Option<i64> = transaction
        .query_row(
            "SELECT baselined_at FROM host_watch_state WHERE machine_id = ?1",
            [machine],
            |row| row.get(0),
        )
        .optional()?;
    let name = machine_name(&transaction, machine)?;
    if baselined.is_none() {
        for port in read.ports.iter().flatten() {
            remember(&transaction, machine, "port", port, "", None, now)?;
        }
        for risky in read.containers.iter().flatten() {
            remember(
                &transaction,
                machine,
                "container",
                &base_name(&risky.name),
                "",
                None,
                now,
            )?;
            remember(
                &transaction,
                machine,
                "image",
                &repository(&risky.image),
                "",
                None,
                now,
            )?;
        }
        for (path, hmac) in read.files.iter().flatten() {
            remember(&transaction, machine, "file", path, hmac, None, now)?;
        }
        transaction.execute(
            "INSERT INTO host_watch_state (machine_id, baselined_at) VALUES (?1, ?2)",
            (machine, now),
        )?;
    }
    let known = known(&transaction, machine)?;
    let value_of = |kind: &str, key: &str| known.get(&(kind.to_string(), key.to_string()));
    let is_known = |kind: &str, key: &str| value_of(kind, key).is_some();
    let mut found: Vec<Found> = Vec::new();
    // Pending values (a changed file's new fingerprint, a risky container's
    // repository) for this report's findings only.
    let mut pending: Vec<(String, String)> = Vec::new();
    let mut push = |subject: Subject, level: Level, detail: String| {
        found.push(Found {
            subject: subject.text(),
            level,
            detail,
        });
    };

    if let Some(ports) = &read.ports {
        let published = published(&containers);
        for port in ports {
            if is_known("port", port) {
                seen(&transaction, machine, "port", port, now)?;
            } else if !port_number(port).is_some_and(|n| published.contains(&n)) {
                push(
                    Subject::Port(port.clone()),
                    Level::Warning,
                    words::host_new_port(&name, port),
                );
            }
        }
    }
    for risky in read.containers.iter().flatten() {
        // Ghostship's own update keeps the old container under this name
        // for a while: not news, but its rights are checked as its own.
        let base = base_name(&risky.name);
        let repo = repository(&risky.image);
        if risky.name == base {
            if is_known("container", &base) {
                seen(&transaction, machine, "container", &base, now)?;
            } else {
                push(
                    Subject::Container(base.clone()),
                    Level::Warning,
                    words::host_new_container(&name, &base),
                );
            }
            if is_known("image", &repo) {
                seen(&transaction, machine, "image", &repo, now)?;
            } else if !repo.is_empty() {
                push(
                    Subject::Image(repo.clone()),
                    Level::Warning,
                    words::host_new_image(&name, &repo),
                );
            }
        }
        // Each with what it is accepted for: the image, and for the strong
        // ones the very rights, devices or folders (gaining more warns again).
        let with = |extra: &[String]| -> String {
            let mut what = vec![repo.clone()];
            what.extend(extra.iter().cloned());
            short_value(&what.join("|"))
        };
        let devices_level = if !risky.dangerous_devices
            && ghostship_proto::hostwatch::devices_everyday(&risky.devices)
        {
            Level::Warning
        } else {
            Level::Critical
        };
        let risks = [
            (
                risky.socket,
                Subject::Socket(base.clone()),
                Level::Critical,
                words::host_socket(&name, &base),
                with(&[]),
            ),
            (
                risky.privileged,
                Subject::Privileged(base.clone()),
                Level::Critical,
                words::host_privileged(&name, &base),
                with(&[]),
            ),
            (
                risky.host_network,
                Subject::HostNetwork(base.clone()),
                Level::Warning,
                words::host_network(&name, &base),
                with(&[]),
            ),
            (
                !risky.strong_caps.is_empty(),
                Subject::StrongRights(base.clone()),
                Level::Critical,
                words::host_strong_rights(&name, &base, &risky.strong_caps),
                with(&risky.strong_caps),
            ),
            (
                risky.pid_host,
                Subject::HostProcesses(base.clone()),
                Level::Critical,
                words::host_processes(&name, &base),
                with(&[]),
            ),
            (
                !risky.host_roots.is_empty(),
                Subject::HostRoot(base.clone()),
                Level::Critical,
                words::host_root(&name, &base, &risky.host_roots),
                with(&risky.host_roots),
            ),
            (
                !risky.devices.is_empty(),
                Subject::Devices(base.clone()),
                devices_level,
                words::host_devices(&name, &base, &risky.devices),
                {
                    let mut what = risky.devices.clone();
                    what.push(if risky.dangerous_devices { "!" } else { "" }.to_string());
                    with(&what)
                },
            ),
        ];
        for (is_risky, subject, level, detail, value) in risks {
            if !is_risky {
                continue;
            }
            let text = subject.text();
            // Expected for this image and these rights only: another image
            // under the name, or more rights, is warned about again.
            if value_of("expected", &text).is_some_and(|accepted| *accepted == value) {
                seen(&transaction, machine, "expected", &text, now)?;
            } else {
                pending.push((text, value));
                push(subject, level, detail);
            }
        }
    }
    // New, changed and doubled files are judged from whatever list came; only
    // "gone" needs a whole one (a cut list can't say what's missing).
    if let Some(files) = read.files.as_ref() {
        let mut files_now: HashMap<&str, &str> = HashMap::new();
        for (path, hmac) in files {
            if let Some(other) = files_now.insert(path, hmac)
                && other != hmac
            {
                push(
                    Subject::File(path.clone()),
                    Level::Warning,
                    words::host_file_twice(&name, path),
                );
            }
        }
        for ((kind, path), value) in &known {
            if kind != "file" {
                continue;
            }
            match files_now.get(path.as_str()) {
                Some(hmac) if hmac == value => seen(&transaction, machine, "file", path, now)?,
                Some(hmac) => {
                    pending.push((format!("file {path}"), (*hmac).to_string()));
                    push(
                        Subject::File(path.clone()),
                        Level::Warning,
                        words::host_file_changed(&name, path),
                    );
                }
                None if !read.truncated => {
                    push(
                        Subject::File(path.clone()),
                        Level::Warning,
                        words::host_file_gone(&name, path),
                    );
                }
                None => {}
            }
        }
        for (path, hmac) in &files_now {
            if !is_known("file", path) {
                pending.push((format!("file {path}"), (*hmac).to_string()));
                push(
                    Subject::File((*path).to_string()),
                    Level::Warning,
                    words::host_file_new(&name, path),
                );
            }
        }
    }
    if let Some((failed, sources)) = &read.ssh
        && *failed > SSH_WARNING
    {
        let level = if *failed > SSH_CRITICAL {
            Level::Critical
        } else {
            Level::Warning
        };
        push(
            Subject::Ssh,
            level,
            words::host_ssh(&name, *failed, sources),
        );
    }
    // What this report covered, so only that can be told as fixed: nothing
    // from a cut report, ports only if read, containers only if listed,
    // files only from a whole list, SSH only if counted. A finding from a
    // part not read is carried forward as it was (left out, `apply` would
    // drop it quietly: a container list that failed would erase a critical).
    let mut covered: Vec<String> = found.iter().map(|f| f.subject.clone()).collect();
    for kept in conditions::list(&transaction, machine)? {
        if kept.kind != Kind::Host.key() || covered.contains(&kept.subject) {
            continue;
        }
        let read_now = !read.truncated
            && match Subject::parse(&kept.subject) {
                Some(Subject::Port(_)) => read.ports.is_some(),
                Some(Subject::Ssh) => read.ssh.is_some(),
                Some(Subject::File(_)) => read.files.is_some(),
                Some(_) => read.containers.is_some(),
                None => false,
            };
        if !read_now {
            // Its pending value (a file's new fingerprint) stays too.
            if let Some(value) = value_of("pending", &kept.subject) {
                pending.push((kept.subject.clone(), value.clone()));
            }
            found.push(Found {
                subject: kept.subject.clone(),
                level: kept.level,
                detail: kept.detail.clone(),
            });
        }
        covered.push(kept.subject);
    }
    conditions::apply(
        &transaction,
        machine,
        &name,
        Kind::Host,
        &found,
        Some(&covered),
        now,
    )?;
    // Pending values: only this report's (never a growing pile).
    transaction.execute(
        "DELETE FROM host_watch_known WHERE machine_id = ?1 AND kind = 'pending'",
        [machine],
    )?;
    for (key, value) in &pending {
        remember(&transaction, machine, "pending", key, value, None, now)?;
    }
    transaction.execute(
        "DELETE FROM host_watch_known WHERE machine_id = ?1 AND last_seen < ?2",
        (machine, now - FORGET_SECONDS),
    )?;
    transaction.commit()?;
    Ok(true)
}

/// `app-ghostship-old` → `app` (Ghostship's own update keeps the old one so).
fn base_name(name: &str) -> String {
    name.strip_suffix("-ghostship-old")
        .unwrap_or(name)
        .to_string()
}

/// A repository as kept in a 64-character value.
fn short_value(repo: &str) -> String {
    if repo.chars().count() <= 64 {
        return repo.to_string();
    }
    use sha2::Digest;
    crate::auth::hex(&sha2::Sha256::digest(repo.as_bytes()))
}

/// Why "expected" was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotExpected {
    /// No such finding on this machine now.
    NotFound,
    /// Only the Admin may (the socket, privileged mode).
    AdminOnly,
}

/// Marks a current host finding expected: it becomes known (a file's new
/// fingerprint, a risky container's image) and its condition goes quietly,
/// with no "fixed" alert. Only for a finding the machine has now, so
/// nothing can be approved in advance. Runs inside the caller's
/// transaction.
pub fn mark_expected(
    db: &Connection,
    machine: &str,
    subject: &str,
    by: i64,
    owner: bool,
    now: i64,
) -> rusqlite::Result<Result<Subject, NotExpected>> {
    let current = conditions::levels(db, machine, Kind::Host)?;
    let Some(parsed) = current
        .contains_key(subject)
        .then(|| Subject::parse(subject))
        .flatten()
        .filter(Subject::can_be_expected)
    else {
        return Ok(Err(NotExpected::NotFound));
    };
    if parsed.admin_only() && !owner {
        return Ok(Err(NotExpected::AdminOnly));
    }
    let pending: Option<String> = db
        .query_row(
            "SELECT value FROM host_watch_known WHERE machine_id = ?1 AND kind = 'pending' AND key = ?2",
            (machine, subject),
            |row| row.get(0),
        )
        .optional()?;
    let by = Some(by);
    match &parsed {
        Subject::Port(key) => remember(db, machine, "port", key, "", by, now)?,
        Subject::Container(name) => remember(db, machine, "container", name, "", by, now)?,
        Subject::Image(repo) => remember(db, machine, "image", repo, "", by, now)?,
        Subject::File(path) => match pending {
            // Changed or new: its new fingerprint is the known one now.
            Some(hmac) => remember(db, machine, "file", path, &hmac, by, now)?,
            // Gone: forgotten.
            None => {
                db.execute(
                    "DELETE FROM host_watch_known WHERE machine_id = ?1 AND kind = 'file' AND key = ?2",
                    (machine, path),
                )?;
            }
        },
        Subject::Socket(_)
        | Subject::Privileged(_)
        | Subject::HostNetwork(_)
        | Subject::StrongRights(_)
        | Subject::HostProcesses(_)
        | Subject::Devices(_)
        | Subject::HostRoot(_) => {
            // For the image it runs now.
            remember(
                db,
                machine,
                "expected",
                subject,
                &pending.unwrap_or_default(),
                by,
                now,
            )?;
        }
        Subject::Ssh => return Ok(Err(NotExpected::NotFound)),
    }
    db.execute(
        "DELETE FROM host_watch_known WHERE machine_id = ?1 AND kind = 'pending' AND key = ?2",
        (machine, subject),
    )?;
    db.execute(
        "DELETE FROM machine_conditions WHERE machine_id = ?1 AND kind = 'host' AND subject = ?2",
        (machine, subject),
    )?;
    Ok(Ok(parsed))
}

/// Files Bottleship wrote or removed on the machine (a stack write, C3),
/// known now with their new fingerprints, so host watch doesn't raise its
/// own alert for a change an admin asked for. An empty fingerprint is a
/// file removed: forgotten.
pub fn mark_written(
    db: &Connection,
    machine: &str,
    files: &[ghostship_proto::hostwatch::WatchedFile],
    by: Option<i64>,
    now: i64,
) -> rusqlite::Result<()> {
    for file in files
        .iter()
        .take(ghostship_proto::stacks::MAX_STACK_FILES * 2)
    {
        let path = super::clean(&file.path, MAX_KEY);
        if file.hmac.is_empty() {
            db.execute(
                "DELETE FROM host_watch_known WHERE machine_id = ?1 AND kind = 'file' AND key = ?2",
                (machine, &path),
            )?;
        } else {
            remember(db, machine, "file", &path, &file.hmac, by, now)?;
        }
        // Nothing waits to be marked for it any more.
        let subject = Subject::File(path).text();
        db.execute(
            "DELETE FROM host_watch_known WHERE machine_id = ?1 AND kind = 'pending' AND key = ?2",
            (machine, &subject),
        )?;
    }
    Ok(())
}

/// Forgets a machine's baseline and known things (its host no longer allows
/// `hostwatch`, or it was paired again): turned on again, it starts with a
/// new baseline. True if there was one (worth telling: only someone on the
/// machine can turn host watch off).
pub fn forget(db: &Connection, machine: &str) -> rusqlite::Result<bool> {
    let had: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM host_watch_state WHERE machine_id = ?1)",
        [machine],
        |row| row.get(0),
    )?;
    db.execute(
        "DELETE FROM host_watch_state WHERE machine_id = ?1",
        [machine],
    )?;
    db.execute(
        "DELETE FROM host_watch_known WHERE machine_id = ?1",
        [machine],
    )?;
    db.execute(
        "DELETE FROM machine_conditions WHERE machine_id = ?1 AND kind = 'host'",
        [machine],
    )?;
    Ok(had)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn repositories_drop_tags_and_digests_but_keep_registry_ports() {
        assert_eq!(repository("jellyfin/jellyfin:10.11"), "jellyfin/jellyfin");
        assert_eq!(repository("ghcr.io/x/app:1.2@sha256:abc"), "ghcr.io/x/app");
        assert_eq!(repository("registry:5000/app:1"), "registry:5000/app");
        assert_eq!(repository("registry:5000/app"), "registry:5000/app");
        assert_eq!(repository("busybox"), "busybox");
        // A bare image id stays whole (shortened), not "sha256".
        assert_ne!(repository(&format!("sha256:{}", "a".repeat(64))), "sha256");
    }

    #[test]
    fn long_keys_are_cut_with_a_hash_and_never_meet() {
        let a = format!("{}a", "x".repeat(150));
        let b = format!("{}b", "x".repeat(150));
        assert_ne!(short(&a), short(&b));
        assert_eq!(short(&a).chars().count(), KEY_WHOLE);
        assert_eq!(short("short"), "short");
        assert!(Subject::HostNetwork(short(&a)).text().chars().count() <= 100);
        assert_eq!(
            Subject::parse(&Subject::File(short(&a)).text()),
            Some(Subject::File(short(&a)))
        );
    }

    #[test]
    fn subjects_round_trip() {
        for subject in [
            Subject::Port("tcp 0.0.0.0:22".into()),
            Subject::Container("sonarr".into()),
            Subject::Image("busybox".into()),
            Subject::Socket("portainer".into()),
            Subject::Privileged("x".into()),
            Subject::HostNetwork("caddy".into()),
            Subject::StrongRights("x".into()),
            Subject::HostProcesses("x".into()),
            Subject::Devices("jellyfin".into()),
            Subject::HostRoot("x".into()),
            Subject::File("compose/0/media/compose.yaml".into()),
            Subject::Ssh,
        ] {
            assert_eq!(Subject::parse(&subject.text()), Some(subject));
        }
        assert_eq!(Subject::parse("watchdog: x"), None);
        assert_eq!(Subject::parse("port "), None);
    }
}

//! Host watch (step 51c, f149): with `hostwatch` in the host's own
//! `GHOSTSHIP_ALLOW` (Bottleship can't turn it on), Ghostship reads what
//! Bottleship compares with what it knew: the machine's listening TCP ports,
//! containers given the machine's own powers (the container socket,
//! privileged mode, the host's network), fingerprints of the quadlet and
//! compose files, and the host timer's count of failed SSH logins. It only
//! reads; it gains no action.

use std::collections::HashMap;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::Path;
use std::sync::{Arc, Mutex};

use bollard::Docker;
use bollard::models::ContainerSummary;
use bollard::query_parameters::{InspectContainerOptions, ListContainersOptionsBuilder};
use ghostship_proto::hostwatch::{
    HostWatchReport, Listening, MAX_FILES, MAX_LISTENING, MAX_RISKS, MAX_SOURCES, Risk,
    SshFailures, WatchedFile, fitted,
};
use ghostship_proto::inventory::text;
use rustix::fs::{Mode, OFlags};

/// The largest compose file read.
const MAX_COMPOSE_BYTES: u64 = 1024 * 1024;
/// The most compose files watched.
const MAX_COMPOSE_FILES: usize = 100;
/// The SSH count file: at most this big, and no older than this.
const MAX_SSH_BYTES: u64 = 4096;
const SSH_FRESH_SECONDS: i64 = 15 * 60;

/// What one `inspect` of a container said (only these fields are kept).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Inspected {
    pub privileged: bool,
    pub strong_caps: Vec<String>,
    pub pid_host: bool,
    pub devices: Vec<String>,
    pub dangerous_devices: bool,
}

/// What `inspect` said for each container id (asked once per id).
pub type PrivilegedCache = Arc<Mutex<HashMap<String, Inspected>>>;

// ------------------------------------------------------------ listening

fn hex_v4(hex: &str) -> Option<Ipv4Addr> {
    let n = u32::from_str_radix(hex, 16).ok()?;
    // The kernel prints the address's bytes as a number in the machine's
    // own byte order.
    Some(Ipv4Addr::from(n.to_ne_bytes()))
}

fn hex_v6(hex: &str) -> Option<Ipv6Addr> {
    if hex.len() != 32 {
        return None;
    }
    let mut bytes = [0u8; 16];
    for (word, chunk) in hex.as_bytes().chunks(8).enumerate() {
        let n = u32::from_str_radix(std::str::from_utf8(chunk).ok()?, 16).ok()?;
        let at = word * 4;
        bytes.get_mut(at..at + 4)?.copy_from_slice(&n.to_ne_bytes());
    }
    Some(Ipv6Addr::from(bytes))
}

/// The listening sockets in `/proc/net/tcp` (or `tcp6`, with `v6`).
pub fn parse_tcp(table: &str, v6: bool) -> Vec<Listening> {
    table
        .lines()
        .skip(1)
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let local = fields.nth(1)?;
            let state = fields.nth(1)?;
            if state != "0A" {
                return None;
            }
            let (address, port) = local.split_once(':')?;
            let port = u16::from_str_radix(port, 16).ok()?;
            let address = if v6 {
                hex_v6(address)?.to_string()
            } else {
                hex_v4(address)?.to_string()
            };
            Some(Listening {
                protocol: if v6 { "tcp6" } else { "tcp" }.to_string(),
                address,
                port,
            })
        })
        .collect()
}

/// The machine's listening TCP ports, each once, at most [`MAX_LISTENING`],
/// and whether more were left out.
pub fn listening(proc_dir: &Path) -> (Vec<Listening>, bool) {
    let mut all: Vec<Listening> = [("net/tcp", false), ("net/tcp6", true)]
        .iter()
        .filter_map(|(file, v6)| {
            std::fs::read_to_string(proc_dir.join(file))
                .ok()
                .map(|table| parse_tcp(&table, *v6))
        })
        .flatten()
        .collect();
    all.sort();
    all.dedup();
    let cut = all.len() > MAX_LISTENING;
    all.truncate(MAX_LISTENING);
    (all, cut)
}

/// Whether Ghostship is plainly not in a container: no container id in its
/// own mounts and none of the files Docker and Podman put in one.
pub fn outside_a_container() -> bool {
    let mountinfo = std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
    !mountinfo.contains("/containers/")
        && !Path::new("/.dockerenv").exists()
        && !Path::new("/run/.containerenv").exists()
}

/// `id` is this container's own (at least 12 hex characters must match).
fn is_own(id: &str, own_id: &str) -> bool {
    own_id.len() >= 12
        && own_id.bytes().all(|b| b.is_ascii_hexdigit())
        && (id.starts_with(own_id) || own_id.starts_with(id))
}

/// Whether Ghostship sees the machine's own network: it is plainly outside
/// a container, or its own container is listed on the host's network. When
/// it can't tell, no: reading its own network instead would make a quiet,
/// wrong baseline.
pub fn on_host_network(summaries: &[ContainerSummary], own_id: &str, outside: bool) -> bool {
    if outside {
        return true;
    }
    summaries.iter().any(|summary| {
        summary.id.as_deref().is_some_and(|id| is_own(id, own_id))
            && summary
                .host_config
                .as_ref()
                .and_then(|config| config.network_mode.as_deref())
                == Some("host")
    })
}

/// [`on_host_network`], asking the container list itself. No list (no
/// socket, or it can't be read) inside a container: no.
pub async fn sees_host_network(docker: Option<&Docker>) -> bool {
    let outside = outside_a_container();
    if outside {
        return true;
    }
    let Some(docker) = docker else {
        return false;
    };
    let listed = docker
        .list_containers(Some(
            ListContainersOptionsBuilder::default().all(false).build(),
        ))
        .await
        .unwrap_or_default();
    own_network_is_hosts(docker, &listed, &crate::containers::own_id(), outside).await
}

/// [`on_host_network`], asking about Ghostship's own container when the list
/// doesn't say: Podman's leaves the network out (tried on 5.4, 2026-12-23).
async fn own_network_is_hosts(
    docker: &Docker,
    summaries: &[ContainerSummary],
    own_id: &str,
    outside: bool,
) -> bool {
    if on_host_network(summaries, own_id, outside) {
        return true;
    }
    let Some(id) = unsaid_own(summaries, own_id) else {
        return false;
    };
    docker
        .inspect_container(id, None::<InspectContainerOptions>)
        .await
        .ok()
        .and_then(|found| found.host_config)
        .and_then(|config| config.network_mode)
        .is_some_and(|mode| mode == "host")
}

/// Ghostship's own container in the list, when its network isn't there.
fn unsaid_own<'a>(summaries: &'a [ContainerSummary], own_id: &str) -> Option<&'a str> {
    summaries
        .iter()
        .find(|summary| {
            summary.id.as_deref().is_some_and(|id| is_own(id, own_id))
                && summary
                    .host_config
                    .as_ref()
                    .is_none_or(|config| config.network_mode.is_none())
        })?
        .id
        .as_deref()
}

// ----------------------------------------------------------------- risks

fn summary_name(summary: &ContainerSummary) -> String {
    summary
        .names
        .as_ref()
        .and_then(|names| names.first())
        .map(|name| text(name.trim_start_matches('/'), 100))
        .unwrap_or_default()
}

/// The rights each container has that make it as strong as the machine,
/// and whether any was left out. Only `Privileged` needs `inspect` (asked
/// once per container id, the rest of its answer dropped unread; a failed
/// answer isn't kept, and that container is left out this time).
async fn risks(
    docker: &Docker,
    summaries: &[ContainerSummary],
    own_id: &str,
    cache: &PrivilegedCache,
) -> (Vec<Risk>, bool) {
    let mut cut = summaries.len() > MAX_RISKS;
    let ids: Vec<String> = summaries.iter().filter_map(|s| s.id.clone()).collect();
    if let Ok(mut known) = cache.lock() {
        known.retain(|id, _| ids.contains(id));
    }
    let mut out = Vec::new();
    for summary in summaries.iter().take(MAX_RISKS) {
        let Some(id) = summary.id.clone() else {
            continue;
        };
        if is_own(&id, own_id) {
            continue;
        }
        let cached = cache.lock().ok().and_then(|known| known.get(&id).cloned());
        let inspected = match cached {
            Some(inspected) => inspected,
            None => {
                let Ok(found) = docker
                    .inspect_container(&id, None::<InspectContainerOptions>)
                    .await
                else {
                    cut = true;
                    continue;
                };
                // Only these four facts; the rest of the answer (with the
                // environment) is dropped here, unread.
                let config = found.host_config.unwrap_or_default();
                let all_devices: Vec<String> = config
                    .devices
                    .clone()
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|device| device.path_on_host)
                    .collect();
                let (devices, dangerous_devices) =
                    ghostship_proto::hostwatch::devices_to_send(&all_devices);
                let asked = Inspected {
                    dangerous_devices,
                    privileged: config.privileged.unwrap_or(false),
                    strong_caps: ghostship_proto::hostwatch::strong_caps(
                        &config.cap_add.unwrap_or_default(),
                    ),
                    pid_host: config.pid_mode.as_deref() == Some("host"),
                    devices,
                };
                if let Ok(mut known) = cache.lock() {
                    known.insert(id.clone(), asked.clone());
                }
                asked
            }
        };
        let host_network = summary
            .host_config
            .as_ref()
            .and_then(|config| config.network_mode.as_deref())
            == Some("host");
        let mounts = crate::inventory::detail(summary).mounts;
        let socket = mounts.iter().any(|mount| mount.socket);
        let mut host_roots: Vec<String> = summary
            .mounts
            .as_deref()
            .unwrap_or_default()
            .iter()
            .filter_map(|mount| mount.source.as_deref())
            .filter_map(ghostship_proto::hostwatch::host_root)
            .collect();
        // All of them judged before the list is cut.
        host_roots.sort();
        host_roots.dedup();
        host_roots.truncate(ghostship_proto::hostwatch::MAX_LIST);
        out.push(Risk {
            name: summary_name(summary),
            image: text(summary.image.as_deref().unwrap_or_default(), 200),
            privileged: inspected.privileged,
            host_network,
            socket,
            strong_caps: inspected.strong_caps,
            pid_host: inspected.pid_host,
            devices: inspected.devices,
            dangerous_devices: inspected.dangerous_devices,
            host_roots,
        });
    }
    (out, cut)
}

// ----------------------------------------------------------------- files

/// A compose file's name: `compose.yaml` and the like, and override files.
pub fn is_compose_name(name: &str) -> bool {
    matches!(
        name,
        "compose.yaml" | "compose.yml" | "docker-compose.yaml" | "docker-compose.yml"
    ) || name.ends_with(".override.yaml")
        || name.ends_with(".override.yml")
}

/// Fingerprints of the compose files in the host's compose folders (and one
/// folder down), opened as safely as quadlet files.
pub fn compose_files(folders: &[std::path::PathBuf], key: &[u8]) -> Vec<WatchedFile> {
    let mut out: Vec<WatchedFile> = Vec::new();
    let top = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
    for (index, folder) in folders.iter().enumerate().take(4) {
        let Ok(dir) = rustix::fs::open(folder, top, Mode::empty()) else {
            continue;
        };
        let mut take = |dir: &std::os::fd::OwnedFd, name: &std::ffi::CStr, shown: String| {
            let base = shown.rsplit('/').next().unwrap_or(&shown).to_string();
            if out.len() >= MAX_COMPOSE_FILES || !is_compose_name(&base) {
                return;
            }
            let Some(contents) = crate::inventory::open_in(dir, name, false)
                .and_then(|fd| crate::inventory::read_at_most(fd, MAX_COMPOSE_BYTES))
            else {
                return;
            };
            out.push(WatchedFile {
                path: text(&format!("compose/{index}/{shown}"), 200),
                hmac: crate::inventory::keyed_hash(key, &contents),
            });
        };
        for name in crate::inventory::names_in(&dir) {
            let shown = name.to_string_lossy().to_string();
            if let Some(sub) = crate::inventory::open_in(&dir, &name, true) {
                for inner in crate::inventory::names_in(&sub) {
                    let inner_shown = format!("{shown}/{}", inner.to_string_lossy());
                    take(&sub, &inner, inner_shown);
                }
            } else {
                take(&dir, &name, shown);
            }
        }
    }
    out
}

/// Every watched file: quadlets, then compose files, at most [`MAX_FILES`],
/// and whether any was left out.
fn files(settings: &crate::config::Settings) -> Result<(Vec<WatchedFile>, bool), String> {
    if settings.quadlets.is_empty() && settings.compose.is_empty() {
        return Ok((Vec::new(), false));
    }
    let key = crate::inventory::hash_key(&settings.data)?;
    let mut all: Vec<WatchedFile> = crate::inventory::quadlets(&settings.quadlets, &key)
        .into_iter()
        .map(|file| WatchedFile {
            path: text(&format!("quadlets/{}/{}", file.folder, file.name), 200),
            hmac: file.hmac,
        })
        .collect();
    all.extend(compose_files(&settings.compose, &key));
    let cut = all.len() > MAX_FILES;
    all.truncate(MAX_FILES);
    Ok((all, cut))
}

// ------------------------------------------------------------------- ssh

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SshFile {
    at: i64,
    failed: u32,
    #[serde(default)]
    sources: Vec<String>,
}

/// The host timer's count of failed SSH logins, if the file is there,
/// small, well formed and fresh. Addresses that aren't addresses are
/// dropped.
pub fn parse_ssh(contents: &[u8], now: i64) -> Option<SshFailures> {
    if contents.len() as u64 > MAX_SSH_BYTES {
        return None;
    }
    let file: SshFile = serde_json::from_slice(contents).ok()?;
    let fresh = now.saturating_sub(SSH_FRESH_SECONDS)..=now.saturating_add(300);
    if !fresh.contains(&file.at) {
        return None;
    }
    Some(SshFailures {
        at: file.at,
        failed: file.failed,
        sources: file
            .sources
            .iter()
            .filter_map(|source| source.trim().parse::<std::net::IpAddr>().ok())
            .map(|address| address.to_string())
            .take(MAX_SOURCES)
            .collect(),
    })
}

fn ssh(path: &Path, now: i64) -> Option<SshFailures> {
    let parent = path.parent()?;
    let name = std::ffi::CString::new(path.file_name()?.as_encoded_bytes()).ok()?;
    let dir = rustix::fs::open(
        parent,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .ok()?;
    let fd = crate::inventory::open_in(&dir, &name, false)?;
    parse_ssh(&crate::inventory::read_at_most(fd, MAX_SSH_BYTES)?, now)
}

// --------------------------------------------------------------- the lot

/// One report, cut to fit one message. A part that couldn't be read is
/// `None`, never empty, so Bottleship doesn't take it for "all gone".
pub async fn report(
    docker: Option<&Docker>,
    settings: &crate::config::Settings,
    id: u64,
    now: i64,
    cache: &PrivilegedCache,
) -> HostWatchReport {
    let own_id = crate::containers::own_id();
    let listed = match docker {
        Some(docker) => docker
            .list_containers(Some(
                ListContainersOptionsBuilder::default().all(false).build(),
            ))
            .await
            .map_err(|error| eprintln!("Host watch couldn't read the container list: {error}"))
            .ok(),
        None => None,
    };
    let outside = outside_a_container();
    let on_host = match docker {
        Some(docker) => {
            let summaries = listed.as_deref().unwrap_or_default();
            own_network_is_hosts(docker, summaries, &own_id, outside).await
        }
        None => outside,
    };
    let mut truncated = false;
    let listening = on_host.then(|| {
        let (ports, cut) = listening(&settings.proc_dir);
        truncated |= cut;
        ports
    });
    let containers = match (docker, &listed) {
        (Some(docker), Some(summaries)) => {
            // Not the helper of Ghostship's own update.
            let summaries: Vec<ContainerSummary> = summaries
                .iter()
                .filter(|one| {
                    let labelled = one.labels.as_ref().is_some_and(|labels| {
                        labels.contains_key(crate::self_update::host::HELPER_LABEL)
                    });
                    !crate::self_update::helper_of_a_run(
                        &settings.data,
                        now,
                        &summary_name(one),
                        labelled,
                    )
                })
                .cloned()
                .collect();
            let (risks, cut) = risks(docker, &summaries, &own_id, cache).await;
            truncated |= cut;
            Some(risks)
        }
        _ => None,
    };
    let watched = {
        let settings = settings.clone();
        tokio::task::spawn_blocking(move || files(&settings))
            .await
            .unwrap_or_else(|_| Err("the file check stopped".to_string()))
    };
    let files = match watched {
        Ok((files, cut)) => {
            truncated |= cut;
            Some(files)
        }
        Err(why) => {
            eprintln!("Host watch couldn't fingerprint the files: {why}");
            None
        }
    };
    let ssh = settings.ssh_file.as_deref().and_then(|path| ssh(path, now));
    fitted(HostWatchReport {
        id,
        at: now,
        listening,
        containers,
        files,
        ssh,
        truncated,
    })
}

// ------------------------------------------------------- while away (#73)

/// What the last report Bottleship got said: the baseline Ghostship compares
/// with while Bottleship is away. Kept in `/data` so a restart keeps it.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LastSent {
    pub ports: Option<Vec<String>>,
    pub containers: Option<Vec<String>>,
    /// Containers with any of the machine's own powers.
    pub risky: Option<Vec<String>>,
    pub files: Option<Vec<(String, String)>>,
}

/// Failed SSH logins in one count that are worth a line while away (as
/// Bottleship's warning).
const AWAY_SSH: u32 = 20;
/// How often the machine is looked at while away.
const AWAY_SECONDS: u64 = 300;

fn risky(risk: &Risk) -> bool {
    risk.socket
        || risk.privileged
        || risk.host_network
        || risk.pid_host
        || !risk.strong_caps.is_empty()
        || !risk.host_roots.is_empty()
        || risk.dangerous_devices
}

fn last_path(data: &Path) -> std::path::PathBuf {
    data.join("hostwatch-last.json")
}

/// The facts of a report, as kept.
pub fn facts(report: &HostWatchReport) -> LastSent {
    LastSent {
        ports: report
            .listening
            .as_ref()
            .map(|ports| ports.iter().map(Listening::key).collect()),
        containers: report
            .containers
            .as_ref()
            .map(|risks| risks.iter().map(|r| r.name.clone()).collect()),
        risky: report.containers.as_ref().map(|risks| {
            risks
                .iter()
                .filter(|r| risky(r))
                .map(|r| r.name.clone())
                .collect()
        }),
        files: report.files.as_ref().map(|files| {
            files
                .iter()
                .map(|f| (f.path.clone(), f.hmac.clone()))
                .collect()
        }),
    }
}

/// Keeps the facts of a report Bottleship got (only a whole one: a cut
/// report would make everything past the cut look new).
pub fn remember_sent(data: &Path, report: &HostWatchReport) {
    if report.truncated {
        return;
    }
    if let Ok(json) = serde_json::to_vec(&facts(report))
        && let Err(error) = crate::config::write_private(&last_path(data), &json)
    {
        eprintln!("The last host watch report couldn't be kept: {error}");
    }
}

/// Forgets the last report kept (unpaired, or paired again): what it
/// kept about this host goes too (#221).
pub fn forget_sent(data: &Path) {
    let _ = std::fs::remove_file(last_path(data));
}

fn last_sent(data: &Path) -> Option<LastSent> {
    let bytes = std::fs::read(last_path(data)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// What is new since the last report Bottleship got: new ports, new
/// containers, containers newly given the machine's powers, changed or new
/// files, and a burst of failed SSH logins. A part either side couldn't
/// read is skipped.
pub fn changes(
    last: &LastSent,
    now: &HostWatchReport,
) -> Vec<(
    ghostship_proto::HostChange,
    String,
    ghostship_proto::conditions::Level,
)> {
    use ghostship_proto::HostChange;
    use ghostship_proto::conditions::Level;
    let mut out = Vec::new();
    let new_in = |before: &Option<Vec<String>>, after: Vec<String>| -> Vec<String> {
        match before {
            Some(before) => after.into_iter().filter(|x| !before.contains(x)).collect(),
            None => Vec::new(),
        }
    };
    let seen = facts(now);
    if let Some(ports) = seen.ports {
        for port in new_in(&last.ports, ports) {
            out.push((HostChange::Port, port, Level::Warning));
        }
    }
    if let Some(containers) = seen.containers {
        for name in new_in(&last.containers, containers) {
            if !name.ends_with("-ghostship-old") {
                out.push((HostChange::Container, name, Level::Warning));
            }
        }
    }
    if let Some(risky) = seen.risky {
        for name in new_in(&last.risky, risky) {
            out.push((HostChange::Rights, name, Level::Critical));
        }
    }
    if let (Some(before), Some(files)) = (&last.files, seen.files) {
        for (path, hmac) in files {
            if before.iter().all(|(p, h)| p != &path || h != &hmac) {
                out.push((HostChange::File, path, Level::Warning));
            }
        }
    }
    if let Some(ssh) = &now.ssh
        && ssh.failed > AWAY_SSH
    {
        let level = if ssh.failed > 200 {
            Level::Critical
        } else {
            Level::Warning
        };
        out.push((HostChange::Ssh, "SSH".to_string(), level));
    }
    out
}

/// Runs for as long as Ghostship does: while Bottleship is away, looks at
/// the machine every 5 minutes and notes what is new since the last report
/// Bottleship got. Only while `hostwatch` is allowed.
pub async fn keep_watching_away(settings: crate::config::Settings) {
    let cache: PrivilegedCache = Arc::default();
    let mut docker: Option<Docker> = None;
    let mut every = tokio::time::interval(std::time::Duration::from_secs(AWAY_SECONDS));
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        let now = crate::link::now();
        if !crate::away::away_now(now) || !settings.allows_now("hostwatch") {
            continue;
        }
        let Some(last) = last_sent(&settings.data) else {
            continue;
        };
        if docker.is_none() {
            docker = crate::containers::connect(&settings.socket).ok();
        }
        let seen = tokio::time::timeout(
            std::time::Duration::from_secs(60),
            report(docker.as_ref(), &settings, 0, now, &cache),
        )
        .await;
        if let Ok(seen) = seen {
            crate::away::note_host_watch(&settings.data, &changes(&last, &seen), now);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    use bollard::models::ContainerSummaryHostConfig;

    const TCP: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 00000000:0016 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 1234 1 0 100 0 0 10 0
   1: 0100007F:0277 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 1235 1 0 100 0 0 10 0
   2: 0F02000A:0016 1402000A:D3C4 01 00000000:00000000 02:000A7B2E 00000000     0        0 1236 4 0 20 10 -1
";
    const TCP6: &str = "  sl  local_address                         remote_address                        st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 00000000000000000000000000000000:0016 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 1 1 0 100 0 0 10 0
   1: 00000000000000000000000001000000:1F90 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 1 1 0 100 0 0 10 0
";

    #[test]
    fn only_listening_sockets_are_read() {
        let found = parse_tcp(TCP, false);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].key(), "tcp 0.0.0.0:22");
        assert_eq!(found[1].key(), "tcp 127.0.0.1:631");
        let found = parse_tcp(TCP6, true);
        assert_eq!(found[0].key(), "tcp6 [::]:22");
        assert_eq!(found[1].key(), "tcp6 [::1]:8080");
        assert!(parse_tcp("header\n   0: nonsense", false).is_empty());
    }

    #[test]
    fn listening_reads_both_tables_from_a_proc_folder() {
        let proc_dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(proc_dir.path().join("net")).unwrap();
        std::fs::write(proc_dir.path().join("net/tcp"), TCP).unwrap();
        std::fs::write(proc_dir.path().join("net/tcp6"), TCP6).unwrap();
        let (ports, cut) = listening(proc_dir.path());
        assert_eq!((ports.len(), cut), (4, false));
    }

    fn summary(id: &str, mode: &str) -> ContainerSummary {
        ContainerSummary {
            id: Some(id.into()),
            host_config: Some(ContainerSummaryHostConfig {
                network_mode: Some(mode.into()),
                annotations: None,
            }),
            ..ContainerSummary::default()
        }
    }

    #[test]
    fn ports_are_read_only_on_the_hosts_network() {
        let bridge = "aaaa1111bbbb2222cccc";
        let host = "dddd3333eeee4444ffff";
        let list = vec![summary(bridge, "bridge"), summary(host, "host")];
        assert!(!on_host_network(&list, &bridge[..12], false));
        assert!(on_host_network(&list, &host[..12], false));
        // Not found, a short or made-up id, or no list: can't tell, so no.
        assert!(!on_host_network(&list, "the-machines-hostname", false));
        assert!(!on_host_network(&list, "dddd", false));
        assert!(!on_host_network(&[], &host[..12], false));
        // Plainly outside a container: it sees the machine's network.
        assert!(on_host_network(&[], "", true));
        // Podman's list leaves the network out: only then, and only for
        // Ghostship's own container, is the engine asked about it.
        let podman = ContainerSummary {
            id: Some(host.into()),
            ..ContainerSummary::default()
        };
        assert_eq!(unsaid_own(&list, &bridge[..12]), None);
        assert_eq!(
            unsaid_own(std::slice::from_ref(&podman), &bridge[..12]),
            None
        );
        assert_eq!(unsaid_own(&[podman], &host[..12]), Some(host));
    }

    #[test]
    fn an_extreme_ssh_time_is_refused_not_overflowed() {
        let file = br#"{"at":-9223372036854775808,"failed":1}"#;
        assert!(parse_ssh(file, 1000).is_none());
        let file = br#"{"at":9223372036854775807,"failed":1}"#;
        assert!(parse_ssh(file, i64::MAX - 10).is_some());
        assert!(parse_ssh(file, 1000).is_none());
    }

    #[test]
    fn while_away_only_what_is_new_is_noted() {
        use ghostship_proto::HostChange;
        let port = |n: u16| Listening {
            protocol: "tcp".into(),
            address: "0.0.0.0".into(),
            port: n,
        };
        let before = HostWatchReport {
            listening: Some(vec![port(22)]),
            containers: Some(vec![Risk {
                name: "app".into(),
                ..Risk::default()
            }]),
            files: Some(vec![WatchedFile {
                path: "compose/0/a.yaml".into(),
                hmac: "aa".into(),
            }]),
            ..HostWatchReport::default()
        };
        let last = facts(&before);
        // Nothing new: nothing noted.
        assert!(changes(&last, &before).is_empty());
        let mut evil = Risk {
            name: "miner".into(),
            ..Risk::default()
        };
        evil.privileged = true;
        let after = HostWatchReport {
            listening: Some(vec![port(22), port(4444)]),
            containers: Some(vec![
                Risk {
                    name: "app".into(),
                    ..Risk::default()
                },
                Risk {
                    name: "app-ghostship-old".into(),
                    ..Risk::default()
                },
                evil,
            ]),
            files: Some(vec![WatchedFile {
                path: "compose/0/a.yaml".into(),
                hmac: "bb".into(),
            }]),
            ssh: Some(SshFailures {
                at: 1,
                failed: 300,
                sources: Vec::new(),
            }),
            ..HostWatchReport::default()
        };
        let found: Vec<(HostChange, String)> = changes(&last, &after)
            .into_iter()
            .map(|(what, subject, _)| (what, subject))
            .collect();
        assert_eq!(
            found,
            vec![
                (HostChange::Port, "tcp 0.0.0.0:4444".to_string()),
                (HostChange::Container, "miner".to_string()),
                (HostChange::Rights, "miner".to_string()),
                (HostChange::File, "compose/0/a.yaml".to_string()),
                (HostChange::Ssh, "SSH".to_string()),
            ]
        );
        // A part that couldn't be read either side is skipped.
        let unread = HostWatchReport {
            listening: None,
            containers: None,
            files: None,
            ..after.clone()
        };
        assert_eq!(changes(&last, &unread).len(), 1);
    }

    #[test]
    fn a_cut_report_is_never_the_baseline() {
        let data = tempfile::tempdir().unwrap();
        let cut = HostWatchReport {
            truncated: true,
            listening: Some(Vec::new()),
            ..HostWatchReport::default()
        };
        remember_sent(data.path(), &cut);
        assert!(last_sent(data.path()).is_none());
        let whole = HostWatchReport {
            listening: Some(Vec::new()),
            ..HostWatchReport::default()
        };
        remember_sent(data.path(), &whole);
        assert!(last_sent(data.path()).is_some());
    }

    #[test]
    fn compose_names() {
        for yes in [
            "compose.yaml",
            "docker-compose.yml",
            "docker-compose.override.yml",
            "x.override.yaml",
        ] {
            assert!(is_compose_name(yes), "{yes}");
        }
        for no in ["compose.yaml.bak", ".env", "README.md"] {
            assert!(!is_compose_name(no), "{no}");
        }
    }

    #[test]
    fn compose_files_are_fingerprinted_safely() {
        let folder = tempfile::tempdir().unwrap();
        let p = folder.path();
        std::fs::create_dir(p.join("media")).unwrap();
        std::fs::write(p.join("media/compose.yaml"), "services: {}\n").unwrap();
        std::fs::write(p.join("media/.env"), "PASSWORD=x\n").unwrap();
        std::os::unix::fs::symlink("/etc/passwd", p.join("compose.yml")).unwrap();
        let found = compose_files(&[p.to_path_buf()], &[3u8; 32]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, "compose/0/media/compose.yaml");
        assert_eq!(found[0].hmac.len(), 64);
    }

    #[test]
    fn the_ssh_file_is_read_only_when_fresh_and_well_formed() {
        let good =
            br#"{"at":1000,"failed":42,"sources":["203.0.113.5","not an address","2001:db8::1"]}"#;
        let read = parse_ssh(good, 1100).unwrap();
        assert_eq!(read.failed, 42);
        assert_eq!(
            read.sources,
            vec!["203.0.113.5".to_string(), "2001:db8::1".to_string()]
        );
        // Too old, from the future, unknown fields, too big, broken.
        assert!(parse_ssh(good, 1000 + SSH_FRESH_SECONDS + 1).is_none());
        assert!(parse_ssh(good, 0).is_none());
        assert!(parse_ssh(br#"{"at":1000,"failed":1,"user":"root"}"#, 1000).is_none());
        let mut big = b"{\"at\":1000,\"failed\":1,\"sources\":[\"".to_vec();
        big.extend(std::iter::repeat_n(b'1', 5000));
        big.extend(b"\"]}");
        assert!(parse_ssh(&big, 1000).is_none());
        assert!(parse_ssh(b"{", 1000).is_none());
    }

    #[test]
    fn many_sources_are_cut() {
        let many: Vec<String> = (0..20).map(|n| format!("\"192.168.104.{n}\"")).collect();
        let file = format!("{{\"at\":5,\"failed\":3,\"sources\":[{}]}}", many.join(","));
        assert_eq!(
            parse_ssh(file.as_bytes(), 5).unwrap().sources.len(),
            MAX_SOURCES
        );
    }
}

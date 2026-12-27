//! Updating a container (step 44d): the newest image for the same tag, the
//! container made again from its own settings the way Watchtower does (labels
//! kept, so compose still knows it), and put back as it was if the new one
//! fails its health check or stops while it is watched. No compose files are
//! read; the old image is kept; volumes are never removed.

use crate::progress::Tracker;
use ghostship_proto::progress::Step;
use std::collections::HashMap;
use std::time::Duration;

use bollard::Docker;
use bollard::models::{
    ContainerConfig, ContainerCreateBody, EndpointSettings, HealthStatusEnum, HostConfig,
    ImageConfig, NetworkConnectRequest, NetworkingConfig,
};
use bollard::query_parameters::{
    CreateContainerOptionsBuilder, CreateImageOptionsBuilder, RemoveContainerOptionsBuilder,
    RenameContainerOptionsBuilder, StopContainerOptionsBuilder, TagImageOptionsBuilder,
};

use crate::containers::Target;

/// How long the new container must keep running.
pub const WATCH_SECONDS: u64 = 120;
/// The longest a container still starting is waited for (see
/// [`health_wait`]). Its own times often come from the image, and the old
/// container is stopped meanwhile. Bottleship accepts an outcome for
/// `UPDATE_ANSWER_SECONDS`, which has to cover this and the download.
const LONGEST_HEALTH_WAIT: Duration = Duration::from_secs(10 * 60);
/// How long a download of the new image may take.
const PULL_SECONDS: u64 = 15 * 60;
/// The old container's name while the new one is tried.
pub const OLD_SUFFIX: &str = "-ghostship-old";

/// What an update came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Already the newest image for its tag: nothing changed.
    UpToDate,
    /// Running the new image.
    Updated,
    /// The new one failed; the old one is back. Why.
    PutBack(String),
    /// Nothing changed (refused, or the download failed). Why.
    NotUpdated(String),
    /// It went wrong and couldn't be put back: the app may be down. Why.
    Broken(String),
    /// Broken for now: the journal is kept and Ghostship goes on trying.
    Unsettled(String),
}

impl Outcome {
    /// Its kind and words for Bottleship.
    pub fn report(&self, name: &str) -> (ghostship_proto::UpdateOutcome, String) {
        use ghostship_proto::UpdateOutcome as Kind;
        match self {
            Self::UpToDate => (Kind::UpToDate, format!("{name} is already up to date")),
            Self::Updated => (Kind::Updated, format!("updated {name}")),
            Self::PutBack(why) => (
                Kind::PutBack,
                format!("{name}'s update was put back: {why}"),
            ),
            Self::NotUpdated(why) => (Kind::NotUpdated, format!("{name} wasn't updated: {why}")),
            Self::Broken(why) => (
                Kind::Broken,
                format!("{name}'s update went wrong: {why}. Check it by hand"),
            ),
            Self::Unsettled(why) => (Kind::Broken, format!("{name}'s update went wrong: {why}")),
        }
    }
}

fn said(error: &bollard::errors::Error) -> String {
    format!(
        "Docker said: {}",
        error.to_string().chars().take(200).collect::<String>()
    )
}

/// The image reference to download again, with its tag (Docker would
/// download every tag of a reference without one). `None` if it is pinned
/// to one image (a digest or an image id): nothing can change.
pub fn reference(image: &str) -> Option<String> {
    let image = image.trim();
    if image.is_empty()
        || image.contains('@')
        || image.starts_with("sha256:")
        || (image.len() == 64 && image.chars().all(|c| c.is_ascii_hexdigit()))
    {
        return None;
    }
    let name_part = image.rsplit('/').next().unwrap_or(image);
    if name_part.contains(':') {
        Some(image.to_string())
    } else {
        Some(format!("{image}:latest"))
    }
}

/// The swappiness to give the new container. Only cgroup version 1 has the
/// setting; Podman says 0 for a container that never had one, and on version 2
/// the new container would then not start ("cannot set memory swappiness with
/// cgroupv2"). An engine that doesn't say its version is taken as version 2.
fn swappiness_for_new(old: Option<i64>, cgroup_version: Option<&str>) -> Option<i64> {
    old.filter(|_| cgroup_version == Some("1"))
}

/// Leaves out what an engine refuses for a container that shares someone
/// else's spaces. Inspect shows these values all the same, and making the
/// container again with them fails (Podman 5.4 and 6.2, tried 2026-12-24):
/// a hostname or domain name where the hostname space is the host's or
/// another container's ("cannot set hostname when running in the host UTS
/// namespace"), and a size for shared memory where that space is the
/// host's or there is none ("cannot set shmsize when running in the host
/// IPC Namespace"). Neither was ever this container's own setting. A
/// container with its own spaces is left exactly as it is.
fn leave_out_what_shared_spaces_refuse(body: &mut ContainerCreateBody, host: &mut HostConfig) {
    let own_hostname_space = host
        .uts_mode
        .as_deref()
        .is_none_or(|mode| mode.is_empty() || mode == "private");
    if !own_hostname_space {
        body.hostname = None;
        body.domainname = None;
    }
    if matches!(host.ipc_mode.as_deref(), Some("host" | "none")) {
        host.shm_size = None;
    }
}

/// The container's settings for making it again on a new image: what the
/// old image set by default is left out, so the new image's defaults apply
/// (its PATH, its command, its version label), while everything set for this
/// container is kept.
pub fn settings_for_new(
    config: &ContainerConfig,
    old_image: Option<&ImageConfig>,
    id: &str,
    image: &str,
) -> ContainerCreateBody {
    let same_vec = |own: &Option<Vec<String>>, image: Option<&Option<Vec<String>>>| {
        own.as_ref()
            .is_some_and(|own| image.and_then(Option::as_ref) == Some(own))
    };
    let minus = |own: &Option<Vec<String>>, image: Option<&Option<Vec<String>>>| {
        own.as_ref().map(|own| {
            own.iter()
                .filter(|item| {
                    !image
                        .and_then(Option::as_ref)
                        .is_some_and(|defaults| defaults.contains(item))
                })
                .cloned()
                .collect::<Vec<_>>()
        })
    };
    let image_env = old_image.map(|i| &i.env);
    let image_cmd = old_image.map(|i| &i.cmd);
    let image_entry = old_image.map(|i| &i.entrypoint);
    let image_ports = old_image.map(|i| &i.exposed_ports);
    let image_volumes = old_image.map(|i| &i.volumes);
    let image_shell = old_image.map(|i| &i.shell);
    let same_string = |own: &Option<String>, image: Option<&Option<String>>| {
        own.as_ref()
            .is_some_and(|own| image.and_then(Option::as_ref) == Some(own))
    };
    let labels = config.labels.as_ref().map(|labels| {
        labels
            .iter()
            .filter(|(key, value)| {
                // Ghostship's own labels always stay.
                key.starts_with("ghostship.")
                    || !old_image
                        .and_then(|i| i.labels.as_ref())
                        .is_some_and(|defaults| defaults.get(*key) == Some(*value))
            })
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect::<HashMap<_, _>>()
    });
    // Docker names a container's host after its short id unless told
    // otherwise: the new one gets its own.
    let hostname = config
        .hostname
        .clone()
        .filter(|name| !(name.len() >= 12 && id.starts_with(name.as_str())));
    // When the container's entrypoint was set by the image but its command by
    // the container, both are kept (Docker clears the command otherwise).
    // Both unset counts as the image's too. Unknown old image: kept as is.
    let from_image = |own: &Option<Vec<String>>, image: Option<&Option<Vec<String>>>| {
        image.is_some_and(|image| empty_is_none(image) == empty_is_none(own))
    };
    let entrypoint_from_image = from_image(&config.entrypoint, image_entry);
    let cmd_from_image = from_image(&config.cmd, image_cmd);
    ContainerCreateBody {
        hostname,
        domainname: config.domainname.clone(),
        // Always kept: a new image without USER would otherwise run as root.
        user: config.user.clone(),
        attach_stdin: config.attach_stdin,
        attach_stdout: config.attach_stdout,
        attach_stderr: config.attach_stderr,
        exposed_ports: minus(&config.exposed_ports, image_ports).filter(|p| !p.is_empty()),
        tty: config.tty,
        open_stdin: config.open_stdin,
        stdin_once: config.stdin_once,
        env: minus(&config.env, image_env),
        cmd: if cmd_from_image && entrypoint_from_image {
            None
        } else {
            config.cmd.clone()
        },
        healthcheck: config
            .healthcheck
            .clone()
            .filter(|own| old_image.and_then(|i| i.healthcheck.as_ref()) != Some(own)),
        args_escaped: None,
        image: Some(image.to_string()),
        volumes: minus(&config.volumes, image_volumes).filter(|v| !v.is_empty()),
        working_dir: config
            .working_dir
            .clone()
            .filter(|_| !same_string(&config.working_dir, old_image.map(|i| &i.working_dir))),
        entrypoint: if entrypoint_from_image {
            None
        } else {
            config.entrypoint.clone()
        },
        network_disabled: config.network_disabled,
        on_build: None,
        labels,
        stop_signal: config
            .stop_signal
            .clone()
            .filter(|_| !same_string(&config.stop_signal, old_image.map(|i| &i.stop_signal))),
        stop_timeout: config.stop_timeout,
        shell: if same_vec(&config.shell, image_shell) {
            None
        } else {
            config.shell.clone()
        },
        host_config: None,
        networking_config: None,
    }
}

fn empty_is_none(list: &Option<Vec<String>>) -> Option<&Vec<String>> {
    list.as_ref().filter(|list| !list.is_empty())
}

/// A network's settings as the user gave them (aliases, a fixed address,
/// links), without what Docker filled in for this one container.
pub fn endpoint_for_new(endpoint: &EndpointSettings, id: &str) -> EndpointSettings {
    let short = id.get(..12).unwrap_or(id);
    EndpointSettings {
        ipam_config: endpoint.ipam_config.clone(),
        links: endpoint.links.clone(),
        aliases: endpoint
            .aliases
            .as_ref()
            .map(|aliases| {
                aliases
                    .iter()
                    .filter(|alias| alias.as_str() != short && !id.starts_with(alias.as_str()))
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .filter(|aliases| !aliases.is_empty()),
        driver_opts: endpoint.driver_opts.clone(),
        gw_priority: endpoint.gw_priority,
        ..Default::default()
    }
}

/// One update at a time on this machine (however many connections come
/// and go).
static ONE_AT_A_TIME: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
/// The names and ids of containers being updated: every action on them is
/// refused until the update is over.
static BUSY: std::sync::LazyLock<std::sync::Mutex<std::collections::HashSet<String>>> =
    std::sync::LazyLock::new(Default::default);

fn busy_set() -> std::sync::MutexGuard<'static, std::collections::HashSet<String>> {
    BUSY.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Whether any container is being acted on now.
pub fn any_busy() -> bool {
    !busy_set().is_empty()
}

/// Whether a container (by name or id) is in the middle of an update, or is
/// the old one kept aside by one.
pub fn is_busy(target: &Target) -> bool {
    if target.name.ends_with(OLD_SUFFIX) {
        return true;
    }
    let busy = busy_set();
    busy.contains(&target.name) || busy.contains(&target.id)
}

/// Keeps names and ids marked busy until dropped.
pub struct Claim(Vec<String>);

impl Claim {
    /// Holding nothing yet: what [`make`] makes is added.
    #[must_use]
    pub fn none() -> Self {
        Self(Vec::new())
    }

    /// Claims a container (its name and id) for one action or update, or
    /// `None` if something already holds it (checked and taken at once).
    pub fn take(target: &Target) -> Option<Self> {
        if target.name.ends_with(OLD_SUFFIX) {
            return None;
        }
        Self::of([target.name.as_str(), target.id.as_str()])
    }

    /// All of `keys` (the empty ones aside), or none of them.
    fn of<'a>(keys: impl IntoIterator<Item = &'a str>) -> Option<Self> {
        let keys: Vec<String> = keys
            .into_iter()
            .filter(|key| !key.is_empty())
            .map(str::to_string)
            .collect();
        let mut busy = busy_set();
        if keys.iter().any(|key| busy.contains(key)) {
            return None;
        }
        for key in &keys {
            busy.insert(key.clone());
        }
        Some(Self(keys))
    }

    fn add(&mut self, key: &str) {
        busy_set().insert(key.to_string());
        self.0.push(key.to_string());
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        let mut busy = busy_set();
        for key in &self.0 {
            busy.remove(key);
        }
    }
}

/// `docker.io/library/nginx` and `nginx` are the same repository.
pub(crate) fn normal_repository(repository: &str) -> &str {
    let without = repository
        .strip_prefix("docker.io/")
        .or_else(|| repository.strip_prefix("index.docker.io/"))
        .unwrap_or(repository);
    without.strip_prefix("library/").unwrap_or(without)
}

/// The labels that say "update this from its registry", set on the
/// container itself (Podman's own auto-update label, or Ghostship's).
const UPDATE_LABELS: [(&str, &str); 2] = [
    ("io.containers.autoupdate", "registry"),
    ("ghostship.update", "registry"),
];

/// Whether the container itself (not its image) says to update it from its
/// registry. Dozzle's `dev.dozzle.update=auto` (or `ghostship.update=auto`) says so too, and
/// `update=off` never lets it, whatever else says so (C6 Task 9).
pub fn opted_in(
    labels: &HashMap<String, String>,
    image_labels: Option<&HashMap<String, String>>,
) -> bool {
    match ghostship_proto::labels::update(labels) {
        Some(false) => return false,
        Some(true) if image_labels.and_then(ghostship_proto::labels::update) != Some(true) => {
            return true;
        }
        _ => {}
    }
    UPDATE_LABELS.iter().any(|(key, value)| {
        labels.get(*key).map(String::as_str) == Some(*value)
            && image_labels
                .and_then(|image| image.get(*key))
                .map(String::as_str)
                != Some(*value)
    })
}

/// The registry a reference names: its first part if that looks like a
/// host (a dot, a port, or localhost), else Docker Hub.
pub fn registry_of(reference: &str) -> &str {
    match reference.split_once('/') {
        Some((first, _)) if first.contains('.') || first.contains(':') || first == "localhost" => {
            first
        }
        _ => "docker.io",
    }
}

/// A registry on this machine itself.
pub fn is_loopback(registry: &str) -> bool {
    let host = registry
        .rsplit_once(':')
        .filter(|(_, port)| port.chars().all(|c| c.is_ascii_digit()))
        .map_or(registry, |(host, _)| host);
    host == "localhost" || host.starts_with("127.") || host == "[::1]" || host == "::1"
}

/// Whether the engine behind `docker` is Podman.
pub async fn is_podman(docker: &Docker) -> bool {
    docker.version().await.is_ok_and(|version| {
        version
            .components
            .iter()
            .flatten()
            .any(|component| component.name.to_ascii_lowercase().contains("podman"))
    })
}

/// Why the image's origin can't be trusted for a download, or `None`.
/// Podman can't confirm where an image came from (it reports a digest for
/// any named image), and a registry on this machine could be anything's:
/// both need the container's own say-so (see [`UPDATE_LABELS`]). With
/// Docker, the registry must confirm it has the very image running now.
async fn origin_refusal(
    docker: &Docker,
    name: &str,
    reference: &str,
    old: &bollard::models::ContainerInspectResponse,
    old_image: &bollard::models::ImageInspect,
    login: Option<&bollard::auth::DockerCredentials>,
) -> Option<String> {
    let labels = old
        .config
        .as_ref()
        .and_then(|config| config.labels.clone())
        .unwrap_or_default();
    let image_labels = old_image
        .config
        .as_ref()
        .and_then(|config| config.labels.as_ref());
    // `dev.dozzle.update=off` / `ghostship.update=off` (C6 Task 9): never, from anywhere.
    if ghostship_proto::labels::update(&labels) == Some(false) {
        return Some(format!(
            "{name} isn't updated: it has the label update=off (dev.dozzle.update or ghostship.update)"
        ));
    }
    let say_so = opted_in(&labels, image_labels);
    let registry = registry_of(reference);
    let podman = is_podman(docker).await;
    if (podman || is_loopback(registry)) && !say_so {
        let why = if podman {
            "Podman can't confirm where its image came from"
        } else {
            "its registry is on this machine"
        };
        return Some(format!(
            "{name} isn't updated: {why}. To allow it, give the container (not its image) the label io.containers.autoupdate=registry (AutoUpdate=registry in a quadlet)"
        ));
    }
    if podman {
        return None;
    }
    let (repository, _) = split_reference(reference);
    let digest = old_image.repo_digests.iter().flatten().find_map(|entry| {
        let (repo, digest) = entry.split_once('@')?;
        (normal_repository(repo) == normal_repository(repository)).then(|| digest.to_string())
    });
    let Some(digest) = digest else {
        return Some(format!(
            "{name}'s image was built or loaded on this machine, not downloaded from {repository}: there is nothing to download"
        ));
    };
    match docker
        .inspect_registry_image(&format!("{repository}@{digest}"), login.cloned())
        .await
    {
        Ok(_) => None,
        Err(error) => Some(format!(
            "{registry} couldn't confirm it has {name}'s image ({}), so nothing was downloaded",
            said(&error)
        )),
    }
}

/// Why this container can't be updated, checked before anything changes
/// (and before Bottleship is told "updating"); `None` if it can.
/// `login`: the machine's login for the image's registry, if it has one
/// (Ghostship's registry logins, C2), used to confirm and to download.
pub async fn refusal(
    docker: &Docker,
    target: &Target,
    login: Option<&bollard::auth::DockerCredentials>,
) -> Result<Option<String>, String> {
    refusal_for(docker, target, login, true).await
}

/// [`refusal`], for making it again without downloading when `!pull`
/// (Recreate, C5 Task 4): an image pinned or made here is fine then.
pub async fn refusal_for(
    docker: &Docker,
    target: &Target,
    login: Option<&bollard::auth::DockerCredentials>,
    pull: bool,
) -> Result<Option<String>, String> {
    let old = docker
        .inspect_container(&target.id, None)
        .await
        .map_err(|e| said(&e))?;
    let name = &target.name;
    let wanted = old
        .config
        .as_ref()
        .and_then(|config| config.image.clone())
        .unwrap_or_default();
    let reference = match reference(&wanted) {
        Some(reference) => reference,
        None if !pull => wanted.clone(),
        None => {
            let shown: String = wanted.chars().take(80).collect();
            return Ok(Some(format!(
                "{name} is pinned to one exact image ({shown}): there is nothing newer for it"
            )));
        }
    };
    let host = old.host_config.clone().unwrap_or_default();
    // (A quadlet is always --rm: it is put back by its tag and systemd, not
    // by keeping the old container.)
    if host.auto_remove == Some(true) && !crate::containers::is_quadlet(target) {
        return Ok(Some(format!(
            "{name} removes itself when stopped (--rm), so it can't be put back if the update fails"
        )));
    }
    // Only an image that came from a registry is downloaded again, from the
    // same repository: one built or loaded here could otherwise be swapped
    // for someone else's image of the same name.
    let old_image = docker
        .inspect_image(old.image.as_deref().unwrap_or_default())
        .await
        .map_err(|e| said(&e))?;
    if pull
        && let Some(why) = origin_refusal(docker, name, &reference, &old, &old_image, login).await
    {
        return Ok(Some(why));
    }
    // Containers that share this one's network, processes or volumes would
    // lose them when it is made again.
    let own_id = old.id.clone().unwrap_or_default();
    let others = docker
        .list_containers(Some(
            bollard::query_parameters::ListContainersOptionsBuilder::default()
                .all(true)
                .build(),
        ))
        .await
        .map_err(|e| said(&e))?;
    let names_it = |value: &str| {
        !value.is_empty()
            && (value == name.as_str() || (value.len() >= 12 && own_id.starts_with(value)))
    };
    for other in others.iter().take(200) {
        let Some(other_id) = other.id.as_deref() else {
            continue;
        };
        if other_id == own_id {
            continue;
        }
        let Ok(found) = docker.inspect_container(other_id, None).await else {
            continue;
        };
        let other_host = found.host_config.unwrap_or_default();
        let shares = [
            &other_host.network_mode,
            &other_host.pid_mode,
            &other_host.ipc_mode,
        ]
        .into_iter()
        .flatten()
        .any(|mode| mode.strip_prefix("container:").is_some_and(names_it))
            || other_host
                .volumes_from
                .iter()
                .flatten()
                .any(|from| names_it(from.split(':').next().unwrap_or("")));
        if shares {
            let other_name = found
                .name
                .unwrap_or_default()
                .trim_start_matches('/')
                .to_string();
            return Ok(Some(format!(
                "{other_name} shares {name}'s network, processes or volumes, and would lose them: update it by hand"
            )));
        }
    }
    Ok(None)
}

/// What a crash in the middle of an update leaves to undo: written (and
/// flushed to disk) before the old container is touched, again once the
/// new one exists, and when the update is decided; removed once it is over.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Journal {
    pub name: String,
    pub old_id: String,
    pub was_running: bool,
    /// The old container's restart policy and its retry count (turned off
    /// while it is aside, so a restart of the daemon can't run both).
    pub restart_policy: Option<String>,
    #[serde(default)]
    pub restart_retries: Option<i64>,
    /// The new container, once made: the only one a put-back removes.
    #[serde(default)]
    pub new_id: Option<String>,
    /// The new one passed: only the old one is left to remove.
    #[serde(default)]
    pub committed: bool,
    /// The engine may still be stopping the old one until then (seconds
    /// since 1970): it looks running, and stops after.
    #[serde(default)]
    pub stopping_until: Option<u64>,
}

/// On a new container: the id of the one it takes the place of, so a
/// put-back knows it also when Ghostship stopped before noting its id.
const REPLACES: &str = "io.bottleship.replaces";

/// Past its stop time the engine kills a container; this long after that.
const STOP_MARGIN_SECONDS: u64 = 15;

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// Whether a stop asked until `until` may still be going on. A time further
/// off than any stop takes is a clock that moved: not waited for.
fn still_stopping(until: Option<u64>, now: u64) -> bool {
    until.is_some_and(|until| now < until && until - now <= 100 + STOP_MARGIN_SECONDS)
}

fn journal_path(data: &std::path::Path) -> std::path::PathBuf {
    data.join("update-in-progress.json")
}

/// Notes down that an update is about to change its container. An error
/// stops it there.
pub type Changing = std::sync::Arc<dyn Fn() -> Result<(), String> + Send + Sync>;

tokio::task_local! {
    /// Set around one update, Recreate or Edit by whoever keeps a note of
    /// it, for a Ghostship stopped before it hears how that ended: a journal
    /// is gone once the update is decided, and a quadlet's update has none.
    pub static CHANGING: Changing;
}

/// Said just before the first change.
fn changing() -> Result<(), String> {
    CHANGING.try_with(|note| note()).unwrap_or(Ok(()))
}

/// Writes the journal and makes sure it is on disk (a power cut can't leave
/// it half written or missing).
fn write_journal(data: &std::path::Path, journal: &Journal) -> Result<(), String> {
    use std::io::Write;
    let text = serde_json::to_vec(journal).map_err(|e| e.to_string())?;
    let path = journal_path(data);
    let temporary = path.with_extension("tmp");
    let written = std::fs::File::create(&temporary)
        .and_then(|mut file| {
            file.write_all(&text)?;
            file.sync_all()
        })
        .and_then(|()| std::fs::rename(&temporary, &path))
        .and_then(|()| std::fs::File::open(data).and_then(|folder| folder.sync_all()));
    written.map_err(|e| {
        format!("the update couldn't be noted down ({e}), so nothing more was changed")
    })
}

fn clear_journal(data: &std::path::Path) {
    let _ = std::fs::remove_file(journal_path(data));
    if let Ok(folder) = std::fs::File::open(data) {
        let _ = folder.sync_all();
    }
}

fn restart_policy(name: Option<&str>, retries: Option<i64>) -> bollard::models::RestartPolicy {
    use bollard::models::RestartPolicyNameEnum as Name;
    let name = match name {
        Some("always") => Name::ALWAYS,
        Some("unless-stopped") => Name::UNLESS_STOPPED,
        Some("on-failure") => Name::ON_FAILURE,
        _ => Name::NO,
    };
    bollard::models::RestartPolicy {
        maximum_retry_count: retries.filter(|_| name == Name::ON_FAILURE),
        name: Some(name),
    }
}

async fn set_restart_policy(
    docker: &Docker,
    id: &str,
    name: Option<&str>,
    retries: Option<i64>,
) -> Result<(), String> {
    docker
        .update_container(
            id,
            bollard::models::ContainerUpdateBody {
                restart_policy: Some(restart_policy(name, retries)),
                ..Default::default()
            },
        )
        .await
        .map_err(|e| said(&e))
}

/// Why a put-back didn't finish: try again later (the engine didn't answer),
/// or leave it to a person (something isn't as the journal says).
#[derive(Debug, Clone, PartialEq, Eq)]
enum NotPutBack {
    TryAgain(String),
    ByHand(String),
}

impl NotPutBack {
    fn why(&self) -> &str {
        match self {
            Self::TryAgain(why) | Self::ByHand(why) => why,
        }
    }
}

/// Left to a person, saying what else they have to put right: the old one's
/// restart policy was turned off for the update, so it may still be.
fn by_hand(journal: &Journal, why: impl Into<String>) -> NotPutBack {
    let mut why = why.into();
    if !matches!(journal.restart_policy.as_deref(), None | Some("" | "no")) {
        why.push_str("; the old one may not start by itself until its restart policy is set again");
    }
    NotPutBack::ByHand(why)
}

/// A container's name as the engine reports it (`/app` → `app`).
fn plain_name(name: Option<&str>) -> &str {
    name.unwrap_or_default().trim_start_matches('/')
}

/// Whether the engine still has the container `id` (none noted: it hasn't).
async fn still_there(docker: &Docker, id: Option<&str>) -> Result<bool, NotPutBack> {
    use bollard::errors::Error::DockerResponseServerError;
    let Some(id) = id else {
        return Ok(false);
    };
    match docker.inspect_container(id, None).await {
        Ok(_) => Ok(true),
        Err(DockerResponseServerError {
            status_code: 404, ..
        }) => Ok(false),
        Err(error) => Err(NotPutBack::TryAgain(said(&error))),
    }
}

/// The name the old one goes back to is free, or held by this update's new
/// one, which still has it: otherwise a person has changed things since, and
/// nothing is touched. The id of a new one the journal didn't get to note.
async fn name_is_free(docker: &Docker, journal: &Journal) -> Result<Option<String>, NotPutBack> {
    use bollard::errors::Error::DockerResponseServerError;
    // The list, not a look-up by name: the engine also answers one of those
    // with a container whose id starts with the name.
    let options = bollard::query_parameters::ListContainersOptionsBuilder::default()
        .all(true)
        // Only those with the name in theirs, so another's state can't
        // spoil the answer.
        .filters(&HashMap::from([("name", vec![journal.name.as_str()])]))
        .build();
    let listed = docker
        .list_containers(Some(options))
        .await
        .map_err(|error| NotPutBack::TryAgain(said(&error)))?;
    let holder = listed.into_iter().find(|one| {
        one.names
            .iter()
            .flatten()
            .any(|name| name.trim_start_matches('/') == journal.name)
    });
    match holder {
        Some(holder) if journal.new_id.is_some() && holder.id == journal.new_id => return Ok(None),
        Some(holder)
            if journal.new_id.is_none()
                && holder
                    .labels
                    .as_ref()
                    .and_then(|labels| labels.get(REPLACES))
                    == Some(&journal.old_id) =>
        {
            return Ok(holder.id);
        }
        Some(_) => {
            return Err(by_hand(
                journal,
                format!(
                    "another container is called {} now, so nothing was touched",
                    journal.name
                ),
            ));
        }
        None => {}
    }
    let Some(new_id) = &journal.new_id else {
        return Ok(None);
    };
    match docker.inspect_container(new_id, None).await {
        Ok(new) => Err(by_hand(
            journal,
            format!(
                "the new container is now called {}, so nothing was touched",
                plain_name(new.name.as_deref())
            ),
        )),
        Err(DockerResponseServerError {
            status_code: 404, ..
        }) => Ok(None),
        Err(error) => Err(NotPutBack::TryAgain(said(&error))),
    }
}

/// Puts the old container back as it was, touching only the containers the
/// journal names: the new one (by its id) removed, the old one named back,
/// its restart policy back, started if it was running. If the update was
/// already decided, only the old one is removed. If the old one is gone or
/// isn't what the journal says, nothing is touched.
async fn put_back(docker: &Docker, journal: &Journal) -> Result<(), NotPutBack> {
    use bollard::errors::Error::DockerResponseServerError;
    let old_name = format!("{}{OLD_SUFFIX}", journal.name);
    let old = match docker.inspect_container(&journal.old_id, None).await {
        Ok(old) => old,
        Err(DockerResponseServerError {
            status_code: 404, ..
        }) if journal.committed => {
            // Removing it was all that was left.
            return Ok(());
        }
        Err(DockerResponseServerError {
            status_code: 404, ..
        }) => {
            return Err(NotPutBack::ByHand(
                "the old container is gone, so nothing was touched".to_string(),
            ));
        }
        Err(error) => return Err(NotPutBack::TryAgain(said(&error))),
    };
    let now_named = plain_name(old.name.as_deref()).to_string();
    if now_named != journal.name && now_named != old_name {
        return Err(by_hand(
            journal,
            format!("the old container is now called {now_named}, so nothing was touched"),
        ));
    }
    if !journal.committed
        && now_named == journal.name
        && old.state.as_ref().and_then(|s| s.running) == Some(true)
        && still_stopping(journal.stopping_until, unix_now())
    {
        return Err(NotPutBack::TryAgain(
            "the old container may still be stopping".to_string(),
        ));
    }
    // An update stops the old one before setting it aside.
    if now_named == old_name && old.state.as_ref().and_then(|s| s.running) == Some(true) {
        return Err(by_hand(
            journal,
            "the set-aside container has been started by hand, so nothing was touched",
        ));
    }
    if journal.committed {
        // The new one passed: the old one, still aside, goes, unless the new
        // one has gone since (the old one is then all there is).
        if now_named == old_name {
            if !still_there(docker, journal.new_id.as_deref()).await? {
                return Err(by_hand(
                    journal,
                    "the new container is gone, so the old one was kept",
                ));
            }
            docker
                .remove_container(
                    &journal.old_id,
                    Some(
                        RemoveContainerOptionsBuilder::new()
                            .v(false)
                            .force(false)
                            .build(),
                    ),
                )
                .await
                .map_err(|e| NotPutBack::TryAgain(said(&e)))?;
        }
        return Ok(());
    }
    // An update makes the new one only once the old one is aside: both under
    // way at once, with the old one named back, is a person's doing.
    if now_named == journal.name && still_there(docker, journal.new_id.as_deref()).await? {
        return Err(by_hand(
            journal,
            "the old container has its name back while the new one is still there, so nothing \
             was touched",
        ));
    }
    let unnoted = if now_named == old_name {
        name_is_free(docker, journal).await?
    } else {
        None
    };
    if now_named == old_name
        && let Some(new_id) = journal.new_id.as_ref().or(unnoted.as_ref())
        && new_id != &journal.old_id
    {
        match docker
            .remove_container(
                new_id,
                Some(
                    RemoveContainerOptionsBuilder::new()
                        .v(false)
                        .force(true)
                        .build(),
                ),
            )
            .await
        {
            Ok(())
            | Err(DockerResponseServerError {
                status_code: 404, ..
            }) => {}
            Err(error) => {
                return Err(NotPutBack::TryAgain(format!(
                    "the new container couldn't be removed: {}",
                    said(&error)
                )));
            }
        }
    }
    if now_named != journal.name {
        docker
            .rename_container(
                &journal.old_id,
                RenameContainerOptionsBuilder::new()
                    .name(&journal.name)
                    .build(),
            )
            .await
            .map_err(|e| {
                NotPutBack::TryAgain(format!(
                    "the old container couldn't be named back: {}",
                    said(&e)
                ))
            })?;
    }
    set_restart_policy(
        docker,
        &journal.old_id,
        journal.restart_policy.as_deref(),
        journal.restart_retries,
    )
    .await
    .map_err(NotPutBack::TryAgain)?;
    if journal.was_running && old.state.and_then(|s| s.running) != Some(true) {
        docker
            .start_container(&journal.old_id, None)
            .await
            .map_err(|e| {
                NotPutBack::TryAgain(format!(
                    "the old container didn't start again: {}",
                    said(&e)
                ))
            })?;
    }
    Ok(())
}

/// What [`recover`] found left of an update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recovered {
    /// For Ghostship's log.
    pub said: String,
    /// The container and how its update ended, once that is settled.
    pub ended: Option<(String, Outcome)>,
}

/// Whether an update (or Recreate or Edit) is running on this machine now.
pub fn running() -> bool {
    ONE_AT_A_TIME.available_permits() == 0
}

/// The container of an update still to be put back (or one running now).
pub fn left_over(data: &std::path::Path) -> Option<String> {
    let text = std::fs::read(journal_path(data)).ok()?;
    Some(serde_json::from_slice::<Journal>(&text).ok()?.name)
}

/// After an update was cut short (Ghostship or the machine stopped, or the
/// engine didn't answer the put-back): puts
/// the old container back (or finishes a decided one). What happened, if
/// anything was left. If the engine isn't ready, the journal stays and this
/// is tried again next time. While an update is running here, its journal is
/// no leftover: nothing is done (this is also asked each time a dropped link
/// comes back, which an update outlives).
pub async fn recover(docker: &Docker, data: &std::path::Path) -> Option<Recovered> {
    // Held until the end: no update starts on a journal being dealt with.
    let _one = ONE_AT_A_TIME.try_acquire().ok()?;
    let text = std::fs::read(journal_path(data)).ok()?;
    let journal = match serde_json::from_slice::<Journal>(&text) {
        Ok(journal) if crate::containers::name_ok(&journal.name) => journal,
        _ => {
            clear_journal(data);
            return Some(Recovered {
                said: "an unreadable note of an update was found and removed: check for containers ending in -ghostship-old"
                    .to_string(),
                ended: None,
            });
        }
    };
    // No action on either container meanwhile; one already on them goes
    // first, and this is tried again.
    let _claim = Claim::of(
        [journal.name.as_str(), journal.old_id.as_str()]
            .into_iter()
            .chain(journal.new_id.as_deref()),
    )?;
    let (said, outcome) = match put_back(docker, &journal).await {
        Ok(()) if journal.committed => (
            format!(
                "{}'s update had finished; its old container is now removed",
                journal.name
            ),
            Outcome::Updated,
        ),
        Ok(()) => (
            format!(
                "{}'s update was interrupted, so the old version was put back",
                journal.name
            ),
            Outcome::PutBack("it was interrupted".to_string()),
        ),
        Err(NotPutBack::TryAgain(why)) => {
            return Some(Recovered {
                said: format!(
                    "{}'s update was interrupted and couldn't be put back yet ({why}): Ghostship will try again",
                    journal.name
                ),
                ended: None,
            });
        }
        Err(NotPutBack::ByHand(why)) => (
            format!(
                "{}'s update was interrupted and wasn't put back: {why}. Check it by hand",
                journal.name
            ),
            Outcome::Broken(format!("it was interrupted, and {why}")),
        ),
    };
    clear_journal(data);
    Some(Recovered {
        said,
        ended: Some((journal.name, outcome)),
    })
}

/// Updates the container: downloads the newest image for its tag and, if it
/// is new, makes the container again on it, watching it for
/// [`WATCH_SECONDS`] (longer while its health check is still starting); put
/// back as it was if it fails. Only the download is bounded in time; once the
/// old container is touched, every step runs to its end (each Docker call has
/// its own limit). What it is doing is written to `progress` (#686), which
/// never makes it wait.
pub async fn update(
    docker: &Docker,
    socket: &str,
    target: &Target,
    systemd: Option<&str>,
    data: &std::path::Path,
    login: Option<&bollard::auth::DockerCredentials>,
    progress: &Tracker,
) -> Outcome {
    let Ok(_one) = ONE_AT_A_TIME.try_acquire() else {
        return Outcome::NotUpdated(
            "another update is running on this machine: try again when it's done".to_string(),
        );
    };
    // An update cut short earlier is dealt with first.
    if journal_path(data).exists() {
        return Outcome::NotUpdated(
            "an earlier update on this machine isn't finished yet: try again shortly".to_string(),
        );
    }
    let Some(mut claim) = Claim::take(target) else {
        return Outcome::NotUpdated(format!("{} is busy with another action", target.name));
    };
    progress.plan(plan_of(crate::containers::is_quadlet(target), true));
    match prepare(
        docker,
        socket,
        target,
        systemd,
        login,
        Remake::Update,
        progress,
    )
    .await
    {
        Err(why) => Outcome::NotUpdated(why),
        Ok(None) => Outcome::UpToDate,
        Ok(Some(Prepared::Quadlet {
            bus,
            unit,
            reference,
            old_image_id,
            new_image_id,
            old_id,
        })) => {
            update_quadlet(
                (docker, progress),
                &bus,
                &unit,
                &target.name,
                &old_id,
                &reference,
                (&old_image_id, &new_image_id),
            )
            .await
        }
        Ok(Some(Prepared::Container(prepared))) => {
            swap(docker, *prepared, data, &mut claim, progress).await
        }
    }
}

/// The steps an update takes, for the page to show the ones to come.
fn plan_of(quadlet: bool, pull: bool) -> &'static [Step] {
    let all: &[Step] = if quadlet {
        &[Step::Downloading, Step::Starting, Step::Watching]
    } else {
        &[
            Step::Downloading,
            Step::Stopping,
            Step::Making,
            Step::Starting,
            Step::Watching,
        ]
    };
    if pull {
        all
    } else {
        all.get(1..).unwrap_or(all)
    }
}

/// Makes `target` again from its own settings (Recreate, C5 Task 4): the
/// same journal, setting aside and putting back as an update. A quadlet is
/// made again by systemd from its file each time it starts: Restart does
/// it.
pub async fn recreate(
    docker: &Docker,
    socket: &str,
    target: &Target,
    data: &std::path::Path,
    pull: bool,
    login: Option<&bollard::auth::DockerCredentials>,
    progress: &Tracker,
) -> Outcome {
    if crate::containers::is_quadlet(target) {
        return Outcome::NotUpdated(format!(
            "systemd makes {} again from its file each time it starts: use Restart, or change its file in Stacks",
            target.name
        ));
    }
    let Ok(_one) = ONE_AT_A_TIME.try_acquire() else {
        return Outcome::NotUpdated(
            "an update is running on this machine: try again when it's done".to_string(),
        );
    };
    if journal_path(data).exists() {
        return Outcome::NotUpdated(
            "an earlier update on this machine isn't finished yet: try again shortly".to_string(),
        );
    }
    let Some(mut claim) = Claim::take(target) else {
        return Outcome::NotUpdated(format!("{} is busy with another action", target.name));
    };
    progress.plan(plan_of(false, pull));
    match prepare(
        docker,
        socket,
        target,
        None,
        login,
        Remake::Recreate { pull },
        progress,
    )
    .await
    {
        Err(why) => Outcome::NotUpdated(why),
        Ok(Some(Prepared::Container(prepared))) => {
            swap(docker, *prepared, data, &mut claim, progress).await
        }
        Ok(_) => Outcome::NotUpdated(format!("{} can't be made again here", target.name)),
    }
}

/// Makes `target` again from `body` in its place (Edit, C5 Task 4): stop,
/// set aside, make, start and watch, remove the old one; put back if the
/// new one fails. `later`: networks joined after it is made.
pub async fn replace_with(
    docker: &Docker,
    target: &Target,
    body: ContainerCreateBody,
    later: Vec<(String, EndpointSettings)>,
    data: &std::path::Path,
) -> Outcome {
    if crate::containers::is_quadlet(target) {
        return Outcome::NotUpdated(format!(
            "{} is run by systemd (a quadlet): change its file in Stacks",
            target.name
        ));
    }
    let Ok(_one) = ONE_AT_A_TIME.try_acquire() else {
        return Outcome::NotUpdated(
            "an update is running on this machine: try again when it's done".to_string(),
        );
    };
    if journal_path(data).exists() {
        return Outcome::NotUpdated(
            "an earlier update on this machine isn't finished yet: try again shortly".to_string(),
        );
    }
    let Some(mut claim) = Claim::take(target) else {
        return Outcome::NotUpdated(format!("{} is busy with another action", target.name));
    };
    let old = match docker.inspect_container(&target.id, None).await {
        Ok(old) => old,
        Err(error) => return Outcome::NotUpdated(said(&error)),
    };
    let host = old.host_config.clone().unwrap_or_default();
    if host.auto_remove == Some(true) {
        return Outcome::NotUpdated(format!(
            "{} removes itself when stopped (--rm), so it couldn't be put back",
            target.name
        ));
    }
    let image = body.image.clone().unwrap_or_default();
    let new_image_id = match docker.inspect_image(&image).await {
        Ok(found) => found.id.unwrap_or_default(),
        Err(error) => return Outcome::NotUpdated(said(&error)),
    };
    let config = old.config.clone().unwrap_or_default();
    let swap_this = Swap {
        name: target.name.clone(),
        old_id: old.id.clone().unwrap_or_else(|| target.id.clone()),
        new_image_id,
        body,
        later,
        was_running: old
            .state
            .as_ref()
            .and_then(|state| state.running)
            .unwrap_or(false),
        stop_seconds: i32::try_from(config.stop_timeout.unwrap_or(10).clamp(1, 100)).unwrap_or(10),
        restart_policy: host
            .restart_policy
            .as_ref()
            .and_then(|policy| policy.name)
            .map(|name| name.to_string())
            .filter(|name| !name.is_empty()),
        restart_retries: host
            .restart_policy
            .as_ref()
            .and_then(|policy| policy.maximum_retry_count),
    };
    swap(docker, swap_this, data, &mut claim, &Tracker::silent()).await
}

enum Prepared {
    Quadlet {
        bus: zbus::Connection,
        unit: String,
        reference: String,
        old_image_id: String,
        new_image_id: String,
        old_id: String,
    },
    Container(Box<Swap>),
}

struct Swap {
    name: String,
    old_id: String,
    new_image_id: String,
    body: ContainerCreateBody,
    later: Vec<(String, EndpointSettings)>,
    was_running: bool,
    stop_seconds: i32,
    restart_policy: Option<String>,
    restart_retries: Option<i64>,
}

/// Why a container is made again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Remake {
    /// Only onto a newer image of its tag.
    Update,
    /// Recreate (C5 Task 4): even onto the same image, after downloading it
    /// again when `pull`.
    Recreate { pull: bool },
}

/// Checks, downloads and works out the new container's settings. Nothing is
/// changed yet. `None`: already up to date.
async fn prepare(
    docker: &Docker,
    socket: &str,
    target: &Target,
    systemd: Option<&str>,
    login: Option<&bollard::auth::DockerCredentials>,
    remake: Remake,
    progress: &Tracker,
) -> Result<Option<Prepared>, String> {
    let pull = remake != Remake::Recreate { pull: false };
    if let Some(why) = refusal_for(docker, target, login, pull).await? {
        return Err(why);
    }
    // A quadlet: systemd makes the container again from its file, checked
    // before anything is downloaded.
    let quadlet = if crate::containers::is_quadlet(target) {
        let bus = crate::systemd::for_quadlet(systemd, &target.name).await?;
        let quadlet = crate::systemd::unit_for(&bus, &target.name, &target.labels).await?;
        if quadlet.pulls_itself {
            return Err(format!(
                "{} downloads its own image whenever it starts (Pull=always or newer), so it couldn't be put back: update it with Podman's auto-update instead",
                target.name
            ));
        }
        Some((bus, quadlet.unit))
    } else {
        None
    };
    let old = docker
        .inspect_container(&target.id, None)
        .await
        .map_err(|e| said(&e))?;
    let config = old.config.clone().unwrap_or_default();
    let wanted = config.image.clone().unwrap_or_default();
    let reference = match reference(&wanted) {
        Some(reference) => reference,
        None if !pull => wanted.clone(),
        None => return Err("pinned to one exact image".to_string()),
    };
    let old_image_id = old.image.clone().unwrap_or_default();
    let old_id = old.id.clone().unwrap_or_else(|| target.id.clone());
    let name = old
        .name
        .clone()
        .unwrap_or_else(|| target.name.clone())
        .trim_start_matches('/')
        .to_string();
    // Said now, before anything is downloaded or stopped. A quadlet's file
    // says its mapping again by itself.
    let mapped = old
        .host_config
        .as_ref()
        .and_then(|host| host.userns_mode.as_deref())
        == Some("private");
    if quadlet.is_none()
        && mapped
        && is_podman(docker).await
        && keep_id_of(socket, &old_id).await.is_none()
    {
        return Err(format!(
            "{name} has its own user ID mapping, which can't be set up again here: update it the way it was made"
        ));
    }

    // The newest image for the same tag.
    if pull {
        use futures_util::StreamExt;
        let slow = docker
            .clone()
            .with_timeout(Duration::from_secs(PULL_SECONDS));
        let options = CreateImageOptionsBuilder::new()
            .from_image(&reference)
            .build();
        progress.all_listed(!is_podman(docker).await);
        progress.step(Step::Downloading);
        let mut pulling = slow.create_image(Some(options), None, login.cloned());
        let pulled = tokio::time::timeout(Duration::from_secs(PULL_SECONDS), async {
            while let Some(step) = pulling.next().await {
                let line = step
                    .map_err(|e| format!("the new image couldn't be downloaded ({})", said(&e)))?;
                progress.pulled(&line);
            }
            Ok::<(), String>(())
        })
        .await;
        match pulled {
            Ok(done) => done?,
            Err(_) => return Err("the new image took too long to download".to_string()),
        }
        progress.pull_done();
    }
    let new_image = docker
        .inspect_image(&reference)
        .await
        .map_err(|e| said(&e))?;
    let new_image_id = new_image.id.clone().unwrap_or_default();
    if new_image_id == old_image_id && remake == Remake::Update {
        return Ok(None);
    }
    if let Some((bus, unit)) = quadlet {
        return Ok(Some(Prepared::Quadlet {
            bus,
            unit,
            reference,
            old_image_id,
            new_image_id,
            old_id,
        }));
    }
    let (body, later) = made_again(docker, socket, &old, &old_image_id, &old_id, &reference).await;
    let restart_policy = old
        .host_config
        .as_ref()
        .and_then(|host| host.restart_policy.as_ref());
    let restart_retries = restart_policy.and_then(|policy| policy.maximum_retry_count);
    let restart_policy = restart_policy
        .and_then(|policy| policy.name)
        .map(|name| name.to_string())
        .filter(|name| !name.is_empty());
    let was_running = old
        .state
        .as_ref()
        .and_then(|state| state.running)
        .unwrap_or(false);
    // Its own stop time, at most 100 seconds.
    let stop_seconds = i32::try_from(config.stop_timeout.unwrap_or(10).clamp(1, 100)).unwrap_or(10);
    Ok(Some(Prepared::Container(Box::new(Swap {
        name,
        old_id,
        new_image_id,
        body,
        later,
        was_running,
        stop_seconds,
        restart_policy,
        restart_retries,
    }))))
}

/// Keep-id in words, where Podman's inspect shows what keep-id makes and
/// nothing else: rootless Podman, a user named in the container's settings and
/// both maps in keep-id's shape. `None`: mapped some other way, which can't be
/// asked for again (Podman calls that `private` too).
pub fn keep_id(rootless: bool, inspect: &serde_json::Value) -> Option<String> {
    let user = inspect["Config"]["User"].as_str().unwrap_or_default();
    if !rootless || user.is_empty() {
        return None;
    }
    let own = |map: &str| keep_id_account(inspect["HostConfig"]["IDMappings"][map].as_array()?);
    Some(format!(
        "keep-id:uid={},gid={}",
        own("UidMap")?,
        own("GidMap")?
    ))
}

/// The account's ID inside, from a map as keep-id makes it: `0:1:N`, `N:0:1`
/// and then `N+1:N+1:rest` (for `N` = 0: `0:0:1` and then `1:1:rest`).
fn keep_id_account(map: &[serde_json::Value]) -> Option<u32> {
    let mut entries = map
        .iter()
        .map(|entry| {
            let mut parts = entry.as_str()?.split(':').map(|part| part.parse().ok());
            let found: (u32, u32, u32) = (parts.next()??, parts.next()??, parts.next()??);
            parts.next().is_none().then_some(found)
        })
        .collect::<Option<Vec<_>>>()?;
    entries.sort_unstable();
    let account = entries
        .iter()
        .find(|(_, engine, size)| *engine == 0 && *size == 1)?
        .0;
    let from_account = match entries.as_slice() {
        [(0, 1, below), rest @ ..] if account > 0 && *below == account => rest,
        all if account == 0 => all,
        _ => return None,
    };
    let [own, above @ ..] = from_account else {
        return None;
    };
    if *own != (account, 0, 1) {
        return None;
    }
    let next = account.checked_add(1)?;
    match above {
        [] => Some(account),
        [(inside, engine, _)] if *inside == next && *engine == next => Some(account),
        _ => None,
    }
}

/// [`keep_id`] for the container `id`; `None` also where Podman can't be asked.
pub async fn keep_id_of(socket: &str, id: &str) -> Option<String> {
    let socket = std::path::Path::new(socket);
    let info = crate::libpod::get(socket, "info").await.ok()?;
    let rootless = crate::libpod::parse_info(&info).ok()?.rootless;
    let path = ["containers/", id, "/json"].concat();
    let inspect = crate::libpod::get(socket, &path).await.ok()?;
    keep_id(rootless, &serde_json::from_slice(&inspect).ok()?)
}

/// The old container `old` again on `reference`: what to make it from, and
/// the networks to join after that. Its settings, its volumes (also those
/// without a name) and its addresses are kept.
pub async fn made_again(
    docker: &Docker,
    socket: &str,
    old: &bollard::models::ContainerInspectResponse,
    old_image_id: &str,
    old_id: &str,
    reference: &str,
) -> (ContainerCreateBody, Vec<(String, EndpointSettings)>) {
    let config = old.config.clone().unwrap_or_default();
    let old_image = docker.inspect_image(old_image_id).await.ok();
    let mut body = settings_for_new(
        &config,
        old_image.as_ref().and_then(|image| image.config.as_ref()),
        old_id,
        reference,
    );
    let mut host = old.host_config.clone().unwrap_or_default();
    leave_out_what_shared_spaces_refuse(&mut body, &mut host);
    // Podman says `private` for keep-id too, and won't take that word back.
    if host.userns_mode.as_deref() == Some("private")
        && is_podman(docker).await
        && let Some(keep_id) = keep_id_of(socket, old_id).await
    {
        host.userns_mode = Some(keep_id);
    }
    if host.memory_swappiness.is_some() {
        let version = docker
            .info()
            .await
            .ok()
            .and_then(|info| info.cgroup_version)
            .map(|version| version.to_string());
        host.memory_swappiness = swappiness_for_new(host.memory_swappiness, version.as_deref());
    }
    let mounts = old.mounts.clone().unwrap_or_default();
    let volume_at = |destination: &str| {
        mounts
            .iter()
            .find(|mount| {
                mount.typ.as_deref() == Some("volume")
                    && mount.destination.as_deref() == Some(destination)
            })
            .and_then(|mount| mount.name.clone())
    };
    // Volumes given without a name (`--mount type=volume,dst=/data`, a
    // compose `- /data`) keep the volume they got, not a fresh empty one.
    if let Some(given) = host.mounts.as_mut() {
        for mount in given.iter_mut() {
            let unnamed = mount.source.as_deref().is_none_or(str::is_empty);
            if mount.typ == Some(bollard::models::MountType::VOLUME)
                && unnamed
                && let Some(volume) = mount.target.as_deref().and_then(volume_at)
            {
                mount.source = Some(volume);
            }
        }
    }
    // Volumes the container declares (its image's VOLUME, `-v /data`) with
    // no name keep theirs too, read-only if they were. Volumes it borrows
    // from another container (--volumes-from) are left to that setting.
    let given: Vec<String> = host
        .binds
        .iter()
        .flatten()
        .filter_map(|bind| bind.split(':').nth(1).map(str::to_string))
        .chain(
            host.mounts
                .iter()
                .flatten()
                .filter_map(|mount| mount.target.clone()),
        )
        .collect();
    let declared = config.volumes.clone().unwrap_or_default();
    let mut binds = host.binds.clone().unwrap_or_default();
    for mount in &mounts {
        let (Some(kind), Some(volume), Some(destination)) =
            (&mount.typ, &mount.name, &mount.destination)
        else {
            continue;
        };
        if kind == "volume" && declared.contains(destination) && !given.contains(destination) {
            let read_only = if mount.rw == Some(false) { ":ro" } else { "" };
            binds.push(format!("{volume}:{destination}{read_only}"));
        }
    }
    if !binds.is_empty() {
        host.binds = Some(binds);
    }
    // The engine's own defaults for hidden and read-only system paths are
    // left to the engine (a newer one may hide more); an explicit empty list
    // (systempaths=unconfined) is kept.
    if host.privileged != Some(true) {
        if host
            .masked_paths
            .as_ref()
            .is_some_and(|paths| !paths.is_empty())
        {
            host.masked_paths = None;
        }
        if host
            .readonly_paths
            .as_ref()
            .is_some_and(|paths| !paths.is_empty())
        {
            host.readonly_paths = None;
        }
    }
    // Inspect shows old-style links as `/other:/this/alias`; making a
    // container takes `other:alias`.
    if let Some(links) = host.links.as_mut() {
        for link in links.iter_mut() {
            if let Some((other, alias)) = link.split_once(':') {
                let other = other.trim_start_matches('/');
                let alias = alias.rsplit('/').next().unwrap_or(alias);
                *link = format!("{other}:{alias}");
            }
        }
    }
    let shares_network = host
        .network_mode
        .as_deref()
        .is_some_and(|mode| mode == "host" || mode == "none" || mode.starts_with("container:"));
    let mut networks: Vec<(String, EndpointSettings)> = old
        .network_settings
        .as_ref()
        .and_then(|settings| settings.networks.clone())
        .unwrap_or_default()
        .into_iter()
        .map(|(network, endpoint)| (network, endpoint_for_new(&endpoint, old_id)))
        .collect();
    networks.sort_by(|a, b| a.0.cmp(&b.0));
    if let Some(mode) = host.network_mode.as_deref()
        && let Some(at) = networks.iter().position(|(network, _)| network == mode)
    {
        let first = networks.remove(at);
        networks.insert(0, first);
    }
    body.host_config = Some(host);
    let mut later = Vec::new();
    if !shares_network {
        let mut networks = networks.into_iter();
        if let Some((network, endpoint)) = networks.next() {
            body.networking_config = Some(NetworkingConfig {
                endpoints_config: Some(HashMap::from([(network, endpoint)])),
            });
        }
        later = networks.collect();
    }
    (body, later)
}

/// The old container aside, the new one made and watched; put back if it
/// fails. Runs to its end.
async fn swap(
    docker: &Docker,
    swap: Swap,
    data: &std::path::Path,
    claim: &mut Claim,
    progress: &Tracker,
) -> Outcome {
    let mut journal = Journal {
        name: swap.name.clone(),
        old_id: swap.old_id.clone(),
        was_running: swap.was_running,
        restart_policy: swap.restart_policy.clone(),
        restart_retries: swap.restart_retries,
        new_id: None,
        committed: false,
        stopping_until: swap.was_running.then(|| {
            unix_now() + u64::from(swap.stop_seconds.unsigned_abs()) + STOP_MARGIN_SECONDS
        }),
    };
    if let Err(why) = write_journal(data, &journal) {
        return Outcome::NotUpdated(why);
    }
    if let Err(why) = changing() {
        clear_journal(data);
        return Outcome::NotUpdated(why);
    }
    // While it is aside, the old one must not be started by the daemon.
    if let Err(why) = set_restart_policy(docker, &swap.old_id, None, None).await {
        clear_journal(data);
        return Outcome::NotUpdated(why);
    }
    let tried = async {
        if swap.was_running {
            progress.step(Step::Stopping);
            let slow = docker.clone().with_timeout(Duration::from_secs(180));
            let stopped = slow
                .stop_container(
                    &swap.old_id,
                    Some(
                        StopContainerOptionsBuilder::new()
                            .t(swap.stop_seconds)
                            .build(),
                    ),
                )
                .await;
            // Answered, either way: nothing is still stopping.
            if matches!(
                stopped,
                Ok(()) | Err(bollard::errors::Error::DockerResponseServerError { .. })
            ) {
                journal.stopping_until = None;
            }
            stopped.map_err(|e| format!("the old container didn't stop ({})", said(&e)))?;
        }
        progress.step(Step::Making);
        let old_name = format!("{}{OLD_SUFFIX}", swap.name);
        docker
            .rename_container(
                &swap.old_id,
                RenameContainerOptionsBuilder::new().name(&old_name).build(),
            )
            .await
            .map_err(|e| format!("the old container couldn't be set aside ({})", said(&e)))?;
        let mut body = swap.body;
        body.labels
            .get_or_insert_default()
            .insert(REPLACES.to_string(), swap.old_id.clone());
        let new_id = make(
            docker,
            &swap.name,
            &swap.new_image_id,
            body,
            swap.later,
            claim,
        )
        .await?;
        journal.new_id = Some(new_id.clone());
        write_journal(data, &journal)?;
        if swap.was_running {
            watch(docker, &new_id, progress).await?;
        }
        Ok::<(), String>(())
    }
    .await;
    if let Err(why) = tried {
        progress.step(Step::PuttingBack);
        let result = match put_back(docker, &journal).await {
            Ok(()) => Outcome::PutBack(why),
            Err(NotPutBack::TryAgain(also)) => {
                // The journal stays: Ghostship goes on trying.
                return Outcome::Unsettled(format!(
                    "{why}; then putting it back failed ({also}): Ghostship will keep trying"
                ));
            }
            Err(NotPutBack::ByHand(also)) => Outcome::Broken(format!("{why}; then {also}")),
        };
        clear_journal(data);
        return result;
    }
    // Decided: from here on only the old container is left to remove.
    journal.committed = true;
    let noted = write_journal(data, &journal);
    let removed = put_back(docker, &journal).await;
    // Kept while Ghostship can still do it (the journal says what).
    let kept = noted.is_ok() && matches!(removed, Err(NotPutBack::TryAgain(_)));
    if !kept {
        clear_journal(data);
    }
    let Err(why) = removed else {
        return Outcome::Updated;
    };
    let said = format!(
        "the new version passed, but the old container {}{OLD_SUFFIX} is still there ({})",
        swap.name,
        why.why()
    );
    if kept {
        Outcome::Unsettled(format!("{said}: Ghostship will keep trying"))
    } else {
        Outcome::Broken(format!("{said}: check it by hand"))
    }
}

/// A quadlet's update: the new image is already under its tag, so systemd
/// restarting the unit makes the container on it. Watched like the others,
/// and checked to run the new image; if it fails, the tag goes back to the
/// old image, the unit is restarted, and the old image is checked to run.
async fn update_quadlet(
    (docker, progress): (&Docker, &Tracker),
    bus: &zbus::Connection,
    unit: &str,
    name: &str,
    old_id: &str,
    reference: &str,
    (old_image_id, new_image_id): (&str, &str),
) -> Outcome {
    use crate::systemd::Acted;
    use ghostship_proto::ContainerAction::Restart;
    progress.step(Step::Starting);
    if let Err(why) = changing() {
        return Outcome::NotUpdated(why);
    }
    let tried = match crate::systemd::act(bus, unit, Restart).await {
        // Nothing happened (systemd refused): nothing to put back.
        Err(Acted::NotDone(why)) => return Outcome::NotUpdated(why),
        Err(Acted::Failed(why)) => Err(why),
        Ok(()) => {
            progress.step(Step::Watching);
            watch_by_name(docker, name, old_id, new_image_id).await
        }
    };
    let Err(why) = tried else {
        return Outcome::Updated;
    };
    progress.step(Step::PuttingBack);
    let (repo, tag) = split_reference(reference);
    if let Err(error) = docker
        .tag_image(
            old_image_id,
            Some(TagImageOptionsBuilder::new().repo(repo).tag(tag).build()),
        )
        .await
    {
        return Outcome::Broken(format!(
            "{why}; and the old image couldn't be tagged back: {}",
            said(&error)
        ));
    }
    if let Err(error) = crate::systemd::act(bus, unit, Restart).await {
        return Outcome::Broken(format!(
            "{why}; and the old version didn't start again: {error}"
        ));
    }
    // Put back only if the old image really runs again.
    match running_image(docker, name).await {
        Some(image) if image == old_image_id => Outcome::PutBack(why),
        _ => Outcome::Broken(format!("{why}; and the old version isn't running again")),
    }
}

/// The image the container of this very name runs, if it runs.
async fn running_image(docker: &Docker, name: &str) -> Option<String> {
    let now = docker.inspect_container(name, None).await.ok()?;
    if plain_name(now.name.as_deref()) != name {
        return None;
    }
    let running = now.state.as_ref().and_then(|state| state.running) == Some(true);
    running.then(|| now.image.unwrap_or_default())
}

/// `registry:5000/app:1.4` → (`registry:5000/app`, `1.4`). The reference
/// always has a tag here (see [`reference`]).
pub fn split_reference(reference: &str) -> (&str, &str) {
    let name_start = reference.rfind('/').map_or(0, |at| at + 1);
    match reference.get(name_start..).and_then(|name| name.rfind(':')) {
        Some(at) => (
            reference.get(..name_start + at).unwrap_or(reference),
            reference.get(name_start + at + 1..).unwrap_or("latest"),
        ),
        None => (reference, "latest"),
    }
}

/// How long a container may stay "starting": as long as its own health check
/// needs to decide (its start period, then one check more than its retries,
/// each an interval and a timeout), from [`WATCH_SECONDS`] up to
/// [`LONGEST_HEALTH_WAIT`]. What it leaves out is the engine's default.
fn health_wait(check: Option<&bollard::models::HealthConfig>) -> Duration {
    let least = Duration::from_secs(WATCH_SECONDS);
    let Some(check) = check else {
        return least;
    };
    let nanoseconds = |given: Option<i64>, default: Duration| {
        given
            .and_then(|given| u64::try_from(given).ok())
            .filter(|given| *given > 0)
            .map_or(default, Duration::from_nanos)
    };
    let half_a_minute = Duration::from_secs(30);
    let one = nanoseconds(check.interval, half_a_minute)
        .saturating_add(nanoseconds(check.timeout, half_a_minute));
    let retries = check
        .retries
        .and_then(|given| u32::try_from(given).ok())
        .filter(|given| *given > 0)
        .unwrap_or(3);
    nanoseconds(check.start_period, Duration::ZERO)
        .saturating_add(one.saturating_mul(retries.saturating_add(1)))
        .clamp(least, LONGEST_HEALTH_WAIT)
}

/// Whether the new container passed its watch, `ran` after it started:
/// running for [`WATCH_SECONDS`], and healthy by then if it has a health
/// check. One still starting has until `wait` (see [`health_wait`]).
fn judge(
    state: &bollard::models::ContainerState,
    ran: Duration,
    wait: Duration,
) -> Option<Result<(), String>> {
    let seconds = ran.as_secs();
    if state.running != Some(true) {
        let code = state.exit_code.unwrap_or(0);
        return Some(Err(format!(
            "the new version stopped (exit code {code}) within {seconds} seconds"
        )));
    }
    let health = state.health.as_ref().and_then(|health| health.status);
    if health == Some(HealthStatusEnum::UNHEALTHY) {
        return Some(Err("the new version failed its health check".to_string()));
    }
    if ran < Duration::from_secs(WATCH_SECONDS) {
        return None;
    }
    match health {
        Some(HealthStatusEnum::STARTING) if ran < wait => None,
        Some(HealthStatusEnum::STARTING) => Some(Err(format!(
            "the new version wasn't healthy after {seconds} seconds"
        ))),
        _ => Some(Ok(())),
    }
}

/// Watches the container systemd made (by its exact name: a new id, not
/// `old_id`, on the new image) until [`judge`] decides.
async fn watch_by_name(
    docker: &Docker,
    name: &str,
    old_id: &str,
    new_image_id: &str,
) -> Result<(), String> {
    let started = tokio::time::Instant::now();
    let mut seen: Option<String> = None;
    loop {
        tokio::time::sleep(Duration::from_secs(3)).await;
        let now = match docker.inspect_container(name, None).await {
            Ok(now) if plain_name(now.name.as_deref()) == name => now,
            _ => {
                return Err(format!(
                    "the new version stopped within {} seconds",
                    started.elapsed().as_secs()
                ));
            }
        };
        let id = now.id.clone().unwrap_or_default();
        if id == old_id {
            return Err("systemd didn't make a new container".to_string());
        }
        if now.image.as_deref() != Some(new_image_id) {
            return Err("the container systemd made doesn't run the new image".to_string());
        }
        // Made again by systemd's restart policy: it stopped.
        if seen.as_ref().is_some_and(|first| *first != id) {
            return Err(format!(
                "the new version stopped and was restarted within {} seconds",
                started.elapsed().as_secs()
            ));
        }
        seen = Some(id);
        let wait = health_wait(now.config.as_ref().and_then(|c| c.healthcheck.as_ref()));
        if let Some(verdict) = judge(&now.state.unwrap_or_default(), started.elapsed(), wait) {
            return verdict;
        }
    }
}

/// Makes the new container (on exactly the image checked) and joins its
/// other networks. Its id; or why not.
pub async fn make(
    docker: &Docker,
    name: &str,
    new_image_id: &str,
    body: ContainerCreateBody,
    networks: Vec<(String, EndpointSettings)>,
    claim: &mut Claim,
) -> Result<String, String> {
    let made = docker
        .create_container(
            Some(CreateContainerOptionsBuilder::new().name(name).build()),
            body,
        )
        .await
        .map_err(|e| format!("the new container couldn't be made ({})", said(&e)))?;
    let new_id = made.id;
    claim.add(&new_id);
    // The tag could have moved since it was checked: only the image checked.
    let made_on = docker
        .inspect_container(&new_id, None)
        .await
        .map_err(|e| said(&e))?
        .image
        .unwrap_or_default();
    if made_on != new_image_id {
        // Removed here: the put-back only knows ids it was told.
        let _ = docker
            .remove_container(
                &new_id,
                Some(
                    RemoveContainerOptionsBuilder::new()
                        .v(false)
                        .force(true)
                        .build(),
                ),
            )
            .await;
        return Err("the image's tag moved during the update".to_string());
    }
    for (network, endpoint) in networks {
        if let Err(error) = docker
            .connect_network(
                &network,
                NetworkConnectRequest {
                    container: new_id.clone(),
                    endpoint_config: Some(endpoint),
                },
            )
            .await
        {
            let _ = docker
                .remove_container(
                    &new_id,
                    Some(
                        RemoveContainerOptionsBuilder::new()
                            .v(false)
                            .force(true)
                            .build(),
                    ),
                )
                .await;
            return Err(format!(
                "the new container couldn't join {network} ({})",
                said(&error)
            ));
        }
    }
    Ok(new_id)
}

/// Starts the new container and watches it the whole time.
async fn watch(docker: &Docker, new_id: &str, progress: &Tracker) -> Result<(), String> {
    progress.step(Step::Starting);
    docker
        .start_container(new_id, None)
        .await
        .map_err(|e| format!("the new container didn't start ({})", said(&e)))?;
    progress.step(Step::Watching);
    let watching = tokio::time::Instant::now();
    loop {
        tokio::time::sleep(Duration::from_secs(3)).await;
        let now = docker
            .inspect_container(new_id, None)
            .await
            .map_err(|error| said(&error))?;
        if now.restart_count.unwrap_or(0) > 0 {
            return Err(format!(
                "the new version stopped and was restarted within {} seconds",
                watching.elapsed().as_secs()
            ));
        }
        let wait = health_wait(now.config.as_ref().and_then(|c| c.healthcheck.as_ref()));
        if let Some(verdict) = judge(&now.state.unwrap_or_default(), watching.elapsed(), wait) {
            return verdict;
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn mapped(user: &str, map: &[&str]) -> serde_json::Value {
        serde_json::json!({
            "Config": {"User": user},
            "HostConfig": {"IDMappings": {"UidMap": map, "GidMap": map}},
        })
    }

    /// The maps of keep-id are what Podman 5.4.2 reported.
    #[test]
    fn keep_id_is_read_only_from_what_keep_id_makes() {
        let keep = ["0:1:1000", "1000:0:1", "1001:1001:64536"];
        assert_eq!(
            keep_id(true, &mapped("1000:1000", &keep)).as_deref(),
            Some("keep-id:uid=1000,gid=1000")
        );
        assert_eq!(
            keep_id(true, &mapped("0:0", &["0:0:1", "1:1:65536"])).as_deref(),
            Some("keep-id:uid=0,gid=0")
        );
        // Root Podman has no keep-id: a map there is the owner's own.
        assert_eq!(keep_id(false, &mapped("1000:1000", &keep)), None);
        // A map by hand with keep-id's first two lines and no user: keep-id
        // would change who it runs as.
        assert_eq!(keep_id(true, &mapped("", &["0:1:1000", "1000:0:1"])), None);
        for other in [
            &["0:5000:1000", "1000:0:1"][..],
            &["0:1:500", "1000:0:1"],
            &["0:1:1000", "1000:0:1", "2000:2000:10"],
            &["0:1:1000", "1000:0:1", "1001:1001:5", "2000:2000:10"],
            &["0:1:65536"],
            &["1000:0:1"],
            &["0:0:1", "1:5000:10"],
            &["0:1:1000:9", "1000:0:1"],
        ] {
            assert_eq!(keep_id(true, &mapped("1000", other)), None, "{other:?}");
        }
        assert_eq!(keep_id(true, &serde_json::json!({"HostConfig": {}})), None);
    }

    #[tokio::test]
    async fn a_running_updates_journal_is_left_alone() {
        let data = tempfile::tempdir().unwrap();
        let socket = data.path().join("engine.sock");
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let docker = crate::containers::connect(socket.to_str().unwrap()).unwrap();
        // No engine answers, once it is asked.
        drop(listener);
        let journal = Journal {
            name: "web".to_string(),
            old_id: "old".to_string(),
            was_running: true,
            restart_policy: None,
            restart_retries: None,
            new_id: None,
            committed: false,
            stopping_until: None,
        };
        write_journal(data.path(), &journal).unwrap();
        // As an update holds it while it runs.
        let running = ONE_AT_A_TIME.try_acquire().unwrap();
        assert_eq!(recover(&docker, data.path()).await, None);
        assert!(journal_path(data.path()).exists());
        // Over (or Ghostship started again): the journal is dealt with.
        drop(running);
        let found = recover(&docker, data.path()).await.unwrap();
        assert!(found.said.contains("couldn't be put back yet"), "{found:?}");
        assert_eq!(found.ended, None, "nothing to tell yet");
        assert_eq!(left_over(data.path()).as_deref(), Some("web"));
        assert!(journal_path(data.path()).exists(), "kept for the next try");
    }

    /// An engine that has none of the containers it is asked about.
    fn engine_without_them(data: &std::path::Path) -> Docker {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let socket = data.join("gone.sock");
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut request = vec![0; 4096];
                let _ = stream.read(&mut request).await;
                let body = r#"{"message":"no such container"}"#;
                let answer = format!(
                    "HTTP/1.1 404 Not Found\r\ncontent-type: application/json\r\n\
                     connection: close\r\ncontent-length: {}\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(answer.as_bytes()).await;
            }
        });
        crate::containers::connect(socket.to_str().unwrap()).unwrap()
    }

    #[tokio::test]
    async fn a_decided_update_whose_old_container_is_gone_has_finished() {
        let data = tempfile::tempdir().unwrap();
        let docker = engine_without_them(data.path());
        let mut journal = Journal {
            name: "web".to_string(),
            old_id: "old".to_string(),
            was_running: true,
            restart_policy: None,
            restart_retries: None,
            new_id: Some("new".to_string()),
            committed: true,
            stopping_until: None,
        };
        assert_eq!(put_back(&docker, &journal).await, Ok(()));
        // Not decided: the old one gone is for a person to look at.
        journal.committed = false;
        assert!(matches!(
            put_back(&docker, &journal).await,
            Err(NotPutBack::ByHand(_))
        ));
    }

    /// An engine with these containers (asked for by name or id, then what
    /// it says of them; `LIST`: what it lists) and no other; what it was asked goes into `asked`.
    fn engine_with(
        data: &std::path::Path,
        containers: &'static [(&'static str, &'static str)],
        asked: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    ) -> Docker {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let socket = data.join("some.sock");
        let _ = std::fs::remove_file(&socket);
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut request = vec![0; 4096];
                let read = stream.read(&mut request).await.unwrap_or(0);
                let text = String::from_utf8_lossy(&request[..read]);
                let line = text.lines().next().unwrap_or_default().to_string();
                let listing = line.contains("/containers/json");
                let found = containers.iter().find(|(key, _)| {
                    if listing {
                        *key == "LIST"
                    } else {
                        line.contains(&["/containers/", key, "/json"].concat())
                    }
                });
                asked.lock().unwrap().push(line.clone());
                let (status, body) = match found {
                    Some((_, body)) => ("200 OK", *body),
                    None if listing => ("200 OK", "[]"),
                    None => ("404 Not Found", r#"{"message":"no such container"}"#),
                };
                let answer = format!(
                    "HTTP/1.1 {status}\r\ncontent-type: application/json\r\n\
                     connection: close\r\ncontent-length: {}\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(answer.as_bytes()).await;
            }
        });
        crate::containers::connect(socket.to_str().unwrap()).unwrap()
    }

    #[tokio::test]
    async fn what_a_person_changed_since_is_not_touched() {
        const ASIDE: &str = r#"{"Id":"old","Name":"/web-ghostship-old","State":{"Running":false}}"#;
        let journal = Journal {
            name: "web".to_string(),
            old_id: "old".to_string(),
            was_running: true,
            restart_policy: None,
            restart_retries: None,
            new_id: Some("new".to_string()),
            committed: false,
            stopping_until: None,
        };
        let cases: [(&'static [(&str, &str)], &str); 3] = [
            (
                &[
                    ("old", ASIDE),
                    ("LIST", r#"[{"Id":"theirs","Names":["/web"]}]"#),
                ],
                "another container is called web now",
            ),
            (
                &[("old", ASIDE), ("new", r#"{"Id":"new","Name":"/web2"}"#)],
                "the new container is now called web2",
            ),
            (
                &[(
                    "old",
                    r#"{"Id":"old","Name":"/web-ghostship-old","State":{"Running":true}}"#,
                )],
                "has been started by hand",
            ),
        ];
        for (containers, says) in cases {
            let data = tempfile::tempdir().unwrap();
            let asked = std::sync::Arc::default();
            let docker = engine_with(data.path(), containers, std::sync::Arc::clone(&asked));
            let got = put_back(&docker, &journal).await;
            assert!(
                matches!(&got, Err(NotPutBack::ByHand(why)) if why.contains(says)),
                "{says}: {got:?}"
            );
            let asked = asked.lock().unwrap();
            assert!(
                asked.iter().all(|line| line.starts_with("GET ")),
                "{asked:?}"
            );
        }
    }

    #[tokio::test]
    async fn a_new_container_stopped_before_it_was_noted_is_still_removed() {
        const HOLDS: &[(&str, &str)] = &[
            (
                "old",
                r#"{"Id":"old","Name":"/web-ghostship-old","State":{"Running":false}}"#,
            ),
            (
                "LIST",
                r#"[{"Id":"made","Names":["/web"],"Labels":{"io.bottleship.replaces":"old"}}]"#,
            ),
        ];
        let journal = Journal {
            name: "web".to_string(),
            old_id: "old".to_string(),
            was_running: true,
            restart_policy: None,
            restart_retries: None,
            new_id: None,
            committed: false,
            stopping_until: None,
        };
        let data = tempfile::tempdir().unwrap();
        let asked: std::sync::Arc<std::sync::Mutex<Vec<String>>> = std::sync::Arc::default();
        let docker = engine_with(data.path(), HOLDS, std::sync::Arc::clone(&asked));
        // This engine can't rename, so it is left for the next try.
        assert!(matches!(
            put_back(&docker, &journal).await,
            Err(NotPutBack::TryAgain(_))
        ));
        let asked = asked.lock().unwrap();
        assert!(
            asked
                .iter()
                .any(|line| line.starts_with("DELETE ") && line.contains("/containers/made")),
            "{asked:?}"
        );
    }

    #[tokio::test]
    async fn an_old_container_still_stopping_is_waited_for() {
        const RUNNING: &[(&str, &str)] = &[(
            "old",
            r#"{"Id":"old","Name":"/web","State":{"Running":true}}"#,
        )];
        let mut journal = Journal {
            name: "web".to_string(),
            old_id: "old".to_string(),
            was_running: true,
            restart_policy: None,
            restart_retries: None,
            new_id: None,
            committed: false,
            stopping_until: Some(unix_now() + 60),
        };
        let data = tempfile::tempdir().unwrap();
        let asked: std::sync::Arc<std::sync::Mutex<Vec<String>>> = std::sync::Arc::default();
        let docker = engine_with(data.path(), RUNNING, std::sync::Arc::clone(&asked));
        assert!(matches!(
            put_back(&docker, &journal).await,
            Err(NotPutBack::TryAgain(why)) if why.contains("still be stopping")
        ));
        assert!(
            asked
                .lock()
                .unwrap()
                .iter()
                .all(|line| line.starts_with("GET "))
        );
        // Its stop time is over: it is put back.
        journal.stopping_until = Some(unix_now() - 1);
        let _ = put_back(&docker, &journal).await;
        assert!(
            asked
                .lock()
                .unwrap()
                .iter()
                .any(|line| !line.starts_with("GET "))
        );
        assert!(!still_stopping(Some(unix_now() + 3600), unix_now()));
    }

    fn journal_of(name: &str, new_id: Option<&str>, committed: bool) -> Journal {
        Journal {
            name: name.to_string(),
            old_id: "old".to_string(),
            was_running: true,
            restart_policy: None,
            restart_retries: None,
            new_id: new_id.map(str::to_string),
            committed,
            stopping_until: None,
        }
    }

    #[test]
    fn an_ending_left_to_a_person_names_the_restart_policy_that_was_turned_off() {
        for (policy, said) in [(Some("always"), true), (Some("no"), false), (None, false)] {
            let mut journal = journal_of("web", None, false);
            journal.restart_policy = policy.map(str::to_string);
            let ending = by_hand(&journal, "nothing was touched");
            assert_eq!(ending.why().contains("restart policy"), said, "{policy:?}");
        }
    }

    async fn put_back_on(
        containers: &'static [(&'static str, &'static str)],
        journal: &Journal,
    ) -> (Result<(), NotPutBack>, Vec<String>) {
        let data = tempfile::tempdir().unwrap();
        let asked: std::sync::Arc<std::sync::Mutex<Vec<String>>> = std::sync::Arc::default();
        let docker = engine_with(data.path(), containers, std::sync::Arc::clone(&asked));
        let got = put_back(&docker, journal).await;
        let asked = asked.lock().unwrap().clone();
        (got, asked)
    }

    #[tokio::test]
    async fn a_name_is_not_taken_for_an_id_that_starts_with_it() {
        // Asked for "db", an engine answers with the container whose id
        // starts so; no container is called db.
        const HOLDS: &[(&str, &str)] = &[
            (
                "old",
                r#"{"Id":"old","Name":"/db-ghostship-old","State":{"Running":false}}"#,
            ),
            ("db", r#"{"Id":"db41","Name":"/other"}"#),
        ];
        let (_, asked) = put_back_on(HOLDS, &journal_of("db", None, false)).await;
        assert!(
            asked
                .iter()
                .any(|line| line.contains("/containers/old/rename")),
            "{asked:?}"
        );
    }

    #[tokio::test]
    async fn a_new_container_is_left_once_the_old_one_was_named_back_by_hand() {
        const HOLDS: &[(&str, &str)] = &[
            (
                "old",
                r#"{"Id":"old","Name":"/web","State":{"Running":true}}"#,
            ),
            ("new", r#"{"Id":"new","Name":"/web-new"}"#),
        ];
        let (got, asked) = put_back_on(HOLDS, &journal_of("web", Some("new"), false)).await;
        assert!(matches!(got, Err(NotPutBack::ByHand(_))), "{got:?}");
        assert!(
            asked.iter().all(|line| line.starts_with("GET ")),
            "{asked:?}"
        );
    }

    #[tokio::test]
    async fn the_old_one_is_kept_when_the_new_one_has_gone() {
        const HOLDS: &[(&str, &str)] = &[(
            "old",
            r#"{"Id":"old","Name":"/web-ghostship-old","State":{"Running":false}}"#,
        )];
        let (got, asked) = put_back_on(HOLDS, &journal_of("web", Some("new"), true)).await;
        assert!(matches!(got, Err(NotPutBack::ByHand(_))), "{got:?}");
        assert!(
            asked.iter().all(|line| line.starts_with("GET ")),
            "{asked:?}"
        );
    }

    // vendor/bollard-stubs: without it one such container spoils a whole list.
    #[test]
    fn podmans_stopped_reads_as_exited() {
        use bollard::models::{ContainerStateStatusEnum, ContainerSummaryStateEnum};
        let listed: Vec<bollard::models::ContainerSummary> =
            serde_json::from_str(r#"[{"State":"stopped"}]"#).unwrap();
        assert_eq!(listed[0].state, Some(ContainerSummaryStateEnum::EXITED));
        let one: bollard::models::ContainerInspectResponse =
            serde_json::from_str(r#"{"State":{"Status":"stopped"}}"#).unwrap();
        let status = one.state.and_then(|state| state.status);
        assert_eq!(status, Some(ContainerStateStatusEnum::EXITED));
    }

    #[test]
    fn registries_and_say_so() {
        assert_eq!(registry_of("nginx:latest"), "docker.io");
        assert_eq!(registry_of("sam/tool:1"), "docker.io");
        assert_eq!(registry_of("ghcr.io/x/app:1"), "ghcr.io");
        assert_eq!(
            registry_of("127.0.0.1:5077/gs-app:latest"),
            "127.0.0.1:5077"
        );
        assert_eq!(registry_of("localhost/app:latest"), "localhost");
        assert!(
            is_loopback("127.0.0.1:5077")
                && is_loopback("localhost")
                && is_loopback("localhost:5000")
        );
        assert!(!is_loopback("ghcr.io") && !is_loopback("192.168.1.5:5000"));
        let own = HashMap::from([(
            "io.containers.autoupdate".to_string(),
            "registry".to_string(),
        )]);
        assert!(opted_in(&own, None));
        assert!(
            !opted_in(&own, Some(&own)),
            "an image can't say so for itself"
        );
        assert!(!opted_in(&HashMap::new(), None));
        // Dozzle's labels (C6 Task 9): auto says so, off never, and an image can't say auto.
        let auto = HashMap::from([("dev.dozzle.update".to_string(), "auto".to_string())]);
        assert!(opted_in(&auto, None));
        assert!(!opted_in(&auto, Some(&auto)));
        let mut off = own.clone();
        off.insert("ghostship.update".to_string(), "off".to_string());
        assert!(!opted_in(&off, None), "off wins over the Podman label");
    }

    #[test]
    fn the_same_repository_however_written() {
        assert_eq!(normal_repository("docker.io/library/nginx"), "nginx");
        assert_eq!(normal_repository("nginx"), "nginx");
        assert_eq!(normal_repository("index.docker.io/sam/tool"), "sam/tool");
        assert_eq!(
            normal_repository("127.0.0.1:5077/gs-app"),
            "127.0.0.1:5077/gs-app"
        );
    }

    #[test]
    fn the_watch_needs_running_and_healthy_at_the_end() {
        use bollard::models::{ContainerState, Health};
        let running = |health: Option<HealthStatusEnum>| ContainerState {
            running: Some(true),
            health: health.map(|status| Health {
                status: Some(status),
                ..Default::default()
            }),
            ..Default::default()
        };
        let end = Duration::from_secs(WATCH_SECONDS);
        let (early, wait) = (end / 2, end);
        assert_eq!(judge(&running(None), early, wait), None, "still watching");
        assert_eq!(judge(&running(None), end, wait), Some(Ok(())));
        assert_eq!(
            judge(&running(Some(HealthStatusEnum::HEALTHY)), early, wait),
            None,
            "healthy early isn't the end"
        );
        assert!(
            judge(&running(Some(HealthStatusEnum::STARTING)), end, wait)
                .unwrap()
                .is_err(),
            "never became healthy"
        );
        assert!(
            judge(&running(Some(HealthStatusEnum::UNHEALTHY)), early, wait)
                .unwrap()
                .is_err()
        );
        let stopped = ContainerState {
            running: Some(false),
            exit_code: Some(3),
            ..Default::default()
        };
        assert!(
            judge(&stopped, early, wait)
                .unwrap()
                .unwrap_err()
                .contains("exit code 3")
        );
    }

    #[test]
    fn a_slow_start_gets_the_time_its_health_check_asks_for() {
        use bollard::models::{ContainerState, Health, HealthConfig};
        let seconds = |given: i64| Some(given * 1_000_000_000);
        let least = Duration::from_secs(WATCH_SECONDS);
        assert_eq!(health_wait(None), least, "no health check");
        assert_eq!(
            health_wait(Some(&HealthConfig::default())),
            Duration::from_secs(240),
            "the engine's defaults: four checks of 30 + 30 seconds"
        );
        let quick = HealthConfig {
            interval: seconds(1),
            timeout: seconds(1),
            retries: Some(1),
            ..Default::default()
        };
        assert_eq!(health_wait(Some(&quick)), least);
        let slow = HealthConfig {
            start_period: seconds(300),
            interval: seconds(10),
            timeout: seconds(5),
            retries: Some(3),
            ..Default::default()
        };
        assert_eq!(health_wait(Some(&slow)), Duration::from_secs(360));
        let hours = HealthConfig {
            start_period: Some(i64::MAX),
            retries: Some(i64::MAX),
            ..Default::default()
        };
        assert_eq!(health_wait(Some(&hours)), LONGEST_HEALTH_WAIT);

        let now = |status| ContainerState {
            running: Some(true),
            health: Some(Health {
                status: Some(status),
                ..Default::default()
            }),
            ..Default::default()
        };
        let wait = health_wait(Some(&slow));
        let later = least + Duration::from_secs(60);
        assert_eq!(judge(&now(HealthStatusEnum::STARTING), later, wait), None);
        assert_eq!(
            judge(&now(HealthStatusEnum::HEALTHY), later, wait),
            Some(Ok(()))
        );
        assert!(
            judge(&now(HealthStatusEnum::STARTING), wait, wait)
                .unwrap()
                .is_err()
        );
    }

    #[test]
    fn busy_containers_and_kept_aside_ones_are_refused() {
        let target = |name: &str, id: &str| Target {
            id: id.into(),
            name: name.into(),
            images: vec![],
            labels: HashMap::new(),
        };
        assert!(is_busy(&target("app-ghostship-old", "1")));
        assert!(!is_busy(&target("busy-test-app", "busy-test-id")));
        {
            let mut claim = Claim(Vec::new());
            claim.add("busy-test-app");
            assert!(is_busy(&target("busy-test-app", "x")));
        }
        assert!(
            !is_busy(&target("busy-test-app", "x")),
            "free again once it's over"
        );
    }

    #[test]
    fn references_keep_their_tag_and_pinned_ones_are_left() {
        assert_eq!(reference("nginx").as_deref(), Some("nginx:latest"));
        assert_eq!(reference("nginx:1.27").as_deref(), Some("nginx:1.27"));
        assert_eq!(
            reference("registry:5000/team/app").as_deref(),
            Some("registry:5000/team/app:latest")
        );
        assert_eq!(
            reference("lscr.io/linuxserver/sonarr:4").as_deref(),
            Some("lscr.io/linuxserver/sonarr:4")
        );
        assert_eq!(reference("nginx@sha256:abcd"), None);
        assert_eq!(
            split_reference("registry:5000/team/app:1.4"),
            ("registry:5000/team/app", "1.4")
        );
        assert_eq!(split_reference("nginx:latest"), ("nginx", "latest"));
        assert_eq!(reference("sha256:abcd"), None);
        assert_eq!(reference(&"a".repeat(64)), None);
    }

    #[test]
    fn what_shared_spaces_refuse_is_left_out_and_own_spaces_keep_everything() {
        let made = |uts: Option<&str>, ipc: Option<&str>| {
            let mut body = ContainerCreateBody {
                hostname: Some("box".into()),
                domainname: Some("example.test".into()),
                ..Default::default()
            };
            let mut host = HostConfig {
                uts_mode: uts.map(str::to_string),
                ipc_mode: ipc.map(str::to_string),
                shm_size: Some(65_536_000),
                ..Default::default()
            };
            leave_out_what_shared_spaces_refuse(&mut body, &mut host);
            (body.hostname, body.domainname, host.shm_size, host)
        };
        // Its own spaces, however the engine words them: nothing changes.
        for (uts, ipc) in [
            (None, None),
            (Some(""), Some("")),
            (Some("private"), Some("private")),
            (Some("private"), Some("shareable")),
        ] {
            let (hostname, domainname, shm, host) = made(uts, ipc);
            assert_eq!(hostname.as_deref(), Some("box"), "{uts:?} {ipc:?}");
            assert_eq!(domainname.as_deref(), Some("example.test"));
            assert_eq!(shm, Some(65_536_000), "{uts:?} {ipc:?}");
            assert_eq!(host.uts_mode.as_deref(), uts);
            assert_eq!(host.ipc_mode.as_deref(), ipc);
        }
        // The host's hostname and memory spaces: neither can be set, and the
        // modes themselves stay.
        let (hostname, domainname, shm, host) = made(Some("host"), Some("host"));
        assert_eq!((hostname, domainname, shm), (None, None, None));
        assert_eq!(host.uts_mode.as_deref(), Some("host"));
        assert_eq!(host.ipc_mode.as_deref(), Some("host"));
        // Each on its own.
        let (hostname, _, shm, _) = made(Some("host"), Some("private"));
        assert_eq!((hostname, shm), (None, Some(65_536_000)));
        let (hostname, _, shm, _) = made(None, Some("host"));
        assert_eq!((hostname.as_deref(), shm), (Some("box"), None));
        // No shared memory at all can't have a size either.
        let (_, _, shm, _) = made(None, Some("none"));
        assert_eq!(shm, None);
        // Another container's spaces: its hostname can't be set here; the
        // size of its shared memory is accepted and left alone.
        let (hostname, _, shm, _) = made(Some("container:abc"), Some("container:abc"));
        assert_eq!((hostname, shm), (None, Some(65_536_000)));
    }

    #[test]
    fn a_swappiness_is_copied_only_where_the_engine_can_set_it() {
        // Podman on cgroup version 2 reports 0 for a container without one.
        assert_eq!(swappiness_for_new(Some(0), Some("2")), None);
        assert_eq!(swappiness_for_new(Some(60), Some("2")), None);
        assert_eq!(swappiness_for_new(Some(0), None), None);
        // On version 1 it is a real setting, 0 included.
        assert_eq!(swappiness_for_new(Some(0), Some("1")), Some(0));
        assert_eq!(swappiness_for_new(None, Some("1")), None);
    }

    #[test]
    fn the_old_images_defaults_are_left_for_the_new_one() {
        let image = ImageConfig {
            env: Some(vec!["PATH=/usr/bin".into(), "VERSION=1".into()]),
            cmd: Some(vec!["serve".into()]),
            entrypoint: Some(vec!["/init".into()]),
            labels: Some(HashMap::from([(
                "org.opencontainers.image.version".into(),
                "1".into(),
            )])),
            exposed_ports: Some(vec!["80/tcp".into()]),
            working_dir: Some("/app".into()),
            ..Default::default()
        };
        let config = ContainerConfig {
            hostname: Some("0123456789ab".into()),
            env: Some(vec![
                "PATH=/usr/bin".into(),
                "VERSION=1".into(),
                "TZ=Europe/Berlin".into(),
            ]),
            cmd: Some(vec!["serve".into()]),
            entrypoint: Some(vec!["/init".into()]),
            labels: Some(HashMap::from([
                ("org.opencontainers.image.version".into(), "1".into()),
                ("com.docker.compose.project".into(), "media".into()),
            ])),
            exposed_ports: Some(vec!["80/tcp".into(), "9000/tcp".into()]),
            working_dir: Some("/app".into()),
            image: Some("app:latest".into()),
            ..Default::default()
        };
        let body = settings_for_new(&config, Some(&image), "0123456789abcdef", "app:latest");
        assert_eq!(body.env.unwrap(), vec!["TZ=Europe/Berlin".to_string()]);
        assert_eq!(body.cmd, None);
        assert_eq!(body.entrypoint, None);
        assert_eq!(
            body.hostname, None,
            "the old short id isn't kept as the host name"
        );
        assert_eq!(body.working_dir, None);
        assert_eq!(body.exposed_ports.unwrap(), vec!["9000/tcp".to_string()]);
        let labels = body.labels.unwrap();
        assert_eq!(
            labels.get("com.docker.compose.project").map(String::as_str),
            Some("media")
        );
        assert!(!labels.contains_key("org.opencontainers.image.version"));
        assert_eq!(body.image.as_deref(), Some("app:latest"));

        // Neither set an entrypoint: the new image's command applies.
        let image_no_entry = ImageConfig {
            entrypoint: None,
            ..image.clone()
        };
        let plain = ContainerConfig {
            entrypoint: None,
            ..config.clone()
        };
        let body = settings_for_new(&plain, Some(&image_no_entry), "x", "app:latest");
        assert_eq!(body.cmd, None, "the old image's command isn't carried over");
        // A command set for this container is kept.
        let own = ContainerConfig {
            cmd: Some(vec!["serve".into(), "--fast".into()]),
            entrypoint: Some(vec!["/init".into()]),
            ..config.clone()
        };
        let body = settings_for_new(&own, Some(&image), "x", "app:latest");
        assert_eq!(
            body.cmd.unwrap(),
            vec!["serve".to_string(), "--fast".to_string()]
        );
        assert_eq!(body.entrypoint, None);
    }

    #[test]
    fn network_settings_drop_what_docker_filled_in() {
        let endpoint = EndpointSettings {
            aliases: Some(vec!["sonarr".into(), "0123456789ab".into()]),
            ip_address: Some("172.18.0.5".into()),
            network_id: Some("n".into()),
            endpoint_id: Some("e".into()),
            mac_address: Some("02:42:ac:12:00:05".into()),
            ..Default::default()
        };
        let new = endpoint_for_new(&endpoint, "0123456789abcdef");
        assert_eq!(new.aliases.unwrap(), vec!["sonarr".to_string()]);
        assert_eq!(new.ip_address, None);
        assert_eq!(new.network_id, None);
        assert_eq!(new.mac_address, None);
    }
}

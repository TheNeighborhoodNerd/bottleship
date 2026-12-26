//! Ghostship's side of a run: whether this host can be updated with the
//! button, and starting the helper.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tokio::time::Instant;

use bollard::Docker;
use bollard::models::{
    ContainerCreateBody, ContainerInspectResponse, HealthConfig, HostConfig, Mount, MountPoint,
    MountType, RestartPolicy, RestartPolicyNameEnum,
};
use bollard::query_parameters::{CreateContainerOptionsBuilder, RemoveContainerOptionsBuilder};
use ghostship_engine::{containers, libpod, systemd, update};
use ghostship_proto::progress::UpdateProgress;
use ghostship_proto::self_update::{
    Blocked, Ended, MAX_VERSION, Request, RunsAs, Status, WORD_UPDATE_GHOSTSHIP,
};
use ghostship_proto::{FromGhostship, ToGhostship};

use super::{AGAIN_SECONDS, COMMAND, HELPER, Journal, MAX_TRIES, Runs, Stage};
use crate::config::Settings;
use crate::link::now;

/// One start of a helper at a time.
static STARTING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// How long a helper just started may take to note that it has begun.
const FIRST_SIGN: Duration = Duration::from_secs(60);

/// The changes asked by Bottleship that are under way.
static CHANGES: AtomicUsize = AtomicUsize::new(0);

/// Held for as long as one change is under way.
pub struct Changing(());

impl Changing {
    pub fn start() -> Self {
        CHANGES.fetch_add(1, Ordering::SeqCst);
        Self(())
    }
}

impl Drop for Changing {
    fn drop(&mut self) {
        CHANGES.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Whether anything is being changed: an update would cut it off.
fn busy() -> bool {
    update::any_busy() || CHANGES.load(Ordering::SeqCst) > 0
}

/// The helper's own label: only a container with it is ever removed for a
/// new one.
pub(crate) const HELPER_LABEL: &str = "ghostship.self_update";

/// What a run needs to know about this Ghostship.
struct Here {
    docker: Docker,
    own: ContainerInspectResponse,
    name: String,
    reference: String,
    runs: Runs,
    userns: Option<String>,
}

/// What stands in the way, and what can be said about how it runs.
struct No {
    why: Blocked,
    pinned: Option<String>,
}

impl From<Blocked> for No {
    fn from(why: Blocked) -> Self {
        Self { why, pinned: None }
    }
}

/// How it runs, filled in as far as it could be seen.
#[derive(Default)]
struct Seen {
    runs_as: RunsAs,
    name: Option<String>,
    auto_update: bool,
}

fn labels(own: &ContainerInspectResponse) -> HashMap<String, String> {
    own.config
        .as_ref()
        .and_then(|config| config.labels.clone())
        .unwrap_or_default()
}

/// The version or digest an image name is held to, if it is.
fn pinned(wanted: &str) -> Option<String> {
    let Some(reference) = update::reference(wanted) else {
        return Some(wanted.rsplit('@').next().unwrap_or(wanted).to_string());
    };
    let (_, tag) = update::split_reference(&reference);
    semver::Version::parse(tag.strip_prefix('v').unwrap_or(tag))
        .is_ok()
        .then(|| tag.to_string())
}

/// Whether a quadlet's file is the system's or an account's.
fn quadlet_runs_as(source: &str) -> RunsAs {
    if source.starts_with("/etc/containers/") || source.starts_with("/usr/") {
        RunsAs::RootQuadlet
    } else {
        RunsAs::UserQuadlet
    }
}

/// Which bus to ask about `podman-restart.service`. A `podman run` command
/// mounts the system's bus and sets no `GHOSTSHIP_SYSTEMD`; the system's only
/// answers for root Podman, as an account's service is on the account's bus.
fn restart_bus<'a>(
    said: Option<&'a str>,
    rootless: Option<bool>,
    system: &'a str,
) -> Option<&'a str> {
    said.or_else(|| (rootless == Some(false)).then_some(system))
}

/// Whether plain `podman run` containers come back after a reboot; `None`:
/// systemd couldn't be asked.
async fn restarts_after_reboot(settings: &Settings) -> Option<bool> {
    let rootless = libpod::get(Path::new(&settings.socket), "info")
        .await
        .ok()
        .and_then(|answer| libpod::parse_info(&answer).ok())
        .map(|info| info.rootless);
    let address = restart_bus(settings.systemd.as_deref(), rootless, &settings.system_bus)?;
    let bus = systemd::connect(address).await.ok()?;
    let manager = systemd::proxy(
        &bus,
        "/org/freedesktop/systemd1",
        "org.freedesktop.systemd1.Manager",
    )
    .await
    .ok()?;
    let state = manager
        .call::<_, _, String>("GetUnitFileState", &("podman-restart.service",))
        .await
        .ok()?;
    Some(state == "enabled")
}

async fn look(settings: &Settings, seen: &mut Seen) -> Result<Here, No> {
    let docker = containers::connect(&settings.socket).map_err(|_| Blocked::NoSocket)?;
    let own_id = containers::own_id();
    // Too short to be sure it is this container and no other.
    if own_id.len() < 12 {
        return Err(Blocked::NoSocket.into());
    }
    let own = docker
        .inspect_container(&own_id, None)
        .await
        .map_err(|_| Blocked::NoSocket)?;
    let name = own
        .name
        .as_deref()
        .unwrap_or_default()
        .trim_start_matches('/')
        .to_string();
    let labels = labels(&own);
    let podman = update::is_podman(&docker).await;
    let unit = labels.get("PODMAN_SYSTEMD_UNIT");
    seen.auto_update = labels.contains_key("io.containers.autoupdate");
    seen.name = Some(unit.unwrap_or(&name).clone());
    seen.runs_as = if unit.is_some() {
        RunsAs::Other
    } else if labels.contains_key("com.docker.compose.project") {
        RunsAs::Compose
    } else if podman {
        RunsAs::Podman
    } else {
        RunsAs::Docker
    };

    let wanted = own
        .config
        .as_ref()
        .and_then(|config| config.image.clone())
        .unwrap_or_default();
    // A quadlet's own lines come first: a pin is a line in its file.
    let quadlet = match unit {
        Some(_) => {
            let address = settings.systemd.as_deref().ok_or(Blocked::NoBus)?;
            let bus = systemd::connect(address)
                .await
                .map_err(|_| Blocked::NoBus)?;
            let quadlet = systemd::unit_for(&bus, &name, &labels)
                .await
                .map_err(|_| Blocked::NoBus)?;
            seen.runs_as = quadlet_runs_as(&quadlet.source_path);
            Some(quadlet)
        }
        None => None,
    };
    if let Some(pin) = pinned(&wanted) {
        return Err(No {
            why: Blocked::Pinned,
            pinned: Some(pin),
        });
    }
    let reference = update::reference(&wanted).ok_or(Blocked::Pinned)?;
    if ghostship_proto::labels::update(&labels) == Some(false) {
        return Err(Blocked::UpdateOff.into());
    }
    let registry = update::registry_of(&reference);
    if registry == "localhost" || !reference.contains('/') {
        return Err(Blocked::BuiltHere.into());
    }
    if update::is_loopback(registry) {
        return Err(Blocked::LocalRegistry.into());
    }
    // Docker can say an image was loaded or built here: it has no digest
    // from the repository it is named after.
    if !podman {
        let image = own.image.as_deref().unwrap_or_default();
        let (repository, _) = update::split_reference(&reference);
        let downloaded = docker.inspect_image(image).await.is_ok_and(|found| {
            found
                .repo_digests
                .iter()
                .flatten()
                .any(|digest| digest.split('@').next() == Some(repository))
        });
        if !downloaded {
            return Err(Blocked::BuiltHere.into());
        }
    }
    let runs = match quadlet {
        Some(quadlet) if quadlet.pulls_itself => return Err(Blocked::PullAlways.into()),
        Some(quadlet) => Runs::Quadlet { unit: quadlet.unit },
        None => {
            // `--rm` would leave nothing to put back.
            if own.host_config.as_ref().and_then(|host| host.auto_remove) == Some(true) {
                return Err(Blocked::Other.into());
            }
            if podman {
                if !can_change_policy(&docker).await {
                    return Err(Blocked::OldPodman.into());
                }
                match restarts_after_reboot(settings).await {
                    Some(true) => {}
                    Some(false) => return Err(Blocked::NoRestartService.into()),
                    None => return Err(Blocked::NoBus.into()),
                }
            }
            Runs::Container
        }
    };
    // Podman says `private` for keep-id and won't take that word back.
    let said = own
        .host_config
        .as_ref()
        .and_then(|host| host.userns_mode.clone())
        .filter(|mode| !mode.is_empty());
    let userns = match said.as_deref() {
        Some("private") if podman => {
            let path = ["containers/", own_id.as_str(), "/json"].concat();
            let answer = libpod::get(Path::new(&settings.socket), &path)
                .await
                .map_err(|_| Blocked::Other)?;
            let answer = serde_json::from_slice(&answer).map_err(|_| Blocked::Other)?;
            Some(keep_id(&answer).ok_or(Blocked::Other)?)
        }
        _ => said,
    };
    // The helper finds its journal in the same data folder.
    if mount_of(&own, &settings.data.to_string_lossy()).is_none() {
        return Err(Blocked::Other.into());
    }
    Ok(Here {
        docker,
        own,
        name,
        reference,
        runs,
        userns,
    })
}

/// Keep-id as words, from the mappings in Podman's own inspect: the account
/// (0 to the engine) is one ID inside. `None`: mapped some other way.
fn keep_id(inspect: &serde_json::Value) -> Option<String> {
    let own = |map: &str| {
        inspect["HostConfig"]["IDMappings"][map]
            .as_array()?
            .iter()
            .find_map(|entry| entry.as_str()?.strip_suffix(":0:1")?.parse::<u32>().ok())
    };
    Some(format!(
        "keep-id:uid={},gid={}",
        own("UidMap")?,
        own("GidMap")?
    ))
}

/// `podman update --restart` came in Podman 5.1.
fn takes_a_policy(version: &str) -> bool {
    let mut parts = version.split(['.', '-', '+']).map(str::parse::<u32>);
    matches!(
        (parts.next(), parts.next()),
        (Some(Ok(major)), Some(Ok(minor))) if (major, minor) >= (5, 1)
    )
}

async fn can_change_policy(docker: &Docker) -> bool {
    docker.version().await.is_ok_and(|version| {
        version.components.iter().flatten().any(|one| {
            one.name.to_ascii_lowercase().contains("podman") && takes_a_policy(&one.version)
        })
    })
}

/// When the next run may start.
fn again_at(settings: &Settings) -> Option<i64> {
    let (last, _) = super::outcome(&settings.data)?;
    let (at, until) = (now(), last.ended.saturating_add(AGAIN_SECONDS));
    // One that "ended" later than now was noted by a clock since set back.
    (last.ended <= at && at < until).then_some(until)
}

/// What Bottleship is told before anything is pressed. Whether the host
/// allows the word it knows from the allow list.
pub async fn status(settings: &Settings) -> Status {
    let mut seen = Seen::default();
    let looked = look(settings, &mut seen).await;
    let mut status = Status {
        runs_as: seen.runs_as,
        name: seen.name,
        auto_update: seen.auto_update,
        ..Status::default()
    };
    if let Err(no) = looked {
        status.blocked = Some(no.why);
        status.pinned = no.pinned;
    } else if super::open(&settings.data) {
        status.blocked = Some(Blocked::RunOpen);
    } else if let Some(until) = again_at(settings) {
        status.blocked = Some(Blocked::TooSoon);
        status.until = Some(until);
    }
    status.cleaned()
}

/// The mount that puts `path` into this container: the deepest one at or
/// above it.
fn mount_of<'a>(own: &'a ContainerInspectResponse, path: &str) -> Option<&'a MountPoint> {
    own.mounts
        .iter()
        .flatten()
        .filter(|mount| {
            mount.destination.as_deref().is_some_and(|at| {
                path.strip_prefix(at.trim_end_matches('/'))
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
                    && at != "/"
            })
        })
        .max_by_key(|mount| mount.destination.as_deref().map_or(0, str::len))
}

fn as_mount(found: &MountPoint) -> Option<Mount> {
    let volume = found.typ.as_deref() == Some("volume");
    Some(Mount {
        typ: Some(if volume {
            MountType::VOLUME
        } else {
            MountType::BIND
        }),
        source: if volume {
            found.name.clone()
        } else {
            found.source.clone()
        },
        target: Some(found.destination.clone()?),
        read_only: Some(found.rw == Some(false)),
        ..Default::default()
    })
}

/// The helper: Ghostship's own image and security settings, and of its mounts
/// only the data folder, the engine's socket and systemd's bus. None of its
/// labels or environment (they would hand it to systemd, auto-update, compose
/// or a console, and can hold secrets), no network, nothing to write but its
/// data, no capability.
fn helper_body(
    own: &ContainerInspectResponse,
    image: &str,
    data: &str,
    socket: &str,
    bus: Option<&str>,
    quadlet: bool,
    userns: Option<&str>,
) -> Result<ContainerCreateBody, String> {
    let mut mounts: Vec<Mount> = Vec::new();
    for path in [Some(data), Some(socket), bus].into_iter().flatten() {
        let mount = mount_of(own, path).and_then(as_mount);
        match mount {
            Some(mount) => {
                if !mounts.iter().any(|one| one.target == mount.target) {
                    mounts.push(mount);
                }
            }
            None => return Err(format!("{path} isn't given to Ghostship by a mount")),
        }
    }
    let host = own.host_config.clone().unwrap_or_default();
    let mut security = host.security_opt.unwrap_or_default();
    // Always on for the helper, however Ghostship's own has it written.
    security.retain(|option| !option.starts_with("no-new-privileges"));
    security.push("no-new-privileges".to_string());
    Ok(ContainerCreateBody {
        image: Some(image.to_string()),
        // It has none of Ghostship's settings: the two places it needs are
        // said.
        cmd: Some(vec![
            COMMAND.to_string(),
            socket.to_string(),
            data.to_string(),
        ]),
        user: own.config.as_ref().and_then(|config| config.user.clone()),
        labels: Some(HashMap::from([
            ("ghostship.protected".to_string(), "true".to_string()),
            (HELPER_LABEL.to_string(), "true".to_string()),
        ])),
        healthcheck: Some(HealthConfig {
            test: Some(vec!["NONE".to_string()]),
            ..Default::default()
        }),
        host_config: Some(HostConfig {
            mounts: Some(mounts),
            network_mode: Some("none".to_string()),
            readonly_rootfs: Some(true),
            cap_drop: Some(vec!["ALL".to_string()]),
            security_opt: Some(security),
            group_add: host.group_add,
            userns_mode: userns.map(str::to_string).or(host.userns_mode),
            // After a reboot, a quadlet's unit brings Ghostship back, which
            // starts the helper again. It must not be `always` there: cut the
            // power while the helper is made and Podman may not be able to
            // start it, and then podman-restart.service fails and stops the
            // host's other containers with it. Elsewhere nothing else would
            // start it, and only `always` comes back after a reboot.
            restart_policy: Some(RestartPolicy {
                name: Some(if quadlet {
                    RestartPolicyNameEnum::ON_FAILURE
                } else {
                    RestartPolicyNameEnum::ALWAYS
                }),
                maximum_retry_count: None,
            }),
            ..Default::default()
        }),
        ..Default::default()
    })
}

/// The bus address as a path, to find its mount.
fn bus_path(address: &str) -> Option<&str> {
    address.strip_prefix("unix:path=")?.split(',').next()
}

/// Whether a helper is there and running (or about to run again).
async fn helper_runs(docker: &Docker) -> bool {
    docker
        .inspect_container(HELPER, None)
        .await
        .ok()
        .and_then(|found| found.state)
        .is_some_and(|state| state.running == Some(true) || state.restarting == Some(true))
}

/// How long a container must stay one the engine can't describe before it
/// counts as broken and not as an engine in trouble.
const LASTS: Duration = Duration::from_millis(if cfg!(test) { 20 } else { 5_000 });

/// Frees a name of ours (the helper's, or Ghostship's own while it is made
/// again) where the engine holds it with nothing usable behind it. A power cut
/// while a container is made can leave that on Podman: one it can't describe
/// (and then it can't list any), or a name kept in its storage alone. Either
/// refuses a new container of that name. One it can describe is left, and so
/// is everything while the engine can't describe the one asking either.
pub(super) async fn clear_wreck(docker: &Docker, name: &str) {
    use bollard::errors::Error::DockerResponseServerError as Answered;
    let broken = async || match docker.inspect_container(name, None).await {
        Err(Answered {
            status_code: status @ (404 | 500),
            ..
        }) => Some(status),
        _ => None,
    };
    match broken().await {
        Some(500) => {
            tokio::time::sleep(LASTS).await;
            let engine_is_well = docker
                .inspect_container(&containers::own_id(), None)
                .await
                .is_ok();
            if broken().await != Some(500) || !engine_is_well {
                return;
            }
        }
        Some(_) => {}
        None => return,
    }
    let force = RemoveContainerOptionsBuilder::new()
        .v(false)
        .force(true)
        .build();
    match docker.remove_container(name, Some(force)).await {
        Ok(()) => eprintln!("A half-made container called {name} was removed."),
        // Nothing was holding the name.
        Err(Answered {
            status_code: 404, ..
        }) => {}
        Err(error) => eprintln!("The name {name} couldn't be freed: {error}"),
    }
}

/// Removes a helper of an earlier run. A container that only has the name is
/// left.
async fn remove_helper(docker: &Docker) -> Result<(), String> {
    let found = match docker.inspect_container(HELPER, None).await {
        Ok(found) => found,
        Err(bollard::errors::Error::DockerResponseServerError {
            status_code: 500, ..
        }) => {
            clear_wreck(docker, HELPER).await;
            return Ok(());
        }
        Err(_) => return Ok(()),
    };
    if !labels(&found).contains_key(HELPER_LABEL) {
        return Err(format!("another container is called {HELPER}"));
    }
    let force = RemoveContainerOptionsBuilder::new()
        .v(false)
        .force(true)
        .build();
    docker
        .remove_container(HELPER, Some(force))
        .await
        .map_err(|error| error.to_string())
}

async fn start_helper(
    settings: &Settings,
    docker: &Docker,
    own: &ContainerInspectResponse,
    journal: &Journal,
) -> Result<(), String> {
    remove_helper(docker).await?;
    clear_wreck(docker, HELPER).await;
    let bus = journal
        .systemd
        .as_deref()
        .filter(|_| matches!(journal.runs, Runs::Quadlet { .. }))
        .and_then(bus_path);
    let body = helper_body(
        own,
        &journal.old_image,
        &settings.data.to_string_lossy(),
        &journal.socket,
        bus,
        matches!(journal.runs, Runs::Quadlet { .. }),
        journal.userns.as_deref(),
    )?;
    let made = docker
        .create_container(
            Some(CreateContainerOptionsBuilder::new().name(HELPER).build()),
            body,
        )
        .await
        .map_err(|error| format!("the helper couldn't be made ({error})"))?;
    docker
        .start_container(&made.id, None)
        .await
        .map_err(|error| format!("the helper didn't start ({error})"))
}

/// "Update now". `None`: the helper runs.
pub async fn request(settings: &Settings, request: &Request) -> Option<Blocked> {
    let _one = STARTING.lock().await;
    let data = settings.data.as_path();
    if !settings.allows_now(WORD_UPDATE_GHOSTSHIP) {
        return Some(Blocked::NotAllowed);
    }
    // Told to stop: like every other change, none is begun now.
    if crate::winding_down::GATE.closed() {
        return Some(Blocked::Busy);
    }
    if super::open(data) {
        return Some(Blocked::RunOpen);
    }
    if again_at(settings).is_some() {
        return Some(Blocked::TooSoon);
    }
    if busy() {
        return Some(Blocked::Busy);
    }
    let here = match look(settings, &mut Seen::default()).await {
        Ok(here) => here,
        Err(no) => return Some(no.why),
    };
    if request.version.len() > MAX_VERSION {
        return Some(Blocked::Other);
    }
    let old_image = here.own.image.clone().unwrap_or_default();
    let from = here
        .docker
        .inspect_image(&old_image)
        .await
        .ok()
        .and_then(|image| image.config?.labels)
        .and_then(|labels| labels.get("org.opencontainers.image.version").cloned())
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());
    let policy = here
        .own
        .host_config
        .as_ref()
        .and_then(|host| host.restart_policy.as_ref());
    let journal = Journal {
        run: request.run,
        started: now(),
        bottleship: request.version.clone(),
        socket: settings.socket.clone(),
        systemd: settings.systemd.clone(),
        name: here.name,
        old_id: here.own.id.clone().unwrap_or_default(),
        old_image,
        reference: here.reference,
        runs: here.runs,
        userns: here.userns,
        restart_policy: policy
            .and_then(|policy| policy.name)
            .map(|name| name.to_string()),
        restart_retries: policy.and_then(|policy| policy.maximum_retry_count),
        stage: Stage::Fetch,
        new_image: None,
        new_id: None,
        to: None,
        from,
        swapped: 0,
        arrived: false,
        before_previous: None,
        failed: None,
        tries: 0,
        starts: 0,
    };
    if let Err(why) = super::write(data, &journal) {
        eprintln!("{why}");
        return Some(Blocked::Other);
    }
    // Asked again now that the journal refuses new ones: one may have begun
    // meanwhile.
    if busy() {
        super::withdraw(data);
        return Some(Blocked::Busy);
    }
    eprintln!(
        "Updating Ghostship, asked by Bottleship (run {}).",
        journal.run
    );
    if let Err(why) = start_helper(settings, &here.docker, &here.own, &journal).await {
        eprintln!("The update didn't start: {why}");
        super::close(data, &journal, Ended::Failed, now());
        return Some(Blocked::Other);
    }
    None
}

/// An open journal never locks Ghostship: one that finds no helper starts one
/// again from the image that ran, a few times at most, and one whose helper
/// never begins is closed. `unsigned` is since when that has been seen.
async fn resume(settings: &Settings, unsigned: &mut Option<Instant>) {
    let _one = STARTING.lock().await;
    let data = settings.data.as_path();
    let docker = containers::connect(&settings.socket);
    let Some(mut journal) = super::journal(data) else {
        if !super::no_run(data) {
            return;
        }
        *unsigned = None;
        super::tidy(data);
        // One left behind with no run would be started for ever.
        if let Ok(docker) = docker {
            let _ = remove_helper(&docker).await;
        }
        return;
    };
    let Ok(docker) = docker else {
        return;
    };
    // An engine that doesn't answer says nothing about the helper.
    if docker.ping().await.is_err() {
        return;
    }
    // A helper notes that it has begun before it touches anything.
    if journal.tries > 0 {
        *unsigned = None;
    } else if unsigned.get_or_insert_with(Instant::now).elapsed() >= FIRST_SIGN {
        let _ = remove_helper(&docker).await;
        // It may have noted it just now.
        let Some(read) = super::journal(data) else {
            return;
        };
        if read.tries == 0 {
            eprintln!("The update's helper never began: nothing was changed.");
            super::close(data, &read, Ended::Failed, now());
            return;
        }
        journal = read;
    }
    if helper_runs(&docker).await {
        return;
    }
    journal.starts += 1;
    if journal.starts > MAX_TRIES {
        // At whatever stage: a restart must not start a version nobody proved.
        super::helper::tag_back(&docker, &journal).await;
        let end = if journal.stage == Stage::Fetch {
            Ended::Failed
        } else {
            Ended::ByHand
        };
        super::close(data, &journal, end, now());
        return;
    }
    if let Err(why) = super::write(data, &journal) {
        eprintln!("{why}");
    }
    let started = match docker.inspect_container(&containers::own_id(), None).await {
        Ok(own) => start_helper(settings, &docker, &own, &journal).await,
        Err(error) => Err(error.to_string()),
    };
    match started {
        Ok(()) => eprintln!("An update of Ghostship was cut off: its helper runs again."),
        Err(why) => eprintln!("The update's helper couldn't be started: {why}"),
    }
}

/// Looks now and then for a run whose helper is gone.
pub async fn keep_resumed(settings: Settings) {
    let mut unsigned = None;
    loop {
        resume(&settings, &mut unsigned).await;
        tokio::time::sleep(Duration::from_secs(30)).await;
    }
}

/// Whether a request changes something: none is taken while a run goes on
/// (a put-back would undo part of it, or the old one is about to stop).
pub fn changes(request: &ToGhostship) -> bool {
    use ToGhostship as To;
    matches!(
        request,
        To::Action(_)
            | To::Unlock(_)
            | To::SetAllowed(_)
            | To::ApproveAllowed(_)
            | To::ContainerCreate(_)
            | To::Recreate(_)
            | To::ContainerChange(_)
            | To::StorageCreate(_)
            | To::Prune(_)
            | To::PodCreate(_)
            | To::PodAction(_)
            | To::UnitAction(_)
            | To::SystemChange(_)
            | To::StackWrite(_)
            | To::StackAct(_)
            | To::RegistryLogin(_)
            | To::RegistryForget(_)
            | To::Images(_)
            | To::Templates(_)
            | To::TerminalOpen(_)
    )
}

/// For a session whose Bottleship asked: whether the button works here, and
/// again when that changes; a run's progress; and the last outcome until
/// Bottleship has it.
pub async fn tell(settings: Settings, to: tokio::sync::mpsc::Sender<FromGhostship>) {
    let data = settings.data.clone();
    let mut said: Option<Status> = None;
    let mut told: Option<u64> = None;
    let mut open = false;
    let mut passed = None;
    let mut looked: Option<tokio::time::Instant> = None;
    while !to.is_closed() {
        let now_open = super::open(&data);
        let outcome = super::outcome(&data)
            .filter(|(outcome, kept)| !kept && told != Some(outcome.run))
            .map(|(outcome, _)| outcome);
        let due = looked.is_none_or(|at| at.elapsed() >= Duration::from_secs(60));
        if due || now_open != open || outcome.is_some() {
            open = now_open;
            looked = Some(tokio::time::Instant::now());
            let status = status(&settings).await;
            if said.as_ref() != Some(&status) {
                if to
                    .send(FromGhostship::SelfUpdateStatus(status.clone()))
                    .await
                    .is_err()
                {
                    return;
                }
                said = Some(status);
            }
        }
        if let Some(outcome) = outcome {
            told = Some(outcome.run);
            if to
                .send(FromGhostship::SelfUpdateDone(outcome))
                .await
                .is_err()
            {
                return;
            }
        }
        if now_open
            && let Ok(bytes) = std::fs::read(super::folder(&data).join("progress.json"))
            && let Ok(progress) = serde_json::from_slice::<UpdateProgress>(&bytes)
            && passed.as_ref() != Some(&progress)
            && crate::away::send_progress(&progress)
        {
            passed = Some(progress);
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn versions_and_digests_are_pins_and_moving_tags_are_not() {
        let image = "ghcr.io/example/ghostship";
        for moving in ["", ":latest", ":nightly", ":edge"] {
            assert_eq!(pinned(&format!("{image}{moving}")), None, "{moving}");
        }
        assert_eq!(pinned(&format!("{image}:0.0.7")).as_deref(), Some("0.0.7"));
        assert_eq!(
            pinned(&format!("{image}@sha256:0a1b")).as_deref(),
            Some("sha256:0a1b")
        );
    }

    #[test]
    fn the_helper_gets_three_mounts_and_nothing_else_of_ghostships() {
        let mount = |kind: &str, at: &str| MountPoint {
            typ: Some(kind.to_string()),
            name: (kind == "volume").then(|| "ghostship-data".to_string()),
            source: Some(format!("/host{at}")),
            destination: Some(at.to_string()),
            rw: Some(true),
            ..Default::default()
        };
        let own = ContainerInspectResponse {
            config: Some(bollard::models::ContainerConfig {
                env: Some(vec!["GHOSTSHIP_PAIR_CODE=secret".to_string()]),
                labels: Some(HashMap::from([(
                    "PODMAN_SYSTEMD_UNIT".to_string(),
                    "ghostship.service".to_string(),
                )])),
                user: Some("65532".to_string()),
                ..Default::default()
            }),
            host_config: Some(HostConfig {
                security_opt: Some(vec!["apparmor=unconfined".to_string()]),
                group_add: Some(vec!["998".to_string()]),
                userns_mode: Some("private".to_string()),
                ..Default::default()
            }),
            mounts: Some(vec![
                mount("volume", "/data"),
                mount("bind", "/run/podman"),
                mount("bind", "/disks/media"),
                mount("bind", "/run/dbus/system_bus_socket"),
            ]),
            ..Default::default()
        };
        let body = helper_body(
            &own,
            "sha256:old",
            "/data",
            "/run/podman/podman.sock",
            bus_path("unix:path=/run/dbus/system_bus_socket"),
            true,
            Some("keep-id:uid=1001,gid=1001"),
        )
        .unwrap();
        assert_eq!(body.env, None);
        assert_eq!(body.labels.unwrap().len(), 2);
        let host = body.host_config.unwrap();
        // Never the word Podman won't take back.
        assert_eq!(
            host.userns_mode.as_deref(),
            Some("keep-id:uid=1001,gid=1001")
        );
        let targets: Vec<String> = host
            .mounts
            .unwrap()
            .into_iter()
            .filter_map(|mount| mount.target)
            .collect();
        assert_eq!(
            targets,
            ["/data", "/run/podman", "/run/dbus/system_bus_socket"]
        );
        assert_eq!(
            host.restart_policy.and_then(|policy| policy.name),
            Some(RestartPolicyNameEnum::ON_FAILURE)
        );
        let elsewhere = helper_body(
            &own,
            "i",
            "/data",
            "/run/podman/podman.sock",
            None,
            false,
            None,
        )
        .unwrap()
        .host_config
        .and_then(|host| host.restart_policy)
        .and_then(|policy| policy.name);
        assert_eq!(elsewhere, Some(RestartPolicyNameEnum::ALWAYS));
        assert_eq!(host.network_mode.as_deref(), Some("none"));
        assert_eq!(host.cap_drop, Some(vec!["ALL".to_string()]));
        assert_eq!(
            host.security_opt.unwrap(),
            ["apparmor=unconfined", "no-new-privileges"]
        );
        assert!(
            helper_body(
                &own,
                "i",
                "/data",
                "/var/run/docker.sock",
                None,
                false,
                None
            )
            .is_err()
        );
    }

    #[test]
    fn keep_id_is_read_from_the_mappings_and_old_podman_is_told_apart() {
        let said = |uid: &str, gid: &str| {
            serde_json::json!({"HostConfig": {"IDMappings": {
                "UidMap": ["0:1:1001", uid], "GidMap": ["0:1:1001", gid]}}})
        };
        assert_eq!(
            keep_id(&said("1001:0:1", "61000:0:1")).as_deref(),
            Some("keep-id:uid=1001,gid=61000")
        );
        // `nomap`, `auto` and hand-made maps give the account no ID inside.
        assert_eq!(keep_id(&said("0:1:65536", "1001:0:1")), None);
        assert_eq!(keep_id(&serde_json::json!({"HostConfig": {}})), None);
        for (version, takes) in [
            ("5.1.0", true),
            ("5.7.0-rc1", true),
            ("6.0", true),
            ("5.0.3", false),
            ("4.9.3", false),
            ("", false),
        ] {
            assert_eq!(takes_a_policy(version), takes, "{version}");
        }
    }

    #[test]
    fn the_systems_bus_answers_only_for_root_podman() {
        let system = "unix:path=/system";
        for (said, rootless, asked) in [
            (Some("unix:path=/user"), Some(true), Some("unix:path=/user")),
            (None, Some(false), Some(system)),
            (None, Some(true), None),
            (None, None, None),
        ] {
            assert_eq!(restart_bus(said, rootless, system), asked, "{rootless:?}");
        }
    }
}

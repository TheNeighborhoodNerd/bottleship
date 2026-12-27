//! Quadlets (step 44d): Podman containers that systemd runs from a
//! `.container` file. They are started, stopped, restarted and updated
//! through systemd over D-Bus, never the container API (systemd would fight
//! it, and may remove the container).
//!
//! A container's `PODMAN_SYSTEMD_UNIT` label says which unit runs it, but a
//! label can come from an image, so it is never taken on trust: the unit
//! must be one quadlet made from a `.container` file, and its command must
//! name this very container (`--name <it>`; container names are unique).
//! Otherwise a hostile image could point at `sshd.service`.

use std::time::Duration;

use zbus::Connection;
use zbus::OwnedObjectPath;

const DESTINATION: &str = "org.freedesktop.systemd1";
const MANAGER_PATH: &str = "/org/freedesktop/systemd1";
const MANAGER: &str = "org.freedesktop.systemd1.Manager";
pub const UNIT: &str = "org.freedesktop.systemd1.Unit";
const SERVICE: &str = "org.freedesktop.systemd1.Service";
/// How long a start, stop or restart may take to settle.
const SETTLE_SECONDS: u64 = 90;

/// One `ExecStart` entry: path, arguments, and fields not used here.
type ExecCommand = (String, Vec<String>, bool, u64, u64, u64, u64, u32, i32, i32);

pub fn said(error: &zbus::Error) -> String {
    format!(
        "systemd said: {}",
        error.to_string().chars().take(200).collect::<String>()
    )
}

/// Connects to the bus at `address` (like `unix:path=/run/dbus/system_bus_socket`,
/// or a user's `unix:path=/run/user/1000/bus` for rootless Podman).
pub async fn connect(address: &str) -> Result<Connection, String> {
    zbus::connection::Builder::address(address)
        .build()
        .await
        .map_err(|e| format!("can't reach systemd at {address}: {e}"))
}

/// The bus for acting on a quadlet, or why there is none.
pub async fn for_quadlet(address: Option<&str>, container: &str) -> Result<Connection, String> {
    let Some(address) = address else {
        return Err(format!(
            "{container} is run by systemd (a quadlet): Ghostship needs GHOSTSHIP_SYSTEMD to reach systemd (see the guide)"
        ));
    };
    connect(address).await
}

/// A unit name a quadlet makes: letters, digits and `:_.@-\`, ending in
/// `.service`.
pub fn unit_name_ok(unit: &str) -> bool {
    unit.len() <= 255
        && unit.ends_with(".service")
        && unit.len() > ".service".len()
        && unit
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ":_.@-\\".contains(c))
}

/// Whether the unit's command runs the container named `name`: quadlet
/// writes `podman run … --name <name> …` (or `--name=<name>`).
pub fn runs_container(commands: &[ExecCommand], name: &str) -> bool {
    commands.iter().any(|(path, argv, ..)| {
        // Both the program systemd runs and its argv[0] are podman.
        let is_podman = |program: &str| program.rsplit('/').next() == Some("podman");
        let runs_podman = is_podman(path) && argv.first().is_some_and(|first| is_podman(first));
        let named = argv
            .windows(2)
            .any(|pair| pair[0] == "--name" && pair[1] == name)
            || argv
                .iter()
                .any(|arg| arg.strip_prefix("--name=") == Some(name));
        runs_podman && argv.iter().any(|arg| arg == "run") && named
    })
}

/// Whether the unit's commands create the pod named `name`: quadlet writes
/// `podman pod create … --name <name> …` in `ExecStartPre`.
pub fn creates_pod(commands: &[ExecCommand], name: &str) -> bool {
    commands.iter().any(|(path, argv, ..)| {
        let is_podman = |program: &str| program.rsplit('/').next() == Some("podman");
        let runs_podman = is_podman(path) && argv.first().is_some_and(|first| is_podman(first));
        let creates = argv
            .windows(2)
            .any(|pair| pair[0] == "pod" && pair[1] == "create");
        let named = argv
            .windows(2)
            .any(|pair| pair[0] == "--name" && pair[1] == name)
            || argv
                .iter()
                .any(|arg| arg.strip_prefix("--name=") == Some(name));
        runs_podman && creates && named
    })
}

/// The name a command takes over from whatever has it: `podman run
/// --replace --name X` (a container) or `podman pod create --replace --name
/// P`. `argv`: program first. The first `--name` after `run` is quadlet's
/// own (the image's own words follow); `pod create` takes the last `--name`
/// or `-n`.
pub fn replaced_name(argv: &[String]) -> Option<(bool, String)> {
    let program = argv.first()?;
    if program.rsplit('/').next() != Some("podman") {
        return None;
    }
    let (pod, after) = argv.iter().enumerate().find_map(|(at, arg)| {
        let next = argv.get(at + 1).map(String::as_str);
        match (arg.as_str(), next) {
            ("run", _) => Some((false, at + 1)),
            ("pod", Some("create")) => Some((true, at + 2)),
            _ => None,
        }
    })?;
    let rest = argv.get(after..)?;
    if !rest
        .iter()
        .any(|arg| arg == "--replace" || arg == "--replace=true")
    {
        return None;
    }
    let mut words = rest.iter();
    let mut given = None;
    while let Some(word) = words.next() {
        if word == "--name" || (pod && word == "-n") {
            given = words.next().cloned();
        } else if let Some(name) = word.strip_prefix("--name=") {
            given = Some(name.to_string());
        } else if pod && let Some(name) = word.strip_prefix("-n") {
            given = Some(name.strip_prefix('=').unwrap_or(name).to_string());
        }
        if !pod && given.is_some() {
            break;
        }
    }
    given.map(|name| (pod, name))
}

/// The names a unit's commands would take over, as systemd has them (with
/// drop-ins and specifiers filled in).
pub async fn replaced_names(bus: &Connection, unit: &str) -> Result<Vec<(bool, String)>, String> {
    let path = unit_path(bus, unit).await?;
    let service = proxy(bus, &path, SERVICE).await?;
    let mut found = Vec::new();
    for property in ["ExecStartPre", "ExecStart"] {
        let commands: Vec<ExecCommand> =
            service.get_property(property).await.map_err(|e| said(&e))?;
        found.extend(
            commands
                .iter()
                .filter_map(|(_, argv, ..)| replaced_name(argv)),
        );
    }
    Ok(found)
}

/// Where systemd says the unit comes from: a quadlet `.container` or `.pod`
/// file, whose names are checked before a start.
pub async fn made_by_quadlet(bus: &Connection, unit: &str) -> Result<bool, String> {
    let (_, source) = load_state(bus, unit).await?;
    Ok(quadlet_source(&source, ".container") || quadlet_source(&source, ".pod"))
}

/// The unit that runs this quadlet pod, checked as for containers: made
/// from a `.pod` quadlet file, and its `pod create` names this very pod.
pub async fn pod_unit_for(bus: &Connection, pod: &str, unit: &str) -> Result<String, String> {
    if !unit_name_ok(unit) {
        return Err(format!(
            "{pod}'s systemd unit name isn't one a quadlet makes"
        ));
    }
    let path = unit_path(bus, unit).await?;
    let source: String = proxy(bus, &path, UNIT)
        .await?
        .get_property("SourcePath")
        .await
        .map_err(|e| said(&e))?;
    if !quadlet_source(&source, ".pod") {
        return Err(format!(
            "{unit} wasn't made from a quadlet .pod file, so Ghostship won't act on it for {pod}"
        ));
    }
    let commands: Vec<ExecCommand> = proxy(bus, &path, SERVICE)
        .await?
        .get_property("ExecStartPre")
        .await
        .map_err(|e| said(&e))?;
    if !creates_pod(&commands, pod) {
        return Err(format!(
            "{unit} doesn't make the pod {pod}, so Ghostship won't act on it"
        ));
    }
    Ok(unit.to_owned())
}

/// Whether systemd made the unit from a quadlet `.container` file, in one
/// of the folders quadlet reads (system-wide, or a user's own).
pub fn from_quadlet(source_path: &str) -> bool {
    quadlet_source(source_path, ".container")
}

/// Whether systemd made the unit from a quadlet file of this kind
/// (`.container`, `.pod`), in one of the folders quadlet reads.
pub fn quadlet_source(source_path: &str, kind: &str) -> bool {
    const SYSTEM: [&str; 4] = [
        "/etc/containers/systemd/",
        "/usr/share/containers/systemd/",
        "/run/containers/systemd/",
        "/usr/lib/containers/systemd/",
    ];
    let users_own = (source_path.starts_with("/home/") || source_path.starts_with("/root/"))
        && source_path.contains("/.config/containers/systemd/");
    source_path.ends_with(kind)
        && !source_path.contains("/../")
        && (SYSTEM.iter().any(|folder| source_path.starts_with(folder)) || users_own)
}

/// Whether the unit pulls its own image when it starts (`--pull=always` or
/// `newer`): a put-back by tag wouldn't hold, so it isn't updated.
pub fn pulls_itself(commands: &[ExecCommand]) -> bool {
    commands.iter().any(|(_, argv, ..)| {
        argv.windows(2)
            .any(|pair| pair[0] == "--pull" && pair[1] != "never" && pair[1] != "missing")
            || argv.iter().any(|arg| {
                arg.strip_prefix("--pull=")
                    .is_some_and(|policy| policy != "never" && policy != "missing")
            })
    })
}

pub async fn proxy<'a>(
    bus: &'a Connection,
    path: &'a str,
    interface: &'a str,
) -> Result<zbus::Proxy<'a>, String> {
    zbus::Proxy::new(bus, DESTINATION, path, interface)
        .await
        .map_err(|e| said(&e))
}

pub async fn unit_path(bus: &Connection, unit: &str) -> Result<String, String> {
    let manager = proxy(bus, MANAGER_PATH, MANAGER).await?;
    let path: OwnedObjectPath = manager
        .call("LoadUnit", &(unit,))
        .await
        .map_err(|e| said(&e))?;
    Ok(path.as_str().to_string())
}

/// The quadlet kinds whose generated units name images, volumes or networks.
pub const QUADLET_SOURCES: [&str; 7] = [
    ".container",
    ".volume",
    ".network",
    ".pod",
    ".kube",
    ".image",
    ".build",
];

/// The most generated units read for one answer.
pub const MAX_GENERATED: usize = 500;

/// Every quadlet unit systemd generated, started or not (a stopped quadlet
/// with no `[Install]` section is still listed as `generated`; checked on
/// rootless Podman 2026-12-13): the arguments of its `ExecStartPre` and
/// `ExecStart` commands, program first.
pub async fn generated_quadlet_commands(bus: &Connection) -> Result<Vec<Vec<String>>, String> {
    let manager = proxy(bus, MANAGER_PATH, MANAGER).await?;
    let files: Vec<(String, String)> = manager
        .call(
            "ListUnitFilesByPatterns",
            &(vec!["generated"], vec!["*.service"]),
        )
        .await
        .map_err(|e| said(&e))?;
    let mut found = Vec::new();
    for (file, _) in files.into_iter().take(MAX_GENERATED) {
        let unit = file.rsplit('/').next().unwrap_or(&file);
        if !unit_name_ok(unit) {
            continue;
        }
        let path = unit_path(bus, unit).await?;
        let source: String = proxy(bus, &path, UNIT)
            .await?
            .get_property("SourcePath")
            .await
            .map_err(|e| said(&e))?;
        if !QUADLET_SOURCES.iter().any(|kind| source.ends_with(kind)) {
            continue;
        }
        let service = proxy(bus, &path, SERVICE).await?;
        for property in ["ExecStartPre", "ExecStart"] {
            let commands: Vec<ExecCommand> =
                service.get_property(property).await.map_err(|e| said(&e))?;
            found.extend(commands.into_iter().map(|(_, argv, ..)| argv));
        }
    }
    Ok(found)
}

/// A quadlet's unit, checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quadlet {
    pub unit: String,
    /// It pulls its own image when it starts (see [`pulls_itself`]).
    pub pulls_itself: bool,
    /// The quadlet file systemd made the unit from (checked by
    /// [`from_quadlet`]).
    pub source_path: String,
}

/// The unit that runs this quadlet container, checked (see the module
/// notes); why not, otherwise.
pub async fn unit_for(
    bus: &Connection,
    container: &str,
    labels: &std::collections::HashMap<String, String>,
) -> Result<Quadlet, String> {
    let Some(unit) = labels.get("PODMAN_SYSTEMD_UNIT") else {
        return Err(format!("{container} isn't run by systemd"));
    };
    if !unit_name_ok(unit) {
        return Err(format!(
            "{container}'s systemd unit name isn't one a quadlet makes"
        ));
    }
    let path = unit_path(bus, unit).await?;
    let unit_proxy = proxy(bus, &path, UNIT).await?;
    let source: String = unit_proxy
        .get_property("SourcePath")
        .await
        .map_err(|e| said(&e))?;
    if !from_quadlet(&source) {
        return Err(format!(
            "{unit} wasn't made from a quadlet .container file, so Ghostship won't act on it for {container}"
        ));
    }
    let service = proxy(bus, &path, SERVICE).await?;
    let commands: Vec<ExecCommand> = service
        .get_property("ExecStart")
        .await
        .map_err(|e| said(&e))?;
    if !runs_container(&commands, container) {
        return Err(format!(
            "{unit} doesn't run {container}, so Ghostship won't act on it"
        ));
    }
    Ok(Quadlet {
        unit: unit.clone(),
        pulls_itself: pulls_itself(&commands),
        source_path: source,
    })
}

/// Why an action on a unit didn't work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Acted {
    /// systemd refused the job (not allowed, say): nothing happened.
    NotDone(String),
    /// The job ran but the unit didn't end where it should.
    Failed(String),
}

impl std::fmt::Display for Acted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotDone(why) | Self::Failed(why) => f.write_str(why),
        }
    }
}

/// The unit's state and the id of its current run, read fresh (a new proxy
/// each time: nothing cached).
/// systemd's daemon-reload: the quadlet generator runs again and new or
/// changed units load (C3 stacks).
pub async fn reload(bus: &Connection) -> Result<(), String> {
    let manager = proxy(bus, MANAGER_PATH, MANAGER).await?;
    let _: () = manager.call("Reload", &()).await.map_err(|e| said(&e))?;
    Ok(())
}

/// Clears a unit's `failed` state; nothing to clear is fine.
pub async fn reset_failed(bus: &Connection, unit: &str) {
    if let Ok(manager) = proxy(bus, MANAGER_PATH, MANAGER).await {
        let _: Result<(), _> = manager.call("ResetFailedUnit", &(unit,)).await;
    }
}

/// A unit's `LoadState` and the file it comes from: its `SourcePath` (the
/// quadlet file, for a generated unit), else its `FragmentPath`.
pub async fn load_state(bus: &Connection, unit: &str) -> Result<(String, String), String> {
    let path = unit_path(bus, unit).await?;
    let unit_proxy = proxy(bus, &path, UNIT).await?;
    let load: String = unit_proxy
        .get_property("LoadState")
        .await
        .map_err(|e| said(&e))?;
    let source: String = unit_proxy
        .get_property("SourcePath")
        .await
        .unwrap_or_default();
    let fragment: String = unit_proxy
        .get_property("FragmentPath")
        .await
        .unwrap_or_default();
    Ok((load, if source.is_empty() { fragment } else { source }))
}

async fn unit_state(bus: &Connection, path: &str) -> Result<(String, Vec<u8>), String> {
    let unit_proxy = proxy(bus, path, UNIT).await?;
    let state: String = unit_proxy
        .get_property("ActiveState")
        .await
        .map_err(|e| said(&e))?;
    let run: Vec<u8> = unit_proxy
        .get_property("InvocationID")
        .await
        .map_err(|e| said(&e))?;
    Ok((state, run))
}

/// Whether the unit runs now, or is on its way to.
pub async fn runs(bus: &Connection, unit: &str) -> Result<bool, String> {
    let path = unit_path(bus, unit).await?;
    let (state, _) = unit_state(bus, &path).await?;
    Ok(matches!(
        state.as_str(),
        "active" | "activating" | "reloading"
    ))
}

/// Whether a new run of a unit has settled: `Some(true)` once it is up, or
/// has run and finished (a one-shot service goes `activating`, then
/// `inactive`, #188), `Some(false)` if it failed, `None` while it is still
/// on its way.
fn new_run_settled(state: &str) -> Option<bool> {
    match state {
        "active" | "inactive" => Some(true),
        "failed" => Some(false),
        _ => None,
    }
}

/// Starts, stops or restarts the unit, and waits until the job has done its
/// work: for a start or restart, a new run of the unit that is active (or, for
/// a one-shot service, has finished); for a stop, inactive (or failed:
/// stopped either way).
/// A quadlet's container stopped at once: SIGKILL to every process of its
/// unit, through systemd (the container API would fight it). systemd then
/// sees the unit end, and its own restart rule applies.
async fn kill(bus: &Connection, unit: &str) -> Result<(), Acted> {
    const SIGKILL: i32 = 9;
    let manager = proxy(bus, MANAGER_PATH, MANAGER)
        .await
        .map_err(Acted::NotDone)?;
    let _: () = manager
        .call("KillUnit", &(unit, "all", SIGKILL))
        .await
        .map_err(|e| Acted::NotDone(said(&e)))?;
    Ok(())
}

pub async fn act(
    bus: &Connection,
    unit: &str,
    action: ghostship_proto::ContainerAction,
) -> Result<(), Acted> {
    use ghostship_proto::ContainerAction;
    if action == ContainerAction::Kill {
        return kill(bus, unit).await;
    }
    let path = unit_path(bus, unit).await.map_err(Acted::NotDone)?;
    let (state_before, run_before) = unit_state(bus, &path).await.map_err(Acted::NotDone)?;
    if action == ContainerAction::Start && state_before == "active" {
        return Ok(());
    }
    let method = match action {
        ContainerAction::Start => "StartUnit",
        ContainerAction::Stop => "StopUnit",
        ContainerAction::Restart | ContainerAction::Update => "RestartUnit",
        // Pausing and health checks are the engine's, never systemd's.
        ContainerAction::Kill
        | ContainerAction::Pause
        | ContainerAction::Resume
        | ContainerAction::HealthCheck => {
            return Err(Acted::NotDone(format!(
                "systemd doesn't {} containers",
                action.word()
            )));
        }
    };
    let manager = proxy(bus, MANAGER_PATH, MANAGER)
        .await
        .map_err(Acted::NotDone)?;
    // A unit that failed too often in a row (its restart limit) refuses to
    // start until that is cleared; nothing to clear is fine.
    if action != ContainerAction::Stop {
        let _: Result<(), _> = manager.call("ResetFailedUnit", &(unit,)).await;
    }
    let _job: OwnedObjectPath = manager
        .call(method, &(unit, "replace"))
        .await
        .map_err(|e| Acted::NotDone(said(&e)))?;
    let started = tokio::time::Instant::now();
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let (state, run) = unit_state(bus, &path).await.map_err(Acted::Failed)?;
        if action == ContainerAction::Stop {
            if state == "inactive" || state == "failed" {
                return Ok(());
            }
        } else if run != run_before && !run.is_empty() {
            // A new run of the unit: wait for it to be up, or to fail.
            match new_run_settled(&state) {
                Some(true) => return Ok(()),
                Some(false) => {
                    return Err(Acted::Failed(format!("systemd says {unit} failed")));
                }
                None => {}
            }
        } else if state == "failed" && started.elapsed() >= Duration::from_secs(15) {
            return Err(Acted::Failed(format!("systemd says {unit} failed")));
        }
        if started.elapsed() >= Duration::from_secs(SETTLE_SECONDS) {
            return Err(Acted::Failed(format!(
                "{unit} didn't settle in time (it is {state})"
            )));
        }
    }
}

/// A quadlet Bottleship stopped: systemd removed its container, so it is
/// remembered (in `/data`) to be listed and started again. Its unit is
/// checked again before every action.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Stopped {
    pub unit: String,
    pub images: Vec<String>,
    pub labels: std::collections::HashMap<String, String>,
    /// The pod it is in, once the list has said so ([`add_stopped`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pod: Option<String>,
}

/// The most stopped quadlets remembered.
const MAX_STOPPED: usize = 50;

fn stopped_path(data: &std::path::Path) -> std::path::PathBuf {
    data.join("stopped-quadlets.json")
}

pub fn stopped(data: &std::path::Path) -> std::collections::BTreeMap<String, Stopped> {
    std::fs::read(stopped_path(data))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn save_stopped(data: &std::path::Path, all: &std::collections::BTreeMap<String, Stopped>) {
    let path = stopped_path(data);
    let saved = serde_json::to_vec(all)
        .map_err(std::io::Error::other)
        .and_then(|bytes| crate::files::write_private(&path, &bytes));
    if let Err(error) = saved {
        eprintln!("The list of stopped quadlets couldn't be saved: {error}");
    }
}

/// One change to the stopped list at a time.
static STOPPED_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn stopped_lock() -> std::sync::MutexGuard<'static, ()> {
    STOPPED_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub fn remember_stopped(data: &std::path::Path, target: &crate::containers::Target, unit: &str) {
    let _one = stopped_lock();
    let mut all = stopped(data);
    if all.len() >= MAX_STOPPED && !all.contains_key(&target.name) {
        return;
    }
    all.insert(
        target.name.clone(),
        Stopped {
            unit: unit.to_string(),
            images: target.images.clone(),
            labels: target.labels.clone(),
            pod: None,
        },
    );
    save_stopped(data, &all);
}

pub fn forget_stopped(data: &std::path::Path, name: &str) {
    let _one = stopped_lock();
    let mut all = stopped(data);
    if all.remove(name).is_some() {
        save_stopped(data, &all);
    }
}

/// A stopped quadlet as a target (no container id: it has no container).
pub fn stopped_target(data: &std::path::Path, name: &str) -> Option<crate::containers::Target> {
    stopped(data)
        .remove(name)
        .map(|stopped| crate::containers::Target {
            id: String::new(),
            name: name.to_string(),
            images: stopped.images,
            labels: stopped.labels,
        })
}

/// Adds the stopped quadlets that have no container to the list; forgets
/// those that have one again (started some other way). `pods` knows which pod
/// each was in, which is remembered for after a restart of Ghostship.
pub fn add_stopped(
    containers: &mut Vec<ghostship_proto::Container>,
    data: &std::path::Path,
    pods: &crate::pods::PodNames,
) {
    let _one = stopped_lock();
    let all = stopped(data);
    if all.is_empty() {
        return;
    }
    let mut kept = all.clone();
    for (name, stopped) in &all {
        if containers.iter().any(|container| &container.name == name) {
            kept.remove(name);
            continue;
        }
        let pod = pods.of(name).or(stopped.pod.as_ref()).cloned();
        if let Some(kept) = kept.get_mut(name) {
            kept.pod.clone_from(&pod);
        }
        containers.push(ghostship_proto::Container {
            oom_killed: false,
            pod,
            protected: false,
            labels: Vec::new(),
            name: name.clone(),
            image: stopped.images.first().cloned().unwrap_or_default(),
            state: "exited".to_string(),
            status: format!("Stopped ({})", stopped.unit),
            health: None,
            ports: Vec::new(),
        });
    }
    if kept != all {
        save_stopped(data, &kept);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_one_shot_service_that_ran_and_finished_has_settled() {
        assert_eq!(new_run_settled("active"), Some(true));
        assert_eq!(new_run_settled("inactive"), Some(true));
        assert_eq!(new_run_settled("failed"), Some(false));
        assert_eq!(new_run_settled("activating"), None);
        assert_eq!(new_run_settled("deactivating"), None);
    }

    fn command(argv: &[&str]) -> ExecCommand {
        (
            argv[0].to_string(),
            argv.iter().map(|s| s.to_string()).collect(),
            false,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
        )
    }

    #[test]
    fn the_name_a_command_takes_over_is_quadlets_own() {
        let named =
            |line: &str| replaced_name(&line.split(' ').map(str::to_string).collect::<Vec<_>>());
        let container = |name: &str| Some((false, name.to_string()));
        assert_eq!(
            named(
                "/usr/bin/podman run --name systemd-web --cidfile=/run/web.cid --replace --rm -d x"
            ),
            container("systemd-web")
        );
        assert_eq!(
            named("/usr/bin/podman --log-level=info run --replace --name=db img server --name x"),
            container("db")
        );
        assert_eq!(
            named("/usr/bin/podman pod create --infra-name media-infra --replace --name media"),
            Some((true, "media".to_string()))
        );
        assert_eq!(
            named("/usr/bin/podman pod create --replace --name systemd-media -n web"),
            Some((true, "web".to_string()))
        );
        assert_eq!(
            named("/usr/bin/podman pod create --replace --name a --name=b -nc"),
            Some((true, "c".to_string()))
        );
        // Nothing is taken over without --replace, and only Podman's words count.
        assert_eq!(named("/usr/bin/podman run --name web img"), None);
        assert_eq!(
            named("/usr/bin/podman rm -f -i --cidfile=/run/web.cid"),
            None
        );
        assert_eq!(
            named("/usr/bin/podman pod start --pod-id-file=/run/x"),
            None
        );
        assert_eq!(named("/usr/bin/docker run --replace --name web img"), None);
    }

    #[test]
    fn stopped_quadlets_are_listed_until_they_have_a_container_again() {
        let data = std::env::temp_dir().join(format!("ghostship-stopped-{}", std::process::id()));
        std::fs::create_dir_all(&data).unwrap();
        let target = crate::containers::Target {
            id: "abc".into(),
            name: "gs-quad".into(),
            images: vec!["app:latest".into()],
            labels: std::collections::HashMap::from([(
                "PODMAN_SYSTEMD_UNIT".to_string(),
                "gs-quad.service".to_string(),
            )]),
        };
        remember_stopped(&data, &target, "gs-quad.service");
        let pods = crate::pods::PodNames::default();
        let mut list = Vec::new();
        add_stopped(&mut list, &data, &pods);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].state, "exited");
        assert_eq!(list[0].pod, None);
        // Its pod is remembered once Podman said it, also by a Ghostship that
        // started since.
        let mut said = crate::pods::PodNames::default();
        said.learn(
            &crate::libpod::parse_containers(
                br#"[{"Id": "abc", "Names": ["gs-quad"], "PodName": "blog"}]"#,
            )
            .unwrap(),
        );
        for pods in [&said, &pods] {
            let mut list = Vec::new();
            add_stopped(&mut list, &data, pods);
            assert_eq!(list[0].pod.as_deref(), Some("blog"));
        }
        let found = stopped_target(&data, "gs-quad").unwrap();
        assert_eq!(found.id, "", "no container id: it has none");
        assert_eq!(
            found.labels.get("PODMAN_SYSTEMD_UNIT").map(String::as_str),
            Some("gs-quad.service")
        );
        // Started some other way: it has a container again, and is forgotten.
        let mut list = vec![ghostship_proto::Container {
            oom_killed: false,
            pod: None,
            protected: false,
            labels: Vec::new(),
            name: "gs-quad".into(),
            image: "app".into(),
            state: "running".into(),
            status: "Up".into(),
            health: None,
            ports: vec![],
        }];
        add_stopped(&mut list, &data, &pods);
        assert_eq!(list.len(), 1);
        assert!(stopped_target(&data, "gs-quad").is_none());
        std::fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn only_a_quadlets_own_unit_counts() {
        assert!(unit_name_ok("sonarr.service"));
        assert!(unit_name_ok("app@1.service"));
        assert!(!unit_name_ok("sonarr.socket"));
        assert!(!unit_name_ok(".service"));
        assert!(!unit_name_ok("a b.service"));
        assert!(from_quadlet("/etc/containers/systemd/sonarr.container"));
        assert!(from_quadlet(
            "/home/someone/.config/containers/systemd/sonarr.container"
        ));
        assert!(!from_quadlet("/usr/lib/systemd/system/sshd.service"));
        assert!(
            !from_quadlet("/var/lib/x/containers/systemd/a.container"),
            "only quadlet's folders"
        );
        assert!(!from_quadlet(
            "/etc/containers/systemd/../../tmp/a.container"
        ));
        let quadlet = [command(&[
            "/usr/bin/podman",
            "run",
            "--name",
            "systemd-sonarr",
            "--cidfile=/run/sonarr.cid",
            "--replace",
            "--rm",
            "-d",
            "lscr.io/linuxserver/sonarr:4",
        ])];
        assert!(runs_container(&quadlet, "systemd-sonarr"));
        assert!(!runs_container(&quadlet, "sonarr"));
        let equals = [command(&["/usr/bin/podman", "run", "--name=app", "img"])];
        assert!(runs_container(&equals, "app"));
        let disguised = [(
            "/usr/sbin/x".to_string(),
            vec![
                "podman".to_string(),
                "run".to_string(),
                "--name".to_string(),
                "app".to_string(),
            ],
            false,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
        )];
        assert!(
            !runs_container(&disguised, "app"),
            "the program run must be podman, not only argv[0]"
        );
        assert!(pulls_itself(&[command(&[
            "/usr/bin/podman",
            "run",
            "--pull=newer",
            "--name",
            "a",
            "i"
        ])]));
        assert!(pulls_itself(&[command(&[
            "/usr/bin/podman",
            "run",
            "--pull",
            "always",
            "i"
        ])]));
        assert!(!pulls_itself(&quadlet));
        let sshd = [command(&["/usr/sbin/sshd", "-D", "--name", "app"])];
        assert!(!runs_container(&sshd, "app"), "not podman");
    }
}

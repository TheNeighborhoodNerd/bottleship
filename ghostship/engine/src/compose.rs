//! Compose stacks on Docker (containers C3, plan Task 11): `docker compose`
//! run in a short-lived, locked-down helper container, never on the host.
//! The helper has no network of its own (Docker pulls the images), no
//! capabilities, a read-only root, the stack folder read-only at the same
//! path it has on the host (so `./data` in compose.yaml means the host's
//! folder, never a path inside a container), and the engine's socket. It
//! never builds images and never removes volumes.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

use bollard::Docker;
use bollard::models::{
    ContainerCreateBody, ContainerSummary, ContainerSummaryStateEnum, CreateImageInfo, HostConfig,
    ProgressDetail,
};
use bollard::query_parameters::{
    CreateContainerOptionsBuilder, CreateImageOptionsBuilder, ListContainersOptionsBuilder,
    LogsOptionsBuilder, RemoveContainerOptionsBuilder,
};
use futures_util::StreamExt;
use ghostship_proto::progress::Step;

use crate::progress::Tracker;

/// The helper image: the official Docker CLI image, pinned by the digest of
/// its multi-arch index (version 29.10.2-cli, looked up on Docker Hub on
/// 2026-12-13; re-checked on the VMs in plan Task 1). Never `:latest`.
pub const COMPOSE_HELPER: &str = "docker.io/library/docker:29.10.2-cli@sha256:7033d6e9290fd5ef08d3844decb87257ec87670a62865d5be57f8fa10bbb3a08";
/// The longest a compose run may take.
pub const HELPER_SECONDS: u64 = 600;
/// How long the helper image's download may take.
const PULL_SECONDS: u64 = 15 * 60;
/// The helper's limits: processes and memory (docker compose needs far
/// less; a runaway one can't take the machine with it).
pub const HELPER_PIDS: i64 = 256;
pub const HELPER_MEMORY_BYTES: i64 = 512 * 1024 * 1024;
/// Output kept: the last lines, each cut.
pub const MOST_LINES: usize = 40;
pub const MOST_LINE_CHARS: usize = 200;

/// What the helper runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComposeVerb {
    Up,
    Stop,
    Restart,
    /// Stops and removes the project's containers and networks; never its
    /// volumes.
    Down,
}

/// The helper's command line.
pub fn command(dir: &Path, stack: &str, verb: ComposeVerb) -> Vec<String> {
    let dir = dir.to_string_lossy().to_string();
    let file = format!("{}/compose.yaml", dir.trim_end_matches('/'));
    let mut words: Vec<String> = [
        "compose",
        "--project-directory",
        &dir,
        "-f",
        &file,
        "-p",
        stack,
    ]
    .iter()
    .map(|word| (*word).to_string())
    .collect();
    // Stop and Down reach every profile, so that a container of a profile
    // that is off now is stopped and removed too.
    if matches!(verb, ComposeVerb::Stop | ComposeVerb::Down) {
        words.extend(["--profile".to_string(), "*".to_string()]);
    }
    let rest: &[&str] = match verb {
        ComposeVerb::Up => &["up", "-d", "--no-build", "--remove-orphans"],
        ComposeVerb::Stop => &["stop"],
        ComposeVerb::Restart => &["restart"],
        ComposeVerb::Down => &["down"],
    };
    words.extend(rest.iter().map(|word| (*word).to_string()));
    // Up downloads: asked as JSON so each part's bytes are said (#686);
    // [`plain_line`] turns the lines back into compose's usual words.
    if verb == ComposeVerb::Up {
        words.splice(1..1, ["--progress".to_string(), "json".to_string()]);
    }
    words
}

/// A Stop or a Down once more, for the profiles that are on only: with every
/// profile on, a fault in a service that is off fails the whole command.
/// `None` for any other command.
pub fn without_every_profile(config: &ContainerCreateBody) -> Option<ContainerCreateBody> {
    let mut words = config.cmd.clone()?;
    let at = words.iter().position(|word| word == "--profile")?;
    words.drain(at..=at + 1);
    Some(ContainerCreateBody {
        cmd: Some(words),
        ..config.clone()
    })
}

/// One line of compose's JSON output as compose would have printed it, with
/// what it says of a download part, and whether containers are starting. A
/// line that isn't one is kept as it is.
pub fn plain_line(raw: &str) -> (String, Option<CreateImageInfo>, Option<Step>) {
    let Ok(line) = serde_json::from_str::<serde_json::Value>(raw) else {
        return (raw.to_string(), None, None);
    };
    let word = |key: &str| line.get(key).and_then(serde_json::Value::as_str);
    let (Some(id), Some(text)) = (word("id"), word("text")) else {
        // Errors carry `message`; compose's own log lines, `msg`.
        let said = match (word("message"), word("msg"), word("level")) {
            (Some(message), _, _) => message.to_string(),
            (None, Some(msg), Some(level)) => format!("{level}: {msg}"),
            _ => raw.to_string(),
        };
        return (said, None, None);
    };
    let part = ghostship_proto::progress::part_id_ok(id);
    let mut plain = format!(" {id} {text}");
    // A part's details are its running byte count, which the bars show.
    if let Some(details) = word("details").filter(|_| !part) {
        plain.push(' ');
        plain.push_str(details);
    }
    let number = |key: &str| line.get(key).and_then(serde_json::Value::as_i64);
    let info = part.then(|| CreateImageInfo {
        id: Some(id.to_string()),
        status: Some(text.to_string()),
        progress_detail: Some(ProgressDetail {
            current: number("current"),
            total: number("total"),
        }),
        ..CreateImageInfo::default()
    });
    let step = (id.starts_with("Container ") && matches!(text, "Creating" | "Starting"))
        .then_some(Step::Starting);
    (plain, info, step)
}

/// Whether a line is worth keeping: compose tells each change of a part
/// many times over, and once for every service that uses it.
pub fn first_time(raw: &str, plain: &str, seen: &mut HashSet<String>) -> bool {
    !(raw.starts_with('{') && plain.starts_with(' ')) || seen.insert(plain.to_string())
}

/// What one line says, written to `progress`.
fn note(line: &str, progress: &Tracker) -> String {
    let (plain, info, step) = plain_line(line);
    if let Some(info) = info {
        progress.step_from(Step::Checking, Step::Downloading);
        progress.pulled(&info);
    }
    if let Some(step) = step {
        progress.step(step);
    }
    plain
}

/// `uid:gid` from `/proc/self/status` text (the effective ids, the second
/// number on the `Uid:` and `Gid:` lines).
pub fn ids_of(status: &str) -> Option<String> {
    let effective = |name: &str| {
        status
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .and_then(|rest| rest.split_whitespace().nth(1))
            .filter(|id| !id.is_empty() && id.chars().all(|letter| letter.is_ascii_digit()))
            .map(str::to_string)
    };
    Some(format!("{}:{}", effective("Uid:")?, effective("Gid:")?))
}

/// What marks a helper, and how its name begins.
const HELPER_LABEL: &str = "ghostship.compose-helper";
const HELPER_NAME: &str = "ghostship-compose-";

/// A helper left over: one of ours, made before `before` (this start of
/// Ghostship: a later one is being made or read now), that has ended or was
/// never started. A running one may be finishing somebody's deploy.
fn ended_helper(found: &ContainerSummary, before: i64) -> bool {
    found.created.is_some_and(|created| created < before)
        && matches!(
            found.state,
            Some(
                ContainerSummaryStateEnum::CREATED
                    | ContainerSummaryStateEnum::EXITED
                    | ContainerSummaryStateEnum::DEAD
            )
        )
        && found
            .labels
            .as_ref()
            .is_some_and(|labels| labels.contains_key(HELPER_LABEL))
        && found
            .names
            .iter()
            .flatten()
            .any(|name| name.trim_start_matches('/').starts_with(HELPER_NAME))
}

/// Removes the helpers a stop or a restart left behind, once they aren't
/// running (nothing else would: they are protected), saying how each ended.
pub async fn sweep_helpers(docker: &Docker, before: i64) {
    let filters = HashMap::from([("label".to_string(), vec![HELPER_LABEL.to_string()])]);
    let options = ListContainersOptionsBuilder::default()
        .all(true)
        .filters(&filters)
        .build();
    let Ok(found) = docker.list_containers(Some(options)).await else {
        return;
    };
    for helper in found.iter().filter(|found| ended_helper(found, before)) {
        let Some(id) = helper.id.as_deref() else {
            continue;
        };
        // Not forced: one that runs after all stays.
        let options = RemoveContainerOptionsBuilder::new()
            .force(false)
            .v(false)
            .build();
        if docker.remove_container(id, Some(options)).await.is_ok() {
            eprintln!(
                "Removed a compose helper left behind: {} ({}).",
                helper
                    .names
                    .iter()
                    .flatten()
                    .next()
                    .map_or("", |name| name.trim_start_matches('/')),
                helper.status.as_deref().unwrap_or("")
            );
        }
    }
}

/// The helper container's settings. `socket`: the engine's socket on the
/// host; `socket_gid`: its group, so the helper may use it.
pub fn helper_config(
    dir: &Path,
    stack: &str,
    verb: ComposeVerb,
    socket: &Path,
    socket_gid: Option<u32>,
) -> ContainerCreateBody {
    let folder = dir.to_string_lossy().to_string();
    let labels = HashMap::from([
        ("ghostship.protected".to_string(), "true".to_string()),
        (HELPER_LABEL.to_string(), stack.to_string()),
    ]);
    let tmpfs = HashMap::from([("/tmp".to_string(), "rw,noexec,nosuid,size=16m".to_string())]);
    ContainerCreateBody {
        image: Some(COMPOSE_HELPER.to_string()),
        cmd: Some(command(dir, stack, verb)),
        // The CLI's own settings go in the small scratch folder.
        env: Some(vec!["DOCKER_CONFIG=/tmp/docker".to_string()]),
        // As Ghostship itself: the stack's files are Ghostship's and only
        // its own (0640), and the helper has no capability to read past
        // that as root.
        user: ids_of(&std::fs::read_to_string("/proc/self/status").unwrap_or_default()),
        labels: Some(labels),
        host_config: Some(HostConfig {
            network_mode: Some("none".to_string()),
            readonly_rootfs: Some(true),
            cap_drop: Some(vec!["ALL".to_string()]),
            security_opt: Some(vec!["no-new-privileges".to_string()]),
            binds: Some(vec![
                format!("{folder}:{folder}:ro"),
                format!("{}:/var/run/docker.sock", socket.to_string_lossy()),
            ]),
            group_add: socket_gid.map(|gid| vec![gid.to_string()]),
            tmpfs: Some(tmpfs),
            pids_limit: Some(HELPER_PIDS),
            memory: Some(HELPER_MEMORY_BYTES),
            memory_swap: Some(HELPER_MEMORY_BYTES),
            // Removed by Ghostship once its output is read (auto-remove
            // would take the output with it).
            auto_remove: Some(false),
            ..HostConfig::default()
        }),
        ..ContainerCreateBody::default()
    }
}

/// The last [`MOST_LINES`] lines, each at most [`MOST_LINE_CHARS`].
pub fn cut_output(lines: &[String]) -> Vec<String> {
    let start = lines.len().saturating_sub(MOST_LINES);
    lines[start..]
        .iter()
        .map(|line| line.chars().take(MOST_LINE_CHARS).collect())
        .collect()
}

fn said(error: &bollard::errors::Error) -> String {
    format!(
        "Docker said: {}",
        error.to_string().chars().take(200).collect::<String>()
    )
}

/// Runs the helper: the image downloaded if missing, made, started, waited
/// for (at most [`HELPER_SECONDS`]), its output read, then removed. The
/// output's last lines; or why not (with them when there are any).
pub async fn run_helper(
    docker: &Docker,
    stack: &str,
    config: ContainerCreateBody,
    progress: &Tracker,
) -> Result<Vec<String>, (String, Vec<String>)> {
    if docker.inspect_image(COMPOSE_HELPER).await.is_err() {
        let slow = docker
            .clone()
            .with_timeout(Duration::from_secs(PULL_SECONDS));
        let options = CreateImageOptionsBuilder::new()
            .from_image(COMPOSE_HELPER)
            .build();
        let mut pulling = slow.create_image(Some(options), None, None);
        while let Some(step) = pulling.next().await {
            step.map_err(|e| {
                (
                    format!("the compose helper couldn't be downloaded ({})", said(&e)),
                    Vec::new(),
                )
            })?;
        }
    }
    let name = format!(
        "{HELPER_NAME}{stack}-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.as_millis())
    );
    let made = docker
        .create_container(
            Some(CreateContainerOptionsBuilder::new().name(&name).build()),
            config,
        )
        .await
        .map_err(|e| {
            (
                format!("the compose helper couldn't be made ({})", said(&e)),
                Vec::new(),
            )
        })?;
    let id = made.id;
    let outcome = run_made(docker, &id, progress).await;
    let output = read_output(docker, &id, progress).await;
    if outcome.is_ok() {
        progress.pull_done();
    }
    let _ = docker
        .remove_container(
            &id,
            Some(
                RemoveContainerOptionsBuilder::new()
                    .force(true)
                    .v(false)
                    .build(),
            ),
        )
        .await;
    match outcome {
        Ok(()) => Ok(output),
        Err(why) => Err((why, output)),
    }
}

/// Reads the helper's lines while it runs; ends only with it.
async fn follow(docker: &Docker, id: &str, progress: &Tracker) {
    let options = LogsOptionsBuilder::new()
        .stdout(true)
        .stderr(true)
        .follow(true)
        .build();
    let mut stream = docker.logs(id, Some(options));
    let mut held = Vec::new();
    while let Some(Ok(item)) = stream.next().await {
        held.extend_from_slice(&item.into_bytes());
        while let Some(end) = held.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = held.drain(..=end).collect();
            note(String::from_utf8_lossy(&line).trim_end(), progress);
        }
        // A line this long is not one of compose's.
        if held.len() > 16 * 1024 {
            held.clear();
        }
    }
}

async fn run_made(docker: &Docker, id: &str, progress: &Tracker) -> Result<(), String> {
    docker
        .start_container(id, None)
        .await
        .map_err(|e| format!("the compose helper didn't start ({})", said(&e)))?;
    let mut waiting =
        docker.wait_container(id, None::<bollard::query_parameters::WaitContainerOptions>);
    let reading = async {
        follow(docker, id, progress).await;
        std::future::pending::<()>().await;
    };
    let waited = tokio::time::timeout(Duration::from_secs(HELPER_SECONDS), async {
        tokio::select! {
            ended = waiting.next() => ended,
            () = reading => None,
        }
    })
    .await;
    match waited {
        Err(_) => {
            let _ = docker.stop_container(id, None).await;
            Err(format!(
                "docker compose took longer than {} minutes",
                HELPER_SECONDS / 60
            ))
        }
        Ok(None) => Err("the compose helper ended without a word".to_string()),
        Ok(Some(Ok(answer))) if answer.status_code == 0 => Ok(()),
        Ok(Some(Ok(answer))) => Err(format!(
            "docker compose failed (exit {})",
            answer.status_code
        )),
        Ok(Some(Err(bollard::errors::Error::DockerContainerWaitError { code, .. }))) => {
            Err(format!("docker compose failed (exit {code})"))
        }
        Ok(Some(Err(error))) => Err(said(&error)),
    }
}

async fn read_output(docker: &Docker, id: &str, progress: &Tracker) -> Vec<String> {
    // The end of the log: a long download writes many lines, and why it
    // failed is the last of them.
    let options = LogsOptionsBuilder::new()
        .stdout(true)
        .stderr(true)
        .tail("2000")
        .build();
    let mut stream = docker.logs(id, Some(options));
    let mut lines: Vec<String> = Vec::new();
    let mut read = 0usize;
    let mut seen = HashSet::new();
    while let Some(Ok(item)) = stream.next().await {
        let bytes = match item {
            bollard::container::LogOutput::StdErr { message }
            | bollard::container::LogOutput::StdOut { message }
            | bollard::container::LogOutput::Console { message } => message,
            bollard::container::LogOutput::StdIn { .. } => continue,
        };
        read = read.saturating_add(bytes.len());
        if read > 1024 * 1024 {
            break;
        }
        for line in String::from_utf8_lossy(&bytes).lines() {
            let plain = note(line, progress);
            if first_time(line, &plain, &mut seen) {
                lines.push(plain);
            }
        }
        if lines.len() > MOST_LINES * 4 {
            lines.drain(..lines.len() - MOST_LINES);
        }
    }
    cut_output(&lines)
}

#[cfg(test)]
#[path = "compose_tests.rs"]
mod tests;

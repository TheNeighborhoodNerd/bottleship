//! Compose stacks on Docker (containers C3, plan Task 11): `docker compose`
//! run in a short-lived, locked-down helper container, never on the host.
//! The helper has no network of its own (Docker pulls the images), no
//! capabilities, a read-only root, the stack folder read-only at the same
//! path it has on the host (so `./data` in compose.yaml means the host's
//! folder, never a path inside a container), and the engine's socket. It
//! never builds images and never removes volumes.

use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use bollard::Docker;
use bollard::models::{ContainerCreateBody, HostConfig};
use bollard::query_parameters::{
    CreateContainerOptionsBuilder, CreateImageOptionsBuilder, LogsOptionsBuilder,
    RemoveContainerOptionsBuilder,
};
use futures_util::StreamExt;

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
    let rest: &[&str] = match verb {
        ComposeVerb::Up => &["up", "-d", "--no-build", "--remove-orphans"],
        ComposeVerb::Stop => &["stop"],
        ComposeVerb::Restart => &["restart"],
        ComposeVerb::Down => &["down"],
    };
    words.extend(rest.iter().map(|word| (*word).to_string()));
    words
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
        ("ghostship.compose-helper".to_string(), stack.to_string()),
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
        "ghostship-compose-{stack}-{}",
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
    let outcome = run_made(docker, &id).await;
    let output = read_output(docker, &id).await;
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

async fn run_made(docker: &Docker, id: &str) -> Result<(), String> {
    docker
        .start_container(id, None)
        .await
        .map_err(|e| format!("the compose helper didn't start ({})", said(&e)))?;
    let mut waiting =
        docker.wait_container(id, None::<bollard::query_parameters::WaitContainerOptions>);
    let waited = tokio::time::timeout(Duration::from_secs(HELPER_SECONDS), waiting.next()).await;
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

async fn read_output(docker: &Docker, id: &str) -> Vec<String> {
    let options = LogsOptionsBuilder::new().stdout(true).stderr(true).build();
    let mut stream = docker.logs(id, Some(options));
    let mut lines: Vec<String> = Vec::new();
    let mut read = 0usize;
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
            lines.push(line.to_string());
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

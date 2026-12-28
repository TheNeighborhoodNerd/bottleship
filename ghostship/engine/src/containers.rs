//! The containers on this machine, from the Docker or Podman API (only with
//! `containers` allowed). Step 44a only lists them.

use bollard::Docker;
use bollard::query_parameters::ListContainersOptionsBuilder;
use ghostship_proto::Container;
use std::collections::{BTreeMap, BTreeSet};

/// The most containers reported.
const MAX_CONTAINERS: usize = 200;

/// A fresh client for the socket. Every call opens the path again, and the
/// client keeps no connection between requests, so a socket file that was
/// replaced (`podman.socket` restarted) is found again at the next request.
pub fn connect(socket: &str) -> Result<Docker, String> {
    crate::trouble::remember_socket(socket);
    Docker::connect_with_unix(socket, 120, bollard::API_DEFAULT_VERSION).map_err(|error| {
        match crate::trouble::trouble(&error) {
            Some(found) => format!("{} (looked for {socket})", found.words()),
            None => format!("can't use the container socket {socket}: {error}"),
        }
    })
}

/// The health a status line ends with: "(healthy)", "(unhealthy)",
/// "(health: starting)".
pub fn health_in_status(status: &str) -> Option<String> {
    let status = status.trim_end();
    if status.ends_with("(unhealthy)") {
        Some("unhealthy".to_string())
    } else if status.ends_with("(healthy)") {
        Some("healthy".to_string())
    } else if status.ends_with("(health: starting)") {
        Some("starting".to_string())
    } else {
        None
    }
}

pub async fn list(docker: &Docker) -> Result<Vec<Container>, String> {
    let mut containers = list_seen(docker).await?.containers;
    containers.retain(|container| !crate::pods::is_infra(&container.name));
    Ok(containers)
}

/// Whether a list's `image` is only the running image's id, as Docker says
/// it once the tag has been given to another image.
fn only_an_id(image: &str, id: &str) -> bool {
    let bare = |one: &str| one.strip_prefix("sha256:").unwrap_or(one).to_string();
    bare(image).len() >= 12 && bare(id).starts_with(&bare(image))
}

/// Names found for containers listed by id, by container id: a container
/// keeps the name it was made from, so each is asked once.
static NAMES: std::sync::Mutex<BTreeMap<String, String>> = std::sync::Mutex::new(BTreeMap::new());
/// The most inspects one list makes for names, and their time together: the
/// list is read in the loop that answers Bottleship.
const MAX_NAME_LOOKUPS: usize = 20;
const NAME_LIMIT: std::time::Duration = std::time::Duration::from_secs(5);

/// Puts each image's name back where the list gave only its id. Returns the
/// containers that still have none: the name behind the id isn't known.
async fn name_images(
    docker: &Docker,
    found: &mut [bollard::models::ContainerSummary],
) -> BTreeSet<String> {
    let mut unknown = BTreeSet::new();
    let mut names = NAMES.lock().map(|names| names.clone()).unwrap_or_default();
    names.retain(|id, _| found.iter().any(|one| one.id.as_ref() == Some(id)));
    let until = tokio::time::Instant::now() + NAME_LIMIT;
    let mut asked = 0;
    for summary in found.iter_mut().take(MAX_CONTAINERS) {
        let (Some(image), Some(id), Some(container)) =
            (&summary.image, &summary.image_id, &summary.id)
        else {
            continue;
        };
        if !only_an_id(image, id) {
            continue;
        }
        if !names.contains_key(container)
            && asked < MAX_NAME_LOOKUPS
            && tokio::time::Instant::now() < until
        {
            asked += 1;
            // One made from an id has no other name: that is kept too.
            if let Some(details) = details_by(docker, container, until).await
                && let Some(named) = details.config.and_then(|config| config.image)
            {
                names.insert(container.clone(), named);
            }
        }
        if let Some(named) = names.get(container) {
            summary.image = Some(named.clone());
        } else {
            unknown.insert(container.clone());
        }
    }
    if let Ok(mut kept) = NAMES.lock() {
        *kept = names;
    }
    unknown
}

/// The time the details asked about containers get in one round of a list, and
/// one container's share of it: the list is read in the loop that answers
/// Bottleship, and every page waits behind it.
pub(crate) const DETAILS_LIMIT: std::time::Duration = std::time::Duration::from_secs(5);
const DETAILS_EACH: std::time::Duration = std::time::Duration::from_secs(2);
/// How long a container that gave no answer in its share is left alone.
const SILENT_FOR: std::time::Duration = std::time::Duration::from_secs(60);
static SILENT: std::sync::Mutex<BTreeMap<String, tokio::time::Instant>> =
    std::sync::Mutex::new(BTreeMap::new());

/// A container's details, or `None` where they weren't read: the engine
/// refused, there is no time left before `until`, or this container gave no
/// answer lately.
pub(crate) async fn details_by(
    docker: &Docker,
    id: &str,
    until: tokio::time::Instant,
) -> Option<bollard::models::ContainerInspectResponse> {
    let silent = || {
        SILENT
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    };
    let now = tokio::time::Instant::now();
    let lately = silent()
        .get(id)
        .is_some_and(|since| now.duration_since(*since) < SILENT_FOR);
    if lately || now >= until {
        return None;
    }
    let own = now + DETAILS_EACH;
    let asked = docker.inspect_container(
        id,
        None::<bollard::query_parameters::InspectContainerOptions>,
    );
    match tokio::time::timeout_at(own.min(until), asked).await {
        Ok(found) => {
            silent().remove(id);
            found.ok()
        }
        Err(_) => {
            // Only one that had its whole share is left alone: one asked
            // with little time left may well be fine.
            if own <= until {
                let mut silent = silent();
                silent.retain(|_, since| now.duration_since(*since) < SILENT_FOR);
                silent.insert(id.to_owned(), now);
            }
            None
        }
    }
}

/// A container list and what Ghostship remembers from it.
pub struct Listed {
    pub containers: Vec<Container>,
    /// The quadlet containers, with the names they were made from
    /// ([`crate::images::quadlets_in`]).
    pub quadlets: crate::images::Seen,
    /// The protected containers, as (id, name): their volumes are
    /// remembered ([`crate::create::note_protected`]). One whose name isn't
    /// known is in neither list.
    pub protected: Vec<(String, String)>,
    /// The others, as (id, name): one that has a remembered volume under
    /// the name it is remembered for frees it.
    pub others: Vec<(String, String)>,
}

/// [`list`], with what is remembered from it.
pub async fn list_seen(docker: &Docker) -> Result<Listed, String> {
    let options = ListContainersOptionsBuilder::default().all(true).build();
    let mut found = crate::trouble::within(
        "the container list",
        crate::trouble::READ_LIMIT,
        docker.list_containers(Some(options)),
    )
    .await?;
    let unknown = name_images(docker, &mut found).await;
    let quadlets = crate::images::quadlets_in(&found);
    let own = own_id();
    let mut containers: Vec<(Container, String)> = found
        .into_iter()
        .take(MAX_CONTAINERS)
        .map(|summary| {
            let name = summary
                .names
                .and_then(|names| names.into_iter().next())
                .map(|name| name.trim_start_matches('/').to_string())
                .unwrap_or_default();
            let mut ports: Vec<String> = summary
                .ports
                .unwrap_or_default()
                .into_iter()
                .map(|port| {
                    let kind = port
                        .typ
                        .map(|t| t.to_string())
                        .unwrap_or_else(|| "tcp".into());
                    // Podman may leave the address out of a port published on
                    // every address: shown as ":8080->80/tcp", never dropped.
                    match (port.ip.or(Some(String::new())), port.public_port) {
                        (Some(ip), Some(public)) => {
                            format!("{ip}:{public}->{}/{kind}", port.private_port)
                        }
                        _ => format!("{}/{kind}", port.private_port),
                    }
                })
                .collect();
            ports.sort();
            ports.dedup();
            let target = Target {
                id: summary.id.clone().unwrap_or_default(),
                name: name.clone(),
                images: summary.image.iter().cloned().collect(),
                labels: summary.labels.clone().unwrap_or_default(),
            };
            // A name not read yet may be one that protects it.
            let protected = is_protected(&target, &own) || unknown.contains(&target.id);
            let id = target.id.clone();
            let container = Container {
                oom_killed: false,
                pod: None,
                protected,
                labels: ghostship_proto::labels::picked(&target.labels),
                name,
                image: summary.image.unwrap_or_default(),
                state: summary.state.map(|s| s.to_string()).unwrap_or_default(),
                status: summary.status.clone().unwrap_or_default(),
                // Older engines leave the field out and say it in the
                // status ("Up 2 minutes (unhealthy)").
                health: summary
                    .health
                    .and_then(|health| health.status)
                    .map(|status| status.to_string())
                    .filter(|status| !status.is_empty() && status != "none")
                    .or_else(|| health_in_status(summary.status.as_deref().unwrap_or_default())),
                ports,
            };
            (container, id)
        })
        .collect();
    containers.sort_by(|a, b| a.0.name.cmp(&b.0.name));
    // The list doesn't say why a container was killed. A stop that left 137
    // is either a stop on purpose or the kernel running out of memory, and
    // only an inspect tells which: so one is asked for each such container.
    // shortcut: at most MAX_OOM_LOOKUPS a list (the rest read as stopped on
    // purpose); raise it, or keep the answer between lists, if one host has more.
    let mut looked = 0;
    let until = tokio::time::Instant::now() + DETAILS_LIMIT;
    for (container, id) in &mut containers {
        let killed = container.state == "exited"
            && ghostship_proto::conditions::exit_code(&container.status) == Some(137);
        if killed && looked < MAX_OOM_LOOKUPS {
            looked += 1;
            container.oom_killed = was_oom_killed(docker, id, until).await;
        }
    }
    let named = |protected: bool| -> Vec<(String, String)> {
        containers
            .iter()
            .filter(|(container, id)| container.protected == protected && !id.is_empty())
            // One whose name isn't read yet waits for the next list:
            // nothing is remembered or freed for it, or asked about it.
            .filter(|(_, id)| !unknown.contains(id))
            .map(|(container, id)| (id.clone(), container.name.clone()))
            .collect()
    };
    let (protected, others) = (named(true), named(false));
    Ok(Listed {
        containers: containers
            .into_iter()
            .map(|(container, _)| container)
            .collect(),
        quadlets,
        protected,
        others,
    })
}

/// The most inspects one list makes to tell an out-of-memory kill from a stop.
const MAX_OOM_LOOKUPS: usize = 20;

/// Whether the engine says the kernel killed this container for memory
/// (`State.OOMKilled`). A read that fails or is too slow says no: the list is
/// not held up for it ([`details_by`]).
async fn was_oom_killed(docker: &Docker, id: &str, until: tokio::time::Instant) -> bool {
    details_by(docker, id, until)
        .await
        .and_then(|details| details.state)
        .and_then(|state| state.oom_killed)
        .unwrap_or(false)
}

/// What Ghostship needs to know about a container before acting on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub id: String,
    pub name: String,
    /// The image as the container names it, and every name and digest the
    /// image itself goes by (an image used by its id still has its names).
    pub images: Vec<String>,
    pub labels: std::collections::HashMap<String, String>,
}

// The protected images live in the protocol crate (C3), so Bottleship's
// stack preview refuses the same images Ghostship does.
pub use ghostship_proto::protected::{PROTECTED_IMAGES, image_name, is_protected_image};

/// Whether a container is in the protected set: Ghostship's own container,
/// Bottleship, Caddy (by image), or labelled `ghostship.protected` with any
/// value but "false".
pub fn is_protected(target: &Target, own_id: &str) -> bool {
    let own = own_id.len() >= 12 && target.id.starts_with(own_id);
    let protected_image = target.images.iter().any(|image| is_protected_image(image));
    let labelled = target
        .labels
        .get("ghostship.protected")
        .is_some_and(|value| !value.trim().eq_ignore_ascii_case("false"));
    own || protected_image || labelled
}

/// Whether systemd runs the container (a quadlet): its actions go through
/// systemd (`crate::systemd`), never the container API, which would fight
/// it.
pub fn is_quadlet(target: &Target) -> bool {
    ghostship_proto::podman::quadlet_unit(
        target.labels.get("PODMAN_SYSTEMD_UNIT").map(String::as_str),
    )
    .is_some()
}

/// Why `action` may not be done to `target`, or `None` if it may. (A
/// quadlet's unit is checked separately, in `crate::systemd::unit_for`.) Checked by
/// Ghostship itself, whatever Bottleship asked: the machine's allow list,
/// the protected set (Ghostship's own container, Bottleship, Caddy, and
/// anything labelled `ghostship.protected` with any value but "false"),
/// quadlets (run by systemd), and the container's `ghostship.deny` label.
pub fn refusal(
    target: &Target,
    action: ghostship_proto::ContainerAction,
    allowed: &[String],
    own_id: &str,
) -> Option<String> {
    let word = action.word();
    let allow_word = action.allow_word();
    if !allowed.iter().any(|allowed| allowed == allow_word) {
        return Some(format!("this machine doesn't allow \"{allow_word}\""));
    }
    if is_protected(target, own_id) {
        return Some(format!(
            "{} is protected: Bottleship can't {word} it",
            target.name
        ));
    }
    let denied = target.labels.get("ghostship.deny").is_some_and(|words| {
        words.split(',').any(|denied| {
            let denied = denied.trim();
            // Denying "pause" denies resuming too.
            denied.eq_ignore_ascii_case(word) || denied.eq_ignore_ascii_case(allow_word)
        })
    });
    if denied {
        return Some(format!(
            "{}'s label ghostship.deny refuses \"{word}\"",
            target.name
        ));
    }
    None
}

/// Docker's own rule for a container name: a letter or digit first, then
/// letters, digits, `_ . -`.
pub fn name_ok(name: &str) -> bool {
    name.len() <= 128
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c))
}

/// The container by name, as it is now.
pub async fn find(docker: &Docker, name: &str) -> Result<Target, String> {
    if !name_ok(name) {
        return Err("that isn't a container name".to_string());
    }
    let found = docker
        .inspect_container(name, None)
        .await
        .map_err(|_| format!("there is no container called {name}"))?;
    // The engine also answers to an id's first letters: only this very name.
    if found.name.as_deref().map(|n| n.trim_start_matches('/')) != Some(name) {
        return Err(format!("there is no container called {name}"));
    }
    let config = found.config.unwrap_or_default();
    let mut images = vec![config.image.unwrap_or_default()];
    // The names the image itself goes by (it may be used by its id).
    if let Some(image_id) = found.image.as_deref().filter(|id| !id.is_empty())
        && let Ok(inspected) = docker.inspect_image(image_id).await
    {
        images.extend(inspected.repo_tags.unwrap_or_default());
        images.extend(inspected.repo_digests.unwrap_or_default());
    }
    Ok(Target {
        id: found.id.unwrap_or_default(),
        name: found
            .name
            .map(|n| n.trim_start_matches('/').to_string())
            .unwrap_or_else(|| name.to_string()),
        images,
        labels: config.labels.unwrap_or_default(),
    })
}

/// Does it. By the container's id, so the one checked is the one acted on.
pub async fn perform(
    docker: &Docker,
    target: &Target,
    action: ghostship_proto::ContainerAction,
) -> Result<(), String> {
    use ghostship_proto::ContainerAction;
    let done = match action {
        ContainerAction::Start => docker.start_container(&target.id, None).await,
        ContainerAction::Stop => docker.stop_container(&target.id, None).await,
        ContainerAction::Restart => docker.restart_container(&target.id, None).await,
        // SIGKILL, the engine's own default.
        ContainerAction::Kill => docker.kill_container(&target.id, None).await,
        ContainerAction::Pause => docker.pause_container(&target.id).await,
        ContainerAction::Resume => docker.unpause_container(&target.id).await,
        // Updates go through `crate::update`, health checks through
        // [`health_check`] (Podman's own API), beside the loop.
        ContainerAction::Update | ContainerAction::HealthCheck => {
            return Err("that isn't a quick action".to_string());
        }
    };
    done.map_err(|error| match error {
        bollard::errors::Error::RequestTimeoutError => {
            "Docker didn't finish in time: it may still be doing it".to_string()
        }
        other => format!(
            "Docker said: {}",
            other.to_string().chars().take(200).collect::<String>()
        ),
    })
}

/// Runs the container's health check now, through Podman's own API (Docker
/// has no call for it), and says how it came out.
pub async fn health_check(socket: &std::path::Path, target: &Target) -> Result<String, String> {
    let path = format!("containers/{}/healthcheck", target.id);
    let (status, body) = crate::libpod::get_with_status(socket, &path).await?;
    health_words(status, &body, &target.name)
}

/// Podman's answer to a health check, in words: 409 when the container has
/// none defined, `Status` otherwise.
pub fn health_words(status: u16, body: &[u8], name: &str) -> Result<String, String> {
    match status {
        200 => {
            let answer: serde_json::Value =
                serde_json::from_slice(body).map_err(|_| "Podman's answer couldn't be read")?;
            let said = answer["Status"].as_str().unwrap_or("");
            let said: String = said
                .chars()
                .filter(char::is_ascii_alphanumeric)
                .take(20)
                .collect();
            if said.is_empty() {
                Err("Podman's answer couldn't be read".to_string())
            } else {
                Ok(format!("health check of {name}: {said}"))
            }
        }
        409 => Err(format!("{name} has no health check")),
        404 => Err("this engine can't run a health check (Podman only)".to_string()),
        other => Err(format!("the engine said {other} to the health check")),
    }
}

/// This container's own id: from its mounts (Docker's `/containers/<id>/`
/// and Podman's `overlay-containers/<id>/`, whatever host name it was
/// given), else the host name Docker sets to the short id.
pub fn own_id() -> String {
    std::fs::read_to_string("/proc/self/mountinfo")
        .ok()
        .and_then(|mounts| id_in_mounts(&mounts))
        .or_else(|| std::env::var("HOSTNAME").ok())
        .map(|name| name.trim().to_string())
        .unwrap_or_default()
}

/// The 64-character container id from the mount of this container's own
/// `/etc/hostname` (or `/etc/hosts`, `/etc/resolv.conf`): its source path
/// (field 4) holds Docker's `/containers/<id>/` or Podman's
/// `overlay-containers/<id>/`. Other lines are never used: a mounted host
/// folder can show other containers' paths.
fn id_in_mounts(mounts: &str) -> Option<String> {
    for wanted in ["/etc/hostname", "/etc/hosts", "/etc/resolv.conf"] {
        for line in mounts.lines() {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.get(4) != Some(&wanted) {
                continue;
            }
            let source = fields.get(3).copied().unwrap_or("");
            for marker in ["/containers/", "/overlay-containers/"] {
                for (at, _) in source.match_indices(marker) {
                    let rest = source.get(at + marker.len()..).unwrap_or("");
                    let id: String = rest.chars().take_while(char::is_ascii_hexdigit).collect();
                    if id.len() == 64 {
                        return Some(id);
                    }
                }
            }
        }
    }
    None
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use ghostship_proto::ContainerAction::{Restart, Stop};

    /// An engine on a socket that answers each request from `reply`, by its
    /// path: status and body, or nothing ever.
    fn engine(
        reply: impl Fn(&str) -> Option<(u16, String)> + Send + Sync + 'static,
    ) -> (tempfile::TempDir, Docker) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("engine.sock");
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        let reply = std::sync::Arc::new(reply);
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let reply = reply.clone();
                tokio::spawn(async move {
                    let mut request = vec![0; 4096];
                    let read = stream.read(&mut request).await.unwrap_or(0);
                    let request = String::from_utf8_lossy(&request[..read]).into_owned();
                    let path = request.split(' ').nth(1).unwrap_or_default();
                    let Some((status, body)) = reply(path) else {
                        return std::future::pending().await;
                    };
                    let answer = format!(
                        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\n\
                         connection: close\r\ncontent-length: {}\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(answer.as_bytes()).await;
                });
            }
        });
        let docker =
            Docker::connect_with_unix(&socket.to_string_lossy(), 30, bollard::API_DEFAULT_VERSION)
                .unwrap();
        (folder, docker)
    }

    const BY_ID: &str = "sha256:0123456789abcdef";

    fn listed_by_id(id: &str) -> String {
        format!(
            r#"{{"Id":"{id}","Names":["/{id}"],"Image":"{BY_ID}","ImageID":"{BY_ID}","State":"running"}}"#
        )
    }

    fn made_from(image: &str) -> Option<(u16, String)> {
        Some((200, format!(r#"{{"Config":{{"Image":"{image}"}}}}"#)))
    }

    #[tokio::test]
    async fn one_whose_name_is_unknown_counts_as_protected() {
        let (_folder, docker) = engine(|path| {
            if path.contains("/containers/json") {
                let all = ["proxy", "web", "silent"].map(listed_by_id).join(",");
                Some((200, format!("[{all}]")))
            } else if path.contains("/containers/proxy/") {
                made_from("caddy:2")
            } else if path.contains("/containers/web/") {
                made_from("web:1")
            } else {
                // Never answers.
                None
            }
        });
        let listed = list_seen(&docker).await.unwrap();
        let pair = |id: &str| (id.to_string(), id.to_string());
        assert_eq!(listed.protected, [pair("proxy")]);
        assert_eq!(listed.others, [pair("web")]);
        let flags: Vec<_> = listed
            .containers
            .iter()
            .map(|one| (one.name.as_str(), one.protected))
            .collect();
        assert_eq!(flags, [("proxy", true), ("silent", true), ("web", false)]);
        // What is remembered from the list asks nothing about it.
        let data = tempfile::tempdir().unwrap();
        let noted =
            crate::create::note_protected(&docker, data.path(), &listed.protected, &listed.others);
        let limit = std::time::Duration::from_secs(5);
        assert!(tokio::time::timeout(limit, noted).await.is_ok());
    }

    #[tokio::test]
    async fn one_that_never_answers_does_not_hold_up_what_is_remembered() {
        let (_folder, docker) = engine(|path| {
            if path.contains("/containers/quiet-one/") {
                None
            } else {
                Some((200, r#"{"Mounts":[{"Name":"held_data"}]}"#.to_string()))
            }
        });
        let data = tempfile::tempdir().unwrap();
        // The one that never answers comes first.
        let protected = [("quiet-one", "quiet"), ("held-one", "caddy")]
            .map(|(id, name)| (id.to_string(), name.to_string()));
        let started = tokio::time::Instant::now();
        crate::create::note_protected(&docker, data.path(), &protected, &[]).await;
        assert!(started.elapsed() < DETAILS_LIMIT);
        let kept = crate::create::kept_volumes(data.path()).unwrap();
        assert!(kept["held_data"].contains("caddy"));
        // And it is left alone for a while, not waited for at every list.
        let started = tokio::time::Instant::now();
        crate::create::note_protected(&docker, data.path(), &protected, &[]).await;
        assert!(started.elapsed() < DETAILS_EACH);
    }

    #[tokio::test]
    async fn one_that_never_answers_does_not_cost_the_others_their_name() {
        let (_folder, docker) = engine(|path| {
            if path.contains("/containers/json") {
                let all = ["mute-name", "named-after"].map(listed_by_id).join(",");
                Some((200, format!("[{all}]")))
            } else if path.contains("/containers/named-after/") {
                made_from("web:1")
            } else {
                // Never answers, and is asked first.
                None
            }
        });
        for _ in 0..2 {
            let listed = list_seen(&docker).await.unwrap();
            let images: Vec<_> = listed
                .containers
                .iter()
                .map(|one| (one.name.as_str(), one.image.as_str()))
                .collect();
            assert_eq!(images, [("mute-name", BY_ID), ("named-after", "web:1")]);
        }
    }

    #[test]
    fn an_image_listed_by_its_id_is_told_from_a_name() {
        let id = "sha256:0123456789abcdef";
        assert!(only_an_id(id, id));
        assert!(only_an_id("0123456789ab", id));
        assert!(!only_an_id("web:1", id));
    }

    pub(super) fn target(image: &str, labels: &[(&str, &str)]) -> Target {
        Target {
            id: "0123456789abcdef".into(),
            name: "app".into(),
            images: vec![image.into()],
            labels: labels
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        }
    }

    #[test]
    fn only_allowed_unprotected_unrefused_actions_pass() {
        let allowed = vec!["restart".to_string()];
        let sonarr = target("lscr.io/linuxserver/sonarr:latest", &[]);
        assert_eq!(refusal(&sonarr, Restart, &allowed, "ffffffffffff"), None);
        assert!(
            refusal(&sonarr, Stop, &allowed, "ffffffffffff")
                .unwrap()
                .contains("doesn't allow")
        );
        // Its own container, by id.
        assert!(
            refusal(&sonarr, Restart, &allowed, "0123456789ab")
                .unwrap()
                .contains("protected")
        );
        for image in [
            "registry.example/someone/bottleship:0.1.0",
            "ghcr.io/theneighborhoodnerd/bottleship:0.0.2",
            "ghcr.io/theneighborhoodnerd/ghostship:latest",
            "ghostship:44b",
            "caddy:2@sha256:abc",
            "docker.io/library/caddy",
            "lucaslorentz/caddy-docker-proxy:2",
            "caddy-cloudflare:latest",
            "bottleship-bottleship",
            "siab:dev",
        ] {
            assert!(
                refusal(&target(image, &[]), Restart, &allowed, "x")
                    .unwrap()
                    .contains("protected"),
                "{image}"
            );
        }
        // Labelled protected: any value but "false".
        assert!(
            refusal(
                &target("nginx", &[("ghostship.protected", "yes")]),
                Restart,
                &allowed,
                "x"
            )
            .is_some()
        );
        assert_eq!(
            refusal(
                &target("nginx", &[("ghostship.protected", "false")]),
                Restart,
                &allowed,
                "x"
            ),
            None
        );
        assert!(
            refusal(
                &target("nginx", &[("ghostship.deny", "stop, restart")]),
                Restart,
                &allowed,
                "x"
            )
            .unwrap()
            .contains("label")
        );
        assert_eq!(
            refusal(
                &target("nginx", &[("ghostship.deny", "stop")]),
                Restart,
                &allowed,
                "x"
            ),
            None
        );
        assert!(is_quadlet(&target(
            "nginx",
            &[("PODMAN_SYSTEMD_UNIT", "app.service")]
        )));
        assert!(!is_quadlet(&target("nginx", &[])));
        // An image used by its id is judged by its names too.
        let mut by_id = target("sha256:abcdef", &[]);
        by_id.images.push("caddy:2".into());
        assert!(refusal(&by_id, Restart, &allowed, "x").is_some());
        assert_eq!(image_name("registry:5000/team/app:1.2"), "app");
    }

    #[test]
    fn its_own_id_comes_from_its_mounts() {
        let id = "a".repeat(64);
        let mounts = format!(
            "1 2 0:1 /var/lib/docker/containers/{id}/hostname /etc/hostname rw - ext4 /dev/vda1 rw\n"
        );
        assert_eq!(id_in_mounts(&mounts), Some(id.clone()));
        let podman =
            format!("1 2 0:1 /x/overlay-containers/{id}/userdata/hostname /etc/hostname rw\n");
        assert_eq!(id_in_mounts(&podman), Some(id));
        assert_eq!(id_in_mounts("nothing here"), None);
    }
}

/// Why a container's logs may not be read, or `None` if they may: `logs`
/// must be allowed and the container's `ghostship.deny` label mustn't
/// refuse it. The protected containers' logs (Ghostship, Bottleship, Caddy)
/// can hold others' secrets (a proxy's access log holds the web addresses
/// people opened, password-reset links among them), so they are read only
/// with the label `ghostship.allow=logs` on them.
pub fn logs_refusal(target: &Target, allowed: &[String], own_id: &str) -> Option<String> {
    if !allowed.iter().any(|word| word == "logs") {
        return Some("this machine doesn't allow \"logs\"".to_string());
    }
    let label_has = |label: &str| {
        target.labels.get(label).is_some_and(|words| {
            words
                .split(',')
                .any(|word| word.trim().eq_ignore_ascii_case("logs"))
        })
    };
    if label_has("ghostship.deny") {
        return Some(format!(
            "{}'s label ghostship.deny refuses \"logs\"",
            target.name
        ));
    }
    let protected = is_protected(target, own_id);
    if protected && !label_has("ghostship.allow") {
        return Some(format!(
            "{} is protected: its logs can hold others' secrets, so they are read only with the label ghostship.allow=logs on it",
            target.name
        ));
    }
    None
}

/// The most raw bytes read for one request, whatever the log driver does.
const MAX_LOG_READ: usize = 4 * 1024 * 1024;

/// The container's newest log lines (after `since_ns`, at most `lines`), by
/// its id; each cleaned and cut, the whole cut from the oldest to fit one
/// message. Memory is bounded: at most `lines` are kept while reading, and
/// reading stops after [`MAX_LOG_READ`] bytes.
pub async fn logs(
    docker: &Docker,
    target: &Target,
    since_ns: i64,
    lines: u32,
) -> Result<Vec<ghostship_proto::LogLine>, String> {
    use futures_util::StreamExt;
    let lines = lines.clamp(1, ghostship_proto::MAX_LOG_LINES);
    let keep = usize::try_from(lines).unwrap_or(500);
    // Docker counts whole seconds and includes that second: lines already
    // seen are left out below, to the nanosecond.
    let since_seconds = since_ns.max(0) / 1_000_000_000;
    let options = bollard::query_parameters::LogsOptionsBuilder::new()
        .stdout(true)
        .stderr(true)
        .timestamps(true)
        .since(i32::try_from(since_seconds).unwrap_or(i32::MAX))
        .tail(&lines.to_string())
        .build();
    let mut stream = docker.logs(&target.id, Some(options));
    let mut found: std::collections::VecDeque<ghostship_proto::LogLine> =
        std::collections::VecDeque::with_capacity(keep);
    let mut read = 0usize;
    while let Some(item) = stream.next().await {
        let item = item.map_err(|error| {
            format!(
                "Docker said: {}",
                error.to_string().chars().take(200).collect::<String>()
            )
        })?;
        let (error_stream, bytes) = match item {
            bollard::container::LogOutput::StdErr { message } => (true, message),
            bollard::container::LogOutput::StdOut { message }
            | bollard::container::LogOutput::Console { message } => (false, message),
            bollard::container::LogOutput::StdIn { .. } => continue,
        };
        read = read.saturating_add(bytes.len());
        // One frame is one line from Docker: its time is read once, at the
        // start, so text inside the line can't set it.
        let frame = String::from_utf8_lossy(&bytes);
        let (at_ns, text) = split_time(&frame);
        if since_ns > 0 && at_ns <= since_ns {
            continue;
        }
        for (number, piece) in text.lines().enumerate() {
            if found.len() >= keep {
                found.pop_front();
            }
            found.push_back(ghostship_proto::LogLine {
                at_ns: at_ns.saturating_add(i64::try_from(number).unwrap_or(0)),
                error_stream,
                text: clean_line(piece),
            });
        }
        if read >= MAX_LOG_READ {
            break;
        }
    }
    Ok(fit(found.into_iter().collect()))
}

/// Keeps the newest lines that fit one message (the rest of it is room for
/// the envelope).
pub fn fit(mut lines: Vec<ghostship_proto::LogLine>) -> Vec<ghostship_proto::LogLine> {
    let budget = ghostship_proto::MAX_MESSAGE - 4096;
    let mut used = 0;
    let mut keep = 0;
    for line in lines.iter().rev() {
        // JSON can double a line's size at most (escapes), plus the fields.
        let size = line.text.len() * 2 + 64;
        if used + size > budget {
            break;
        }
        used += size;
        keep += 1;
    }
    let drop = lines.len() - keep;
    lines.drain(..drop);
    lines
}

/// Removes colour codes (`ESC [ … letter`) and other control characters,
/// keeps tabs, and cuts the line to [`ghostship_proto::MAX_LOG_LINE`] bytes.
pub fn clean_line(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(ghostship_proto::MAX_LOG_LINE));
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for next in chars.by_ref() {
                    if next.is_ascii_alphabetic() || next == '~' {
                        break;
                    }
                }
            }
            continue;
        }
        if c.is_control() && c != '\t' {
            continue;
        }
        if out.len() + c.len_utf8() > ghostship_proto::MAX_LOG_LINE {
            break;
        }
        out.push(c);
    }
    out
}

/// `2026-11-18T22:01:02.123456789Z text` (or any RFC 3339 offset, as some
/// log drivers write the daemon's local time) → (nanoseconds, text). A line
/// without a time gives 0.
pub fn split_time(raw: &str) -> (i64, &str) {
    let Some((stamp, text)) = raw.split_once(' ') else {
        return (0, raw);
    };
    match stamp.parse::<jiff::Timestamp>() {
        Ok(at) => (i64::try_from(at.as_nanosecond()).unwrap_or(i64::MAX), text),
        Err(_) => (0, raw),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod log_tests {
    use super::*;

    fn line(at_ns: i64) -> ghostship_proto::LogLine {
        ghostship_proto::LogLine {
            at_ns,
            error_stream: false,
            text: "x".repeat(200),
        }
    }

    #[test]
    fn health_from_the_status_line() {
        assert_eq!(
            health_in_status("Up 2 minutes (unhealthy)").as_deref(),
            Some("unhealthy")
        );
        assert_eq!(
            health_in_status("Up 1 second (health: starting)").as_deref(),
            Some("starting")
        );
        assert_eq!(health_in_status("Up 3 hours").as_deref(), None);
    }

    #[test]
    fn lines_are_cleaned_timed_and_fitted() {
        assert_eq!(
            clean_line("\u{1b}[31mERROR\u{1b}[0m disk\u{7} full\t!"),
            "ERROR disk full\t!"
        );
        assert_eq!(
            clean_line(&"é".repeat(5000)).len(),
            ghostship_proto::MAX_LOG_LINE
        );
        assert_eq!(
            split_time("2026-11-18T22:01:02.123456789Z hello there"),
            (1_795_039_262_123_456_789, "hello there")
        );
        // The daemon's local time, with an offset: the same moment.
        assert_eq!(
            split_time("2026-11-18T23:01:02.123456789+01:00 hi").0,
            1_795_039_262_123_456_789
        );
        assert_eq!(split_time("no time here"), (0, "no time here"));
        let kept = fit((0..1000).map(line).collect());
        assert!(kept.len() < 1000 && !kept.is_empty());
        assert_eq!(kept.last().unwrap().at_ns, 999, "the newest are kept");
        let message = ghostship_proto::FromGhostship::LogLines { id: 1, lines: kept };
        assert!(serde_json::to_vec(&message).unwrap().len() < ghostship_proto::MAX_MESSAGE);
    }

    #[test]
    fn logs_need_logs_allowed_and_protected_ones_an_opt_in() {
        let logs = vec!["logs".to_string()];
        let target = |image: &str, labels: &[(&str, &str)]| Target {
            id: "0123456789abcdef".into(),
            name: "app".into(),
            images: vec![image.into()],
            labels: labels
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        };
        assert_eq!(logs_refusal(&target("nginx", &[]), &logs, "x"), None);
        assert!(logs_refusal(&target("nginx", &[]), &[], "x").is_some());
        assert!(
            logs_refusal(&target("nginx", &[("ghostship.deny", "logs")]), &logs, "x")
                .unwrap()
                .contains("label")
        );
        assert!(
            logs_refusal(&target("caddy:2", &[]), &logs, "x")
                .unwrap()
                .contains("ghostship.allow=logs")
        );
        assert_eq!(
            logs_refusal(
                &target("caddy:2", &[("ghostship.allow", "logs")]),
                &logs,
                "x"
            ),
            None
        );
        // Its own container too.
        assert!(logs_refusal(&tests::target("nginx", &[]), &logs, "0123456789ab").is_some());
    }

    #[test]
    fn resume_needs_pause_and_a_pause_deny_covers_it() {
        use ghostship_proto::ContainerAction::{Pause, Resume};
        let plain = tests::target("example.com/app:1", &[]);
        let paused_ok = vec!["pause".to_string()];
        assert!(refusal(&plain, Resume, &paused_ok, "").is_none());
        assert!(refusal(&plain, Resume, &["resume".to_string()], "").is_some());
        let denied = tests::target("example.com/app:1", &[("ghostship.deny", "pause")]);
        assert!(refusal(&denied, Resume, &paused_ok, "").is_some());
        assert!(refusal(&denied, Pause, &paused_ok, "").is_some());
    }

    #[test]
    fn health_check_answers_in_words() {
        let healthy = br#"{"Status":"healthy","FailingStreak":0,"Log":[]}"#;
        assert_eq!(
            health_words(200, healthy, "app").unwrap(),
            "health check of app: healthy"
        );
        assert!(
            health_words(409, b"", "app")
                .unwrap_err()
                .contains("no health check")
        );
        assert!(
            health_words(404, b"", "app")
                .unwrap_err()
                .contains("Podman only")
        );
        // Only plain words of Podman's go back.
        let odd = br#"{"Status":"<b>x</b>"}"#;
        assert_eq!(
            health_words(200, odd, "app").unwrap(),
            "health check of app: bxb"
        );
        assert!(health_words(200, b"{}", "app").is_err());
    }
}

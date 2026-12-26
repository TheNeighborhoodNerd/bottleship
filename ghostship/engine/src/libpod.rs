//! Podman's own API (libpod), read over the same Unix socket as the Docker
//! API (C5 task 1b). `bollard` speaks only Docker's API, which on Podman
//! leaves out pods, the infra container, rootless mode, disk use and
//! Podman-only events; this reads them. Plain HTTP/1 on the local socket,
//! nothing else: no TLS, no other host, small answers, short time limits.
//!
//! Parsing is separate from asking, so tests use made-up answers.
use std::path::Path;
use std::time::Duration;

use ghostship_proto::podman::{
    DiskUse, EngineEvent, EngineInfo, Pod, PodMember, PodmanContainer, PublishedPort,
};
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Bytes;
use hyper_util::rt::TokioIo;
use serde_json::Value;

/// libpod accepts any version from the one asked for; 4.0.0 is the oldest
/// Podman whose answers these readers understand.
pub const API: &str = "/v4.0.0/libpod";
/// Biggest answer read (events of a busy hour stay well under it).
pub const MAX_ANSWER: usize = 8 * 1024 * 1024;
const TIME_LIMIT: Duration = Duration::from_secs(20);

/// The request path for `path` on the libpod API. Whatever is passed, the
/// request still goes only to the local socket.
pub fn address(path: &str) -> String {
    format!("{API}/{}", path.trim_start_matches('/'))
}

/// Asks the engine at `socket` for `path` (see [`address`]) and returns the
/// answer's bytes, or a sentence saying what went wrong.
pub async fn get(socket: &Path, path: &str) -> Result<Vec<u8>, String> {
    fetch(socket, &address(path)).await
}

/// Asks the engine at `socket` for `path` as given (any API version, Docker
/// or Podman), for answers outside Podman's own API.
pub async fn fetch(socket: &Path, path: &str) -> Result<Vec<u8>, String> {
    send(socket, hyper::Method::GET, path).await
}

/// POST to Podman's own API (`path` as for [`get`]), no body.
pub async fn post(socket: &Path, path: &str) -> Result<Vec<u8>, String> {
    send(socket, hyper::Method::POST, &address(path)).await
}

/// DELETE on Podman's own API (`path` as for [`get`]).
pub async fn delete(socket: &Path, path: &str) -> Result<Vec<u8>, String> {
    send(socket, hyper::Method::DELETE, &address(path)).await
}

/// POST to Podman's own API with its own time limit, answering the status
/// and the body whatever the status (a 404 says the call isn't there).
pub async fn post_with_status(
    socket: &Path,
    path: &str,
    limit: std::time::Duration,
) -> Result<(u16, Vec<u8>), String> {
    let (status, body) = exchange(socket, hyper::Method::POST, &address(path), limit, None).await?;
    Ok((status.as_u16(), body))
}

/// GET on Podman's own API, answering the status and the body whatever the
/// status (a call that says "no" with a status, like a health check).
pub async fn get_with_status(socket: &Path, path: &str) -> Result<(u16, Vec<u8>), String> {
    let (status, body) =
        exchange(socket, hyper::Method::GET, &address(path), TIME_LIMIT, None).await?;
    Ok((status.as_u16(), body))
}

/// POST JSON to Podman's own API (`path` as for [`get`]), answering the
/// status and the body whatever the status.
pub async fn post_json(socket: &Path, path: &str, body: &Value) -> Result<(u16, Vec<u8>), String> {
    let (status, body) = exchange(
        socket,
        hyper::Method::POST,
        &address(path),
        TIME_LIMIT,
        Some(body.to_string().into_bytes()),
    )
    .await?;
    Ok((status.as_u16(), body))
}

async fn send(socket: &Path, method: hyper::Method, path: &str) -> Result<Vec<u8>, String> {
    let (status, body) = exchange(socket, method, path, TIME_LIMIT, None).await?;
    if !status.is_success() {
        return Err(format!("the engine said {status} to {path}"));
    }
    Ok(body)
}

async fn exchange(
    socket: &Path,
    method: hyper::Method,
    path: &str,
    limit: std::time::Duration,
    json: Option<Vec<u8>>,
) -> Result<(hyper::StatusCode, Vec<u8>), String> {
    let shown = socket.display();
    let stream = tokio::time::timeout(TIME_LIMIT, tokio::net::UnixStream::connect(socket))
        .await
        .map_err(|_| format!("the container socket {shown} did not answer in time"))?
        .map_err(|error| format!("can't use the container socket {shown}: {error}"))?;
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .map_err(|error| format!("the container socket {shown} did not speak HTTP: {error}"))?;
    tokio::spawn(async move {
        let _ = connection.await;
    });
    let mut request = hyper::Request::builder()
        .method(method)
        .uri(path)
        .header(hyper::header::HOST, "podman");
    if json.is_some() {
        request = request.header(hyper::header::CONTENT_TYPE, "application/json");
    }
    let request = request
        .body(Full::new(Bytes::from(json.unwrap_or_default())))
        .map_err(|error| format!("bad request for {path}: {error}"))?;
    let answer = tokio::time::timeout(limit, sender.send_request(request))
        .await
        .map_err(|_| format!("the engine did not answer {path} in time"))?
        .map_err(|error| format!("the engine did not answer {path}: {error}"))?;
    let status = answer.status();
    let body = tokio::time::timeout(
        TIME_LIMIT,
        Limited::new(answer.into_body(), MAX_ANSWER).collect(),
    )
    .await
    .map_err(|_| format!("the engine's answer to {path} took too long"))?
    .map_err(|error| format!("the engine's answer to {path} was too big or broken: {error}"))?
    .to_bytes();
    Ok((status, body.to_vec()))
}

fn json(bytes: &[u8], what: &str) -> Result<Value, String> {
    serde_json::from_slice(bytes)
        .map_err(|error| format!("Podman's {what} could not be read: {error}"))
}

fn text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn some_text(value: &Value, key: &str) -> Option<String> {
    Some(text(value, key)).filter(|found| !found.is_empty())
}

fn number(value: &Value, key: &str) -> u64 {
    value.get(key).and_then(Value::as_u64).unwrap_or(0)
}

fn list<'a>(value: &'a Value, what: &str) -> Result<&'a Vec<Value>, String> {
    value
        .as_array()
        .ok_or_else(|| format!("Podman's {what} was not a list"))
}

fn ports(value: &Value) -> Vec<PublishedPort> {
    let Some(found) = value.get("Ports").and_then(Value::as_array) else {
        return Vec::new();
    };
    found
        .iter()
        .filter_map(|port| {
            Some(PublishedPort {
                host_ip: text(port, "host_ip"),
                host_port: u16::try_from(number(port, "host_port")).ok()?,
                container_port: u16::try_from(number(port, "container_port")).ok()?,
                protocol: text(port, "protocol"),
            })
        })
        .collect()
}

/// `GET /containers/json?all=true`. A pod member's published ports belong to
/// its pod, so they are left off the member (Portainer shows them on each).
pub fn parse_containers(bytes: &[u8]) -> Result<Vec<PodmanContainer>, String> {
    let value = json(bytes, "container list")?;
    Ok(list(&value, "container list")?
        .iter()
        .map(|container| {
            let pod = some_text(container, "PodName");
            let is_infra = container
                .get("IsInfra")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let name = container
                .get("Names")
                .and_then(Value::as_array)
                .and_then(|names| names.first())
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim_start_matches('/')
                .to_owned();
            PodmanContainer {
                id: text(container, "Id"),
                name,
                state: text(container, "State"),
                ports: if pod.is_some() && !is_infra {
                    Vec::new()
                } else {
                    ports(container)
                },
                pod,
                is_infra,
                cid_file: some_text(container, "CIDFile"),
                exit_code: container
                    .get("ExitCode")
                    .and_then(Value::as_i64)
                    .and_then(|code| i32::try_from(code).ok())
                    .unwrap_or(0),
                restarts: u32::try_from(number(container, "Restarts")).unwrap_or(u32::MAX),
            }
        })
        .collect())
}

/// What each container's own health check says (starting, healthy or
/// unhealthy), by name, from `GET /containers/json`. Podman's Docker API
/// leaves it out of its list.
pub fn parse_health(bytes: &[u8]) -> Result<Vec<(String, String)>, String> {
    let value = json(bytes, "container list")?;
    Ok(list(&value, "container list")?
        .iter()
        .filter_map(|container| {
            let health = some_text(container, "Status")
                .filter(|said| matches!(said.as_str(), "starting" | "healthy" | "unhealthy"))?;
            let name = container.get("Names")?.as_array()?.first()?.as_str()?;
            Some((name.trim_start_matches('/').to_owned(), health))
        })
        .collect())
}

/// The containers a person runs: everything but pods' infra containers.
pub fn apps(containers: &[PodmanContainer]) -> impl Iterator<Item = &PodmanContainer> {
    containers.iter().filter(|container| !container.is_infra)
}

/// `GET /pods/json`, with the ports taken from each pod's infra container in
/// `containers` (from [`parse_containers`]).
pub fn parse_pods(bytes: &[u8], containers: &[PodmanContainer]) -> Result<Vec<Pod>, String> {
    let value = json(bytes, "pod list")?;
    Ok(list(&value, "pod list")?
        .iter()
        .map(|pod| {
            let infra_id = some_text(pod, "InfraId");
            let members = pod
                .get("Containers")
                .and_then(Value::as_array)
                .map(|found| {
                    found
                        .iter()
                        .filter(|member| Some(text(member, "Id")) != infra_id)
                        .map(|member| PodMember {
                            id: text(member, "Id"),
                            name: text(member, "Names"),
                            state: text(member, "Status"),
                        })
                        .collect()
                })
                .unwrap_or_default();
            let ports = containers
                .iter()
                .find(|container| Some(&container.id) == infra_id.as_ref())
                .map(|infra| infra.ports.clone())
                .unwrap_or_default();
            Pod {
                id: text(pod, "Id"),
                name: text(pod, "Name"),
                state: text(pod, "Status"),
                infra_id,
                members,
                networks: pod
                    .get("Networks")
                    .and_then(Value::as_array)
                    .map(|found| {
                        found
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default(),
                ports,
                unit: ghostship_proto::podman::quadlet_unit(
                    pod.pointer("/Labels/PODMAN_SYSTEMD_UNIT")
                        .and_then(Value::as_str),
                )
                .map(str::to_owned),
            }
        })
        .collect())
}

/// `GET /info`.
pub fn parse_info(bytes: &[u8]) -> Result<EngineInfo, String> {
    let value = json(bytes, "engine details")?;
    let host = value
        .get("host")
        .ok_or_else(|| "Podman's engine details had no host part".to_owned())?;
    let distribution = host.get("distribution").unwrap_or(&Value::Null);
    let os = format!(
        "{} {}",
        text(distribution, "distribution"),
        text(distribution, "version")
    );
    Ok(EngineInfo {
        engine: "podman".to_owned(),
        version: value
            .get("version")
            .map(|v| text(v, "Version"))
            .unwrap_or_default(),
        rootless: host
            .pointer("/security/rootless")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        cgroup_version: text(host, "cgroupVersion"),
        storage_driver: value
            .get("store")
            .map(|s| text(s, "graphDriverName"))
            .unwrap_or_default(),
        os: os.trim().to_owned(),
        kernel: text(host, "kernel"),
    })
}

/// `GET /system/df`.
pub fn parse_disk_use(bytes: &[u8]) -> Result<DiskUse, String> {
    let value = json(bytes, "disk use")?;
    let part = |key: &str| {
        value
            .get(key)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let count = |items: &[Value]| u32::try_from(items.len()).unwrap_or(u32::MAX);
    let sum = |items: &[Value], key: &str| items.iter().map(|item| number(item, key)).sum();
    let (images, containers, volumes) = (part("Images"), part("Containers"), part("Volumes"));
    Ok(DiskUse {
        images: count(&images),
        images_bytes: sum(&images, "Size"),
        containers: count(&containers),
        containers_bytes: sum(&containers, "RWSize"),
        volumes: count(&volumes),
        volumes_bytes: sum(&volumes, "Size"),
    })
}

/// `GET /events?stream=false&since=...`: one JSON object per line. Every
/// event is kept as the engine named it, known or not.
pub fn parse_events(bytes: &[u8]) -> Result<Vec<EngineEvent>, String> {
    bytes
        .split(|byte| *byte == b'\n')
        .filter(|line| line.iter().any(|byte| !byte.is_ascii_whitespace()))
        .map(|line| {
            let event = json(line, "event")?;
            let attributes = event.pointer("/Actor/Attributes").unwrap_or(&Value::Null);
            Ok(EngineEvent {
                at: event.get("time").and_then(Value::as_i64).unwrap_or(0),
                kind: text(&event, "Type"),
                action: text(&event, "Action"),
                name: some_text(attributes, "name"),
                pod_id: some_text(attributes, "podId"),
            })
        })
        .collect()
}

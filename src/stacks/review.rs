//! The review before a stack is written (pure): a line diff, the powers a
//! file gives its containers, and the SELinux label fix. Shown, never
//! refused: Ghostship's own checks decide what may be written.

use ghostship_proto::stacks::check::stack_name_ok;
use ghostship_proto::stacks::files::{
    compose_binds, file_kind, is_system_folder, quadlet_binds, quadlet_values, stem,
};
use ghostship_proto::stacks::reach::{Reach, holds_engine_data, reaches};
use ghostship_proto::stacks::{StackFile, StackKind, StackPlace};
use yaml_rust2::{Yaml, YamlLoader};

use super::store::{kind_of, role_of};

// ------------------------------------------------------------ diff

/// One line of a diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    Same(String),
    Added(String),
    Removed(String),
    /// A run of unchanged lines left out, and how many.
    Folded(usize),
}

/// Unchanged runs longer than this are folded.
const FOLD_OVER: usize = 6;
/// Unchanged lines kept on each side of a change.
const KEEP: usize = 3;
/// Past this many lines a side, the diff is the old text removed and the
/// new added (files are at most 32 KiB, so this is rare).
const MOST_LINES: usize = 2_000;

/// A line diff of `old` and `new` (longest common subsequence), unchanged
/// runs of more than six lines folded to three each side.
pub fn diff(old: &str, new: &str) -> Vec<Line> {
    let old: Vec<&str> = old.lines().collect();
    let new: Vec<&str> = new.lines().collect();
    let raw = if old.len() > MOST_LINES || new.len() > MOST_LINES {
        old.iter()
            .map(|line| Line::Removed((*line).to_string()))
            .chain(new.iter().map(|line| Line::Added((*line).to_string())))
            .collect()
    } else {
        lcs_diff(&old, &new)
    };
    fold(raw)
}

fn lcs_diff(old: &[&str], new: &[&str]) -> Vec<Line> {
    let (rows, cols) = (old.len(), new.len());
    // lengths[i][j]: the longest common run of old[i..] and new[j..].
    let mut lengths = vec![vec![0u32; cols + 1]; rows + 1];
    for i in (0..rows).rev() {
        for j in (0..cols).rev() {
            lengths[i][j] = if old[i] == new[j] {
                lengths[i + 1][j + 1] + 1
            } else {
                lengths[i + 1][j].max(lengths[i][j + 1])
            };
        }
    }
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < rows && j < cols {
        if old[i] == new[j] {
            out.push(Line::Same(old[i].to_string()));
            i += 1;
            j += 1;
        } else if lengths[i + 1][j] >= lengths[i][j + 1] {
            out.push(Line::Removed(old[i].to_string()));
            i += 1;
        } else {
            out.push(Line::Added(new[j].to_string()));
            j += 1;
        }
    }
    out.extend(
        old[i..]
            .iter()
            .map(|line| Line::Removed((*line).to_string())),
    );
    out.extend(new[j..].iter().map(|line| Line::Added((*line).to_string())));
    out
}

fn fold(lines: Vec<Line>) -> Vec<Line> {
    let mut out = Vec::new();
    let mut run: Vec<Line> = Vec::new();
    let mut at_start = true;
    let flush = |run: &mut Vec<Line>, out: &mut Vec<Line>, at_start: bool, at_end: bool| {
        let head = if at_start { 0 } else { KEEP };
        let tail = if at_end { 0 } else { KEEP };
        if run.len() > FOLD_OVER && run.len() > head + tail {
            let folded = run.len() - head - tail;
            let kept_tail = run.split_off(run.len() - tail);
            run.truncate(head);
            out.append(run);
            out.push(Line::Folded(folded));
            out.extend(kept_tail);
        } else {
            out.append(run);
        }
    };
    for line in lines {
        if matches!(line, Line::Same(_)) {
            run.push(line);
        } else {
            flush(&mut run, &mut out, at_start, false);
            at_start = false;
            out.push(line);
        }
    }
    if !at_start {
        flush(&mut run, &mut out, false, true);
    } else {
        // Nothing changed: shown whole, never folded away.
        out.append(&mut run);
    }
    out
}

// ------------------------------------------------------------ powers

/// Something a file lets its containers do on the machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Power {
    Privileged,
    HostNetwork,
    HostPid,
    HostIpc,
    Socket,
    SystemFolder(String),
    Devices(Vec<String>),
    Caps(Vec<String>),
}

fn is_socket(source: &str) -> bool {
    source.ends_with("docker.sock") || source.ends_with("podman.sock") || is_socket_folder(source)
}

/// The folders Podman keeps its socket in (`/run/podman`, a user's
/// `/run/user/<id>/podman`, or `%t/podman` in a quadlet): giving a container
/// the folder gives it the socket, and so does a folder it is in. Ghostship's
/// own file mounts the folder.
fn is_socket_folder(source: &str) -> bool {
    let source = source.trim_end_matches('/');
    matches!(
        source,
        "/run/podman" | "/var/run/podman" | "%t/podman" | "%t" | "/var/run" | "/run/user"
    ) || source
        .strip_prefix("/run/user/")
        .map(|rest| rest.split_once('/').unwrap_or((rest, "podman")))
        .is_some_and(|(id, folder)| {
            !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) && folder == "podman"
        })
}

fn is_system(source: &str) -> bool {
    let trimmed = source.trim_end_matches('/');
    is_system_folder(source)
        || ["/dev", "/proc", "/sys"]
            .iter()
            .any(|top| trimmed == *top || trimmed.starts_with(&format!("{top}/")))
}

fn push_unique(out: &mut Vec<Power>, power: Power) {
    if !out.contains(&power) {
        out.push(power);
    }
}

fn mounts(out: &mut Vec<Power>, sources: impl Iterator<Item = String>) {
    for source in sources {
        if is_socket(&source) {
            push_unique(out, Power::Socket);
        } else if is_system(&source) {
            push_unique(out, Power::SystemFolder(source));
        }
    }
}

fn quadlet_section(kind: &str) -> &'static str {
    match kind {
        "pod" => "Pod",
        "kube" => "Kube",
        "network" => "Network",
        "volume" => "Volume",
        "image" => "Image",
        _ => "Container",
    }
}

/// The folders the files mount that hold the whole machine or an engine's
/// volumes, each with its file: Ghostship's own data may be in them.
pub fn over_engine_data(
    kind: StackKind,
    stack: &str,
    files: &[StackFile],
) -> Vec<(String, String)> {
    reaches(kind, stack, files)
        .into_iter()
        .filter_map(|(file, reach)| match reach {
            Reach::Path(folder) if holds_engine_data(&folder) => Some((file, folder)),
            _ => None,
        })
        .collect()
}

/// The powers one file gives its containers.
pub fn powers(file: &StackFile) -> Vec<Power> {
    let Some(kind) = file_kind(&file.name) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if matches!(kind, "compose" | "yaml") {
        compose_powers(&file.text, &mut out);
        return out;
    }
    if !matches!(kind, "container" | "pod") {
        return out;
    }
    let section = quadlet_section(kind);
    let values = |key: &str| quadlet_values(&file.text, section, key);
    for args in values("PodmanArgs") {
        for arg in args.split_whitespace() {
            match arg {
                "--privileged" | "--privileged=true" => push_unique(&mut out, Power::Privileged),
                "--network=host" | "--net=host" => push_unique(&mut out, Power::HostNetwork),
                "--pid=host" => push_unique(&mut out, Power::HostPid),
                "--ipc=host" => push_unique(&mut out, Power::HostIpc),
                _ => {}
            }
        }
    }
    if values("Network").iter().any(|value| value == "host") {
        push_unique(&mut out, Power::HostNetwork);
    }
    mounts(
        &mut out,
        quadlet_binds(kind, &file.text)
            .into_iter()
            .map(|bind| bind.source),
    );
    let devices: Vec<String> = values("AddDevice");
    if !devices.is_empty() {
        out.push(Power::Devices(devices));
    }
    let caps: Vec<String> = values("AddCapability")
        .iter()
        .flat_map(|value| {
            value
                .split_whitespace()
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .collect();
    if !caps.is_empty() {
        out.push(Power::Caps(caps));
    }
    out
}

fn strings(value: &Yaml) -> Vec<String> {
    value
        .as_vec()
        .map(|list| {
            list.iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn compose_powers(text: &str, out: &mut Vec<Power>) {
    let Ok(documents) = YamlLoader::load_from_str(text) else {
        return;
    };
    let Some(services) = documents
        .first()
        .and_then(|document| document["services"].as_hash())
    else {
        return;
    };
    let mut devices = Vec::new();
    let mut caps = Vec::new();
    for service in services.values() {
        if service["privileged"].as_bool() == Some(true) {
            push_unique(out, Power::Privileged);
        }
        if service["network_mode"].as_str() == Some("host") {
            push_unique(out, Power::HostNetwork);
        }
        if service["pid"].as_str() == Some("host") {
            push_unique(out, Power::HostPid);
        }
        if service["ipc"].as_str() == Some("host") {
            push_unique(out, Power::HostIpc);
        }
        devices.extend(strings(&service["devices"]));
        caps.extend(strings(&service["cap_add"]));
    }
    mounts(out, compose_binds(text).into_iter().map(|bind| bind.source));
    if !devices.is_empty() {
        out.push(Power::Devices(devices));
    }
    if !caps.is_empty() {
        out.push(Power::Caps(caps));
    }
}

// ------------------------------------------------------------ SELinux

fn with_label(mount: &str, source: &str, label: char) -> Option<String> {
    let mut parts = mount.splitn(3, ':');
    if parts.next()? != source {
        return None;
    }
    let target = parts.next()?;
    match parts.next() {
        None => Some(format!("{source}:{target}:{label}")),
        Some(options) => {
            let words: Vec<&str> = options.split(',').map(str::trim).collect();
            if label == 'z' && words.contains(&"Z") {
                // Shared now: a private label would take the folder back
                // from the other container each time this one starts.
                let switched: Vec<&str> = words
                    .iter()
                    .map(|word| if *word == "Z" { "z" } else { *word })
                    .collect();
                Some(format!("{source}:{target}:{}", switched.join(",")))
            } else if words.iter().any(|word| matches!(*word, "z" | "Z")) {
                None
            } else {
                Some(format!("{source}:{target}:{options},{label}"))
            }
        }
    }
}

/// The mounts of a stack's files labelled private (`:Z`) whose folder
/// another container mounts too: `(file, folder, other container)`. Each
/// start of this one relabels the folder for it alone and shuts the other
/// out (found on Fedora 45, 2026-12-13).
pub fn private_but_shared(
    files: &[StackFile],
    mounts: &[(String, String)],
) -> Vec<(String, String, String)> {
    let mut found = Vec::new();
    for file in files {
        for line in file.text.lines() {
            let trimmed = line.trim();
            let mount = match trimmed.strip_prefix("Volume=") {
                Some(mount) => mount,
                None => match trimmed.strip_prefix("- ") {
                    Some(item) => item.trim_matches(|letter| letter == '"' || letter == '\''),
                    None => continue,
                },
            };
            let mut parts = mount.splitn(3, ':');
            let (Some(source), Some(_), Some(options)) = (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            if !source.starts_with('/') || !options.split(',').any(|word| word.trim() == "Z") {
                continue;
            }
            if let Some(other) = shared_elsewhere(source, files, mounts) {
                let entry = (file.name.clone(), source.to_string(), other);
                if !found.contains(&entry) {
                    found.push(entry);
                }
            }
        }
    }
    found
}

/// Adds `:Z` (or `:z` when `shared`, which also turns a `:Z` into `:z`) to
/// every unlabelled mount of `source`:
/// quadlet `Volume=` lines and compose short-form volume lines. `None` when
/// nothing needed it.
pub fn add_selinux_label(text: &str, source: &str, shared: bool) -> Option<String> {
    let label = if shared { 'z' } else { 'Z' };
    let mut changed = false;
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim_start();
        let indent = &line[..line.len() - trimmed.len()];
        let new = if let Some(mount) = trimmed.strip_prefix("Volume=") {
            with_label(mount.trim_end(), source, label)
                .map(|mount| format!("{indent}Volume={mount}"))
        } else if let Some(item) = trimmed.strip_prefix("- ") {
            let item = item.trim_end();
            let (quote, bare) = match item.chars().next() {
                Some(quote @ ('"' | '\'')) if item.len() > 1 && item.ends_with(quote) => {
                    (Some(quote), &item[1..item.len() - 1])
                }
                _ => (None, item),
            };
            with_label(bare, source, label).map(|mount| match quote {
                Some(quote) => format!("{indent}- {quote}{mount}{quote}"),
                None => format!("{indent}- {mount}"),
            })
        } else {
            None
        };
        match new {
            Some(new) => {
                changed = true;
                out.push(new);
            }
            None => out.push(line.to_string()),
        }
    }
    if !changed {
        return None;
    }
    let mut joined = out.join("\n");
    if text.ends_with('\n') {
        joined.push('\n');
    }
    Some(joined)
}

/// The container names a stack's files make: quadlet `ContainerName=` or
/// `systemd-<stem>`, compose `container_name` or the service's name.
fn names_in(files: &[StackFile]) -> Vec<String> {
    let mut out = Vec::new();
    for file in files {
        match file_kind(&file.name) {
            Some("container") => {
                let named = quadlet_values(&file.text, "Container", "ContainerName");
                if named.is_empty() {
                    out.push(format!("systemd-{}", stem(&file.name)));
                } else {
                    out.extend(named);
                }
            }
            Some("compose" | "yaml") => {
                let Ok(documents) = YamlLoader::load_from_str(&file.text) else {
                    continue;
                };
                if let Some(services) = documents
                    .first()
                    .and_then(|document| document["services"].as_hash())
                {
                    for (name, service) in services {
                        if let Some(named) = service["container_name"].as_str() {
                            out.push(named.to_string());
                        } else if let Some(name) = name.as_str() {
                            out.push(name.to_string());
                        }
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Another container on the machine, outside this stack, that mounts
/// `source` too (so the label must be the shared `z`): its name.
pub fn shared_elsewhere(
    source: &str,
    this_stack: &[StackFile],
    mounts: &[(String, String)],
) -> Option<String> {
    let ours = names_in(this_stack);
    let wanted = source.trim_end_matches('/');
    mounts
        .iter()
        .find(|(container, host)| {
            host.trim_end_matches('/') == wanted
                && !ours.iter().any(|name| name == container)
                && !ours.iter().any(|name| {
                    container.ends_with(&format!("-{name}-1"))
                        || container.ends_with(&format!("_{name}_1"))
                })
        })
        .map(|(container, _)| container.clone())
}

// ------------------------------------------------------------ the address

/// A stack's place from a page's address, every part checked: the machine
/// id, the kind and folder role words, the folder number and the name.
pub fn place_from_query<'a>(get: impl Fn(&str) -> Option<&'a str>) -> Option<(String, StackPlace)> {
    place(&get).filter(|(_, place)| place.folder <= 3)
}

/// The folder number Ghostship gives a compose project it found only by its
/// containers: no file of it is in a folder the host names.
pub const CONTAINERS_ONLY: u8 = u8::MAX;

/// [`place_from_query`] for the stack's own page, which also shows (and only
/// shows) a project known by its containers alone. Nothing that changes or
/// reads files takes one.
pub fn place_to_show<'a>(get: impl Fn(&str) -> Option<&'a str>) -> Option<(String, StackPlace)> {
    place(&get).filter(|(_, place)| {
        place.folder <= 3
            || (place.folder == CONTAINERS_ONLY
                && place.kind == ghostship_proto::stacks::StackKind::Compose)
    })
}

fn place<'a>(get: &impl Fn(&str) -> Option<&'a str>) -> Option<(String, StackPlace)> {
    let machine = get("machine")?.trim();
    if machine.is_empty() || machine.len() > 64 {
        return None;
    }
    let kind = kind_of(get("kind")?)?;
    let role = role_of(get("role")?)?;
    let folder: u8 = get("folder")?.parse().ok()?;
    let name = get("name")?;
    if name != ghostship_proto::stacks::LOOSE_FILES && !stack_name_ok(name) {
        return None;
    }
    Some((
        machine.to_string(),
        StackPlace {
            kind,
            role,
            folder,
            name: name.to_string(),
        },
    ))
}

#[cfg(test)]
#[path = "review_tests.rs"]
mod tests;

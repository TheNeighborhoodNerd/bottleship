//! The Add container form (C5 Task 4): its fields, reading them back into
//! a spec, and filling them from a container's details for Duplicate and
//! Edit. A hidden value is never on the page: its line is the name alone,
//! and Ghostship copies the value from the container it came from.

use ghostship_proto::RESTART_POLICIES;
use std::collections::{HashMap, HashSet};

use ghostship_proto::create::{
    ContainerSpec, MAX_ITEMS, Removed, parse_binds, parse_cpus, parse_env, parse_labels,
    parse_list, parse_memory, parse_ports, split_command,
};
use ghostship_proto::inspect::{ContainerDetails, MAX_VALUE};
use ghostship_proto::podman::PodPort;
use maud::{Markup, html};

use crate::machines::words;
use crate::web::form::FormAnswers;
use crate::web::pages::common::answer;
use crate::web::ui::hidden_field;

/// Says that the form posting this shows each port's address, so that a
/// port without one means every address.
pub fn shows_addresses() -> Markup {
    hidden_field("addresses", "shown")
}

/// Whether what was posted says so.
pub fn from_this_form(answers: &FormAnswers) -> bool {
    answer(answers, "addresses") == "shown"
}

/// The form's text, as typed or as filled from a container.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fields {
    pub name: String,
    pub image: String,
    pub command: String,
    pub entrypoint: String,
    pub ports: String,
    pub binds: String,
    pub env: String,
    pub labels: String,
    pub restart_policy: String,
    pub networks: String,
    pub hostname: String,
    pub memory: String,
    pub cpus: String,
    pub devices: String,
    pub cap_add: String,
    pub privileged: bool,
    pub pod: String,
    pub pull: bool,
    pub start: bool,
    /// A program that isn't shown whole: how it reads, its box left empty.
    pub command_shown: String,
    pub entrypoint_shown: String,
    /// What has to be typed again once something else changes, one a line
    /// ([`ContainerDetails::retype`]).
    pub retype: String,
}

/// What an Edit sends: only what was changed.
#[derive(Debug)]
pub struct Edit {
    /// Its variables, labels, ports and folders are those added or changed.
    pub spec: ContainerSpec,
    pub removed: Removed,
    pub changed: Vec<String>,
}

fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines().map(str::trim).filter(|line| !line.is_empty())
}

/// A line's name, and its value unless it is the name alone.
fn named(line: &str) -> (&str, Option<&str>) {
    match line.split_once('=') {
        Some((name, value)) => (name.trim(), Some(value)),
        None => (line, None),
    }
}

/// The lines of `now` that set something `was` didn't have, and the names
/// that are gone.
fn by_name(now: &str, was: &str) -> Result<(Vec<String>, Vec<String>), &'static str> {
    if as_sent("env", now) == as_sent("env", was) {
        return Ok((Vec::new(), Vec::new()));
    }
    let had: HashMap<&str, Option<&str>> = lines(was).map(named).collect();
    let mut seen = HashSet::new();
    let mut set = Vec::new();
    for line in lines(now) {
        let (name, value) = named(line);
        if !seen.insert(name) {
            return Err(words::FORM_TWICE);
        }
        match value {
            Some(value) if had.get(name) != Some(&Some(value)) => set.push(line.to_string()),
            None if !had.contains_key(name) => return Err(words::FORM_NAME_ALONE),
            _ => {}
        }
    }
    let gone = lines(was)
        .map(|line| named(line).0)
        .filter(|name| !seen.contains(name))
        .map(str::to_string)
        .collect();
    Ok((set, gone))
}

/// A port line as the form writes it: also one with 0, for a port that had
/// no fixed number.
fn port_line(item: &str) -> Option<PodPort> {
    let (pair, protocol) = item.split_once('/').unwrap_or((item, "tcp"));
    let (front, container) = pair.rsplit_once(':')?;
    let (address, host) = front
        .rsplit_once(':')
        .map_or((None, front), |(address, host)| (Some(address), host));
    let address = match address {
        Some(address) => {
            let bare = address.trim_start_matches('[').trim_end_matches(']');
            Some(bare.parse::<std::net::IpAddr>().ok()?.to_string())
        }
        None => None,
    };
    Some(PodPort {
        host_ip: address,
        host_port: host.parse().ok()?,
        container_port: container.parse().ok()?,
        protocol: protocol.to_string(),
    })
}

/// The items of `now` that are new, and those of `was` that are gone. An
/// item left as it was is in neither, however it reads.
fn by_item<T: PartialEq>(
    now: &[&str],
    was: &[&str],
    old: impl Fn(&str) -> Option<T>,
    new: impl Fn(&str) -> Option<T>,
) -> Option<(Vec<T>, Vec<T>)> {
    let mut left: Vec<(&str, Option<T>)> = was.iter().map(|item| (*item, old(item))).collect();
    let mut added = Vec::new();
    for item in now {
        let read = old(item);
        let same = left
            .iter()
            .position(|(text, had)| text == item || (had.is_some() && *had == read));
        match same {
            Some(at) => drop(left.remove(at)),
            None => added.push(new(item)?),
        }
    }
    let gone = left
        .into_iter()
        .map(|(_, had)| had)
        .collect::<Option<_>>()?;
    Some((added, gone))
}

const TEXT_FIELDS: [&str; 15] = [
    "name",
    "image",
    "command",
    "entrypoint",
    "ports",
    "binds",
    "env",
    "labels",
    "restart_policy",
    "networks",
    "hostname",
    "memory",
    "cpus",
    "devices",
    "cap_add",
];

/// What each field held when an Edit's form was filled, sent back with it: by
/// the field's name, as Ghostship knows the settings an Edit can change.
const WAS: [(&str, &str); 14] = [
    ("was.image", "image"),
    ("was.command", "command"),
    ("was.entrypoint", "entrypoint"),
    ("was.ports", "ports"),
    ("was.binds", "binds"),
    ("was.env", "env"),
    ("was.labels", "labels"),
    ("was.restart_policy", "restart_policy"),
    ("was.networks", "networks"),
    ("was.hostname", "hostname"),
    ("was.memory", "memory"),
    ("was.cpus", "cpus"),
    ("was.devices", "devices"),
    ("was.cap_add", "cap_add"),
];

/// A field's text as a browser gives it back: a one-line input drops line
/// breaks, a text area sends them as two characters.
fn as_sent(name: &str, value: &str) -> String {
    match name {
        "ports" | "binds" | "env" | "labels" => value.replace('\r', "").trim_end().to_string(),
        "restart_policy" if value.is_empty() => "no".to_string(),
        _ => value.replace(['\r', '\n'], "").trim().to_string(),
    }
}

impl Fields {
    /// What the fields held, as hidden inputs beside them. No safety rests on
    /// these: Ghostship judges the container that would be made.
    pub fn was_hidden(&self) -> Markup {
        html! {
            @for (sent, name) in WAS { (hidden_field(sent, self.text(name))) }
            (hidden_field("was.privileged", if self.privileged { "yes" } else { "no" }))
            (hidden_field("was.command_shown", &self.command_shown))
            (hidden_field("was.entrypoint_shown", &self.entrypoint_shown))
            (hidden_field("was.retype", &self.retype))
        }
    }

    /// What was posted as the fields' first text; `None` where the form
    /// didn't send it.
    pub fn was_from(answers: &FormAnswers) -> Option<Self> {
        if answer(answers, "was.privileged").is_empty() {
            return None;
        }
        let text = |name: &str| answer(answers, name).to_string();
        Some(Self {
            image: text("was.image"),
            command: text("was.command"),
            entrypoint: text("was.entrypoint"),
            ports: text("was.ports"),
            binds: text("was.binds"),
            env: text("was.env"),
            labels: text("was.labels"),
            restart_policy: text("was.restart_policy"),
            networks: text("was.networks"),
            hostname: text("was.hostname"),
            memory: text("was.memory"),
            cpus: text("was.cpus"),
            devices: text("was.devices"),
            cap_add: text("was.cap_add"),
            privileged: answer(answers, "was.privileged") == "yes",
            command_shown: text("was.command_shown"),
            entrypoint_shown: text("was.entrypoint_shown"),
            retype: text("was.retype"),
            ..Self::default()
        })
    }

    /// The names of the settings that aren't as they were.
    pub fn changed_from(&self, was: &Self) -> Vec<String> {
        let mut changed: Vec<String> = WAS
            .iter()
            .filter(|(_, name)| as_sent(name, self.text(name)) != as_sent(name, was.text(name)))
            .map(|(_, name)| (*name).to_string())
            .collect();
        if self.privileged != was.privileged {
            changed.push("privileged".to_string());
        }
        changed
    }

    pub fn from_answers(answers: &FormAnswers) -> Self {
        let text = |name: &str| answer(answers, name).to_string();
        let ticked = |name: &str| answer(answers, name) == "yes";
        Self {
            name: text("name").trim().to_string(),
            image: text("image").trim().to_string(),
            command: text("command"),
            entrypoint: text("entrypoint"),
            ports: text("ports"),
            binds: text("binds"),
            env: text("env"),
            labels: text("labels"),
            restart_policy: text("restart_policy"),
            networks: text("networks"),
            hostname: text("hostname").trim().to_string(),
            memory: text("memory"),
            cpus: text("cpus"),
            devices: text("devices"),
            cap_add: text("cap_add"),
            privileged: ticked("privileged"),
            pod: text("pod").trim().to_string(),
            pull: ticked("pull"),
            start: ticked("start"),
            command_shown: text("was.command_shown"),
            entrypoint_shown: text("was.entrypoint_shown"),
            retype: text("was.retype"),
        }
    }

    /// What to send for this form over `was`, or which field is wrong.
    pub fn edit(&self, was: &Self) -> Result<Edit, &'static str> {
        let mut spec = self.unlisted().spec()?;
        let (env, env_gone) = by_name(&self.env, &was.env)?;
        let (labels, labels_gone) = by_name(&self.labels, &was.labels)?;
        let ports = |text: &str| -> Vec<String> {
            text.split([',', '\n'])
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .map(str::to_string)
                .collect()
        };
        let (now_ports, was_ports) = (ports(&self.ports), ports(&was.ports));
        let (ports, ports_gone) = by_item(
            &now_ports.iter().map(String::as_str).collect::<Vec<_>>(),
            &was_ports.iter().map(String::as_str).collect::<Vec<_>>(),
            port_line,
            |item| parse_ports(item)?.pop(),
        )
        .ok_or(words::FORM_PORTS_BAD)?;
        let folder = |item: &str| parse_binds(item)?.pop();
        let (binds, binds_gone) = by_item(
            &lines(&self.binds).collect::<Vec<_>>(),
            &lines(&was.binds).collect::<Vec<_>>(),
            folder,
            folder,
        )
        .ok_or(words::FORM_BAD_BINDS)?;
        if [env.len(), labels.len(), ports.len(), binds.len()]
            .iter()
            .any(|count| *count > MAX_ITEMS)
        {
            return Err(words::FORM_TOO_MANY);
        }
        spec.env = parse_env(&env.join("\n")).ok_or(words::FORM_BAD_ENV)?;
        spec.labels = parse_labels(&labels.join("\n")).ok_or(words::FORM_BAD_LABELS)?;
        spec.ports = ports;
        spec.binds = binds;
        let removed = Removed {
            env: env_gone,
            labels: labels_gone,
            ports: ports_gone,
            binds: binds_gone,
        };
        if removed.refusal().is_some() {
            return Err(words::FORM_TOO_MANY);
        }
        let listed = [
            ("env", !spec.env.is_empty() || !removed.env.is_empty()),
            (
                "labels",
                !spec.labels.is_empty() || !removed.labels.is_empty(),
            ),
            ("ports", !spec.ports.is_empty() || !removed.ports.is_empty()),
            ("binds", !spec.binds.is_empty() || !removed.binds.is_empty()),
        ];
        let mut changed = self.unlisted().changed_from(&was.unlisted());
        changed.extend(
            listed
                .iter()
                .filter(|(_, differs)| *differs)
                .map(|(name, _)| (*name).to_string()),
        );
        Ok(Edit {
            spec,
            removed,
            changed,
        })
    }

    /// Without the boxes whose items are sent one by one.
    pub fn unlisted(&self) -> Self {
        Self {
            env: String::new(),
            labels: String::new(),
            ports: String::new(),
            binds: String::new(),
            ..self.clone()
        }
    }

    /// Edit's form: what isn't shown whole and exact is written as its name
    /// alone, or left out of its box, so that it is never sent back.
    pub fn for_edit(details: &ContainerDetails, podman: bool) -> Self {
        let mut form = Self::from_details(details, podman);
        form.retype = details.retype.join("\n");
        let marked = |what: String| details.not_whole.contains(&what);
        let line = |kind: &str, name: &str, value: Option<&String>| {
            let value = value.filter(|value| {
                !value.contains(['\n', '\r'])
                    && value.chars().count() < MAX_VALUE
                    && !marked(format!("{kind}:{name}"))
            });
            value.map_or_else(|| name.to_string(), |value| format!("{name}={value}"))
        };
        form.env = details
            .env
            .iter()
            .map(|variable| line("env", &variable.name, variable.value.as_ref()))
            .collect::<Vec<_>>()
            .join("\n");
        form.labels = details
            .labels
            .iter()
            .map(|(name, value)| line("label", name, value.as_ref()))
            .collect::<Vec<_>>()
            .join("\n");
        let whole = |field: &str, words: &[String], text: &str| {
            !marked(field.to_string())
                && !text.contains(['\n', '\r'])
                && split_command(text).as_deref() == Some(words)
        };
        if !whole("command", &details.command, &form.command) {
            form.command_shown = std::mem::take(&mut form.command);
        }
        if !whole("entrypoint", &details.entrypoint, &form.entrypoint) {
            form.entrypoint_shown = std::mem::take(&mut form.entrypoint);
        }
        form
    }

    fn text(&self, name: &str) -> &str {
        match name {
            "name" => &self.name,
            "image" => &self.image,
            "command" => &self.command,
            "entrypoint" => &self.entrypoint,
            "ports" => &self.ports,
            "binds" => &self.binds,
            "env" => &self.env,
            "labels" => &self.labels,
            "restart_policy" => &self.restart_policy,
            "networks" => &self.networks,
            "hostname" => &self.hostname,
            "memory" => &self.memory,
            "cpus" => &self.cpus,
            "devices" => &self.devices,
            "cap_add" => &self.cap_add,
            _ => "",
        }
    }

    /// Every field as hidden inputs, for the power review's second press.
    pub fn hidden(&self) -> Markup {
        html! {
            @for name in TEXT_FIELDS { (hidden_field(name, self.text(name))) }
            @if self.privileged { (hidden_field("privileged", "yes")) }
            @if self.pull { (hidden_field("pull", "yes")) }
            @if self.start { (hidden_field("start", "yes")) }
            (hidden_field("pod", &self.pod))
            (shows_addresses())
        }
    }

    /// The spec, or which field is wrong (its words).
    pub fn spec(&self) -> Result<ContainerSpec, &'static str> {
        Ok(ContainerSpec {
            name: self.name.clone(),
            image: self.image.clone(),
            command: split_command(&self.command).ok_or(words::FORM_BAD_COMMAND)?,
            entrypoint: split_command(&self.entrypoint).ok_or(words::FORM_BAD_COMMAND)?,
            ports: parse_ports(&self.ports).ok_or(words::FORM_PORTS_BAD)?,
            binds: parse_binds(&self.binds).ok_or(words::FORM_BAD_BINDS)?,
            env: parse_env(&self.env).ok_or(words::FORM_BAD_ENV)?,
            labels: parse_labels(&self.labels).ok_or(words::FORM_BAD_LABELS)?,
            restart_policy: if RESTART_POLICIES.contains(&self.restart_policy.as_str()) {
                self.restart_policy.clone()
            } else {
                String::new()
            },
            networks: parse_list(&self.networks),
            hostname: self.hostname.clone(),
            memory: parse_memory(&self.memory).ok_or(words::FORM_BAD_MEMORY)?,
            nano_cpus: parse_cpus(&self.cpus).ok_or(words::FORM_BAD_CPUS)?,
            devices: parse_list(&self.devices),
            cap_add: parse_list(&self.cap_add),
            privileged: self.privileged,
            pod: (!self.pod.is_empty()).then(|| self.pod.clone()),
            pull: self.pull,
        })
    }

    /// The fields from a container's details (Duplicate, Edit). Hidden
    /// values are the name alone; hidden labels are left out.
    /// `podman`: it lists a port on every address as 0.0.0.0 alone.
    pub fn from_details(details: &ContainerDetails, podman: bool) -> Self {
        let words_of = ghostship_proto::create::shell_words;
        let mut written: Vec<String> = Vec::new();
        for port in &details.ports {
            let Some(host) = port.host_port else {
                continue;
            };
            // Docker lists a port on every address once for each kind.
            let pair = |ip: &str| {
                details.ports.iter().any(|other| {
                    (other.container_port, &other.protocol, other.host_port)
                        == (port.container_port, &port.protocol, port.host_port)
                        && other.host_ip == ip
                })
            };
            let address = match port.host_ip.as_str() {
                "" => String::new(),
                "0.0.0.0" if podman || pair("::") => String::new(),
                "::" if pair("0.0.0.0") => String::new(),
                ip if ip.contains(':') => format!("[{ip}]:"),
                ip => format!("{ip}:"),
            };
            let line = format!("{address}{host}:{}/{}", port.container_port, port.protocol);
            if !written.contains(&line) {
                written.push(line);
            }
        }
        let ports = written.join("\n");
        let binds = details
            .mounts
            .iter()
            .filter(|mount| mount.mount.kind == "bind" || mount.mount.kind == "volume")
            .map(|mount| {
                let ro = if mount.mount.read_only { ":ro" } else { "" };
                format!("{}:{}{ro}", mount.mount.source, mount.mount.target)
            })
            .collect::<Vec<_>>()
            .join("\n");
        // A value of several lines, or one the page got cut short, can't be
        // edited here: the name alone keeps it.
        let whole =
            |value: &&String| !value.contains(['\n', '\r']) && value.chars().count() < MAX_VALUE;
        let env = details
            .env
            .iter()
            .map(|variable| match variable.value.as_ref().filter(whole) {
                Some(value) => format!("{}={value}", variable.name),
                None => variable.name.clone(),
            })
            .collect::<Vec<_>>()
            .join("\n");
        let labels = details
            .labels
            .iter()
            .filter_map(|(key, value)| Some(format!("{key}={}", value.as_ref().filter(whole)?)))
            .collect::<Vec<_>>()
            .join("\n");
        let networks = details
            .networks
            .iter()
            .map(|network| network.network.name.clone())
            .collect::<Vec<_>>()
            .join(words::COMMA);
        #[allow(clippy::cast_precision_loss)]
        let cpus = details.nano_cpus as f64 / 1e9;
        Self {
            name: details.name.clone(),
            image: details.image.clone(),
            command: words_of(&details.command),
            entrypoint: words_of(&details.entrypoint),
            ports,
            binds,
            env,
            labels,
            restart_policy: details.restart_policy.clone(),
            networks,
            hostname: String::new(),
            memory: if details.memory_limit > 0 {
                details.memory_limit.to_string()
            } else {
                String::new()
            },
            cpus: if details.nano_cpus > 0 {
                cpus.to_string()
            } else {
                String::new()
            },
            devices: String::new(),
            cap_add: details.cap_add.join(words::COMMA),
            privileged: details.privileged,
            pod: details.pod.clone().unwrap_or_default(),
            pull: false,
            start: true,
            command_shown: String::new(),
            entrypoint_shown: String::new(),
            retype: String::new(),
        }
    }
}

/// The hint of a program's box: how it reads now, where it can't be filled in.
fn words_hint(hint: &str, shown: &str) -> String {
    if shown.is_empty() {
        hint.to_string()
    } else {
        words::words_kept(shown)
    }
}

fn text_field(
    id: &str,
    name: &'static str,
    label: &str,
    hint: &str,
    value: &str,
    required: bool,
) -> Markup {
    html! {
        div.field {
            label for=(id) { (label) }
            @if !hint.is_empty() { p.hint id=(format!("{id}-hint")) { (hint) } }
            input.text-input id=(id) type="text" name=(name) value=(value) maxlength="4096"
                required[required] autocomplete="off" spellcheck="false"
                aria-describedby=[(!hint.is_empty()).then(|| format!("{id}-hint"))];
        }
    }
}

fn area_field(id: &str, name: &'static str, label: &str, hint: &str, value: &str) -> Markup {
    html! {
        div.field {
            label for=(id) { (label) }
            p.hint id=(format!("{id}-hint")) { (hint) }
            textarea.text-input id=(id) name=(name) rows="4" aria-describedby=(format!("{id}-hint")) { (value) }
        }
    }
}

/// The form's fields (inside the page's own `form`).
pub fn fields(form: &Fields, podman: bool) -> Markup {
    html! {
        div.container-form {
            fieldset {
                legend { (words::FORM_WHAT) }
                (text_field("c-name", "name", words::FORM_NAME, "", &form.name, true))
                (text_field("c-image", "image", words::FORM_IMAGE, words::FORM_IMAGE_HINT, &form.image, true))
                div.choice {
                    input #c-pull type="checkbox" name="pull" value="yes" checked[form.pull];
                    label for="c-pull" { (words::FORM_PULL) }
                }
                (text_field("c-command", "command", words::FORM_COMMAND, &words_hint(words::FORM_COMMAND_HINT, &form.command_shown), &form.command, false))
                (text_field("c-entrypoint", "entrypoint", words::FORM_ENTRYPOINT, &words_hint("", &form.entrypoint_shown), &form.entrypoint, false))
            }
            fieldset {
                legend { (words::FORM_CONNECT) }
                (area_field("c-ports", "ports", words::POD_PORTS_LABEL, words::FORM_PORTS_HINT, &form.ports))
                (text_field("c-networks", "networks", words::FORM_NETWORKS, words::FORM_NETWORKS_HINT, &form.networks, false))
                (text_field("c-hostname", "hostname", words::FORM_HOSTNAME, "", &form.hostname, false))
                @if podman {
                    (text_field("c-pod", "pod", words::FORM_POD, words::FORM_POD_HINT, &form.pod, false))
                }
            }
            fieldset {
                legend { (words::FORM_DATA) }
                (area_field("c-binds", "binds", words::FORM_BINDS, words::FORM_BINDS_HINT, &form.binds))
                (area_field("c-env", "env", words::FORM_ENV, words::FORM_ENV_HINT, &form.env))
                (area_field("c-labels", "labels", words::FORM_LABELS, words::FORM_LABELS_HINT, &form.labels))
            }
            fieldset {
                legend { (words::FORM_RUN) }
                div.field {
                    label for="c-restart" { (words::RESTART_POLICY_LABEL) }
                    select #c-restart name="restart_policy" {
                        @for policy in RESTART_POLICIES {
                            option value=(policy) selected[policy == form.restart_policy || (form.restart_policy.is_empty() && policy == "no")] {
                                (words::restart_policy_words(policy))
                            }
                        }
                    }
                    @if podman { p.hint { (words::FORM_PODMAN_RESTART) } }
                }
                (text_field("c-memory", "memory", words::FORM_MEMORY, words::FORM_MEMORY_HINT, &form.memory, false))
                (text_field("c-cpus", "cpus", words::FORM_CPUS, words::FORM_CPUS_HINT, &form.cpus, false))
                div.choice {
                    input #c-start type="checkbox" name="start" value="yes" checked[form.start];
                    label for="c-start" { (words::FORM_START) }
                }
            }
            fieldset.more-power {
                legend { (words::FORM_POWER) }
                p.notice.notice-important { (words::FORM_POWER_SAYS) }
                (text_field("c-devices", "devices", words::FORM_DEVICES, words::FORM_DEVICES_HINT, &form.devices, false))
                (text_field("c-caps", "cap_add", words::FORM_CAPS, "", &form.cap_add, false))
                div.choice {
                    input #c-privileged type="checkbox" name="privileged" value="yes" checked[form.privileged];
                    label for="c-privileged" { (words::FORM_PRIVILEGED) }
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "../container_form_tests.rs"]
mod tests;

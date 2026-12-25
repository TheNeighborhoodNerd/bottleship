//! The Add container form (C5 Task 4): its fields, reading them back into
//! a spec, and filling them from a container's details for Duplicate and
//! Edit. A hidden value is never on the page: its line is the name alone,
//! and Ghostship copies the value from the container it came from.

use ghostship_proto::RESTART_POLICIES;
use ghostship_proto::create::{
    ContainerSpec, parse_binds, parse_cpus, parse_env, parse_labels, parse_list, parse_memory,
    parse_ports, split_command,
};
use ghostship_proto::inspect::ContainerDetails;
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

impl Fields {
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
        }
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
        let env = details
            .env
            .iter()
            .map(|variable| match &variable.value {
                Some(value) => format!("{}={value}", variable.name),
                None => variable.name.clone(),
            })
            .collect::<Vec<_>>()
            .join("\n");
        let labels = details
            .labels
            .iter()
            .filter_map(|(key, value)| Some(format!("{key}={}", value.as_ref()?)))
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
        }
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
                (text_field("c-command", "command", words::FORM_COMMAND, words::FORM_COMMAND_HINT, &form.command, false))
                (text_field("c-entrypoint", "entrypoint", words::FORM_ENTRYPOINT, "", &form.entrypoint, false))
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

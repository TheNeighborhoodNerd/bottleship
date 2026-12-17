//! Network → Workloads: what runs on each paired machine (Scanopy port, its
//! "Workloads" view; mockup B, approved 2026-12-13). One card per
//! machine across the width: its numbers now, then its containers as a grid,
//! running first. Each container opens its own page. Guests from each
//! Proxmox connection sit in the card of the machine that is their node (by
//! host name); a node with no paired machine gets a card of its own.

use maud::{Markup, html};

use crate::machines::{Machine, Reading};
use crate::web::pages::common::MACHINES_ONE;
use crate::web::pages::container_page::container_address;
use crate::web::shell::icon;
use crate::web::text::Text;
use crate::web::ui::Ui;

/// Containers shown on a card before "+N more".
pub const SHOWN: usize = 12;

/// The Proxmox view that lists every guest (integrations/proxmox.json).
const VIEW: &str = "workloads";

/// One Proxmox guest: a VM (`qemu`) or a container (`lxc`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Guest {
    pub name: String,
    pub node: String,
    pub container: bool,
    pub running: bool,
}

/// A guest from one line of the workloads view: its name, and its node,
/// type and status as cells.
fn guest(line: &crate::widgets::Line) -> Option<Guest> {
    let cell = |label: &str| {
        line.cells
            .iter()
            .find(|cell| cell.label == label)
            .map(|cell| cell.text.as_str())
    };
    let node = cell("node")?.trim();
    let name = line.main.trim();
    if node.is_empty() || name.is_empty() {
        return None;
    }
    Some(Guest {
        name: name.to_string(),
        node: node.to_string(),
        container: cell("type") == Some("lxc"),
        running: cell("status") == Some("running"),
    })
}

/// Every guest of every Proxmox connection. One that fails or is slow says
/// nothing; its own tile reports the problem.
pub async fn guests(
    connections: &crate::connections::Connections,
    db: &crate::db::Db,
) -> Vec<Guest> {
    let mut all = Vec::new();
    let Ok(list) = connections.list().await else {
        return all;
    };
    let now = crate::web::now();
    for connection in list {
        let kind = connection.kind.clone();
        let Ok(Some(integration)) = db
            .read(move |db| crate::integrations::registry::find(db, &kind))
            .await
        else {
            continue;
        };
        if !integration.views.contains_key(VIEW) {
            continue;
        }
        let Ok(Some((target, Ok(secret)))) = connections.target(connection.id).await else {
            continue;
        };
        let asked = crate::integrations::run_view(
            &integration,
            VIEW,
            &target,
            secret.as_deref(),
            now,
            None,
        );
        if let Ok(Ok(lines)) = tokio::time::timeout(std::time::Duration::from_secs(5), asked).await
        {
            all.extend(lines.iter().filter_map(guest));
        }
    }
    all
}

/// Whether a Proxmox node is this machine: the same host name, ignoring
/// case and any domain after the first dot.
fn is_node(machine: &Machine, node: &str) -> bool {
    let short = |name: &str| {
        name.split('.')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase()
    };
    let node = short(node);
    !node.is_empty() && (short(&machine.hostname) == node || short(&machine.name) == node)
}

/// The first port a container publishes on its host: `8096` from
/// `0.0.0.0:8096->8096/tcp`.
fn host_port(ports: &[String]) -> Option<&str> {
    ports.iter().find_map(|mapping| {
        let (outside, _) = mapping.split_once("->")?;
        let port = outside.rsplit(':').next()?;
        (!port.is_empty() && port.bytes().all(|b| b.is_ascii_digit())).then_some(port)
    })
}

/// A share as "61 %", or a dash when there is no reading.
fn percent(ui: &Ui, value: Option<f64>) -> String {
    value.map_or_else(
        || "\u{2013}".to_string(),
        |share| ui.t_with(Text::WorkloadsPercent, &format!("{share:.0}")),
    )
}

fn meter(ui: &Ui, words: Text, value: Option<f64>) -> Markup {
    let share = value.unwrap_or(0.0).clamp(0.0, 100.0);
    html! {
        div.wl-meter {
            span { (ui.t_with(words, &percent(ui, value))) }
            meter min="0" max="100" value=(format!("{share:.0}")) {}
        }
    }
}

/// The tab: every paired machine with its latest reading, if any.
pub fn tab(ui: &Ui, machines: &[(Machine, Option<Reading>)], guests: &[Guest]) -> Markup {
    let paired: Vec<&(Machine, Option<Reading>)> = machines
        .iter()
        .filter(|(machine, _)| machine.paired)
        .collect();
    // Nodes no paired machine stands for, in name order.
    let mut lone: Vec<&str> = guests
        .iter()
        .map(|guest| guest.node.as_str())
        .filter(|node| !paired.iter().any(|(machine, _)| is_node(machine, node)))
        .collect();
    lone.sort_unstable();
    lone.dedup();
    let containers: usize = paired
        .iter()
        .map(|(machine, _)| machine.containers.len())
        .sum();
    let running: usize = paired
        .iter()
        .map(|(machine, _)| {
            machine
                .containers
                .iter()
                .filter(|c| c.state == "running")
                .count()
        })
        .sum();
    html! {
        @if paired.is_empty() && lone.is_empty() {
            p { (ui.t(Text::WorkloadsNone)) }
        } @else {
            p.wl-summary {
                span.wl-chip { (ui.t_with(Text::WorkloadsMachines, &paired.len().to_string())) }
                (' ')
                span.wl-chip { (ui.t_with(Text::WorkloadsContainersCount, &containers.to_string())) (ui.t(Text::LinkSeparator)) (ui.t_with(Text::WorkloadsRunning, &running.to_string())) }
            }
            div.wl-grid {
                @for (machine, reading) in &paired {
                    @let mine: Vec<&Guest> = guests.iter().filter(|guest| is_node(machine, &guest.node)).collect();
                    (card(ui, machine, reading.as_ref(), &mine))
                }
                @for node in &lone {
                    @let mine: Vec<&Guest> = guests.iter().filter(|guest| guest.node == *node).collect();
                    section.wl-machine {
                        h3 {
                            span.wl-icon { (icon("server")) }
                            bdi { (node) }
                        }
                        p.wl-meta { (ui.t(Text::WorkloadsProxmoxNode)) }
                        (guest_list(ui, &mine))
                    }
                }
            }
        }
    }
}

/// A node's guests: running first, then by name.
fn guest_list(ui: &Ui, guests: &[&Guest]) -> Markup {
    let mut list = guests.to_vec();
    list.sort_by(|a, b| (!a.running, &a.name).cmp(&(!b.running, &b.name)));
    let running = list.iter().filter(|guest| guest.running).count();
    html! {
        div.wl-group-head {
            span { (ui.t(Text::WorkloadsGuests)) }
            span { (ui.t_with(Text::WorkloadsRunning, &running.to_string())) }
        }
        ul.wl-items {
            @for guest in &list {
                li.wl-item.wl-item-stopped[!guest.running] {
                    span.wl-guest {
                        span.wl-dot aria-hidden="true" {}
                        span.wl-name { bdi { (guest.name) } }
                        span.wl-port {
                            @if guest.container { (ui.t(Text::WorkloadsLxc)) } @else { (ui.t(Text::WorkloadsVm)) }
                        }
                    }
                }
            }
        }
    }
}

fn card(ui: &Ui, machine: &Machine, reading: Option<&Reading>, guests: &[&Guest]) -> Markup {
    let page = [MACHINES_ONE, "?id=", &machine.id].concat();
    let mut list: Vec<&ghostship_proto::Container> = machine.containers.iter().collect();
    // Running first, then by name.
    list.sort_by(|a, b| (a.state != "running", &a.name).cmp(&(b.state != "running", &b.name)));
    let running = list.iter().filter(|c| c.state == "running").count();
    let stopped = list.len() - running;
    let lists = machine.allowed.iter().any(|word| word == "containers");
    html! {
        section.wl-machine {
            h3 {
                span.wl-icon { (icon("server")) }
                a href=(page) { bdi { (machine.name) } }
            }
            p.wl-meta {
                @if !machine.hostname.is_empty() { bdi { (machine.hostname) } }
                @if !machine.os.is_empty() { (ui.t(Text::LinkSeparator)) (machine.os) }
                @if let Some(reading) = reading {
                    (ui.t(Text::LinkSeparator)) (ui.t_with(Text::WorkloadsUp, &crate::machines::words::duration(reading.uptime)))
                }
            }
            @if let Some(reading) = reading {
                div.wl-meters {
                    (meter(ui, Text::WorkloadsCpu, Some(reading.cpu)))
                    (meter(ui, Text::WorkloadsMemory, crate::machines::table::memory_percent(reading)))
                    (meter(ui, Text::WorkloadsDisk, crate::machines::table::disk_percent(reading)))
                }
            }
            @if !guests.is_empty() {
                (guest_list(ui, guests))
            }
            div.wl-group-head {
                span { (ui.t(Text::WorkloadsContainers)) }
                @if lists && !list.is_empty() {
                    span {
                        (ui.t_with(Text::WorkloadsRunning, &running.to_string()))
                        @if stopped > 0 { (ui.t(Text::LinkSeparator)) (ui.t_with(Text::WorkloadsStopped, &stopped.to_string())) }
                    }
                }
            }
            @if !lists {
                p.wl-none { (ui.t(Text::WorkloadsNotAllowed)) }
            } @else if list.is_empty() {
                p.wl-none { (ui.t(Text::WorkloadsNoContainers)) }
            } @else {
                ul.wl-items {
                    @for container in list.iter().take(SHOWN) {
                        li.wl-item.wl-item-stopped[container.state != "running"] {
                            a href=(container_address(&machine.id, &container.name, None)) {
                                span.wl-dot aria-hidden="true" {}
                                span.wl-name { bdi { (container.name) } }
                                @if container.state == "running" {
                                    @if let Some(port) = host_port(&container.ports) { code.wl-port { (port) } }
                                } @else {
                                    span.wl-port { (ui.t(Text::WorkloadsStoppedOne)) }
                                }
                            }
                        }
                    }
                    @if list.len() > SHOWN {
                        li.wl-item {
                            a href=([page.as_str(), "&tab=containers"].concat()) {
                                (ui.t_with(Text::WorkloadsMore, &(list.len() - SHOWN).to_string()))
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn the_host_port_is_the_published_one() {
        let ports = |list: &[&str]| list.iter().map(|p| (*p).to_string()).collect::<Vec<_>>();
        assert_eq!(host_port(&ports(&["0.0.0.0:8096->8096/tcp"])), Some("8096"));
        assert_eq!(
            host_port(&ports(&["[::]:443->8443/tcp", "0.0.0.0:80->80/tcp"])),
            Some("443")
        );
        assert_eq!(host_port(&ports(&["8096/tcp"])), None);
        assert_eq!(host_port(&[]), None);
    }

    fn line(name: &str, cells: &[(&str, &str)]) -> crate::widgets::Line {
        let mut line = crate::widgets::Line::new(name, "", None);
        line.cells = cells
            .iter()
            .map(|(label, text)| crate::widgets::Cell {
                label: (*label).to_string(),
                text: (*text).to_string(),
            })
            .collect();
        line
    }

    #[test]
    fn a_guest_comes_from_its_cells() {
        let found = guest(&line(
            "media",
            &[("node", "pve1"), ("type", "lxc"), ("status", "running")],
        ))
        .unwrap();
        assert_eq!(
            found,
            Guest {
                name: "media".into(),
                node: "pve1".into(),
                container: true,
                running: true
            }
        );
        let vm = guest(&line(
            "win",
            &[("node", "pve1"), ("type", "qemu"), ("status", "stopped")],
        ))
        .unwrap();
        assert!(!vm.container && !vm.running);
        assert_eq!(guest(&line("lost", &[("type", "qemu")])), None);
    }

    #[test]
    fn a_missing_number_is_a_dash() {
        let ui = Ui::default();
        assert_eq!(
            percent(&ui, Some(61.4)),
            ui.t_with(Text::WorkloadsPercent, "61")
        );
        assert_eq!(percent(&ui, None), "\u{2013}");
    }
}

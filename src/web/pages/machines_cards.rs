//! Machines as cards (#519, parts 1 to 3): a card for each machine with
//! rings for processor, memory, disk and heat, a strip for when it was
//! busy, the things that need attention, and every container as a tile.
//! Server-drawn SVG; no script. State is never colour alone: a shape and a
//! word go with every colour.

use maud::{Markup, html};

use crate::machines::limits::Pair;
use crate::machines::{Machine, Reading, conditions, words};
use ghostship_proto::Container;

/// How a number stands against its limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// No live number (the machine went quiet, or never said).
    Unknown,
    Ok,
    Warning,
    Critical,
}

impl Level {
    pub fn of(value: f64, pair: Pair) -> Self {
        if value >= pair.critical {
            Self::Critical
        } else if value >= pair.warning {
            Self::Warning
        } else {
            Self::Ok
        }
    }

    fn class(self) -> &'static str {
        match self {
            Self::Unknown => "ring-unknown",
            Self::Ok => "ring-ok",
            Self::Warning => "ring-warning",
            Self::Critical => "ring-critical",
        }
    }

    /// A shape and a word, so colour is never the only sign.
    fn sign(self) -> (&'static str, &'static str) {
        match self {
            Self::Unknown => (words::SHAPE_NONE, words::RING_NOT_KNOWN),
            Self::Ok => (words::SHAPE_OK, words::RING_OK),
            Self::Warning | Self::Critical => (
                words::SHAPE_PROBLEM,
                if self == Self::Warning {
                    words::RING_WARNING
                } else {
                    words::RING_CRITICAL
                },
            ),
        }
    }
}

/// A ring for a share (0 to 100) of something. `value` is what the centre
/// says (`None`: not known); the level comes from the machine's own limits.
pub fn ring(
    label: &str,
    value: Option<f64>,
    unit: &str,
    level: Level,
    fill: Option<f64>,
) -> Markup {
    ring_as(false, label, value, unit, level, fill)
}

/// The same ring; `main` marks the one a theme may draw as the large centre
/// dial on a machine's Overview (Cyberpunk does; every other theme ignores it).
pub fn ring_as(
    main: bool,
    label: &str,
    value: Option<f64>,
    unit: &str,
    level: Level,
    fill: Option<f64>,
) -> Markup {
    let level = if value.is_none() {
        Level::Unknown
    } else {
        level
    };
    let (shape, word) = level.sign();
    let fill = fill.or(value).unwrap_or(0.0).clamp(0.0, 100.0);
    let dash = words::ring_dash(fill);
    let centre = words::ring_value(value, unit);
    // The whole step, for themes that draw a hand instead of the arc. The
    // page rules allow no style attribute, so the theme reads it from here.
    let step = (level != Level::Unknown).then(|| words::ring_step(fill));
    html! {
        figure.ring.ring-main[main] data-value=[step] {
            svg class=(level.class()) viewBox=(words::RING_VIEWBOX) role="img" aria-label=(words::ring_label(label, &centre, word)) {
                circle.ring-track cx="18" cy="18" r="15.9155" fill="none" stroke-width="3.5" {}
                @if level != Level::Unknown {
                    circle.ring-fill cx="18" cy="18" r="15.9155" fill="none" stroke-width="3.5"
                        stroke-dasharray=(dash) transform=(words::RING_ROTATE) {}
                }
                text.ring-number x="18" y="20.5" font-size="6.5" text-anchor="middle" { (centre) }
            }
            // The number again, beside the name: a theme that writes it on a
            // ribbon under its dial shows this one and hides the centre. Screen
            // readers have it in the ring's own label already.
            figcaption { (label) (' ') span.ring-reading aria-hidden="true" { (centre) } (' ') span.ring-sign { (words::signed(shape, word)) } }
        }
    }
}

/// Twenty-four blocks, one for each of the last 24 hours, darker the busier
/// the machine was. `hours` is oldest first, `None` for an hour with no
/// reading.
pub fn busy_strip(hours: &[Option<f64>]) -> Markup {
    let known: Vec<f64> = hours.iter().flatten().copied().collect();
    if known.is_empty() {
        return html! { p.busy-none { (words::BUSY_NONE) } };
    }
    #[allow(clippy::cast_precision_loss)]
    let average = known.iter().sum::<f64>() / known.len() as f64;
    let highest = known.iter().copied().fold(0.0_f64, f64::max);
    let width = hours.len().max(1);
    html! {
        svg.busy-strip viewBox=(words::strip_viewbox(width)) preserveAspectRatio="none"
            role="img" aria-label=(words::busy_summary(average, highest)) {
            @for (at, hour) in hours.iter().enumerate() {
                @if let Some(share) = hour {
                    rect x=(at) y="0" width="1" height="1"
                        fill-opacity=(format!("{:.2}", 0.15 + 0.85 * (share / 100.0).clamp(0.0, 1.0))) {}
                } @else {
                    rect.busy-gap x=(at) y="0" width="1" height="1" fill-opacity="0.05" {}
                }
            }
        }
    }
}

/// The processor's average for each of the last 24 hours, from readings
/// (any order, any spacing), oldest hour first.
pub fn hourly(readings: &[Reading], now: i64) -> Vec<Option<f64>> {
    let mut sums = [(0.0_f64, 0u32); 24];
    for reading in readings {
        let ago = now - reading.at;
        if !(0..24 * 3600).contains(&ago) {
            continue;
        }
        let from_end = usize::try_from(ago / 3600).unwrap_or(23).min(23);
        let slot = &mut sums[23 - from_end];
        slot.0 += reading.cpu;
        slot.1 += 1;
    }
    sums.iter()
        .map(|(sum, count)| (*count > 0).then(|| sum / f64::from(*count)))
        .collect()
}

/// What the containers of one machine add up to: total, running, stopped,
/// with a problem.
pub fn container_counts(containers: &[Container]) -> (usize, usize, usize, usize) {
    let running = containers.iter().filter(|c| c.state == "running").count();
    let problems = containers.iter().filter(|c| has_problem(c)).count();
    let stopped = containers
        .iter()
        .filter(|c| c.state != words::TILE_RUNNING && !has_problem(c))
        .count();
    (containers.len(), running, stopped, problems)
}

/// A container is a problem when it says it is unhealthy, or it stopped by
/// itself (`dead`, or `exited` with a failing status).
pub fn has_problem(container: &Container) -> bool {
    container.health.as_deref() == Some("unhealthy") || container.state == "dead"
}

/// A container's state in one word and its chip shape, the same on every
/// page: running (healthy), unhealthy, stopped (with an error), paused, dead.
pub fn container_state(container: &Container) -> (crate::web::pieces::chips::State, &'static str) {
    state_of(
        &container.state,
        &container.status,
        container.health.as_deref(),
        container.oom_killed,
    )
}

/// [`container_state`] from the engine's state, status, health and whether
/// the kernel killed it for memory.
pub fn state_of(
    state: &str,
    status: &str,
    health: Option<&str>,
    oom_killed: bool,
) -> (crate::web::pieces::chips::State, &'static str) {
    use crate::web::pieces::chips::State;
    let failing_exit = ghostship_proto::conditions::failed_exit(status, oom_killed).is_some();
    let health = health.unwrap_or("");
    match state {
        _ if health == "unhealthy" => (State::Problem, words::STATE_UNHEALTHY),
        "dead" => (State::Problem, words::STATE_DEAD),
        "paused" => (State::Paused, words::STATE_PAUSED),
        _ if in_progress(state, status).is_some() => (
            State::Warning,
            in_progress(state, status).unwrap_or(words::STATE_STOPPING),
        ),
        "running" if health == "starting" => (State::Warning, words::STATE_STARTING),
        "running" if health == "healthy" => (State::Good, words::STATE_HEALTHY),
        "running" => (State::Good, words::STATE_RUNNING),
        _ if failing_exit && oom_killed => (State::Warning, words::STATE_OOM),
        _ if failing_exit => (State::Warning, words::STATE_FAILED),
        _ => (State::Stopped, words::STATE_STOPPED),
    }
}

/// The word for a container the engine is still moving to its next state (stopping, removing,
/// restarting): from its state, or from its status text when the state has not caught up.
/// Until the engine reports the new state this is the only word shown for it.
pub fn in_progress(state: &str, status: &str) -> Option<&'static str> {
    let by_state = match state {
        "stopping" => Some(words::STATE_STOPPING),
        "removing" => Some(words::STATE_REMOVING),
        "restarting" => Some(words::STATE_RESTARTING),
        _ => None,
    };
    if by_state.is_some() || state == "running" {
        return by_state;
    }
    let status = status.trim().to_ascii_lowercase();
    [
        ("stopping", words::STATE_STOPPING),
        ("removing", words::STATE_REMOVING),
        ("restarting", words::STATE_RESTARTING),
    ]
    .into_iter()
    .find(|(start, _)| status.starts_with(start))
    .map(|(_, word)| word)
}

/// [`container_state`] as the shared chip.
pub fn container_chip(container: &Container) -> Markup {
    let (state, word) = container_state(container);
    crate::web::pieces::chips::state(state, word)
}

/// How much of a ring a number is: the limit it is judged against is the
/// machine's own.
pub struct Numbers {
    pub cpu: Option<f64>,
    pub memory: Option<f64>,
    pub disk: Option<f64>,
    pub heat: Option<f64>,
}

impl Numbers {
    /// Live numbers only: a quiet machine's old ones are never shown as live.
    pub fn of(reading: Option<&Reading>, live: bool) -> Self {
        let Some(reading) = reading.filter(|_| live) else {
            return Self {
                cpu: None,
                memory: None,
                disk: None,
                heat: None,
            };
        };
        let disk = reading
            .disks
            .iter()
            .filter(|disk| disk.total > 0)
            .map(|disk| {
                #[allow(clippy::cast_precision_loss)]
                let share = disk.used as f64 / disk.total as f64 * 100.0;
                share
            })
            .fold(None, |most: Option<f64>, share| {
                Some(most.map_or(share, |most| most.max(share)))
            });
        let heat = reading
            .temperatures
            .iter()
            .map(|t| f64::from(t.celsius))
            .fold(None, |most: Option<f64>, c| {
                Some(most.map_or(c, |most| most.max(c)))
            });
        let memory = (reading.memory_total > 0).then(|| {
            #[allow(clippy::cast_precision_loss)]
            let share = reading.memory_used as f64 / reading.memory_total as f64 * 100.0;
            share
        });
        Self {
            cpu: Some(reading.cpu),
            memory,
            disk,
            heat,
        }
    }
}

/// The card of one machine.
#[allow(clippy::too_many_arguments)]
pub fn card(
    machine: &Machine,
    href: &str,
    state: &str,
    live: bool,
    numbers: &Numbers,
    limits: &crate::machines::limits::Limits,
    hours: &[Option<f64>],
    now: i64,
    actions: Markup,
) -> Markup {
    let level =
        |value: Option<f64>, pair: Pair| value.map_or(Level::Unknown, |v| Level::of(v, pair));
    let (total, running, stopped, problems) = container_counts(&machine.containers);
    html! {
        article.machine-card.lit.machine-quiet[!live] {
            h2 { a href=(href) { (machine.name) } }
            div.card-actions { (actions) }
            p.machine-state {
                (words::signed(if live { words::SHAPE_OK } else { words::SHAPE_NONE }, state))
                @if !live {
                    @if let Some(seen) = machine.last_seen {
                        (words::DOT) (words::last_heard(&words::ago(now - seen)))
                    }
                }
            }
            div.rings {
                (ring(words::RING_CPU, numbers.cpu, words::UNIT_PERCENT, level(numbers.cpu, limits.cpu), None))
                (ring(words::RING_MEMORY, numbers.memory, words::UNIT_PERCENT, level(numbers.memory, limits.memory), None))
                (ring(words::RING_DISK, numbers.disk, words::UNIT_PERCENT, level(numbers.disk, limits.disk), None))
                // M4: no empty ring when the temperature is not known.
                @if numbers.heat.is_some() {
                    (ring(words::RING_TEMP, numbers.heat, words::UNIT_CELSIUS, level(numbers.heat, limits.hot), numbers.heat.map(|c| c.min(100.0))))
                }
            }
            @if !live {
                p.hint { (words::STALE_NOTE) }
            }
            h3.card-sub { (words::BUSY_HEADING) }
            (busy_strip(hours))
            @if total > 0 {
                p { (words::container_summary(total, running, stopped, problems)) }
            }
        }
    }
}

/// The things that need attention, worst first, each with the machine's
/// name and a link to it.
pub fn attention(
    items: &[(&Machine, &conditions::Condition)],
    link: impl Fn(&Machine) -> String,
) -> Markup {
    html! {
        section aria-labelledby="attention-heading" {
            h2 #attention-heading { (words::ATTENTION_HEADING) }
            @if items.is_empty() {
                p { (words::NO_ATTENTION) }
            } @else {
                ul.attention {
                    @for (machine, condition) in items {
                        // M2: each problem a badge coloured by how bad it is.
                        li class=(if condition.level == conditions::Level::Critical { "sev-critical" } else { "sev-warning" }) {
                            span.ring-sign { (words::signed(words::SHAPE_PROBLEM, if condition.level == conditions::Level::Critical { words::RING_CRITICAL } else { words::RING_WARNING })) }
                            (' ') strong { (machine.name) } (' ') (condition.detail)
                            (' ') a href=(link(machine)) { (words::OPEN_MACHINE) }
                        }
                    }
                }
            }
        }
    }
}

/// A host and its containers, each with its processor share while live.
pub type MachineContainers<'a> = (&'a Machine, Vec<(Container, Option<f32>)>);

/// Why a host's container list is empty when Ghostship may read containers but could not (#520):
/// one fixed sentence, never the engine's own words, socket paths or facts (those stay on the
/// host page, and the facts only to a two-step admin session there). A cause Ghostship does not know gets the general sentence.
#[must_use]
pub fn read_problem(machine: &Machine) -> Option<&'static str> {
    if !machine.allowed.iter().any(|word| word == "containers") {
        return None;
    }
    let why = machine.containers_problem.as_deref()?;
    Some(ghostship_proto::trouble::known(why).unwrap_or(words::CONTAINERS_PROBLEM))
}

/// The link to the host's own page, where the reason and its facts are.
fn host_page(machine: &Machine) -> String {
    [
        crate::web::pages::common::ADMIN_MACHINE,
        "?id=",
        machine.id.as_str(),
    ]
    .concat()
}

/// A short notice for a host whose Ghostship runs with an old file.
pub fn old_file(machine: &Machine) -> Markup {
    html! {
        @if machine.old_file() {
            div.notice.notice-important role="status" {
                p {
                    strong { (words::OLD_FILE) } (' ') (words::OLD_FILE_WHY) (' ')
                    a href=(host_page(machine)) { (words::OLD_FILE_SHOW) }
                }
            }
        }
    }
}

/// AppArmor keeps this host's Ghostship off the system bus (#683): the line
/// to add, and where.
pub fn apparmor(machine: &Machine) -> Markup {
    html! {
        @if machine.bus_blocked() {
            div.notice.notice-important role="status" {
                p { strong { (words::APPARMOR_HEADING) } (' ') (words::APPARMOR_WHY) }
                p { (words::APPARMOR_PODMAN_WHERE) }
                pre.snippet { code { (words::APPARMOR_PODMAN) } }
                p { (words::APPARMOR_THEN) }
                pre.snippet { code { (words::APPARMOR_RESTART) } }
                p { (words::APPARMOR_DOCKER_WHERE) }
                pre.snippet { code { (words::APPARMOR_DOCKER) } }
                p.hint { (words::APPARMOR_TAKES) }
            }
        }
    }
}

/// The short one, where Update is pressed.
pub fn apparmor_before_update(machine: &Machine) -> Markup {
    html! {
        @if machine.bus_blocked() {
            div.notice.notice-important role="status" {
                p {
                    strong { (machine.name) (words::DOT) (words::APPARMOR_HEADING) } (' ')
                    (words::APPARMOR_BEFORE_UPDATE) (' ')
                    a href=(host_page(machine)) { (words::APPARMOR_SHOW) }
                }
            }
        }
    }
}

/// A short notice for each host that could not read its containers.
pub fn read_problems<'a>(machines: impl IntoIterator<Item = &'a Machine>) -> Markup {
    html! {
        @for machine in machines {
            @if let Some(sentence) = read_problem(machine) {
                div.notice role="status" {
                    p {
                        strong { (machine.name) } (' ') (sentence) (' ')
                        a href=(host_page(machine)) { (words::CONTAINERS_PROBLEM_HOST_PAGE) }
                    }
                    @if let Some(at) = machine.containers_at {
                        p.hint { (words::CONTAINERS_OLD_SHOWN) (super::machines_shared::shown_time(Some(at))) }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "../machines_cards_tests.rs"]
mod tests;

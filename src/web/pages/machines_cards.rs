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
    html! {
        figure.ring.ring-main[main] {
            svg class=(level.class()) viewBox=(words::RING_VIEWBOX) role="img" aria-label=(words::ring_label(label, &centre, word)) {
                circle.ring-track cx="18" cy="18" r="15.9155" fill="none" stroke-width="3.5" {}
                @if level != Level::Unknown {
                    circle.ring-fill cx="18" cy="18" r="15.9155" fill="none" stroke-width="3.5"
                        stroke-dasharray=(dash) transform=(words::RING_ROTATE) {}
                }
                text.ring-number x="18" y="20.5" font-size="6.5" text-anchor="middle" { (centre) }
            }
            figcaption { (label) (' ') span.ring-sign { (words::signed(shape, word)) } }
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

fn tile_sign(container: &Container) -> (&'static str, &'static str) {
    if has_problem(container) {
        (words::SHAPE_PROBLEM, words::TILE_PROBLEM)
    } else if container.state == words::TILE_RUNNING {
        (words::SHAPE_OK, words::TILE_RUNNING)
    } else {
        (words::SHAPE_STOPPED, words::TILE_STOPPED)
    }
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
) -> Markup {
    let level =
        |value: Option<f64>, pair: Pair| value.map_or(Level::Unknown, |v| Level::of(v, pair));
    let (total, running, stopped, problems) = container_counts(&machine.containers);
    html! {
        article.machine-card.lit.machine-quiet[!live] {
            h2 { a href=(href) { (machine.name) } }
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

/// Every container as a tile, a heading for each machine. Long lists fold
/// into a "Show more" that works without script.
pub type MachineContainers<'a> = (&'a Machine, Vec<(Container, Option<f32>)>);

pub fn container_tiles(machines: &[MachineContainers<'_>], shown_first: usize) -> Markup {
    let tile = |machine: &Machine, container: &Container, cpu: Option<f32>| {
        let (shape, word) = tile_sign(container);
        html! {
            li.container-tile.container-problem[word == words::TILE_PROBLEM] {
                strong {
                    span.ring-sign { (shape) } (' ')
                    @if words::container_name_ok(&container.name) {
                        a href=(crate::web::pages::container_page::container_address(&machine.id, &container.name, None)) { (container.name) }
                    } @else {
                        (container.name)
                    }
                }
                span.container-word { (word) }
                @if let Some(cpu) = cpu { span { (words::container_cpu(cpu)) } }
            }
        }
    };
    html! {
        section aria-labelledby="containers-heading" {
            h2 #containers-heading { (words::CONTAINERS_HEADING) }
            @if machines.iter().all(|(_, list)| list.is_empty()) {
                p { (words::CONTAINERS_NONE) }
            }
            @for (machine, list) in machines.iter().filter(|(_, list)| !list.is_empty()) {
                h3 { (machine.name) }
                ul.container-tiles {
                    @for (container, cpu) in list.iter().take(shown_first) { (tile(machine, container, *cpu)) }
                }
                @if list.len() > shown_first {
                    details {
                        summary { (words::more_containers(list.len() - shown_first)) }
                        ul.container-tiles {
                            @for (container, cpu) in list.iter().skip(shown_first) { (tile(machine, container, *cpu)) }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "../machines_cards_tests.rs"]
mod tests;

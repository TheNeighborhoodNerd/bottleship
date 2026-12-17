//! The machines table's rows: which are shown (a search by name and a
//! filter) and in what order (a column, up or down). Pure, so it is tested
//! without a page.

use ghostship_proto::conditions::Level;

use super::limits::{Limits, Pair};
use super::{Machine, Reading};

/// Where a machine stands with its Bottleship.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Connected,
    Offline,
    Waiting,
}

/// One machine's row: what it is, what it last said, and the limits it
/// alerts at.
#[derive(Debug, Clone)]
pub struct Row<'a> {
    pub machine: &'a Machine,
    pub reading: Option<&'a Reading>,
    pub state: State,
    pub limits: Limits,
}

/// Which machines are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Show {
    All,
    Connected,
    Offline,
    Waiting,
    /// Over a warning limit now: processor, memory, disk or temperature.
    Alerting,
}

impl Show {
    pub const ALL: [Show; 5] = [
        Show::All,
        Show::Connected,
        Show::Offline,
        Show::Waiting,
        Show::Alerting,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Show::All => "all",
            Show::Connected => "connected",
            Show::Offline => "offline",
            Show::Waiting => "waiting",
            Show::Alerting => "alerting",
        }
    }

    fn from_key(key: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|show| show.key() == key)
            .unwrap_or(Show::All)
    }
}

/// A column the table can be ordered by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Name,
    State,
    Cpu,
    Memory,
    Disk,
    Temperature,
    Gpu,
    Load,
    Version,
    LastSeen,
}

impl Column {
    pub const ALL: [Column; 10] = [
        Column::Name,
        Column::State,
        Column::Cpu,
        Column::Memory,
        Column::Disk,
        Column::Temperature,
        Column::Gpu,
        Column::Load,
        Column::Version,
        Column::LastSeen,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Column::Name => "name",
            Column::State => "state",
            Column::Cpu => "cpu",
            Column::Memory => "memory",
            Column::Disk => "disk",
            Column::Temperature => "temperature",
            Column::Gpu => "gpu",
            Column::Load => "load",
            Column::Version => "version",
            Column::LastSeen => "seen",
        }
    }

    fn from_key(key: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|column| column.key() == key)
            .unwrap_or(Column::Name)
    }
}

/// What the visitor asked for, as the page address says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct View {
    pub search: String,
    pub show: Show,
    pub column: Column,
    pub descending: bool,
}

impl Default for View {
    fn default() -> Self {
        Self {
            search: String::new(),
            show: Show::All,
            column: Column::Name,
            descending: false,
        }
    }
}

/// The longest search kept.
const SEARCH_MOST: usize = 60;

impl View {
    /// From the address's `q`, `show`, `sort` and `dir`; anything not
    /// understood is the plain list.
    pub fn from_query(get: impl Fn(&str) -> Option<String>) -> Self {
        Self {
            search: get("q")
                .unwrap_or_default()
                .chars()
                .filter(|c| !c.is_control())
                .take(SEARCH_MOST)
                .collect::<String>()
                .trim()
                .to_string(),
            show: Show::from_key(&get("show").unwrap_or_default()),
            column: Column::from_key(&get("sort").unwrap_or_default()),
            descending: get("dir").as_deref() == Some("desc"),
        }
    }

    /// The same view ordered by `column`: the same column again turns it
    /// round, a new one starts going up.
    pub fn ordered_by(&self, column: Column) -> Self {
        Self {
            column,
            descending: self.column == column && !self.descending,
            ..self.clone()
        }
    }

    /// Whether this is the plain list (nothing worth keeping in an address).
    pub fn is_plain(&self) -> bool {
        *self == Self::default()
    }
}

/// How full the fullest disk is, in percent.
pub fn disk_percent(reading: &Reading) -> Option<f64> {
    reading
        .disks
        .iter()
        .filter(|disk| disk.total > 0)
        .map(|disk| {
            #[allow(clippy::cast_precision_loss)]
            let share = disk.used as f64 * 100.0 / disk.total as f64;
            share
        })
        .fold(None, |most, share| {
            Some(most.map_or(share, |m: f64| m.max(share)))
        })
}

/// The hottest sensor, in degrees.
pub fn hottest(reading: &Reading) -> Option<f32> {
    reading
        .temperatures
        .iter()
        .map(|sensor| sensor.celsius)
        .fold(None, |most, celsius| {
            Some(most.map_or(celsius, |m: f32| m.max(celsius)))
        })
}

/// How busy the busiest graphics card is, in percent (when any says).
pub fn gpu_busy(reading: &Reading) -> Option<f64> {
    reading
        .gpus
        .iter()
        .filter_map(|gpu| gpu.busy_percent)
        .filter(|busy| busy.is_finite())
        .map(f64::from)
        .fold(None, |most, busy| {
            Some(most.map_or(busy, |m: f64| m.max(busy)))
        })
}

/// How full memory is, in percent.
pub fn memory_percent(reading: &Reading) -> Option<f64> {
    (reading.memory_total > 0).then(|| {
        #[allow(clippy::cast_precision_loss)]
        let share = reading.memory_used as f64 * 100.0 / reading.memory_total as f64;
        share
    })
}

/// Where a value stands against a machine's limits.
pub fn level(value: f64, pair: Pair) -> Option<Level> {
    if value >= pair.critical {
        Some(Level::Critical)
    } else if value >= pair.warning {
        Some(Level::Warning)
    } else {
        None
    }
}

/// The levels of a row's four measures now.
pub struct Levels {
    pub cpu: Option<Level>,
    pub memory: Option<Level>,
    pub disk: Option<Level>,
    pub temperature: Option<Level>,
}

pub fn levels(row: &Row<'_>) -> Levels {
    let Some(reading) = row.reading else {
        return Levels {
            cpu: None,
            memory: None,
            disk: None,
            temperature: None,
        };
    };
    Levels {
        cpu: level(reading.cpu, row.limits.cpu),
        memory: memory_percent(reading).and_then(|v| level(v, row.limits.memory)),
        disk: disk_percent(reading).and_then(|v| level(v, row.limits.disk)),
        temperature: hottest(reading).and_then(|v| level(f64::from(v), row.limits.hot)),
    }
}

fn alerting(row: &Row<'_>) -> bool {
    let found = levels(row);
    [found.cpu, found.memory, found.disk, found.temperature]
        .iter()
        .any(Option::is_some)
}

fn shown(row: &Row<'_>, view: &View) -> bool {
    let wanted = match view.show {
        Show::All => true,
        Show::Connected => row.state == State::Connected,
        Show::Offline => row.state == State::Offline,
        Show::Waiting => row.state == State::Waiting,
        Show::Alerting => alerting(row),
    };
    wanted
        && (view.search.is_empty()
            || row
                .machine
                .name
                .to_lowercase()
                .contains(&view.search.to_lowercase()))
}

/// The number a row is ordered by for a column, when the column is a number.
fn number(row: &Row<'_>, column: Column) -> Option<f64> {
    let reading = row.reading?;
    match column {
        Column::Cpu => Some(reading.cpu),
        Column::Memory => memory_percent(reading),
        Column::Disk => disk_percent(reading),
        Column::Temperature => hottest(reading).map(f64::from),
        Column::Gpu => gpu_busy(reading),
        Column::Load => Some(reading.load1),
        _ => None,
    }
}

fn state_rank(state: State) -> u8 {
    match state {
        State::Connected => 0,
        State::Offline => 1,
        State::Waiting => 2,
    }
}

/// The rows the view asks for, in its order. A machine with no number for the
/// column goes last whichever way it is ordered.
pub fn arranged<'a>(rows: Vec<Row<'a>>, view: &View) -> Vec<Row<'a>> {
    let mut rows: Vec<Row<'a>> = rows.into_iter().filter(|row| shown(row, view)).collect();
    let by_name = |a: &Row<'_>, b: &Row<'_>| {
        a.machine
            .name
            .to_lowercase()
            .cmp(&b.machine.name.to_lowercase())
    };
    rows.sort_by(|a, b| {
        use std::cmp::Ordering;
        let ordered = match view.column {
            Column::Name => by_name(a, b),
            Column::State => state_rank(a.state).cmp(&state_rank(b.state)),
            Column::Version => a.machine.version.cmp(&b.machine.version),
            Column::LastSeen => a.machine.last_seen.cmp(&b.machine.last_seen),
            number_column => {
                return match (number(a, number_column), number(b, number_column)) {
                    (Some(x), Some(y)) => {
                        let ordered = x.total_cmp(&y);
                        if view.descending {
                            ordered.reverse()
                        } else {
                            ordered
                        }
                    }
                    (Some(_), None) => Ordering::Less,
                    (None, Some(_)) => Ordering::Greater,
                    (None, None) => by_name(a, b),
                };
            }
        };
        let ordered = ordered.then_with(|| by_name(a, b));
        if view.descending {
            ordered.reverse()
        } else {
            ordered
        }
    });
    rows
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::machines::Disk;

    fn machine(name: &str, version: &str, last_seen: i64) -> Machine {
        Machine {
            id: name.into(),
            name: name.into(),
            paired: true,
            hostname: name.into(),
            version: version.into(),
            os: String::new(),
            arch: String::new(),
            allowed: Vec::new(),
            made_at: 0,
            paired_at: Some(0),
            last_seen: Some(last_seen),
            containers: Vec::new(),
            containers_at: None,
            containers_problem: None,
            unlocked_until: None,
            watcher: false,
            reach: String::new(),
            features: Vec::new(),
        }
    }

    fn reading(cpu: f64, disk_used: u64) -> Reading {
        Reading {
            at: 0,
            cpu,
            memory_used: 50,
            memory_total: 100,
            load1: 1.0,
            uptime: 1,
            disks: vec![Disk {
                name: "system".into(),
                used: disk_used,
                total: 100,
            }],
            temperatures: Vec::new(),
            gpus: Vec::new(),
            drives: Vec::new(),
            swap_used: 0,
            swap_total: 0,
            network: Vec::new(),
            disk_io: Vec::new(),
            container_usage: Vec::new(),
            cpu_cores: Vec::new(),
            fans: Vec::new(),
            batteries: Vec::new(),
            pools: Vec::new(),
            checks: Vec::new(),
            updates: None,
        }
    }

    fn names(rows: &[Row<'_>]) -> Vec<String> {
        rows.iter().map(|row| row.machine.name.clone()).collect()
    }

    #[test]
    fn rows_are_searched_filtered_and_ordered() {
        let (alpha, beta, gamma) = (
            machine("alpha", "2", 30),
            machine("Beta", "1", 20),
            machine("gamma", "3", 10),
        );
        let (busy, calm) = (reading(95.0, 10), reading(5.0, 90));
        let row = |machine, reading, state| Row {
            machine,
            reading,
            state,
            limits: Limits::standard(),
        };
        let rows = || {
            vec![
                row(&gamma, None, State::Waiting),
                row(&beta, Some(&calm), State::Offline),
                row(&alpha, Some(&busy), State::Connected),
            ]
        };
        let view = View::default();
        assert_eq!(names(&arranged(rows(), &view)), ["alpha", "Beta", "gamma"]);
        // Searching ignores case and takes any part of the name.
        let found = View {
            search: "ET".into(),
            ..View::default()
        };
        assert_eq!(names(&arranged(rows(), &found)), ["Beta"]);
        // Filters.
        let only = |show| View {
            show,
            ..View::default()
        };
        assert_eq!(names(&arranged(rows(), &only(Show::Waiting))), ["gamma"]);
        assert_eq!(names(&arranged(rows(), &only(Show::Connected))), ["alpha"]);
        // Over a warning limit: alpha's processor (95 of 90) and Beta's disk
        // (90 of 85); gamma has said nothing.
        assert_eq!(
            names(&arranged(rows(), &only(Show::Alerting))),
            ["alpha", "Beta"]
        );
        // A number column: one with no number goes last, either way round.
        let by_cpu = View {
            column: Column::Cpu,
            ..View::default()
        };
        assert_eq!(
            names(&arranged(rows(), &by_cpu)),
            ["Beta", "alpha", "gamma"]
        );
        let by_cpu_down = View {
            descending: true,
            ..by_cpu
        };
        assert_eq!(
            names(&arranged(rows(), &by_cpu_down)),
            ["alpha", "Beta", "gamma"]
        );
        // The busiest graphics card; one that says nothing is last.
        let mut gaming = reading(5.0, 10);
        gaming.gpus = vec![
            ghostship_proto::Gpu {
                name: "a".into(),
                temperature: None,
                busy_percent: Some(30.0),
                memory_used: None,
                memory_total: None,
                power_watts: None,
            },
            ghostship_proto::Gpu {
                name: "b".into(),
                temperature: None,
                busy_percent: Some(70.0),
                memory_used: None,
                memory_total: None,
                power_watts: None,
            },
        ];
        assert_eq!(gpu_busy(&gaming), Some(70.0));
        assert_eq!(gpu_busy(&calm), None);
        let gpu_rows = vec![
            row(&beta, Some(&calm), State::Connected),
            row(&alpha, Some(&gaming), State::Connected),
        ];
        let by_gpu = View {
            column: Column::Gpu,
            ..View::default()
        };
        assert_eq!(names(&arranged(gpu_rows, &by_gpu)), ["alpha", "Beta"]);
        // The last heard of, newest first.
        let by_seen = View {
            column: Column::LastSeen,
            descending: true,
            ..View::default()
        };
        assert_eq!(
            names(&arranged(rows(), &by_seen)),
            ["alpha", "Beta", "gamma"]
        );
    }

    #[test]
    fn the_address_is_read_forgivingly_and_a_column_turns_round() {
        let get = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| (*value).to_string())
            }
        };
        assert_eq!(View::from_query(get(&[])), View::default());
        let odd = View::from_query(get(&[
            ("show", "nonsense"),
            ("sort", "drop table"),
            ("q", "  box\u{7} "),
        ]));
        assert_eq!(odd.search, "box");
        assert_eq!((odd.show, odd.column), (Show::All, Column::Name));
        let asked = View::from_query(get(&[
            ("sort", "disk"),
            ("dir", "desc"),
            ("show", "offline"),
        ]));
        assert_eq!(
            (asked.column, asked.descending, asked.show),
            (Column::Disk, true, Show::Offline)
        );
        // The same column again turns round; another starts going up.
        assert!(!asked.ordered_by(Column::Disk).descending);
        assert!(!asked.ordered_by(Column::Cpu).descending);
        assert!(View::default().ordered_by(Column::Name).descending);
        let long = "x".repeat(500);
        let kept = View::from_query(|name| (name == "q").then(|| long.clone()));
        assert_eq!(kept.search.chars().count(), 60);
    }
}

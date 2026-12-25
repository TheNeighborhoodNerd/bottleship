//! The alert limits of one machine: what an owner set, or the standard ones.
//! Disk and memory use, processor use and temperature each have a warning
//! and a critical limit; the time they must be held for stays fixed.

use ghostship_proto::conditions::{
    BUSY_CRITICAL, BUSY_WARNING, DISK_CRITICAL, DISK_WARNING, HOT_CRITICAL, HOT_WARNING,
};
use rusqlite::{Connection, OptionalExtension};

/// What a limit is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Disk,
    Hot,
    Cpu,
    Memory,
    /// Load average as a share of the machine's cores (percent).
    Load,
    /// All network traffic, both ways, in megabytes a second.
    Network,
}

impl Kind {
    pub const ALL: [Kind; 6] = [
        Kind::Disk,
        Kind::Hot,
        Kind::Cpu,
        Kind::Memory,
        Kind::Load,
        Kind::Network,
    ];

    /// The stored word, which is also the form's field name.
    pub fn key(self) -> &'static str {
        match self {
            Kind::Disk => "disk",
            Kind::Hot => "hot",
            Kind::Cpu => "cpu",
            Kind::Memory => "memory",
            Kind::Load => "load",
            Kind::Network => "network",
        }
    }

    /// The limits used when none are set.
    pub fn standard(self) -> Pair {
        match self {
            Kind::Disk => Pair {
                warning: DISK_WARNING,
                critical: DISK_CRITICAL,
            },
            Kind::Hot => Pair {
                warning: f64::from(HOT_WARNING),
                critical: f64::from(HOT_CRITICAL),
            },
            Kind::Cpu | Kind::Memory => Pair {
                warning: BUSY_WARNING,
                critical: BUSY_CRITICAL,
            },
            // One core's worth of waiting work for each core is full; twice
            // that is a machine that can't keep up.
            Kind::Load => Pair {
                warning: 100.0,
                critical: 200.0,
            },
            // About a ten gigabit link: raise no alert until the owner sets
            // a lower limit.
            Kind::Network => Pair {
                warning: 1000.0,
                critical: 2000.0,
            },
        }
    }

    /// How many minutes a reading stays over a limit before it alerts, when
    /// the owner says nothing. Disk use alerts at once, so has none.
    pub fn standard_minutes(self) -> u32 {
        match self {
            Kind::Disk => 0,
            Kind::Hot => 5,
            Kind::Cpu | Kind::Memory | Kind::Load | Kind::Network => 10,
        }
    }

    /// The most minutes an owner can ask for.
    pub const MOST_MINUTES: u32 = 60;

    /// The most a limit of this kind can be (percent, or degrees).
    pub fn highest(self) -> f64 {
        match self {
            Kind::Hot => 150.0,
            Kind::Load => 10_000.0,
            Kind::Network => 100_000.0,
            Kind::Disk | Kind::Cpu | Kind::Memory => 100.0,
        }
    }
}

/// A warning limit and a critical one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pair {
    pub warning: f64,
    pub critical: f64,
}

/// Every kind, for one machine.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    /// Minutes held before an alert, in the order of [`Kind::ALL`].
    pub minutes: [u32; 6],
    pub disk: Pair,
    pub hot: Pair,
    pub cpu: Pair,
    pub memory: Pair,
    pub load: Pair,
    pub network: Pair,
}

impl Limits {
    pub fn standard() -> Self {
        Self {
            minutes: Kind::ALL.map(Kind::standard_minutes),
            disk: Kind::Disk.standard(),
            hot: Kind::Hot.standard(),
            cpu: Kind::Cpu.standard(),
            memory: Kind::Memory.standard(),
            load: Kind::Load.standard(),
            network: Kind::Network.standard(),
        }
    }

    /// Minutes a reading of this kind is held before it alerts.
    pub fn minutes(&self, kind: Kind) -> u32 {
        self.minutes[Kind::ALL.iter().position(|k| *k == kind).unwrap_or(0)]
    }

    fn set_minutes(&mut self, kind: Kind, minutes: u32) {
        if let Some(at) = Kind::ALL.iter().position(|k| *k == kind) {
            self.minutes[at] = minutes;
        }
    }

    pub fn get(&self, kind: Kind) -> Pair {
        match kind {
            Kind::Disk => self.disk,
            Kind::Hot => self.hot,
            Kind::Cpu => self.cpu,
            Kind::Memory => self.memory,
            Kind::Load => self.load,
            Kind::Network => self.network,
        }
    }

    fn set(&mut self, kind: Kind, pair: Pair) {
        match kind {
            Kind::Disk => self.disk = pair,
            Kind::Hot => self.hot = pair,
            Kind::Cpu => self.cpu = pair,
            Kind::Memory => self.memory = pair,
            Kind::Load => self.load = pair,
            Kind::Network => self.network = pair,
        }
    }
}

/// Whether a pair is allowed: both above nothing, the critical above the
/// warning, and neither past the most for its kind.
pub fn allowed(kind: Kind, pair: Pair) -> bool {
    pair.warning.is_finite()
        && pair.critical.is_finite()
        && pair.warning >= 1.0
        && pair.critical > pair.warning
        && pair.critical <= kind.highest()
}

/// What this machine uses now: the standard limits, with its own on top.
pub fn get(db: &Connection, machine: &str) -> rusqlite::Result<Limits> {
    let mut limits = Limits::standard();
    let mut statement = db.prepare(
        "SELECT kind, warning, critical, minutes FROM machine_limits WHERE machine_id = ?1",
    )?;
    let rows = statement.query_map([machine], |row| {
        Ok((
            row.get::<_, String>(0)?,
            Pair {
                warning: row.get(1)?,
                critical: row.get(2)?,
            },
            row.get::<_, u32>(3)?,
        ))
    })?;
    for row in rows {
        let (word, pair, minutes) = row?;
        if let Some(kind) = Kind::ALL.into_iter().find(|kind| kind.key() == word) {
            if allowed(kind, pair) {
                limits.set(kind, pair);
            }
            if allowed_minutes(kind, minutes) && minutes != 0 {
                limits.set_minutes(kind, minutes);
            }
        }
    }
    Ok(limits)
}

/// Whether a number of minutes is allowed for a kind: nothing for disk use
/// (it alerts at once), otherwise a minute up to an hour.
pub fn allowed_minutes(kind: Kind, minutes: u32) -> bool {
    kind != Kind::Disk && (1..=Kind::MOST_MINUTES).contains(&minutes)
}

/// Keeps a machine's limit of one kind, leaving the minutes as they were. A
/// pair equal to the standard one (and standard minutes) is not kept: the
/// machine follows the standard from then on. Returns whether it was allowed.
pub fn set(db: &Connection, machine: &str, kind: Kind, pair: Pair) -> rusqlite::Result<bool> {
    let minutes: u32 = db
        .query_row(
            "SELECT minutes FROM machine_limits WHERE machine_id = ?1 AND kind = ?2",
            (machine, kind.key()),
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or(0);
    set_with(db, machine, kind, pair, minutes)
}

/// [`set`] with the minutes a reading is held (0 or the standard time for
/// the standard). Returns whether it was allowed.
pub fn set_with(
    db: &Connection,
    machine: &str,
    kind: Kind,
    pair: Pair,
    minutes: u32,
) -> rusqlite::Result<bool> {
    if !allowed(kind, pair) || (minutes != 0 && !allowed_minutes(kind, minutes)) {
        return Ok(false);
    }
    let minutes = if minutes == kind.standard_minutes() {
        0
    } else {
        minutes
    };
    if pair == kind.standard() && minutes == 0 {
        db.execute(
            "DELETE FROM machine_limits WHERE machine_id = ?1 AND kind = ?2",
            (machine, kind.key()),
        )?;
        return Ok(true);
    }
    db.execute(
        "INSERT INTO machine_limits (machine_id, kind, warning, critical, minutes)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (machine_id, kind) DO UPDATE SET warning = ?3, critical = ?4, minutes = ?5",
        (machine, kind.key(), pair.warning, pair.critical, minutes),
    )?;
    Ok(true)
}

/// Whether any machine has a limit of its own.
pub fn any(db: &Connection) -> rusqlite::Result<bool> {
    db.query_row("SELECT EXISTS (SELECT 1 FROM machine_limits)", [], |row| {
        row.get(0)
    })
}

/// Back to the standard limits, all of them.
pub fn reset(db: &Connection, machine: &str) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM machine_limits WHERE machine_id = ?1",
        [machine],
    )?;
    Ok(())
}

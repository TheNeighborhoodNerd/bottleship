//! The facts behind the admin's overview (#323): whether the services
//! answer, the last 30 days of checks, how loaded the home server is, and
//! what happened lately. Plain data, no HTML: the overview on Dashboards
//! draws them now, and the menu's Status count and the board widgets will
//! read the same functions, so two places never disagree about what is
//! down (2026-11-26: the same facts as a menu item or a widget, "is it
//! redundant or customization?"; Decided by Claude: customization, as long
//! as there is one source).

use crate::apps::App;
use crate::machines::{self, Machine, Reading};
use crate::uptime::{self, Monitor};

/// Days in the uptime strip.
pub const DAYS: usize = 30;
/// A day with less of its checks answered than this is a bad one.
pub const GOOD_DAY: f64 = 0.99;
/// A reading older than this isn't how the machine is now, so it isn't shown.
pub const FRESH_SECONDS: i64 = 15 * 60;

/// Whether an address answers, by the uptime checks: its own check if it
/// has one, else those of the same machine and port, where one that doesn't
/// answer counts. `None` when nothing checks it.
pub fn state_of(monitors: &[Monitor], address: &str) -> Option<bool> {
    if let Some(own) = monitors.iter().find(|monitor| monitor.address == address) {
        return own.up;
    }
    let front = uptime::front_page(address)?;
    monitors
        .iter()
        .filter(|monitor| uptime::front_page(&monitor.address).as_ref() == Some(&front))
        .filter_map(|monitor| monitor.up)
        .reduce(|one, other| one && other)
}

/// Whether an app answers: by its public address, else by where Caddy sends
/// its visitors.
pub fn app_state(monitors: &[Monitor], app: &App) -> Option<bool> {
    state_of(monitors, &format!("https://{}", app.address)).or_else(|| {
        (!app.upstream.is_empty())
            .then(|| format!("http://{}", app.upstream))
            .and_then(|upstream| state_of(monitors, &upstream))
    })
}

/// How many of some services a check watches, and how many of those don't
/// answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Reachable {
    pub watched: usize,
    pub down: usize,
}

impl Reachable {
    /// Something watched doesn't answer.
    pub fn trouble(self) -> bool {
        self.down > 0
    }
}

/// Counts what the checks say about some services; those nothing checks
/// don't count.
pub fn reachable(states: &[Option<bool>]) -> Reachable {
    Reachable {
        watched: states.iter().flatten().count(),
        down: states.iter().flatten().filter(|up| !**up).count(),
    }
}

/// Every service's last days in one row, oldest first: each day's share of
/// checks answered, over the services checked that day.
pub fn together(monitors: &[Monitor]) -> Vec<Option<f64>> {
    (0..DAYS)
        .map(|back| DAYS - 1 - back)
        .map(|ago| {
            let shares: Vec<f64> = monitors
                .iter()
                .filter_map(|monitor| {
                    let at = monitor.days.len().checked_sub(ago + 1)?;
                    *monitor.days.get(at)?
                })
                .collect();
            if shares.is_empty() {
                None
            } else {
                Some(shares.iter().sum::<f64>() / shares.len() as f64)
            }
        })
        .collect()
}

/// The checks answered and made over 30 days, for every service together.
pub fn month(monitors: &[Monitor]) -> (i64, i64) {
    monitors.iter().fold((0, 0), |(ups, checks), monitor| {
        (
            ups + monitor.month_counts.0,
            checks + monitor.month_counts.1,
        )
    })
}

/// Days with too few checks answered.
pub fn bad_days(days: &[Option<f64>]) -> usize {
    days.iter().flatten().filter(|day| **day < GOOD_DAY).count()
}

/// How full a machine is, each from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Load {
    pub cpu: f64,
    pub memory: Option<f64>,
    /// The fullest disk.
    pub disk: Option<f64>,
}

/// A share, or `None` when there is nothing to share out.
pub fn share(used: f64, total: f64) -> Option<f64> {
    (total > 0.0).then(|| (used / total).clamp(0.0, 1.0))
}

/// How full the machine of this reading is.
pub fn load(reading: &Reading) -> Load {
    Load {
        cpu: (reading.cpu / 100.0).clamp(0.0, 1.0),
        memory: share(reading.memory_used as f64, reading.memory_total as f64),
        disk: reading
            .disks
            .iter()
            .filter_map(|disk| share(disk.used as f64, disk.total as f64))
            .reduce(f64::max),
    }
}

/// The first machine with a reading since `since`, and that reading.
pub fn first_machine(
    db: &rusqlite::Connection,
    since: i64,
) -> rusqlite::Result<Option<(Machine, Reading)>> {
    for machine in machines::list(db)? {
        if let Some(reading) = machines::latest(db, &machine.id)?.filter(|it| it.at >= since) {
            return Ok(Some((machine, reading)));
        }
    }
    Ok(None)
}

/// Whether any machine is paired at all, read or not.
pub fn any_machine(db: &rusqlite::Connection) -> rusqlite::Result<bool> {
    db.query_row("SELECT EXISTS (SELECT 1 FROM machines)", [], |row| {
        row.get(0)
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn monitor(address: &str, up: Option<bool>, days: Vec<Option<f64>>) -> Monitor {
        Monitor {
            address: address.into(),
            name: address.into(),
            up,
            since: None,
            last_ms: None,
            skip: false,
            on_status: false,
            pending: false,
            day_counts: (0, 0),
            month_counts: (0, 0),
            average_ms: None,
            days,
        }
    }

    #[test]
    fn a_service_finds_its_own_check_and_no_other() {
        let all = [
            monitor("http://192.168.104.5:8096", Some(false), vec![]),
            monitor("https://blog.example.net", Some(true), vec![]),
        ];
        assert_eq!(state_of(&all, "http://192.168.104.5:8096/web"), Some(false));
        assert_eq!(state_of(&all, "https://blog.example.net"), Some(true));
        assert_eq!(state_of(&all, "http://192.168.104.5:8097"), None);
        // Two checks on one port that disagree: not answering.
        let two = [
            monitor("http://192.168.104.6:80/a", Some(true), vec![]),
            monitor("http://192.168.104.6:80/b", Some(false), vec![]),
        ];
        assert_eq!(state_of(&two, "http://192.168.104.6:80"), Some(false));
        assert_eq!(state_of(&two, "http://192.168.104.6:80/a"), Some(true));
    }

    #[test]
    fn only_watched_services_count() {
        assert_eq!(reachable(&[]), Reachable::default());
        let some = reachable(&[Some(true), None, Some(false), Some(true)]);
        assert_eq!(
            some,
            Reachable {
                watched: 3,
                down: 1
            }
        );
        assert!(some.trouble());
        assert!(!reachable(&[Some(true), None]).trouble());
    }

    #[test]
    fn the_days_run_oldest_first_over_the_services_checked() {
        let mut first = vec![None; 90];
        first[89] = Some(1.0);
        let mut second = vec![None; 90];
        second[89] = Some(0.5);
        second[60] = Some(0.25);
        let days = together(&[monitor("a", None, first), monitor("b", None, second)]);
        assert_eq!(days.len(), DAYS);
        assert_eq!(days[29], Some(0.75));
        assert_eq!(days[0], Some(0.25));
        assert_eq!(days[1], None);
        assert!(together(&[]).iter().all(Option::is_none));
        assert_eq!(bad_days(&days), 2);
    }

    #[test]
    fn a_share_needs_something_to_share() {
        assert_eq!(share(1.0, 0.0), None);
        assert_eq!(share(1.0, 4.0), Some(0.25));
        assert_eq!(share(9.0, 4.0), Some(1.0));
    }
}

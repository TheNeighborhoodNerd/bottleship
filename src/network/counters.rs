//! Rates from counters (#590). UniFi says how fast each device is moving
//! bytes; most routers only count them (OpenWrt: bytes so far on the
//! internet line and for each Wi-Fi device). A rate is then two readings
//! apart: the bytes between them, over the seconds between them.
//!
//! The last reading is held in memory only. The first reading after a
//! start, after a gap, or after a counter went back (a reboot, a Wi-Fi
//! device that joined again) gives no rate, rather than a wrong one.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::integrations::devices::{Device, MAX_RATE};

/// Who is asking. Each keeps its own last reading, so the five-minute look
/// always gets the rate over its own five minutes, whatever the open map
/// asked in between.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Asker {
    /// The ordinary look, every [`super::EVERY`].
    Look,
    /// The open map, every few seconds ([`super::live`]).
    Live,
}

impl Asker {
    /// Readings further apart than this are not one stretch of time: the
    /// look twice its interval (one missed answer), the map half a minute.
    fn longest(self) -> Duration {
        match self {
            Asker::Look => super::EVERY * 2 + Duration::from_secs(60),
            Asker::Live => Duration::from_secs(30),
        }
    }
}

/// Readings closer than this give no rate: too few bytes to say anything.
const SHORTEST: Duration = Duration::from_secs(1);
/// A reading nobody followed up is forgotten after this long.
const FORGET: Duration = Duration::from_secs(3600);

#[derive(Debug, Clone, Copy)]
struct Reading {
    at: Instant,
    down: Option<i64>,
    up: Option<i64>,
}

/// The last reading of each device, by who asked, the source's connection
/// and the hardware address.
#[derive(Debug, Default)]
pub struct Readings(BTreeMap<(Asker, i64, String), Reading>);

static LAST: Mutex<Readings> = Mutex::new(Readings(BTreeMap::new()));

/// Bytes a second between two counter values, when they make sense.
fn rate(before: Option<i64>, now: Option<i64>, seconds: f64) -> Option<i64> {
    let moved = now?.checked_sub(before?)?;
    if moved < 0 {
        return None;
    }
    let rate = (moved as f64 / seconds).round();
    (rate <= MAX_RATE as f64).then_some(rate as i64)
}

impl Readings {
    /// Gives each counted device its rate since this asker's last reading
    /// of the same source, and remembers this reading. A rate the source
    /// said itself is left alone.
    pub fn settle(&mut self, asker: Asker, source: i64, devices: &mut [Device], at: Instant) {
        self.0
            .retain(|_, reading| at.saturating_duration_since(reading.at) < FORGET);
        for device in devices {
            let (down, up) = (device.now.down_total, device.now.up_total);
            if down.is_none() && up.is_none() {
                continue;
            }
            let reading = Reading { at, down, up };
            let before = self
                .0
                .insert((asker, source, device.mac.clone()), reading)
                .filter(|before| {
                    let apart = at.saturating_duration_since(before.at);
                    apart >= SHORTEST && apart <= asker.longest()
                });
            let Some(before) = before else {
                continue;
            };
            let seconds = at.saturating_duration_since(before.at).as_secs_f64();
            device.now.down = device.now.down.or(rate(before.down, down, seconds));
            device.now.up = device.now.up.or(rate(before.up, up, seconds));
        }
    }
}

/// [`Readings::settle`] on the program's own readings, now.
pub fn settle(asker: Asker, source: i64, devices: &mut [Device]) {
    let mut last = LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    last.settle(asker, source, devices, Instant::now());
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    use crate::integrations::devices::Now;

    fn counted(mac: &str, down: Option<i64>, up: Option<i64>) -> Device {
        Device {
            mac: mac.to_string(),
            name: None,
            ips: Vec::new(),
            kind: None,
            uplink: None,
            signal: None,
            maker: None,
            name_from: None,
            seen_ago: Some(0),
            announced: Vec::new(),
            now: Now {
                down_total: down,
                up_total: up,
                ..Default::default()
            },
        }
    }

    const TV: &str = "02:00:00:00:00:01";

    fn rates(devices: &[Device]) -> (Option<i64>, Option<i64>) {
        (devices[0].now.down, devices[0].now.up)
    }

    #[test]
    fn a_rate_is_the_bytes_between_two_readings_over_the_seconds_between_them() {
        let mut last = Readings::default();
        let start = Instant::now();
        let mut first = vec![counted(TV, Some(1_000_000), Some(50_000))];
        last.settle(Asker::Live, 7, &mut first, start);
        // One reading says nothing yet.
        assert_eq!(rates(&first), (None, None));
        let mut second = vec![counted(TV, Some(1_600_000), Some(53_000))];
        last.settle(Asker::Live, 7, &mut second, start + Duration::from_secs(3));
        assert_eq!(rates(&second), (Some(200_000), Some(1_000)));
        // Half a counter is half a rate.
        let mut third = vec![counted(TV, Some(1_600_000), None)];
        last.settle(Asker::Live, 7, &mut third, start + Duration::from_secs(6));
        assert_eq!(rates(&third), (Some(0), None));
    }

    #[test]
    fn a_counter_that_went_back_or_a_long_gap_gives_no_rate() {
        let mut last = Readings::default();
        let start = Instant::now();
        let read = |last: &mut Readings, total: i64, after: u64| {
            let mut devices = vec![counted(TV, Some(total), Some(total))];
            last.settle(
                Asker::Live,
                7,
                &mut devices,
                start + Duration::from_secs(after),
            );
            rates(&devices)
        };
        assert_eq!(read(&mut last, 9_000, 0), (None, None));
        // The router started again: its counters began at nothing.
        assert_eq!(read(&mut last, 300, 3), (None, None));
        assert_eq!(read(&mut last, 900, 6), (Some(200), Some(200)));
        // Nobody had the map open for ten minutes.
        assert_eq!(read(&mut last, 5_000_000, 606), (None, None));
        assert_eq!(read(&mut last, 5_000_300, 609), (Some(100), Some(100)));
        // Two readings in the same moment.
        assert_eq!(read(&mut last, 5_000_900, 609), (None, None));
    }

    #[test]
    fn each_asker_and_each_source_keeps_its_own_reading() {
        let mut last = Readings::default();
        let start = Instant::now();
        let read = |last: &mut Readings, asker, source, total: i64, after: u64| {
            let mut devices = vec![counted(TV, Some(total), None)];
            last.settle(
                asker,
                source,
                &mut devices,
                start + Duration::from_secs(after),
            );
            devices[0].now.down
        };
        assert_eq!(read(&mut last, Asker::Look, 7, 0, 0), None);
        assert_eq!(read(&mut last, Asker::Live, 7, 30_000, 100), None);
        assert_eq!(read(&mut last, Asker::Live, 7, 33_000, 103), Some(1_000));
        // Another router with the same device counts for itself.
        assert_eq!(read(&mut last, Asker::Live, 8, 99, 104), None);
        // The look gets its own five minutes, not the map's three seconds.
        assert_eq!(read(&mut last, Asker::Look, 7, 300_000, 300), Some(1_000));
    }

    #[test]
    fn a_rate_the_source_says_itself_is_kept() {
        let mut last = Readings::default();
        let start = Instant::now();
        let mut first = vec![counted(TV, Some(0), Some(0))];
        last.settle(Asker::Live, 7, &mut first, start);
        let mut second = vec![counted(TV, Some(9_000), Some(9_000))];
        second[0].now.down = Some(42);
        last.settle(Asker::Live, 7, &mut second, start + Duration::from_secs(3));
        assert_eq!(rates(&second), (Some(42), Some(3_000)));
    }
}

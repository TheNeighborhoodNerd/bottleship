//! Live traffic for the drawn map (Network plan, 2026-12-12): what each
//! device is moving right now, read straight from the sources that say.
//!
//! The ordinary look (every five minutes, [`super::EVERY`]) keeps devices
//! and their newest report. A moving picture of traffic needs numbers every
//! few seconds, so the map asks here while an admin has it open with
//! "Show internet traffic" on. Nothing read here is written down: the
//! answer goes to the page and nowhere else.
//!
//! Care for the routers: one read at a time for the whole program, an answer
//! shared for a few seconds however many pages ask, and no source that signs
//! in afresh on every read (a login each few seconds can lock an account).

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use crate::connections::Connections;
use crate::db::Db;
use crate::integrations::devices::Device;
use crate::integrations::{self, SignIn};

/// Each device's rates now, by hardware address: `(down, up)` in bytes a
/// second, from the link the source reports for it.
pub type Rates = BTreeMap<String, (i64, i64)>;

/// An answer is shared for this long.
pub const FRESH: Duration = Duration::from_secs(3);

/// The newest answer, and when it was read. Held while a read is under way,
/// so a second page waits for the first one's answer instead of asking again.
static LAST: tokio::sync::Mutex<Option<(Instant, Rates)>> = tokio::sync::Mutex::const_new(None);

/// The rates in a source's devices: only those it gives a rate for, and a
/// missing half as nothing (some say only one direction).
pub fn rates_of(devices: &[Device]) -> Rates {
    devices
        .iter()
        .filter(|device| device.now.down.is_some() || device.now.up.is_some())
        .map(|device| {
            (
                device.mac.clone(),
                (
                    device.now.down.unwrap_or(0).max(0),
                    device.now.up.unwrap_or(0).max(0),
                ),
            )
        })
        .collect()
}

/// What the open map remembers about one connection between two looks, in
/// memory only.
#[derive(Default)]
pub struct Held {
    /// Its sign-in (see [`integrations::run_again`]).
    kept: Option<integrations::Kept>,
    /// The reads (by their place in the lean list) that a fresh sign-in was
    /// not given: the key lacks a right. Left out for a while, so the rest
    /// keeps one session and still gives rates.
    lacking: std::collections::BTreeSet<usize>,
    lacking_since: Option<Instant>,
    /// Not asked again before this: nothing answered, even freshly signed in.
    wait_until: Option<Instant>,
    /// The log already says what is skipped.
    said: bool,
    used: Option<Instant>,
}

/// A connection that answers nothing is asked again after this long, not
/// every few seconds.
const WAIT: Duration = Duration::from_secs(60);
/// Reads the key was refused are tried again after this long.
const TRY_LACKING_AFTER: Duration = Duration::from_secs(600);
/// What is remembered about a connection nobody asked for this long is
/// forgotten (it was removed, or the map was closed).
const FORGET_AFTER: Duration = Duration::from_secs(900);

impl Held {
    /// One look for the open map: the devices of `lean` (see
    /// [`for_rates`]), or nothing when the connection is being left alone
    /// or didn't answer. `name` is only for the log.
    pub async fn look(
        &mut self,
        name: &str,
        lean: &integrations::Integration,
        target: &crate::widgets::apps::Target,
        key: Option<&str>,
        at: i64,
        now: Instant,
    ) -> Option<Vec<Device>> {
        self.used = Some(now);
        if self.wait_until.is_some_and(|until| now < until) {
            return None;
        }
        self.wait_until = None;
        if self
            .lacking_since
            .is_some_and(|since| now.duration_since(since) >= TRY_LACKING_AFTER)
        {
            self.lacking.clear();
            self.lacking_since = None;
        }
        // The lean list without what the key may not read, and where each
        // of its reads stood.
        let places: Vec<usize> = (0..lean.reads.len())
            .filter(|place| !self.lacking.contains(place))
            .collect();
        let mut asked = lean.clone();
        let mut place = 0;
        asked.reads.retain(|_| {
            place += 1;
            !self.lacking.contains(&(place - 1))
        });
        let reused = self.kept.as_ref().is_some_and(integrations::Kept::fresh);
        let found = integrations::run_again(&asked, target, key, at, &mut self.kept).await;
        let skipped: Vec<usize> = match &found {
            Ok(found) => found
                .skipped
                .iter()
                .filter_map(|at| places.get(*at).copied())
                .collect(),
            Err(_) => places.clone(),
        };
        if skipped.is_empty() {
            if self.lacking.is_empty() {
                self.said = false;
            }
            return found.ok().map(|found| found.devices);
        }
        // Something gave nothing. With a session from before, that session
        // may have ended (the app restarted): the next look signs in
        // afresh, and nothing is concluded. Freshly signed in, the key may
        // not read it.
        self.kept = None;
        if !reused {
            if !self.said {
                self.said = true;
                eprintln!(
                    "network map: {name} gave nothing for {} of {} live reads; left out for now",
                    skipped.len(),
                    lean.reads.len()
                );
            }
            self.lacking.extend(skipped);
            self.lacking_since = Some(now);
            if self.lacking.len() >= lean.reads.len() {
                self.lacking.clear();
                self.lacking_since = None;
                self.wait_until = Some(now + WAIT);
            }
        }
        found.ok().map(|found| found.devices)
    }

    /// Whether the open map is leaving this connection alone for now.
    pub fn waits(&self) -> bool {
        self.wait_until.is_some()
    }
}

/// What is held for each connection. Only touched while [`LAST`] is held.
static HELD: std::sync::Mutex<BTreeMap<i64, Held>> = std::sync::Mutex::new(BTreeMap::new());

fn held() -> std::sync::MutexGuard<'static, BTreeMap<i64, Held>> {
    HELD.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Whether an integration is worth asking this often: it makes devices, says
/// a rate for them (or counts their bytes), and doesn't sign in on every
/// read. A sign-in that needs no signing out is kept from one read to the
/// next; one that does would be made afresh every few seconds.
pub fn fast_enough(integration: &integrations::Integration) -> bool {
    !matches!(
        integration.sign_in,
        SignIn::Login {
            sign_out: Some(_),
            ..
        }
    ) && integration.reads.iter().any(gives_a_rate)
}

/// Whether a read says how much a device is moving, as a rate or a count.
fn gives_a_rate(read: &integrations::Read) -> bool {
    read.devices.as_ref().is_some_and(|shape| {
        let now = &shape.now;
        [&now.down, &now.up, &now.down_total, &now.up_total]
            .into_iter()
            .any(Option::is_some)
    })
}

/// The integration with only the reads the open map needs: those that give
/// a rate, and the one that says which device the app's own router is (its
/// counters hang on it). Names, leases and the like are left to the
/// five-minute look: a home router is asked as little as possible every few
/// seconds.
pub fn for_rates(integration: &integrations::Integration) -> integrations::Integration {
    let mut lean = integration.clone();
    lean.reads.retain(|read| {
        gives_a_rate(read)
            || read
                .devices
                .as_ref()
                .is_some_and(|shape| shape.own_ports || shape.maybe_own_ports)
    });
    lean
}

/// The rates now, from every source that gives them. Sources that fail say
/// nothing (the map keeps the numbers it has); the ordinary look reports
/// their problems.
pub async fn now(connections: &Connections, db: &Db) -> Rates {
    // The machines that read switches are asked for the ports' counters
    // while this is called.
    super::switches::want(crate::web::now());
    let mut last = LAST.lock().await;
    if let Some((at, rates)) = last.as_ref()
        && at.elapsed() < FRESH
    {
        return rates.clone();
    }
    let mut all = Rates::new();
    let list = match connections.list().await {
        Ok(list) => list,
        Err(error) => {
            crate::web::log_problem(&error);
            return all;
        }
    };
    let at = crate::web::now();
    for connection in list {
        let kind = connection.kind.clone();
        let integration = match db
            .read(move |db| integrations::registry::find(db, &kind))
            .await
        {
            Ok(Some(integration)) if fast_enough(&integration) => for_rates(&integration),
            Ok(_) => continue,
            Err(error) => {
                crate::web::log_problem(&error);
                continue;
            }
        };
        let Ok(Some((target, Ok(secret)))) = connections.target(connection.id).await else {
            continue;
        };
        let mut mine = held().remove(&connection.id).unwrap_or_default();
        let found = mine
            .look(
                &connection.name,
                &integration,
                &target,
                secret.as_deref(),
                at,
                Instant::now(),
            )
            .await;
        held().insert(connection.id, mine);
        if let Some(mut found) = found {
            // A source that only counts bytes: the rate since the map last asked.
            super::counters::settle(super::counters::Asker::Live, connection.id, &mut found);
            all.extend(rates_of(&found));
        }
    }
    // The rate at the switch port, for a device alone on one: only where no
    // source said a rate for the device itself.
    match db
        .read(move |db| super::switches::alone_on_ports(db, at))
        .await
    {
        Ok(alone) => {
            for (mac, rate) in super::switches::port_rates(&alone, at) {
                all.entry(mac).or_insert(rate);
            }
        }
        Err(error) => crate::web::log_problem(&error),
    }
    // A connection nobody asked for a while (removed, or the map closed) is
    // forgotten, its sign-in with it.
    let now = Instant::now();
    held().retain(|_, held| {
        held.used
            .is_some_and(|used| now.duration_since(used) < FORGET_AFTER)
    });
    *last = Some((Instant::now(), all.clone()));
    all
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn device(mac: &str, down: Option<i64>, up: Option<i64>) -> Device {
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
            now: crate::integrations::devices::Now {
                down,
                up,
                ..Default::default()
            },
        }
    }

    #[test]
    fn only_devices_with_a_rate_are_listed_and_half_a_rate_is_the_other_half_nothing() {
        let found = vec![
            device("02:00:00:00:00:01", Some(900), Some(100)),
            device("02:00:00:00:00:02", None, None),
            device("02:00:00:00:00:03", Some(50), None),
            device("02:00:00:00:00:04", Some(-5), Some(7)),
        ];
        let rates = rates_of(&found);
        assert_eq!(rates.len(), 3);
        assert_eq!(rates["02:00:00:00:00:01"], (900, 100));
        assert_eq!(rates["02:00:00:00:00:03"], (50, 0));
        // A counter that went backwards (a reboot) is never a negative rate.
        assert_eq!(rates["02:00:00:00:00:04"], (0, 7));
        assert!(!rates.contains_key("02:00:00:00:00:02"));
    }

    #[test]
    fn the_unifi_console_is_asked_often_and_the_controller_that_signs_in_each_time_is_not() {
        let read = |key: &str| integrations::built_in(key).unwrap();
        assert!(fast_enough(&read("unifi-os")));
        assert!(!fast_enough(&read("unifi")));
        assert!(!fast_enough(&read("pihole")));
    }
}

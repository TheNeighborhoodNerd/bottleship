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

/// Whether an integration is worth asking this often: it makes devices, says
/// a rate for them, and doesn't sign in on every read.
pub fn fast_enough(integration: &integrations::Integration) -> bool {
    !matches!(integration.sign_in, SignIn::Login { .. })
        && integration.reads.iter().any(|read| {
            read.devices
                .as_ref()
                .is_some_and(|shape| shape.now.down.is_some() || shape.now.up.is_some())
        })
}

/// The rates now, from every source that gives them. Sources that fail say
/// nothing (the map keeps the numbers it has); the ordinary look reports
/// their problems.
pub async fn now(connections: &Connections, db: &Db) -> Rates {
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
            Ok(Some(integration)) if fast_enough(&integration) => integration,
            Ok(_) => continue,
            Err(error) => {
                crate::web::log_problem(&error);
                continue;
            }
        };
        let Ok(Some((target, Ok(secret)))) = connections.target(connection.id).await else {
            continue;
        };
        if let Ok(found) =
            integrations::run_all(&integration, &target, secret.as_deref(), at, None).await
        {
            all.extend(rates_of(&found.devices));
        }
    }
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

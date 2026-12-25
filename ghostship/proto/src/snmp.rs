//! Which device is on which port of a switch, read over SNMP (the Scanopy
//! port, S2).
//!
//! With `snmp` in the host's own `GHOSTSHIP_ALLOW` and the switches in its
//! own `GHOSTSHIP_SNMP`, Ghostship reads each switch's names, its bridge
//! table (which hardware address was learned on which port) and its LLDP
//! neighbours, and sends only what is below: short plain names and hardware
//! addresses. The community (the read password) is never sent, and nothing
//! is ever written to a switch.
//!
//! Asked for only of a Ghostship whose Hello lists [`FEATURE_SNMP`]: an
//! unknown message ends an older peer's connection.

use serde::{Deserialize, Serialize};

pub const FEATURE_SNMP: &str = "snmp";
/// The most switches in one report (and in `GHOSTSHIP_SNMP`).
pub const MAX_SWITCHES: usize = 8;
/// The most ports kept for one switch.
pub const MAX_PORTS: usize = 128;
/// The most hardware addresses kept for one port.
pub const MAX_MACS: usize = 64;
/// The longest name kept.
pub const MAX_TEXT: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnmpAsk {
    pub id: u64,
    pub at: i64,
}

/// What the switches said, as of the ask, and the switches that gave
/// trouble (S6).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnmpReport {
    pub id: u64,
    pub at: i64,
    pub switches: Vec<Switch>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<SwitchProblem>,
}

/// Why a switch could not be read: no answer at all.
pub const NO_ANSWER: &str = "no_answer";
/// It answered with an error, or with something Ghostship can't use.
pub const ERROR: &str = "error";
/// It took longer than Ghostship waits.
pub const SLOW: &str = "slow";
/// It answered, but its table of which address is on which port is empty.
pub const EMPTY: &str = "empty";
/// Every reason; Bottleship turns each into words and one fix.
pub const REASONS: [&str; 4] = [NO_ANSWER, ERROR, SLOW, EMPTY];

/// A switch that could not be read, and why (one of [`REASONS`]). The switch
/// is the name the host gave it, else its address.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SwitchProblem {
    pub switch: String,
    pub reason: String,
}

/// A problem fit to send or keep: a plain name, and a reason Bottleship knows.
pub fn checked_problem(problem: &SwitchProblem) -> Option<SwitchProblem> {
    REASONS.contains(&problem.reason.as_str()).then_some(())?;
    Some(SwitchProblem {
        switch: crate::lldp::plain(&problem.switch)?,
        reason: problem.reason.clone(),
    })
}

/// One switch: the name the host gave it (or the switch's own), and its
/// ports that have something on them.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Switch {
    pub name: String,
    pub ports: Vec<SwitchPort>,
}

/// One port: its name, the switch it leads to when LLDP heard one (so the
/// hardware addresses behind it are not on this port, only beyond it), and
/// the hardware addresses the switch learned there (lowercase, colon
/// separated).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SwitchPort {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub neighbour: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub macs: Vec<String>,
}

/// A switch fit to send or keep: a plain name, at most [`MAX_PORTS`] ports
/// with a plain name each and something on them, at most [`MAX_MACS`]
/// distinct real hardware addresses each (never a broadcast or multicast
/// one). `None` when the name is not plain.
pub fn checked(switch: &Switch) -> Option<Switch> {
    let name = crate::lldp::plain(&switch.name)?;
    let ports = switch
        .ports
        .iter()
        .filter_map(|port| {
            let name = crate::lldp::plain(&port.name)?;
            let neighbour = port.neighbour.as_deref().and_then(crate::lldp::plain);
            let mut macs: Vec<String> = Vec::new();
            for mac in port.macs.iter().filter_map(|mac| crate::lldp::mac(mac)) {
                if !is_unicast(&mac) || macs.contains(&mac) {
                    continue;
                }
                if macs.len() >= MAX_MACS {
                    break;
                }
                macs.push(mac);
            }
            (neighbour.is_some() || !macs.is_empty()).then_some(SwitchPort {
                name,
                neighbour,
                macs,
            })
        })
        .take(MAX_PORTS)
        .collect();
    Some(Switch { name, ports })
}

/// A Ghostship that lists this in its Hello can be asked for the bytes its
/// switches counted on each port ([`SnmpCountersAsk`]). Not an allow word:
/// the host's `snmp` covers it, and nothing more is read than the switches
/// in the host's own `GHOSTSHIP_SNMP`.
pub const FEATURE_SNMP_COUNTERS: &str = "snmp_counters";

/// Asks for the bytes counted on each port now, for the rate at the switch
/// port while someone looks at the map. Ghostship answers at its own pace
/// (see `ghostship/src/snmp.rs`), whatever it is asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnmpCountersAsk {
    pub id: u64,
    pub at: i64,
}

/// The bytes each switch counted, as of the ask.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnmpCounters {
    pub id: u64,
    pub at: i64,
    pub switches: Vec<SwitchCounters>,
}

/// One switch's counters, and when it gave them: milliseconds on
/// Ghostship's own steady clock (it only ever goes forward while Ghostship
/// runs), so the time between two readings doesn't depend on how long the
/// answer travelled.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SwitchCounters {
    pub name: String,
    pub ms: u64,
    pub ports: Vec<PortCounters>,
}

/// One port, by the same name as in [`SwitchPort`]: the bytes the switch
/// received on it (`rx`: what the device there sent) and sent out of it
/// (`tx`: what the device there got), and the port's speed in megabits a
/// second when the switch says it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortCounters {
    pub name: String,
    pub rx: u64,
    pub tx: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<u32>,
}

/// Counters fit to send or keep: a plain switch name, at most [`MAX_PORTS`]
/// ports, each with a plain name that no earlier port has. What is over is
/// dropped. `None` when the switch's name is not plain.
pub fn checked_counters(switch: &SwitchCounters) -> Option<SwitchCounters> {
    let name = crate::lldp::plain(&switch.name)?;
    let mut ports: Vec<PortCounters> = Vec::new();
    for port in &switch.ports {
        if ports.len() >= MAX_PORTS {
            break;
        }
        let Some(port_name) = crate::lldp::plain(&port.name) else {
            continue;
        };
        if ports.iter().any(|seen| seen.name == port_name) {
            continue;
        }
        ports.push(PortCounters {
            name: port_name,
            rx: port.rx,
            tx: port.tx,
            speed: port.speed,
        });
    }
    Some(SwitchCounters {
        name,
        ms: switch.ms,
        ports,
    })
}

/// Whether `aa:bb:...` is one device's address: not a group address (the
/// lowest bit of its first byte) and not all zeros.
pub fn is_unicast(mac: &str) -> bool {
    mac != "00:00:00:00:00:00"
        && u8::from_str_radix(mac.get(..2).unwrap_or("01"), 16).is_ok_and(|first| first & 1 == 0)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    fn port(name: &str, neighbour: Option<&str>, macs: &[&str]) -> SwitchPort {
        SwitchPort {
            name: name.into(),
            neighbour: neighbour.map(Into::into),
            macs: macs.iter().map(|mac| (*mac).to_string()).collect(),
        }
    }

    #[test]
    fn counters_are_cut_to_plain_names_and_the_port_limit() {
        let counted = |name: &str| PortCounters {
            name: name.into(),
            rx: 1,
            tx: 2,
            speed: Some(1000),
        };
        let mut ports = vec![
            counted("ge-0/0/1"),
            counted("ge-0/0/1"),
            counted("bad\u{7}name"),
        ];
        ports.extend((0..MAX_PORTS + 5).map(|n| counted(&format!("Port {n}"))));
        let kept = checked_counters(&SwitchCounters {
            name: " core ".into(),
            ms: 5,
            ports,
        })
        .unwrap();
        assert_eq!(kept.name, "core");
        assert_eq!(kept.ports.len(), MAX_PORTS);
        assert_eq!(kept.ports[1].name, "Port 0");
        let unnamed = SwitchCounters {
            name: "\u{1}".into(),
            ..Default::default()
        };
        assert!(checked_counters(&unnamed).is_none());
        // An answer without a speed, as a switch that doesn't say it gives.
        let read: PortCounters = serde_json::from_str(r#"{"name":"1","rx":3,"tx":4}"#).unwrap();
        assert_eq!(read.speed, None);
    }

    #[test]
    fn only_plain_names_and_real_addresses_are_kept() {
        let odd = Switch {
            name: " core-switch ".into(),
            ports: vec![
                port(
                    "Port 7",
                    None,
                    &[
                        "AA-BB-CC-00-00-01",
                        "aa:bb:cc:00:00:01",
                        "ff:ff:ff:ff:ff:ff",
                        "01:00:5e:00:00:01",
                        "00:00:00:00:00:00",
                        "not a mac",
                    ],
                ),
                // Nothing on it: dropped.
                port("Port 8", None, &[]),
                // A neighbour alone is worth keeping.
                port("Port 9", Some("other-switch"), &[]),
                // A name that isn't plain: dropped, never cut.
                port("<b>\u{1b}", None, &["aa:bb:cc:00:00:02"]),
            ],
        };
        let kept = checked(&odd).unwrap();
        assert_eq!(kept.name, "core-switch");
        assert_eq!(kept.ports.len(), 2);
        assert_eq!(kept.ports[0].macs, ["aa:bb:cc:00:00:01"]);
        assert_eq!(kept.ports[1].neighbour.as_deref(), Some("other-switch"));
        assert!(checked(&Switch::default()).is_none());
    }

    #[test]
    fn only_a_known_reason_with_a_plain_switch_is_kept() {
        let problem = |switch: &str, reason: &str| SwitchProblem {
            switch: switch.into(),
            reason: reason.into(),
        };
        for reason in REASONS {
            assert!(
                checked_problem(&problem("core", reason)).is_some(),
                "{reason}"
            );
        }
        assert!(checked_problem(&problem("core", "<b>nope</b>")).is_none());
        assert!(checked_problem(&problem("core\n", "slow")).is_some());
        assert!(checked_problem(&problem("<b>\u{1b}", "slow")).is_none());
        assert!(checked_problem(&problem(" ", "slow")).is_none());
    }

    #[test]
    fn the_counts_are_capped() {
        let macs: Vec<String> = (0..200)
            .map(|n| format!("02:00:00:00:{:02x}:{:02x}", n / 256, n % 256))
            .collect();
        let many = Switch {
            name: "big".into(),
            ports: (0..300)
                .map(|n| SwitchPort {
                    name: format!("p{n}"),
                    neighbour: None,
                    macs: macs.clone(),
                })
                .collect(),
        };
        let kept = checked(&many).unwrap();
        assert_eq!(kept.ports.len(), MAX_PORTS);
        assert!(kept.ports.iter().all(|port| port.macs.len() == MAX_MACS));
    }
}

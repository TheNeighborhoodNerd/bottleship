//! The virtual machines on a libvirt host, listed read only (the Scanopy
//! port, S4).
//!
//! Asked for only of a Ghostship whose Hello lists [`FEATURE_VMS`]: an
//! unknown message ends an older peer's connection. Follows Scanopy's libvirt
//! reading (`daemon/discovery/integration/libvirt` and `.../hypervisor`,
//! <https://github.com/scanopy/scanopy>, AGPL-3.0-only, the same licence as
//! this crate). Unlike it, Ghostship talks libvirt's own protocol over the
//! host's read-only Unix socket (no SSH, no `virsh`), asks only for what a
//! read-only connection may see, and sends only short checked text.
//!
//! Nothing here starts, stops or changes a machine: the report is a list.
//! libvirt refuses a read-only connection every question about a machine's
//! addresses (and its guest agent), so none are sent: Bottleship finds a
//! machine's address by its network cards' hardware addresses among the
//! devices it already knows.

use serde::{Deserialize, Serialize};

pub const FEATURE_VMS: &str = "vms";
/// The most machines in one report.
pub const MAX_VMS: usize = 200;
/// The longest name kept, in characters.
pub const MAX_TEXT: usize = 64;
/// The most network cards kept for one machine.
pub const MAX_MACS: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VmsAsk {
    pub id: u64,
    pub at: i64,
}

/// What the host's libvirt listed, as of the ask.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VmsReport {
    pub id: u64,
    pub at: i64,
    pub vms: Vec<Vm>,
}

/// What libvirt says a machine is doing (`virDomainState`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VmState {
    Running,
    Paused,
    ShuttingDown,
    /// Shut off: defined, not running.
    Stopped,
    Crashed,
    /// Asleep through the guest's own power management.
    Suspended,
    #[default]
    Unknown,
}

impl VmState {
    /// From libvirt's `virDomainState` number: blocked counts as running,
    /// anything it doesn't list is unknown.
    pub fn from_libvirt(code: i32) -> Self {
        match code {
            1 | 2 => Self::Running,
            3 => Self::Paused,
            4 => Self::ShuttingDown,
            5 => Self::Stopped,
            6 => Self::Crashed,
            7 => Self::Suspended,
            _ => Self::Unknown,
        }
    }

    /// Whether it is up (running, or only blocked on something).
    pub fn up(self) -> bool {
        matches!(self, Self::Running)
    }
}

/// One virtual machine.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vm {
    /// Its name in libvirt, unique on the host.
    pub name: String,
    pub state: VmState,
    /// Virtual processors it is set to have.
    pub cpus: u32,
    /// Memory it is set to have, in MiB.
    pub memory_mib: u64,
    /// Its network cards' hardware addresses (lowercase, colon-separated).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub macs: Vec<String>,
}

/// A name fit to send and show: trimmed, 1 to [`MAX_TEXT`] characters, no
/// control characters. Anything else is dropped, never cut.
pub fn text(name: &str) -> Option<String> {
    let name = name.trim();
    (!name.is_empty() && name.chars().count() <= MAX_TEXT && !name.chars().any(char::is_control))
        .then(|| name.to_string())
}

/// A machine fit to send or keep: a checked name, and its hardware
/// addresses checked, de-duplicated and cut to [`MAX_MACS`].
pub fn checked(vm: &Vm) -> Option<Vm> {
    let mut macs: Vec<String> = Vec::new();
    for mac in vm.macs.iter().filter_map(|mac| crate::lldp::mac(mac)) {
        if !macs.contains(&mac) && macs.len() < MAX_MACS {
            macs.push(mac);
        }
    }
    Some(Vm {
        name: text(&vm.name)?,
        state: vm.state,
        cpus: vm.cpus.min(4096),
        memory_mib: vm.memory_mib.min(64 * 1024 * 1024),
        macs,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn libvirts_state_numbers_become_plain_words() {
        assert_eq!(VmState::from_libvirt(1), VmState::Running);
        assert_eq!(VmState::from_libvirt(2), VmState::Running);
        assert_eq!(VmState::from_libvirt(3), VmState::Paused);
        assert_eq!(VmState::from_libvirt(4), VmState::ShuttingDown);
        assert_eq!(VmState::from_libvirt(5), VmState::Stopped);
        assert_eq!(VmState::from_libvirt(6), VmState::Crashed);
        assert_eq!(VmState::from_libvirt(7), VmState::Suspended);
        assert_eq!(VmState::from_libvirt(0), VmState::Unknown);
        assert_eq!(VmState::from_libvirt(99), VmState::Unknown);
        assert_eq!(VmState::from_libvirt(-1), VmState::Unknown);
        assert!(VmState::Running.up() && !VmState::Paused.up() && !VmState::Stopped.up());
    }

    #[test]
    fn names_are_short_and_have_no_control_characters() {
        assert_eq!(text("  web-1 ").as_deref(), Some("web-1"));
        assert_eq!(text("Küche 2").as_deref(), Some("Küche 2"));
        assert_eq!(text(" "), None);
        assert_eq!(text("a\nb"), None);
        assert_eq!(text("a\u{1b}[31m"), None);
        assert_eq!(text(&"x".repeat(65)), None);
        assert!(text(&"x".repeat(64)).is_some());
    }

    #[test]
    fn a_machine_is_checked_before_it_is_sent_or_kept() {
        let odd = Vm {
            name: " db ".into(),
            state: VmState::Running,
            cpus: u32::MAX,
            memory_mib: u64::MAX,
            macs: vec![
                "52:54:00:AA:BB:CC".into(),
                "52-54-00-aa-bb-cc".into(),
                "nonsense".into(),
            ],
        };
        let kept = checked(&odd).unwrap();
        assert_eq!(kept.name, "db");
        assert_eq!(kept.macs, vec!["52:54:00:aa:bb:cc".to_string()]);
        assert!(kept.cpus <= 4096 && kept.memory_mib <= 64 * 1024 * 1024);
        assert_eq!(
            checked(&Vm {
                name: "bad\u{7}".into(),
                ..Vm::default()
            }),
            None
        );
    }

    #[test]
    fn a_report_reads_back_and_refuses_extra_fields() {
        let report = VmsReport {
            id: 5,
            at: 100,
            vms: vec![Vm {
                name: "web".into(),
                state: VmState::Stopped,
                cpus: 2,
                memory_mib: 256,
                ..Vm::default()
            }],
        };
        let json = serde_json::to_string(&report).unwrap();
        assert!(json.contains("\"stopped\""), "{json}");
        assert!(!json.contains("macs"), "empty lists are left out: {json}");
        assert_eq!(serde_json::from_str::<VmsReport>(&json).unwrap(), report);
        assert!(
            serde_json::from_str::<VmsReport>(r#"{"id":1,"at":1,"vms":[],"extra":1}"#).is_err()
        );
    }
}

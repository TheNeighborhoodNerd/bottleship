//! Host watch (step 51c, f149): what Ghostship reads about the machine
//! itself, for Bottleship to compare with what it knew: listening ports,
//! containers given dangerous rights, file fingerprints, failed SSH logins.
//! Ghostship only reads; Bottleship decides what is worth a warning.
//!
//! Sent only in answer to [`HostWatchRequest`], which Bottleship sends only
//! to a Ghostship whose Hello lists [`crate::inventory::FEATURE_HOSTWATCH`]
//! and whose host allows `hostwatch`.

use serde::{Deserialize, Serialize};

pub const MAX_LISTENING: usize = 256;
pub const MAX_RISKS: usize = 200;
pub const MAX_FILES: usize = 200;
pub const MAX_SOURCES: usize = 5;
/// The most JSON in a report (the rest of [`crate::MAX_MESSAGE`] is the
/// envelope's).
pub const REPORT_BUDGET: usize = 56 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostWatchRequest {
    pub id: u64,
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct HostWatchReport {
    pub id: u64,
    pub at: i64,
    /// TCP ports listening on the machine; `None` when Ghostship can't see
    /// the machine's own network (it isn't on the host's network).
    pub listening: Option<Vec<Listening>>,
    /// `None` when the container list couldn't be read.
    pub containers: Option<Vec<Risk>>,
    /// `None` when the files couldn't be fingerprinted.
    pub files: Option<Vec<WatchedFile>>,
    pub ssh: Option<SshFailures>,
    /// Something was left out (a cap, or to fit): Bottleship then clears
    /// nothing and says no file is gone, as it can't tell.
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Listening {
    /// `tcp` or `tcp6`.
    pub protocol: String,
    pub address: String,
    pub port: u16,
}

impl Listening {
    /// How Bottleship names it: `tcp 0.0.0.0:22`.
    pub fn key(&self) -> String {
        if self.address.contains(':') {
            format!("{} [{}]:{}", self.protocol, self.address, self.port)
        } else {
            format!("{} {}:{}", self.protocol, self.address, self.port)
        }
    }
}

/// A container's rights that make it as strong as the machine.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Risk {
    pub name: String,
    pub image: String,
    pub privileged: bool,
    pub host_network: bool,
    /// The container socket is mounted into it.
    pub socket: bool,
    /// Capabilities as strong as privileged mode it was given (#72), from
    /// [`STRONG_CAPS`].
    #[serde(default)]
    pub strong_caps: Vec<String>,
    /// It shares the machine's processes (`--pid=host`).
    #[serde(default)]
    pub pid_host: bool,
    /// Devices from the machine passed in (`--device`), by their path on
    /// the machine, at most [`MAX_LIST`].
    #[serde(default)]
    pub devices: Vec<String>,
    /// Some device, among all of them (not only those listed), isn't an
    /// everyday one (see [`devices_everyday`]).
    #[serde(default)]
    pub dangerous_devices: bool,
    /// Host folders mounted in that contain the machine's root, its system
    /// folders or the container engine's (see [`host_root`]), at most
    /// [`MAX_LIST`].
    #[serde(default)]
    pub host_roots: Vec<String>,
}

/// The most devices or folders listed for one container.
pub const MAX_LIST: usize = 8;

/// Capabilities that make a container about as strong as privileged mode.
pub const STRONG_CAPS: [&str; 7] = [
    "SYS_ADMIN",
    "SYS_MODULE",
    "SYS_PTRACE",
    "SYS_RAWIO",
    "DAC_READ_SEARCH",
    "BPF",
    "PERFMON",
];

/// Host folders that, mounted in, give a container the machine, its
/// system folders or its container engine. A mount of any of these, or of a
/// folder holding one (`/var` holds `/var/run`), counts.
pub const HOST_ROOTS: [&str; 14] = [
    "/",
    "/boot",
    "/dev",
    "/etc",
    "/proc",
    "/root",
    "/run",
    "/sys",
    "/usr",
    "/var/run",
    "/var/lib/docker",
    "/var/lib/containers",
    "/run/podman",
    "/run/containerd",
];

/// A path made plain: repeated `/` and `.` dropped, `..` resolved (never
/// above `/`).
pub fn normal_path(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    format!("/{}", parts.join("/"))
}

/// System folders nothing should be mounted from, apart from
/// [`HARMLESS_INSIDE`].
pub const INSIDE_ROOTS: [&str; 7] = ["/etc", "/root", "/boot", "/dev", "/proc", "/sys", "/usr"];

/// Things commonly mounted from inside those that can't take the machine.
pub const HARMLESS_INSIDE: [&str; 5] = [
    "/etc/localtime",
    "/etc/timezone",
    "/usr/share/zoneinfo",
    "/dev/dri",
    "/dev/net/tun",
];

/// `path` is `folder` or inside it (on a path boundary).
fn within(path: &str, folder: &str) -> bool {
    path == folder || path.starts_with(&format!("{folder}/"))
}

/// The longest path judged; a longer one counts as dangerous.
pub const MAX_PATH: usize = 200;

/// The mount's host side, if it is one of [`HOST_ROOTS`], holds one, or is
/// inside a system folder (other than [`HARMLESS_INSIDE`]).
pub fn host_root(source: &str) -> Option<String> {
    if !source.starts_with('/') {
        return None;
    }
    let path = normal_path(source);
    if path.chars().count() > MAX_PATH {
        return Some(path.chars().take(MAX_PATH).collect());
    }
    let holds = HOST_ROOTS.iter().any(|root| within(root, &path));
    let inside = INSIDE_ROOTS.iter().any(|root| within(&path, root))
        && !HARMLESS_INSIDE.iter().any(|ok| within(&path, ok));
    (holds || inside).then_some(path)
}

/// Devices that are commonly passed in and can't take the machine:
/// graphics cards for video, sound, USB serial and radio sticks, `tun` and
/// `fuse`. Anything else (a disk, memory, `kvm`...) is dangerous. Folders
/// match on a path boundary; numbered names (`nvidia0`) by their start.
const EVERYDAY_FOLDERS: [&str; 6] = [
    "/dev/dri",
    "/dev/snd",
    "/dev/bus/usb",
    "/dev/net/tun",
    "/dev/fuse",
    "/dev/serial",
];
const EVERYDAY_NUMBERED: [&str; 5] = [
    "/dev/nvidia",
    "/dev/video",
    "/dev/ttyUSB",
    "/dev/ttyACM",
    "/dev/hidraw",
];

/// Whether one device is an everyday one (judged on its whole, plain path).
pub fn device_everyday(device: &str) -> bool {
    let path = normal_path(device);
    if path.chars().count() > MAX_PATH {
        return false;
    }
    EVERYDAY_FOLDERS.iter().any(|ok| within(&path, ok))
        || EVERYDAY_NUMBERED.iter().any(|ok| {
            path.strip_prefix(ok).is_some_and(|rest| {
                rest.chars().all(|c| c.is_ascii_alphanumeric()) && !rest.contains('/')
            })
        })
}

/// Whether every device is an everyday one.
pub fn devices_everyday(devices: &[String]) -> bool {
    devices.iter().all(|device| device_everyday(device))
}

/// The devices to send: plain paths, dangerous ones first, at most
/// [`MAX_LIST`]; and whether any of all of them is dangerous.
pub fn devices_to_send(all: &[String]) -> (Vec<String>, bool) {
    let mut paths: Vec<String> = all.iter().map(|d| normal_path(d)).collect();
    paths.sort_by_key(|path| (device_everyday(path), path.clone()));
    paths.dedup();
    let dangerous = paths.iter().any(|path| !device_everyday(path));
    paths.truncate(MAX_LIST);
    let paths = paths
        .into_iter()
        .map(|path| path.chars().take(MAX_PATH).collect())
        .collect();
    (paths, dangerous)
}

/// The strong capabilities in a container's added ones (`CAP_` or not, any
/// case; `ALL` counts as all of them).
pub fn strong_caps(added: &[String]) -> Vec<String> {
    let names: Vec<String> = added
        .iter()
        .map(|cap| cap.trim().to_ascii_uppercase())
        .map(|cap| cap.strip_prefix("CAP_").map(str::to_string).unwrap_or(cap))
        .collect();
    if names.iter().any(|cap| cap == "ALL") {
        return STRONG_CAPS.iter().map(|cap| (*cap).to_string()).collect();
    }
    STRONG_CAPS
        .iter()
        .filter(|strong| names.iter().any(|cap| cap == *strong))
        .map(|cap| (*cap).to_string())
        .collect()
}

/// A watched file and its keyed fingerprint (see the inventory's quadlet
/// files): `quadlets/0/web.container`, `compose/1/media/compose.yaml`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct WatchedFile {
    pub path: String,
    pub hmac: String,
}

/// Failed SSH logins in the last few minutes, as the host's timer counted
/// them: no user names, at most [`MAX_SOURCES`] addresses.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SshFailures {
    pub at: i64,
    pub failed: u32,
    pub sources: Vec<String>,
}

fn report_len(report: &HostWatchReport) -> usize {
    serde_json::to_vec(report).map_or(usize::MAX, |json| json.len())
}

/// The report cut to fit [`REPORT_BUDGET`] (files first, then ports, then
/// containers), marked `truncated` if anything went.
pub fn fitted(mut report: HostWatchReport) -> HostWatchReport {
    while report_len(&report) > REPORT_BUDGET {
        report.truncated = true;
        if let Some(files) = report.files.as_mut().filter(|f| !f.is_empty()) {
            files.truncate(files.len() / 2);
        } else if let Some(listening) = report.listening.as_mut().filter(|l| !l.is_empty()) {
            listening.truncate(listening.len() / 2);
        } else if let Some(containers) = report.containers.as_mut().filter(|c| !c.is_empty()) {
            containers.truncate(containers.len() / 2);
        } else {
            report.ssh = None;
            break;
        }
    }
    report
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn a_big_report_is_cut_to_fit_and_says_so() {
        let report = HostWatchReport {
            files: Some(
                (0..MAX_FILES)
                    .map(|n| WatchedFile {
                        path: format!("quadlets/0/{}", "x".repeat(150) + &n.to_string()),
                        hmac: "a".repeat(64),
                    })
                    .collect(),
            ),
            listening: Some(
                (0..MAX_LISTENING)
                    .map(|n| Listening {
                        protocol: "tcp6".into(),
                        address: "fe80::1".into(),
                        port: u16::try_from(n).unwrap(),
                    })
                    .collect(),
            ),
            ..HostWatchReport::default()
        };
        let fitted = fitted(report);
        assert!(fitted.truncated);
        assert!(report_len(&fitted) <= REPORT_BUDGET);
        let message = crate::FromGhostship::HostWatch(fitted);
        assert!(serde_json::to_vec(&message).unwrap().len() < crate::MAX_MESSAGE);
    }

    #[test]
    fn a_small_report_is_untouched() {
        let report = HostWatchReport {
            listening: Some(vec![Listening {
                protocol: "tcp".into(),
                address: "0.0.0.0".into(),
                port: 22,
            }]),
            ..HostWatchReport::default()
        };
        assert_eq!(fitted(report.clone()), report);
    }

    #[test]
    fn strong_capabilities_are_found_however_written() {
        let added = vec![
            "cap_sys_admin".to_string(),
            "NET_ADMIN".into(),
            "SYS_PTRACE".into(),
        ];
        assert_eq!(
            strong_caps(&added),
            vec!["SYS_ADMIN".to_string(), "SYS_PTRACE".into()]
        );
        assert_eq!(strong_caps(&["ALL".into()]).len(), STRONG_CAPS.len());
        assert!(strong_caps(&["NET_ADMIN".into(), "CHOWN".into()]).is_empty());
    }

    #[test]
    fn host_roots_and_folders_holding_them() {
        for (source, shown) in [
            ("/", "/"),
            ("//", "/"),
            ("/run", "/run"),
            ("/var/run/", "/var/run"),
            ("/var", "/var"),
            ("/var/lib", "/var/lib"),
            ("/srv/../etc", "/etc"),
            ("/./proc", "/proc"),
            ("/var/lib/docker", "/var/lib/docker"),
        ] {
            assert_eq!(host_root(source).as_deref(), Some(shown), "{source}");
        }
        for no in [
            "/srv/media",
            "/run/user/1000/app",
            "/var/lib/docker/volumes/x/_data",
            "/etc/localtime",
            "/usr/share/zoneinfo",
            "/dev/dri",
            "",
            "volume-name",
        ] {
            assert_eq!(host_root(no), None, "{no}");
        }
        // Inside a system folder counts too.
        for inside in [
            "/etc/shadow",
            "/root/.ssh",
            "/proc/1/root",
            "/sys/kernel",
            "/dev/sda",
            "/usr/bin",
        ] {
            assert!(host_root(inside).is_some(), "{inside}");
        }
        // Too long to judge: counts as dangerous.
        assert!(host_root(&format!("/srv/{}", "x".repeat(300))).is_some());
    }

    #[test]
    fn everyday_devices() {
        assert!(devices_everyday(&[
            "/dev/dri/renderD128".into(),
            "/dev/nvidia0".into(),
            "/dev/nvidiactl".into()
        ]));
        assert!(!devices_everyday(&["/dev/dri".into(), "/dev/sda".into()]));
        assert!(!devices_everyday(&["/dev/mem".into()]));
        assert!(!devices_everyday(&["/dev/dri/../sda".into()]));
        assert!(!devices_everyday(&["/dev/drive".into()]));
        assert!(!devices_everyday(&["/dev/video0/../../sda".into()]));
        assert!(!devices_everyday(&[format!(
            "/dev/dri/{}",
            "x".repeat(300)
        )]));
    }

    #[test]
    fn dangerous_devices_are_found_before_the_list_is_cut() {
        let mut all: Vec<String> = (0..20).map(|n| format!("/dev/dri/card{n}")).collect();
        all.push("/dev/sda".into());
        let (sent, dangerous) = devices_to_send(&all);
        assert!(dangerous);
        assert_eq!(sent.len(), MAX_LIST);
        assert_eq!(sent[0], "/dev/sda");
    }

    #[test]
    fn listening_keys_bracket_ipv6() {
        let v4 = Listening {
            protocol: "tcp".into(),
            address: "0.0.0.0".into(),
            port: 22,
        };
        let v6 = Listening {
            protocol: "tcp6".into(),
            address: "::".into(),
            port: 22,
        };
        assert_eq!(v4.key(), "tcp 0.0.0.0:22");
        assert_eq!(v6.key(), "tcp6 [::]:22");
    }
}

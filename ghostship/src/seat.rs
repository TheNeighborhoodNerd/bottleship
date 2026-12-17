//! Which machine and account this Ghostship runs as (C3), sent in its Hello
//! so Bottleship can group several rootless Ghostships on one machine.

use std::path::Path;

use ghostship_proto::stacks::Seat;
use sha2::{Digest, Sha256};

/// The longest account name sent.
const MAX_ACCOUNT: usize = 32;

/// The seat, read through the host's root folder (`/disks/system`):
/// `host` is the first 16 hex digits of SHA-256 of `ghostship host v1` and
/// the machine id, the same for every Ghostship on the machine and not the
/// id itself; `account` is `root` for a rootful engine, else the user's
/// name for `uid` (or `uid N`). `None` without a machine id.
pub fn seat(system_root: &Path, uid: Option<u32>, rootless: bool) -> Option<Seat> {
    let id = std::fs::read_to_string(system_root.join("etc/machine-id")).ok()?;
    let id = id.trim();
    if id.is_empty() {
        return None;
    }
    let mut hasher = Sha256::new();
    hasher.update(b"ghostship host v1");
    hasher.update(id.as_bytes());
    let host: String = hasher
        .finalize()
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let account = if rootless {
        let passwd = std::fs::read_to_string(system_root.join("etc/passwd")).unwrap_or_default();
        uid.and_then(|uid| name_of(&passwd, uid))
            .unwrap_or_else(|| {
                uid.map_or_else(|| "unknown".to_string(), |uid| format!("uid {uid}"))
            })
    } else {
        "root".to_string()
    };
    Some(Seat {
        host,
        account: account.chars().take(MAX_ACCOUNT).collect(),
        rootless,
    })
}

/// The name in `/etc/passwd` text for `uid`.
fn name_of(passwd: &str, uid: u32) -> Option<String> {
    passwd.lines().find_map(|line| {
        let mut fields = line.split(':');
        let name = fields.next()?;
        let _password = fields.next()?;
        let found: u32 = fields.next()?.parse().ok()?;
        (found == uid && !name.is_empty())
            .then(|| name.chars().filter(|c| !c.is_control()).collect())
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn root_with(machine_id: Option<&str>) -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("etc")).unwrap();
        if let Some(id) = machine_id {
            std::fs::write(root.path().join("etc/machine-id"), format!("{id}\n")).unwrap();
        }
        std::fs::write(
            root.path().join("etc/passwd"),
            "root:x:0:0::/root:/bin/sh\nrobot:x:1000:1000::/home/robot:/bin/sh\nhelper:x:1001:1001::/home/helper:/bin/sh\n",
        )
        .unwrap();
        root
    }

    #[test]
    fn seat_is_the_same_for_two_users() {
        let root = root_with(Some("0123456789abcdef0123456789abcdef"));
        let one = seat(root.path(), Some(1000), true).unwrap();
        let two = seat(root.path(), Some(1001), true).unwrap();
        assert_eq!(one.host, two.host);
        assert_eq!(one.host.len(), 16);
        assert!(!one.host.contains("0123456789abcdef"));
        assert_eq!(
            (one.account.as_str(), two.account.as_str()),
            ("robot", "helper")
        );
        assert_eq!(seat(root.path(), Some(0), false).unwrap().account, "root");
        assert_eq!(
            seat(root.path(), Some(1234), true).unwrap().account,
            "uid 1234"
        );
    }

    #[test]
    fn no_machine_id_no_seat() {
        let root = root_with(None);
        assert!(seat(root.path(), Some(1000), true).is_none());
    }
}

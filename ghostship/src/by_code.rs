//! Which of [`ghostship_proto::CODE_ONLY_WORDS`] can work on this machine
//! (#628): only those can be turned on from Bottleship, with this machine's
//! own code. The start file gives Ghostship what they read (a socket, a
//! folder, the machine's network); here it is only looked whether it is
//! there and lets Ghostship in.

use std::os::unix::net::UnixStream;
use std::path::Path;

use crate::config::Settings;

const LLDPD: &str = "/run/lldpd.socket";

/// The words this machine's code can turn on and off now. One its own
/// `GHOSTSHIP_ALLOW` has, or one that is on, is always among them, so it can
/// be turned off.
pub async fn ready(settings: &Settings) -> Vec<String> {
    // Asked apart from `containers`: it only looks for Ghostship's own.
    let docker = crate::containers::connect(&settings.socket).ok();
    let on_host = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        crate::hostwatch::sees_host_network(docker.as_ref()),
    )
    .await
    .unwrap_or(false);
    // A real call: the bus lets anyone open its socket, then hangs up on an
    // account the machine doesn't know (Docker's, tried 2026-12-24).
    let bus = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        crate::bus::connect(&settings.system_bus),
    )
    .await
    .is_ok_and(|connected| connected.is_ok());
    let own = settings.clone();
    // Sockets and folders: apart, so a slow disk can't hold the connection.
    tokio::task::spawn_blocking(move || {
        ghostship_proto::CODE_ONLY_WORDS
            .iter()
            .filter(|word| {
                own.allows(word)
                    || own.allows_now(word)
                    || has_what_it_needs(word, &own, on_host, bus)
            })
            .map(|word| (*word).to_string())
            .collect()
    })
    .await
    .unwrap_or_default()
}

fn has_what_it_needs(word: &str, settings: &Settings, on_host: bool, bus: bool) -> bool {
    match word {
        "sweep" => on_host && !settings.subnets.is_empty(),
        "services" | "identify" => {
            on_host && crate::config::services_subnet(&settings.subnets).is_ok()
        }
        "hostwatch" => on_host,
        "suricata" => settings.suricata_eve.as_deref().is_some_and(|eve| {
            eve.is_absolute()
                && crate::suricata::check_folder(eve).is_ok()
                && readable_once_there(eve)
        }),
        "lldp" => opens(LLDPD),
        "vms" => crate::vms::sockets().iter().any(|path| opens(path)),
        "snmp" => !settings.snmp.is_empty(),
        "system_logs" => a_journal_opens(&settings.journal),
        "disks_read" | "network_read" | "accounts_read" => bus,
        "update_ghostship" => opens(&settings.socket),
        _ => false,
    }
}

/// Whether Ghostship's account may open this socket.
fn opens(path: &str) -> bool {
    UnixStream::connect(path).is_ok()
}

/// Whether the file can be read, or isn't there yet in a folder Ghostship's
/// account may look into.
fn readable_once_there(file: &Path) -> bool {
    match std::fs::File::open(file) {
        Ok(_) => true,
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    }
}

/// Whether the system's own journal in the folder, or one folder down (where
/// systemd keeps it), can be read. An account may always read its own
/// (`user-1000.journal`): that alone isn't the system's logs.
fn a_journal_opens(folder: &Path) -> bool {
    let files = |folder: &Path| {
        std::fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .collect::<Vec<_>>()
    };
    let readable = |path: &Path| {
        path.file_name().is_some_and(|name| {
            let name = name.to_string_lossy();
            name.starts_with("system") && name.ends_with(".journal")
        }) && std::fs::File::open(path).is_ok()
    };
    files(folder)
        .iter()
        .any(|path| readable(path) || files(path).iter().any(|file| readable(file)))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_journal_is_found_where_systemd_keeps_it() {
        let folder = std::env::temp_dir().join(format!("ghostship-journal-{}", std::process::id()));
        let inner = folder.join("0123456789abcdef");
        std::fs::create_dir_all(&inner).unwrap();
        assert!(!a_journal_opens(&folder));
        std::fs::write(inner.join("user-1000.journal"), "x").unwrap();
        assert!(!a_journal_opens(&folder));
        std::fs::write(inner.join("system.journal"), "x").unwrap();
        assert!(a_journal_opens(&folder));
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(!a_journal_opens(&folder));
    }
}

//! Whether this Ghostship runs what its own file says now (#623). When its
//! file is edited and nothing restarts it, the old settings stay in use and
//! the page goes on showing the old problem. This says what can be told:
//! when Ghostship started, whether its quadlet changed after that, and
//! whether systemd says it still has to read the change.

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Duration;

use ghostship_proto::own_file::{OwnFile, settings as file_settings, unconfined};
use ghostship_proto::trouble::Running;

use crate::config::Settings;
use crate::systemd::{UNIT, connect, proxy, unit_path};

/// The names its own guide and pages give the file and the service.
const FILE: &str = "ghostship.container";
const SERVICE: &str = "ghostship.service";
/// Asking systemd never holds up the list for longer.
const LIMIT: Duration = Duration::from_secs(3);

/// When the problem that stands now was first met. Kept over a lost
/// connection: the same Ghostship still has it.
static FOUND: Mutex<Option<i64>> = Mutex::new(None);
static STARTED: OnceLock<i64> = OnceLock::new();

/// When this process started; the first call, at the start, sets it.
pub fn started() -> i64 {
    *STARTED.get_or_init(crate::link::now)
}

/// When the problem was first met: now, unless it stands already.
pub fn found() -> i64 {
    *FOUND
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_or_insert_with(crate::link::now)
}

/// The containers could be read: the next problem is a new one.
pub fn solved() {
    *FOUND.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

/// When its quadlet last changed, if that was after `started`. `None` also
/// when the file can't be seen: then nothing is said about it.
fn changed_after(folders: &[PathBuf], started: i64) -> Option<i64> {
    folders
        .iter()
        .filter_map(|folder| std::fs::metadata(folder.join(FILE)).ok())
        .filter_map(|file| file.modified().ok())
        .filter_map(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
        .filter_map(|since| i64::try_from(since.as_secs()).ok())
        .filter(|at| *at > started)
        .max()
}

/// Whether systemd says its service's file changed and wasn't read since.
async fn needs_reload(address: &str) -> Option<bool> {
    let bus = connect(address).await.ok()?;
    let path = unit_path(&bus, SERVICE).await.ok()?;
    proxy(&bus, &path, UNIT)
        .await
        .ok()?
        .get_property::<bool>("NeedDaemonReload")
        .await
        .ok()
}

/// What this Ghostship was started with (#685): the settings of its file, and
/// from the engine where its data is and whether Podman updates it. What
/// can't be read is left empty, and Bottleship says so.
pub async fn started_with(settings: &Settings, own_id: &str) -> OwnFile {
    let text = settings
        .quadlets
        .iter()
        .find_map(|folder| std::fs::read_to_string(folder.join(FILE)).ok());
    let mut file = OwnFile {
        lines: text.as_deref().map(file_settings).unwrap_or_default(),
        unconfined: text.as_deref().is_some_and(unconfined),
        ..OwnFile::default()
    };
    // Too short to be sure it is this container and no other.
    if own_id.len() < 12 {
        return file;
    }
    let Ok(docker) = ghostship_engine::containers::connect(&settings.socket) else {
        return file;
    };
    let Ok(Ok(found)) = tokio::time::timeout(LIMIT, docker.inspect_container(own_id, None)).await
    else {
        return file;
    };
    // Docker has no file of its own: the engine says how it was made.
    file.unconfined |= found
        .host_config
        .and_then(|host| host.security_opt)
        .is_some_and(|options| {
            options
                .iter()
                .any(|option| ghostship_proto::own_file::takes_apparmor_off(option))
        });
    file.data = found
        .mounts
        .unwrap_or_default()
        .into_iter()
        .find_map(|mount| {
            if mount.destination.as_deref() != Some("/data") {
                return None;
            }
            // A volume by its name, anything else by the host folder.
            mount.name.filter(|name| !name.is_empty()).or(mount.source)
        });
    file.auto_update = found
        .config
        .and_then(|config| config.labels)
        .and_then(|mut labels| labels.remove("io.containers.autoupdate"));
    file
}

/// What can be told about a problem first seen at `found`.
pub async fn running(settings: &Settings, found: i64) -> Running {
    let reload = match settings.systemd.as_deref() {
        Some(address) => tokio::time::timeout(LIMIT, needs_reload(address))
            .await
            .ok()
            .flatten(),
        None => None,
    };
    Running {
        started: started(),
        found,
        changed: changed_after(&settings.quadlets, started()),
        reload,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn only_a_change_after_the_start_counts() {
        let folder = tempfile::tempdir().unwrap();
        let folders = [folder.path().to_path_buf(), PathBuf::from("/nowhere")];
        assert_eq!(changed_after(&folders, 0), None);
        let file = std::fs::File::create(folder.path().join(FILE)).unwrap();
        file.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(500))
            .unwrap();
        assert_eq!(changed_after(&folders, 400), Some(500));
        assert_eq!(changed_after(&folders, 500), None);
    }
}

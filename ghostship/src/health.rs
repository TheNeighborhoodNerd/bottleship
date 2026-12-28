//! The health check: `ghostship healthcheck` says whether this Ghostship is
//! alive and, once paired, in touch with Bottleship. It is what the
//! container's health line runs, so `podman ps` and `docker ps` can show
//! "unhealthy" when something is wrong.
//!
//! Ghostship never listens, so there is nothing to ask. Instead the running
//! program writes a small heartbeat file every few seconds, and the check
//! reads it. The file holds only times and yes/no answers (no keys, no
//! address) and lives in Ghostship's own `/data`.
//!
//! - **Not heard for a minute** (the program stopped, hung, or can't write
//!   its data folder): unhealthy.
//! - **Not paired yet:** healthy. It is doing what it should, waiting for
//!   the code. `ghostship status` says it isn't paired.
//! - **Paired and connected:** healthy.
//! - **Paired but not connected:** healthy for three minutes (it tries
//!   again from one second up to a minute, and Bottleship may be starting),
//!   unhealthy after that.

use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::config::Settings;

/// How often the heartbeat is written.
const BEAT_SECONDS: u64 = 10;
/// A heartbeat older than this means Ghostship isn't running.
const STALE_SECONDS: i64 = 60;
/// Paired but out of touch this long is unhealthy.
const LOST_SECONDS: i64 = 180;
/// The heartbeat file is at most this big (it is about 100 bytes).
const MAX_BYTES: u64 = 4096;

/// What the heartbeat says. Times are seconds since 1970.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Beat {
    /// When this was written.
    pub at: i64,
    /// When this Ghostship started.
    pub started: i64,
    /// Whether it is paired with a Bottleship.
    pub paired: bool,
    /// Whether a session with Bottleship is open.
    pub connected: bool,
    /// When Bottleship was last heard (0: not since it started).
    pub heard: i64,
}

fn file(settings: &Settings) -> std::path::PathBuf {
    settings.data.join("health.json")
}

/// What the check says about a heartbeat, `now` being the time of the check:
/// healthy (with words) or why not.
pub fn verdict(beat: &Beat, now: i64) -> Result<String, String> {
    let age = now - beat.at;
    if age > STALE_SECONDS {
        return Err(format!("Not running: nothing written for {age} seconds."));
    }
    if !beat.paired {
        return Ok("Running, waiting to be paired.".to_string());
    }
    if beat.connected && now - beat.heard <= crate::away::QUIET_SECONDS {
        return Ok("Connected to Bottleship.".to_string());
    }
    // Since Bottleship was last heard, or since this started if it never was.
    let lost = now - beat.heard.max(beat.started);
    if lost <= LOST_SECONDS {
        Ok(format!(
            "Paired, not connected for {lost} seconds. Trying again."
        ))
    } else {
        Err(format!(
            "Paired, but out of touch with Bottleship for {lost} seconds."
        ))
    }
}

/// Writes the heartbeat every few seconds, for ever.
pub async fn keep_writing(settings: Settings) {
    let started = crate::link::now();
    loop {
        let now = crate::link::now();
        let (connected, heard) = crate::away::link_state();
        let beat = Beat {
            at: now,
            started,
            paired: crate::config::Paired::load(&settings.state_file()).is_some(),
            connected,
            heard,
        };
        // A failed write shows as a stale heartbeat, which is the point.
        let _ = write(&file(&settings), &beat);
        tokio::time::sleep(Duration::from_secs(BEAT_SECONDS)).await;
    }
}

fn write(path: &Path, beat: &Beat) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let temporary = path.with_extension("json.tmp");
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&temporary)?;
    out.write_all(&serde_json::to_vec(beat).map_err(std::io::Error::other)?)?;
    drop(out);
    std::fs::rename(&temporary, path)
}

fn read(path: &Path) -> Result<Beat, String> {
    let meta = std::fs::symlink_metadata(path)
        .map_err(|_| "Not running: no heartbeat yet (it may be starting).".to_string())?;
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return Err("The heartbeat file isn't usable.".to_string());
    }
    let bytes = std::fs::read(path).map_err(|_| "The heartbeat file can't be read.".to_string())?;
    serde_json::from_slice(&bytes).map_err(|_| "The heartbeat file isn't usable.".to_string())
}

/// The heartbeat in this data folder, if there is a usable one.
pub fn beat(data: &Path) -> Option<Beat> {
    read(&data.join("health.json")).ok()
}

/// `ghostship healthcheck`: healthy (with words) or why not.
pub fn check(settings: &Settings) -> Result<String, String> {
    let beat = read(&file(settings))?;
    verdict(&beat, crate::link::now())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn beat(at: i64, paired: bool, connected: bool, heard: i64) -> Beat {
        Beat {
            at,
            started: 1_000,
            paired,
            connected,
            heard,
        }
    }

    #[test]
    fn a_stopped_heartbeat_is_unhealthy_whatever_else_it_says() {
        let now = 10_000;
        assert!(verdict(&beat(now - 61, false, false, 0), now).is_err());
        assert!(verdict(&beat(now - 61, true, true, now - 1), now).is_err());
        assert!(verdict(&beat(now - 60, false, false, 0), now).is_ok());
    }

    #[test]
    fn waiting_to_be_paired_is_healthy() {
        let said = verdict(&beat(5_000, false, false, 0), 5_001).unwrap();
        assert!(said.contains("waiting to be paired"), "{said}");
    }

    #[test]
    fn paired_and_heard_lately_is_healthy_and_silence_is_for_three_minutes() {
        let now = 20_000;
        assert!(verdict(&beat(now, true, true, now - 5), now).is_ok());
        // Connected but nothing heard past the quiet limit counts as lost.
        let quiet = crate::away::QUIET_SECONDS;
        let said = verdict(&beat(now, true, true, now - quiet - 1), now).unwrap();
        assert!(said.contains("not connected"), "{said}");
        // Not connected: fine for three minutes, then not.
        assert!(verdict(&beat(now, true, false, now - LOST_SECONDS), now).is_ok());
        let why = verdict(&beat(now, true, false, now - LOST_SECONDS - 1), now).unwrap_err();
        assert!(why.contains("out of touch"), "{why}");
    }

    #[test]
    fn one_that_never_heard_bottleship_gets_three_minutes_from_its_start() {
        let started = 1_000;
        let ok_at = started + LOST_SECONDS;
        let mut early = beat(ok_at, true, false, 0);
        early.started = started;
        assert!(verdict(&early, ok_at).is_ok());
        let late = Beat {
            at: ok_at + 1,
            ..early
        };
        assert!(verdict(&late, ok_at + 1).is_err());
    }

    #[test]
    fn the_heartbeat_file_round_trips_and_a_bad_one_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("health.json");
        let sent = beat(50, true, true, 49);
        write(&path, &sent).unwrap();
        assert_eq!(read(&path).unwrap(), sent);
        assert!(read(&dir.path().join("missing.json")).is_err());
        std::fs::write(&path, b"not json").unwrap();
        assert!(read(&path).is_err());
        std::fs::write(&path, vec![b' '; 5000]).unwrap();
        assert!(read(&path).is_err());
        // A link isn't followed.
        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink("/etc/hostname", &path).unwrap();
        assert!(read(&path).is_err());
    }
}

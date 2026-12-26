#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! `podman stop` sends SIGTERM and waits 10 seconds before it kills. A running
//! Ghostship ends at once, and says it ended well.

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[test]
fn a_running_ghostship_ends_at_once_when_told_to_stop() {
    for signal in ["TERM", "INT"] {
        let data = tempfile::tempdir().unwrap();
        let mut ghostship = Command::new(env!("CARGO_BIN_EXE_ghostship"))
            .env_clear()
            .env("GHOSTSHIP_DATA", data.path())
            .env("GHOSTSHIP_SOCKET", data.path().join("no-engine.sock"))
            .env("GHOSTSHIP_BOTTLESHIP", "http://127.0.0.1:9")
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // It listens from its first wait; this line comes after that.
        let mut said = BufReader::new(ghostship.stderr.take().unwrap()).lines();
        assert!(
            said.any(|line| line.unwrap().starts_with("Not paired yet")),
            "it never got as far as waiting to be paired"
        );
        let sent = Command::new("sh")
            .args(["-c", &format!("kill -{signal} {}", ghostship.id())])
            .status()
            .unwrap();
        assert!(sent.success());
        let asked = Instant::now();
        let ended = loop {
            if let Some(ended) = ghostship.try_wait().unwrap() {
                break ended;
            }
            // A second may go to a file being written; an engine waits 10.
            if asked.elapsed() > Duration::from_secs(5) {
                ghostship.kill().unwrap();
                panic!("still running 5 s after SIG{signal}");
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        assert!(ended.success(), "SIG{signal}: {ended}");
    }
}

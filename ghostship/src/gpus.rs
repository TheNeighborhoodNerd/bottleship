//! Graphics cards (step 49d): NVIDIA through `nvidia-smi` (fixed arguments,
//! nothing from Bottleship reaches its command line), AMD through `/sys`.
//! No card, no tool, or a failure gives an empty list, never an error.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use ghostship_proto::Gpu;

/// The most cards reported.
const MAX_GPUS: usize = 16;
/// How long `nvidia-smi` gets before it is stopped.
const TIMEOUT: Duration = Duration::from_secs(5);
/// The most of its output that is read.
const MAX_OUTPUT: u64 = 64 * 1024;
const QUERY: &str =
    "--query-gpu=index,name,temperature.gpu,utilization.gpu,memory.used,memory.total,power.draw";
const FORMAT: &str = "--format=csv,noheader,nounits";
const MIB: u64 = 1024 * 1024;

/// The cards `nvidia-smi` reports. `run` gives its output (see
/// [`run_nvidia_smi`]); `None` means it isn't there or failed.
pub fn nvidia(run: impl FnOnce() -> Option<String>) -> Vec<Gpu> {
    run().map(|text| parse_nvidia(&text)).unwrap_or_default()
}

/// Runs `nvidia-smi` (at `/usr/bin`, else on `PATH`) for its readings,
/// stopping it after five seconds and reading at most 64 KB.
pub fn run_nvidia_smi() -> Option<String> {
    let args = [QUERY, FORMAT];
    match run_one("/usr/bin/nvidia-smi", &args, TIMEOUT, MAX_OUTPUT) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            run_one("nvidia-smi", &args, TIMEOUT, MAX_OUTPUT)
                .ok()
                .flatten()
        }
        other => other.ok().flatten(),
    }
}

/// Runs `program`, giving its output only if it succeeded within `timeout`
/// and said no more than `cap` bytes. `Err` means it could not be started
/// (a missing program is `NotFound`); `Ok(None)` means it failed, took too
/// long or said too much. Never waits past `timeout` for a stuck program: a
/// program that ignores being killed is left for a thread of its own to reap.
pub(crate) fn run_one(
    program: &str,
    args: &[&str],
    timeout: Duration,
    cap: u64,
) -> std::io::Result<Option<String>> {
    run_one_with(program, None, args, timeout, cap)
}

/// [`run_one`] for a program in Ghostship's own image that brings its
/// libraries in a folder of its own.
pub(crate) fn run_one_with(
    program: &str,
    libraries: Option<&str>,
    args: &[&str],
    timeout: Duration,
    cap: u64,
) -> std::io::Result<Option<String>> {
    let mut child = Command::new(program)
        .args(args)
        .envs(libraries.map(|folder| ("LD_LIBRARY_PATH", folder)))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        return Ok(None);
    };
    let (send, receive) = std::sync::mpsc::channel();
    // Never joined: it ends when the pipe closes, and may outlive a stuck
    // program.
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stdout.take(cap.saturating_add(1)).read_to_end(&mut bytes);
        let _ = send.send(bytes);
    });
    let started = Instant::now();
    let success = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status.success()),
            Ok(None) if started.elapsed() < timeout => {
                std::thread::sleep(Duration::from_millis(10));
            }
            _ => break None,
        }
    };
    if success.is_none() {
        let _ = child.kill();
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        return Ok(None);
    }
    if success != Some(true) {
        return Ok(None);
    }
    let bytes = receive
        .recv_timeout(Duration::from_secs(1))
        .unwrap_or_default();
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > cap {
        return Ok(None);
    }
    Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
}

/// A field as a number; `[N/A]`, `[Not Supported]` and anything else that
/// isn't a plain finite number are "none".
fn number(field: &str) -> Option<f32> {
    let value: f32 = field.trim().parse().ok()?;
    value.is_finite().then_some(value)
}

/// Whole mebibytes as bytes.
fn mebibytes(field: &str) -> Option<u64> {
    field
        .trim()
        .parse::<u64>()
        .ok()
        .and_then(|n| n.checked_mul(MIB))
}

/// Lines of `index, name, temperature, use, memory used, memory total,
/// power`. A line that doesn't fit (wrong number of columns, no name) is
/// skipped.
pub fn parse_nvidia(text: &str) -> Vec<Gpu> {
    let mut found = Vec::new();
    for line in text.lines() {
        if found.len() >= MAX_GPUS {
            break;
        }
        // The name may hold a comma: the index is the first field and the
        // five numbers are the last five.
        let Some((index, rest)) = line.split_once(',') else {
            continue;
        };
        let mut tail = rest.rsplitn(6, ',');
        let (Some(power), Some(total), Some(used), Some(busy), Some(temperature), Some(name)) = (
            tail.next(),
            tail.next(),
            tail.next(),
            tail.next(),
            tail.next(),
            tail.next(),
        ) else {
            continue;
        };
        let (index, name) = (index.trim(), name.trim());
        if index.parse::<u32>().is_err() || name.is_empty() || name.starts_with('[') {
            continue;
        }
        found.push(Gpu {
            name: name.chars().take(80).collect(),
            temperature: number(temperature),
            busy_percent: number(busy),
            memory_used: mebibytes(used),
            memory_total: mebibytes(total),
            power_watts: number(power),
        });
    }
    found
}

/// AMD cards from `class/drm/card*/device/` under `sys_dir` (vendor 0x1002).
pub fn amd(sys_dir: &Path) -> Vec<Gpu> {
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir(sys_dir.join("class/drm")) else {
        return found;
    };
    let mut cards: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
    cards.sort();
    for card in cards {
        let is_card = card
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_prefix("card"))
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        if !is_card || found.len() >= MAX_GPUS {
            continue;
        }
        let device = card.join("device");
        let text = |name: &str| {
            std::fs::read_to_string(device.join(name))
                .ok()
                .map(|t| t.trim().to_string())
        };
        if text("vendor").as_deref() != Some("0x1002") {
            continue;
        }
        let whole = |name: &str| text(name).and_then(|t| t.parse::<u64>().ok());
        let (temperature, power_watts) = hwmon(&device);
        found.push(Gpu {
            name: text("product_name").map_or_else(
                || "AMD graphics".to_string(),
                |n| n.chars().take(80).collect(),
            ),
            temperature,
            #[allow(clippy::cast_precision_loss)]
            busy_percent: whole("gpu_busy_percent").map(|n| n.min(100) as f32),
            memory_used: whole("mem_info_vram_used"),
            memory_total: whole("mem_info_vram_total"),
            power_watts,
        });
    }
    found
}

/// The card's temperature (millidegrees in `temp1_input`) and power
/// (microwatts in `power1_average`).
fn hwmon(device: &Path) -> (Option<f32>, Option<f32>) {
    let Ok(entries) = std::fs::read_dir(device.join("hwmon")) else {
        return (None, None);
    };
    let mut chips: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
    chips.sort();
    let read = |chip: &Path, name: &str, per: f32| -> Option<f32> {
        let raw: i64 = std::fs::read_to_string(chip.join(name))
            .ok()?
            .trim()
            .parse()
            .ok()?;
        // A sensor's reading is small enough for f32.
        #[allow(clippy::cast_precision_loss)]
        Some(raw as f32 / per)
    };
    let temperature = chips.iter().find_map(|c| read(c, "temp1_input", 1000.0));
    // Newer cards (RDNA3) have `power1_input` instead of `power1_average`.
    let power = chips
        .iter()
        .find_map(|c| read(c, "power1_average", 1e6).or_else(|| read(c, "power1_input", 1e6)));
    (temperature, power)
}

/// How long one asking of the cards may take before the last answer is used.
const ASK_LIMIT: Duration = Duration::from_secs(6);
static LAST: std::sync::Mutex<Vec<Gpu>> = std::sync::Mutex::new(Vec::new());
static ASKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn last() -> Vec<Gpu> {
    LAST.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// The cards, asked for on a thread of their own and given a few seconds, so
/// a stuck driver can never hold up the link. If a stuck ask is still
/// running, or this one is too slow, the last good answer is given.
pub async fn read_without_waiting(sys_dir: std::path::PathBuf) -> Vec<Gpu> {
    use std::sync::atomic::Ordering;
    if ASKING.swap(true, Ordering::AcqRel) {
        return last();
    }
    let task = tokio::task::spawn_blocking(move || {
        let found = read(&sys_dir);
        *LAST
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = found.clone();
        ASKING.store(false, Ordering::Release);
        found
    });
    match tokio::time::timeout(ASK_LIMIT, task).await {
        Ok(Ok(found)) => found,
        _ => last(),
    }
}

/// Every card there is: NVIDIA's, then AMD's.
pub fn read(sys_dir: &Path) -> Vec<Gpu> {
    let mut found = nvidia(run_nvidia_smi);
    found.extend(amd(sys_dir));
    found.truncate(MAX_GPUS);
    found
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Saved from Ci-host's Quadro RTX 4000 (driver 560.35.05).
    const CI_HOST: &str = "0, Quadro RTX 4000, 43, 0, 1069, 8192, 12.32\n";

    #[test]
    fn a_real_quadro_is_parsed() {
        let gpus = parse_nvidia(CI_HOST);
        assert_eq!(
            gpus,
            vec![Gpu {
                name: "Quadro RTX 4000".into(),
                temperature: Some(43.0),
                busy_percent: Some(0.0),
                memory_used: Some(1069 * MIB),
                memory_total: Some(8192 * MIB),
                power_watts: Some(12.32),
            }]
        );
    }

    #[test]
    fn missing_fields_become_none() {
        let gpus = parse_nvidia("0, Card, [N/A], [Not Supported], [N/A], 4096, [N/A]\n");
        assert_eq!(gpus.len(), 1);
        assert_eq!(gpus[0].temperature, None);
        assert_eq!(gpus[0].busy_percent, None);
        assert_eq!(gpus[0].memory_used, None);
        assert_eq!(gpus[0].memory_total, Some(4096 * MIB));
        assert_eq!(gpus[0].power_watts, None);
    }

    #[test]
    fn two_cards_are_two_gpus() {
        let text = format!("{CI_HOST}1, Other, 50, 10, 1, 2, 30.5\n");
        assert_eq!(parse_nvidia(&text).len(), 2);
    }

    #[test]
    fn odd_output_gives_nothing_or_safe_values() {
        assert!(parse_nvidia("").is_empty());
        assert!(parse_nvidia("NVIDIA-SMI has failed because it couldn't communicate\n").is_empty());
        assert!(parse_nvidia("0, 1, 2, 3, 4, 5\n").is_empty());
        assert!(parse_nvidia("x, Card, 1, 2, 3, 4, 5\n").is_empty());
        assert!(parse_nvidia("\u{0}\u{1}\u{2},,,\n").is_empty());
        let huge =
            parse_nvidia("0, Card, 1e999, NaN, 99999999999999999999, 18446744073709551615, inf\n");
        assert_eq!(huge.len(), 1);
        assert_eq!(huge[0].temperature, None);
        assert_eq!(huge[0].busy_percent, None);
        assert_eq!(huge[0].memory_used, None);
        assert_eq!(huge[0].memory_total, None);
        assert_eq!(huge[0].power_watts, None);
    }

    #[test]
    fn a_name_with_a_comma_is_kept_whole() {
        let gpus = parse_nvidia("0, NVIDIA Card, Super, 40, 1, 2, 3, 4.5\n");
        assert_eq!(gpus.len(), 1);
        assert_eq!(gpus[0].name, "NVIDIA Card, Super");
        assert_eq!(gpus[0].power_watts, Some(4.5));
    }

    #[test]
    fn a_program_that_hangs_is_given_up_on_in_time() {
        let started = Instant::now();
        let got = run_one("sh", &["-c", "sleep 10"], Duration::from_millis(300), 1024).unwrap();
        assert_eq!(got, None);
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn a_program_that_says_too_much_or_fails_gives_nothing() {
        let started = Instant::now();
        assert_eq!(
            run_one("yes", &[], Duration::from_secs(5), 1024).unwrap(),
            None
        );
        assert!(started.elapsed() < Duration::from_secs(4));
        assert_eq!(
            run_one("false", &[], Duration::from_secs(5), 1024).unwrap(),
            None
        );
        let ok = run_one("echo", &["hi"], Duration::from_secs(5), 1024).unwrap();
        assert_eq!(ok.as_deref(), Some("hi\n"));
    }

    #[test]
    fn a_missing_program_is_not_found() {
        let error = run_one("/nowhere/nvidia-smi", &[], Duration::from_secs(1), 10).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
    }

    #[test]
    fn at_most_sixteen_cards_and_a_short_name() {
        let line = format!("0, {}, 1, 1, 1, 1, 1\n", "n".repeat(500));
        let gpus = parse_nvidia(&line.repeat(40));
        assert_eq!(gpus.len(), MAX_GPUS);
        assert_eq!(gpus[0].name.len(), 80);
    }

    #[test]
    fn no_tool_or_a_failure_is_an_empty_list() {
        assert!(nvidia(|| None).is_empty());
        assert_eq!(nvidia(|| Some(CI_HOST.to_string())).len(), 1);
    }

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn an_amd_card_is_read_and_others_are_not() {
        let root = tempfile::tempdir().unwrap();
        let sys = root.path();
        let amd_card = sys.join("class/drm/card0/device");
        write(&amd_card.join("vendor"), "0x1002\n");
        write(&amd_card.join("product_name"), "Radeon Test\n");
        write(&amd_card.join("gpu_busy_percent"), "37\n");
        write(&amd_card.join("mem_info_vram_used"), "1048576\n");
        write(&amd_card.join("mem_info_vram_total"), "8589934592\n");
        write(&amd_card.join("hwmon/hwmon3/temp1_input"), "55000\n");
        write(&amd_card.join("hwmon/hwmon3/power1_average"), "30500000\n");
        write(&sys.join("class/drm/card1/device/vendor"), "0x8086\n");
        write(&sys.join("class/drm/card0-DP-1/device/vendor"), "0x1002\n");
        let gpus = amd(sys);
        assert_eq!(gpus.len(), 1);
        assert_eq!(gpus[0].name, "Radeon Test");
        assert_eq!(gpus[0].temperature, Some(55.0));
        assert_eq!(gpus[0].busy_percent, Some(37.0));
        assert_eq!(gpus[0].memory_used, Some(1_048_576));
        assert_eq!(gpus[0].memory_total, Some(8_589_934_592));
        assert_eq!(gpus[0].power_watts, Some(30.5));
        assert!(amd(&sys.join("nowhere")).is_empty());
        // Newer cards: power1_input only; a long name is cut.
        let newer = tempfile::tempdir().unwrap();
        let card = newer.path().join("class/drm/card0/device");
        write(&card.join("vendor"), "0x1002\n");
        write(&card.join("product_name"), &"n".repeat(300));
        write(&card.join("hwmon/hwmon1/power1_input"), "42000000\n");
        let gpus = amd(newer.path());
        assert_eq!(gpus[0].power_watts, Some(42.0));
        assert_eq!(gpus[0].name.len(), 80);
    }

    /// Needs a real NVIDIA card; run by `.forgejo/workflows/gpu-check.yml`.
    #[test]
    #[ignore = "needs a real NVIDIA GPU"]
    fn a_real_nvidia_gpu_is_read() {
        let gpus = nvidia(run_nvidia_smi);
        assert!(!gpus.is_empty(), "no GPU read from nvidia-smi");
        let gpu = &gpus[0];
        assert!(!gpu.name.is_empty());
        assert!(
            matches!(gpu.temperature, Some(t) if (0.0..=120.0).contains(&t)),
            "temperature: {:?}",
            gpu.temperature
        );
        assert!(
            matches!(gpu.busy_percent, Some(b) if (0.0..=100.0).contains(&b)),
            "use: {:?}",
            gpu.busy_percent
        );
        assert!(
            matches!((gpu.memory_used, gpu.memory_total), (Some(u), Some(t)) if u <= t),
            "memory: {:?} of {:?}",
            gpu.memory_used,
            gpu.memory_total
        );
    }
}

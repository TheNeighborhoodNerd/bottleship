//! The rules for what is wrong on a machine (step 44e), shared: Bottleship
//! applies them to what Ghostship sends, and Ghostship applies the same ones
//! itself while it can't reach Bottleship.

use serde::{Deserialize, Serialize};

use crate::Container;

/// Disk use (percent) for a warning and for critical.
pub const DISK_WARNING: f64 = 85.0;
pub const DISK_CRITICAL: f64 = 95.0;
/// How far below a limit before it clears (or drops a level).
pub const DISK_MARGIN: f64 = 2.0;
/// Temperature (°C) for a warning and for critical, held this long.
pub const HOT_WARNING: f32 = 80.0;
pub const HOT_CRITICAL: f32 = 85.0;
pub const HOT_SECONDS: i64 = 5 * 60;
pub const HOT_MARGIN: f32 = 2.0;

/// Processor or memory use (percent) for a warning and for critical, held
/// this long (a short spike is not a problem; ten minutes is).
pub const BUSY_WARNING: f64 = 90.0;
pub const BUSY_CRITICAL: f64 = 97.0;
pub const BUSY_SECONDS: i64 = 10 * 60;
pub const BUSY_MARGIN: f64 = 3.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Warning,
    Critical,
}

/// A disk's level, with the margin: once raised, it holds until clearly
/// below.
pub fn disk_level(percent: f64, now: Option<Level>) -> Option<Level> {
    disk_level_with(percent, now, DISK_WARNING, DISK_CRITICAL)
}

/// [`disk_level`] with the limits an owner chose for this machine.
pub fn disk_level_with(
    percent: f64,
    now: Option<Level>,
    warning: f64,
    critical: f64,
) -> Option<Level> {
    let is_critical =
        percent >= critical || (now == Some(Level::Critical) && percent >= critical - DISK_MARGIN);
    if is_critical {
        return Some(Level::Critical);
    }
    let is_warning = percent >= warning || (now.is_some() && percent >= warning - DISK_MARGIN);
    is_warning.then_some(Level::Warning)
}

/// A disk's use in percent (0 for an empty one).
#[allow(clippy::cast_precision_loss)]
pub fn disk_percent(used: u64, total: u64) -> f64 {
    if total == 0 {
        0.0
    } else {
        used as f64 * 100.0 / total as f64
    }
}

/// A sensor's level from its readings over the last [`HOT_SECONDS`] (oldest
/// first, with their times): raised only if every reading for the whole time
/// was over the limit; once raised, it holds until the latest is clearly
/// below.
pub fn hot_level(readings: &[(i64, f32)], now_time: i64, now: Option<Level>) -> Option<Level> {
    hot_level_with(
        readings,
        now_time,
        now,
        HOT_WARNING,
        HOT_CRITICAL,
        HOT_SECONDS,
    )
}

/// [`hot_level`] with the limits an owner chose for this machine.
pub fn hot_level_with(
    readings: &[(i64, f32)],
    now_time: i64,
    now: Option<Level>,
    warning: f32,
    critical: f32,
    seconds: i64,
) -> Option<Level> {
    let latest = readings.last()?.1;
    // The readings cover the whole time, with no long gap (the machine
    // away in between proves nothing).
    let covers = readings
        .first()
        .is_some_and(|(at, _)| *at <= now_time - seconds + 30)
        && readings.windows(2).all(|pair| pair[1].0 - pair[0].0 <= 90);
    let coolest = readings
        .iter()
        .map(|(_, c)| *c)
        .fold(f32::INFINITY, f32::min);
    let held = |limit: f32| covers && coolest >= limit;
    if held(critical) || (now == Some(Level::Critical) && latest >= critical - HOT_MARGIN) {
        return Some(Level::Critical);
    }
    let is_warning = held(warning) || (now.is_some() && latest >= warning - HOT_MARGIN);
    is_warning.then_some(Level::Warning)
}

/// A use share's level (percent) from its readings over the last
/// [`BUSY_SECONDS`] (oldest first, with their times): raised only if every
/// reading for the whole time was over the limit; once raised, it holds until
/// the latest is clearly below.
pub fn busy_level(readings: &[(i64, f64)], now_time: i64, now: Option<Level>) -> Option<Level> {
    busy_level_with(
        readings,
        now_time,
        now,
        BUSY_WARNING,
        BUSY_CRITICAL,
        BUSY_SECONDS,
    )
}

/// [`busy_level`] with the limits an owner chose for this machine.
pub fn busy_level_with(
    readings: &[(i64, f64)],
    now_time: i64,
    now: Option<Level>,
    warning: f64,
    critical: f64,
    seconds: i64,
) -> Option<Level> {
    let latest = readings.last()?.1;
    let covers = readings
        .first()
        .is_some_and(|(at, _)| *at <= now_time - seconds + 30)
        && readings.windows(2).all(|pair| pair[1].0 - pair[0].0 <= 90);
    let lowest = readings
        .iter()
        .map(|(_, share)| *share)
        .fold(f64::INFINITY, f64::min);
    let held = |limit: f64| covers && lowest >= limit;
    if held(critical) || (now == Some(Level::Critical) && latest >= critical - BUSY_MARGIN) {
        return Some(Level::Critical);
    }
    let is_warning = held(warning) || (now.is_some() && latest >= warning - BUSY_MARGIN);
    is_warning.then_some(Level::Warning)
}

/// The exit code in Docker's status ("Exited (137) 2 minutes ago").
pub fn exit_code(status: &str) -> Option<i64> {
    let rest = status.strip_prefix("Exited (")?;
    rest.split(')').next()?.trim().parse().ok()
}

/// An exit code that is a failure. 0 is a clean stop, and 143 (SIGTERM) and
/// 137 (SIGKILL) are what stopping a container on purpose leaves behind
/// (`docker stop`, a stop that took too long), so they are not errors. 137 is
/// one when the engine says the kernel killed it for memory (`oom_killed`).
pub fn failed_exit(status: &str, oom_killed: bool) -> Option<i64> {
    exit_code(status).filter(|code| match code {
        0 | 143 => false,
        137 => oom_killed,
        _ => true,
    })
}

/// What is wrong with a container.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trouble {
    Restarting,
    Unhealthy,
    /// Stopped with an error after running.
    Exited(i64),
}

/// What is wrong with a container, given how it was last time (if known) and
/// whether it was already in trouble.
pub fn container_trouble(
    before: Option<&Container>,
    now: &Container,
    already: bool,
) -> Option<Trouble> {
    if now.state == "restarting" {
        return Some(Trouble::Restarting);
    }
    if now.health.as_deref() == Some("unhealthy") || now.status.trim_end().ends_with("(unhealthy)")
    {
        return Some(Trouble::Unhealthy);
    }
    // `keep=true` (C6 Task 9): stopped on purpose, so stopping isn't news.
    if now.state == "exited" && !crate::labels::kept(&now.labels) {
        let code = failed_exit(&now.status, now.oom_killed)?;
        // Only one that was running stopped (or one already noted): a
        // container someone stopped, or that never ran, isn't news.
        let was_running = before.is_some_and(|before| before.state == "running");
        return (was_running || already).then_some(Trouble::Exited(code));
    }
    None
}

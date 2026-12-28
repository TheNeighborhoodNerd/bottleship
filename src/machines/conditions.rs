//! What is wrong on each machine now (step 44e, `f78`): a disk nearly full,
//! running hot, a container in trouble, a machine not heard from. Worked out
//! from what Ghostship sends; kept in `machine_conditions`, so an alert goes
//! out only when something is raised, gets worse, or clears (never one per
//! reading). Limits have a small margin before clearing, so a disk hovering
//! at its limit doesn't flap.

use rusqlite::Connection;

use super::words;

pub use ghostship_proto::conditions::{
    BUSY_CRITICAL, BUSY_SECONDS, BUSY_WARNING, DISK_CRITICAL, DISK_WARNING, HOT_CRITICAL,
    HOT_SECONDS, HOT_WARNING, Level, Trouble, busy_level, disk_level, disk_percent, exit_code,
    hot_level,
};

/// Not heard from this long: offline.
pub const OFFLINE_SECONDS: i64 = 3 * 60;
/// The most conditions of one kind kept for a machine.
const MOST: usize = 50;

/// A level's stored word.
pub fn level_key(level: Level) -> &'static str {
    match level {
        Level::Warning => "warning",
        Level::Critical => "critical",
    }
}

fn level_from_key(key: &str) -> Level {
    if key == "critical" {
        Level::Critical
    } else {
        Level::Warning
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Disk,
    Temperature,
    Container,
    Offline,
    /// Host watch's findings (step 51c).
    Host,
    /// A system service that failed or stopped by itself (step 49d-2).
    Unit,
    /// A drive that says it is failing, or can't read some sectors (49d-3).
    Drive,
    /// The processor or memory held near its limit for ten minutes.
    Busy,
    /// A battery that is running down.
    Battery,
    /// A ZFS pool or btrfs filesystem that is not healthy.
    Pool,
    /// A network check the machine runs that keeps failing.
    Check,
}

impl Kind {
    pub fn key(self) -> &'static str {
        match self {
            Self::Disk => "disk",
            Self::Temperature => "temperature",
            Self::Container => "container",
            Self::Offline => "offline",
            Self::Host => "host",
            Self::Unit => "unit",
            Self::Drive => "drive",
            Self::Busy => "busy",
            Self::Battery => "battery",
            Self::Pool => "pool",
            Self::Check => "check",
        }
    }
}

/// One thing wrong: what it is about, how bad, and its words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub subject: String,
    pub level: Level,
    pub detail: String,
}

/// A condition as kept, for the machine's page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Condition {
    pub kind: String,
    pub subject: String,
    pub level: Level,
    pub detail: String,
    pub first_seen: i64,
}

/// What is wrong with a container, in words (see
/// [`ghostship_proto::conditions::container_trouble`]).
pub fn container_trouble(
    before: Option<&ghostship_proto::Container>,
    now: &ghostship_proto::Container,
    already: bool,
) -> Option<Found> {
    let trouble = ghostship_proto::conditions::container_trouble(before, now, already)?;
    Some(Found {
        subject: now.name.clone(),
        level: Level::Warning,
        detail: words::condition_trouble(&now.name, trouble),
    })
}

/// The subject of a host's drive reader itself, beside its drives.
pub const DRIVE_READER: &str = "drive reader";

/// Watchdog findings (`f115`) share the container kind; their subjects
/// start with this so their words (and their clearing) say what they are.
pub const WATCHDOG: &str = "watchdog: ";

/// "0.0.0.0:8096->8080/tcp" → ("0.0.0.0", 8096, 8080): the host side and
/// the container's own port of a published TCP port (Caddy only carries TCP).
pub fn published(port: &str) -> Option<(String, u16, u16)> {
    let (host_side, inside) = port.split_once("->")?;
    let (inside_port, kind) = inside.split_once('/').unwrap_or((inside, "tcp"));
    if kind != "tcp" {
        return None;
    }
    let (address, number) = host_side.rsplit_once(':')?;
    Some((
        address.to_string(),
        number.trim().parse().ok()?,
        inside_port.trim().parse().ok()?,
    ))
}

/// Published on every address of the machine (not only one, like
/// 127.0.0.1): reachable from the whole network.
fn on_every_address(address: &str) -> bool {
    matches!(address, "0.0.0.0" | "::" | "[::]" | "")
}

/// The image's own name (`ghcr.io/x/bottleship:1` → `bottleship`).
pub fn image_name(image: &str) -> String {
    let name = image.rsplit('/').next().unwrap_or(image);
    name.split([':', '@'])
        .next()
        .unwrap_or(name)
        .to_ascii_lowercase()
}

/// A host that means "this machine" where Bottleship itself runs.
pub fn localhost_like(host: &str) -> bool {
    host == "localhost"
        || host == "localhost.localdomain"
        || host.starts_with("127.")
        || matches!(
            host,
            "::1" | "[::1]" | "host.docker.internal" | "172.17.0.1"
        )
}

/// An app behind Bottleship's gate: its name, address and where Caddy
/// sends it.
pub struct GatedApp {
    pub name: String,
    pub address: String,
    pub upstream: String,
}

/// The watchdog's subjects for one round: the findings, and every subject
/// it looked at (so one no longer found is told as fixed, and one no
/// longer looked at, like a deleted app, is dropped quietly).
pub struct Watched {
    pub found: Vec<Found>,
    pub looked_at: Vec<String>,
}

/// The watchdog (`f115`, only while Bottleship is online, when the gate
/// matters): Ghostship's container published on any port on every address
/// (it never needs one), and an app behind the gate whose port a container
/// on this machine publishes on every address (it can be opened around the
/// gate). Bottleship's own container isn't warned about: published for use
/// at home and for Ghostships on other machines is normal, and online it
/// refuses anything that didn't come through Caddy anyway.
pub fn watchdog(
    containers: &[ghostship_proto::Container],
    online: bool,
    apps: &[GatedApp],
    hostname: &str,
) -> Watched {
    let mut watched = Watched {
        found: Vec::new(),
        looked_at: Vec::new(),
    };
    if !online {
        return watched;
    }
    // Only containers with honest names (a hostile Ghostship can't borrow
    // a watchdog subject).
    let containers: Vec<&ghostship_proto::Container> = containers
        .iter()
        .filter(|container| words::container_name_ok(&container.name))
        .collect();
    // This machine runs Bottleship itself: "localhost" in an app's address
    // means here.
    let runs_bottleship = containers
        .iter()
        .any(|container| image_name(&container.image).contains("bottleship"));
    let wide: Vec<(&ghostship_proto::Container, u16, u16)> = containers
        .iter()
        .flat_map(|container| {
            container
                .ports
                .iter()
                .filter_map(|port| published(port))
                .filter(|(address, _, _)| on_every_address(address))
                .map(move |(_, outside, inside)| (*container, outside, inside))
        })
        .collect();
    for container in &containers {
        if image_name(&container.image).contains("ghostship") {
            let subject = format!("{WATCHDOG}{}", container.name);
            watched.looked_at.push(subject.clone());
            if let Some((_, port, _)) = wide.iter().find(|(c, _, _)| c.name == container.name) {
                watched.found.push(Found {
                    subject,
                    level: Level::Warning,
                    detail: words::watchdog_protected(&container.name, *port),
                });
            }
        }
    }
    let short = |name: &str| name.split('.').next().unwrap_or(name).to_ascii_lowercase();
    for app in apps {
        let Some((host, port)) = app
            .upstream
            .rsplit_once(':')
            .and_then(|(host, port)| Some((host.to_ascii_lowercase(), port.parse::<u16>().ok()?)))
        else {
            continue;
        };
        let subject = format!("{WATCHDOG}{}", app.address);
        // The app's host is this machine (its name, or localhost where
        // Bottleship runs): matched by the published port. Or it is a
        // container here, reached over a Docker network: matched by that
        // container's own port.
        let this_machine =
            short(&host) == short(hostname) || (runs_bottleship && localhost_like(&host));
        let by_container = runs_bottleship
            && containers
                .iter()
                .any(|container| container.name.eq_ignore_ascii_case(&host));
        if !this_machine && !by_container {
            continue;
        }
        watched.looked_at.push(subject.clone());
        let around = wide.iter().find(|(container, outside, inside)| {
            if by_container {
                container.name.eq_ignore_ascii_case(&host) && *inside == port
            } else {
                *outside == port
            }
        });
        if let Some((container, outside, _)) = around {
            watched.found.push(Found {
                subject,
                level: Level::Warning,
                detail: words::watchdog_around_gate(&app.name, &container.name, *outside),
            });
        }
    }
    watched
}

/// The conditions of one kind kept for a machine now, by subject: level
/// and when last found.
fn kept(
    db: &Connection,
    machine: &str,
    kind: Kind,
) -> rusqlite::Result<std::collections::HashMap<String, (Level, i64)>> {
    let mut statement = db.prepare(
        "SELECT subject, level, last_seen FROM machine_conditions WHERE machine_id = ?1 AND kind = ?2",
    )?;
    let rows = statement.query_map((machine, kind.key()), |row| {
        Ok((
            row.get::<_, String>(0)?,
            (
                level_from_key(&row.get::<_, String>(1)?),
                row.get::<_, i64>(2)?,
            ),
        ))
    })?;
    rows.collect()
}

/// The level each subject of a kind has now (for the margins).
pub fn levels(
    db: &Connection,
    machine: &str,
    kind: Kind,
) -> rusqlite::Result<std::collections::HashMap<String, Level>> {
    Ok(kept(db, machine, kind)?
        .into_iter()
        .map(|(subject, (level, _))| (subject, level))
        .collect())
}

/// How long a condition must be gone before it clears (so one that comes
/// and goes, like a container in a crash loop, isn't told as fixed).
pub const CLEAR_SECONDS: i64 = 5 * 60;
/// The most alerts about one machine in an hour; past that, one summary.
/// Urgent ones are counted apart, to the same number.
const ALERTS_PER_HOUR: usize = 10;

/// The most alerts about one machine in an hour (for tests of the share).
#[cfg(test)]
pub fn alerts_per_hour() -> usize {
    ALERTS_PER_HOUR
}

/// The alerts sent lately about each machine, and when a summary of the
/// rest went out (kept for the process: reconnecting doesn't reset it).
/// Per machine: when its alerts went out, and when its last summary did.
type Sent = std::collections::HashMap<String, (Vec<i64>, Option<i64>)>;
static SENT: std::sync::LazyLock<std::sync::Mutex<Sent>> =
    std::sync::LazyLock::new(Default::default);

/// Whether another alert about this machine may go out now; if not, says
/// whether it is time for the one summary of the hour.
fn may_alert(machine: &str, now: i64) -> Result<(), bool> {
    let mut sent = SENT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (times, summary) = sent.entry(machine.to_string()).or_default();
    times.retain(|at| *at > now - 3600);
    if times.len() < ALERTS_PER_HOUR {
        times.push(now);
        return Ok(());
    }
    let due = summary.is_none_or(|at| at <= now - 3600);
    if due {
        *summary = Some(now);
    }
    Err(due)
}

/// Records one alert about a machine, within its hourly limit. Says whether
/// it was: past the limit it is left out.
pub fn alert(
    db: &Connection,
    machine: &str,
    machine_name: &str,
    kind: crate::events::EventKind,
    said: &str,
    now: i64,
) -> rusqlite::Result<bool> {
    // The host alone: nothing says this one is over.
    let host = [crate::events::HOST, machine].concat();
    alert_as(db, machine, machine_name, kind, said, &host, false, now)
}

/// Whether a condition is worth waking someone for: quiet hours can let it
/// through.
fn is_urgent(kind: Kind, level: Level) -> bool {
    kind == Kind::Offline || (kind == Kind::Drive && level == Level::Critical)
}

/// What a condition's alerts are about, the same from its start to its end.
pub fn thing(machine: &str, kind: Kind, subject: &str) -> String {
    [crate::events::HOST, machine, "/", kind.key(), "/", subject].concat()
}

#[allow(clippy::too_many_arguments)]
pub fn alert_as(
    db: &Connection,
    machine: &str,
    machine_name: &str,
    kind: crate::events::EventKind,
    said: &str,
    about: &str,
    urgent: bool,
    now: i64,
) -> rusqlite::Result<bool> {
    // An urgent one has an hourly limit of its own: a flood of others, which
    // quiet hours may be holding back, must not use up its place.
    let counted = if urgent {
        may_alert(&["urgent:", machine].concat(), now)
    } else {
        may_alert(machine, now)
    };
    match counted {
        Ok(()) => crate::events::record_about(db, kind, said, about, urgent, now).map(|()| true),
        Err(true) => crate::events::record_about(
            db,
            crate::events::EventKind::MachineWarning,
            &words::condition_too_many(machine_name),
            &[crate::events::HOST, machine].concat(),
            false,
            now,
        )
        .map(|()| false),
        Err(false) => Ok(false),
    }
}

/// What a report said about a kind: everything it covered (`None`: it always
/// covers everything, like "offline"), and what was wrong.
/// Makes the kept conditions of one kind match a report: new ones and worse
/// ones raise an alert; one not found for [`CLEAR_SECONDS`] clears (with an
/// alert); one the report no longer covers at all (a disk unmounted, a
/// reading turned off, a container removed) is dropped quietly, never told
/// as fixed. Alerts stay within a limit per machine. `machine_name` is for
/// the alert's words. Inside the caller's transaction.
pub fn apply(
    db: &Connection,
    machine: &str,
    machine_name: &str,
    kind: Kind,
    found: &[Found],
    reported: Option<&[String]>,
    now: i64,
) -> rusqlite::Result<()> {
    use crate::events::EventKind;
    // One per subject (the worst), worst first, capped.
    let mut found: Vec<Found> = found
        .iter()
        .map(|item| Found {
            subject: item.subject.chars().take(100).collect(),
            level: item.level,
            detail: item.detail.chars().take(200).collect(),
        })
        .collect();
    found.sort_by(|a, b| {
        b.level
            .cmp(&a.level)
            .then_with(|| a.subject.cmp(&b.subject))
    });
    found.dedup_by(|later, earlier| later.subject == earlier.subject);
    found.truncate(MOST);
    let before = kept(db, machine, kind)?;
    for item in &found {
        match before.get(&item.subject) {
            None => {
                db.execute(
                    "INSERT INTO machine_conditions
                       (machine_id, kind, subject, level, detail, first_seen, last_seen)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
                    (
                        machine,
                        kind.key(),
                        &item.subject,
                        level_key(item.level),
                        &item.detail,
                        now,
                    ),
                )?;
                let said = words::condition_alert(machine_name, &item.detail, item.level);
                alert_as(
                    db,
                    machine,
                    machine_name,
                    EventKind::MachineWarning,
                    &said,
                    &thing(machine, kind, &item.subject),
                    is_urgent(kind, item.level),
                    now,
                )?;
            }
            Some((level, _)) => {
                db.execute(
                    "UPDATE machine_conditions SET level = ?4, detail = ?5, last_seen = ?6
                      WHERE machine_id = ?1 AND kind = ?2 AND subject = ?3",
                    (
                        machine,
                        kind.key(),
                        &item.subject,
                        level_key(item.level),
                        &item.detail,
                        now,
                    ),
                )?;
                if item.level > *level {
                    let said = words::condition_alert(machine_name, &item.detail, item.level);
                    alert_as(
                        db,
                        machine,
                        machine_name,
                        EventKind::MachineWarning,
                        &said,
                        &thing(machine, kind, &item.subject),
                        is_urgent(kind, item.level),
                        now,
                    )?;
                }
            }
        }
    }
    for (subject, (level, last_seen)) in &before {
        if found.iter().any(|item| item.subject == *subject) {
            continue;
        }
        let still_covered = reported.is_none_or(|reported| {
            reported
                .iter()
                .any(|name| name.chars().take(100).collect::<String>() == *subject)
        });
        if still_covered && *last_seen > now - CLEAR_SECONDS {
            // Not gone long enough to call it fixed.
            continue;
        }
        // Whoever an urgent one woke in these quiet hours hears it is over.
        let woke = still_covered
            && is_urgent(kind, *level)
            && match crate::alerts::quiet::running(db, now)? {
                Some((begins, _)) => {
                    begins
                        <= db.query_row(
                            "SELECT first_seen FROM machine_conditions
                              WHERE machine_id = ?1 AND kind = ?2 AND subject = ?3",
                            (machine, kind.key(), subject),
                            |row| row.get::<_, i64>(0),
                        )?
                }
                None => false,
            };
        db.execute(
            "DELETE FROM machine_conditions WHERE machine_id = ?1 AND kind = ?2 AND subject = ?3",
            (machine, kind.key(), subject),
        )?;
        if still_covered {
            let said = words::condition_cleared(machine_name, kind.key(), subject);
            alert_as(
                db,
                machine,
                machine_name,
                EventKind::MachineCleared,
                &said,
                &thing(machine, kind, subject),
                woke,
                now,
            )?;
        }
    }
    Ok(())
}

/// Keeps a condition that an away summary has just told of as still so, so
/// the next reading doesn't tell it again. One already kept takes the new
/// level and words, and is still as old as it was.
pub fn told(
    db: &Connection,
    machine: &str,
    kind: Kind,
    found: &Found,
    first_seen: i64,
    now: i64,
) -> rusqlite::Result<()> {
    let subject: String = found.subject.chars().take(100).collect();
    let detail: String = found.detail.chars().take(200).collect();
    db.execute(
        "INSERT INTO machine_conditions
           (machine_id, kind, subject, level, detail, first_seen, last_seen)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT (machine_id, kind, subject)
         DO UPDATE SET level = ?4, detail = ?5, last_seen = ?7",
        (
            machine,
            kind.key(),
            subject,
            level_key(found.level),
            detail,
            first_seen,
            now,
        ),
    )?;
    Ok(())
}

/// A machine's conditions now, worst first.
pub fn list(db: &Connection, machine: &str) -> rusqlite::Result<Vec<Condition>> {
    let mut statement = db.prepare(
        "SELECT kind, subject, level, detail, first_seen FROM machine_conditions
          WHERE machine_id = ?1
          ORDER BY CASE level WHEN 'critical' THEN 0 ELSE 1 END, first_seen",
    )?;
    let rows = statement.query_map([machine], |row| {
        Ok(Condition {
            kind: row.get(0)?,
            subject: row.get(1)?,
            level: level_from_key(&row.get::<_, String>(2)?),
            detail: row.get(3)?,
            first_seen: row.get(4)?,
        })
    })?;
    rows.collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_watchdog_sees_what_skips_the_gate() {
        let c = |name: &str, image: &str, ports: &[&str]| ghostship_proto::Container {
            oom_killed: false,
            pod: None,
            protected: false,
            labels: Vec::new(),
            name: name.into(),
            image: image.into(),
            state: "running".into(),
            status: "Up".into(),
            health: None,
            ports: ports.iter().map(|p| p.to_string()).collect(),
        };
        let containers = [
            c(
                "bottleship",
                "ghcr.io/x/bottleship:1",
                &["0.0.0.0:8585->8585/tcp"],
            ),
            c("ghostship", "ghcr.io/x/ghostship:1", &[":9999->9999/tcp"]),
            c("caddy", "caddy:2", &["0.0.0.0:443->443/tcp"]),
            c(
                "sonarr",
                "lscr.io/linuxserver/sonarr",
                &["0.0.0.0:8989->8989/tcp"],
            ),
            c(
                "radarr",
                "lscr.io/linuxserver/radarr",
                &["127.0.0.1:7878->7878/tcp"],
            ),
            c(
                "bazarr",
                "lscr.io/linuxserver/bazarr",
                &["0.0.0.0:16767->6767/tcp"],
            ),
            c("dns", "pihole", &["0.0.0.0:53->53/udp"]),
        ];
        let app = |name: &str, upstream: &str| GatedApp {
            name: name.into(),
            address: format!("{}.example.test", name.to_ascii_lowercase()),
            upstream: upstream.into(),
        };
        let apps = [
            app("Sonarr", "localhost:8989"),
            app("Radarr", "localhost:7878"),
            app("Bazarr", "bazarr:6767"),
            app("Dns", "localhost:53"),
        ];
        assert!(
            watchdog(&containers, false, &apps, "box").found.is_empty(),
            "only online"
        );
        let watched = watchdog(&containers, true, &apps, "box");
        let mut subjects: Vec<&str> = watched.found.iter().map(|f| f.subject.as_str()).collect();
        subjects.sort_unstable();
        assert_eq!(
            subjects,
            [
                "watchdog: bazarr.example.test",
                "watchdog: ghostship",
                "watchdog: sonarr.example.test"
            ],
            "Bottleship and Caddy are fine published; Radarr is local only; UDP isn't Caddy's"
        );
        assert!(
            watched
                .looked_at
                .contains(&"watchdog: radarr.example.test".to_string())
        );
        assert_eq!(
            published("[::]:8096->8096/tcp"),
            Some(("[::]".to_string(), 8096, 8096))
        );
        assert_eq!(published("8096/tcp"), None);
        assert_eq!(published("0.0.0.0:53->53/udp"), None);
    }

    #[test]
    fn disks_warn_at_85_and_95_with_a_margin() {
        assert_eq!(disk_level(84.9, None), None);
        assert_eq!(disk_level(85.0, None), Some(Level::Warning));
        assert_eq!(
            disk_level(95.0, None),
            Some(Level::Warning).max(Some(Level::Critical))
        );
        assert_eq!(
            disk_level(84.0, Some(Level::Warning)),
            Some(Level::Warning),
            "holds near the limit"
        );
        assert_eq!(
            disk_level(82.9, Some(Level::Warning)),
            None,
            "clears clearly below"
        );
        assert_eq!(
            disk_level(94.0, Some(Level::Critical)),
            Some(Level::Critical)
        );
        assert_eq!(
            disk_level(92.0, Some(Level::Critical)),
            Some(Level::Warning)
        );
    }

    #[test]
    fn busy_must_last_ten_minutes_and_clears_with_a_margin() {
        let now = 10_000;
        let busy = |share: f64| -> Vec<(i64, f64)> {
            (0..=60).map(|i| (now - 600 + i * 10, share)).collect()
        };
        assert_eq!(busy_level(&busy(92.0), now, None), Some(Level::Warning));
        assert_eq!(busy_level(&busy(98.0), now, None), Some(Level::Critical));
        assert_eq!(busy_level(&busy(80.0), now, None), None);
        let short: Vec<(i64, f64)> = (0..=30).map(|i| (now - 300 + i * 10, 99.0)).collect();
        assert_eq!(
            busy_level(&short, now, None),
            None,
            "five minutes is not enough"
        );
        let mut spike_gap = busy(95.0);
        spike_gap[20].1 = 40.0;
        assert_eq!(
            busy_level(&spike_gap, now, None),
            None,
            "a low reading in between"
        );
        // A long silence in between proves nothing.
        let mut away = busy(95.0);
        away.drain(10..40);
        assert_eq!(busy_level(&away, now, None), None);
        assert_eq!(
            busy_level(&[(now, 88.0)], now, Some(Level::Warning)),
            Some(Level::Warning),
            "held inside the margin"
        );
        assert_eq!(busy_level(&[(now, 86.0)], now, Some(Level::Warning)), None);
    }

    #[test]
    fn heat_must_last_five_minutes() {
        let now = 10_000;
        let hot: Vec<(i64, f32)> = (0..=30).map(|i| (now - 300 + i * 10, 82.0)).collect();
        assert_eq!(hot_level(&hot, now, None), Some(Level::Warning));
        let short: Vec<(i64, f32)> = (0..=10).map(|i| (now - 100 + i * 10, 90.0)).collect();
        assert_eq!(hot_level(&short, now, None), None, "not long enough yet");
        let mut dip = hot.clone();
        dip[5].1 = 70.0;
        assert_eq!(
            hot_level(&dip, now, None),
            None,
            "a cool reading in between"
        );
        let very: Vec<(i64, f32)> = hot.iter().map(|(at, _)| (*at, 86.0)).collect();
        assert_eq!(hot_level(&very, now, None), Some(Level::Critical));
        let cooling = vec![(now, 79.0)];
        assert_eq!(
            hot_level(&cooling, now, Some(Level::Warning)),
            Some(Level::Warning)
        );
        assert_eq!(hot_level(&[(now, 77.0)], now, Some(Level::Warning)), None);
    }

    #[test]
    fn container_trouble_is_news_only_when_it_is() {
        let c = |state: &str, status: &str, health: Option<&str>| ghostship_proto::Container {
            oom_killed: false,
            pod: None,
            protected: false,
            labels: Vec::new(),
            name: "sonarr".into(),
            image: "x".into(),
            state: state.into(),
            status: status.into(),
            health: health.map(str::to_string),
            ports: vec![],
        };
        let running = c("running", "Up 2 hours", None);
        assert!(
            container_trouble(
                Some(&running),
                &c("restarting", "Restarting (1)", None),
                false
            )
            .is_some()
        );
        assert!(container_trouble(None, &c("running", "Up", Some("unhealthy")), false).is_some());
        assert!(
            container_trouble(None, &c("running", "Up 2 minutes (unhealthy)", None), false)
                .is_some(),
            "said only in the status"
        );
        assert!(
            container_trouble(None, &c("running", "Up 2 minutes (healthy)", None), false).is_none()
        );
        let crashed = c("exited", "Exited (1) 1 minute ago", None);
        assert!(container_trouble(Some(&running), &crashed, false).is_some());
        assert!(
            container_trouble(None, &crashed, false).is_none(),
            "never seen running"
        );
        assert!(
            container_trouble(None, &crashed, true).is_some(),
            "still down"
        );
        assert!(
            container_trouble(Some(&running), &c("exited", "Exited (0) now", None), false)
                .is_none(),
            "stopped cleanly"
        );
        // keep=true (Dozzle's label): stopped on purpose, not news.
        let mut kept = crashed.clone();
        kept.labels = vec![("keep".into(), "true".into())];
        assert!(container_trouble(Some(&running), &kept, false).is_none());
        // Stopped on purpose (docker stop, a slow stop): 0, 137 and 143 are not errors.
        for code in [0, 137, 143] {
            let stopped = c("exited", &format!("Exited ({code}) 1 minute ago"), None);
            assert!(
                container_trouble(Some(&running), &stopped, false).is_none(),
                "{code}"
            );
            assert!(
                container_trouble(None, &stopped, true).is_none(),
                "{code} still down"
            );
        }
        // 137 the engine says was an out-of-memory kill is trouble (and is seen
        // as one by the same check Ghostship runs).
        let mut oom = c("exited", "Exited (137) 1 minute ago", None);
        oom.oom_killed = true;
        assert!(container_trouble(Some(&running), &oom, false).is_some());
        assert!(container_trouble(None, &oom, true).is_some());
        assert_eq!(exit_code("Exited (1) 3 hours ago"), Some(1));
        assert_eq!(exit_code("Up 2 hours"), None);
    }
}

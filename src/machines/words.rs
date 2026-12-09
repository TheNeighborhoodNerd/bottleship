//! The words Ghostship's pages and refusals use (kept here, not in
//! `web/pages`, like other modules' words).

pub const PAIR_TOO_MANY: &str = "Too many pairing attempts just now. Wait a minute and try again.";
pub const PAIR_REFUSED: &str =
    "The code is wrong, used or out of date. Make a new one in Bottleship.";
pub const PAIR_TRY_AGAIN: &str = "Bottleship couldn't save the pairing. Try again.";
pub const SESSION_REFUSED: &str = "Bottleship couldn't check this machine's key.";
pub const SESSION_BUSY: &str =
    "Bottleship has as many machines connected as it can take just now. Trying again shortly.";
pub const SESSION_UNKNOWN: &str = "Bottleship doesn't know this machine (it was removed, or Bottleship was reinstalled). Pair it again.";

pub const TITLE: &str = "Machines";
pub const INTRO: &str = "Ghostship is a small companion container, one on each machine. It is optional: without it, Bottleship has no machine stats, container care or watchdog.";
pub const INTRO_MORE: &str = "It connects out to Bottleship (it opens no port), proves who it is, and reports the machine's readings. It does only what that machine's own settings allow.";
pub const NONE: &str = "No machines yet.";
pub const ADD_HEADING: &str = "Add a machine";
pub const ADD_NAME: &str = "Name";
pub const ADD_NAME_HINT: &str = "What you call it, like \"Media server\" or \"Pi in the hall\".";
pub const ADD_ADDRESS: &str = "Bottleship's address, as that machine reaches it";
pub const ADD_ADDRESS_HINT: &str =
    "Like http://192.168.1.10:8585, or https://your-domain if it goes through Caddy.";
pub const ADD_BUTTON: &str = "Add and show the pairing code";
pub const NAME_MISSING: &str = "Give the machine a name.";
pub const NAME_TOO_LONG: &str = "Use at most 60 characters.";
pub const TOO_MANY: &str = "Bottleship has as many machines as it can keep (50).";
pub const ADDRESS_BAD: &str = "Give an address starting with http:// or https://.";

pub const CODE_TITLE: &str = "Pair the machine";
pub const CODE_INTRO: &str = "On that machine, start Ghostship with the file or command below: the code is in it, and Ghostship pairs itself when it first starts. The code works once, for 10 minutes. Ghostship mounts only what it needs: the container socket for the container list, and / read-only for disk space.";
pub const CODE_PODMAN: &str = "With Podman (recommended)";
pub const CODE_PODMAN_SOCKET: &str = "Once, as the account that runs your containers, switch on Podman's socket so Ghostship can see them:";
pub const CODE_PODMAN_FILE: &str = "Put this in ~/.config/containers/systemd/ghostship.container:";
pub const CODE_PODMAN_SAME_MACHINE: &str = "On the machine that runs Bottleship itself, a Podman container can't reach Bottleship at the machine's own address. There, change the GHOSTSHIP_BOTTLESHIP line to http://host.containers.internal:8585 (with Bottleship's port, if you changed it).";
pub const CODE_PODMAN_START: &str = "Start it. It pairs itself:";
pub const CODE_PODMAN_LINGER: &str = "If this machine doesn't run Bottleship, also run sudo loginctl enable-linger $USER once, so Ghostship keeps running when you're signed out.";
pub const CODE_DOCKER: &str = "With Docker";
pub const CODE_PAIR: &str = "It pairs itself when it starts. If it didn't (Ghostship's log says why), pair it by hand within the 10 minutes, or make a new code:";
pub const CODE_THEN: &str = "Readings start as soon as it has paired. To let Bottleship change what the machine allows later, run ghostship qr on the machine once and scan its code with an authenticator app. Its secret stays on that machine.";
pub const CODE_CHECK: &str = "Once it has paired, check that the machine's page shows the host name of your machine, so you know the code wasn't used by another one.";
pub const CODE_CHECK_LINK: &str = "Open the machine's page";
pub const CODE_SOCKET_NOTE: &str = "Whoever holds the container socket can do anything on that machine. Ghostship keeps it safe by opening no port, obeying only Bottleship's signed requests, and doing only what its own settings allow. If you only want readings, leave out the lines with docker.sock or podman.sock (and --group-add), and \"containers\". The / mount is read-only and doesn't include other mounts, so it can't reach the socket either.";
pub const BACK: &str = "Back to Machines";

pub const STATE_WAITING: &str = "Waiting to pair";
pub const STATE_CONNECTED: &str = "Connected";
pub const STATE_OFFLINE: &str = "Not connected";
pub const LAST_SEEN: &str = "Last heard from";
pub const NEVER: &str = "never";
pub const COL_NAME: &str = "Machine";
pub const COL_STATE: &str = "State";
pub const COL_CPU: &str = "CPU";
pub const COL_MEMORY: &str = "Memory";

pub const DETAILS: &str = "Details";
pub const HOSTNAME: &str = "Host name";
pub const SYSTEM: &str = "System";
pub const VERSION: &str = "Ghostship version";
pub const ALLOWED: &str = "Its host allows";
pub const NOTHING_ALLOWED: &str = "nothing yet";
pub const NOW_HEADING: &str = "Right now";
pub const UPTIME: &str = "Up for";
pub const LOAD: &str = "Load";
pub const DISKS: &str = "Disks";
pub const TEMPERATURES: &str = "Temperatures";
pub const GPUS: &str = "Graphics cards";
pub const FANS: &str = "Fans";
pub const BATTERIES: &str = "Batteries";
pub const POOLS: &str = "Storage pools";
pub const CHECKS: &str = "Network checks";
pub const UPDATES: &str = "Package updates";

/// "12 waiting, 3 of them security updates", or "none waiting".
pub fn updates_line(updates: ghostship_proto::Updates) -> String {
    match (updates.count, updates.security) {
        (0, _) => "none waiting".to_string(),
        (count, 0) => format!("{count} waiting"),
        (count, security) => format!("{count} waiting, {security} of them security updates"),
    }
}
pub const CORES: &str = "Processor cores";
pub const SWAP: &str = "Swap";
pub const CONTAINER_USE: &str = "Container use";
pub const BUSY_CPU: &str = "The processor";
pub const BUSY_MEMORY: &str = "Memory";
pub const NETWORK: &str = "Network";
pub const DISK_SPEED: &str = "Disk speed";
pub const GPU_ONE: &str = "Graphics card";
pub const DRIVES: &str = "Drive health";
pub const NO_READINGS: &str = "No readings yet.";
pub const DAY_HEADING: &str = "The last 24 hours";
pub const DAYS_HEADING: &str = "The last 90 days";
pub const GRAPH_CPU: &str = "CPU use";
pub const GRAPH_TEMPERATURE: &str = "Hottest sensor (°C)";
pub const GRAPH_LOAD: &str = "Load (one-minute average)";
pub const RANGE_NAV: &str = "Time range";
pub const UNIT_CELSIUS: &str = " °C";
pub const UNIT_PERCENT: &str = " %";

/// The heading above the graphs of a range.
pub fn range_heading(range: super::range::Range) -> &'static str {
    use super::range::Range;
    match range {
        Range::Hour => "The last hour",
        Range::SixHours => "The last 6 hours",
        Range::Day => DAY_HEADING,
        Range::Week => "The last 7 days",
    }
}

/// A range's name on its link.
pub fn range_label(range: super::range::Range) -> &'static str {
    use super::range::Range;
    match range {
        Range::Hour => "1 hour",
        Range::SixHours => "6 hours",
        Range::Day => "24 hours",
        Range::Week => "7 days",
    }
}

/// "Disk use: system".
pub fn graph_disk(disk: &str) -> String {
    format!("Disk use, {disk}")
}

/// "Container web, processor".
pub fn graph_container(container: &str) -> String {
    format!("Container {container}, processor")
}
pub const GRAPH_MEMORY: &str = "Memory use";
pub const GRAPH_SWAP: &str = "Swap use";
pub const GRAPH_NETWORK_DOWN: &str = "Network, received";
pub const GRAPH_NETWORK_UP: &str = "Network, sent";
pub const GRAPH_DISK_READ: &str = "Disk reads";
pub const GRAPH_DISK_WRITE: &str = "Disk writes";
pub const GRAPH_NOTE: &str =
    "Every reading is kept 7 days, then a daily summary 90 days. Only admins see them.";
pub const CONTAINERS: &str = "Containers";
pub const CONTAINERS_OFF: &str =
    "Its host doesn't allow listing containers (add \"containers\" to GHOSTSHIP_ALLOW).";
pub const NO_CONTAINERS: &str = "No containers.";
pub const SERVICES_HEADING: &str = "System services";
pub const SERVICES_OFF: &str = "Its host doesn't allow reading system services (add \"units\" to GHOSTSHIP_ALLOW and name them in GHOSTSHIP_UNITS).";
pub const NO_SERVICES: &str = "No system services reported yet.";
pub const SERVICES_NOT_CONTROLLED: &str = "Its host doesn't let Bottleship start or stop these (add \"unit_control\" to GHOSTSHIP_ALLOW on the machine).";
pub const UNIT_UNKNOWN: &str = "this machine hasn't reported that service.";
pub const COL_SERVICE: &str = "Service";
pub const COL_SINCE: &str = "Since";
pub const COL_CONTAINER: &str = "Container";
pub const COL_IMAGE: &str = "Image";
pub const COL_STATUS: &str = "Status";
pub const COL_PORTS: &str = "Ports";
pub const NEW_CODE_HEADING: &str = "Pair again";
pub const NEW_CODE_BODY: &str = "Needed after Bottleship was reinstalled, or Ghostship's data was lost. A new code replaces any earlier one.";
pub const NEW_CODE_BUTTON: &str = "Make a new pairing code";
pub const REMOVE_HEADING: &str = "Remove this machine";
pub const REMOVE_BODY: &str = "Bottleship forgets it and its history, and tells its Ghostship to forget Bottleship's keys. Then stop Ghostship's container on that machine.";
pub const REMOVE_BUTTON: &str = "Remove";
pub const REMOVED: &str = "The machine was removed.";
pub const NOT_FOUND: &str = "There is no such machine.";
pub const LOG_SUBJECT: &str = "Machines";

/// "3 days 4 h", "2 h 5 min", "40 s".
pub fn duration(seconds: i64) -> String {
    let (days, hours, minutes) = (
        seconds / 86_400,
        (seconds % 86_400) / 3600,
        (seconds % 3600) / 60,
    );
    if days > 0 {
        format!("{days} days {hours} h")
    } else if hours > 0 {
        format!("{hours} h {minutes} min")
    } else if minutes > 0 {
        format!("{minutes} min")
    } else {
        format!("{} s", seconds.max(0))
    }
}

/// Bytes as GB (or MB below one GB), one decimal.
pub fn size(bytes: i64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let gb = bytes as f64 / 1_073_741_824.0;
    if gb >= 1.0 {
        format!("{gb:.1} GB")
    } else {
        #[allow(clippy::cast_precision_loss)]
        let mb = bytes as f64 / 1_048_576.0;
        format!("{mb:.0} MB")
    }
}

/// A speed, in bytes a second, as KB, MB or GB a second.
pub fn speed(bytes: u64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let bytes = bytes as f64;
    if bytes >= 1_073_741_824.0 {
        format!("{:.1} GB/s", bytes / 1_073_741_824.0)
    } else if bytes >= 1_048_576.0 {
        format!("{:.1} MB/s", bytes / 1_048_576.0)
    } else {
        format!("{:.0} KB/s", bytes / 1024.0)
    }
}

/// "down 1.2 MB/s, up 30 KB/s" for a network interface.
pub fn network_line(receive: u64, send: u64) -> String {
    format!("down {}, up {}", speed(receive), speed(send))
}

/// "1200 rpm", or "stopped" for a fan that reads nothing.
pub fn fan_line(rpm: u32) -> String {
    if rpm == 0 {
        "stopped".to_string()
    } else {
        format!("{rpm} rpm")
    }
}

/// "81 %, discharging".
/// A pool's kind in words.
fn pool_kind(kind: &str) -> &'static str {
    match kind {
        "btrfs" => "btrfs",
        "md" => "RAID",
        _ => "ZFS",
    }
}

/// "ZFS, ONLINE, 40 GB of 100 GB used" (the sizes only when it says).
pub fn pool_line(pool: &ghostship_proto::Pool) -> String {
    let mut line = format!("{}, {}", pool_kind(&pool.kind), pool.health.to_lowercase());
    let sized = |bytes: u64| size(i64::try_from(bytes).unwrap_or(i64::MAX));
    if pool.total > 0 && pool.used > 0 {
        line.push_str(&format!(
            ", {} of {} used",
            sized(pool.used),
            sized(pool.total)
        ));
    } else if pool.total > 0 {
        line.push_str(&format!(", {}", sized(pool.total)));
    }
    if pool.errors > 0 {
        line.push_str(&format!(", {} errors counted", pool.errors));
    }
    line
}

/// "Web (http): HTTP 200, 120 ms" or "Database (tcp): can't connect, failed 4 times".
pub fn check_line(check: &ghostship_proto::Check) -> String {
    if check.ok {
        format!("{}, {} ms", check.detail, check.millis)
    } else if check.failures > 1 {
        format!(
            "failed: {}, {} times in a row",
            check.detail, check.failures
        )
    } else {
        format!("failed: {}", check.detail)
    }
}

/// "Check Web (http) keeps failing: HTTP 503 (4 times in a row)".
pub fn condition_check(name: &str, kind: &str, detail: &str, failures: u32) -> String {
    format!("Check {name} ({kind}) keeps failing: {detail} ({failures} times in a row)")
}

/// "Pool tank (ZFS) is DEGRADED".
pub fn condition_pool(name: &str, kind: &str, health: &str, errors: u64) -> String {
    let kind = pool_kind(kind);
    if errors > 0 {
        format!("Pool {name} ({kind}) counted {errors} errors on its devices")
    } else {
        format!("Pool {name} ({kind}) is {}", health.to_lowercase())
    }
}

pub fn battery_line(percent: f32, state: &str) -> String {
    if state.is_empty() {
        format!("{percent:.0} %")
    } else {
        format!("{percent:.0} %, {}", state.to_lowercase())
    }
}

/// "0: 12 %, 1: 3 %" for the cores, busiest first would hide which is which,
/// so they stay in order.
pub fn cores_line(shares: &[f32]) -> String {
    shares
        .iter()
        .enumerate()
        .map(|(number, share)| format!("{number}: {share:.0} %"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// "12 % of a core, 300 MB of 2.0 GB, down 1 KB/s, up 2 KB/s" for a container.
pub fn container_usage_line(usage: &ghostship_proto::ContainerUsage) -> String {
    let memory = i64::try_from(usage.memory_used).unwrap_or(i64::MAX);
    let limit = i64::try_from(usage.memory_limit).unwrap_or(i64::MAX);
    let memory_words = if limit > 0 {
        used_of(memory, limit)
    } else {
        size(memory)
    };
    format!(
        "{:.0} % of a core, {memory_words}, {}",
        usage.cpu_percent,
        network_line(usage.receive, usage.send)
    )
}

/// "read 5 MB/s, write 1 MB/s" for a disk.
pub fn disk_io_line(read: u64, write: u64) -> String {
    format!("read {}, write {}", speed(read), speed(write))
}

pub fn percent(value: f64) -> String {
    format!("{value:.0} %")
}

pub fn celsius(value: f32) -> String {
    format!("{value:.0} °C")
}

/// A card's name, or the plain words if cleaning left none.
pub fn gpu_name(name: &str) -> &str {
    if name.trim().is_empty() {
        GPU_ONE
    } else {
        name
    }
}

/// One graphics card's line: its temperature, use and power, as far as it said.
/// "Healthy", "Failing" and so on for one drive, in words (never colour
/// alone), then what else it said: "Healthy · 34 °C · 35,120 hours on · 3
/// sectors moved".
pub fn drive_line(drive: &ghostship_proto::Drive) -> String {
    let state = match crate::machines::drive_trouble(drive) {
        Some((crate::machines::conditions::Level::Critical, _)) => "Failing",
        Some(_) => "Warning",
        None if drive.passed == Some(true) => "Healthy",
        None => "No verdict",
    };
    let mut parts = vec![state.to_string()];
    if let Some(temperature) = drive.temperature {
        parts.push(celsius(temperature));
    }
    if let Some(hours) = drive.power_on_hours {
        parts.push(format!("{hours} hours on"));
    }
    if let Some(wear) = drive.wear_percent {
        parts.push(format!("{wear} % worn"));
    }
    if let Some(spare) = drive.available_spare.filter(|spare| *spare < 100) {
        parts.push(format!("{spare} % spare left"));
    }
    for (count, what) in [
        (drive.reallocated, "sectors moved"),
        (drive.pending, "sectors waiting"),
        (drive.uncorrectable, "sectors unreadable"),
        (drive.media_errors, "media errors"),
    ] {
        if let Some(count) = count.filter(|count| *count > 0) {
            parts.push(format!("{count} {what}"));
        }
    }
    parts.join(" · ")
}

/// A drive's label: its device, and its model when known.
pub fn drive_name(drive: &ghostship_proto::Drive) -> String {
    if drive.model.is_empty() {
        drive.device.clone()
    } else {
        format!("{} ({})", drive.device, drive.model)
    }
}

pub fn gpu_line(temperature: Option<f32>, busy: Option<f32>, power: Option<f32>) -> String {
    let mut parts = Vec::new();
    if let Some(temperature) = temperature {
        parts.push(celsius(temperature));
    }
    if let Some(busy) = busy {
        parts.push(format!("{busy:.0} % busy"));
    }
    if let Some(power) = power {
        parts.push(format!("{power:.0} W"));
    }
    if parts.is_empty() {
        "No readings".to_string()
    } else {
        parts.join(", ")
    }
}

pub fn used_of(used: i64, total: i64) -> String {
    format!("{} of {}", size(used), size(total))
}

/// The commands for the machine to pair, with Bottleship's address and the
/// code.
pub fn snippet(address: &str, image: &str, code: &str) -> String {
    format!(
        "docker run -d --name ghostship --restart unless-stopped \\
  --read-only --cap-drop ALL --security-opt no-new-privileges:true \\
  --group-add \"$(stat -c %g /var/run/docker.sock)\" \\
  -v /var/run/docker.sock:/var/run/docker.sock \\
  --mount type=bind,src=/,dst=/disks/system,readonly,bind-recursive=disabled \\
  -v ghostship-data:/data \\
  -e GHOSTSHIP_BOTTLESHIP='{address}' \\
  -e GHOSTSHIP_PAIR_CODE='{code}' \\
  -e GHOSTSHIP_ALLOW=stats,temperatures,disks,containers \\
  {image}"
    )
}

pub fn pair_command(code: &str) -> String {
    format!("docker exec ghostship ghostship pair {code}")
}

pub const PODMAN_SOCKET_COMMAND: &str = "systemctl --user enable --now podman.socket";

/// Ghostship as a rootless Podman quadlet (2026-11-22: most alpha testers
/// run Podman). Tried on dev-box (Podman 5.4, 2026-11-22): pairing,
/// readings, disks, the container list, system services and restarting a
/// quadlet all worked. What that test settled:
/// - `UserNS=keep-id` with `User=%U:%G`: Ghostship runs as the account's own
///   uid inside and out. systemd's user bus checks that the uid a client
///   says it is matches the socket's, so as uid 0 (or the image's nonroot)
///   it refused Ghostship ("EXTERNAL rejected").
/// - `/` is bound read-only *recursively*: rootless Podman can't make a
///   non-recursive bind of `/` (the mounts under it are locked to the
///   user namespace; runc says "invalid argument"). Rootless, that only
///   shows what the account can already read.
/// - `%t` is the account's runtime folder (`/run/user/<uid>`).
///
/// The address only ever has the characters `address_ok` allows, and the
/// pairing code only letters, digits and `-`, so neither can break a line or
/// bring a `%` specifier. The code (#444) pairs on the first start and is
/// ignored after; once used it can't pair anything again.
pub fn podman_quadlet(address: &str, image: &str, code: &str) -> String {
    format!(
        "[Unit]
Description=Ghostship

[Container]
Image={image}
ContainerName=ghostship
ReadOnly=true
DropCapability=ALL
NoNewPrivileges=true
UserNS=keep-id
User=%U:%G
Volume=%t/podman/podman.sock:/var/run/docker.sock
Volume=%t/bus:/run/user-bus
Mount=type=bind,src=/,dst=/disks/system,ro=true
Volume=ghostship-data:/data:U
Environment=GHOSTSHIP_BOTTLESHIP={address}
Environment=GHOSTSHIP_PAIR_CODE={code}
Environment=GHOSTSHIP_ALLOW=stats,temperatures,disks,containers
Environment=GHOSTSHIP_SYSTEMD=unix:path=/run/user-bus
HealthCmd=[\"/usr/local/bin/ghostship\",\"healthcheck\"]
HealthInterval=60s
HealthStartPeriod=20s

[Service]
Restart=always

[Install]
WantedBy=default.target"
    )
}

pub const PODMAN_START: &str = "systemctl --user daemon-reload && systemctl --user start ghostship";

pub fn podman_pair_command(code: &str) -> String {
    format!("podman exec ghostship ghostship pair {code}")
}

pub const IMAGE: &str = "ghcr.io/theneighborhoodnerd/ghostship:latest";

pub fn labelled(label: &str, value: &str) -> String {
    format!("{label}: {value}")
}

pub fn state_line(state: &str, last_seen: &str) -> String {
    format!("{state} · {LAST_SEEN} {last_seen}")
}

pub fn system_line(os: &str, arch: &str) -> String {
    format!("{os} {arch}").trim().to_string()
}

pub fn status_line(status: &str, health: Option<&str>) -> String {
    match health {
        Some(health) => format!("{status} ({health})"),
        None => status.to_string(),
    }
}

pub fn list(items: &[String]) -> String {
    items.join(", ")
}

pub fn code_heading(name: &str) -> String {
    format!("{CODE_TITLE}: {name}")
}

pub fn load(value: f64) -> String {
    format!("{value:.2}")
}

/// A line graph of values 0 to 100 over time, drawn as an SVG polyline
/// (no JavaScript): its points (in a 600 by 120 box) and its summary in
/// words, which is also its accessible name.
pub fn graph(title: &str, points: &[(i64, f64)]) -> Option<(String, String)> {
    let line = polyline(points, 0.0, 100.0)?;
    let highest = points.iter().map(|(_, v)| *v).fold(0.0_f64, f64::max);
    #[allow(clippy::cast_precision_loss)]
    let average = points.iter().map(|(_, v)| *v).sum::<f64>() / points.len().max(1) as f64;
    let summary = format!(
        "{title}: average {}, highest {}",
        percent(average),
        percent(highest)
    );
    Some((line, summary))
}

/// A graph of a number with a unit (degrees, load, processor shares over
/// 100): the top of the box is the highest seen, but never less than
/// `least_top`, so a quiet line stays low.
pub fn number_graph(
    title: &str,
    points: &[(i64, f64)],
    least_top: f64,
    unit: &str,
) -> Option<(String, String)> {
    let highest = points.iter().map(|(_, v)| *v).fold(0.0_f64, f64::max);
    let line = polyline(points, 0.0, highest.max(least_top))?;
    #[allow(clippy::cast_precision_loss)]
    let average = points.iter().map(|(_, v)| *v).sum::<f64>() / points.len().max(1) as f64;
    let summary = format!("{title}: average {average:.1}{unit}, highest {highest:.1}{unit}");
    Some((line, summary))
}

/// A graph of speeds (bytes a second): the top of the box is the highest
/// speed seen, but never less than 100 KB/s, so a quiet line stays low.
pub fn speed_graph(title: &str, points: &[(i64, f64)]) -> Option<(String, String)> {
    let highest = points.iter().map(|(_, v)| *v).fold(0.0_f64, f64::max);
    let line = polyline(points, 0.0, highest.max(102_400.0))?;
    #[allow(clippy::cast_precision_loss)]
    let average = points.iter().map(|(_, v)| *v).sum::<f64>() / points.len().max(1) as f64;
    // Speeds are whole numbers of bytes: the rounding is for words only.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let summary = format!(
        "{title}: average {}, highest {}",
        speed(average as u64),
        speed(highest as u64)
    );
    Some((line, summary))
}

/// The points of a line graph over time, in the graph's box, with `low` at
/// the bottom and `high` at the top (values outside are kept to the edge).
/// A flat line (`high` = `low`) is drawn across the middle. Shared with the
/// history of widgets' numbers (step 49b).
pub fn polyline(points: &[(i64, f64)], low: f64, high: f64) -> Option<String> {
    let (first, last) = (points.first()?, points.last()?);
    let span = (last.0 - first.0).max(1);
    let range = high - low;
    let line: Vec<String> = points
        .iter()
        .map(|(at, value)| {
            #[allow(clippy::cast_precision_loss)]
            let x = (at - first.0) as f64 / span as f64 * GRAPH_WIDTH;
            let share = if range > 0.0 && range.is_finite() {
                ((value - low) / range).clamp(0.0, 1.0)
            } else {
                0.5
            };
            let y = GRAPH_HEIGHT - share * GRAPH_HEIGHT;
            format!("{x:.1},{y:.1}")
        })
        .collect();
    Some(line.join(" "))
}

pub const GRAPH_WIDTH: f64 = 600.0;
pub const GRAPH_HEIGHT: f64 = 120.0;
/// The graph's `viewBox`.
pub fn graph_box() -> String {
    format!("0 0 {GRAPH_WIDTH} {GRAPH_HEIGHT}")
}

pub const COL_ACTIONS: &str = "Actions";
pub const ALLOW_HEADING: &str = "What this machine allows";
pub const ALLOW_INTRO: &str = "Ghostship does only what its machine allows, and checks it itself. To change the list from here, give a code from the authenticator app you paired with this machine (or run ghostship unlock on the machine): changes are then open for 15 minutes. The first time, run ghostship qr on the machine and scan its code with the app. Ghostship, Bottleship and Caddy can never be stopped or restarted from here.";
pub const ALLOW_UNLOCKED: &str = "Changes are open until";
pub const ALLOW_CODE_LABEL: &str = "Code from the authenticator";
pub const ALLOW_CODE_HINT: &str = "Six digits. Not needed while changes are open.";
pub const CODE_BAD: &str = "The code should be six digits. Nothing was sent.";
pub const ALLOW_SAVE: &str = "Save what this machine allows";
pub const NOT_CONNECTED: &str = "The machine isn't connected, so nothing was done.";
pub const NO_ANSWER: &str = "The machine didn't answer in 30 seconds. It may or may not have happened: look at the container list in a minute.";
pub const DONE: &str = "Done";
pub const REFUSED: &str = "Refused";

/// The words for one allow-list word.
pub fn allow_word(word: &str) -> &'static str {
    match word {
        "stats" => "CPU, memory, load and uptime",
        "temperatures" => "Temperatures",
        "disks" => "Disk space",
        "gpus" => "Graphics cards (name, temperature, use, video memory, power)",
        "drives" => {
            "Drive health (SMART), from the file its host's timer writes (GHOSTSHIP_DRIVES_FILE)"
        }
        "units" => {
            "System services: whether the services its host named are running (GHOSTSHIP_UNITS)"
        }
        "unit_control" => {
            "Start, stop and restart those services (set on the machine only; needs a polkit rule)"
        }
        "containers" => "The container list",
        "start" => "Start containers",
        "stop" => "Stop containers",
        "restart" => "Restart containers",
        "logs" => "Read containers' logs",
        "update" => "Update containers (the newest image for the same tag; put back if it fails)",
        "watch" => "Watch Bottleship (send its \"isn't answering\" alert)",
        "devices" => "List the devices on its network (read only; nothing is sent)",
        "sweep" => "Look for devices in its one home subnet each hour (GHOSTSHIP_SUBNET)",
        "suricata" => "Read Suricata's intrusion alerts (GHOSTSHIP_SURICATA_EVE, read only)",
        "hostwatch" => {
            "Watch the machine itself: new ports, containers, changed files, failed SSH logins (set on the machine only)"
        }
        "services" => {
            "Check once a day which devices answer on SSH, the web and apps' usual ports (set on the machine only)"
        }
        "wake" => "Wake a device on its home subnet (Wake-on-LAN)",
        _ => "Something this Bottleship doesn't know",
    }
}

pub const NO_ANSWER_LOG: &str = "no answer: may have happened";
pub const NOT_CONNECTED_LOG: &str = "not connected: nothing done";

/// For the activity log: "restart sonarr", then what came of it.
pub fn outcome_log(what: &str, answer: &super::Answer) -> String {
    match answer {
        super::Answer::Done(_) => what.to_string(),
        super::Answer::Refused(_) => format!("{what} ({REFUSED})"),
        super::Answer::NotConnected => format!("{what} ({NOT_CONNECTED_LOG})"),
        super::Answer::NoAnswer => format!("{what} ({NO_ANSWER_LOG})"),
    }
}

/// For the activity log: a machine paired.
pub fn paired_log(hostname: &str) -> String {
    format!("paired (host {hostname})")
}

/// A container name as Docker allows them, checked before anything is sent.
pub fn container_name_ok(name: &str) -> bool {
    name.len() <= 128
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c))
}

/// What a request to Ghostship came to, in words.
pub fn answer(answer: &super::Answer) -> (bool, String) {
    match answer {
        super::Answer::Done(said) => (true, format!("{DONE}: {said}")),
        super::Answer::Refused(why) => (false, format!("{REFUSED}: {why}")),
        super::Answer::NotConnected => (false, NOT_CONNECTED.to_string()),
        super::Answer::NoAnswer => (false, NO_ANSWER.to_string()),
    }
}

/// For the activity log: "restart sonarr".
pub fn action_log(action: &str, container: &str) -> String {
    format!("{action} {container}")
}

/// For the activity log: "restart sonarr (Refused)".
pub fn refused_log(what: &str) -> String {
    format!("{what} ({REFUSED})")
}

pub const LOGS_LINK: &str = "Logs";
pub const LOGS_TITLE: &str = "Logs";
pub const LOGS_OWNER_ONLY: &str =
    "Only the Admin can read the logs of a machine the Admin added: logs often hold keys.";
pub const LOGS_INTRO: &str = "The newest lines this container wrote, newest last, with times in UTC. Nothing is kept: Bottleship asks the machine each time, and logs can hold secrets (common codes in web addresses are hidden, but not every secret can be recognised). With scripts on, new lines appear every 5 seconds. Common problems get a short explanation under their line.";
pub const LOGS_NONE: &str = "No lines yet.";
/// Before a known line's explanation (#31), and before what to try.
pub const LOG_HELP_SUMMARY: &str = "What this means:";
pub const LOG_HELP_TRY: &str = "Try:";
pub const LOGS_REFRESH: &str = "Refresh";
pub const LOGS_OFF: &str =
    "This machine doesn't allow reading logs (add \"logs\" in What this machine allows).";

pub const LOGS_STOPPED: &str = "New lines stopped: ";

/// "This machine doesn't allow \"update\"."
pub fn not_allowed(word: &str) -> String {
    format!("this machine doesn't allow \"{word}\" (add it in What this machine allows).")
}

/// A system service's state as a plain word.
pub fn unit_state(load: &str, active: &str) -> &'static str {
    match (load, active) {
        ("not-found", _) => "not found",
        ("masked", _) => "masked",
        (_, "active" | "reloading") => "running",
        (_, "inactive") => "stopped",
        (_, "failed") => "failed",
        (_, "activating") => "starting",
        (_, "deactivating") => "stopping",
        _ => "unknown",
    }
}

/// "jellyfin.service failed".
pub fn unit_failed(unit: &str) -> String {
    format!("The service {unit} failed")
}

/// "jellyfin.service stopped by itself".
pub fn unit_stopped(unit: &str) -> String {
    format!("The service {unit} stopped and wasn't asked to")
}

/// For the activity log: "restart service jellyfin.service".
pub fn unit_action_log(action: &str, unit: &str) -> String {
    format!("{action} service {unit}")
}

/// A Co-Admin started, stopped or restarted a service on a machine.
pub fn co_admin_unit(co_admin: &str, machine: &str, what: &str) -> String {
    format!("{co_admin} used {what} on {machine}")
}

pub const CONDITIONS_HEADING: &str = "Needs attention";
pub const CONDITION_SINCE: &str = "since";
pub const CRITICAL: &str = "Critical";
pub const WARNING: &str = "Warning";

/// "Disk system is 91 % full".
/// A drive whose own SMART check says it is failing.
pub fn condition_drive_failing(drive: &str) -> String {
    format!("Drive {drive} says it is failing (SMART). Back up what is on it and replace it")
}

/// An NVMe drive with its critical warning on.
pub fn condition_drive_warning(drive: &str) -> String {
    format!("Drive {drive} has a critical warning on (SMART). Back up what is on it")
}

/// A drive with sectors it can't read.
pub fn condition_drive_sectors(drive: &str, sectors: u64) -> String {
    format!("Drive {drive} has {sectors} sectors it can't read. Back up what is on it")
}

/// An NVMe drive that counted media errors.
pub fn condition_drive_errors(drive: &str) -> String {
    format!("Drive {drive} has counted media errors (SMART). Keep an eye on it")
}

pub fn condition_disk(disk: &str, percent: f64) -> String {
    format!("Disk {disk} is {percent:.0} % full")
}

/// "cpu is running hot: 86 °C now (warning from 80 °C, critical from 85 °C)".
pub fn condition_hot(sensor: &str, celsius: f32) -> String {
    use ghostship_proto::conditions::{HOT_CRITICAL, HOT_WARNING};
    format!(
        "{sensor} is running hot: {celsius:.0} °C now (warning from {HOT_WARNING:.0} °C held 5 minutes, critical from {HOT_CRITICAL:.0} °C)"
    )
}

/// "memory is nearly full: 93 % now (warning from 90 % held {minutes} minutes, critical from 97 %)".
pub fn condition_busy(
    subject: &str,
    value: f64,
    warning: f64,
    critical: f64,
    minutes: u32,
) -> String {
    match subject {
        "load" => format!(
            "The load is {value:.0} % of the machine's cores now (warning from {warning:.0} % held {minutes} minutes, critical from {critical:.0} %)"
        ),
        "network" => format!(
            "Network traffic is {value:.1} MB/s now (warning from {warning:.0} MB/s held {minutes} minutes, critical from {critical:.0} MB/s)"
        ),
        _ => {
            let what = if subject == "cpu" {
                BUSY_CPU
            } else {
                BUSY_MEMORY
            };
            format!(
                "{what} is nearly all used: {value:.0} % now (warning from {warning:.0} % held {minutes} minutes, critical from {critical:.0} %)"
            )
        }
    }
}

/// "Battery BAT0 is at 8 % and running down".
pub fn condition_battery(battery: &str, percent: f64) -> String {
    format!(
        "Battery {battery} is at {percent:.0} % and running down (warning from 20 %, critical from 10 %)"
    )
}

/// "Media server: more problems than alerts allowed in an hour".
pub fn condition_too_many(machine: &str) -> String {
    format!(
        "{machine}: more problems this hour than alerts are sent for; see its page in Settings, Machines"
    )
}

/// "sonarr keeps restarting", and the like.
pub fn condition_trouble(container: &str, trouble: ghostship_proto::conditions::Trouble) -> String {
    use ghostship_proto::conditions::Trouble;
    match trouble {
        Trouble::Restarting => format!("{container} keeps restarting"),
        Trouble::Unhealthy => format!("{container} fails its health check"),
        Trouble::Exited(code) => format!("{container} stopped with an error (exit code {code})"),
    }
}

pub const CONDITION_OFFLINE: &str = "Not heard from for 3 minutes or more";

/// An alert's subject: "Media server: Disk system is 91 % full (critical)".
pub fn condition_alert(machine: &str, detail: &str, level: super::conditions::Level) -> String {
    format!(
        "{machine}: {detail} ({})",
        super::conditions::level_key(level)
    )
}

/// "Media server: disk system is below 83 % again", and the like.
pub fn condition_cleared(machine: &str, kind: &str, subject: &str) -> String {
    use ghostship_proto::conditions::{DISK_MARGIN, DISK_WARNING};
    match kind {
        "offline" => format!("{machine} is answering again"),
        "disk" => format!(
            "{machine}: disk {subject} is below {:.0} % again",
            DISK_WARNING - DISK_MARGIN
        ),
        "temperature" => format!("{machine}: {subject} has cooled down"),
        "host" => format!("{machine}: no longer found: {subject}"),
        _ => match subject.strip_prefix(super::conditions::WATCHDOG) {
            Some(what) => format!("{machine}: {what} can no longer be reached around the gate"),
            None => format!("{machine}: {subject} is running normally again"),
        },
    }
}

/// One thing that went wrong while a machine was away.
pub struct AwayLine {
    pub detail: String,
    pub level: ghostship_proto::conditions::Level,
    pub times: u32,
    pub still: bool,
}

/// "14:02" (UTC) for a time in seconds.
fn clock(at: i64) -> String {
    let seconds = at.rem_euclid(86_400);
    format!("{:02}:{:02}", seconds / 3600, (seconds % 3600) / 60)
}

/// "3 hours 5 minutes", "2 days 4 hours", "under a minute".
fn how_long(seconds: i64) -> String {
    let (days, hours, minutes) = (
        seconds / 86_400,
        (seconds % 86_400) / 3600,
        (seconds % 3600) / 60,
    );
    let unit = |n: i64, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    match (days, hours, minutes) {
        (0, 0, 0) => "under a minute".to_string(),
        (0, 0, m) => unit(m, "minute", "minutes"),
        (0, h, m) => format!(
            "{} {}",
            unit(h, "hour", "hours"),
            unit(m, "minute", "minutes")
        ),
        (d, h, _) => format!("{} {}", unit(d, "day", "days"), unit(h, "hour", "hours")),
    }
}

/// "Disk system reached 91 % full".
pub fn away_disk(disk: &str, percent: f64) -> String {
    format!("Disk {disk} reached {percent:.0} % full")
}

/// "cpu ran hot (86 °C)".
pub fn away_hot(sensor: &str, celsius: f32) -> String {
    format!("{sensor} ran hot ({celsius:.0} °C)")
}

/// "12 Suricata alerts, see Settings, Security" (step 50). Never a rule's
/// name: these words also go out as an alert's subject.
pub fn away_intrusions(times: u32) -> String {
    if times == 1 {
        "1 Suricata alert, see Settings \u{2192} Security".to_string()
    } else {
        format!("{times} Suricata alerts, see Settings \u{2192} Security")
    }
}

/// What host watch saw while away (#73), in words.
pub fn away_host_watch(what: ghostship_proto::HostChange, subject: &str) -> String {
    use ghostship_proto::HostChange;
    match what {
        HostChange::Port => format!("a new port started listening: {subject}"),
        HostChange::Container => format!("a new container appeared: {subject}"),
        HostChange::Rights => format!("{subject} was given the machine's own powers"),
        HostChange::File => format!("{subject} changed"),
        HostChange::Ssh => "a burst of failed SSH logins".to_string(),
    }
}

pub const AWAY_SURICATA_STOPPED: &str = "Suricata stopped sending its health readings";

/// "sonarr kept restarting", and the like.
pub fn away_trouble(container: &str, trouble: ghostship_proto::conditions::Trouble) -> String {
    use ghostship_proto::conditions::Trouble;
    match trouble {
        Trouble::Restarting => format!("{container} kept restarting"),
        Trouble::Unhealthy => format!("{container} failed its health check"),
        Trouble::Exited(code) => format!("{container} stopped with an error (exit code {code})"),
    }
}

/// "sonarr's update was put back", and the like.
pub fn away_update(container: &str, outcome: ghostship_proto::UpdateOutcome) -> String {
    use ghostship_proto::UpdateOutcome;
    match outcome {
        UpdateOutcome::UpToDate => format!("{container} was already up to date"),
        UpdateOutcome::Updated => format!("{container} was updated"),
        UpdateOutcome::PutBack => format!("{container}'s update failed and was put back"),
        UpdateOutcome::NotUpdated => format!("{container} wasn't updated"),
        UpdateOutcome::Broken => format!("{container}'s update went wrong; check it by hand"),
    }
}

/// "While Media server couldn't reach Bottleship (3 hours 5 minutes, until
/// 19:10 UTC): Disk system reached 91 % full (critical), still so; sonarr
/// kept restarting, 3 times. Updates: …" At most 2,000 characters (an alert
/// shows the first 200).
pub fn away_summary(
    machine: &str,
    seconds: i64,
    now: i64,
    lines: &[AwayLine],
    updates: &[String],
) -> String {
    let mut lines: Vec<&AwayLine> = lines.iter().collect();
    lines.sort_by(|a, b| b.level.cmp(&a.level).then(b.still.cmp(&a.still)));
    let parts: Vec<String> = lines
        .iter()
        .map(|line| {
            let mut part = line.detail.clone();
            if line.level == ghostship_proto::conditions::Level::Critical {
                part.push_str(" (critical)");
            }
            if line.times > 1 {
                part.push_str(&format!(", {} times", line.times));
            }
            if line.still {
                part.push_str(", still so");
            }
            part
        })
        .collect();
    let mut text = format!(
        "While {machine} couldn't reach Bottleship ({}, until {} UTC):",
        how_long(seconds),
        clock(now)
    );
    if !parts.is_empty() {
        text.push(' ');
        text.push_str(&parts.join("; "));
        text.push('.');
    }
    if !updates.is_empty() {
        text.push_str(" Updates: ");
        text.push_str(&updates.join("; "));
        text.push('.');
    }
    if text.chars().count() > 2000 {
        let cut: String = text.chars().take(1990).collect();
        format!("{cut} (more)")
    } else {
        text
    }
}

/// "bottleship is published on every address (port 8585): it can be reached
/// without Caddy".
pub fn watchdog_protected(container: &str, port: u16) -> String {
    format!("{container} publishes port {port}: Ghostship needs no port. Remove it.")
}

/// "Sonarr can be opened around the gate: sonarr publishes port 8989 on
/// every address".
///
/// Long names are shortened first, so the whole sentence fits in a
/// condition's 200 characters and the port at its end survives (#75 reads
/// it back with [`around_gate_port`]).
pub fn watchdog_around_gate(app: &str, container: &str, port: u16) -> String {
    let app = short_name(app);
    let container = short_name(container);
    format!("{app} can be opened around the gate: {container} publishes port {port} to the network")
}

/// A name cut to [`NAME_MAX`] characters, "…" marking the cut.
fn short_name(name: &str) -> String {
    if name.chars().count() <= NAME_MAX {
        return name.to_string();
    }
    let mut cut: String = name.chars().take(NAME_MAX - 1).collect();
    cut.push('…');
    cut
}

/// The most of an app's or container's name a watchdog warning keeps.
const NAME_MAX: usize = 60;

/// The port a [`watchdog_around_gate`] detail names (#75), read from its
/// end: the container's name has no spaces, so the last "publishes port"
/// is the one written there, whatever the app is called. `None` for any
/// other detail, or one cut short (details are kept to 200 characters).
pub fn around_gate_port(detail: &str) -> Option<u16> {
    let (before, port) = detail
        .strip_suffix(" to the network")?
        .rsplit_once(" publishes port ")?;
    if !before.contains(" can be opened around the gate: ") {
        return None;
    }
    port.parse::<u16>().ok().filter(|port| *port != 0)
}

/// "Wrong authenticator codes for Media server reached the limit …".
pub fn wrong_codes_alert(machine: &str, for_the_day: bool) -> String {
    if for_the_day {
        format!(
            "{machine}: ten wrong authenticator codes today. Changes are refused until someone runs ghostship unlock on it."
        )
    } else {
        format!("{machine}: five wrong authenticator codes. Changes are refused for 15 minutes.")
    }
}

/// "Robin changed what Media server allows: stats, logs".
pub fn co_admin_allowed(co_admin: &str, machine: &str, allowed: &str) -> String {
    let allowed = if allowed.is_empty() {
        "nothing"
    } else {
        allowed
    };
    format!("{co_admin} changed what {machine} allows: {allowed}")
}

pub const WATCH_DOWN_TITLE: &str = "Bottleship isn't answering";
pub const WATCH_BACK_TITLE: &str = "Bottleship is answering again";

/// The watcher's alert when Bottleship stops answering.
pub fn watch_down(machine: &str) -> String {
    format!(
        "{machine} hasn't reached Bottleship for 5 minutes, and Bottleship's address doesn't answer. The ship may be down: check the machine it runs on."
    )
}

/// The watcher's alert when Bottleship answers again.
pub fn watch_back(machine: &str) -> String {
    format!("{machine} reaches Bottleship again.")
}

pub const WATCHER_HEADING: &str = "Watch Bottleship";
pub const WATCHER_INTRO: &str = "When Bottleship itself stops answering, it can't send its own alerts. One machine can do it instead: its Ghostship sends \"Bottleship isn't answering\" after 5 minutes, and \"answering again\" when it's back, to the notification services that ticked \"Bottleship itself stops answering\" (not email). Those services' addresses and tokens are copied to that machine.";
pub const WATCHER_NOT_ALLOWED_NOW: &str = "But it no longer allows \"watch\", so it has dropped its copy and won't send the alert. Add \"watch\" back, or choose another machine.";
pub const WATCHER_NOT_ALLOWED: &str =
    "This machine doesn't allow it: add \"watch\" to what it allows first.";

/// The Co-Admin notice for the Admin.
/// What the Admin is told when a Co-Admin makes a new pairing code (#125).
pub fn co_admin_new_code(co_admin: &str, machine: &str) -> String {
    format!("{co_admin} made a new pairing code for {machine}")
}

/// What the Admin is told when a Co-Admin removes a machine (#125).
pub fn co_admin_removed(co_admin: &str, machine: &str) -> String {
    format!("{co_admin} removed the machine {machine}")
}

pub fn co_admin_watcher(co_admin: &str, machine: &str, on: bool) -> String {
    if on {
        format!("{co_admin} made {machine} watch Bottleship (it gets a copy of the alert settings)")
    } else {
        format!("{co_admin} stopped {machine} watching Bottleship")
    }
}
pub const WATCHER_ON: &str = "This machine watches Bottleship.";
pub const WATCHER_OFF: &str = "This machine doesn't watch Bottleship.";

/// For the activity log.
pub fn watcher_log(on: bool) -> &'static str {
    if on {
        "watches Bottleship now"
    } else {
        "no longer watches Bottleship"
    }
}

/// An update alert's subject: "sonarr on Media server".
pub fn update_subject(container: &str, machine: &str) -> String {
    format!("{container} on {machine}")
}

/// For the activity log: "read sonarr's logs".
pub fn logs_log(container: &str) -> String {
    format!("read {container}'s logs")
}

/// Hides the values of what look like secrets in web addresses in a log
/// line, so a proxy's access log can't hand them to whoever reads it:
/// `?code=abc` → `?code=…`. A name counts as secret if it contains token,
/// key, secret, pass, code, sig, auth or session (X-Plex-Token,
/// access_token, X-Amz-Signature…); encoded and HTML-escaped addresses are
/// read too. Not every secret can be recognised.
pub fn redact(line: &str) -> String {
    const SECRET_PARTS: [&str; 8] = [
        "token", "key", "secret", "pass", "code", "sig", "auth", "session",
    ];
    // Encoded separators read as plain ones (a redirect address inside an
    // address), and HTML's &amp; as &.
    let mut plain = String::with_capacity(line.len());
    let mut rest = line;
    while !rest.is_empty() {
        let lower = rest
            .get(..5)
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        let (swap, skip) = if lower.starts_with("%3f") {
            ("?", 3)
        } else if lower.starts_with("%26") {
            ("&", 3)
        } else if lower.starts_with("%3d") {
            ("=", 3)
        } else if lower == "&amp;" {
            ("&", 5)
        } else {
            let first = rest.chars().next().map_or(1, char::len_utf8);
            plain.push_str(rest.get(..first).unwrap_or(""));
            rest = rest.get(first..).unwrap_or("");
            continue;
        };
        plain.push_str(swap);
        rest = rest.get(skip..).unwrap_or("");
    }
    let mut out = String::with_capacity(plain.len());
    let mut rest = plain.as_str();
    while let Some(at) = rest.find(['?', '&', '#', ';']) {
        let (before, from) = rest.split_at(at);
        out.push_str(before);
        let (mark, after) = from.split_at(1);
        out.push_str(mark);
        let name_end = after.find('=').unwrap_or(0);
        let name = after.get(..name_end).unwrap_or("");
        let lower = name.to_ascii_lowercase();
        let is_secret = name_end > 0
            && name.len() <= 64
            && !name.contains(|c: char| c.is_whitespace() || "?&#;".contains(c))
            && SECRET_PARTS.iter().any(|part| lower.contains(part));
        if is_secret {
            out.push_str(name);
            out.push_str("=…");
            let value = after.get(name_end + 1..).unwrap_or("");
            let end = value
                .find(|c: char| "&#;\"'<>".contains(c) || c.is_whitespace())
                .unwrap_or(value.len());
            rest = value.get(end..).unwrap_or("");
        } else {
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// "Logs: sonarr on Media server".
pub fn logs_heading(container: &str, machine: &str) -> String {
    format!("{LOGS_TITLE}: {container} on {machine}")
}

/// A line's level, for its colour: "error", "warning" or "info".
pub fn log_level(text: &str, error_stream: bool) -> &'static str {
    let lower = text.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| lower.contains(word));
    if has(&["error", "fatal", "panic", "critical", "[err", " err "]) {
        "error"
    } else if error_stream || has(&["warn", "[wrn"]) {
        "warning"
    } else {
        "info"
    }
}

/// "22:01:02" (UTC) for a line's time, or nothing.
pub fn log_time(at_ns: i64) -> String {
    if at_ns <= 0 {
        return String::new();
    }
    let seconds = (at_ns / 1_000_000_000).rem_euclid(86_400);
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        (seconds % 3600) / 60,
        seconds % 60
    )
}

// The container map (step 51).
pub const MAP_TITLE: &str = "Containers";
pub const MAP_INTRO: &str = "What each machine runs, as its Ghostship last reported it: Podman pods and compose projects, their containers, and for each app behind Caddy the way in from the internet.";
pub const MAP_INTRO_MORE: &str = "Containers' settings and passwords are never read for this.";
pub const MAP_NO_MACHINES: &str = "No machines with Ghostship yet.";
pub const MAP_ADD_MACHINE: &str = "Add one under Machines.";
pub const MAP_ALL_MACHINES: &str = "All machines";
pub const MAP_NOT_ALLOWED: &str =
    "This machine doesn't allow \"containers\", so its Ghostship sends no container list.";
pub const MAP_NO_DETAILS: &str = "Pods, networks, images and quadlet files show once this machine's Ghostship has sent them (it is asked when it connects, and every 10 minutes). An older Ghostship doesn't send them: update it.";
pub const MAP_DETAILS_FROM: &str = "Details from";
pub const MAP_TRUNCATED: &str =
    "This machine has more than the map can show: some containers, images or files are left out.";
pub const MAP_LABEL: &str = "A map of each machine: its pods and compose projects, their containers, and the apps that reach them through Caddy. The tables below list the same, with more detail.";
pub const MAP_SHOW: &str = "Show the map";
pub const MAP_INTERNET: &str = "Internet";
pub const MAP_ALONE: &str = "On its own";
pub const MAP_POD: &str = "Pod";
pub const MAP_PROJECT: &str = "Compose project";
pub const MAP_GATED: &str = "through the gate";
pub const MAP_OPEN: &str = "open to everyone, no gate";
pub const MAP_CONTAINERS: &str = "Containers";
pub const MAP_IMAGES: &str = "Images";
pub const MAP_NETWORKS: &str = "Networks";
pub const MAP_QUADLETS: &str = "Quadlet files";
pub const MAP_COL_CONTAINER: &str = "Container";
pub const MAP_COL_GROUP: &str = "Pod or project";
pub const MAP_COL_STATE: &str = "State";
pub const MAP_COL_IMAGE: &str = "Image";
pub const MAP_COL_PORTS: &str = "Published ports";
pub const MAP_COL_NETWORKS: &str = "Networks";
pub const MAP_COL_MOUNTS: &str = "Folders and volumes";
pub const MAP_COL_DEPENDS: &str = "Depends on";
pub const MAP_COL_QUADLET: &str = "Quadlet file";
pub const MAP_COL_WAY_IN: &str = "Way in";
pub const MAP_COL_WARNINGS: &str = "Warnings";
pub const MAP_COL_TAG: &str = "Tag";
pub const MAP_COL_ID: &str = "Id";
pub const MAP_COL_SIZE: &str = "Size";
pub const MAP_COL_MADE: &str = "Made";
pub const MAP_COL_USED_BY: &str = "Used by";
pub const MAP_COL_NEWER: &str = "Newer at its registry";
pub const MAP_NEWER_YES: &str = "Yes";
pub const MAP_NEWER_NO: &str = "No, up to date";
pub const MAP_NEWER_UNKNOWN: &str = "Not known";
pub const MAP_COL_DRIVER: &str = "Driver";
pub const MAP_COL_SUBNETS: &str = "Subnets";
pub const MAP_COL_FILE: &str = "File";
pub const MAP_COL_KIND: &str = "Kind";
pub const MAP_COL_SETTINGS: &str = "Settings read";
pub const MAP_UNUSED: &str = "unused";
pub const MAP_DANGLING: &str = "no tag";
pub const MAP_READ_ONLY: &str = "read-only";
pub const MAP_SOCKET: &str = "the container socket";
pub const MAP_AUTO_UPDATE: &str = "updates itself";
pub const MAP_PODMAN_NOTE: &str = "Podman doesn't report networks and folders through the connection Ghostship uses, so they are empty for Podman containers.";
pub const MAP_NO_IMAGES: &str = "No images reported.";
pub const MAP_NO_QUADLETS: &str = "No quadlet files read. To show them, give Ghostship the quadlet folders read-only and name them in GHOSTSHIP_QUADLETS (see the Ghostship guide).";
pub const MAP_MACHINE_LINK: &str = "Container map";

pub const MAP_ARROW: &str = " → ";
pub fn map_state(state: &str, health: &str) -> String {
    format!("{state}, {health}")
}
pub fn map_way_on(open: bool, upstream: &str) -> String {
    format!(
        "Caddy → {} → {upstream}",
        if open { MAP_OPEN } else { MAP_GATED }
    )
}
pub fn map_way_in(address: &str, open: bool, upstream: &str) -> String {
    format!("{address} → {}", map_way_on(open, upstream))
}
pub fn map_group_detail(kind: Option<&str>, count: usize) -> String {
    match kind {
        Some(kind) => format!("{kind}, {count}"),
        None => count.to_string(),
    }
}
/// A container's line on the map: its image and ports, marked when it has a
/// warning.
pub fn map_container_detail(image: &str, ports: &[String], warned: bool) -> String {
    let mut detail = image.to_string();
    if !ports.is_empty() {
        detail.push_str(" · ");
        detail.push_str(&list(ports));
    }
    if warned {
        format!("⚠ {detail}")
    } else {
        detail
    }
}
pub fn map_path_row(address: &str) -> String {
    format!("→ {address}")
}
pub fn map_show_all_of(count: usize, group: &str) -> String {
    format!("Show all {count}: {group}")
}
pub fn map_more(count: usize) -> String {
    format!("{count} more")
}

// Host watch (step 51c): what each finding says.
pub fn host_new_port(machine: &str, port: &str) -> String {
    format!("{machine}: a new port is listening: {port}. If you didn't open it, find out what did.")
}
pub fn host_new_container(machine: &str, container: &str) -> String {
    format!("{machine}: a new container, {container}, appeared without Bottleship starting it.")
}
pub fn host_new_image(machine: &str, image: &str) -> String {
    format!("{machine}: a new image, {image}, appeared.")
}
pub fn host_socket(machine: &str, container: &str) -> String {
    format!(
        "{machine}: {container} has the container socket, so it can do anything on the machine."
    )
}
pub fn host_privileged(machine: &str, container: &str) -> String {
    format!("{machine}: {container} runs privileged, so it can do anything on the machine.")
}
pub fn host_network(machine: &str, container: &str) -> String {
    format!("{machine}: {container} uses the machine's own network, around its firewall rules.")
}
pub fn host_strong_rights(machine: &str, container: &str, caps: &[String]) -> String {
    format!(
        "{machine}: {container} was given {}, about as strong as privileged mode.",
        caps.join(", ")
    )
}
pub fn host_processes(machine: &str, container: &str) -> String {
    format!("{machine}: {container} shares the machine's processes, so it can reach into them.")
}
pub fn host_root(machine: &str, container: &str, folders: &[String]) -> String {
    format!(
        "{machine}: {container} has the machine's own system folders mounted in ({}), which can include the container socket.",
        folders.join(", ")
    )
}
pub fn host_devices(machine: &str, container: &str, devices: &[String]) -> String {
    format!(
        "{machine}: {container} has devices from the machine ({}); a graphics card for video is common, a disk or memory is not.",
        devices.join(", ")
    )
}
pub fn host_file_changed(machine: &str, path: &str) -> String {
    format!("{machine}: {path} changed.")
}
pub fn host_file_new(machine: &str, path: &str) -> String {
    format!("{machine}: a new file, {path}.")
}
pub fn host_file_gone(machine: &str, path: &str) -> String {
    format!("{machine}: {path} is gone.")
}
pub fn host_ssh(machine: &str, failed: u32, sources: &[String]) -> String {
    if sources.is_empty() {
        format!("{machine}: {failed} failed SSH logins in the last few minutes.")
    } else {
        format!(
            "{machine}: {failed} failed SSH logins in the last few minutes, from {}.",
            sources.join(", ")
        )
    }
}
pub fn host_file_twice(machine: &str, path: &str) -> String {
    format!("{machine}: two different files show as {path}: one may be posing as the other.")
}
pub fn host_watch_off(machine: &str) -> String {
    format!(
        "{machine}: host watch was turned off on the machine itself, and what it knew was forgotten."
    )
}
pub const HOST_EXPECTED_BUTTON: &str = "Expected";
pub const HOST_EXPECTED_DONE: &str = "Marked expected: it won't be warned about again.";
pub const HOST_EXPECTED_GONE: &str = "That warning is no longer there.";
pub const HOST_EXPECTED_ADMIN_ONLY: &str =
    "Only the Admin can mark this expected: it gives a container the whole machine.";

pub fn expected_log(subject: &str) -> String {
    format!("marked expected: {subject}")
}
pub fn co_admin_expected(co_admin: &str, machine: &str, subject: &str) -> String {
    format!("{co_admin} marked a host watch warning on {machine} as expected: {subject}")
}

// Waking a device (step 52).
pub const WAKE_NOT_FROM_THERE: &str = "That machine can't wake this device: it doesn't allow \"wake\", or hasn't seen the device on its network.";
pub fn wake_log(mac: &str) -> String {
    format!("sent a wake packet to {mac}")
}
pub fn co_admin_wake(co_admin: &str, machine: &str, mac: &str, sent: bool) -> String {
    if sent {
        format!("{co_admin} had {machine} send a wake packet to {mac}")
    } else {
        format!("{co_admin} tried to have {machine} wake {mac}")
    }
}

// The machines table: search, filter, order.
pub const COL_DISK: &str = "Disk";
pub const COL_TEMPERATURE: &str = "Temperature";
pub const COL_LOAD: &str = "Load";
pub const COL_GPU: &str = "Graphics";
pub const COL_VERSION: &str = "Version";
pub const FILTER_SEARCH: &str = "Search by name";
pub const FILTER_SHOW: &str = "Show";
pub const FILTER_NONE: &str = "No machine matches. Clear the search or choose All machines.";
pub const LEVEL_WARNING: &str = "warning";
pub const LEVEL_CRITICAL: &str = "critical";

/// What the "Show" choice says.
pub fn show_label(show: super::table::Show) -> &'static str {
    use super::table::Show;
    match show {
        Show::All => "All machines",
        Show::Connected => "Connected",
        Show::Offline => "Offline",
        Show::Waiting => "Waiting to pair",
        Show::Alerting => "Over a warning limit",
    }
}

/// A column's heading.
pub fn column_label(column: super::table::Column) -> &'static str {
    use super::table::Column;
    match column {
        Column::Name => COL_NAME,
        Column::State => COL_STATE,
        Column::Cpu => COL_CPU,
        Column::Memory => COL_MEMORY,
        Column::Disk => COL_DISK,
        Column::Temperature => COL_TEMPERATURE,
        Column::Gpu => COL_GPU,
        Column::Load => COL_LOAD,
        Column::Version => COL_VERSION,
        Column::LastSeen => LAST_SEEN,
    }
}

/// A measure with the level it is at said in words (never by colour alone).
pub fn with_level(value: &str, level: Option<ghostship_proto::conditions::Level>) -> String {
    use ghostship_proto::conditions::Level;
    match level {
        None => value.to_string(),
        Some(Level::Warning) => format!("{value} ({LEVEL_WARNING})"),
        Some(Level::Critical) => format!("{value} ({LEVEL_CRITICAL})"),
    }
}

// Alert limits for one machine.
pub const LIMITS_HEADING: &str = "Alert limits";
pub const LIMITS_INTRO: &str = "When this machine warns you. A warning is raised when the level is held at or above the first number; critical, at or above the second. Disk use warns at once; the others must be held for the minutes you set (five for temperature and ten for the rest when you set none, up to sixty). Load is the machine's one-minute load average as a share of its cores. Network traffic counts every connection, both ways, and the standard limit is so high that it raises nothing until you set a lower one.";
pub const LIMITS_WARNING: &str = "Warn at";
pub const LIMITS_CRITICAL: &str = "Critical at";
pub const STAND_IN_TYPE: &str = "text/html; charset=utf-8";
pub const STAND_IN_DISPOSITION: &str = "attachment; filename=\"ship-down.html\"";
pub const STAND_IN_LINK: &str = "Download the stand-in page";
pub const STAND_IN_HINT: &str =
    "A second machine can show it when this whole machine is down; the guide is docs/TAKEOVER.md.";
pub const LIMITS_MINUTES: &str = "Held for (minutes)";
pub const LIMITS_AT_ONCE: &str = "at once";
pub const LIMITS_ALL_HEADING: &str = "Alert limits for every machine";
pub const LIMITS_ALL_INTRO: &str = "Set the same limits on all the machines at once. It replaces each machine's own limits for the kinds below.";
pub const LIMITS_ALL_LOG: &str = "set the alert limits of every machine";
pub const LIMITS_ALL_SUBJECT: &str = "every machine";
pub const LIMITS_DISK: &str = "Disk use (%)";
pub const LIMITS_HOT: &str = "Temperature (°C)";
pub const LIMITS_CPU: &str = "Processor use (%)";
pub const LIMITS_MEMORY: &str = "Memory use (%)";
pub const LIMITS_LOAD: &str = "Load (% of the cores)";
pub const LIMITS_NETWORK: &str = "Network traffic (MB/s)";
pub const LIMITS_STANDARD: &str = "Standard limits are in use for everything.";
pub const LIMITS_OWN: &str = "Some limits are set for this machine; the rest are standard.";
pub const LIMITS_SAVED: &str = "The limits are saved.";
pub const LIMITS_REFUSED: &str = "Nothing was saved: each critical limit must be above its warning limit, and a percentage can't be over 100.";

/// What a limit is about, as shown.
pub fn limit_label(kind: super::limits::Kind) -> &'static str {
    use super::limits::Kind;
    match kind {
        Kind::Disk => LIMITS_DISK,
        Kind::Hot => LIMITS_HOT,
        Kind::Cpu => LIMITS_CPU,
        Kind::Memory => LIMITS_MEMORY,
        Kind::Load => LIMITS_LOAD,
        Kind::Network => LIMITS_NETWORK,
    }
}

/// A number box's name for a screen reader.
pub fn limit_field(kind: super::limits::Kind, part: &str) -> String {
    format!("{}: {part}", limit_label(kind))
}

pub const LIMITS_LOG: &str = "changed the alert limits";
pub const LIMITS_RESET_LOG: &str = "went back to the standard alert limits";
pub fn co_admin_limits(co_admin: &str, machine: &str) -> String {
    format!("{co_admin} changed the alert limits of {machine}")
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_port_comes_back_from_an_around_the_gate_warning() {
        let detail = watchdog_around_gate("Sonarr", "sonarr", 8989);
        assert_eq!(around_gate_port(&detail), Some(8989));
        // An app's name can't fool it: the last one counts.
        let tricky = watchdog_around_gate("X publishes port 1 to the network", "c-1", 8096);
        assert_eq!(around_gate_port(&tricky), Some(8096));
        // Other warnings, and one cut short, name no port.
        assert_eq!(
            around_gate_port(&watchdog_protected("ghostship", 9000)),
            None
        );
        let cut: String = detail.chars().take(detail.chars().count() - 3).collect();
        assert_eq!(around_gate_port(&cut), None);
        assert_eq!(
            around_gate_port("sonarr publishes port 1 to the network"),
            None
        );
        // Long names are shortened, so the port survives the 200-character cut.
        let long = watchdog_around_gate(&"A".repeat(500), &"c".repeat(500), 65535);
        assert!(long.chars().count() <= 200, "{}", long.chars().count());
        assert_eq!(around_gate_port(&long), Some(65535));
        assert_eq!(
            around_gate_port(&watchdog_around_gate("A", "a", 0)),
            None,
            "no port 0"
        );
    }

    #[test]
    fn secrets_in_addresses_are_hidden() {
        assert_eq!(
            redact(r#"GET /login/reset?code=Ab3_x-9 HTTP/1.1" 200 /join?x=1&token=zzz&ok=yes"#),
            r#"GET /login/reset?code=… HTTP/1.1" 200 /join?x=1&token=…&ok=yes"#
        );
        assert_eq!(
            redact("no secrets? here & there"),
            "no secrets? here & there"
        );
        assert_eq!(
            redact("/email/confirm?CODE=abc#top"),
            "/email/confirm?CODE=…#top"
        );
        assert_eq!(log_time(1_795_039_262_123_456_789), "22:01:02");
        use ghostship_proto::conditions::Level;
        let lines = [
            AwayLine {
                detail: "sonarr kept restarting".into(),
                level: Level::Warning,
                times: 3,
                still: false,
            },
            AwayLine {
                detail: "Disk system reached 91 % full".into(),
                level: Level::Critical,
                times: 1,
                still: true,
            },
        ];
        assert_eq!(
            away_summary(
                "Media server",
                3 * 3600 + 300,
                68_400,
                &lines,
                &["sonarr's update was put back: it stopped".to_string()]
            ),
            "While Media server couldn't reach Bottleship (3 hours 5 minutes, until 19:00 UTC): Disk system reached 91 % full (critical), still so; sonarr kept restarting, 3 times. Updates: sonarr's update was put back: it stopped."
        );
        assert_eq!(how_long(30), "under a minute");
        assert_eq!(how_long(2 * 86_400 + 3600), "2 days 1 hour");
    }

    /// The quadlet as tried on dev-box (rootless Podman 5.4, 2026-11-22):
    /// each of these lines was needed there, and each one left out broke it.
    #[test]
    fn the_podman_file_is_the_one_that_worked_rootless() {
        let file = podman_quadlet("http://192.168.1.10:8585", IMAGE, "AB12-CD34-EF56-GH78");
        for line in [
            "Image=ghcr.io/theneighborhoodnerd/ghostship:latest",
            "ContainerName=ghostship",
            "UserNS=keep-id",
            "User=%U:%G",
            "Volume=%t/podman/podman.sock:/var/run/docker.sock",
            "Volume=%t/bus:/run/user-bus",
            "Mount=type=bind,src=/,dst=/disks/system,ro=true",
            "Volume=ghostship-data:/data:U",
            "Environment=GHOSTSHIP_BOTTLESHIP=http://192.168.1.10:8585",
            "Environment=GHOSTSHIP_PAIR_CODE=AB12-CD34-EF56-GH78",
            "Environment=GHOSTSHIP_SYSTEMD=unix:path=/run/user-bus",
            "HealthCmd=[\"/usr/local/bin/ghostship\",\"healthcheck\"]",
            "ReadOnly=true",
            "DropCapability=ALL",
            "NoNewPrivileges=true",
            "WantedBy=default.target",
        ] {
            assert!(file.lines().any(|had| had == line), "{line}");
        }
        // Rootless Podman can't make a non-recursive bind of /, and root
        // inside can't use the account's bus.
        assert!(!file.contains("nonrecursive"));
        assert!(!file.contains("User=0"));
        assert_eq!(
            podman_pair_command("AB12-CD34"),
            "podman exec ghostship ghostship pair AB12-CD34"
        );
        // #444: starting it is all; no exec to type.
        assert!(!PODMAN_START.contains("exec"));
    }

    /// #444: the Docker command carries the code too, so starting it pairs.
    #[test]
    fn the_docker_command_carries_the_pairing_code() {
        let command = snippet("http://192.168.1.10:8585", IMAGE, "AB12-CD34-EF56-GH78");
        assert!(command.contains("-e GHOSTSHIP_PAIR_CODE='AB12-CD34-EF56-GH78'"));
        assert!(command.contains("-e GHOSTSHIP_BOTTLESHIP='http://192.168.1.10:8585'"));
    }
}

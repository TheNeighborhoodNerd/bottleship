//! The words Ghostship's pages and refusals use (kept here, not in
//! `web/pages`, like other modules' words).

pub const PAIR_TOO_MANY: &str = "Too many pairing attempts just now. Wait a minute and try again.";
pub const PAIR_REFUSED: &str =
    "The code is wrong, used or out of date. Make a new one in Bottleship.";
pub const PAIR_TRY_AGAIN: &str = "Bottleship couldn't save the pairing. Try again.";
pub const SESSION_REFUSED: &str = "Bottleship couldn't check this host's key.";
pub const SESSION_BUSY: &str =
    "Bottleship has as many hosts connected as it can take just now. Trying again shortly.";
pub const SESSION_UNKNOWN: &str = "Bottleship doesn't know this host (it was removed, or Bottleship was reinstalled). Pair it again.";

pub const TITLE: &str = "Hosts";
/// The page in Settings, so it isn't taken for the menu's Hosts.
pub const SETTINGS_TITLE: &str = "Host settings";
pub const INTRO: &str = "Ghostship is a small companion container, one on each host. It is optional: without it, Bottleship has no host stats, container care or watchdog.";
pub const INTRO_MORE: &str = "It connects out to Bottleship (it opens no port), proves who it is, and reports the host's readings. It does only what that host's own settings allow.";
pub const NONE: &str = "No hosts yet.";
pub const ADD_HEADING: &str = "Add a host";
/// The Hosts page's button to it.
pub const ADD_HOST_BUTTON: &str = "Add host";
pub const ADD_NAME: &str = "Name";
pub const ADD_NAME_HINT: &str = "What you call it, like \"Media server\" or \"Pi in the hall\".";
pub const ADD_ADDRESS: &str = "Bottleship's address, as that host reaches it";
pub const ADD_ADDRESS_HINT: &str =
    "Like http://192.168.1.10:8585, or https://your-domain if it goes through Caddy.";
pub const ADD_BUTTON: &str = "Add and show the pairing code";
pub const NAME_MISSING: &str = "Give the host a name.";
pub const NAME_TOO_LONG: &str = "Use at most 60 characters.";
pub const TOO_MANY: &str = "Bottleship has as many hosts as it can keep (50).";
pub const ADDRESS_BAD: &str = "Give an address starting with http:// or https://.";

pub const CODE_TITLE: &str = "Pair the host";
pub const CODE_INTRO: &str = "On that host, start Ghostship with the file or command below: the code is in it, and Ghostship pairs itself when it first starts. The code works once, for 10 minutes. It gives Ghostship the container socket for the container list (with Podman also systemd's bus and your quadlet files, for containers systemd runs), and what it reads the system disk's space from, read-only.";
pub const CODE_PODMAN: &str = "With Podman (recommended)";
pub const CODE_PODMAN_SOCKET: &str = "Once, as the account that runs your containers, make the folder for the file and switch on Podman's socket so Ghostship can see them:";
pub const CODE_PODMAN_SAME_MACHINE: &str = "On the host that runs Bottleship itself, a Podman container can't reach Bottleship at the host's own address. There, change the GHOSTSHIP_BOTTLESHIP line to http://host.containers.internal:8585 (with Bottleship's port, if you changed it).";
pub const CODE_PODMAN_BUS: &str = "Ghostship also uses your account's own D-Bus session (the file /run/user/<id>/bus) to restart containers. On a fresh Debian or Ubuntu install it with sudo apt install dbus-user-session and sign in again; without it the file fails with \"statfs /run/user/1000/bus: no such file or directory\".";
pub const CODE_PODMAN_FILE: &str = "Put this in ~/.config/containers/systemd/ghostship.container:";
pub const CODE_PODMAN_START: &str = "Start it. It pairs itself:";
pub const CODE_PODMAN_LINGER: &str = "If this host doesn't run Bottleship, also run sudo loginctl enable-linger $USER once, so Ghostship keeps running when you're signed out.";
pub const CODE_DOCKER: &str = "With Docker";
pub const CODE_DOCKER_DISKS: &str = "This shows the space of the system disk only. For each other disk, put a line like this one above the last line before you run it, with that disk's own folder and a name:";
pub const DOCKER_DISK_LINE: &str =
    "  --mount type=bind,src=/mnt/films,dst=/disks/films,readonly,bind-recursive=disabled \\";
pub const CODE_PODMAN_DISKS: &str = "This shows the space of the system disk. For each other disk, put a line like this one under [Container], with that disk's own folder and a name:";
/// For a host whose other disks Bottleship knows: they are in the file.
pub const FILE_DISKS_IN: &str = "The other disks this host shows have their line in it already. Take out the line of a disk that isn't always there: Ghostship doesn't start without its folder. For another disk, add a line like this one:";
/// One disk, read-only and by itself. Keep all three options.
pub const PODMAN_DISK_LINE: &str = "Mount=type=bind,src=/mnt/films,dst=/disks/films,ro=true,bind-nonrecursive=true,bind-propagation=private";
/// The disks left out of the file for Podman in an account of its own, with
/// the setup command's reason (`scripts/bottleship-setup.sh`).
#[must_use]
pub fn disks_left_out(folders: &[String]) -> String {
    let (names, inside) = match folders {
        [rest @ .., last] if !rest.is_empty() => {
            ([&rest.join(", "), " or ", last].concat(), "each of them")
        }
        _ => (folders.concat(), "it"),
    };
    format!(
        "It can't show {names}: something else is mounted inside {inside}, and Podman in your own account can't share the one without the other."
    )
}
/// Rootless Podman refuses such a folder.
pub const DISK_INSIDE_DISK: &str = "In your own account, a disk with another disk mounted inside its folder can't be added: Ghostship wouldn't start. Give a folder on it that has none inside.";
pub const CODE_PAIR: &str = "It pairs itself when it starts. If it didn't (Ghostship's log says why), pair it by hand within the 10 minutes, or make a new code:";
pub const CODE_THEN: &str = "Readings start as soon as it has paired. To let Bottleship change what the host allows later, run ghostship qr on the host once and scan its code with an authenticator app. Its secret stays on that host.";
pub const CODE_CHECK: &str = "Once it has paired, check that the host's page shows your host's own name, so you know the code wasn't used by another one.";
pub const CODE_CHECK_LINK: &str = "Open the host's page";
pub const CODE_SOCKET_NOTE: &str = "Whoever holds the container socket, or with Podman systemd's bus, can do anything on that host (with Podman in your own account: anything that account can). Ghostship keeps it safe by opening no port, obeying only Bottleship's signed requests, and doing only what its own settings allow.";
/// Before the files (#628): what they hold besides, and how to do without.
pub const LOOKS_IN_FILE: &str = "Each file also has lines for things Ghostship can only look at, where the host has them. They stay off unless you tick them or turn them on with this host's code. To leave one out, delete its lines before you start Ghostship:";
pub const LOOKS_LOGS: &str =
    "The system logs, which can hold passwords: every line with journal or JOURNAL_GROUP.";
pub const LOOKS_SURICATA: &str = "Intrusion alerts: every line with suricata or SURICATA_GROUP.";
pub const LOOKS_BUS: &str = "Disks, network settings and accounts, with Docker: the line with system_bus_socket. Podman as root has that line for restarting containers, and Podman in your own account doesn't have it.";
pub const READINGS_ONLY: &str = "These lines are in the file even when you allow only readings, so that you can turn containers and what only looks on later with a code. If you only want readings, leave them out:";
/// Which lines, for each file: every line with one of the texts it names.
pub const READINGS_ONLY_ROOT: &str = "Podman as root: every line with podman.socket, /run/podman, system_bus_socket, /quadlets, journal, suricata, apparmor or _GROUP.";
pub const READINGS_ONLY_OWN: &str = "Podman in your own account: every line with /run/podman, /run/user-bus, /quadlets, journal, suricata or keep-groups.";
pub const READINGS_ONLY_DOCKER: &str =
    "Docker: every line with docker.sock, journal, suricata or system_bus_socket.";
pub const READINGS_ONLY_LATER: &str = "If GHOSTSHIP_ALLOW has containers in it, take that word out too. To see any of it later, put the whole file in place again.";
pub const BACK: &str = "Back to Hosts";

pub const STATE_WAITING: &str = "Waiting to pair";
pub const STATE_CONNECTED: &str = "Connected";
pub const STATE_OFFLINE: &str = "Not connected";
pub const LAST_SEEN: &str = "Last heard from";
pub const NEVER: &str = "never";
pub const COL_NAME: &str = "Host";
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
pub const CHART_GPU: &str = "Graphics";
pub const CHART_GPU_SUB: &str = "how busy each graphics card is";
pub const CHART_FANS_SUB: &str = "the speed of each fan";
pub const CHART_GPU_HEAT: &str = "Graphics temperature";
pub const CHART_GPU_HEAT_SUB: &str = "each graphics card";
pub const CHART_GPU_MEMORY: &str = "Graphics memory";
pub const CHART_GPU_MEMORY_SUB: &str = "video memory in use";
pub const CHART_GPU_POWER: &str = "Graphics power";
pub const CHART_GPU_POWER_SUB: &str = "what each graphics card draws";
pub const CHART_BATTERY_LOWEST_SUB: &str = "the lowest charge in each stretch";
pub const CHART_BATTERY: &str = "Battery";
pub const CHART_BATTERY_SUB: &str = "the charge of each battery";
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
pub const PICK_NAV: &str = "What each point shows";
pub const PICK_AVERAGE: &str = "Average";
pub const PICK_HIGHEST: &str = "Highest";
pub const UNIT_CELSIUS: &str = " °C";
pub const UNIT_PERCENT: &str = " %";

/// The heading above the graphs of a range.
pub fn range_heading(range: super::range::Range) -> &'static str {
    use super::range::Range;
    match range {
        Range::Live => "The last minute",
        Range::Hour => "The last hour",
        Range::SixHours => "The last 6 hours",
        Range::HalfDay => "The last 12 hours",
        Range::Day => DAY_HEADING,
        Range::Week => "The last 7 days",
        Range::Month => "The last 30 days",
        Range::Quarter => DAYS_HEADING,
    }
}

/// A range's name on its link.
pub fn range_label(range: super::range::Range) -> &'static str {
    use super::range::Range;
    match range {
        Range::Live => "1 minute",
        Range::Hour => "1 hour",
        Range::SixHours => "6 hours",
        Range::HalfDay => "12 hours",
        Range::Day => "24 hours",
        Range::Week => "7 days",
        Range::Month => "30 days",
        Range::Quarter => "3 months",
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
pub const CONTAINERS_PROBLEM: &str = "Ghostship could not read the containers on this host.";
/// The host isn't connected, so what it said last may be out of date (#623).
#[must_use]
pub fn problem_not_connected(last: &str) -> String {
    format!(
        "This may be out of date: Ghostship isn't connected now. It was last heard from on {last}."
    )
}
#[must_use]
pub fn problem_found(found: &str, started: &str) -> String {
    format!(
        "Found on {found}. Ghostship hasn't restarted since this was found: it has been running since {started}."
    )
}
#[must_use]
/// `read`: systemd says it has read the change; otherwise nobody could ask it.
pub fn problem_file_changed(at: &str, read: bool) -> String {
    let next = if read {
        "Restart Ghostship to use the change."
    } else {
        "To use the change, run systemctl daemon-reload, then restart Ghostship."
    };
    format!("Its file was changed on {at}, but this Ghostship started before that. {next}")
}
pub const PROBLEM_RELOAD: &str = "Its file was changed, but systemd hasn't read the change yet. Run systemctl daemon-reload, then restart Ghostship.";
pub const PROBLEM_FILE: &str = "Show the whole corrected file";
/// The host's Ghostship runs with an older file
/// ([`ghostship_proto::FEATURE_OLD_FILE`]).
pub const OLD_FILE: &str = "Replace Ghostship's file on this host.";
pub const OLD_FILE_WHY: &str = "The one it runs with is an old one, and gives Ghostship more of the host than it needs. The new one leaves that part out. The container socket is still in it, for the container list: if you only want readings, the page with the file says which lines to leave out. History and what you allow stay as they are; the page with the file says first what else would change.";
pub const OLD_FILE_SHOW: &str = "Show the new file";
pub const PROBLEM_FILE_HINT: &str =
    "Made for what this host allows now, with the commands to reload and restart Ghostship.";
pub const CONTAINERS_PROBLEM_FIX: &str = "It says: ";
pub const CONTAINERS_PROBLEM_DETAIL: &str = "What it said";
pub const CONTAINERS_PROBLEM_HOST_PAGE: &str = "Details on the host page";
pub const CHECK_AGAIN_BUTTON: &str = "Check again";
pub const CONTAINERS_PROBLEM_HELP: &str = "Check that the container engine is running, that Ghostship can reach its socket, and that the account Ghostship runs as is allowed to read it. The setup steps on Host settings show how for Podman and Docker.";
pub const CONTAINERS_OLD: &str =
    "The list below is the last one it could read, and may be out of date. Last read: ";
/// Beside the short notice on pages that show the last good list.
pub const CONTAINERS_OLD_SHOWN: &str =
    "What's shown is the last it could read, and may be out of date. Last read: ";
pub const CONTAINERS_NEVER: &str = "Nothing has been read yet, so this list is empty because of the problem, not because the host has no containers.";
pub const SERVICES_HEADING: &str = "System services";
pub const SERVICES_OFF: &str = "Its host doesn't allow reading system services (add \"units\" to GHOSTSHIP_ALLOW and name them in GHOSTSHIP_UNITS).";
pub const NO_SERVICES: &str = "No system services reported yet.";
pub const SERVICES_NOT_CONTROLLED: &str = "Its host doesn't let Bottleship start or stop these (add \"unit_control\" to GHOSTSHIP_ALLOW on the host).";
pub const UNIT_UNKNOWN: &str = "this host hasn't reported that service.";
pub const COL_SERVICE: &str = "Service";
pub const COL_SINCE: &str = "Since";
pub const COL_CONTAINER: &str = "Container";
pub const COL_IMAGE: &str = "Image";
pub const COL_STATUS: &str = "Status";
pub const COL_PORTS: &str = "Ports";
pub const NEW_CODE_HEADING: &str = "Pair again";
pub const NEW_CODE_BODY: &str = "Needed after Bottleship was reinstalled, or Ghostship's data was lost. A new code replaces any earlier one.";
pub const NEW_CODE_BUTTON: &str = "Make a new pairing code";
pub const REMOVE_HEADING: &str = "Remove this host";
pub const REMOVE_BODY: &str = "Bottleship forgets it and its history, and tells its Ghostship to forget Bottleship's keys. Then stop Ghostship's container on that host.";
pub const REMOVE_BUTTON: &str = "Remove";
pub const REMOVED: &str = "The host was removed.";
pub const NOT_FOUND: &str = "There is no such host.";
pub const LOG_SUBJECT: &str = "Hosts";

/// "3 days 4 h", "2 h 5 min", "40 s".
pub fn duration(seconds: i64) -> String {
    let (days, hours, minutes) = (
        seconds / 86_400,
        (seconds % 86_400) / 3600,
        (seconds % 3600) / 60,
    );
    if days == 1 {
        format!("1 day {hours} h")
    } else if days > 0 {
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
    if gb >= 1024.0 {
        format!("{:.1} TB", gb / 1024.0)
    } else if gb >= 1.0 {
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

/// After a Wi-Fi card's speeds.
pub fn wifi_line(dbm: i8) -> String {
    format!("\u{b7} Wi-Fi signal {dbm} dBm")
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
pub fn pool_kind(kind: &str) -> &'static str {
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
    let network = if usage.network_missing {
        format!("network {NETWORK_NOT_REPORTED}")
    } else {
        network_line(usage.receive, usage.send)
    };
    // An older Ghostship sends no disk speed: the line then leaves it out.
    let disk = match (usage.disk_read, usage.disk_write) {
        (None, None) => String::new(),
        (read, write) => format!(
            ", disk {}",
            disk_io_line(read.unwrap_or(0), write.unwrap_or(0))
        ),
    };
    format!(
        "{:.0} % of a core, {memory_words}, {network}{disk}",
        usage.cpu_percent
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

/// Three files stand for the system disk, as in the quadlet files: only the
/// ones the host has (Alpine and some NAS systems lack one), or Docker
/// wouldn't start Ghostship.
const SYSTEM_FILES: &str = "$(for f in machine-id os-release passwd; do test -e /etc/$f && echo \"--mount type=bind,src=/etc/$f,dst=/disks/system/etc/$f,readonly\"; done)";

/// The commands for the machine to pair, with Bottleship's address and the
/// code.
pub fn snippet(address: &str, image: &str, code: &str, allow: &str, keys: &str) -> String {
    let passkey = if keys.is_empty() {
        String::new()
    } else {
        format!("\n  -e GHOSTSHIP_PASSKEY={keys} \\")
    };
    // The host itself, as the setup command writes it: on Linux, Docker knows
    // the name only when told.
    let own_host = if address.contains("//host.docker.internal") {
        "\n  --add-host host.docker.internal:host-gateway \\"
    } else {
        ""
    };
    format!(
        "docker run -d --name ghostship --restart unless-stopped \\{own_host}
  --read-only --cap-drop ALL --security-opt no-new-privileges:true \\
  --group-add \"$(stat -c %g /var/run/docker.sock)\" \\
  -v /var/run/docker.sock:/var/run/docker.sock \\
  {SYSTEM_FILES} \\
  -v ghostship-data:/data \\
  -e GHOSTSHIP_NAME=\"$(uname -n)\" \\
  -e GHOSTSHIP_BOTTLESHIP='{address}' \\
  -e GHOSTSHIP_PAIR_CODE='{code}' \\
  -e GHOSTSHIP_ALLOW={allow} \\{passkey}
  {image}"
    )
}

pub fn pair_command(code: &str) -> String {
    format!("docker exec ghostship ghostship pair {code}")
}

/// The folder for the file below, which a new account doesn't have; D-Bus for
/// the account, missing until a restart when it was installed just now; and
/// Podman's socket.
pub const PODMAN_SOCKET_COMMAND: &str = "mkdir -p ~/.config/containers/systemd
systemctl --user start dbus.socket
systemctl --user enable --now podman.socket";

/// Ghostship as a rootless Podman quadlet (2026-11-22: most alpha testers
/// run Podman). Tried on dev-box (Podman 5.4, 2026-11-22): pairing,
/// readings, disks, the container list, system services and restarting a
/// quadlet all worked. What that test settled:
/// - `UserNS=keep-id` with `User=%U:%G`: Ghostship runs as the account's own
///   uid inside and out. systemd's user bus checks that the uid a client
///   says it is matches the socket's, so as uid 0 (or the image's nonroot)
///   it refused Ghostship ("EXTERNAL rejected").
/// - The system disk is three files of it, which Ghostship reads; the disk's
///   space is asked through them. `%H` is the host's name.
/// - `%t` is the account's runtime folder (`/run/user/<uid>`).
/// - `SecurityLabelDisable=true`: under SELinux (Fedora, 2026-12-13) a
///   confined container may not use Podman's socket nor write the stacks
///   folder (`config_home_t`), and Ghostship couldn't start. Ghostship
///   drives the account's Podman, which can do anything the account can,
///   so confinement held nothing back (Portainer is run the same way). No
///   effect where SELinux is off.
///
/// The address only ever has the characters `address_ok` allows, and the
/// pairing code only letters, digits and `-`, so neither can break a line or
/// bring a `%` specifier. The code (#444) pairs on the first start and is
/// ignored after; once used it can't pair anything again.
pub fn podman_quadlet(address: &str, image: &str, code: &str, allow: &str, keys: &str) -> String {
    let passkey = if keys.is_empty() {
        String::new()
    } else {
        format!("\nEnvironment=GHOSTSHIP_PASSKEY={keys}")
    };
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
SecurityLabelDisable=true
Volume=%t/podman:/run/podman
Volume=%t/bus:/run/user-bus
Volume=%h/.config/containers/systemd:/quadlets:ro
Mount=type=bind,src=/etc/machine-id,dst=/disks/system/etc/machine-id,ro=true
Mount=type=bind,src=/etc/os-release,dst=/disks/system/etc/os-release,ro=true
Mount=type=bind,src=/etc/passwd,dst=/disks/system/etc/passwd,ro=true
Volume=ghostship-data:/data:U
Environment=GHOSTSHIP_NAME=%H
Environment=GHOSTSHIP_BOTTLESHIP={address}
Environment=GHOSTSHIP_PAIR_CODE={code}
Environment=GHOSTSHIP_ALLOW={allow}{passkey}
Environment=GHOSTSHIP_QUADLETS=/quadlets
Environment=GHOSTSHIP_SOCKET=/run/podman/podman.sock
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

/// The user Ghostship runs as under root Podman when [`needs_own_user`] says
/// so. A fixed number, so the quadlet file can name it (a quadlet can't look a
/// user up).
pub const ROOTFUL_ID: u32 = 61500;

/// The words Ghostship refuses to have as root: polkit's rules limit them,
/// and polkit never checks root (ghostship/src/config.rs).
const OWN_USER_WORDS: [&str; 5] = [
    "unit_control",
    "stack_write",
    "disks_change",
    "network_change",
    "accounts_change",
];

/// Whether what a host allows needs Ghostship to have a user of its own
/// under root Podman. Without any of these it runs as root with every
/// capability dropped, and the host needs no steps at all.
#[must_use]
pub fn needs_own_user<'a>(allow: impl IntoIterator<Item = &'a str>) -> bool {
    allow
        .into_iter()
        .any(|word| OWN_USER_WORDS.contains(&word.trim()))
}

/// Only for [`needs_own_user`]. Once, as root: a user of its own for Ghostship, Podman's socket opened to
/// that user's group, and the one permission it needs to restart quadlet
/// services (nothing else). The same steps as docs/GHOSTSHIP.md.
pub const ROOTFUL_PREPARE: &str = r##"mkdir -p /etc/containers/systemd
getent group ghostship >/dev/null || groupadd --system --gid 61500 ghostship
getent passwd ghostship >/dev/null || useradd --system --uid 61500 --gid 61500 --no-create-home --shell /usr/sbin/nologin ghostship
mkdir -p /etc/systemd/system/podman.socket.d
printf '[Socket]\nSocketGroup=ghostship\nExecStartPost=/usr/bin/chgrp ghostship /run/podman\nExecStartPost=/usr/bin/chmod 0750 /run/podman\n' > /etc/systemd/system/podman.socket.d/ghostship.conf
systemctl daemon-reload && systemctl enable --now podman.socket && systemctl restart podman.socket
mkdir -p /etc/polkit-1/rules.d
cat > /etc/polkit-1/rules.d/50-ghostship.rules <<'RULES'
polkit.addRule(function(action, subject) {
    if (action.id != "org.freedesktop.systemd1.manage-units" || subject.user != "ghostship") {
        return polkit.Result.NOT_HANDLED;
    }
    var verb = action.lookup("verb");
    var unit = action.lookup("unit");
    if (["start", "stop", "restart", "reset-failed"].indexOf(verb) < 0 ||
        !/^[A-Za-z0-9:_.@\-]+\.service$/.test(unit)) {
        return polkit.Result.NOT_HANDLED;
    }
    try {
        var source = polkit.spawn(["/usr/bin/systemctl", "show", "--property=SourcePath", "--value", "--", unit]).trim();
        if (/^\/(etc|usr\/share|usr\/lib|run)\/containers\/systemd\/.+\.container$/.test(source) &&
            source.indexOf("/../") < 0) {
            return polkit.Result.YES;
        }
    } catch (error) {
    }
    return polkit.Result.NOT_HANDLED;
});
RULES"##;

/// AppArmor's own line (#683), in the files and commands wherever a root
/// engine's Ghostship is given the system bus: Ubuntu's bus daemon refuses a
/// program AppArmor confines, and an engine confines every container unless
/// told not to. Where there is no AppArmor (Fedora) it does nothing. Debian 13
/// has it, but its bus doesn't ask it: there the line takes the protection off
/// and gains nothing, and can be left out.
pub const APPARMOR_PODMAN: &str = "PodmanArgs=--security-opt=apparmor=unconfined";
/// Under a file or command that has the line.
pub const APPARMOR_DEFAULT: &str = "The apparmor=unconfined line takes AppArmor's protection off Ghostship, so that it can use the system bus on Ubuntu. A host that doesn't need that, such as Debian or Fedora, can leave the line out.";
/// The same for `docker run`.
pub const APPARMOR_DOCKER: &str = "--security-opt apparmor=unconfined";

/// What a host's page says where Ubuntu's AppArmor keeps Ghostship off the
/// system bus (#683), in place of the bus's own words.
pub const APPARMOR_BUS: &str = "This host's AppArmor blocks Ghostship from systemd. The host's own page shows the line to add.";

/// The host page's notice for [`APPARMOR_BUS`]: the line to add and where.
/// It offers no new file, which would drop lines of the host's own (#685).
pub const APPARMOR_HEADING: &str = "This host's AppArmor blocks Ghostship from systemd.";
pub const APPARMOR_WHY: &str = "Until Ghostship's file has one more line, containers that systemd runs can't be started, stopped or updated, and with Docker the host's disks, network settings and accounts can't be read.";
pub const APPARMOR_PODMAN_WHERE: &str = "With Podman run as root, add this line to /etc/containers/systemd/ghostship.container, under NoNewPrivileges=true:";
pub const APPARMOR_THEN: &str = "Then run:";
pub const APPARMOR_RESTART: &str = "systemctl daemon-reload && systemctl restart ghostship";
pub const APPARMOR_DOCKER_WHERE: &str = "With Docker, add this to the command that makes Ghostship's container, then make the container again (in a compose file, apparmor=unconfined under security_opt):";
pub const APPARMOR_TAKES: &str =
    "AppArmor then no longer limits Ghostship, which holds the container socket already.";
/// Beside an Update button.
pub const APPARMOR_BEFORE_UPDATE: &str =
    "Starting, stopping or updating a container that systemd runs will be refused.";
pub const APPARMOR_SHOW: &str = "Show the line to add";

/// A container the host's list doesn't have, on the page an action came back
/// to.
pub fn container_not_listed(name: &str, host: &str) -> String {
    format!("{name} isn't on {host} right now.")
}
pub const CONTAINER_NOT_LISTED_WHY: &str = "A container that systemd runs is removed while it is stopped or restarting, and is back once it starts.";
pub const CONTAINER_LOOK_AGAIN: &str = "Look again";
/// How Ghostship's status for a stopped quadlet begins.
pub const STOPPED_UNIT: &str = "Stopped (";
pub const CONTAINER_REMOVED_NO_LOG: &str = "systemd removed this container when it stopped, so there is no log to read here until it starts again.";

/// The plain sentence for a refusal Ghostship passes on in the machine's own
/// words, where Bottleship knows it. Matched on the text: a Ghostship of any
/// version sends it.
#[must_use]
pub fn short_reason(raw: &str) -> Option<&'static str> {
    // The bus daemon's own words for a program AppArmor confines.
    raw.contains("An AppArmor policy prevents")
        .then_some(APPARMOR_BUS)
}

/// The quadlet file for Podman run as root, in
/// `/etc/containers/systemd/ghostship.container`. It works with Podman as
/// installed: the socket is `root:root 0660` in a root-only folder, so
/// Ghostship runs as root with every capability dropped (tried on Podman
/// 5.4, 2026-12-22). Whoever can open that socket can do anything on the
/// host, so another user would hold nothing back. With a word from
/// [`needs_own_user`] it runs as the user from [`ROOTFUL_PREPARE`] instead.
/// It turns Podman's socket on and starts after it, and reads the quadlet
/// folder (read-only). Its data volume is given to its user at each start
/// (`:U`). `SecurityLabelDisable=true` for the same reason as rootless. The
/// system disk is the same three files as rootless (tried on Podman 4.9 and
/// 5.4, 2026-12-23).
pub fn rootful_quadlet(address: &str, image: &str, code: &str, allow: &str, keys: &str) -> String {
    let passkey = if keys.is_empty() {
        String::new()
    } else {
        format!("\nEnvironment=GHOSTSHIP_PASSKEY={keys}")
    };
    let user = if needs_own_user(allow.split(',')) {
        ROOTFUL_ID
    } else {
        0
    };
    format!(
        "[Unit]
Description=Ghostship
After=podman.socket
Wants=podman.socket

[Container]
Image={image}
ContainerName=ghostship
ReadOnly=true
DropCapability=ALL
NoNewPrivileges=true
{APPARMOR_PODMAN}
User={user}:{user}
SecurityLabelDisable=true
Volume=/run/podman:/run/podman
Volume=/run/dbus/system_bus_socket:/run/dbus/system_bus_socket
Volume=/etc/containers/systemd:/quadlets:ro
Mount=type=bind,src=/etc/machine-id,dst=/disks/system/etc/machine-id,ro=true
Mount=type=bind,src=/etc/os-release,dst=/disks/system/etc/os-release,ro=true
Mount=type=bind,src=/etc/passwd,dst=/disks/system/etc/passwd,ro=true
Volume=ghostship-data:/data:U
Environment=GHOSTSHIP_NAME=%H
Environment=GHOSTSHIP_BOTTLESHIP={address}
Environment=GHOSTSHIP_PAIR_CODE={code}
Environment=GHOSTSHIP_ALLOW={allow}{passkey}
Environment=GHOSTSHIP_QUADLETS=/quadlets
Environment=GHOSTSHIP_SOCKET=/run/podman/podman.sock
Environment=GHOSTSHIP_SYSTEMD=unix:path=/run/dbus/system_bus_socket
HealthCmd=[\"/usr/local/bin/ghostship\",\"healthcheck\"]
HealthInterval=60s
HealthStartPeriod=20s

[Service]
Restart=always

[Install]
WantedBy=multi-user.target"
    )
}

pub const ROOTFUL_START: &str = "systemctl daemon-reload && systemctl start ghostship";

/// What a new host's command allows unless more is ticked.
pub const FIRST_ALLOW: [&str; 4] = ["stats", "temperatures", "disks", "containers"];
/// What "Look after my containers" ticks on top (#629): nothing that makes,
/// changes or removes one.
pub const CARE_ALLOW: [&str; 6] = [
    "start",
    "stop",
    "restart",
    "update",
    "logs",
    "update_ghostship",
];
pub const ADD_CHOICE_LOOK: &str = "Only look";
pub const ADD_CHOICE_CARE: &str = "Look after my containers";
pub const ADD_CHOICE_EACH: &str = "Choose myself";
pub const ADD_CHOICE_HINT: &str = "Look after my containers also lets Bottleship start, stop, restart and update them, read their logs, and update Ghostship when you press the button. The boxes below show what each choice ticks, and you can change them.";
/// [`FIRST_ALLOW`] as the command writes it.
pub const FIRST_ALLOW_LIST: &str = "stats,temperatures,disks,containers";
pub const ADD_ALLOW_HEADING: &str = "What this host may do";
pub const ADD_ALLOW_HINT: &str = "Ticked things go into the start command you copy to the host.";
pub const ADD_ALLOW_POWER: &str = "Powerful ones: can only ever be set here or on the host";
pub const ADD_ALLOW_POWER_HINT: &str = "Bottleship can't change these later. Before you run the command, check its GHOSTSHIP_ALLOW line: it should name only what you ticked. The next page adds the other lines each one needs.";

/// The powerful words a new host's command or file can be given. Not
/// `import_files`: it is for one import, needs a folder and ends by itself,
/// so "Choose from a host" on Import says how to add it.
pub fn powerful() -> impl Iterator<Item = &'static str> {
    ghostship_proto::HOST_ONLY_WORDS
        .into_iter()
        .filter(|word| *word != ghostship_proto::import_files::WORD)
}

/// What the host must have, or do, before `word` works. Shown beside its
/// box; what the file itself needs, [`super::host_file`] writes.
#[must_use]
pub fn allow_needs(word: &str) -> Option<&'static str> {
    Some(match word {
        "suricata" => "needs Suricata on the host",
        "drives" => "needs the drive health timer on the host",
        "snmp" => "needs your switch's SNMP name",
        "lldp" => "needs lldpd on the host",
        "vms" => "needs libvirt on the host",
        "unit_control" | "stack_write" | "disks_change" | "network_change" | "accounts_change" => {
            "extra steps on the host"
        }
        _ => return None,
    })
}

// Ghostship's whole file (#624).
/// The rules below are docs/GHOSTSHIP.md's own.
pub const STACKS_RULE: &str = r##"install -d -o ghostship -g ghostship -m 0750 /etc/containers/systemd/bottleship
cat > /etc/polkit-1/rules.d/52-ghostship-stacks.rules <<'RULES'
// Ghostship may reload systemd, and start, stop and restart only units made from files in
// Bottleship's stacks folder. Nothing else.
polkit.addRule(function(action, subject) {
    if (subject.user != "ghostship") {
        return polkit.Result.NOT_HANDLED;
    }
    if (action.id == "org.freedesktop.systemd1.reload-daemon") {
        return polkit.Result.YES;
    }
    if (action.id != "org.freedesktop.systemd1.manage-units") {
        return polkit.Result.NOT_HANDLED;
    }
    var verb = action.lookup("verb");
    var unit = action.lookup("unit");
    if (["start", "stop", "restart", "reset-failed"].indexOf(verb) < 0 ||
        !/^[A-Za-z0-9:_.\-]+\.service$/.test(unit)) {
        return polkit.Result.NOT_HANDLED;
    }
    try {
        var source = polkit.spawn(["/usr/bin/systemctl", "show", "--property=SourcePath", "--value", "--", unit]).trim();
        if (/^\/etc\/containers\/systemd\/bottleship\/[a-z0-9][a-z0-9_-]*\/[A-Za-z0-9][A-Za-z0-9_.-]*\.(container|pod|kube|network|volume|image)$/.test(source)) {
            return polkit.Result.YES;
        }
    } catch (error) {
    }
    return polkit.Result.NOT_HANDLED;
});
RULES"##;
/// Drive health: the hourly timer that reads the drives as root, so Ghostship
/// never has to. docs/GHOSTSHIP.md's own.
pub const DRIVES_TIMER: &str = r##"mkdir -p /var/lib/ghostship-smart
cat > /usr/local/sbin/ghostship-smart <<'SCRIPT'
#!/bin/sh
# Reads every drive's SMART for Ghostship (Bottleship's drive health), as JSON.
set -eu
# Stop here if either is gone: an old file is noticed, an empty one is not.
command -v smartctl >/dev/null
command -v jq >/dev/null
tmp=$(mktemp /var/lib/ghostship-smart/.drives.XXXXXX)
{
  printf '{"at":%s,"drives":[' "$(date +%s)"
  first=1
  for device in $(smartctl --scan -j | jq -r '.devices[].name'); do
    # -n standby leaves a sleeping drive asleep; its last answer is used instead.
    safe=$(echo "$device" | tr '/ ' '__')
    answer=$(smartctl -n standby -j -a "$device" | jq -c 'del(.serial_number, .wwn, .logical_unit_id)') || true
    if [ -n "$answer" ] && echo "$answer" | jq -e '.smart_status' >/dev/null 2>&1; then
      printf '%s' "$answer" > "/var/lib/ghostship-smart/last$safe.json"
    elif [ -f "/var/lib/ghostship-smart/last$safe.json" ]; then
      answer=$(cat "/var/lib/ghostship-smart/last$safe.json")
    else
      continue
    fi
    [ "$first" = 1 ] || printf ','
    printf '%s' "$answer"
    first=0
  done
  printf ']}\n'
} > "$tmp"
chmod 644 "$tmp"
mv "$tmp" /var/lib/ghostship-smart/drives.json
SCRIPT
chmod 755 /usr/local/sbin/ghostship-smart
cat > /etc/systemd/system/ghostship-smart.service <<'UNIT'
[Unit]
Description=Read drive health for Ghostship
[Service]
Type=oneshot
ExecStart=/usr/local/sbin/ghostship-smart
UNIT
cat > /etc/systemd/system/ghostship-smart.timer <<'UNIT'
[Unit]
Description=Read drive health for Ghostship every hour
[Timer]
OnBootSec=2min
OnUnitActiveSec=1h
[Install]
WantedBy=timers.target
UNIT
systemctl daemon-reload && systemctl enable --now ghostship-smart.timer"##;
/// `NAMES` is the list of services.
pub const UNITS_RULE: &str = r##"cat > /etc/polkit-1/rules.d/51-ghostship-services.rules <<'RULES'
// The same names as GHOSTSHIP_UNITS; nothing else is allowed.
var allowedUnits = [NAMES];
polkit.addRule(function(action, subject) {
    if (action.id != "org.freedesktop.systemd1.manage-units" || subject.user != "ghostship") {
        return polkit.Result.NOT_HANDLED;
    }
    var verb = action.lookup("verb");
    var unit = action.lookup("unit");
    if (["start", "stop", "restart", "reset-failed"].indexOf(verb) >= 0 &&
        allowedUnits.indexOf(unit) >= 0) {
        return polkit.Result.YES;
    }
    return polkit.Result.NOT_HANDLED;
});
RULES"##;
/// `ACTIONS` is one or more of the three lists below.
pub const HOST_RULE: &str = r##"cat > /etc/polkit-1/rules.d/53-ghostship-host.rules <<'RULES'
polkit.addRule(function(action, subject) {
    if (subject.user != "ghostship") {
        return polkit.Result.NOT_HANDLED;
    }
    var allowed = [
ACTIONS
    ];
    if (allowed.indexOf(action.id) >= 0) {
        return polkit.Result.YES;
    }
    return polkit.Result.NOT_HANDLED;
});
RULES"##;
pub const RULE_DISKS: &str = r#"        "org.freedesktop.udisks2.filesystem-mount",
        "org.freedesktop.udisks2.filesystem-mount-system",
        "org.freedesktop.udisks2.filesystem-fstab",
        "org.freedesktop.udisks2.filesystem-unmount-others",
        "org.freedesktop.udisks2.modify-device",
        "org.freedesktop.udisks2.modify-device-system""#;
pub const RULE_NETWORK: &str = r#"        "org.freedesktop.NetworkManager.checkpoint-rollback",
        "org.freedesktop.NetworkManager.network-control",
        "org.freedesktop.NetworkManager.settings.modify.system""#;
pub const RULE_ACCOUNTS: &str = r#"        "org.freedesktop.accounts.user-administration""#;
pub const FILE_TITLE: &str = "Ghostship's file";
#[must_use]
pub fn file_heading(name: &str) -> String {
    format!("{FILE_TITLE}: {name}")
}

/// The short names of these words, in one line.
#[must_use]
pub fn allow_names(list: &[&str]) -> String {
    list.iter()
        .map(|word| allow_short(word))
        .collect::<Vec<_>>()
        .join(", ")
}

pub const FILE_INTRO: &str = "This is the whole file for what you ticked. Bottleship hasn't changed anything: it counts once you put it on the host and restart Ghostship.";
pub const FILE_OWN_LINES: &str = "It replaces the file you have. If you added lines of your own, such as more disks or a graphics card, copy them over.";
/// What a new file keeps of the host's own, and what it can't (#685).
pub fn file_keeps_data(source: &str) -> String {
    format!("Read from this host: the new file keeps Ghostship's data in {source}, as now.")
}
/// A folder can be a link on the host, which its name doesn't show.
pub fn file_keeps_folder(source: &str) -> String {
    format!(
        "This host says Ghostship's data is in {source}. Check that the :/data line in the file you have says the same before you use this one. With Docker, it is the Source of /data in the docker inspect you saved."
    )
}
pub const FILE_KEEPS_UPDATE: &str = "Podman goes on updating it by itself (AutoUpdate=).";
pub const FILE_NOT_READ: &str = "Bottleship couldn't read what this host's Ghostship was started with. The new file keeps the data in the volume ghostship-data, has no AutoUpdate= and none of your own lines. If your data is somewhere else, put your own :/data line into the new file first, or the host loses its pairing.";
pub const FILE_DATA_UNKNOWN: &str = "Bottleship couldn't read where this host keeps Ghostship's data. The new file uses the volume ghostship-data: if yours is somewhere else, put your own :/data line into it first, or the host loses its pairing.";
pub fn file_data_odd(source: &str) -> String {
    format!(
        "This host keeps Ghostship's data in {source}, which Bottleship won't write into a file. Put your own :/data line, copied from the file you have, into the new one first, or the host loses its pairing."
    )
}
pub const FILE_NO_LINES: &str = "Bottleship couldn't read a file of this host's own, so it can't tell which of your settings the new one leaves out. Compare them before you replace yours.";
pub const FILE_YOURS: &str = "The host says its file also has these lines. Add back the ones you still want, copied from your own file, not from here:";
pub fn file_compare(names: &[String]) -> String {
    let names = names.join(", ");
    format!(
        "Your file and this one both set {names}. Bottleship doesn't see your values, so check that the file below says what you want."
    )
}
pub const FILE_VALUES_UNSEEN: &str =
    "… stands for a value Bottleship doesn't see: copy it from your file.";
pub const FILE_COPY_FIRST: &str = "Keep a copy of what you have before you replace it:";
pub const FILE_COPY_ROOT: &str =
    "cp /etc/containers/systemd/ghostship.container ~/ghostship.container.old";
pub const FILE_COPY_OWN: &str =
    "cp ~/.config/containers/systemd/ghostship.container ~/ghostship.container.old";
pub const FILE_COPY_DOCKER: &str = "docker inspect ghostship > ~/ghostship.old.json";
/// Disks that already have a line in the host's file: Bottleship knows their
/// names, not their folders, so it can't write the lines again.
pub fn file_disks_to_copy(names: &[&str]) -> String {
    format!(
        "This host shows these other disks: {}. Copy their lines over from the file you have, or they are no longer shown.",
        names.join(", ")
    )
}
pub const FILE_KEYS_UNKNOWN: &str = "Bottleship can't read this host's passkeys right now. If the file you have has a GHOSTSHIP_PASSKEY line, copy it into the new one. Without it, those passkeys can't approve changes on this host any more. Or open this page again once the host is connected.";
pub const FILE_ADDRESS: &str = "Check the address first: it must be the one after GHOSTSHIP_BOTTLESHIP= in the file you have now. With a wrong one, the host loses its connection.";
pub const FILE_ALLOWS: &str = "Set on the host only, in this file:";
pub const FILE_ALLOWS_NONE: &str = "Nothing from the host-only group is in this file.";
pub const FILE_ADDED: &str = "Added, because something you ticked needs it:";
pub const FILE_UPDATE: &str = "Update the file";
pub const FILE_FIRST: &str = "First, on the host";
pub const FILE_BACK: &str = "Back to the host";
pub const FILE_SUBNET: &str = "Your home network";
pub const FILE_SUBNET_HINT: &str =
    "The range to look in, like 192.168.1.0/24. Up to four, separated by commas.";
pub const FILE_SUBNET_BAD: &str =
    "Give a home range like 192.168.1.0/24, no wider than /22, at most four.";
pub const FILE_UNITS: &str = "System services";
pub const FILE_UNITS_HINT: &str =
    "The ones Ghostship may see or control, like jellyfin.service, caddy.service.";
pub const FILE_UNITS_BAD: &str = "Give full names ending in .service, at most 16. Ghostship never touches SSH, the network, the firewall, cron or container engines.";
pub const FILE_FIRST_SUBNET: &str =
    "Change 192.168.1.0/24 in GHOSTSHIP_SUBNET to your own home network.";
pub const FILE_FIRST_UNITS: &str = "Change CHANGE-ME.service to the services Ghostship may start and stop, everywhere it stands below.";
pub const FILE_FIRST_DEVICES: &str = "Looking for devices also needs \"Devices on the network\". Tick it on the host's page, with the host's code.";
pub const FILE_FIRST_SNMP: &str = "In GHOSTSHIP_SNMP, write your switch's name, address and read-only community. Write it only in the file on the host: Bottleship never needs it.";
pub const FILE_FIRST_SURICATA: &str = "Set up Suricata (docs/SURICATA.md), with its log in /srv/suricata/log. Put the file in place after that: on a host without that folder its lines are taken out, and Ghostship doesn't start while Intrusion alerts is ticked. Then turn on Intrusion alerts in Settings, General.";
pub const FILE_FIRST_LLDP: &str = "Install lldpd (on Debian and Ubuntu: apt install lldpd), then put the file in place: on a host without it, its line is taken out. lldpd has to start by itself with the host: if it isn't running when Ghostship starts, Ghostship doesn't start either. Your switch has to speak LLDP too.";
pub const FILE_FIRST_VMS: &str = "libvirt has to be installed and running before you put the file in place: on a host without /run/libvirt/libvirt-sock-ro, its line is taken out. It has to start by itself with the host too: without that socket Ghostship doesn't start.";
pub const FILE_FIRST_JOURNAL: &str = "The logs have to be kept on disk: if the folder /var/log/journal isn't there, make it (sudo mkdir -p /var/log/journal) and restart systemd-journald before you put the file in place. System logs can hold passwords that programs wrote there.";
pub const FILE_FIRST_DRIVES: &str = "Install smartmontools and jq (on Debian and Ubuntu: apt install smartmontools jq). The steps below then set up a small timer that reads the drives every hour. Without it Ghostship doesn't start.";
pub const FILE_PREPARE_ROOT: &str = "Once, as root, for what you ticked:";
pub const FILE_PREPARE_OWN: &str =
    "Once, for what you ticked. If it adds your account to a group, restart the host after it:";
pub const FILE_LEFT_OUT: &str = "Left out here, because in your own account the rule would give every program you run the same power. They need Podman as root, or Docker:";
pub const FILE_ROOT_PUT: &str =
    "Put this in /etc/containers/systemd/ghostship.container, in place of what is there:";
pub const FILE_OWN_PUT: &str =
    "Put this in ~/.config/containers/systemd/ghostship.container, in place of what is there:";
pub const FILE_DOCKER_PUT: &str = "Run this as root. It replaces the Ghostship that runs now:";
/// The old command goes with the old container.
pub const FILE_DOCKER_LINES: &str = "First, look at what Ghostship is given now: this lists its address for Bottleship, after GHOSTSHIP_BOTTLESHIP=, and its folders, so you can write the lines of your other disks again.";
pub const FILE_DOCKER_LINES_COMMAND: &str = "docker inspect -f '{{range .Config.Env}}{{println .}}{{end}}{{range .Mounts}}{{.Source}} -> {{.Destination}}{{println}}{{end}}' ghostship";
pub const FILE_DOCKER_COMPOSE: &str =
    "If you start Ghostship with a compose file, add the same lines there instead.";
pub const FILE_START_ROOT: &str = "Then, as root:";
pub const FILE_START_OWN: &str = "Then:";
pub const FILE_CHECK: &str =
    "Last, check that it runs. If it doesn't, its log says which line is wrong:";
pub const FILE_LOG_ROOT: &str = "sudo journalctl -u ghostship -n 20";
pub const FILE_LOG_OWN: &str = "journalctl --user -u ghostship -n 20";
pub const FILE_LOG_DOCKER: &str = "docker logs --tail 20 ghostship";

/// Docker's Ghostship as a user the host knows, so polkit can limit it: the
/// user, and its data given to it.
pub const DOCKER_OWN_USER: &str = r#"getent group ghostship >/dev/null || groupadd --system --gid 61500 ghostship
getent passwd ghostship >/dev/null || useradd --system --uid 61500 --gid 61500 --no-create-home --shell /usr/sbin/nologin ghostship
docker volume create ghostship-data >/dev/null
chown -R 61500:61500 "$(docker volume inspect -f '{{.Mountpoint}}' ghostship-data)"
mkdir -p /etc/polkit-1/rules.d"#;
/// The system bus hangs up on an account the host doesn't know, so the host
/// gets one with the image's number. It has no rights and no way to sign in.
pub const DOCKER_BUS_USER: &str = "getent passwd 65532 >/dev/null || useradd --system --uid 65532 --no-create-home --shell /usr/sbin/nologin ghostship-container";
/// The way back: Docker's Ghostship as the image's own user again.
pub const DOCKER_IMAGE_USER: &str =
    r#"chown -R 65532:65532 "$(docker volume inspect -f '{{.Mountpoint}}' ghostship-data)""#;
pub const ADD_PASSKEY: &str = "Let my passkey approve later changes";
pub const ADD_PASSKEY_HINT: &str =
    "Only the passkey's public half goes to the host. It holds nothing secret.";
pub const PASSKEY_APPROVE: &str = "Approve with passkey and save";
pub const PASSKEY_USE_CODE: &str = "Use a code instead";
pub const PASSKEY_UNKNOWN: &str = "This host doesn't know your passkey yet.";
pub const PASSKEY_RUN_ONCE: &str =
    "Run this once on the host, then a tap is enough from then on (podman exec on Podman):";
pub const PASSKEY_ASKS: &str = "Your browser or phone asks for your passkey here.";
pub const PASSKEY_ALLOW: &str = "Allow:";
pub const PASSKEY_STOP: &str = "Stop allowing:";
pub const PASSKEY_NOTHING: &str = "Nothing has changed: tick or untick something first.";
pub const PASSKEY_CONTINUE: &str = "Continue";
pub const PASSKEY_CANCEL: &str = "Cancel";
pub const PASSKEY_NOT_THESE: &str = "You changed something that needs this host's own Ghostship code, not a passkey. Press Use a code instead, or put that box back.";
pub const PASSKEY_GONE: &str =
    "This host isn't connected, or doesn't know your passkey. Reload the page.";

#[must_use]
pub fn passkey_change_heading(name: &str) -> String {
    format!("Change what {name} allows")
}

#[must_use]
pub fn passkey_add_command(key: &str) -> String {
    format!("docker exec ghostship ghostship passkey add {key}")
}

pub const HOW_LEGEND: &str = "How do your apps run?";
pub const HOW_ROOTFUL: &str = "In Podman, as root";
pub const HOW_ROOTLESS: &str = "In Podman, as your own user";
pub const HOW_NOT_SURE: &str =
    "Not sure? Run these three. Whichever lists your apps is your answer:";
pub const HOW_NOT_SURE_ROOT: &str = "sudo podman ps";
pub const HOW_NOT_SURE_USER: &str = "podman ps";
pub const HOW_NOT_SURE_DOCKER: &str = "docker ps";
pub const CODE_ROOTFUL_FILE: &str = "Put this in /etc/containers/systemd/ghostship.container:";
pub const CODE_ROOTFUL_START: &str = "Start it as root. It pairs itself:";
pub const CODE_FULL_CONTROL: &str =
    "Letting Ghostship see containers gives it full control of the apps on this host.";

pub const PODMAN_START: &str = "systemctl --user daemon-reload && systemctl --user start ghostship";

/// The last step of every way in: one command that says whether Ghostship's
/// account can open the container socket, or what it found when it can't
/// (#549).
pub const CODE_SOCKET_CHECK: &str = "Last, check that Ghostship's account can open the container socket. It says so, or says what it found:";
pub const ROOTFUL_STATUS_COMMAND: &str = "sudo podman exec ghostship ghostship status";
pub const PODMAN_STATUS_COMMAND: &str = "podman exec ghostship ghostship status";
pub const DOCKER_STATUS_COMMAND: &str = "docker exec ghostship ghostship status";

pub fn podman_pair_command(code: &str) -> String {
    format!("podman exec ghostship ghostship pair {code}")
}

pub const IMAGE: &str = "ghcr.io/theneighborhoodnerd/ghostship:latest";
/// What a nightly Bottleship names instead: `latest` is the last release.
pub const IMAGE_NIGHTLY: &str = "ghcr.io/theneighborhoodnerd/ghostship:nightly";

/// The image for a new Ghostship, to go with this Bottleship.
#[must_use]
pub fn image() -> &'static str {
    if crate::nightly() {
        IMAGE_NIGHTLY
    } else {
        IMAGE
    }
}

pub fn labelled(label: &str, value: &str) -> String {
    format!("{label}: {value}")
}

pub fn state_line(state: &str, last_seen: &str) -> String {
    format!("{state} · {LAST_SEEN} {last_seen}")
}

pub fn system_line(os: &str, arch: &str) -> String {
    format!("{os} {arch}").trim().to_string()
}

/// The engine's status, with the health after it unless the status
/// already says it ("Up 8 hours (unhealthy)").
pub fn status_line(status: &str, health: Option<&str>) -> String {
    match health {
        Some(health) if !health.is_empty() && !status.contains(&format!("({health})")) => {
            format!("{status} ({health})")
        }
        _ => status.to_string(),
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
pub const ALLOW_HEADING: &str = "What this host allows";
pub const ALLOW_INTRO: &str = "Ghostship does only what its host allows, and checks it itself. To change the list from here, give this host's own Ghostship code (or run ghostship unlock on the host): changes are then open for 15 minutes. Ghostship, Bottleship and Caddy can never be stopped or restarted from here.";
/// Before the ticks, when nobody can have a code yet (#622).
pub const HOST_CODE_NOT_YET: &str =
    "This host's own code isn't set up yet, so changes from here are refused.";
pub const HOST_CODE_READY: &str = "This host's own Ghostship code is set up.";
pub const HOST_CODE_SET_UP: &str = "Run one of these on the host once, and scan what it shows with your authenticator app. It makes a new entry there, next to the one for Bottleship.";
pub const HOST_CODE_WHY: &str = "It is a separate code on purpose: someone who breaks into Bottleship still can't give themselves more power over the host.";
pub const HOST_CODE_LINK: &str = "About the two codes";
/// How Ghostship runs there, and the command that shows its code.
pub const QR_COMMANDS: [(&str, &str); 3] = [
    (
        "Podman, as root",
        "sudo podman exec -it ghostship ghostship qr",
    ),
    (
        "Podman, as your own user",
        "podman exec -it ghostship ghostship qr",
    ),
    ("Docker", "docker exec -it ghostship ghostship qr"),
];
/// The page about the two codes (#622).
pub const CODES_TITLE: &str = "The two codes";
pub const CODES_INTRO: &str = "Bottleship and each of your hosts ask for different six-digit codes. Your authenticator app has a separate entry for each.";
pub const CODES_COL_WHICH: &str = "Code";
pub const CODES_COL_FOR: &str = "What it is for";
pub const CODES_COL_SET_UP: &str = "Where you set it up";
pub const CODES_OWN: &str = "Your Bottleship code";
pub const CODES_OWN_FOR: &str = "Signing in, and confirming that it is you.";
pub const CODES_OWN_SET_UP: &str = "On your account page.";
pub const CODES_HOST: &str = "A host's Ghostship code";
pub const CODES_HOST_FOR: &str = "Changing what that host allows, and changes to the host itself.";
pub const CODES_HOST_SET_UP: &str = "On that host, once. Bottleship never sees its secret.";
pub const CODES_WHY: &str = "Why they are separate";
pub const CODES_SET_UP: &str = "Set up a host's code";
pub const CODES_LASTS: &str = "How long a code counts";
pub const CODES_LASTS_BODY: &str = "A right host code opens changes to what that host allows for 15 minutes, so you don't type one for every tick. A change to the host itself, such as its disks or accounts, needs a new code each time.";
pub const CODES_WITHOUT: &str = "Without a code";
pub const CODES_WITHOUT_UNLOCK: &str = "Run ghostship unlock on the host, the same way as above. It opens changes for 15 minutes too, and lets codes in again after too many wrong ones.";
pub const CODES_WITHOUT_PASSKEY: &str = "Or let your passkey approve what a host allows. Once Bottleship has a web address and you have a passkey on your account page, the host's page shows the command that adds it to the host.";
pub const ALLOW_UNLOCKED: &str = "Changes are open until";
pub const ALLOW_SHORT: &str =
    "Ghostship checks this itself on the host. The last group can only be set on the host.";
pub const ALLOW_HOW: &str = "How to get a code";
pub const ALLOW_TICKS_KEPT: &str = "Your ticks are kept.";
pub const ALLOW_GROUP_READ: &str = "Read what the host reports";
pub const ALLOW_GROUP_ACT: &str = "Act on containers";
pub const ALLOW_GROUP_BIGGER: &str = "Bigger changes";
pub const ALLOW_GROUP_NETWORK: &str = "Network and watching";
pub const ALLOW_GROUP_HOST: &str = "Set on the host only";
pub const ALLOW_HOST_WHY: &str = "These are set in Ghostship's own file on the host, so someone who breaks into Bottleship can't turn them on. Tick what you want and Bottleship writes the whole file for you to copy. Nothing changes until you put it on the host.";
/// Under it, while words the host's code could change are listed there (#628).
pub const ALLOW_HOST_LOOKS: &str = "The ones that only look are here because this host's Ghostship can't do them yet: it is older, isn't connected, or its file doesn't give it what they need. Update Ghostship, tick what you want, and put the finished file on the host once. It is on then, and from there you turn it on and off above, with this host's code.";
/// Beside a box a passkey can't change.
pub const ALLOW_CODE_ONLY: &str = "needs this host's code";
pub const ALLOW_HOST_SHOW: &str = "Show the file to copy";
pub const HOST_OPEN: &str = "Open this host";
pub const HOST_OPEN_HINT: &str = "Live numbers, containers, services, drives and usage";
pub const HOST_JUMP_LABEL: &str = "On this page";
pub const HOST_JUMP_ALLOW: &str = "Permissions";
pub const HOST_JUMP_LIMITS: &str = "Alert limits";
pub const HOST_JUMP_REACH: &str = "Address";
pub const HOST_JUMP_WATCH: &str = "Watching";
pub const HOST_JUMP_DANGER: &str = "Pair again \u{b7} Remove";
pub const HOST_DANGER_HEADING: &str = "Pair again \u{b7} Remove";

/// "11 of 30 on": how many of the words this form changes are allowed.
pub fn allow_count(on: usize, all: usize) -> String {
    format!("{on} of {all} on")
}

/// A short name for one allow-list word, for the form's boxes. The long
/// sentence ([`allow_word`]) is the box's tooltip.
pub fn allow_short(word: &str) -> &'static str {
    match word {
        "stats" => "CPU, memory, load, uptime",
        "temperatures" => "Temperatures",
        "disks" => "Disk space",
        "gpus" => "Graphics cards",
        "drives" => "Drive health (SMART)",
        "units" => "System services list",
        "containers" => "Container list",
        "events" => "Engine events",
        "processes" => "Processes in a container",
        "images" => "Images",
        "start" => "Start",
        "stop" => "Stop",
        "restart" => "Restart",
        "pause" => "Pause and resume",
        "kill" => "Kill",
        "logs" => "Read logs",
        "inspect" => "See settings (secrets hidden)",
        "update" => "Update to the newest image",
        "rename" => "Rename",
        "remove" => "Remove",
        "healthcheck" => "Run a health check now",
        "reconfigure" => "Change restart policy and networks",
        "pods" => "Pods",
        "create" => "Make and edit containers",
        "storage_create" => "Make volumes and networks",
        "prune" => "Remove unused images and networks",
        "registries" => "Registry logins",
        "devices" => "Devices on the network",
        "wake" => "Wake a device",
        "watch" => "Watch Bottleship",
        "sweep" => "Look for devices in one subnet",
        "suricata" => "Intrusion alerts",
        "hostwatch" => "Watch the host itself",
        "services" => "Daily check of open ports",
        "unit_control" => "Start and stop system services",
        "prune_volumes" => "Remove unused volumes",
        "lldp" => "Switch port from LLDP",
        "identify" => "Ask open ports which app answers",
        "snmp" => "Read switches over SNMP",
        "stack_read" => "Read stack files in full",
        "stack_write" => "Write and deploy stacks",
        "stack_powers" => "Stacks with power over the host",
        "console" => "Console in a container",
        "app_files" => "Copy an app's own files",
        "import_files" => "Find files to import",
        "system_logs" => "Read the host's system logs",
        "vms" => "List a libvirt host's virtual machines",
        "disks_read" => "List the host's disks and what is on them",
        "network_read" => "Read the host's network settings",
        "accounts_read" => "List the people with an account",
        "disks_change" => "Mount, unmount and format disks",
        "network_change" => "Change the host's network settings",
        "accounts_change" => "Add, change and remove accounts",
        "update_ghostship" => "Update Ghostship",
        _ => allow_word(word),
    }
}
pub const ALLOW_CODE_LABEL: &str = "This host's Ghostship code";
/// The two lines that describe the code field, by id (not shown).
pub const ALLOW_CODE_DESCRIBED: &str = "allow-code-hint allow-note";
pub const ALLOW_CODE_HINT: &str = "Six digits from this host's own entry in your authenticator app, not the code you sign in to Bottleship with. Not needed while changes are open.";
pub const CODE_BAD: &str = "The code should be six digits. Nothing was sent.";
pub const ALLOW_SAVE: &str = "Save what this host allows";
pub const NOT_CONNECTED: &str = "The host isn't connected, so nothing was done.";
// Said when the wait ran out, and when the connection broke off during it.
pub const NO_ANSWER: &str = "No answer came from the host. It may or may not have happened: look at the container list in a minute.";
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
            "Start, stop and restart those services (set on the host only; needs a polkit rule)"
        }
        "containers" => "The container list",
        "start" => "Start containers",
        "stop" => "Stop containers",
        "restart" => "Restart containers",
        "logs" => "Read containers' logs",
        "update" => "Update containers (the newest image for the same tag; put back if it fails)",
        "inspect" => "See a container's settings (secrets hidden)",
        "prune" => "Remove unused images and networks (Ghostship keeps its own and protected ones)",
        "prune_volumes" => "Remove unused volumes, which deletes their data (set on the host only)",
        "pods" => "List pods and start, stop or restart them (Podman)",
        "remove" => "Remove containers and pods",
        "kill" => "Kill containers (stop them at once, without waiting)",
        "pause" => "Pause and resume containers",
        "healthcheck" => "Run a container's health check now (Podman)",
        "rename" => "Rename containers (not quadlets: change their file in Stacks)",
        "reconfigure" => "Change a running container's restart policy and networks",
        "processes" => "See the processes inside a container",
        "create" => "Make, duplicate, edit and recreate containers, and make pods",
        "storage_create" => "Make volumes and networks",
        "events" => "The engine's events",
        "images" => "Download, name, save and move images",
        "console" => {
            "Open a shell in a container and show a hidden value, one at a time (only someone on this host can allow this)"
        }
        "import_files" => {
            "Find and copy the files Import knows by name, in one folder given for it, for 24 hours (set on the host only: such a file can hold passwords)"
        }
        "app_files" => {
            "Copy an app's own file to import it, such as Uptime Kuma's checks (set on the host only: such a file can hold passwords)"
        }
        "vms" => {
            "List the virtual machines of a libvirt host, read only: names, state, size and addresses (needs the host's own code)"
        }
        "disks_read" => {
            "List the host's disks, what is on them and where (needs the host's own code)"
        }
        "network_read" => {
            "Read the host's network settings: cards, addresses, router and name servers (needs the host's own code)"
        }
        "disks_change" => {
            "Mount and unmount disks, and erase and format unused ones (set on the host only)"
        }
        "network_change" => {
            "Change the address, router and name servers of the host's network cards (set on the host only)"
        }
        "update_ghostship" => {
            "Update Ghostship itself when you press the button: the newest version of its own image, put back if it fails (needs the host's own code)"
        }
        "accounts_change" => {
            "Add, change, lock and remove people's accounts on the host, administrators too (set on the host only)"
        }
        "accounts_read" => {
            "List the people with an account on the host, and when they last signed in (needs the host's own code)"
        }
        "system_logs" => {
            "Read the host's own system logs, which can hold private things (needs the host's own code)"
        }
        "registries" => "Registry logins kept on the host (used for update checks and updates)",
        "stack_read" => {
            "Read stack files in full, including any passwords in them (set on the host only)"
        }
        "stack_powers" => {
            "Stacks with power over the host itself: privileged, devices, the host's network, any folder. This is root on the host (set on the host only)"
        }
        "stack_write" => {
            "Write, deploy and remove stacks in Bottleship's own folders (set on the host only; see the guide)"
        }
        "watch" => "Watch Bottleship (send its \"isn't answering\" alert)",
        "devices" => "List the devices on its network (read only; nothing is sent)",
        "sweep" => "Look for devices in its one home subnet each hour (GHOSTSHIP_SUBNET)",
        "suricata" => "Read Suricata's intrusion alerts (GHOSTSHIP_SURICATA_EVE, read only)",
        "hostwatch" => {
            "Watch the host itself: new ports, containers, changed files, failed SSH logins (needs the host's own code)"
        }
        "services" => {
            "Check once a day which devices answer on SSH, the web and apps' usual ports (needs the host's own code)"
        }
        "wake" => "Wake a device on its home subnet (Wake-on-LAN)",
        "lldp" => {
            "Say which switch port it is plugged into, from its own lldpd (needs the host's own code)"
        }
        "identify" => {
            "In the daily check, ask the ports of well-known apps and services a few fixed questions to see which app answers, and whether a VNC server, camera, remote desktop or UPS monitor is one (needs the host's own code)"
        }
        "snmp" => {
            "Read the switches named on the host over SNMP, read only, to say which port each device is on (needs the host's own code)"
        }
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

/// The same, with the host's reason after a refusal: making a container is
/// refused for many reasons (a folder reached through a link, a power the
/// host doesn't allow), and the log should say which, as it already does
/// when the refusal comes later.
pub fn outcome_log_with_reason(what: &str, answer: &super::Answer) -> String {
    match answer {
        super::Answer::Refused(why) if !why.trim().is_empty() => {
            let why = short_reason(why).map_or_else(|| redact(why.trim()), str::to_string);
            format!("{what} ({REFUSED}: {why})")
        }
        other => outcome_log(what, other),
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

/// An older Ghostship's refusal of a compose stack's `.env`.
pub const STACK_DOT_ENV_OLD: &str = "Update Ghostship on this host first: it can't take a file named .env yet, so nothing was done.";

/// What a request to Ghostship came to, in words.
pub fn answer(answer: &super::Answer) -> (bool, String) {
    match answer {
        super::Answer::Done(said) => (true, format!("{DONE}: {said}")),
        super::Answer::Refused(why) => (
            false,
            format!("{REFUSED}: {}", short_reason(why).unwrap_or(why)),
        ),
        super::Answer::NotConnected => (false, NOT_CONNECTED.to_string()),
        super::Answer::NoAnswer => (false, NO_ANSWER.to_string()),
    }
}

/// For the activity log: "restart sonarr".
pub fn action_log(action: &str, container: &str) -> String {
    format!("{action} {container}")
}

// ------------------------------------------------------------ pods (C5)

pub const PODS_HEADING: &str = "Pods";
pub const PODS_INTRO: &str = "Containers Podman runs together, sharing one network and their ports. A pod's own placeholder container isn't shown.";
pub const PODS_NONE: &str = "No pods on this host.";
pub const PODS_ADD_HINT: &str = "To add a pod, write a .pod file in Stacks.";
pub const POD_QUADLET: &str = "run by systemd";
pub const POD_ADD: &str = "Add pod";
pub const POD_ADD_BUTTON: &str = "Make the pod";
pub const POD_NAME_LABEL: &str = "Pod name";
pub const POD_PORTS_LABEL: &str = "Ports it publishes";
pub const POD_PORTS_HINT: &str = "One per line, host port then container port: 8080:80, or 5353:53/udp. Containers added to the pod share them.";
pub const POD_ENGINE_HINT: &str = "Made by Podman directly: it doesn't start again after a restart of the host. A .pod file in Stacks does.";
pub const FORM_PORTS_HINT: &str = "One per line, host port then container port: 8080:80, or 5353:53/udp. With no address in front, the port is open on every address of the host; 127.0.0.1:8080:80 opens it to the host alone.";
pub const FORM_PORTS_BAD: &str = "Those aren't ports: write each as 8080:80 or 5353:53/udp, or with an address in front as 127.0.0.1:8080:80, at most 16. With no address, the port is open on every address of the host.";
pub const FORM_PORT_UNNUMBERED: &str = "A port below has no fixed number on this stopped container, or is a range, so it is written with 0. Give it a number, or take the line out.";
pub const FORM_REOPEN: &str = "Bottleship was updated while this form was open, and the form doesn't show the ports' addresses. Open it again from the container's page.";
pub const DETAILS_NO_FIXED_PORT: &str = "no fixed number";
pub const POD_PORTS_BAD: &str =
    "Those aren't ports: write each as 8080:80 or 5353:53/udp, at most 16.";
pub const POD_NAME_BAD: &str =
    "A pod's name starts with a letter or digit, then letters, digits, _ . or -.";
/// The `.pod` file the stack editor starts with for Add pod.
pub const POD_STARTER_FILE: &str = "pod.pod";
pub const POD_STARTER_TEXT: &str = "[Pod]\n# PodName=media\n# PublishPort=8080:80\n";
pub const POD_NO_MEMBERS: &str = "No containers yet";
pub const POD_START: &str = "Start";
pub const POD_STOP: &str = "Stop";
pub const POD_RESTART: &str = "Restart";
pub const POD_REMOVE: &str = "Remove";
pub const POD_REMOVE_LIST: &str = "These containers are removed with it:";
pub const POD_REMOVE_NOTHING: &str = "It has no containers of its own.";
pub const POD_REMOVE_GONE: &str = "That pod isn't on the host any more.";
pub const CANCEL: &str = "Cancel";

/// The button word for a pod action.
pub fn pod_button(action: ghostship_proto::podman::PodAction) -> &'static str {
    use ghostship_proto::podman::PodAction;
    match action {
        PodAction::Start => POD_START,
        PodAction::Stop => POD_STOP,
        PodAction::Restart => POD_RESTART,
        PodAction::Remove => POD_REMOVE,
    }
}

/// "Remove the pod media?".
pub fn pod_remove_heading(pod: &str) -> String {
    format!("Remove the pod {pod}?")
}

/// "Remove media and its 3 containers".
pub fn pod_remove_button(pod: &str, members: usize) -> String {
    match members {
        0 => format!("Remove {pod}"),
        1 => format!("Remove {pod} and its container"),
        n => format!("Remove {pod} and its {n} containers"),
    }
}

/// The activity log's words for a pod action.
pub fn pod_log(action: &str, pod: &str) -> String {
    format!("{action} the pod {pod}")
}

// ------------------------------------------------------------ rename and remove (C5)

pub const CHANGES_HEADING: &str = "Rename or remove";
pub const RENAME_LABEL: &str = "New name";
pub const RENAME_HINT: &str = "Letters, digits and _ . - only, starting with a letter or digit. A quadlet's name is in its file: change it in Stacks.";
pub const RENAME_BUTTON: &str = "Rename";
/// What a browser checks a new name against (the same rule as
/// [`container_name_ok`]).
pub const CONTAINER_NAME_PATTERN: &str = "[A-Za-z0-9][A-Za-z0-9_.\\-]{0,127}";
pub const REMOVE_VOLUMES_LABEL: &str = "Also remove its unnamed volumes (their data is deleted)";
pub const REMOVE_HINT: &str =
    "Only a stopped container can be removed. Named volumes are always kept.";

/// "Remove jellyfin".
pub fn remove_button(container: &str) -> String {
    format!("Remove {container}")
}

/// The activity log's words for a rename or remove.
pub fn change_log(change: &ghostship_proto::ContainerChange, container: &str) -> String {
    match change {
        ghostship_proto::ContainerChange::Rename { to } => format!("rename {container} to {to}"),
        ghostship_proto::ContainerChange::Remove {
            unnamed_volumes: true,
        } => {
            format!("remove {container} and its unnamed volumes")
        }
        ghostship_proto::ContainerChange::Remove { .. } => format!("remove {container}"),
        ghostship_proto::ContainerChange::RestartPolicy { policy } => {
            format!("set {container} to restart: {policy}")
        }
        ghostship_proto::ContainerChange::JoinNetwork { network } => {
            format!("connect {container} to {network}")
        }
        ghostship_proto::ContainerChange::LeaveNetwork { network } => {
            format!("disconnect {container} from {network}")
        }
    }
}

// ------------------------------------------------------------ settings (C5 Task 3)

pub const SETTINGS_HEADING: &str = "Change while it runs";
pub const SETTINGS_QUADLET: &str =
    "Its restart policy and networks are in its file: change them in Stacks.";
pub const RESTART_POLICY_LABEL: &str = "Restart policy";
pub const RESTART_POLICY_BUTTON: &str = "Set restart policy";
pub const JOIN_NETWORK_LABEL: &str = "Connect to network";
pub const JOIN_NETWORK_BUTTON: &str = "Connect";
pub const NETWORK_OWN_MODE: &str =
    "It uses the host's network or another container's, so it can't join or leave networks.";

/// The words for one of the engine's restart policies.
pub fn restart_policy_words(policy: &str) -> &'static str {
    match policy {
        "always" => "Always",
        "unless-stopped" => "Unless stopped by hand",
        "on-failure" => "Only after a failure",
        _ => "Never",
    }
}

pub const LEAVE_LAST_SAYS: &str = "It's the only network it has: once disconnected, other containers can't reach it and its ports stop answering until it joins one again.";

/// "Disconnect sonarr from its only network, frontend?".
pub fn leave_last_heading(container: &str, network: &str) -> String {
    format!("Disconnect {container} from its only network, {network}?")
}

/// "Disconnect from backend".
pub fn leave_network_button(network: &str) -> String {
    format!("Disconnect from {network}")
}

/// For the activity log: "restart sonarr (Refused)".
pub fn refused_log(what: &str) -> String {
    format!("{what} ({REFUSED})")
}

pub const LOGS_LINK: &str = "Logs";
pub const LOGS_TITLE: &str = "Logs";
pub const LOGS_OWNER_ONLY: &str =
    "Only the Admin can read the logs of a host the Admin added: logs often hold keys.";
pub const LOGS_INTRO: &str = "The newest lines this container wrote, newest last, with times in UTC. Nothing is kept: Bottleship asks the host each time, and logs can hold secrets (common codes in web addresses are hidden, but not every secret can be recognised). With scripts on, new lines appear every 5 seconds. Common problems get a short explanation under their line.";
pub const LOGS_NONE: &str = "No lines yet.";
/// Before a known line's explanation (#31), and before what to try.
pub const LOG_HELP_SUMMARY: &str = "What this means:";
pub const LOG_HELP_TRY: &str = "Try:";
pub const LOGS_REFRESH: &str = "Refresh";
pub const LOGS_OFF: &str =
    "This host doesn't allow reading logs. Tick “Read logs” under What this host allows.";

pub const LOGS_STOPPED: &str = "New lines stopped: ";

/// Why a host is sent nothing, after "Refused: " or a name: it doesn't allow
/// this word. The ones only the host's own file sets have no tick to name.
pub fn not_allowed(word: &str) -> String {
    let name = allow_short(word);
    if ghostship_proto::HOST_ONLY_WORDS.contains(&word) {
        return format!(
            "this host doesn't allow “{name}”. It can only be turned on there: add \"{word}\" to GHOSTSHIP_ALLOW and restart Ghostship."
        );
    }
    format!("this host doesn't allow it. Tick “{name}” under What this host allows.")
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

/// Drive health that has stopped being read on a host.
pub fn condition_drive_reader(state: ghostship_proto::drives::FileState) -> &'static str {
    use ghostship_proto::drives::FileState;
    match state {
        FileState::Missing => {
            "Drive health is no longer checked: the file the host's SMART timer writes is not there. A drive that goes bad now is not noticed"
        }
        FileState::Read | FileState::Stale => {
            "Drive health is no longer checked: the host's SMART timer has stopped writing its file. A drive that goes bad now is not noticed"
        }
        FileState::Unreadable => {
            "Drive health is no longer checked: the file the host's SMART timer writes can't be used. A drive that goes bad now is not noticed"
        }
    }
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
            "The load is {value:.0} % of the host's cores now (warning from {warning:.0} % held {minutes} minutes, critical from {critical:.0} %)"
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
        "{machine}: more problems this hour than alerts are sent for; see its page in Host settings"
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

/// "storage-box restarted at 03:12. It had been running for 41 days."
/// (0.0.6): the whole message.
pub fn host_restarted(machine: &str, at: &str, ran: i64) -> String {
    format!(
        "{machine} restarted at {at}. It had been running for {}.",
        ago(ran)
    )
}

/// "media-box has 12 system updates waiting, 3 of them for security."
/// (0.0.6): the whole message.
pub fn security_updates(machine: &str, count: u32, security: u32) -> String {
    match (count, security) {
        (1, _) => format!("{machine} has 1 system update waiting, for security."),
        (all, security) if all == security => {
            format!("{machine} has {all} system updates waiting, all of them for security.")
        }
        (all, security) => {
            format!("{machine} has {all} system updates waiting, {security} of them for security.")
        }
    }
}

/// "media-box: the disk “films” will be full in about 9 days. It is 78%
/// full." (0.0.6): the whole message.
pub fn disk_full_soon(machine: &str, disk: &str, days: f64, percent: f64) -> String {
    let when = if days < 1.0 {
        "within a day".to_string()
    } else if days < 2.0 {
        "in about a day".to_string()
    } else {
        format!("in about {days:.0} days")
    };
    format!(
        "{machine}: the disk “{disk}” will be full {when}. It is {:.0}% full.",
        percent.floor()
    )
}

/// "media-box: newer versions of Jellyfin, Sonarr and Radarr." (0.0.6): the
/// whole message, kept to what an alert takes.
pub fn app_updates(machine: &str, names: &[&str]) -> String {
    const ROOM: usize = 100;
    let mut shown: Vec<&str> = Vec::new();
    let mut length = 0;
    for name in names {
        length += name.chars().count() + 2;
        if length > ROOM && !shown.is_empty() {
            break;
        }
        shown.push(name);
    }
    let more = names.len() - shown.len();
    match (shown.as_slice(), more) {
        ([], _) => format!("{machine}: newer versions are waiting."),
        ([one], 0) => {
            let one: String = one.chars().take(ROOM).collect();
            format!("{machine}: a newer version of {one}.")
        }
        ([first @ .., last], 0) => {
            format!(
                "{machine}: newer versions of {} and {last}.",
                first.join(", ")
            )
        }
        (some, more) => {
            let some: String = some.join(", ").chars().take(ROOM).collect();
            format!("{machine}: newer versions of {some} and {more} more.")
        }
    }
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
        "drive" if subject == super::conditions::DRIVE_READER => {
            format!("{machine}: drive health is being read again")
        }
        _ => match subject.strip_prefix(super::conditions::WATCHDOG) {
            Some(what) => format!("{machine}: {what} can no longer be reached around the gate"),
            None => format!("{machine}: {subject} is running normally again"),
        },
    }
}

/// One thing that went wrong while a machine was away.
#[derive(Clone)]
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
pub(crate) fn how_long(seconds: i64) -> String {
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
        HostChange::Rights => format!("{subject} was given the host's own powers"),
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
        "{machine} hasn't reached Bottleship for 5 minutes, and Bottleship's address doesn't answer. The ship may be down: check the host it runs on."
    )
}

/// The watcher's alert when Bottleship answers again.
pub fn watch_back(machine: &str) -> String {
    format!("{machine} reaches Bottleship again.")
}

pub const REACH_HEADING: &str = "Address for its apps";
pub const REACH_INTRO: &str = "Apps found on this host are added with an address that starts with the name the host calls itself. If other hosts can't find it by that name, type a name or number that works, like 192.168.1.20 or nas.lan. Leave it empty to use its own name.";
pub const REACH_SAVED: &str = "The address is saved.";
pub const REACH_LOG: &str = "changed the address its apps are reached at";
pub const REACH_REFUSED: &str = "That isn't a name or number an address can start with. Use letters, digits, dots and hyphens only (no http://, port or slash).";

pub const WATCHER_HEADING: &str = "Watch Bottleship";
pub const WATCHER_INTRO: &str = "When Bottleship itself stops answering, it can't send its own alerts. One host can do it instead: its Ghostship sends \"Bottleship isn't answering\" after 5 minutes, and \"answering again\" when it's back, to the notification services that ticked \"Bottleship itself stops answering\" (not email). Those services' addresses and tokens are copied to that host.";
pub const WATCHER_NOT_ALLOWED_NOW: &str = "But it no longer allows “Watch Bottleship”, so it has dropped its copy and won't send the alert. Tick it again under What this host allows, or choose another host.";
pub const WATCHER_NOT_ALLOWED: &str =
    "This host doesn't allow it. Tick “Watch Bottleship” under What this host allows first.";

/// The Co-Admin notice for the Admin.
/// What the Admin is told when a Co-Admin makes a new pairing code (#125).
pub fn co_admin_new_code(co_admin: &str, machine: &str) -> String {
    format!("{co_admin} made a new pairing code for {machine}")
}

/// What the Admin is told when a Co-Admin removes a machine (#125).
pub fn co_admin_removed(co_admin: &str, machine: &str) -> String {
    format!("{co_admin} removed the host {machine}")
}

pub fn co_admin_watcher(co_admin: &str, machine: &str, on: bool) -> String {
    if on {
        format!("{co_admin} made {machine} watch Bottleship (it gets a copy of the alert settings)")
    } else {
        format!("{co_admin} stopped {machine} watching Bottleship")
    }
}
pub const WATCHER_ON: &str = "This host watches Bottleship.";
pub const WATCHER_OFF: &str = "This host doesn't watch Bottleship.";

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
/// A container's log line, for the Logs tab, a search and the download:
/// secrets in addresses hidden ([`redact`]), then Ghostship's own rule for
/// log lines (names, Bearer and Basic, secret-looking words). Activity and
/// alerts keep [`redact`] alone.
pub fn hide_log(line: &str) -> String {
    ghostship_proto::inspect::hide_log_line(&redact(line))
}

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
pub const MAP_TITLE: &str = "Container settings";
pub const MAP_INTRO: &str = "What each host runs, as its Ghostship last reported it: Podman pods and compose projects, their containers, and for each app behind Caddy the way in from the internet.";
pub const MAP_INTRO_MORE: &str = "Containers' settings and passwords are never read for this.";
/// Settings → Container settings, without a host chosen.
pub const CONTAINERS_SETTINGS_INTRO: &str =
    "Which hosts send their containers, and what Bottleship does with them.";
pub const CONTAINERS_LIST_LINK: &str = "See all containers";
pub const CONTAINERS_HOSTS_HEADING: &str = "Hosts";
pub const CONTAINERS_COL_HOST: &str = "Host";
pub const CONTAINERS_MAP_LINK: &str = "Map and details";
pub const CONTAINER_ALERTS_WHAT: &str =
    "Be told when a container stops, uses too much, or writes something to its logs.";
pub const CONTAINER_ALERTS_OPEN: &str = "Change alert rules";
pub const MAP_NO_MACHINES: &str = "No hosts with Ghostship yet.";
pub const MAP_ADD_MACHINE: &str = "Add one under Hosts.";
pub const MAP_ALL_MACHINES: &str = "All hosts";
pub const MAP_NOT_ALLOWED: &str =
    "This host doesn't allow \"containers\", so its Ghostship sends no container list.";
pub const MAP_NO_DETAILS: &str = "Pods, networks, images and quadlet files show once this host's Ghostship has sent them (it is asked when it connects, and every 10 minutes). An older Ghostship doesn't send them: update it.";
pub const MAP_DETAILS_FROM: &str = "Details from";
pub const MAP_TRUNCATED: &str =
    "This host has more than the map can show: some containers, images or files are left out.";
pub const MAP_LABEL: &str = "A map of each host: its pods and compose projects, their containers, and the apps that reach them through Caddy. The tables below list the same, with more detail.";
pub const MAP_SHOW: &str = "Show the map";
pub const MAP_INTERNET: &str = "Internet";
pub const MAP_ALONE: &str = "On its own";
pub const MAP_POD: &str = "Pod";
pub const MAP_PROJECT: &str = "Compose project";
// C6 Task 9: Dozzle's labels (dev.dozzle.* or ghostship.*).
pub const MAP_LABEL_GROUP: &str = "Group label";
pub const MAP_LABEL_OPEN: &str = "Open";
pub const MAP_LABEL_KEPT: &str = "Stopped on purpose (keep label)";
pub const MAP_LABEL_UPDATE_OFF: &str = "Never updated (update=off label)";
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
    format!("{machine}: {container} has the container socket, so it can do anything on the host.")
}
pub fn host_privileged(machine: &str, container: &str) -> String {
    format!("{machine}: {container} runs privileged, so it can do anything on the host.")
}
pub fn host_network(machine: &str, container: &str) -> String {
    format!("{machine}: {container} uses the host's own network, around its firewall rules.")
}
pub fn host_strong_rights(machine: &str, container: &str, caps: &[String]) -> String {
    format!(
        "{machine}: {container} was given {}, about as strong as privileged mode.",
        caps.join(", ")
    )
}
pub fn host_processes(machine: &str, container: &str) -> String {
    format!("{machine}: {container} shares the host's processes, so it can reach into them.")
}
pub fn host_root(machine: &str, container: &str, folders: &[String]) -> String {
    format!(
        "{machine}: {container} has the host's own system folders mounted in ({}), which can include the container socket.",
        folders.join(", ")
    )
}
pub fn host_devices(machine: &str, container: &str, devices: &[String]) -> String {
    format!(
        "{machine}: {container} has devices from the host ({}); a graphics card for video is common, a disk or memory is not.",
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
        "{machine}: host watch was turned off on the host itself, and what it knew was forgotten."
    )
}
pub const HOST_EXPECTED_BUTTON: &str = "Expected";
pub const HOST_EXPECTED_DONE: &str = "Marked expected: it won't be warned about again.";
pub const HOST_EXPECTED_GONE: &str = "That warning is no longer there.";
pub const HOST_EXPECTED_ADMIN_ONLY: &str =
    "Only the Admin can mark this expected: it gives a container the whole host.";

pub fn expected_log(subject: &str) -> String {
    format!("marked expected: {subject}")
}
pub fn co_admin_expected(co_admin: &str, machine: &str, subject: &str) -> String {
    format!("{co_admin} marked a host watch warning on {machine} as expected: {subject}")
}

// Waking a device (step 52).
pub const WAKE_NOT_FROM_THERE: &str = "That host can't wake this device: it doesn't allow \"wake\", or hasn't seen the device on its network.";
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
pub const FILTER_NONE: &str = "No host matches. Clear the search or choose All hosts.";
pub const LEVEL_WARNING: &str = "warning";
pub const LEVEL_CRITICAL: &str = "critical";

/// What the "Show" choice says.
pub fn show_label(show: super::table::Show) -> &'static str {
    use super::table::Show;
    match show {
        Show::All => "All hosts",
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
        Column::Network => COL_NETWORK,
        Column::Battery => COL_BATTERY,
        Column::Updates => COL_UPDATES,
        Column::Drives => COL_DRIVES,
        Column::Services => ALL_TAB_SERVICES,
        Column::Containers => COL_CONTAINERS,
        Column::Uptime => COL_UPTIME,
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
pub const LIMITS_INTRO: &str = "This host warns you when a level is held at or above the first number, and it turns critical at or above the second. Disk use warns at once; the others must be held for the minutes you set (five for temperature and ten for the rest when you set none, up to sixty). Load is the host's one-minute load average as a share of its cores. Network traffic counts every connection, both ways, and the standard limit is so high that it raises nothing until you set a lower one.";
pub const LIMITS_WARNING: &str = "Warn at";
pub const LIMITS_CRITICAL: &str = "Critical at";
pub const STAND_IN_TYPE: &str = "text/html; charset=utf-8";
pub const STAND_IN_DISPOSITION: &str = "attachment; filename=\"ship-down.html\"";
pub const STAND_IN_LINK: &str = "Download the stand-in page";
pub const STAND_IN_HINT: &str =
    "A second host can show it when this whole host is down; the guide is docs/TAKEOVER.md.";
pub const LIMITS_MINUTES: &str = "Held for (minutes)";
pub const LIMITS_AT_ONCE: &str = "at once";
pub const LIMITS_ALL_HEADING: &str = "Alert limits for every host";
pub const LIMITS_ALL_INTRO: &str = "Set the same limits on all the hosts at once. It replaces each host's own limits for the kinds below.";
pub const LIMITS_ALL_LOG: &str = "set the alert limits of every host";
pub const LIMITS_ALL_SUBJECT: &str = "every host";
pub const LIMITS_DISK: &str = "Disk use (%)";
pub const LIMITS_HOT: &str = "Temperature (°C)";
pub const LIMITS_CPU: &str = "Processor use (%)";
pub const LIMITS_MEMORY: &str = "Memory use (%)";
pub const LIMITS_LOAD: &str = "Load (% of the cores)";
pub const LIMITS_NETWORK: &str = "Network traffic (MB/s)";
pub const LIMITS_STANDARD: &str = "Standard limits are in use for everything.";
pub const LIMITS_OWN: &str = "Some limits are set for this host; the rest are standard.";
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
/// Limits an import kept until the host was added.
pub const LIMITS_WAITED_LOG: &str = "got the alert limits an import kept for it";
pub const LIMITS_RESET_LOG: &str = "went back to the standard alert limits";
pub fn co_admin_limits(co_admin: &str, machine: &str) -> String {
    format!("{co_admin} changed the alert limits of {machine}")
}

pub const DRIVE_LOG_NAMED: &str = "named a drive";
pub const DRIVE_LOG_ARCHIVED: &str = "archived a drive";
pub const DRIVE_LOG_BACK: &str = "brought back an archived drive";
pub fn co_admin_drive(co_admin: &str, machine: &str) -> String {
    format!("{co_admin} changed a drive of {machine}")
}

/// The activity log's line for a limit set or taken away (#593).
pub fn drive_limit_log(name: &str, device: &str, most: Option<u64>) -> String {
    match most {
        Some(most) => format!("set a drive limit: {name} of {device} up to {most}"),
        None => format!("removed a drive limit: {name} of {device}"),
    }
}

// Drive details: the attribute table.
pub const DRIVE_DETAILS: &str = "Attributes";
pub const ATTR_HEADING: &str = "Attributes";
pub const ATTR_NOTE: &str =
    "Critical is Bottleship's own list of the attributes that predict disk failure.";
pub const ATTR_NONE: &str = "No attribute table from this drive yet. Its host's Ghostship may be older than the one that sends it, or the drive may not give one (a USB box or a RAID card often hides it).";
pub const ATTR_FILTER: &str = "Show";
pub const ATTR_CRITICAL: &str = "Critical";
pub const ATTR_ALL: &str = "All";
pub const ATTR_BACK: &str = "Back to the drives";
pub const ATTR_COL_STATUS: &str = "Status";
pub const ATTR_COL_ID: &str = "ID";
pub const ATTR_COL_NAME: &str = "Attribute";
pub const ATTR_COL_VALUE: &str = "Value";
pub const ATTR_COL_WORST: &str = "Worst";
pub const ATTR_COL_THRESHOLD: &str = "Threshold";
pub const ATTR_COL_RAW: &str = "Raw";
pub const ATTR_COL_HISTORY: &str = "History";
pub const ATTR_FAILED: &str = "Failed";
pub const ATTR_WATCH: &str = "Watch";
pub const ATTR_PASSED: &str = "Passed";
pub const ATTR_SHOWN: &str = "Shown only";
pub fn attr_as_of(time: &str) -> String {
    format!(
        "As of {time}. The host reads its drives once an hour; the history is kept for 90 days."
    )
}
pub fn attr_hidden(count: usize) -> String {
    if count == 1 {
        "1 more attribute is not on the critical list.".to_string()
    } else {
        format!("{count} more attributes are not on the critical list.")
    }
}

/// An attribute's name as a person reads it: an NVMe drive's by its meaning,
/// an ATA drive's as smartctl names it, with spaces.
pub fn attribute_name(attribute: &ghostship_proto::Attribute) -> String {
    if attribute.id > 0 {
        // The critical ones by what they count; the rest as smartctl names them.
        return match attribute.id {
            5 => "Reallocated sectors".to_string(),
            10 => "Spin retries".to_string(),
            184 => "End-to-end errors".to_string(),
            187 => "Reported uncorrectable errors".to_string(),
            188 => "Command timeouts".to_string(),
            196 => "Reallocation events".to_string(),
            197 => "Pending sectors".to_string(),
            198 => "Uncorrectable sectors".to_string(),
            199 => "Interface CRC errors".to_string(),
            201 => "Soft read errors".to_string(),
            _ => attribute.name.replace('_', " "),
        };
    }
    match attribute.name.as_str() {
        "critical_warning" => "Critical warning",
        "temperature" => "Temperature",
        "available_spare" => "Available spare",
        "percentage_used" => "Percentage used",
        "data_units_read" => "Data units read",
        "data_units_written" => "Data units written",
        "host_reads" => "Host reads",
        "host_writes" => "Host writes",
        "controller_busy_time" => "Controller busy time",
        "power_cycles" => "Power cycles",
        "power_on_hours" => "Power on hours",
        "unsafe_shutdowns" => "Unsafe shutdowns",
        "media_errors" => "Media errors",
        "num_err_log_entries" => "Error log entries",
        "warning_temp_time" => "Time above warning temperature",
        "grown_defects" => "Grown defects",
        "read_uncorrected" => "Read errors not corrected",
        "write_uncorrected" => "Write errors not corrected",
        "verify_uncorrected" => "Verify errors not corrected",
        "read_corrected" => "Read errors corrected",
        "write_corrected" => "Write errors corrected",
        "verify_corrected" => "Verify errors corrected",
        "read_corrected_fast" => "Read errors corrected at once",
        "write_corrected_fast" => "Write errors corrected at once",
        "verify_corrected_fast" => "Verify errors corrected at once",
        "read_corrected_delayed" => "Read errors corrected with a delay",
        "write_corrected_delayed" => "Write errors corrected with a delay",
        "verify_corrected_delayed" => "Verify errors corrected with a delay",
        "read_corrected_retries" => "Read errors corrected by trying again",
        "write_corrected_retries" => "Write errors corrected by trying again",
        "verify_corrected_retries" => "Verify errors corrected by trying again",
        "read_correction_runs" => "Read corrections started",
        "write_correction_runs" => "Write corrections started",
        "verify_correction_runs" => "Verify corrections started",
        "read_gigabytes" => "Read in all, in GB",
        "write_gigabytes" => "Written in all, in GB",
        "verify_gigabytes" => "Verified in all, in GB",
        other => return other.replace('_', " "),
    }
    .to_string()
}

/// "Reallocated sectors: 8": the attribute a drive is failing or worth
/// watching for, with its raw value as the drive gives it.
pub fn attribute_reason(attribute: &ghostship_proto::Attribute) -> String {
    format!(
        "{}: {}",
        attribute_name(attribute),
        attribute_raw(attribute)
    )
}

/// The raw value as the drive gives it: smartctl's own text when it is more
/// than the number.
pub fn attribute_raw(attribute: &ghostship_proto::Attribute) -> String {
    attribute
        .raw_text
        .clone()
        .unwrap_or_else(|| attribute.raw.to_string())
}

pub fn condition_drive_growing(drive: &str, name: &str, before: u64, now: u64) -> String {
    format!(
        "Drive {drive} is getting worse: {name} went from {before} to {now} in the last day. Keep a backup of what is on it"
    )
}

/// A drive that counts more than the limit an admin set for it (#593).
pub fn condition_drive_limit(drive: &str, name: &str, count: u64, most: u64) -> String {
    format!(
        "Drive {drive} passed the limit set for it: {name}: {count}, and the limit is {most}. Keep a backup of what is on it"
    )
}

/// The name of the reading a drive's limit is for.
pub fn reading_name(id: u32, name: &str) -> String {
    attribute_name(&ghostship_proto::Attribute {
        id,
        name: name.to_string(),
        ..Default::default()
    })
}

pub fn condition_drive_attribute(drive: &str, reason: &str) -> String {
    format!(
        "Drive {drive} has a failing SMART attribute ({reason}). Back up what is on it and replace it"
    )
}

/// One line on what an attribute counts, for the ones on the critical list.
pub fn attribute_hint(attribute: &ghostship_proto::Attribute) -> Option<&'static str> {
    if attribute.id > 0 {
        return Some(match attribute.id {
            5 => {
                "Sectors moved because they went bad. A few are normal on an old drive; a number that keeps growing is not."
            }
            10 => {
                "Times the disk had to retry spinning up. Above 0 means the motor or power is struggling."
            }
            184 => "Errors between the drive's cache and its platters.",
            187 => "Errors the drive could not fix when reading.",
            188 => "Commands that timed out.",
            196 => "Times a bad sector was moved.",
            197 => "Sectors waiting to be moved: they could not be read yet.",
            198 => "Sectors that could not be read or written at all.",
            199 => {
                "Errors on the cable between the drive and the computer. Often the cable, not the drive."
            }
            201 => "Errors the drive had to correct on the fly while reading.",
            _ => return None,
        });
    }
    Some(match attribute.name.as_str() {
        "critical_warning" => {
            "Bits the drive sets when it is in trouble. Anything above 0 is a failure."
        }
        "available_spare" => "Spare cells left, in percent. It falls as cells wear out.",
        "percentage_used" => {
            "How much of the drive's rated life is used. Past 100 it is beyond its rating."
        }
        "media_errors" => "Errors the drive could not fix in its flash.",
        "grown_defects" => {
            "Sectors that went bad since the drive was made. A few are normal on an old drive; above 40 it is failing."
        }
        "read_uncorrected" | "write_uncorrected" | "verify_uncorrected" => {
            "Errors the drive could not correct, since it was made. Above 10 it is failing."
        }
        "num_err_log_entries" => {
            "Entries in its error log. They include harmless ones, so this is only shown."
        }
        _ => return None,
    })
}

// Drives tab: temperature history, names and archive.
pub const DRIVE_HEAT_HEADING: &str = "Temperature";
pub const DRIVE_HEAT_TITLE: &str = "Drive temperature";
pub const DRIVE_HEAT_SUB: &str = "each drive, one reading an hour, the last 7 days";
pub const DRIVE_NAMES_HEADING: &str = "Names and archive";
pub const DRIVE_NAMES_INTRO: &str = "Give a drive a name you know it by. Archive a drive that was taken out: it leaves the lists, and an alert it had clears within about 5 minutes. It raises none after that, and comes back from here.";
pub const DRIVE_NAMES_LOCKED: &str =
    "The Admin added this host, so only the Admin can name or archive its drives.";
pub const DRIVE_NAME_PLACEHOLDER: &str = "Name (optional)";
pub const DRIVE_SAVE_NAME: &str = "Save name";
pub const DRIVE_ARCHIVE: &str = "Archive";
pub const DRIVE_UNARCHIVE: &str = "Bring back";
pub const DRIVE_ARCHIVED_HEADING: &str = "Archived drives";
// Hosts > Drives > Attributes: an admin's own limits (#593).
pub const DRIVE_WITHIN: &str = "Healthy, within your limit";
pub const ATTR_WITHIN: &str = "Within your limit";
pub const ATTR_COL_LIMIT: &str = "Your limit";
pub const DRIVE_LIMITS_HEADING: &str = "Your limits";
pub const DRIVE_LIMITS_INTRO: &str = "A count that has stayed the same for years can be left alone up to a limit you choose. The drive's own \"failing\" verdict always counts, whatever the limit.";
pub const DRIVE_LIMITS_LOCKED: &str =
    "The Admin added this host, so only the Admin can set limits for its drives.";
pub const DRIVE_LIMITS_NO_HOURS: &str = "This drive doesn't say how long it has run. Without that a swapped drive can't be told apart, so it can't have a limit.";
pub const DRIVE_LIMIT_REASON: &str = "Reason";
pub const DRIVE_LIMIT_WHY: &str = "Why this is fine";
pub const DRIVE_LIMIT_SAVE: &str = "Save limit";
pub const DRIVE_LIMIT_REMOVE: &str = "Remove";
pub const DRIVE_LIMIT_SAVED: &str =
    "Limit saved. An alert it covers clears within about 5 minutes.";
pub const DRIVE_LIMIT_REMOVED: &str = "Limit removed.";
pub const DRIVE_LIMIT_ASIDE: &str = "Not used: the running hours or the count don't fit the drive it was set for, so this may be another drive. If it is the same one, save the limit again.";
pub fn drive_limit_label(name: &str) -> String {
    format!("{name}: leave alone up to")
}
/// "Reallocated sectors: 8. Your limit is 8."
pub fn drive_limit_line(name: &str, count: u64, most: u64) -> String {
    format!("{name}: {count}. Your limit is {most}.")
}
/// "Set by Sam on 2026-12-21 10:00, when it counted 8."
pub fn drive_limit_set_by(who: Option<&str>, when: &str, count: u64) -> String {
    match who {
        Some(who) => format!("Set by {who} on {when}, when it counted {count}."),
        None => format!("Set on {when}, when it counted {count}."),
    }
}
/// Why a limit was not saved.
pub fn drive_limit_refused(why: crate::machines::drive_limits::Refused) -> String {
    use crate::machines::drive_limits::Refused;
    match why {
        Refused::NothingToWatch => {
            "Not saved: this reading has nothing a limit can be set for now.".to_string()
        }
        Refused::NoHours => format!("Not saved. {DRIVE_LIMITS_NO_HOURS}"),
        Refused::TooLow(count) => {
            format!(
                "Not saved: the limit has to be a whole number, {count} or more. That is what the drive counts now."
            )
        }
        Refused::TooHigh(most) => format!("Not saved: the limit can be {most} at most."),
        Refused::NoReason => {
            "Not saved: write the reason, so it is clear later why this is fine.".to_string()
        }
    }
}
pub const DRIVE_ARCHIVED_HINT: &str = "Left out of the lists and alerts. A drive that shows up again with the same device and model stays archived until you bring it back.";

// Machine cards (#519, parts 1 to 3).
pub const USAGE_TITLE: &str = "Host usage";
pub const USAGE_INTRO: &str = "What one host has been doing: its numbers now and its graphs. Point at one graph and the same moment is marked on all of them.";
pub const USAGE_MACHINE: &str = "Host";
pub const USAGE_SHOW: &str = "Show";
pub const USAGE_NOW: &str = "Now";
pub const USAGE_GROUP_PROCESSOR: &str = "Processor, memory and heat";
pub const USAGE_GROUP_DISKS: &str = "Disks";
pub const USAGE_GROUP_NETWORK: &str = "Network";
pub const USAGE_GROUP_CONTAINERS: &str = "Busiest containers";
pub const USAGE_NO_READINGS: &str = "No readings in this time yet. Come back in a few minutes.";
pub const USAGE_QUIET: &str = "This host is not connected, so these numbers are old.";
pub const USAGE_BACK: &str = "Back to Hosts";
pub const USAGE_NO_MACHINES: &str = "No hosts yet.";
pub const USAGE_ZOOM_NOTE: &str =
    "Choose a shorter or longer time above to look closer or further back.";
pub const SHAPE_OK: &str = "\u{25cf}";
pub const SHAPE_PROBLEM: &str = "\u{25b2}";
pub const SHAPE_NONE: &str = "\u{25cb}";
pub const SHAPE_STOPPED: &str = "\u{25a0}";
pub const TILE_PROBLEM: &str = "problem";
// One word for a container's state everywhere (list, tiles, map, its
// page); the engine's own text ("Exited (143) 3 weeks ago") is a detail.
pub const STATE_RUNNING: &str = "Running";
pub const STATE_HEALTHY: &str = "Running, healthy";
pub const STATE_UNHEALTHY: &str = "Unhealthy";
pub const STATE_STOPPED: &str = "Stopped";
pub const STATE_FAILED: &str = "Stopped with an error";
pub const STATE_OOM: &str = "Stopped: ran out of memory";
pub const STATE_PAUSED: &str = "Paused";
pub const STATE_DEAD: &str = "Dead";
pub const STATE_STARTING: &str = "Starting";
pub const STATE_STOPPING: &str = "Stopping";
pub const STATE_REMOVING: &str = "Removing";
pub const STATE_RESTARTING: &str = "Restarting";
pub const TILE_RUNNING: &str = "running";
pub const TILE_STOPPED: &str = "stopped";
pub const DOT: &str = " \u{b7} ";

pub fn list_address(path: &str) -> String {
    format!("{path}?view=list")
}

pub fn usage_address(path: &str, id: &str, range: &str) -> String {
    format!("{path}?id={id}&range={range}")
}

pub fn signed(shape: &str, word: &str) -> String {
    format!("{shape} {word}")
}

/// A short "ago" for a quiet machine.
pub fn ago(seconds: i64) -> String {
    let seconds = seconds.max(0);
    match seconds {
        0..=89 => "a minute".to_string(),
        90..=5_399 => format!("{} minutes", (seconds + 30) / 60),
        5_400..=129_599 => format!("{} hours", (seconds + 1_800) / 3_600),
        _ => format!("{} days", (seconds + 43_200) / 86_400),
    }
}

pub const RING_VIEWBOX: &str = "0 0 36 36";
pub const RING_ROTATE: &str = "rotate(-90 18 18)";

pub fn ring_dash(fill: f64) -> String {
    format!("{fill:.1} {:.1}", 100.0 - fill)
}

/// The whole step (0 to 100) a theme's dial points its hand at.
pub fn ring_step(fill: f64) -> String {
    format!("{:.0}", fill.round())
}

pub fn ring_label(label: &str, centre: &str, word: &str) -> String {
    format!("{label}: {centre}, {word}")
}

pub fn strip_viewbox(width: usize) -> String {
    format!("0 0 {width} 1")
}

pub const VIEW_CARDS: &str = "Cards";
pub const VIEW_LIST: &str = "Table";
pub const ATTENTION_HEADING: &str = "Needs attention";
pub const NO_ATTENTION: &str = "Nothing needs attention.";
pub const OPEN_MACHINE: &str = "Open";
pub const RING_CPU: &str = "CPU";
pub const RING_MEMORY: &str = "Memory";
pub const RING_DISK: &str = "Disk";
pub const RING_TEMP: &str = "Temp";
pub const RING_NOT_KNOWN: &str = "Not known";
pub const RING_OK: &str = "OK";
pub const RING_WARNING: &str = "Warning";
pub const RING_CRITICAL: &str = "Critical";
pub const BUSY_HEADING: &str = "Busy, last 24 hours";
/// From the machine's lldpd (Scanopy port, P5).
pub const PLUGGED_INTO: &str = "Plugged into";
pub const UPLINK_TO: &str = "to";
pub const UPLINK_PORT: &str = "port";
/// The word before a switch's name in a problem line (S6).
pub const SWITCH: &str = "Switch";

/// The virtual machines of a libvirt host (S4).
pub const VMS_HEADING: &str = "Virtual machines";
pub const VMS_NONE: &str = "libvirt on this host lists no virtual machines.";
pub const VMS_HINT: &str = "Read only, from libvirt's read-only socket. Nothing here starts, stops or changes a machine. An address shows once the network knows the machine by one of its cards.";
pub const COL_VM_NAME: &str = "Machine";
pub const COL_VM_STATE: &str = "State";
pub const COL_VM_SIZE: &str = "Size";
pub const COL_VM_ADDRESS: &str = "Address";
pub const VM_NO_ADDRESS: &str = "Not seen on the network";

/// What libvirt says a virtual machine is doing, in plain words.
pub fn vm_state(state: ghostship_proto::vms::VmState) -> &'static str {
    use ghostship_proto::vms::VmState;
    match state {
        VmState::Running => "Running",
        VmState::Paused => "Paused",
        VmState::ShuttingDown => "Shutting down",
        VmState::Stopped => "Shut off",
        VmState::Crashed => "Crashed",
        VmState::Suspended => "Asleep",
        VmState::Unknown => "Not known",
    }
}

/// A virtual machine's size: "2 processors, 512 MB".
pub fn vm_size(cpus: u32, memory_mib: u64) -> String {
    let memory = size(i64::try_from(memory_mib.saturating_mul(1_048_576)).unwrap_or(i64::MAX));
    if cpus == 1 {
        format!("1 processor, {memory}")
    } else {
        format!("{cpus} processors, {memory}")
    }
}

/// Why a switch the host listed couldn't be read over SNMP, with the one
/// thing to do (S6); `None` for a reason a newer Ghostship may send.
pub fn switch_trouble(reason: &str) -> Option<&'static str> {
    match reason {
        "no_answer" => Some(
            "didn't answer. Check its address in GHOSTSHIP_SNMP, that SNMP is switched on in the switch, that the community is right (a wrong one gets no answer at all) and that nothing blocks UDP port 161 between this machine and the switch.",
        ),
        "error" => Some(
            "answered with an error. Its community may not be allowed to read the standard interface and bridge tables, or the switch doesn't have them.",
        ),
        "slow" => Some(
            "answered too slowly (over 8 seconds), so what it said was dropped. Check again in a few minutes, or look at how busy the switch is.",
        ),
        "empty" => Some(
            "answered, but its table of which device is on which port is empty. It may be a router, or keep that table somewhere Bottleship doesn't read, so devices can't be placed on its ports.",
        ),
        _ => None,
    }
}
pub const UPLINK_UNNAMED: &str = "a switch with no name";
pub const BUSY_NONE: &str = "No readings in the last 24 hours";
pub const CONTAINERS_HEADING: &str = "Containers";
pub const CONTAINERS_NONE: &str = "No containers reported";
pub const NO_LIMIT: &str = "No limit";
pub const SHOW_MORE: &str = "Show the rest";
pub const STALE_NOTE: &str = "Old numbers, not live";

/// A ring's centre: the number, or a dash when it isn't known.
pub fn ring_value(share: Option<f64>, unit: &str) -> String {
    share.map_or_else(
        || "\u{2013}".to_string(),
        |share| format!("{share:.0}{unit}"),
    )
}

pub fn busy_summary(average: f64, highest: f64) -> String {
    format!("{BUSY_HEADING}: average {average:.0} %, busiest hour {highest:.0} %")
}

pub fn last_heard(ago: &str) -> String {
    format!("Last heard {ago} ago")
}

pub fn container_summary(total: usize, running: usize, stopped: usize, problems: usize) -> String {
    let word = if total == 1 {
        "container"
    } else {
        "containers"
    };
    let mut text = format!("{total} {word}: {running} running");
    if stopped > 0 {
        text.push_str(&format!(", {stopped} stopped"));
    }
    if problems > 0 {
        let noun = if problems == 1 { "problem" } else { "problems" };
        text.push_str(&format!(", {problems} {noun}"));
    }
    text
}

pub fn more_containers(count: usize) -> String {
    format!("Show {count} more")
}

pub fn container_cpu(percent: f32) -> String {
    format!("CPU {percent:.0} %")
}

pub fn on_machine(name: &str) -> String {
    format!("on {name}")
}

// ---- One machine's tabs (#519, tasks 4 to 6) ----
pub const TABS_NAV: &str = "Parts of this host";
pub const TAB_OVERVIEW: &str = "Overview";
pub const TAB_CONTAINERS: &str = "Containers";
pub const TAB_SERVICES: &str = "Services";
pub const TAB_DRIVES: &str = "Drives";
pub const TAB_USAGE: &str = "Usage";
/// The host's own network cards and checks. Not "Network": that is the
/// whole network's menu item.
pub const TAB_TRAFFIC: &str = "Traffic";
/// Containers C3. Stacks live under Containers now; the word stays for the
/// links that lead there.
pub const TAB_STACKS: &str = "Stacks";
/// Links out of the host's tab row, to the lists that hold these.
pub const TABS_ELSEWHERE: &str = "Elsewhere for this host";
pub const SHORTCUT_STACKS_TITLE: &str = "Opens the stacks under Containers, showing this host only";
// This host's alerts, on its Overview.
pub const HOST_ALERTS_HEADING: &str = "This host's alerts";
pub const HOST_ALERTS_ALL: &str = "What makes this host alert you is set in its limits.";
pub const HOST_ALERTS_ALL_LINK: &str = "This host's limits";
pub const HOST_LIMITS_LOCKED: &str =
    "The Admin added this host, so only the Admin changes its alert limits.";
pub const LIMITS_MOVED: &str = "This host's alert limits are on its own page, next to its graphs.";
pub const LIMITS_MOVED_LINK: &str = "Set alert limits";
pub const BACK_TO_MACHINES: &str = "Hosts";
pub const UPDATED: &str = "Updated";
pub const WAITING_FIRST: &str = "Waiting for the first reading from this host.";
pub const THIS_MACHINE: &str = "This host";
pub const OS_LINE: &str = "System";
pub const ALERTS_NONE: &str = "Nothing is wrong.";
pub const ALERTS_SINCE: &str = "since";
pub const ALERTS_LINK: &str = "Open Host settings";
pub const USAGE_WAIT: &str = "Come back in a few minutes: there are not enough readings yet.";
pub const NETWORK_CHECKS_HEADING: &str = "Checks";
pub const NETWORK_CHECKS_OFF: &str = "No network checks yet. On that host, set GHOSTSHIP_CHECKS, like Web=https://example.com/health;Database=tcp:db.local:5432, and restart Ghostship.";
pub const NETWORK_NONE: &str = "No network figures yet.";
pub const NETWORK_FAILED: &str = "failed";
pub const NETWORK_WORKED: &str = "worked";
pub const DRIVES_SPACE: &str = "Space";
pub const DRIVES_POOLS: &str = "Pools";
/// Under the disks' space: why one can be missing.
pub const SPACE_MISSING: &str = "Is a disk missing? Only the system disk shows by itself: add a line to Ghostship's file or start command for each other disk. In Host settings, Show the file to copy has the line.";
pub const DRIVES_OFF: &str = "No drive health yet. It needs a small timer on the host that reads the drives, because Ghostship can't. Allow Drive health for this host in Host settings, then press Show the file to copy there: the page has the steps for the timer too.";
/// The reader works, and there is nothing to show.
pub const DRIVES_NONE: &str = "Drive health is read on this host, but no drive there gives any. A virtual disk, a USB box or a RAID card often gives none.";
/// Why the drives are not new, and whether what is shown is from before.
pub fn drives_reader(state: ghostship_proto::drives::FileState, shown: bool) -> String {
    use ghostship_proto::drives::FileState;
    let why = match state {
        FileState::Missing => "The file the host's SMART timer writes is not there.",
        FileState::Read | FileState::Stale => {
            "The host's SMART timer has not written its file for more than 3 hours."
        }
        FileState::Unreadable => {
            "The file the host's SMART timer writes can't be used: it can't be opened, is too big, has a time in the future or is not in the right form."
        }
    };
    let rest = if shown {
        " The drives below are as they were last read."
    } else {
        ""
    };
    format!(
        "{why}{rest} Look at the timer on the host; the steps are in the Ghostship guide (Drive health)."
    )
}
/// "3 more drives of this host are not shown."
pub fn drives_left_out(count: u32) -> String {
    let most = ghostship_proto::drives::MAX_DRIVES;
    if count == 1 {
        format!("1 more drive of this host is not shown (at most {most} are).")
    } else {
        format!("{count} more drives of this host are not shown (at most {most} are).")
    }
}
pub const DRIVE_LAST_READ: &str = "Last read";
/// What a drive is, for its details: firmware, turns, size and connection,
/// each only when it says so.
pub fn drive_facts(drive: &ghostship_proto::Drive) -> Vec<String> {
    let mut facts = Vec::new();
    if let Some(firmware) = &drive.firmware {
        facts.push(format!("Firmware {firmware}"));
    }
    let protocol = drive.protocol.as_deref();
    match drive.rotation {
        Some(0) => facts.push("Solid state".to_string()),
        Some(turns) => facts.push(format!("{turns} rpm")),
        None if protocol == Some("NVMe") => facts.push("Solid state".to_string()),
        None => {}
    }
    facts.extend(drive.form_factor.clone());
    // Only SATA has a speed smartctl tells, so an ATA drive with one is SATA.
    let kind = match (protocol, &drive.link) {
        (Some("ATA"), Some(_)) => Some("SATA"),
        (protocol, _) => protocol,
    };
    let speed = drive.link.as_ref().map(|now| match &drive.link_most {
        Some(most) if most != now => format!("{now} (it can do {most})"),
        _ => now.clone(),
    });
    match (kind, speed) {
        (Some(kind), Some(speed)) => facts.push(format!("{kind} at {speed}")),
        (Some(kind), None) => facts.push(kind.to_string()),
        (None, Some(speed)) => facts.push(speed),
        (None, None) => {}
    }
    facts
}
pub const DRIVE_FAILING: &str = "Failing";
pub const DRIVE_WATCH: &str = "Watch this drive";
pub const DRIVE_HEALTHY: &str = "Healthy";
pub const DRIVE_UNKNOWN: &str = "Not known";
pub const DRIVE_TEMP: &str = "Temperature";
pub const DRIVE_HOURS: &str = "On for";
pub const DRIVE_BAD: &str = "Bad sectors";
pub const DRIVE_WEAR: &str = "Worn";
pub const DRIVE_SPARE: &str = "Spare left";
pub const DRIVE_MEDIA: &str = "Media errors";
pub const DRIVE_READ: &str = "Read";
pub const DRIVE_WRITE: &str = "Write";
pub const NOT_KNOWN: &str = "Not known";
pub const CONTAINERS_FILTER: &str = "Show containers";
pub const FILTER_ALL: &str = "All";
pub const FILTER_RUNNING: &str = "Running";
pub const FILTER_STOPPED: &str = "Stopped";
pub const FILTER_PROBLEMS: &str = "Problems";
pub const CONTAINER_MEMORY: &str = "Memory";
pub const CONTAINER_MORE: &str = "More";
pub const CONTAINER_IMAGE: &str = "Image";
pub const CONTAINER_PORTS: &str = "Ports";
pub const CONTAINER_WHY: &str = "Why";
pub const ACTIONS_ELSEWHERE: &str = "To start, stop, restart or read the logs of one, use Host settings (it asks for two-step sign-in).";
pub const SERVICE_FAILED: &str = "Failed";
pub const SERVICE_RUNNING: &str = "Running";
pub const SERVICE_STOPPED: &str = "Stopped";
pub const SERVICE_COUNT_NONE: &str = "No system services reported yet.";
/// Hosts > Services, across every host.
pub const SERVICES_ALL: &str = "All services";
pub const SERVICES_SEARCH: &str = "Search services or hosts";
pub const SERVICES_NONE_MATCH: &str = "No services match.";
/// Rows from a host that is not connected: when it last said them.
pub fn as_of_offline(ago: Option<String>) -> String {
    match ago {
        Some(ago) => format!("As of {ago}, host offline"),
        None => "Host offline".to_string(),
    }
}
/// Rows from a host that is connected but has sent no reading lately.
pub fn as_of_quiet(ago: Option<String>) -> String {
    match ago {
        Some(ago) => format!("As of {ago}, no new readings"),
        None => "No readings yet".to_string(),
    }
}
/// Hosts > Disks and pools, across every host.
pub const DISKS_ALL: &str = "All";
pub const DISKS_ONLY: &str = "Disks";
pub const POOLS_ONLY: &str = "Pools";
pub const DISKS_OVER: &str = "Over a limit";
pub const DISKS_SEARCH: &str = "Search disks, pools or hosts";
pub const DISKS_NONE_MATCH: &str = "No disks or pools match.";
pub const DISKS_NONE: &str = "No disk space reported yet.";
pub const DISKS_EMPTY_HOW: &str =
    "A host lists its disks and pools here once it connects and allows it.";
pub const DISK_KIND: &str = "Disk";
pub const COL_DISK_OR_POOL: &str = "Disk or pool";
pub const COL_KIND: &str = "Kind";
pub const COL_USED: &str = "Used";
pub const COL_SIZE: &str = "Size";
pub const COL_FREE: &str = "Free";
pub const COL_HEALTH: &str = "Health";
/// "ZFS pool", "RAID pool", "btrfs pool".
pub fn pool_kind_label(kind: &str) -> String {
    format!("{} pool", pool_kind(kind))
}
/// A pool's own health word, in sentence case ("Online", "Degraded").
pub fn pool_health(health: &str) -> String {
    let lower = health.trim().to_lowercase();
    let mut letters = lower.chars();
    letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect())
        .unwrap_or_default()
}
pub const SERVICES_EMPTY_HOW: &str =
    "A host lists its system services here once it connects and allows it.";
pub const UPDATE_GHOSTSHIP: &str =
    "This Ghostship is older than this page. Update Ghostship on that host to see it.";
pub const LOW: &str = "Lowest";
pub const AVERAGE: &str = "Average";
pub const HIGH: &str = "Highest";

/// "Its host doesn't allow it yet: add "x" to GHOSTSHIP_ALLOW on that machine."
pub fn tab_not_allowed(word: &str) -> String {
    format!(
        "This host doesn't allow it yet. On that host, add \"{word}\" to GHOSTSHIP_ALLOW and restart Ghostship."
    )
}

/// "Containers 12" on a tab.
pub fn tab_with_count(name: &str, count: usize) -> String {
    format!("{name} {count}")
}

/// "Updated 4 seconds ago".
pub fn updated_ago(seconds: i64) -> String {
    let seconds = seconds.max(0);
    if seconds < 90 {
        format!("{UPDATED} {seconds} seconds ago")
    } else {
        format!("{UPDATED} {} ago", ago(seconds))
    }
}

/// "34 °C".
pub fn degrees(celsius: f32) -> String {
    format!("{celsius:.0} °C")
}

/// "2.1 years".
pub fn years_on(hours: u64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let years = hours as f64 / 8_766.0;
    if years >= 1.0 {
        format!("{years:.1} years")
    } else if hours / 24 == 1 {
        "1 day".to_string()
    } else {
        format!("{} days", hours / 24)
    }
}

/// "8 (+3)": bad sectors and how many more than a week ago.
pub fn bad_sectors_line(now: u64, grown: Option<i64>) -> String {
    match grown {
        Some(more) if more > 0 => format!("{now} (+{more})"),
        _ => now.to_string(),
    }
}

/// "45% busy".
pub fn percent_busy(percent: f32) -> String {
    format!("{percent:.0}% busy")
}

/// "Memory 210 MB" in a container's tile.
pub fn container_memory(used: u64, limit: Option<u64>) -> String {
    let used = size(i64::try_from(used).unwrap_or(i64::MAX));
    match limit {
        Some(limit) => format!(
            "{used} / {}",
            size(i64::try_from(limit).unwrap_or(i64::MAX))
        ),
        None => format!("{used} ({NO_LIMIT})"),
    }
}

/// "3 hours ago" for a time that has passed ("a minute" under 90 seconds).
pub fn ago_words(seconds: i64) -> String {
    format!("{} ago", ago(seconds))
}

/// "failed 3 times".
pub fn checks_failed(count: u32) -> String {
    if count == 1 {
        "failed once".to_string()
    } else {
        format!("failed {count} times")
    }
}

pub const GRAPH_DISK_FULLEST: &str = "Fullest disk";

/// "CPU use: Lowest 3%, Average 12%, Highest 80%. Memory use: Highest 44%".
pub fn usage_summary(lowest: f64, average: f64, highest: f64, memory: f64) -> String {
    format!(
        "{GRAPH_CPU}: {LOW} {lowest:.0}%, {AVERAGE} {average:.0}%, {HIGH} {highest:.0}%. {GRAPH_MEMORY}: {HIGH} {memory:.0}%"
    )
}

/// Between two names in a list.
pub const LIST_JOIN: &str = ", ";
/// The name the host gives itself, when it is not the one it is shown by.
pub fn host_name_line(name: &str) -> String {
    format!("Host name: {name}")
}

/// The Ghostship it runs.
pub fn ghostship_line(version: &str) -> String {
    format!("Ghostship {version}")
}

/// A name, then what is said of it: "Heading: thing".
pub const NAME_JOIN: &str = ": ";
/// A comma inside a web address.
pub const URL_COMMA: &str = "%2C";

/// What a core's bar says when hovered: "3 45%".
pub fn core_title(core: usize, share: f32) -> String {
    format!("{core} {}%", share.round())
}

/// The bar's class, with its height as a ready-made class (inline style is blocked by the page policy).
pub fn bar_height(share: f32) -> String {
    format!("core-bar fill-h-{:.0}", share.clamp(0.0, 100.0))
}

/// "34 ms".
pub fn millis(ms: u32) -> String {
    format!("{ms} ms")
}

/// A drive's size the way it is sold: "8 TB", "500 GB" (decimal units).
pub fn capacity(bytes: u64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let value = bytes as f64;
    let trimmed = |number: f64| {
        let text = format!("{number:.1}");
        text.strip_suffix(".0").map_or(text.clone(), str::to_string)
    };
    if value >= 1e12 {
        format!("{} TB", trimmed(value / 1e12))
    } else {
        format!("{} GB", trimmed(value / 1e9))
    }
}

pub const LIVE_PAUSE: &str = "Pause updates";
pub const LIVE_RESUME: &str = "Resume updates";
pub const LIVE_FAILED: &str = "Not updating";
pub const LIVE_IDLE: &str = "Paused: nothing was touched for 10 minutes.";

// ---- All hosts: the Containers and Usage tabs (#519, task 7) ----
pub const ALL_TABS_NAV: &str = "Hosts pages";
pub const ALL_TAB_MACHINES: &str = "Hosts";
/// The everyday page's name (UI overhaul M1). Settings says "Hosts" too
/// ([`TITLE`]), where pairing happens.
pub const SERVERS_TITLE: &str = "Hosts";
/// The side panel beside the servers (M2): the view and live updates.
pub const SERVERS_SIDE: &str = "View and updates";
/// The Usage tab's link to the page of graphs, now that the switch of the
/// same name is gone from the top of the page (M4).
pub const USAGE_GRAPHS_PAGE: &str = "Usage graphs page";
pub const ALL_TAB_DISKS: &str = "Disks and pools";
pub const ALL_TAB_SERVICES: &str = "Services";

pub const ALL_TAB_CONTAINERS: &str = "Containers";
pub const ALL_TAB_USAGE: &str = "Usage";
pub const SEARCH_LABEL: &str = "Search";
pub const SEARCH_BUTTON: &str = "Search";
pub const NO_MATCH: &str = "No container matches.";
pub const BUSIEST_HEADING: &str = "Busiest containers";
pub const BY_CPU: &str = "Processor";
pub const BY_MEMORY: &str = "Memory";
pub const BY_NETWORK: &str = "Network";
pub const BY_DISK: &str = "Disk speed";
pub const BY_LABEL: &str = "Ordered by";
pub const TIMES_HEADING: &str = "Busiest times";
pub const FILLING_HEADING: &str = "Filling up";
pub const FILLING_NONE: &str = "No change";
pub const FILLING_WAIT: &str = "Not enough days of readings yet.";
pub const NO_HISTORY_YET: &str = "No container history yet. Come back in a few minutes.";
pub const TIMES_WAIT: &str = "Come back after a day of readings.";
pub const ALL_MACHINES: &str = "All hosts";
pub const MACHINE_PICK: &str = "Host";
pub const SHOW_BUTTON: &str = "Show";
pub const GRAPHS_LINK: &str = "Graphs for one host";

/// "7 PM", "12 AM".
pub fn clock_hour(hour: u32) -> String {
    let hour = hour % 24;
    let (twelve, suffix) = match hour {
        0 => (12, "AM"),
        1..=11 => (hour, "AM"),
        12 => (12, "PM"),
        _ => (hour - 12, "PM"),
    };
    format!("{twelve} {suffix}")
}

/// "Busiest around 7 PM to 10 PM".
pub fn busy_window(start: u32) -> String {
    format!(
        "Busiest around {} to {}",
        clock_hour(start),
        clock_hour(start + 3)
    )
}

/// "full in about 5 weeks", "full in about 9 days".
pub fn full_in(days: i64) -> String {
    match days {
        0 => "full now".to_string(),
        1 => "full in about 1 day".to_string(),
        2..=13 => format!("full in about {days} days"),
        _ => format!("full in about {} weeks", (days + 3) / 7),
    }
}

/// "41%" for a processor share, "1.2 GB" for memory, "3.4 MB/s" for network.
pub fn top_value(by: &str, average: f64) -> String {
    match by {
        "memory" => size(average as i64),
        "network" | "disk" => speed(average.max(0.0) as u64),
        _ => format!("{average:.0}%"),
    }
}

/// A bar's width as a style.
pub fn bar_width(percent: f64) -> String {
    format!("busiest-fill fill-w-{:.0}", percent.clamp(0.0, 100.0))
}

/// The heading over graphs for a stretch the viewer picked.
pub fn custom_heading(from: &str, to: &str) -> String {
    format!("{from} to {to}")
}

pub const WINDOW_LEGEND: &str = "Pick a stretch";
pub const WINDOW_FROM: &str = "From";
pub const WINDOW_TO: &str = "To";
pub const WINDOW_SHOW: &str = "Show this stretch";
pub const WINDOW_HINT: &str =
    "Up to a week back, at least five minutes. Dragging across any graph picks the stretch too.";
pub const WINDOW_RESET: &str = "Back to a ready-made range";
pub const WINDOW_DRAG_NOTE: &str = "Drag across a graph to zoom in on that stretch.";

pub const PARAM_ID: &str = "id";
pub const PARAM_TAB: &str = "tab";
pub const TAB_USAGE_KEY: &str = "usage";

/// A moment as a date box writes it, in `zone`.
pub fn box_stamp(seconds: i64, zone: &jiff::tz::TimeZone) -> String {
    jiff::Timestamp::from_second(seconds)
        .map(|moment| {
            moment
                .to_zoned_datetime(zone.clone())
                .strftime("%Y-%m-%dT%H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

/// A moment as a date and time to read, in `zone`.
pub fn stamp(seconds: i64, zone: &jiff::tz::TimeZone) -> String {
    jiff::Timestamp::from_second(seconds)
        .map(|moment| {
            moment
                .to_zoned_datetime(zone.clone())
                .strftime("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

pub const CT_NAME: &str = "Container";
pub const CT_MACHINE: &str = "Host";
pub const CT_STACK: &str = "Stack";
pub const CT_SHOW: &str = "Show";
pub const CT_STATE: &str = "State";
pub const CT_IMAGE: &str = "Image";
pub const CT_IMAGE_UPDATE: &str = "Image update available";
pub const CT_CPU: &str = "Processor";
// C6 Task 10: Dozzle's table columns and row details.
pub const CT_MEMORY: &str = "Memory";
pub const CT_NETWORK: &str = "Network";
pub const CT_DISK: &str = "Disk";
pub const CT_DISK_SPEED: &str = "Disk speed";
pub const CT_CREATED: &str = "Created";
pub const CT_DETAILS: &str = "Details";
pub const CT_LINK_LOGS: &str = "Logs";
pub const CT_LINK_STATS: &str = "Stats";
pub const CT_LINK_DETAILS: &str = "Settings and details";
/// "↓ 2 MB/s ↑ 40 KB/s"
pub fn ct_network(down: &str, up: &str) -> String {
    format!("↓ {down} ↑ {up}")
}
/// A container's disk speed in its table cell.
pub fn ct_disk_speed(read: &str, written: &str) -> String {
    format!("{read} read, {written} written")
}
pub const CT_PORTS: &str = "Ports";
pub const CT_STATUS: &str = "Status";
/// A published port in few words: Docker's `0.0.0.0:8585->8585/tcp` is
/// shown as `:8585` when both numbers match, `:8080->80` when they don't;
/// a port on one address only keeps that address.
pub fn port_short(port: &str) -> String {
    let port = port.strip_suffix("/tcp").unwrap_or(port);
    let port = port
        .strip_prefix("0.0.0.0")
        .or_else(|| port.strip_prefix("[::]"))
        .or_else(|| port.strip_prefix("::"))
        .unwrap_or(port);
    match port.rsplit_once(':').and_then(|(front, rest)| {
        rest.split_once("->")
            .map(|(outside, inside)| (front, outside, inside))
    }) {
        Some((front, outside, inside)) if outside == inside => format!("{front}:{outside}"),
        _ => port.to_string(),
    }
}

/// Every published port, as Docker said them, for a cell's title.
pub fn ports_list(ports: &[String]) -> String {
    ports.join(", ")
}

/// Each published port in few words, once: the IPv4 and IPv6 entries of one
/// port read the same.
pub fn ports_short(ports: &[String]) -> Vec<String> {
    let mut short: Vec<String> = Vec::new();
    for port in ports {
        let one = port_short(port);
        if !short.contains(&one) {
            short.push(one);
        }
    }
    short
}

/// The grid rows a rack plate covers: units counted from the bottom, the
/// grid's rows from the top, so the top unit is row 1.
pub fn rack_rows(units: i64, start_u: i64, height_u: i64) -> String {
    let top = units - (start_u + height_u - 1) + 1;
    // Classes, not a style attribute: the pages' content policy allows no
    // inline style. The stylesheet has a class for each of 1 to 60.
    format!("rack-at-{top} rack-span-{height_u}")
}

/// The classes of an empty unit's row.
pub fn rack_empty_class(units: i64, unit: i64) -> String {
    format!("rack-empty {}", rack_rows(units, unit, 1))
}

/// The classes of a plate over `height_u` units from `start_u`.
pub fn rack_plate_class(units: i64, start_u: i64, height_u: i64) -> String {
    format!("rack-plate {}", rack_rows(units, start_u, height_u))
}

/// "3 of 12 containers shown".
pub fn ct_count(shown: usize, all: usize) -> String {
    format!("{shown} of {all} containers shown")
}

/// The classes of a container's state pill.
pub fn state_pill_class(look: &str) -> String {
    format!("state-pill state-{look}")
}
pub const CT_LAYOUT: &str = "How containers are shown";
pub const CT_QUICK: &str = "Quick actions";
pub const CT_IP: &str = "IP address";

/// How old a container is, in a table cell: "46 min", "3 h", "12 d".
pub fn ct_age(seconds: i64) -> String {
    match seconds.max(0) {
        s if s < 3600 => format!("{} min", s / 60),
        s if s < 86_400 => format!("{} h", s / 3600),
        s => format!("{} d", s / 86_400),
    }
}
pub const CT_OVERVIEW: &str = "Overview";
pub const CT_FACT_SYSTEM: &str = "System";
pub const CT_FACT_PROCESSOR: &str = "Processor";
pub const CT_FACT_AGENT: &str = "Ghostship";

pub fn ct_engine(engine: ghostship_proto::stacks::Engine) -> Option<&'static str> {
    match engine {
        ghostship_proto::stacks::Engine::Docker => Some("Docker"),
        ghostship_proto::stacks::Engine::Podman => Some("Podman"),
        ghostship_proto::stacks::Engine::Unknown => None,
    }
}

pub fn ct_threads(threads: u32) -> String {
    format!("{threads} threads")
}

pub fn ct_running(running: usize, stopped: usize) -> String {
    format!("{running} running, {stopped} stopped")
}

pub fn ct_health(healthy: usize, unhealthy: usize) -> String {
    format!("{healthy} healthy, {unhealthy} unhealthy")
}
pub const CT_OPEN_PORT: &str = "Open in the browser";

/// The state filter's button.
pub fn ct_state_filter(chosen: &str) -> String {
    ["State: ", chosen].concat()
}

/// An image's name without the registry's address ("ghcr.io/a/b" is "a/b").
pub fn image_short(image: &str) -> &str {
    match image.split_once('/') {
        Some((first, rest)) if first.contains('.') || first.contains(':') => rest,
        _ => image,
    }
}

/// "+2": how many more than those shown.
pub fn more_count(more: usize) -> String {
    format!("+{more}")
}
pub const CT_DIR_DOWN_KEY: &str = "down";

/// A container's state with its health after it, when it has one.
pub fn state_with_health(state: &str, health: Option<&str>) -> String {
    match health {
        Some(health) if health != "none" => format!("{state} ({health})"),
        _ => state.to_string(),
    }
}

/// What a container's state pill says: its state, the exit code when it
/// stopped with one ("Exited (137) 2 hours ago" gives `exited (137)`), and
/// its health.
pub fn state_pill_words(state: &str, status: &str, health: Option<&str>) -> String {
    let code = status
        .strip_prefix("Exited (")
        .and_then(|rest| rest.split_once(')'))
        .and_then(|(code, _)| code.parse::<i32>().ok());
    match (state, code) {
        ("exited", Some(code)) => format!("exited ({code})"),
        _ => state_with_health(state, health),
    }
}

/// How a container's state pill looks: `up` (running and not unhealthy),
/// `down` (unhealthy, dead, or stopped with a failing code: not 0, 137 or
/// 143) or `quiet` (stopped on purpose, created, paused). The word is always shown too.
pub fn state_pill_look(
    state: &str,
    status: &str,
    health: Option<&str>,
    oom_killed: bool,
) -> &'static str {
    if health == Some("unhealthy") || state == "dead" {
        return "down";
    }
    let failing_exit = ghostship_proto::conditions::failed_exit(status, oom_killed).is_some();
    match state {
        "running" if !failing_exit => "up",
        "exited" if failing_exit => "down",
        _ => "quiet",
    }
}

/// A container's processor share.
pub fn cpu_share(value: f32) -> String {
    format!("{value:.1}%")
}

// ---------------------------------------------------- one container's page (C1)

/// "jellyfin on media-box".
pub fn container_heading(container: &str, machine: &str) -> String {
    format!("{container} on {machine}")
}
pub const CONTAINER_TABS_NAV: &str = "This container";
pub const CONTAINER_TAB_DETAILS: &str = "Overview";
pub const CONTAINER_TAB_STATS: &str = "Stats";
pub const CONTAINER_TAB_LOGS: &str = "Logs";
pub const CONTAINER_TAB_INSPECT: &str = "Inspect";
// C5 Task 10: making volumes and networks.
pub const STORAGE_CREATE_OFF: &str = "To make volumes and networks here, the host allows \"storage_create\" (and its Ghostship is up to date).";
pub const VOLUME_ADD: &str = "Add volume";
pub const VOLUME_MAKE: &str = "Make the volume";
pub const VOLUME_OPTIONS: &str = "Options";
pub const VOLUME_OPTIONS_HINT: &str = "Empty for a plain volume. One key=value per line: type (none, tmpfs, nfs, nfs4), o and device. A folder of the host (type=none, o=bind) must be inside its bind roots.";
pub const VOLUME_BAD_OPTIONS: &str = "Write each option as key=value.";
pub const NETWORK_ADD: &str = "Add network";
pub const NETWORK_MAKE: &str = "Make the network";
pub const STORAGE_NAME: &str = "Name";
pub const NETWORK_DRIVER: &str = "Kind";
pub const NETWORK_DRIVER_HINT: &str = "bridge keeps containers on their own network; macvlan and ipvlan put them on the host's own network, on the interface below (not in rootless Podman).";
pub const NETWORK_PARENT: &str = "Interface (macvlan and ipvlan)";
pub const NETWORK_SUBNET: &str = "Subnet";
pub const NETWORK_SUBNET_HINT: &str = "Like 10.1.0.0/24; empty for the engine to pick one.";
pub const NETWORK_GATEWAY: &str = "Gateway";
pub const NETWORK_RANGE: &str = "Addresses given out";
pub const NETWORK_INTERNAL: &str = "Internal (no way out to other networks)";
pub const NETWORK_BAD: &str = "Pick bridge, macvlan or ipvlan.";

pub fn volume_made_log(name: &str) -> String {
    format!("make the volume {name}")
}

pub fn network_made_log(name: &str, driver: &str) -> String {
    format!("make the {driver} network {name}")
}

// C5 Task 15: the containers list's extras.
pub const QUICK_DETAILS: &str = "Details";
pub const QUICK_STATS: &str = "Stats";
pub const QUICK_LOGS: &str = "Logs";
pub const QUICK_CONSOLE: &str = "Console";
pub const VIEW_PER_PAGE: &str = "Per page";
pub const VIEW_FACTS: &str = "On each card";
pub const VIEW_APPLY: &str = "Apply";
pub const FACT_STATUS: &str = "Status";
pub const FACT_USE: &str = "CPU and memory";
pub const FACT_IMAGE: &str = "Image";
pub const FACT_PORTS: &str = "Ports";
pub const PAGES: &str = "Pages";
pub const PAGE_PREVIOUS: &str = "Previous";
pub const PAGE_NEXT: &str = "Next";
pub const LIVE_EVERY: &str = "Refresh";
/// The live controls' refresh choices, in order: off, 10 s, 30 s, 1 min.
pub const LIVE_EVERY_CHOICES: &str = "Off|Every 10 seconds|Every 30 seconds|Every minute";

pub fn quick_label(link: &str, container: &str) -> String {
    format!("{link} for {container}")
}

pub fn page_of(page: usize, pages: usize) -> String {
    format!("Page {page} of {pages}")
}

// C5 Task 9: images.
pub const IMAGES_OFF: &str = "To download, name, save or move images here, the host allows \"images\" (and its Ghostship is up to date).";
pub const IMAGES_NO_MACHINE: &str = "That host isn't here any more.";
pub const IMAGE_PULL_LABEL: &str = "Download an image";
pub const IMAGE_PULL_HINT: &str = "Like nginx:1.27 or ghcr.io/owner/app:tag. The host uses its own registry logins; the outcome shows in the activity log.";
pub const IMAGE_PULL: &str = "Download";
pub const IMAGE_SEARCH_LABEL: &str = "Search Docker Hub";
pub const IMAGE_SEARCH: &str = "Search";
pub const IMAGE_SEARCH_NONE: &str = "Nothing found.";
pub const IMAGE_UPLOAD_ABOUT: &str = "Or put an image saved as a .tar on the host.";
pub const IMAGE_UPLOAD: &str = "Upload a .tar";
pub const IMAGE_TOOLS: &str = "More";
pub const IMAGE_TAG_LABEL: &str = "Another name";
pub const IMAGE_TAG: &str = "Add the name";
pub const IMAGE_EXPORT: &str = "Download as .tar";
pub const IMAGE_EXPORT_BROKE: &str = "the download stopped part way";
pub const IMAGE_SAVE: &str = "Save as image";
pub const IMAGE_SAVE_LABEL: &str = "Image name";
pub const IMAGE_SAVE_HINT: &str = "Like mine/app:snapshot. The container pauses while it is saved.";
pub const IMAGE_SAVE_NOTE: &str = "Note (optional)";
pub const IMAGE_BACK: &str = "Back to the images";
pub const IMAGE_COL_NAME: &str = "Name";
pub const IMAGE_COL_ABOUT: &str = "About";
pub const IMAGE_COL_STARS: &str = "Stars";
pub const IMAGE_OFFICIAL: &str = "Official";
pub const IMAGE_NO_RANDOM: &str = "Bottleship couldn't make a safe name for it: try again.";
pub const IMAGE_UPLOAD_HINT: &str = "A .tar made by docker save or podman save, up to 8 GiB. It goes to the host in pieces as it uploads, so a large image takes a few minutes: keep this page open.";
pub const IMAGE_UPLOAD_FILE: &str = "The .tar file";
pub const IMAGE_UPLOAD_SEND: &str = "Upload";
pub const IMAGE_UPLOAD_NO_SIZE: &str =
    "The browser didn't say how big the file is: try another browser.";
pub const IMAGE_UPLOAD_TOO_BIG: &str = "That file is empty or bigger than 8 GiB.";
pub const IMAGE_UPLOAD_NO_FILE: &str = "Choose a .tar file to upload.";
pub const IMAGE_UPLOAD_BROKE: &str = "the upload stopped part way";
pub const IMAGE_CONFIRM_AGAIN: &str =
    "It has been more than 10 minutes since you confirmed it's you: press Upload a .tar again.";

pub fn image_tools_label(image: &str) -> String {
    format!("More for {image}")
}

pub fn image_pull_label(image: &str) -> String {
    format!("Download {image}")
}

pub fn image_search_heading(term: &str, machine: &str) -> String {
    format!("Images like \u{201c}{term}\u{201d}, for {machine}")
}

pub fn image_upload_heading(machine: &str) -> String {
    format!("Upload an image to {machine}")
}

pub fn image_pull_log(image: &str) -> String {
    format!("download the image {image}")
}

pub fn image_tag_log(source: &str, target: &str) -> String {
    format!("name the image {source} also {target}")
}

pub fn image_save_log(container: &str, image: &str) -> String {
    format!("save {container} as the image {image}")
}

pub fn image_export_log(image: &str) -> String {
    format!("download the image {image} as a file")
}

pub fn image_upload_log() -> String {
    "upload an image file".to_string()
}

// C5 Task 11: the engine's events.
pub const EVENTS_PART: &str = "Events";
pub const EVENTS_OFF: &str = "To see the engine's events, the host has to allow \"events\", and its Ghostship has to be up to date.";
pub const EVENTS_CAPTION: &str = "The engine's events, newest last";
pub const EVENTS_TIME: &str = "Time (UTC)";
pub const EVENTS_KIND: &str = "Kind";
pub const EVENTS_ACTION: &str = "What happened";
pub const EVENTS_NAME: &str = "Name";
pub const EVENTS_IMAGE: &str = "Image";
pub const EVENTS_ALL: &str = "All kinds";
pub const EVENTS_SEARCH: &str = "Action or name";
pub const EVENTS_CONTAINER: &str = "Container";
pub const EVENTS_IMAGE_KIND: &str = "Image";
pub const EVENTS_VOLUME: &str = "Volume";
pub const EVENTS_NETWORK: &str = "Network";
pub const EVENTS_OTHER: &str = "Other";
pub const EVENTS_NONE: &str = "Nothing happened in the last hour.";
pub const EVENTS_CUT: &str = "Only the newest are shown.";
pub const EVENTS_STOPPED: &str = "New events stopped coming: refresh the page to try again.";

// C5 Task 12: the machine's engine.
pub const ENGINE_PART: &str = "Engine";
pub const ENGINE_ABOUT: &str = "The engine";
pub const ENGINE_RUNS: &str = "How it runs";
pub const ENGINE_COUNTS: &str = "Containers and images";
pub const ENGINE_DISK: &str = "Disk use";
pub const ENGINE_NAME: &str = "Engine";
pub const ENGINE_VERSION: &str = "Version";
pub const ENGINE_API: &str = "API version";
pub const ENGINE_OS: &str = "System";
pub const ENGINE_KERNEL: &str = "Kernel";
pub const ENGINE_ARCH: &str = "Architecture";
pub const ENGINE_MODE: &str = "Runs as";
pub const ENGINE_ROOTLESS: &str = "Rootless (an ordinary user)";
pub const ENGINE_ROOTFUL: &str = "Root";
pub const ENGINE_STORAGE_DRIVER: &str = "Storage driver";
pub const ENGINE_LOGGING_DRIVER: &str = "Logging driver";
pub const ENGINE_CGROUPS: &str = "Control groups";
pub const ENGINE_ROOT_DIR: &str = "Data folder";
pub const ENGINE_CPUS: &str = "Processors";
pub const ENGINE_MEMORY: &str = "Memory";
pub const ENGINE_SECURITY: &str = "Security options";
pub const ENGINE_CONTAINERS: &str = "Containers";
pub const ENGINE_IMAGES: &str = "Images";
pub const ENGINE_UPDATE: &str =
    "This host's Ghostship is too old to describe its engine: update it.";

pub fn engine_container_counts(running: u32, paused: u32, stopped: u32, all: u32) -> String {
    format!("{all}: {running} running, {paused} paused, {stopped} stopped")
}

pub fn engine_cgroups(version: &str, driver: &str) -> String {
    match (version.is_empty(), driver.is_empty()) {
        (true, true) => String::new(),
        (false, true) => format!("version {version}"),
        (true, false) => driver.to_string(),
        (false, false) => format!("version {version}, {driver}"),
    }
}

// C5 Task 8: a container's console.
pub const CONSOLE: &str = "Console";
pub const CONSOLE_INTRO: &str = "A terminal in the container, in this page. What you type and see is never kept or logged; opening and closing it are.";
pub const CONSOLE_KIND: &str = "Connect by";
pub const CONSOLE_EXEC: &str = "Starting a command in it";
pub const CONSOLE_ATTACH: &str = "Attaching to its own process";
pub const CONSOLE_ATTACH_SAYS: &str = "Attaching shows the container's main process. Ctrl+C there can stop the container; Ctrl+P then Ctrl+Q leaves it running.";
pub const CONSOLE_COMMAND: &str = "Command";
pub const CONSOLE_OTHER: &str = "Other command";
pub const CONSOLE_OTHER_HINT: &str = "Used when filled in, in place of the shell above.";
pub const CONSOLE_USER: &str = "As user";
pub const CONSOLE_USER_HINT: &str =
    "Empty for the container's own user; a name or number, like root or 1000:1000.";
pub const CONSOLE_OPEN: &str = "Open the console";
pub const CONSOLE_NEEDS_SCRIPT: &str = "The console needs JavaScript in this browser.";
pub const CONSOLE_CONNECTING: &str = "Connecting";
pub const CONSOLE_CLOSE: &str = "Close";
pub const CONSOLE_ENDED: &str = "The console closed";
pub const CONSOLE_AGAIN: &str = "Open another";
pub const CONSOLE_OFF: &str =
    "This host doesn't allow consoles. Someone on the host can add \"console\" to GHOSTSHIP_ALLOW.";
pub const CONSOLE_OWNER_ONLY: &str = "Only the Admin can open a console on a host the Admin added.";
pub const CONSOLE_PROTECTED: &str = "This container is protected: it has no console here.";
pub const CONSOLE_NOT_RUNNING: &str = "Start the container to open a console.";
pub const CONSOLE_ALREADY: &str =
    "You already have a console open on this container, in another tab or window.";
pub const CONSOLE_GONE: &str = "That console form was used already or is too old. Open it again.";
pub const CONSOLE_BAD: &str = "Pick a command, and write the user as a name or number.";
pub const CONSOLE_IDLE: &str = "closed after 15 minutes without typing";
pub const CONSOLE_SIGNED_OUT: &str = "closed because your sign-in ended";
pub const CONSOLE_TIME_UP: &str = "closed after an hour: open it again to carry on";
pub const CONSOLE_CLOSED: &str = "closed";

/// The activity log's words: never what was typed.
pub fn console_log(container: &str, attach: bool, opened: bool) -> String {
    match (attach, opened) {
        (false, true) => format!("open a console in {container}"),
        (true, true) => format!("attach a console to {container}"),
        (_, false) => format!("close the console in {container}"),
    }
}

// C5 Task 4: add, duplicate, edit and recreate a container.
pub const FORM_ADD: &str = "Add container";
pub const FORM_DUPLICATE: &str = "Duplicate";
pub const FORM_EDIT: &str = "Edit";
pub const FORM_RECREATE: &str = "Recreate";
pub const FORM_RECREATE_PULL: &str = "Download its image again first";
pub const FORM_ENGINE_SILENT: &str = "This host didn't say which engine it runs, so the form can't be shown yet. Try again in a moment.";
pub const FORM_OFF: &str = "This host doesn't let Bottleship make containers: allow \"create\" on it, or \"stack_write\" and \"stack_powers\" on a Podman host.";
pub const FORM_QUADLET_SAYS: &str = "On this host it becomes a .container file in Stacks: you see the file and what it may do before anything is written, and systemd starts it again after a restart.";
pub const FORM_PORT_ADDRESS_OLD: &str = "Update Ghostship on this host first: a port here names an address, which its Ghostship can't keep yet. Take the address out only if the port should be open on every address.";
pub const FORM_STOPPED_OLD: &str = "Update Ghostship on this host first: it can't yet read the ports of a stopped container, and saving would leave them out.";
pub const FORM_EDIT_OFF: &str = "Edit is off on this host for now: its Ghostship keeps only what the form shows, so saving would drop the container's other settings. To change this container, edit its compose file or make it again from its original command. A later Ghostship will turn Edit back on.";
pub const FORM_COPY_OFF: &str = "Duplicate is off for now: the copy would be made from what the form shows, without the container's other settings. Make the new one with Add container, or where the first was made on the host.";
pub const FORM_EDIT_SAYS: &str = "Saving makes it again with these settings in its place. If the new one doesn't start, the old one is put back.";
pub const FORM_KEPT_SAYS: &str = "A variable written as its name alone keeps the value it has now: it is hidden here and copied on the host.";
pub const FORM_TO_STACKS: &str = "Review the file";
pub const FORM_MAKE: &str = "Make it";
pub const FORM_WHAT: &str = "Image and command";
pub const FORM_NAME: &str = "Name";
pub const FORM_IMAGE: &str = "Image";
pub const FORM_IMAGE_HINT: &str = "From a registry, with its tag: docker.io/library/nginx:1.27";
pub const FORM_PULL: &str = "Download the image again first";
pub const FORM_COMMAND: &str = "Command";
pub const FORM_COMMAND_HINT: &str = "Empty for the image's own. Quote words with spaces.";
pub const FORM_ENTRYPOINT: &str = "Entrypoint";
pub const FORM_CONNECT: &str = "Network";
pub const FORM_NETWORKS: &str = "Networks";
pub const FORM_NETWORKS_HINT: &str =
    "Names, with commas. host is the host's own network, which gives it more power.";
pub const FORM_HOSTNAME: &str = "Host name";
pub const FORM_POD: &str = "Pod";
pub const FORM_POD_HINT: &str = "A pod to join (through Stacks only).";
pub const FORM_DATA: &str = "Data and settings";
pub const FORM_BINDS: &str = "Volumes and folders";
pub const FORM_BINDS_HINT: &str = "One per line, source:path inside, :ro for read only. A name is a volume; /a/path is a folder of the host, allowed only inside its bind roots.";
pub const FORM_ENV: &str = "Environment";
pub const FORM_ENV_HINT: &str = "One NAME=value per line.";
pub const FORM_LABELS: &str = "Labels";
pub const FORM_LABELS_HINT: &str = "One key=value per line.";
pub const FORM_RUN: &str = "Running";
pub const FORM_PODMAN_RESTART: &str = "On Podman, a container made this way starts again after a restart of the host only when the podman-restart service is on. A .container file in Stacks always does.";
pub const FORM_MEMORY: &str = "Memory limit";
pub const FORM_MEMORY_HINT: &str = "Like 512m or 2g; empty for none.";
pub const FORM_CPUS: &str = "CPU limit";
pub const FORM_CPUS_HINT: &str = "Like 1.5; empty for none.";
pub const FORM_START: &str = "Start it once made";
pub const FORM_POWER: &str = "Power over the host";
pub const FORM_POWER_SAYS: &str = "Each of these gives the container power over the whole host. They need \"stack_powers\" on it, and you see them again before anything is made.";
pub const FORM_DEVICES: &str = "Devices";
pub const FORM_DEVICES_HINT: &str = "Like /dev/dri, with commas.";
pub const FORM_CAPS: &str = "Extra capabilities";
pub const FORM_PRIVILEGED: &str = "Privileged (everything the host can do)";
pub const FORM_POWER_TITLE: &str = "This container gets power over the host";
pub const FORM_POWER_LIST: &str = "It asks for:";
pub const FORM_POWER_ROOT: &str = "With these, whoever controls the container controls the host. Go ahead only if that's what you mean.";
pub const FORM_POWER_GO: &str = "Make it with these powers";
pub const FORM_POWER_OFF: &str = "This host doesn't allow \"stack_powers\", so it would refuse. Someone on the host can allow it.";
pub const FORM_BACK: &str = "Back to the form";
pub const FORM_BAD_COMMAND: &str = "A quote in the command isn't closed.";
pub const FORM_BAD_BINDS: &str = "Write each volume or folder as source:/path or source:/path:ro.";
pub const FORM_BAD_ENV: &str = "Write each variable as NAME=value, a name starting with a letter.";
pub const FORM_BAD_LABELS: &str = "Write each label as key=value.";
pub const FORM_BAD_MEMORY: &str = "Write the memory limit like 512m or 2g.";
pub const FORM_BAD_CPUS: &str = "Write the CPU limit like 1.5.";

/// The name Duplicate suggests.
pub fn copy_name(name: &str) -> String {
    format!("{name}-copy")
}

/// The activity log's words.
pub fn create_log(edit: bool, name: &str) -> String {
    if edit {
        format!("make {name} again with new settings")
    } else {
        format!("make the container {name}")
    }
}

/// The activity log's words.
pub fn recreate_log(name: &str, pull: bool) -> String {
    if pull {
        format!("download {name}'s image again and make it again")
    } else {
        format!("make {name} again")
    }
}

// C5 Task 7: showing a hidden value.
pub const REVEAL_BUTTON: &str = "Show";
pub const REVEALED_SAYS: &str = "Shown once: this page isn't kept, and Activity names the variable, never its value. Going back or reloading doesn't show it again.";
pub const REVEALED_BACK: &str = "Back to Details";

/// "Show API_TOKEN" (the button's name for screen readers).
pub fn reveal_label(name: &str) -> String {
    format!("Show {name}")
}

/// "API_TOKEN of sonarr".
pub fn revealed_heading(name: &str, container: &str) -> String {
    format!("{name} of {container}")
}

/// The activity log's words: the name, never the value.
pub fn reveal_log(name: &str, container: &str, shown: bool) -> String {
    if shown {
        format!("showed the hidden value {name} of {container}")
    } else {
        format!("asked to show the hidden value {name} of {container} (not shown)")
    }
}

// C5 Task 6: processes.
pub const PROCESSES_HEADING: &str = "Processes";
pub const PROCESSES_NOT_RUNNING: &str = "It isn't running, so it has no processes.";
pub const PROCESSES_SEARCH: &str = "Search processes";
pub const PROCESSES_SEARCH_BUTTON: &str = "Search";
pub const PROCESSES_NONE_FOUND: &str = "No process matches.";
pub const PROCESSES_CUT: &str = "Only the first part of the list fits: long command lines end early and some processes are left out.";

/// "12 of 40 processes".
pub fn processes_caption(shown: usize, all: usize) -> String {
    format!("{shown} of {all} processes")
}
// C5 Task 5: the engine's own answer.
pub const RAW_INTRO: &str = "The engine's own answer for this container, with secrets hidden by the same rules as Details, at every depth.";
pub const RAW_UPDATE: &str = "Update Ghostship on this host to see the engine's own answer.";
pub const RAW_CUT: &str =
    "It was too long to send whole: long values end in … and long lists show their first 32.";
pub const RAW_VIEWS_NAV: &str = "How to show it";
pub const RAW_VIEW_TREE: &str = "Tree";
pub const RAW_VIEW_TEXT: &str = "Text";
pub const RAW_EMPTY: &str = "(empty)";
pub const CONTAINER_OPEN_DOZZLE: &str = "Open in Dozzle";
pub const CONTAINER_OPEN_GRAFANA: &str = "Open in Grafana";
pub const CONTAINER_BACK: &str = "Back to this host's containers";
// The container page in two columns (the Containers section's own menu on the left).
pub const CT_BACK: &str = "Containers";
pub const CT_MENU_NAV: &str = "Containers section";
pub const CT_MENU_BUILD: &str = "Build and run";
pub const CT_MENU_TEMPLATES: &str = "Templates";
pub const CT_MENU_ENGINE: &str = "Hosts and engine";
pub const CT_MORE: &str = "\u{2026}";
pub const CT_MORE_LABEL: &str = "More actions";
pub const CT_COPY: &str = "Make a copy";
pub const CT_SETTINGS: &str = "Rename, save as an image and settings";
pub const CT_REMOVE: &str = "Remove";
pub const CT_TAB_LIVE: &str = "Live use";
pub const CT_MEMORY_LIMIT: &str = "Memory limit";
pub const CT_FIGURES: &str = "Use right now";
pub const CT_SEARCH_HINT: &str = "Search the log";
pub const CT_TIMES: &str = "Times";
pub const CT_WRAP: &str = "Wrap";
pub const CT_LIVE: &str = "live";
pub const CT_FOLLOW: &str = "Follow";
pub const CT_FOLLOWING: &str = "Following";
pub const CT_FULL: &str = "Open in full";
pub const CT_FULL_TITLE: &str =
    "All the log tools: regular expression, your own range, lines, fold repeats, copy link";
pub const CT_NEEDS_DETAILS: &str = "Details need the inspect word and a Ghostship that reads them.";
pub fn ct_percent(value: f32) -> String {
    format!("{value:.1} %")
}
pub const CONTAINER_ALERTS: &str = "Alerts";
pub const CONTAINER_ALERTS_TITLE: &str = "Alerts about this container";
pub const CONTAINER_ELSEWHERE: &str = "Elsewhere for this container";
pub const CONTAINER_NOT_FOUND: &str = "This host has no container by that name.";
pub const DETAILS_STATUS: &str = "Status";
pub const DETAILS_IMAGE: &str = "Image";
pub const DETAILS_COMMAND: &str = "Command";
pub const DETAILS_ENV: &str = "Environment";
pub const DETAILS_PORTS: &str = "Ports";
pub const DETAILS_MOUNTS: &str = "Mounts";
pub const DETAILS_NETWORKS: &str = "Networks";
pub const DETAILS_LABELS: &str = "Labels";
pub const DETAILS_LIMITS: &str = "Limits";
pub const DETAILS_HEALTH: &str = "Health check";
pub const DETAILS_HIDDEN: &str = "hidden";
pub const DETAILS_NO_LIMIT: &str = "none";
pub const DETAILS_NONE: &str = "None.";
pub const DETAILS_HIDDEN_NOTE: &str = "Values that look like passwords, tokens or keys are hidden by Ghostship and never leave the host. To hide more, give the container the label ghostship.hide-env=NAME,NAME.";
pub const DETAILS_CUT: &str =
    "This container has more settings than fit on one page; the rest were left out.";
pub const DETAILS_OFF: &str = "This host doesn't allow container details. Tick “See settings (secrets hidden)” under What this host allows.";
pub const DETAILS_UPDATE: &str = "Update Ghostship on this host to use container details.";
pub const STATS_UPDATE: &str = "Update Ghostship on this host to use live container stats.";
pub const DETAILS_ID: &str = "ID";
pub const DETAILS_STATE: &str = "State";
pub const DETAILS_CREATED: &str = "Made";
pub const DETAILS_STARTED: &str = "Started";
pub const DETAILS_EXIT: &str = "Last exit code";
pub const DETAILS_RESTART: &str = "Restart policy";
pub const DETAILS_RESTARTS: &str = "Restarts";
pub const DETAILS_IMAGE_ID: &str = "Image ID";
pub const DETAILS_DIGEST: &str = "Digest";
pub const DETAILS_ENTRYPOINT: &str = "Entrypoint";
pub const DETAILS_WORKDIR: &str = "Working folder";
pub const DETAILS_USER: &str = "User";
pub const DETAILS_NETWORK_MODE: &str = "Network mode";
pub const DETAILS_POD: &str = "Pod";
pub const DETAILS_QUADLET: &str = "Quadlet unit";
pub const DETAILS_AUTO_UPDATE: &str = "Podman auto-update";
pub const DETAILS_PRIVILEGED: &str = "Privileged";
pub const DETAILS_CAPS: &str = "Added capabilities";
pub const DETAILS_READ_ONLY: &str = "Read-only root";
pub const DETAILS_MEMORY: &str = "Memory";
pub const DETAILS_CPUS: &str = "Processors";
pub const DETAILS_PIDS: &str = "Processes";
pub const DETAILS_YES: &str = "yes";
pub const DETAILS_NO: &str = "no";
pub const DETAILS_COL_NAME: &str = "Name";
pub const DETAILS_COL_VALUE: &str = "Value";
pub const DETAILS_COL_CONTAINER_PORT: &str = "In the container";
pub const DETAILS_COL_HOST: &str = "On the host";
pub const DETAILS_COL_SOURCE: &str = "Source";
pub const DETAILS_COL_TARGET: &str = "In the container";
pub const DETAILS_COL_MODE: &str = "Mode";
pub const DETAILS_COL_ADDRESS: &str = "Address";
pub const DETAILS_COL_ALIASES: &str = "Also called";
pub const DETAILS_FAILING: &str = "Failed checks in a row";
pub const DETAILS_LAST_OUTPUT: &str = "Last output";
pub const DETAILS_SOCKET: &str = "container socket";
pub const DETAILS_NOT_PUBLISHED: &str = "not published";
/// "3 hidden" in the Environment heading's note.
pub fn details_hidden_count(count: u32) -> String {
    format!("{count} {DETAILS_HIDDEN}")
}
/// "1.5" processors from billionths.
pub fn details_cpus(nano: u64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let cpus = nano as f64 / 1_000_000_000.0;
    format!("{cpus:.2}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_string()
}
pub const STATS_NOW: &str = "Now";
pub const STATS_PROCESSOR: &str = "Processor";
pub const STATS_MEMORY: &str = "Memory";
pub const STATS_NETWORK: &str = "Network in and out";
pub const STATS_DISK: &str = "Disk reads and writes";
pub const STATS_PROCESSES: &str = "Processes";
pub const STATS_NOT_RUNNING: &str = "Not running, so there are no live numbers.";
pub const STATS_OVER_TIME: &str = "Over time";
/// In a cell or a line where a container's network use would be, when the
/// engine gave no count for it (a 0 would read as "no traffic").
pub const NETWORK_NOT_REPORTED: &str = "not reported";
pub const STATS_NO_NETWORK: &str = "The engine doesn't report network use for this container.";
pub const STATS_NO_HISTORY: &str = "No readings of this container in this time yet.";
/// "1.2 MB/s in, 40 KB/s out".
pub fn in_and_out(first: u64, second: u64, first_word: &str, second_word: &str) -> String {
    format!(
        "{} {first_word}, {} {second_word}",
        speed(first),
        speed(second)
    )
}
pub const STATS_IN: &str = "in";
pub const STATS_OUT: &str = "out";
pub const STATS_READ: &str = "read";
pub const STATS_WRITTEN: &str = "written";
pub const STATS_GRAPH_CPU: &str = "Processor (% of one core)";
pub const STATS_GRAPH_MEMORY: &str = "Memory used (MB)";
pub const STATS_GRAPH_NETWORK: &str = "Network, in and out together";
pub const STATS_GRAPH_DISK: &str = "Disk, read and written together";
pub const STATS_SUB_CPU: &str = "share of one processor";
pub const STATS_SUB_MEMORY: &str = "memory in use";
pub const STATS_SUB_NETWORK: &str = "received and sent together";
pub const STATS_SUB_DISK: &str = "bytes read and written together";
pub const CONTAINER_ROW_LOGS: &str = "Logs";
/// "for jellyfin", read after "Logs" by screen readers.
pub fn container_row_logs_for(container: &str) -> String {
    format!("for {container}")
}
pub const OPENED_DETAILS_LOG: &str = "opened container details";
/// "opened container details of jellyfin".
pub fn details_log(container: &str) -> String {
    format!("{OPENED_DETAILS_LOG} of {container}")
}

pub const GRAFANA_HEADING: &str = "Open in Grafana";
pub const GRAFANA_SAVED: &str = "Saved. Each container's page now has Open in Grafana.";
pub const GRAFANA_REMOVED: &str = "Removed. Containers' pages no longer link to Grafana.";
pub const GRAFANA_NO_APP: &str = "Add Grafana as an app first.";
/// "The address must start with your Grafana app's address, https://…."
pub fn grafana_wrong_start(address: &str) -> String {
    format!("The address must start with your Grafana app's address, {address}.")
}
pub const GRAFANA_WRONG_START_PLAIN: &str = "The address must start with your Grafana app's address, and use only {machine} and {container}.";

// ---------------------------------------------------- Logs tab (C1 task 7)
pub const LOGS_SEARCH: &str = "Search the logs";
pub const LOGS_FROM: &str = "From";
pub const LOGS_FROM_LIVE: &str = "Newest, live";
pub const LOGS_FROM_15M: &str = "Last 15 minutes";
pub const LOGS_FROM_1H: &str = "Last hour";
pub const LOGS_FROM_6H: &str = "Last 6 hours";
pub const LOGS_FROM_24H: &str = "Last 24 hours";
pub const LOGS_FROM_ALL: &str = "Everything kept";
// C6 Task 7: a range of one's own, stepping, the volume chart.
pub const LOGS_FROM_CUSTOM: &str = "Custom range";
pub const LOGS_RANGE_FROM: &str = "Custom from";
pub const LOGS_RANGE_TO: &str = "Custom to (empty: now)";
pub const LOGS_PREVIOUS: &str = "Previous window";
pub const LOGS_NEXT: &str = "Next window";
/// "2026-12-13 10:00 UTC to 2026-12-13 11:00 UTC", or "… to now"
pub fn logs_between(from: &str, to: Option<&str>) -> String {
    format!("{from} to {}", to.unwrap_or("now"))
}
/// "1,204 lines, 3 errors" for the chart.
pub fn logs_chart_label(lines: u64, errors: u64) -> String {
    format!("{lines} matching lines over the range, {errors} of them errors")
}
/// One bar's tip: "From 2026-12-13 10:05 UTC: 40 lines, 2 errors"
pub fn logs_bar(from: &str, lines: u32, errors: u32) -> String {
    format!("From {from}: {lines} lines, {errors} errors")
}
pub const LOGS_LINES: &str = "Lines";
pub const LOGS_WRAP: &str = "Wrap long lines";
// C6 Task 8 (Dozzle's readable lines and small tools).
pub const LOGS_STYLE: &str = "Line style";
pub const LOGS_STYLE_READABLE: &str = "Readable";
pub const LOGS_STYLE_RAW: &str = "As written";
pub const LOGS_REGEX: &str = "Regular expression";
pub const LOGS_FOLD: &str = "Fold repeated lines";
pub const LOGS_COPY_LINES: &str = "Copy lines";
pub const LOGS_COPY_LINK: &str = "Copy link";
pub const LOGS_COPIED: &str = "Copied.";
pub const LOGS_ACCESS_FROM: &str = "from";
pub const LOGS_ACCESS_SIZE: &str = "size";
// C6 Task 6: several containers' logs in one list.
pub const LOGS_MERGED_NO_FOLLOW: &str =
    "Lines of several containers are drawn once: Refresh the page (or Apply) for new ones.";
pub const LOGS_ALL: &str = "All logs";
pub const LOGS_TOGETHER: &str = "Logs together:";
/// "Logs of 3 containers on nas"
pub fn logs_merged_heading(count: usize, machine: &str) -> String {
    format!("Logs of {count} containers on {machine}")
}
/// "Showing the newest 1000 lines of them all."
pub fn logs_merged_newest(count: usize) -> String {
    format!("Showing the newest {count} lines of them all.")
}
/// "Came 12 times in a row."
pub fn logs_repeated(times: u32) -> String {
    format!("Came {times} times in a row.")
}
pub const LOGS_TIMES: &str = "Show times";
pub const LOGS_APPLY: &str = "Apply";
pub const LOGS_DOWNLOAD: &str = "Download";
pub const LOGS_CLEAR: &str = "Clear";
pub const LOGS_NO_FOLLOW: &str =
    "New lines don't appear while searching. Clear the search to follow again.";
pub const LOGS_NO_FOLLOW_RANGE: &str = "New lines don't appear while you look at a fixed time range. Choose Newest, live to follow again.";
pub const LOGS_SCAN_CUT: &str = "Only the newest 20,000 lines were searched.";
pub const LOGS_ERR: &str = "err";
pub const LOGS_SEARCH_UPDATE: &str =
    "Update Ghostship on this host to use log search and download.";
pub const LOGS_TAB_INTRO: &str = "Times are in UTC. Nothing is kept: Bottleship asks the host each time, and logs can hold secrets (common codes in web addresses are hidden, but not every secret can be recognised).";
/// "12 matching lines."
pub fn logs_found(count: usize) -> String {
    format!("{count} matching lines.")
}
/// "Showing the newest 1000 matches. …"
pub fn logs_found_cut(count: usize) -> String {
    format!("Showing the newest {count} matches. Narrow the search or the time to see older ones.")
}
/// "No lines matched "disk" in the last hour."
pub fn logs_no_match(search: &str, window: &str) -> String {
    if search.is_empty() {
        format!("No lines in {window}.")
    } else {
        format!("No lines matched \"{search}\" in {window}.")
    }
}
/// "Searched back to 13:02."
pub fn logs_searched_back(time: &str) -> String {
    format!("Searched back to {time}.")
}
/// The download's first line.
pub fn logs_file_head(search: &str, window: &str, lines: u32) -> String {
    if search.is_empty() {
        format!("# Lines from {window}, newest {lines}")
    } else {
        format!("# Lines containing \"{search}\" from {window}, newest {lines}")
    }
}
/// The download's first line without a search or a window.
pub fn logs_file_head_all(lines: u32) -> String {
    format!("# Newest {lines} lines")
}
/// "downloaded the logs of jellyfin" in the activity log.
pub fn logs_download_log(container: &str) -> String {
    format!("downloaded the logs of {container}")
}

// ---------------------------------------------------- Images, volumes, networks (C1 task 8)
pub const STORAGE_NAV: &str = "Containers, images, volumes and networks";
pub const STORAGE_CONTAINERS: &str = "Containers";
pub const STORAGE_IMAGES: &str = "Images";
pub const STORAGE_VOLUMES: &str = "Volumes";
pub const STORAGE_NETWORKS: &str = "Networks";
/// "Images, volumes and networks on media-box".
pub fn storage_title(machine: &str) -> String {
    format!("Images, volumes and networks on {machine}")
}
pub const STORAGE_DISK_USE: &str = "Disk use";
pub const STORAGE_COL_NAME: &str = "Name";
pub const STORAGE_COL_TAGS: &str = "Tags";
pub const STORAGE_COL_SIZE: &str = "Size";
pub const STORAGE_COL_SHARED: &str = "Shared";
pub const STORAGE_COL_USED_BY: &str = "Used by";
pub const STORAGE_COL_MADE: &str = "Made";
pub const STORAGE_COL_DRIVER: &str = "Driver";
pub const STORAGE_COL_MOUNT_POINT: &str = "Folder on the host";
pub const STORAGE_COL_PROJECT: &str = "Stack";
pub const STORAGE_COL_SUBNETS: &str = "Subnets";
pub const STORAGE_COL_GATEWAY: &str = "Gateway";
pub const STORAGE_COL_ATTACHABLE: &str = "Attachable";
pub const STORAGE_COL_IPAM: &str = "IPAM driver";
pub const STORAGE_YES: &str = "Yes";
pub const STORAGE_NO: &str = "No";
pub const STORAGE_COL_KEPT: &str = "Kept because";
pub const STORAGE_COL_REMOVE: &str = "Remove";
pub const STORAGE_UNUSED: &str = "unused";
pub const STORAGE_NOT_MEASURED: &str = "not measured";
pub const STORAGE_SHOW_ALL: &str = "All";
pub const STORAGE_SHOW_UNUSED: &str = "Unused";
pub const STORAGE_UNTAGGED: &str = "untagged";
pub const STORAGE_ANONYMOUS: &str = "no name";
pub const STORAGE_NONE: &str = "Nothing here.";
pub const STORAGE_TRUNCATED: &str = "This host has more than fit; the rest were left out.";
pub const STORAGE_OFF: &str = "This host doesn't allow the container list. Tick “Container list” under What this host allows.";
pub const STORAGE_UPDATE: &str =
    "Update Ghostship on this host to use the images, volumes and networks lists.";
pub const STORAGE_TOTAL_IMAGES: &str = "Images";
pub const STORAGE_TOTAL_CONTAINERS: &str = "Containers' own files";
pub const STORAGE_TOTAL_VOLUMES: &str = "Volumes";
pub const STORAGE_TOTAL_BUILD_CACHE: &str = "Build cache";
/// "1.2 GB, 300 MB could be freed".
pub fn storage_total(total: u64, reclaimable: Option<u64>) -> String {
    let size_words = size(i64::try_from(total).unwrap_or(i64::MAX));
    match reclaimable.filter(|free| *free > 0) {
        Some(free) => format!(
            "{size_words}, {} could be freed",
            size(i64::try_from(free).unwrap_or(i64::MAX))
        ),
        None => size_words,
    }
}
pub const PRUNE_UNTAGGED: &str = "Remove untagged images";
pub const PRUNE_IMAGES: &str = "Remove unused images";
pub const PRUNE_NETWORKS: &str = "Remove unused networks";
pub const PRUNE_VOLUMES: &str = "Remove unused volumes";
pub const PRUNE_ONE: &str = "Remove";
pub const PRUNE_VOLUMES_CONFIRM: &str =
    "This deletes the data in every volume marked unused. Type the host's name to confirm.";
pub const PRUNE_VOLUMES_NAME: &str = "Host name";
pub const PRUNE_PICKED_TITLE: &str = "Remove these volumes?";
pub const PRUNE_PICKED_CONFIRM: &str =
    "This deletes the data in every volume listed here. Type the host's name to confirm.";
pub const PRUNE_PICKED_BUTTON: &str = "Remove these volumes";
pub const PRUNE_VOLUMES_WRONG_NAME: &str = "That isn't this host's name. Nothing was removed.";
pub const PRUNE_VOLUMES_MACHINE_ONLY: &str =
    "Removing volumes needs prune_volumes in GHOSTSHIP_ALLOW on the host itself.";
pub const PRUNE_OFF: &str = "This host doesn't allow removing unused images and networks. Tick “Remove unused images and networks” under What this host allows.";
pub const PRUNE_NOTHING: &str = "Nothing unused to remove.";
pub const PRUNE_KEPT_LIST: &str = "Kept:";
/// "Removed 3 and freed 1.2 GB."
pub fn prune_done(removed: usize, freed: u64) -> String {
    format!(
        "Removed {removed} and freed {}.",
        size(i64::try_from(freed).unwrap_or(i64::MAX))
    )
}
/// "removed unused images: 3, freed 1.2 GB" in the activity log.
pub fn prune_log(what: &str, removed: usize, freed: u64) -> String {
    format!(
        "removed {what}: {removed}, freed {}",
        size(i64::try_from(freed).unwrap_or(i64::MAX))
    )
}

// Containers C2 task 12: the Updates tab and registry logins (spec Copy, C2).
pub const ALL_TAB_UPDATES: &str = "Updates";
/// Containers C3.
pub const ALL_TAB_STACKS: &str = "Stacks";
pub const UPDATES_INTRO: &str = "Containers with a newer image waiting, on every host. Ghostship checks once a day, or when you press Check now.";
pub const UPDATES_COL_CONTAINER: &str = "Container";
pub const UPDATES_COL_MACHINE: &str = "Host";
pub const UPDATES_COL_IMAGE: &str = "Image";
pub const UPDATES_COL_STATE: &str = "State";
pub const UPDATES_COL_SOURCE: &str = "Checked by";
pub const UPDATES_COL_CAN: &str = "Can update";
pub const UPDATE_NEWER: &str = "newer image";
pub const UPDATE_CURRENT: &str = "up to date";
pub const UPDATE_UNKNOWN: &str = "not known";
pub const UPDATE_PINNED: &str = "pinned to one image";
pub const UPDATE_SOURCE_REGISTRY: &str = "registry";
pub const UPDATE_SOURCE_PODMAN: &str = "Podman";
pub const UPDATE_CAN_YES: &str = "yes";
pub const UPDATES_SHOW_AVAILABLE: &str = "Update available";
pub const UPDATES_SHOW_CANT: &str = "Can't update";
pub const UPDATES_SHOW_ALL: &str = "Everything checked";
pub const UPDATES_CHECK_NOW: &str = "Check now";
pub const UPDATES_NEVER_CHECKED: &str = "Not checked yet";
pub const UPDATES_NOTHING_TO_CHECK: &str = "No containers";
pub const UPDATES_NONE: &str = "Every checked container is up to date.";
pub const UPDATES_NOTHING_SHOWN: &str = "Nothing matches.";
pub const UPDATES_NO_REPORTS: &str =
    "No host has reported an update check yet. Press Check now, or wait for the daily check.";
pub const UPDATES_MACHINES: &str = "Hosts";
/// The fold above the Containers list's "Needs update" view.
pub const UPDATES_CHECKS_HEADING: &str = "Update checks";
pub const UPDATES_COL_CHECKED: &str = "Last checked";
pub const UPDATES_COL_WINDOW: &str = "Update window";
pub const UPDATES_SOME_UNCHECKED: &str = "not every host has been checked yet";
pub const FILTER_CANT_UPDATE: &str = "Can't be updated";
pub fn updates_all_checked(when: &str) -> String {
    format!("last checked {when}")
}
pub const UPDATES_OLDER_GHOSTSHIP: &str = "Update Ghostship on this host to use update checks.";
pub const UPDATES_CHECK_ASKED: &str = "asked for an update check";

/// "Last checked {}".
pub fn updates_checked_at(when: &str) -> String {
    format!("Last checked {when}")
}

/// `UpdateVolumesWarning`.
pub fn update_volumes_warning(volumes: &str) -> String {
    format!(
        "This container keeps data in volume {volumes}. A newer image may change that data so the old version can't read it."
    )
}

/// `UpdatesPodmanFailed`.
pub fn updates_podman_failed(why: &str) -> String {
    format!("Podman's own check failed: {why}")
}

pub const REGISTRIES_HEADING: &str = "Registry logins";
pub const REGISTRIES_INTRO: &str = "Kept on this host by Ghostship. Passwords never come back to Bottleship and are not stored here.";
pub const REGISTRIES_COL_REGISTRY: &str = "Registry";
pub const REGISTRIES_COL_USER: &str = "User";
pub const REGISTRIES_COL_FROM: &str = "From";
pub const REGISTRIES_COL_USED: &str = "Last used";
pub const REGISTRIES_FROM_HERE: &str = "added here";
pub const REGISTRIES_FROM_FILE: &str = "the host's login file";
pub const REGISTRIES_FIELD_REGISTRY: &str = "Registry";
pub const REGISTRIES_FIELD_REGISTRY_HINT: &str =
    "Host name, like ghcr.io or registry.example.com:5000";
pub const REGISTRIES_FIELD_USER: &str = "User";
pub const REGISTRIES_FIELD_PASSWORD: &str = "Password or token";
pub const REGISTRIES_FIELD_CODE: &str = ALLOW_CODE_LABEL;
pub const REGISTRIES_CODE_HINT: &str = "Six digits from this host's own entry in your authenticator app, not your Bottleship code. Not needed again for 15 minutes after a right one.";
pub const REGISTRIES_ADD: &str = "Add login";
pub const REGISTRIES_REMOVE: &str = "Remove";
pub const REGISTRIES_NONE: &str = "No registry logins.";
pub const REGISTRIES_OFF: &str =
    "This host doesn't allow registry logins. Tick “Registry logins” under What this host allows.";
pub const REGISTRIES_OLDER: &str = "Update Ghostship on this host to use registry logins.";
pub const REGISTRIES_NOT_SENT: &str =
    "The host hasn't sent its list yet. It sends it when it connects.";
pub const REGISTRIES_MISSING: &str = "Fill in the registry, the user and the password or token.";

/// The Activity line for an added login: host and user, never the password.
pub fn registry_added_log(registry: &str, user: &str) -> String {
    format!("added a registry login for {registry} as {user}")
}

/// The Activity line for a removed login.
pub fn registry_removed_log(registry: &str) -> String {
    format!("removed the registry login for {registry}")
}

// Containers C2 task 13: several containers at once (spec Copy, Bulk).
pub const BULK_SELECT_ALL: &str = "Select all shown";
pub const BULK_WITH: &str = "With selected";
pub const BULK_START: &str = "Start";
pub const BULK_STOP: &str = "Stop";
pub const BULK_RESTART: &str = "Restart";
pub const BULK_UPDATE: &str = "Update";
pub const BULK_KILL: &str = "Kill";
pub const BULK_PROTECTED: &str = "Protected on its host: Bottleship can't change this container.";
pub const BULK_NAME_NOT_SENT: &str =
    "Bottleship can't send this container's name, so it can't be ticked.";
pub const BULK_PAUSE: &str = "Pause";
pub const BULK_RESUME: &str = "Resume";
pub const BULK_APPLY: &str = "Apply";
pub const BULK_TOO_MANY: &str = "Select at most 50 containers at a time.";
pub const BULK_NONE: &str = "Select at least one container.";
pub const BULK_BUSY: &str = "Too many runs are going on. Try again in a while.";
pub const BULK_WAITING: &str = "waiting";
pub const BULK_WORKING: &str = "working";
pub const BULK_DONE: &str = "done";
pub const BULK_REFUSED: &str = "refused";
pub const BULK_NO_ANSWER: &str = "no answer";
pub const BULK_COL_STATE: &str = "State";
pub const BULK_RUN_TITLE: &str = "Several containers";
pub const BULK_RUN_GONE: &str = "This run is no longer known. Each action is in Activity.";
pub const BULK_RUN_FINISHED: &str = "Finished. Each action is in Activity.";
pub const BULK_BACK: &str = "Back to Hosts";
pub const UPDATES_NOW: &str = "Update now";

/// The Containers list's two buttons, and the screen they open.
pub const CT_NEEDS_UPDATE: &str = "Needs update";
pub const CT_UPDATE_ALL: &str = "Update all";
pub const CHANGES_TITLE: &str = "What is changing";
pub const CHANGES_NONE: &str = "Nothing needs an update.";
pub const CHANGES_BACK: &str = "Back to the containers";
pub const CHANGES_NEWER_IMAGE: &str = "a newer image";
pub const CHANGES_NO_NOTES: &str = "This image publishes no release notes.";
pub const CHANGES_NOTES_ELSEWHERE: &str = "Release notes are only read from GitHub.";
pub const CHANGES_NOTES_FAILED: &str = "The release notes couldn't be read from GitHub.";
pub const CHANGES_NOTES_UNREAD: &str =
    "The release notes aren't here yet. Open this page again in a moment.";
pub const CHANGES_OTHER_VERSION: &str =
    "The project's newest release notes. They may not be for this version.";
pub const CHANGES_ALL_NOTES: &str = "All release notes";
pub const CHANGES_PUT_BACK: &str = "One that fails to start is put back.";
pub const CHANGES_NOT_CHECKED: &str = "not checked yet";
pub const CHANGES_AT_MOST: &str = "At most 50 at a time, so the rest are left unticked.";
/// `#` is the number ticked.
pub const CHANGES_UPDATE_MANY: &str = "Update # containers";

pub fn changes_project(host: &str) -> String {
    format!("Project page ({host})")
}

pub fn changes_update(count: usize) -> String {
    match count {
        1 => "Update 1 container".to_string(),
        _ => CHANGES_UPDATE_MANY.replace('#', &count.to_string()),
    }
}

pub fn changes_intro(newer: usize, can: usize) -> String {
    let have = match newer {
        1 => "1 container has a newer image".to_string(),
        _ => format!("{newer} containers have a newer image"),
    };
    if can == 0 {
        return format!("{have}; none can be updated here. Each says why below.");
    }
    format!("{have}; {can} can be updated here. Untick any you want to leave.")
}

pub fn changes_versions(have: &str, will: &str) -> String {
    format!("{have} → {will}")
}

pub fn changes_built(day: &str) -> String {
    format!("Built {day}")
}

pub fn changes_item(container: &str, machine: &str) -> String {
    format!("{container} on {machine}")
}

pub fn changes_cant(name: &str, why: &str) -> String {
    format!("{name} (can't be updated here: {why})")
}

/// `BulkSelect`: the tick box's name for a screen reader.
pub fn bulk_select(container: &str) -> String {
    format!("Select {container}")
}

/// The fold with a host's whole message, under a row of the run.
pub const BULK_DETAILS: &str = "Show details";
/// Read out after it, so each fold says whose it is.
pub const BULK_DETAILS_FOR_ALL: &str = "for all of them";

pub fn bulk_details_for(container: &str, machine: &str) -> String {
    format!("for {container} on {machine}")
}

/// Said once above the run when every row was refused alike.
pub fn bulk_all_refused(count: usize, why: &str) -> String {
    format!("All {count} were refused for the same reason: {why}")
}

/// Before an action on ticked containers some of which are in a closed pod:
/// their names follow, one on each line.
pub fn bulk_ask(action: &str) -> String {
    format!("{action} these containers?")
}

// The pods in the Containers list.
pub fn pod_select(pod: &str) -> String {
    format!("Select the containers in {pod}")
}
pub const POD_PROTECTED: &str = "None of the containers in this pod can be selected";
/// After how many are ticked in a closed pod.
pub const POD_TICKED: &str = "ticked";
pub const POD_ALL_TICKED: &str = "all ticked";

/// Under a pod's name: how many containers it has, or how many of them the
/// search or the filter leaves.
pub fn pod_note(shown: usize, all: usize) -> String {
    match (shown, all) {
        (shown, all) if shown < all => format!("{shown} of {all} containers shown"),
        (_, 1) => "Pod, 1 container".to_string(),
        (_, all) => format!("Pod, {all} containers"),
    }
}

/// A pod's state: the word alone when it is so for all of it.
pub fn pod_state(word: &str, how_many: usize, all: usize) -> String {
    if how_many == all {
        return word.to_string();
    }
    let short = match word {
        STATE_FAILED => "failed".to_string(),
        STATE_OOM => "out of memory".to_string(),
        _ => word.to_lowercase(),
    };
    format!("{how_many} of {all} {short}")
}

pub fn pod_newer(how_many: usize) -> String {
    if how_many == 1 {
        "1 newer image".to_string()
    } else {
        format!("{how_many} newer images")
    }
}

pub fn pod_newer_title(containers: &[&str]) -> String {
    format!("A newer image is waiting for {}", names_list(containers))
}

pub fn names_list(names: &[&str]) -> String {
    names.join(", ")
}

/// `BulkRunHeading`.
pub fn bulk_run_heading(count: usize) -> String {
    if count == 1 {
        "Working on 1 container".to_string()
    } else {
        format!("Working on {count} containers")
    }
}

/// What the run does, under its heading.
pub fn bulk_run_action(action: &str) -> String {
    format!("Action: {action}. Hosts work side by side; on each host, one container after another.")
}

// Containers C2 task 14: the update window and its queue (spec Copy, Window).
pub const WINDOW_HEADING: &str = "Update window";
pub const WINDOW_INTRO: &str = "Updates queued for this host run in this window, one at a time.";
pub const WINDOW_DAYS: &str = "Days";
pub const WINDOW_STARTS: &str = "Starts at";
pub const WINDOW_HOURS: &str = "Hours";
pub const WINDOW_SAVE: &str = "Save";
pub const WINDOW_REMOVE: &str = "Remove the window";
pub const WINDOW_QUEUE_HEADING: &str = "Waiting for the window";
pub const WINDOW_CANCEL: &str = "Cancel";
pub const WINDOW_NEEDS_DAY: &str = "Pick at least one day.";
pub const WINDOW_BAD_TIME: &str = "Pick a start time and between 1 and 12 hours.";
pub const WINDOW_SAVED: &str = "saved the update window";
pub const WINDOW_REMOVED: &str = "removed the update window";
pub const WINDOW_QUEUE_NONE: &str = "Nothing is waiting.";
pub const WINDOW_ZONE_NOTE: &str = "In this site's time zone (Settings).";
pub const WINDOW_DAY_NAMES: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
pub const UPDATES_IN_WINDOW: &str = "Update in the window";
pub const UPDATES_ASK_WINDOW: &str = "Update these containers in the window?";
pub const UPDATES_NO_WINDOW: &str = "No update window";
pub const UPDATES_MISSED: &str = "Missed the last window: the host was offline.";
pub const NO_ANSWER_WINDOW: &str = "no answer from the host in the window";
pub const QUEUED_ALREADY: &str = "already waiting";
pub const WINDOW_CANCELLED: &str = "cancelled a queued update";

/// `UpdatesNoWindowFor`.
pub fn updates_no_window_for(machine: &str) -> String {
    format!("No update window is set for {machine}. Set one on its Settings page.")
}

/// `UpdatesNextWindow`.
pub fn updates_next_window(when: &str) -> String {
    format!("Next window: {when}")
}

/// `UpdatesQueued`.
pub fn updates_queued(count: usize) -> String {
    if count == 1 {
        "1 update waiting for the window.".to_string()
    } else {
        format!("{count} updates waiting for the window.")
    }
}

/// The Activity line for a queued update's end.
pub fn window_log(container: &str, state: &str, outcome: &str) -> String {
    format!("update {container} in the window: {state} ({outcome})")
}

/// The Activity line for one queued update.
pub fn window_queued_one(container: &str) -> String {
    format!("queued update {container} for the window")
}

// Separators and small pieces pages use between words (the screens test keeps typed text
// out of src/web/pages).
pub const SPACE_DOT: &str = " · ";
pub const SPACE: &str = " ";
/// An SVG `viewBox` from the origin: `0 0 {width} {height}`.
pub fn view_box(width: f64, height: f64) -> String {
    format!("0 0 {width} {height}")
}
pub const COLON: &str = ": ";
pub const SENTENCE_GAP: &str = ". ";
pub const UNIT_MB: &str = "MB";
pub const CONTAINER_ALERT_RULES: &str = "Container alert rules";
pub const GRAFANA: &str = "Grafana";
pub const LOGS_WINDOW_15M: &str = "the last 15 minutes";
pub const LOGS_WINDOW_HOUR: &str = "the last hour";
pub const LOGS_WINDOW_6H: &str = "the last 6 hours";
pub const LOGS_WINDOW_DAY: &str = "the last 24 hours";
pub const LOGS_WINDOW_ALL: &str = "everything kept";

/// " (3)" after a link or a state.
pub fn bracketed(what: impl std::fmt::Display) -> String {
    format!(" ({what})")
}

/// "compose.yaml: the problem".
pub fn about(what: &str, detail: &str) -> String {
    format!("{what}: {detail}")
}

pub const COMMA: &str = ", ";
pub const SEMICOLON: &str = "; ";
/// A time to the minute, in UTC.
pub const UTC_MINUTE: &str = "%Y-%m-%d %H:%M UTC";
/// What a two-step code box takes: digits, spaces allowed.
pub const CODE_PATTERN: &str = "[0-9 ]*";
pub const ID_HEADING: &str = "ID";
/// The class of a bulk change's state; the state word follows, dashed.
pub const BULK_STATE_CLASS: &str = "bulk-state bulk-";

/// "Templates · Basement box": a page's title and what it is about.
pub fn titled(what: impl std::fmt::Display, about: impl std::fmt::Display) -> String {
    format!("{what}{DOT}{about}")
}

/// "jellyfin (in use)".
pub fn named_with(name: &str, why: &str) -> String {
    format!("{name}{}", bracketed(why))
}

// The Containers section (0.0.5): its own menu item, one place for the
// containers on every host and what they use.
pub const SECTION_TITLE: &str = "Containers";
pub const SECTION_LOGS: &str = "Logs";
pub const SECTION_MAP: &str = "Map";
pub const SECTION_HOST: &str = "Host";
pub const SECTION_ALL_HOSTS: &str = "All hosts";
pub const SECTION_HOST_PAGE_TITLE: &str = "Open this host's own page";
pub const SECTION_NO_HOSTS: &str = "No paired host lists containers yet.";
pub const SECTION_MAP_FULL: &str =
    "The full map, with networks, mounts and the ways in (asks for your two-step code)";

/// Says which host to pick for a part that shows one host at a time.
/// "12 containers" on a host's card.
pub fn section_host_count(count: usize) -> String {
    if count == 1 {
        "1 container".to_string()
    } else {
        format!("{count} containers")
    }
}

pub fn section_pick_host(part: &str) -> String {
    format!("{part} are shown one host at a time: pick a host.")
}

// The hosts table's further columns (Stage 5 Hosts H2).
pub const COL_NETWORK: &str = "Network";
pub const COL_BATTERY: &str = "Battery";
pub const COL_UPDATES: &str = "Updates";
pub const COL_DRIVES: &str = "Drives";
pub const COL_CONTAINERS: &str = "Containers";
pub const COL_UPTIME: &str = "Up for";

pub fn battery_cell(battery: &ghostship_proto::Battery) -> String {
    if battery.state.eq_ignore_ascii_case("charging") {
        format!("{:.0} %, charging", battery.percent)
    } else {
        format!("{:.0} %", battery.percent)
    }
}

pub fn updates_cell(updates: ghostship_proto::Updates) -> String {
    match (updates.count, updates.security) {
        (0, _) => "Up to date".to_string(),
        (count, 0) => count.to_string(),
        (count, security) => format!("{count} ({security} security)"),
    }
}

pub fn drives_cell(count: usize, failing: usize) -> String {
    if failing == 0 {
        count.to_string()
    } else {
        format!("{count}, {failing} failing")
    }
}

// A host's Overview (Stage 5 Hosts).
pub const OVERVIEW_EMPTY_HOW: &str =
    "Figures and charts show here once its Ghostship sends a reading.";
pub const FACTS_JOIN: &str = " · ";
pub const FACTS_SPACE: &str = " ";
pub const NOT_KNOWN_DASH: &str = "–";
pub const FIGURE_NETWORK: &str = "Network";
pub const FIGURE_TEMP: &str = "Temperature";
pub const FIGURE_LOAD: &str = "Load";
pub const CHART_CPU_SUB: &str = "share of all cores";
pub const CHART_MEMORY_SUB: &str = "share in use";
pub const CHART_MEMORY_SWAP_SUB: &str = "share in use, and swap";
pub const CHART_DISK_IO: &str = "Disk speed";
pub const CHART_DISK_IO_SUB: &str = "read and written, all disks";
pub const CHART_NETWORK_SUB: &str = "in and out, all connections";
pub const CHART_LOAD_SUB: &str = "one-minute load average";
pub const CHART_LOAD_ALL_SUB: &str = "load averages over 1, 5 and 15 minutes";
pub const CHART_MEMORY_CACHE_SUB: &str = "share in use, and file cache";
pub const CHART_TEMP_SUB: &str = "the hottest sensors";
pub const LINE_USED: &str = "Used";
pub const LINE_SWAP: &str = "Swap";
pub const LINE_READ: &str = "Read";
pub const LINE_WRITE: &str = "Written";
pub const LINE_IN: &str = "In";
pub const LINE_OUT: &str = "Out";
pub const LINE_ONE_MINUTE: &str = "1 minute";
pub const LINE_FIVE_MINUTES: &str = "5 minutes";
pub const LINE_FIFTEEN_MINUTES: &str = "15 minutes";
pub const LINE_CACHE: &str = "Cache";
pub const DRIVE_PASSED: &str = "Healthy";
pub const DRIVE_FAILED: &str = "Failing";
pub const DRIVE_HEALTH_UNKNOWN: &str = "Health not known";

#[cfg(test)]
mod host_header_tests {
    use super::*;

    #[test]
    fn the_header_facts_read_plainly() {
        assert_eq!(cores_threads(8, 16), "8 cores / 16 threads");
        assert_eq!(cores_threads(1, 0), "1 core");
        assert_eq!(cores_threads(0, 4), "4 threads");
        assert_eq!(cores_threads(0, 0), "");
    }
}

pub fn up_for(how_long: &str) -> String {
    format!("up {how_long}")
}

pub fn cores(count: usize) -> String {
    if count == 1 {
        "1 core".to_string()
    } else {
        format!("{count} cores")
    }
}

/// "8 cores / 16 threads" (just "8 cores" when it said no threads).
pub fn cores_threads(cores: usize, threads: u32) -> String {
    match (cores, threads) {
        (0, 0) => String::new(),
        (0, threads) => format!("{threads} threads"),
        (cores, 0) => self::cores(cores),
        (cores, threads) => format!("{} / {threads} threads", self::cores(cores)),
    }
}

pub fn memory_total(size: &str) -> String {
    format!("{size} memory")
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_make_says_why_in_the_activity_log() {
        use crate::machines::Answer;
        let what = create_log(false, "web");
        assert_eq!(
            outcome_log_with_reason(
                &what,
                &Answer::Refused("the folder /srv/web is reached through a link".into())
            ),
            "make the container web (Refused: the folder /srv/web is reached through a link)"
        );
        // No reason given: as every other action.
        assert_eq!(
            outcome_log_with_reason(&what, &Answer::Refused("  ".into())),
            "make the container web (Refused)"
        );
        // Other outcomes are untouched.
        for answer in [
            Answer::Done("made".into()),
            Answer::NotConnected,
            Answer::NoAnswer,
        ] {
            assert_eq!(
                outcome_log_with_reason(&what, &answer),
                outcome_log(&what, &answer)
            );
        }
        // A secret-looking part of the reason is hidden, as in every log line.
        let hidden = outcome_log_with_reason(
            &what,
            &Answer::Refused("no such image at https://example.test/x?token=abc123".into()),
        );
        assert!(!hidden.contains("abc123"), "{hidden}");
    }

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
    fn the_root_podman_file_needs_no_steps_on_the_host() {
        let file = rootful_quadlet(
            "http://192.168.1.10:8585",
            IMAGE,
            "AB12-CD34-EF56-GH78",
            FIRST_ALLOW_LIST,
            "",
        );
        for line in [
            "User=0:0",
            "DropCapability=ALL",
            "NoNewPrivileges=true",
            APPARMOR_PODMAN,
            "SecurityLabelDisable=true",
            "Wants=podman.socket",
            "After=podman.socket",
            "Volume=ghostship-data:/data:U",
            "Volume=/run/podman:/run/podman",
            "Environment=GHOSTSHIP_SOCKET=/run/podman/podman.sock",
            "Volume=/etc/containers/systemd:/quadlets:ro",
            "Environment=GHOSTSHIP_QUADLETS=/quadlets",
            "Environment=GHOSTSHIP_SYSTEMD=unix:path=/run/dbus/system_bus_socket",
            "WantedBy=multi-user.target",
        ] {
            assert!(file.lines().any(|had| had == line), "{line}");
        }
        // The folder is mounted, never the single file: a restarted socket
        // is a new file, and the old one stays in the container.
        assert!(!file.contains("podman.sock:"));
    }

    /// Ghostship doesn't start as root with these words, so the file names
    /// the user the steps make.
    #[test]
    fn powerful_words_give_ghostship_a_user_of_its_own() {
        assert!(!needs_own_user(FIRST_ALLOW));
        for word in OWN_USER_WORDS {
            assert!(ghostship_proto::HOST_ONLY_WORDS.contains(&word), "{word}");
            let allow = format!("{FIRST_ALLOW_LIST},{word}");
            assert!(needs_own_user(allow.split(',')), "{word}");
            let file = rootful_quadlet("http://192.168.1.10:8585", IMAGE, "AB12", &allow, "");
            assert!(file.lines().any(|had| had == "User=61500:61500"), "{word}");
        }
        assert!(ROOTFUL_PREPARE.contains("--uid 61500"));
        // A fresh machine may have no polkit folder yet: the steps make it
        // before writing the rule into it.
        let make = ROOTFUL_PREPARE.find("mkdir -p /etc/polkit-1/rules.d");
        let write = ROOTFUL_PREPARE.find("> /etc/polkit-1/rules.d/50-ghostship.rules");
        assert!(make.is_some() && make < write, "{ROOTFUL_PREPARE}");
        assert!(ROOTFUL_PREPARE.contains("SocketGroup=ghostship"));
        // The socket's folder is for root only until it is opened to that
        // group, and this is redone each time the socket starts: Podman's
        // own boot file makes it `0700 root` (tested on Debian 13, 2026-12-15).
        assert!(ROOTFUL_PREPARE.contains("ExecStartPost=/usr/bin/chgrp ghostship /run/podman"));
        assert!(ROOTFUL_PREPARE.contains("ExecStartPost=/usr/bin/chmod 0750 /run/podman"));
    }

    #[test]
    fn the_podman_file_is_the_one_that_worked_rootless() {
        let file = podman_quadlet(
            "http://192.168.1.10:8585",
            IMAGE,
            "AB12-CD34-EF56-GH78",
            FIRST_ALLOW_LIST,
            "",
        );
        for line in [
            "Image=ghcr.io/theneighborhoodnerd/ghostship:latest",
            "ContainerName=ghostship",
            "UserNS=keep-id",
            "User=%U:%G",
            "SecurityLabelDisable=true",
            "Volume=%t/podman:/run/podman",
            "Environment=GHOSTSHIP_SOCKET=/run/podman/podman.sock",
            "Volume=%t/bus:/run/user-bus",
            "Volume=%h/.config/containers/systemd:/quadlets:ro",
            "Environment=GHOSTSHIP_QUADLETS=/quadlets",
            "Mount=type=bind,src=/etc/machine-id,dst=/disks/system/etc/machine-id,ro=true",
            "Mount=type=bind,src=/etc/os-release,dst=/disks/system/etc/os-release,ro=true",
            "Mount=type=bind,src=/etc/passwd,dst=/disks/system/etc/passwd,ro=true",
            "Environment=GHOSTSHIP_NAME=%H",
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
        // Three files stand for the system disk, and root inside can't use
        // the account's bus.
        assert!(!file.contains("src=/,"));
        assert!(!file.contains("User=0"));
        // The folder, not the single socket file (see the rootful test).
        assert!(!file.contains("podman.sock:"));
        assert_eq!(
            podman_pair_command("AB12-CD34"),
            "podman exec ghostship ghostship pair AB12-CD34"
        );
        // #444: starting it is all; no exec to type.
        assert!(!PODMAN_START.contains("exec"));
    }

    /// #549: every way in ends with the one command that checks the socket.
    #[test]
    fn every_way_in_ends_with_the_socket_check() {
        assert_eq!(
            DOCKER_STATUS_COMMAND,
            "docker exec ghostship ghostship status"
        );
        assert_eq!(
            PODMAN_STATUS_COMMAND,
            "podman exec ghostship ghostship status"
        );
        assert_eq!(
            ROOTFUL_STATUS_COMMAND,
            "sudo podman exec ghostship ghostship status"
        );
        assert!(CODE_SOCKET_CHECK.contains("container socket"));
    }

    /// #444: the Docker command carries the code too, so starting it pairs.
    #[test]
    fn the_docker_command_carries_the_pairing_code() {
        let command = snippet(
            "http://192.168.1.10:8585",
            IMAGE,
            "AB12-CD34-EF56-GH78",
            FIRST_ALLOW_LIST,
            "",
        );
        assert!(command.contains("-e GHOSTSHIP_PAIR_CODE='AB12-CD34-EF56-GH78'"));
        assert!(command.contains("-e GHOSTSHIP_BOTTLESHIP='http://192.168.1.10:8585'"));
        // The name for the host itself has to be given along.
        assert!(!command.contains("--add-host"));
        let own = snippet("http://host.docker.internal:8585", IMAGE, "", "stats", "");
        assert!(
            own.contains(" \\\n  --add-host host.docker.internal:host-gateway \\\n  --read-only")
        );
        // In a container, the running system's name is the container's id.
        assert!(command.contains("  -e GHOSTSHIP_NAME=\"$(uname -n)\" \\\n"));
        // Three files stand for the system disk, each only where it is there.
        assert!(!command.contains("src=/,"));
        assert!(command.contains("  $(for f in machine-id os-release passwd; do test -e /etc/$f && echo \"--mount type=bind,src=/etc/$f,dst=/disks/system/etc/$f,readonly\"; done) \\\n"));
    }

    #[test]
    fn an_apparmor_refusal_is_said_plainly_and_nothing_else_is() {
        let raw = "can't reach systemd at unix:path=/run/dbus/system_bus_socket: org.freedesktop.DBus.Error.AccessDenied: An AppArmor policy prevents this sender from sending this message to this recipient";
        assert_eq!(short_reason(raw), Some(APPARMOR_BUS));
        assert_eq!(
            short_reason("systemd said: org.freedesktop.DBus.Error.AccessDenied: no"),
            None
        );
    }
}

// The log viewer under Containers.
pub const LR_SIDE: &str = "Containers to read";
pub const LR_FIND: &str = "Find (Ctrl K)";
pub const LR_NO_STACK: &str = "No stack";
pub const LR_READ_ALL: &str = "Read all";
pub const LR_LEVELS: &str = "Levels";
pub const LR_LEVEL_ALL: &str = "All levels";
pub const LR_BESIDE: &str = "Open beside";
pub const LR_CLOSE: &str = "Close";
pub const LR_TOOLS: &str = "Choices for the logs on screen";
pub const LR_SEARCH_HINT: &str = "Search (Ctrl F)";
pub const LR_REGEX_MARK: &str = ".*";
pub const LR_DOWNLOAD_SCREEN: &str = "Download the logs on screen";
pub const LR_LIVE: &str = "Live";
pub const LR_LOG: &str = "Log";
pub const LR_SAVE: &str = "Save";
pub const LR_CONTAINER: &str = "Container";
pub const LR_CLEAR: &str = "Clear the screen";
pub const LR_COPY_LOG: &str = "Copy log";
/// The Display menu (its picture approved 2026-12-21).
pub const LR_DISPLAY: &str = "Display";
pub const LR_DISPLAY_LINES: &str = "Lines";
pub const LR_DISPLAY_FILTER: &str = "Filter";
pub const LR_DISPLAY_KEYS: &str = "Keys";
pub const LR_SHOW_TIMES: &str = "Show times";
pub const LR_WRAP_LINES: &str = "Wrap long lines";
pub const LR_FOLD_LINES: &str = "Fold repeated lines";
pub const LR_SHOW_STREAMS: &str = "Show which stream a line came from";
pub const LR_HIGHLIGHT_ERRORS: &str = "Highlight error lines";
pub const LR_COMPACT: &str = "Compact lines";
pub const LR_LINE_STYLE: &str = "Line style";
pub const LR_STYLE_READABLE: &str = "Readable";
pub const LR_STYLE_RAW: &str = "Raw";
pub const LR_TEXT_SIZE: &str = "Text size";
pub const LR_SIZE_SMALL: &str = "Small";
pub const LR_SIZE_NORMAL: &str = "Normal";
pub const LR_SIZE_LARGE: &str = "Large";
pub const LR_STREAMS_SHOW: &str = "Show";
pub const LR_STREAMS_BOTH: &str = "Both streams";
pub const LR_STREAMS_OUT: &str = "Normal output";
pub const LR_STREAMS_ERR: &str = "Error output";
pub const LR_HIDE_MATCHES: &str = "Hide the lines that match the search";
pub const LR_KEYS_ON: &str = "Single-letter keys: D download, C copy, I details";
/// Said for a moment after a copy on the Logs screen.
pub const LR_COPIED: &str = "Copied";
/// What the last look at the registry found for the container's image.
pub const LR_UPDATE_AVAILABLE: &str = "Update available";
pub const LR_NO_UPDATES: &str = "No updates";
/// The button on a line under the pointer.
pub const LR_COPY_LINE: &str = "Copy this line";
pub const LR_COPY_LINK: &str = "Copy link";
pub const LR_DETAILS: &str = "Details and inspect";
pub const LR_NET: &str = "Net";
pub const LR_DISK_SHORT: &str = "Disk";
pub const LR_CPU: &str = "CPU";
pub const LR_MEMORY: &str = "Memory";
pub const LR_NAME: &str = "Name";
pub const LR_HOST: &str = "Host";
pub const LR_CREATED: &str = "Created";
pub const LR_AVERAGE_CPU: &str = "CPU, last day";
pub const LR_AVERAGE_MEMORY: &str = "Memory, last day";
pub const LR_NETWORK: &str = "Network";
pub const LR_DISK: &str = "Disk speed";

pub fn lr_level(word: &str) -> &'static str {
    match word {
        "error" => "Errors",
        "warn" => "Warnings",
        _ => "Information",
    }
}

/// The + beside a container, for readers of the page.
pub fn lr_beside(name: &str) -> String {
    format!("Open {name} beside")
}

pub fn lr_close(name: &str) -> String {
    format!("Close {name}")
}

pub fn lr_download_one(name: &str) -> String {
    format!("Download {name}")
}

pub fn lr_stack_title(stack: &str, containers: usize) -> String {
    format!("{stack} stack ({containers})")
}

/// A group a label made (not a compose project).
pub fn lr_group_title(group: &str, containers: usize) -> String {
    format!("{group} group ({containers})")
}

pub fn lr_containers(count: usize) -> String {
    match count {
        1 => "1 container".to_string(),
        count => format!("{count} containers"),
    }
}

// The Hosts table and its alerts panel.
pub const HOSTS_ACTIONS: &str = "Actions";
pub const HOSTS_ALERTS: &str = "Alerts";
pub const HOSTS_ALERTS_WHERE: &str = "How you are told is set in";
pub const HOSTS_ALERTS_WHERE_LINK: &str = "Settings, Notifications.";
pub const HOSTS_ALERTS_FOR: &str = "Which hosts";
pub const HOSTS_ALL: &str = "All hosts";
pub const HOSTS_CLOSE: &str = "Close";

pub fn hosts_alerts_for(host: &str) -> String {
    format!("Alerts for {host}")
}

pub fn hosts_more_for(host: &str) -> String {
    format!("Pause, rename or remove {host}")
}

pub fn services_failed(count: usize) -> String {
    format!("{count} failed")
}

pub fn cards_address(path: &str) -> String {
    format!("{path}?view=cards")
}

// A host's charts.
pub const TAB_CORE: &str = "Core";
pub const TAB_NET: &str = "Network";
pub const TAB_DISK: &str = "Disk";
pub const TAB_SENSORS: &str = "Sensors and GPU";
pub const HOST_VIEW: &str = "View";
pub const HOST_VIEW_CHARTS: &str = "Charts";
pub const HOST_VIEW_TWO: &str = "Two per row";
pub const HOST_VIEW_ONE: &str = "One per row";
pub const HOST_VIEW_TABS: &str = "In tabs";
pub const HOST_VIEW_ALL: &str = "All on one page";
pub const HOST_FILTER_CONTAINERS: &str = "Filter containers";
pub const HOST_FILTER_APPLY: &str = "Filter";
pub const HOST_OTHERS: &str = "Others";
pub const CHART_CONTAINER_CPU: &str = "Container CPU";
pub const CHART_CONTAINER_CPU_SUB: &str = "each container, 100 % is one core";
pub const CHART_CONTAINER_MEMORY: &str = "Container memory";
pub const CHART_CONTAINER_MEMORY_SUB: &str = "what each container holds";
pub const CHART_CONTAINER_NETWORK: &str = "Container network";
pub const CHART_CONTAINER_NETWORK_SUB: &str = "each container, in and out together";
pub const CHART_CONTAINER_DISK: &str = "Container disk";
pub const CHART_CONTAINER_DISK_SUB: &str = "each container, read and written together";
pub const CHART_DISK_SPACE: &str = "Disk space";
pub const CHART_DISK_SPACE_SUB: &str = "how full each disk is";

pub fn charts_of(group: &str, range: &str) -> String {
    format!("{group}, last {range}")
}
pub const HOST_UP: &str = "Up";
pub const HOST_DOWN: &str = "Down";
pub const HOST_MORE: &str = "More for this host";
pub const HOST_SETTINGS: &str = "Pause, rename or remove";
pub const HOST_STRETCH: &str = "Pick a stretch of time";
pub const CHART_SWAP_SUB: &str = "swap in use";
pub const CHART_CONNECTIONS: &str = "Each connection";
pub const CHART_CONNECTIONS_SUB: &str = "each network interface, in and out together";
pub const CHART_EACH_DISK: &str = "Each disk";
pub const CHART_EACH_DISK_SUB: &str = "read and written together";
pub const CHART_DISK_BUSY: &str = "Disk busy";
pub const CHART_DISK_BUSY_SUB: &str = "share of the time with work in progress, each disk";
pub const CHART_DISK_WAIT: &str = "Disk wait";
pub const CHART_DISK_WAIT_SUB: &str = "average time a read or write took, each disk";
pub const HOST_NO_MATCH: &str = "No container here has that in its name.";
pub const HOST_NO_SENSORS: &str = "This host reports no temperature, fan or GPU readings.";

/// Under the charts of the 1 minute view: what it leaves out.
pub const HOST_LIVE_LEAVES_OUT: &str = "The 1 minute view is read live and never stored. It has the processor, memory, load, network, disk and sensor figures, but not containers, drive health or services; choose 1 hour for those.";
/// The same, on a host whose containers are read too.
pub const HOST_LIVE_LEAVES_OUT_WITH_CONTAINERS: &str = "The 1 minute view is read live and never stored. It has the processor, memory, load, network, disk and sensor figures and each container's use, but not drive health or services; choose 1 hour for those.";
/// Under the charts when container use is read less often than every second.
#[must_use]
pub fn host_live_containers_every(seconds: u32) -> String {
    format!(
        "Container use is read every {seconds} seconds, to keep the work on the host small, so those charts have a point for each reading."
    )
}
/// While the first second's figures are being counted.
pub const HOST_LIVE_WAITING: &str =
    "Reading the first seconds. Speeds need two readings a second apart.";
/// When the host can't be read live right now.
pub const HOST_LIVE_FAILED: &str = "The host didn't answer the live reading. It is left alone for a few seconds, then asked again.";

/// A graph item's words (#585).
pub const GRAPH_NOTHING: &str = "Choose readings in this item's settings.";
pub const GRAPH_NO_HOSTS: &str = "Pair a host, connect Pi-hole, qBittorrent, Jellyfin or UniFi, or save a graph under Status, Graphs first.";
/// In a graph item's settings, when it can show a host's readings.
pub const GRAPH_HOSTS_ADMINS: &str =
    "Readings from hosts only show while this item is for admins only.";
pub const GRAPH_EACH: &str = "One graph each";
pub const GRAPH_TOGETHER: &str = "One graph together";

/// What a graph's reading is called.
pub fn graph_what(what: &str) -> &'static str {
    match what {
        "cpu" => "CPU",
        "memory" => "Memory",
        "network" => "Network",
        "disk" => "Disk speed",
        "load" => "Load",
        _ => "Temperature",
    }
}

/// The title of one card holding different readings in the same unit.
pub fn graph_unit(shares: bool, speeds: bool) -> &'static str {
    if shares {
        "Share in use"
    } else if speeds {
        "Speeds"
    } else {
        "Numbers"
    }
}

// #686: the page of an update's progress.
pub const RUN_TITLE: &str = "Update progress";
pub const RUN_PAUSE: &str = "Pause";
pub const RUN_RESUME: &str = "Resume";
pub const RUN_FAILED: &str = "Couldn't read the page again. Reload to see how it goes.";
pub const RUN_RELOAD: &str = "Reload for the newest.";
pub const RUN_WAITING_TURN: &str = "Waiting for its turn";
pub const RUN_ASKING: &str = "Asking the host";
pub const RUN_CHECKING: &str = "Looking at it and its registry";
pub const RUN_NAMING: &str = "Asking what the image holds";
pub const RUN_UPDATED: &str = "Done";
pub const RUN_NOT_UPDATED: &str = "not updated";
/// An update that broke, or whose end isn't known: it may well be running the
/// new version, so it is not called "not updated".
pub const RUN_BY_HAND: &str = "check by hand";
pub const RUN_BACK_STACK: &str = "Back to the stack";
pub const RUN_BACK_CONTAINER: &str = "Back to the container";
pub const RUN_STEP_DOWNLOAD: &str = "Download";
pub const RUN_STEP_STOP: &str = "Stopping";
pub const RUN_STEP_MAKE: &str = "Making new";
pub const RUN_STEP_START: &str = "Starting";
pub const RUN_STEP_WATCH: &str = "Stays up";
pub const RUN_STEP_BACK: &str = "Putting back";
pub const RUN_STEP_RESTART: &str = "Restart";
pub const RUN_STEP_RETURN: &str = "Comes back";
pub const RUN_NOW_RESTART: &str = "Restarting Ghostship";
pub const RUN_NOW_RETURN: &str = "Waiting for it to reach Bottleship";
pub const RUN_NOW_DOWNLOAD: &str = "Downloading";
pub const RUN_NOW_STOP: &str = "Stopping";
pub const RUN_NOW_MAKE: &str = "Making new";
pub const RUN_NOW_START: &str = "Starting";
pub const RUN_NOW_WATCH: &str = "Checking that it stays up";
pub const RUN_NOW_BACK: &str = "Putting the old one back";
pub const RUN_PART_WAITING: &str = "waiting";
pub const RUN_PART_STARTED: &str = "started";
pub const RUN_PART_GOT: &str = "downloaded";
pub const RUN_PART_UNPACKING: &str = "unpacking";
pub const RUN_PART_DONE: &str = "done";

// The engines' own words for a part, under "Show details", and class names.
pub const ENGINE_HERE: &str = "Already exists";
pub const ENGINE_WAITING: &str = "Waiting";
pub const ENGINE_STARTED: &str = "Pulling fs layer";
pub const ENGINE_GETTING: &str = "Downloading";
pub const ENGINE_GOT: &str = "Download complete";
pub const ENGINE_UNPACKING: &str = "Extracting";
pub const ENGINE_DONE: &str = "Pull complete";
pub const RUN_SEG_CLASS: &str = "run-seg ";
pub const RUN_CELL_CLASS: &str = "run-cell ";
pub const RUN_PART_CLASS: &str = "run-part ";

pub fn run_heading(action: &str, names: &[&str]) -> String {
    let doing = match action {
        "recreate" => "Making again:",
        "deploy" => "Deploying",
        _ => "Updating",
    };
    match names {
        [one] => format!("{doing} {one}"),
        more => format!("{doing} {} containers", more.len()),
    }
}

pub fn run_count(finished: usize, all: usize) -> String {
    format!("{finished} of {all} finished")
}

pub fn run_on(host: &str) -> String {
    format!(" on {host}")
}

pub fn run_waiting_for(name: &str) -> String {
    format!("Waiting for {name}")
}

pub fn run_update_ghostship(host: &str) -> String {
    format!("Update Ghostship on {host} to see progress")
}

/// How long, so far or in all.
pub fn run_time(seconds: i64) -> String {
    let seconds = seconds.max(0);
    if seconds < 60 {
        format!("{seconds} s")
    } else {
        format!("{} min {} s", seconds / 60, seconds % 60)
    }
}

pub fn run_took(seconds: i64) -> String {
    format!("took {}", run_time(seconds))
}

/// Bytes as megabytes, as Docker counts them.
pub fn run_megabytes(bytes: u64) -> String {
    let tenths = bytes / 100_000;
    if tenths < 100 {
        format!("{}.{}", tenths / 10, tenths % 10)
    } else {
        (bytes / 1_000_000).to_string()
    }
}

pub fn run_size(bytes: u64) -> String {
    format!("{} MB", run_megabytes(bytes))
}

pub fn run_size_of(got: u64, total: u64) -> String {
    format!("{} / {} MB", run_megabytes(got), run_megabytes(total))
}

pub fn run_speed(bytes_a_second: u64) -> String {
    format!("{} MB/s", run_megabytes(bytes_a_second))
}

pub fn run_left(seconds: u64) -> String {
    format!(
        "{} left",
        run_time(i64::try_from(seconds).unwrap_or(i64::MAX))
    )
}

pub fn run_percent(percent: u64) -> String {
    format!("{percent}%")
}

/// What the parts named so far come to.
pub fn run_parts(all_listed: bool, named: usize, here: usize, done: usize) -> String {
    let rest = named.saturating_sub(here);
    if all_listed {
        format!("{here} of {named} parts already here, {done} of {rest} done")
    } else {
        let parts = if named == 1 { "part" } else { "parts" };
        format!("{named} {parts} so far: {here} already here, {done} of {rest} done")
    }
}

pub fn run_parts_done(named: usize, here: usize, bytes: u64) -> String {
    let rest = named.saturating_sub(here);
    let size = if bytes == 0 {
        String::new()
    } else {
        format!(", {}", run_size(bytes))
    };
    let parts = if named == 1 { "part" } else { "parts" };
    let already = match here {
        0 => String::new(),
        1 => " 1 was already here,".to_string(),
        _ => format!(" {here} were already here,"),
    };
    format!("{named} {parts},{already} {rest} downloaded{size}")
}

pub fn run_so_far(line: &str, bytes: u64) -> String {
    format!("{line}, {} downloaded", run_size(bytes))
}

pub fn run_then(step: &str, parts: &str) -> String {
    format!("{step} · {parts}")
}

/// A line of "Show details": a step as it was taken.
pub fn run_step_line(step: &str, name: &str) -> String {
    match step {
        RUN_NOW_STOP => format!("Stopping {name} ..."),
        RUN_NOW_MAKE => format!("Making the new {name}, with the old one's settings ..."),
        RUN_NOW_START => format!("Starting {name} ..."),
        RUN_NOW_WATCH => format!("Checking that {name} stays up ..."),
        RUN_NOW_BACK => format!("Putting the old {name} back ..."),
        other => format!("{other} {name} ..."),
    }
}

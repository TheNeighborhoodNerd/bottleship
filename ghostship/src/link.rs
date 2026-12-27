//! The connection to Bottleship: pairing, and the long-lived channel that
//! carries readings out and Bottleship's requests in.

use std::path::Path;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use ghostship_proto::{
    BottleshipIntro, FromGhostship, GhostshipIntro, PairingCode, ToGhostship, key, pair_start,
    session_start,
};
use tokio_tungstenite::tungstenite::Message;

use crate::config::{Paired, Settings, base32};
use crate::host_log::{self, Approved, shown};

/// How long to wait for Bottleship's answer to a handshake.
const ANSWER_SECONDS: u64 = 15;
/// Actions running at once, and the longest one may take.
const ACTIONS_AT_ONCE: usize = 2;
const ACTION_SECONDS: u64 = 300;
/// How often a summary of time away still waiting is sent again.
const AWAY_RETRY_SECONDS: u64 = 11 * 60;
/// How long a new connection waits to hear that Bottleship reads request ids
/// before sending that summary without them.
const FIRST_AWAY_SECONDS: u64 = 5;
/// Log reads at once (apart from actions).
const LOGS_AT_ONCE: usize = 2;
/// The longest an inventory may take to gather (step 51).
const INVENTORY_SECONDS: u64 = 45;
/// Readings every this often.
pub const STATS_SECONDS: u64 = 30;
/// Containers looked at this often, sent when they change.
const CONTAINERS_SECONDS: u64 = 15;
/// Containers sent at least this often even when unchanged.
const CONTAINERS_EVERY_SECONDS: i64 = 300;
/// How often the neighbour table is read and sent (step 44).
const DEVICES_SECONDS: u64 = 600;
/// How often the named system services are read (step 49d-2).
const UNITS_SECONDS: u64 = 30;

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(0))
        .unwrap_or(0)
}

/// `http://host:8585` → `ws://host:8585/ghostship/<path>`.
pub fn ws_url(bottleship: &str, path: &str) -> Result<String, String> {
    let base = if let Some(rest) = bottleship.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = bottleship.strip_prefix("http://") {
        format!("ws://{rest}")
    } else {
        return Err(format!(
            "Bottleship's address must start with http:// or https:// (it is \"{bottleship}\")"
        ));
    };
    Ok(format!("{}/ghostship/{path}", base.trim_end_matches('/')))
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn open(url: &str) -> Result<Socket, String> {
    let connected = tokio::time::timeout(
        Duration::from_secs(ANSWER_SECONDS),
        tokio_tungstenite::connect_async_with_config(
            url,
            Some(
                tokio_tungstenite::tungstenite::protocol::WebSocketConfig::default()
                    .max_message_size(Some(ghostship_proto::MAX_MESSAGE + 1024))
                    .max_frame_size(Some(ghostship_proto::MAX_MESSAGE + 1024)),
            ),
            // Small answers go at once, not after the last one is confirmed.
            true,
        ),
    )
    .await
    .map_err(|_| format!("{url} didn't answer"))?
    .map_err(|error| format!("couldn't reach {url}: {error}"))?;
    Ok(connected.0)
}

/// The next binary message, within the time limit.
/// Why no answer came.
#[derive(Debug, PartialEq, Eq)]
enum NoAnswer {
    /// Bottleship answered in words (a refusal): it was reached.
    Said(String),
    /// Closed, cut off or silent: it may answer another time.
    Lost(String),
}

impl NoAnswer {
    fn words(self) -> String {
        match self {
            Self::Said(why) | Self::Lost(why) => why,
        }
    }
}

async fn next_binary(socket: &mut Socket) -> Result<Vec<u8>, NoAnswer> {
    tokio::time::timeout(Duration::from_secs(ANSWER_SECONDS), async {
        while let Some(message) = socket.next().await {
            match message {
                Ok(Message::Binary(bytes)) => return Ok(bytes.to_vec()),
                // Bottleship's words, before anything is proven: shown, but
                // never with control characters (no terminal tricks).
                Ok(Message::Text(text)) => {
                    return Err(NoAnswer::Said(shown(&text)));
                }
                Ok(Message::Close(_)) => {
                    return Err(NoAnswer::Lost(
                        "Bottleship closed the connection".to_string(),
                    ));
                }
                Ok(_) => {}
                Err(error) => return Err(NoAnswer::Lost(error.to_string())),
            }
        }
        Err(NoAnswer::Lost(
            "Bottleship closed the connection".to_string(),
        ))
    })
    .await
    .map_err(|_| NoAnswer::Lost("Bottleship didn't answer in time".to_string()))?
}

pub fn hostname(settings: &Settings) -> String {
    named(
        std::env::var("GHOSTSHIP_NAME").ok(),
        &settings.disks_dir.join("system"),
        &settings.proc_dir,
    )
}

/// The name the host gave, else the machine's own, read through its root
/// folder: in a container, the running system's name is the container's id.
/// That one last, for a Ghostship that isn't in a container.
fn named(given: Option<String>, system_root: &Path, proc_dir: &Path) -> String {
    let read = |path: std::path::PathBuf| std::fs::read_to_string(path).ok();
    let tidy = |text: String| Some(text.trim().to_string()).filter(|name| !name.is_empty());
    given
        .and_then(tidy)
        .or_else(|| read(system_root.join("etc/hostname")).and_then(tidy))
        .or_else(|| read(proc_dir.join("sys/kernel/hostname")).and_then(tidy))
        .unwrap_or_else(|| "this machine".to_string())
        .chars()
        .filter(|c| !c.is_control())
        .take(60)
        .collect()
}

/// Why pairing didn't work.
#[derive(Debug, PartialEq, Eq)]
pub enum PairFailed {
    /// Trying again won't help: no address, not a code, or Bottleship
    /// refused it (wrong, used or out of date).
    Refused(String),
    /// Bottleship couldn't be reached or didn't answer: worth another try
    /// while the code lasts (#444: Ghostship may start before the network).
    Unreachable(String),
}

impl std::fmt::Display for PairFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused(why) | Self::Unreachable(why) => f.write_str(why),
        }
    }
}

/// `ghostship pair <code>`, or `GHOSTSHIP_PAIR_CODE` on the first start
/// (#444): pairs with Bottleship and saves the keys. Gives the
/// authenticator address (`otpauth://…`) that `ghostship qr` shows.
pub async fn pair(settings: &Settings, typed: &str) -> Result<(Paired, String), PairFailed> {
    let refused = |why: String| PairFailed::Refused(why);
    if settings.bottleship.is_empty() {
        return Err(refused("Set GHOSTSHIP_BOTTLESHIP to Bottleship's address first (the snippet Bottleship showed has it).".to_string()));
    }
    let code = PairingCode::parse(typed).ok_or_else(|| {
        refused("That isn't a pairing code: it looks like XXXX-XXXX-XXXX-XXXX.".to_string())
    })?;
    // Before the code is sent: it works once, and keys that can't be saved
    // would waste it (#513).
    Paired::can_save(&settings.state_file()).map_err(|error| {
        refused(format!(
            "The keys couldn't be saved in {}: {error}. The code still works.",
            settings.data.display()
        ))
    })?;
    let keys = ghostship_proto::Keypair::generate().map_err(|e| refused(e.to_string()))?;
    let intro = GhostshipIntro {
        public_key: keys.public.to_vec(),
        hostname: hostname(settings),
        version: env!("CARGO_PKG_VERSION").to_string(),
    };
    let (started, first) = pair_start(&code, &intro).map_err(|e| refused(e.to_string()))?;
    let mut socket = open(&ws_url(&settings.bottleship, "pair").map_err(refused)?)
        .await
        .map_err(PairFailed::Unreachable)?;
    socket
        .send(Message::Binary(first.into()))
        .await
        .map_err(|e| PairFailed::Unreachable(e.to_string()))?;
    // Bottleship's own words are a refusal (#444: not tried again); a
    // dropped or silent connection may work another time.
    let answer = next_binary(&mut socket).await.map_err(|no| match no {
        NoAnswer::Said(why) => refused(format!("Pairing didn't work: {why}")),
        NoAnswer::Lost(why) => PairFailed::Unreachable(format!("Pairing didn't work: {why}")),
    })?;
    let BottleshipIntro { public_key, machine } = started.finish(&answer).map_err(|_| {
        refused("Pairing didn't work: the code is wrong, used or out of date. Make a new one in Bottleship.".to_string())
    })?;
    let _ = socket.close(None).await;
    let secret = ghostship_proto::random_bytes().map_err(|e| refused(e.to_string()))?;
    let totp_secret = base32(secret.get(..20).unwrap_or(&secret));
    let paired = Paired {
        bottleship: settings.bottleship.clone(),
        machine,
        bottleship_key: key(&public_key).map_err(|e| refused(e.to_string()))?,
        own_private: keys.private,
        own_public: keys.public,
        totp_secret: totp_secret.clone(),
        paired_at: now(),
        allowed: None,
        code_on: Vec::new(),
        code_off: Vec::new(),
        unlocked_until: None,
        wrong_codes: Vec::new(),
        codes_refused: false,
        last_code_step: None,
        // Shown by `ghostship qr`, when it's wanted (#444 B).
        qr_shown: false,
    };
    paired.save(&settings.state_file()).map_err(|error| {
        refused(format!(
            "The keys couldn't be saved in {}: {error}",
            settings.data.display()
        ))
    })?;
    // A put-back of a run that goes on keeps this pairing.
    crate::self_update::drop_copy(&settings.data, "ghostship.json");
    let uri = authenticator_uri(settings, &totp_secret);
    Ok((paired, uri))
}

/// The authenticator app's address for `secret` (`otpauth://…`), labelled
/// with this machine's name: what `ghostship qr` shows as a QR code.
pub fn authenticator_uri(settings: &Settings, secret: &str) -> String {
    let label = hostname(settings).replace(|c: char| !c.is_ascii_alphanumeric() && c != '-', "-");
    format!("otpauth://totp/Ghostship:{label}?secret={secret}&issuer=Ghostship")
}

/// How a connection ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Ended {
    /// Bottleship removed this machine, or the host unpaired: keys forgotten.
    Forgotten,
    /// Lost; try again later. `lasted` seconds connected.
    Lost { lasted: i64, why: String },
}

/// What the engine lists, as Bottleship is told it: each container's pod
/// named, and the quadlets Bottleship stopped, which have no container
/// (systemd removes it), listed as stopped, so they can be started.
async fn as_listed(
    containers: &mut Vec<ghostship_proto::Container>,
    pods: &mut ghostship_engine::pods::PodNames,
    settings: &Settings,
) {
    pods.refresh(std::path::Path::new(&settings.socket)).await;
    pods.fill(containers);
    crate::systemd::add_stopped(containers, &settings.data, pods);
}

/// Why the container name of a stopped quadlet isn't free for its unit, or
/// can't be asked about.
async fn name_taken(socket: &str, name: &str, unit: &str) -> Option<String> {
    use ghostship_engine::taken::{Claim, Podman, refusal};
    let claim = Claim {
        by: unit.to_string(),
        pod: false,
        name: name.to_string(),
        units: vec![unit.to_string()],
        project: None,
    };
    refusal(&Podman { socket }, &[claim]).await
}

/// The containers as an action or a change left them, sent ahead of its
/// answer: the page that shows the answer then has them, and a quadlet just
/// stopped is on it as stopped, not missing until the next round.
///
/// As the engine lists them: [`as_listed`] is for whoever sends it.
async fn list_after_change(docker: &bollard::Docker) -> Option<FromGhostship> {
    let containers = tokio::time::timeout(Duration::from_secs(5), crate::containers::list(docker))
        .await
        .ok()?
        .ok()?;
    Some(FromGhostship::Containers {
        at: now(),
        containers,
        problem: None,
    })
}

/// One connection: open, prove who each side is, then send readings and
/// answer requests until it ends.
pub async fn connect(settings: &Settings, paired: &Paired) -> Ended {
    let started_at = now();
    let lost = |why: String| Ended::Lost {
        lasted: now() - started_at,
        why,
    };
    let url = match ws_url(&paired.bottleship, "connect") {
        Ok(url) => url,
        Err(why) => return lost(why),
    };
    let mut socket = match open(&url).await {
        Ok(socket) => socket,
        Err(why) => return lost(why),
    };
    let (started, first) =
        match session_start(&paired.machine, &paired.keypair(), &paired.bottleship_key) {
            Ok(started) => started,
            Err(error) => return lost(error.to_string()),
        };
    if let Err(error) = socket.send(Message::Binary(first.into())).await {
        return lost(error.to_string());
    }
    let mut channel = match next_binary(&mut socket).await {
        Ok(answer) => match started.finish(&answer) {
            Ok(channel) => channel,
            Err(_) => {
                return lost(
                    "Bottleship didn't prove it is the one this machine paired with (was it reinstalled? then pair again)".to_string(),
                );
            }
        },
        Err(why) => return lost(why.words()),
    };
    eprintln!("Connected to Bottleship at {}.", paired.bottleship);

    // What is allowed now: the list changed from Bottleship (kept in
    // `/data`), or the host's own.
    let mut current = settings.clone();
    current.allowed = paired.allowed(settings);
    let mut unlocked_until = paired.unlocked_until;
    let wants_docker = |current: &Settings| {
        ["containers", "start", "stop", "restart"]
            .iter()
            .any(|word| current.allows(word))
    };
    let mut docker = if wants_docker(&current) {
        match crate::containers::connect(&settings.socket) {
            Ok(docker) => Some(docker),
            Err(why) => {
                eprintln!("{}", ghostship_engine::trouble::for_log(&why));
                None
            }
        }
    } else {
        None
    };
    // C3: which machine and account, for grouping several rootless
    // Ghostships on one machine. The engine says whether it is rootless.
    let rootless = match &docker {
        Some(docker) => {
            tokio::time::timeout(Duration::from_secs(3), crate::stacks::engine_says(docker))
                .await
                .is_ok_and(|says| says.rootless)
        }
        None => false,
    };
    let seat = crate::seat::seat(
        &settings.disks_dir.join("system"),
        crate::config::effective_uid(
            &std::fs::read_to_string("/proc/self/status").unwrap_or_default(),
        ),
        rootless,
    );
    let old_file = crate::stats::started_with_old_file(&settings.disks_dir);
    // #683: said before anyone presses Update, not only when it is refused.
    // The system bus counts only where something allowed reads it: Docker's
    // file mounts it everywhere, and a host that uses nothing loses nothing.
    let reads_bus = current.allowed.iter().any(|word| {
        matches!(
            word.as_str(),
            "disks_read"
                | "network_read"
                | "accounts_read"
                | "disks_change"
                | "network_change"
                | "accounts_change"
        )
    });
    let buses: Vec<&str> = settings
        .systemd
        .as_deref()
        .into_iter()
        .chain(reads_bus.then_some(settings.system_bus.as_str()))
        .collect();
    let bus_blocked = crate::bus::blocked_by_apparmor(&buses).await;
    let hello = FromGhostship::Hello {
        version: env!("CARGO_PKG_VERSION").to_string(),
        hostname: hostname(settings),
        os: std::fs::read_to_string(settings.proc_dir.join("sys/kernel/osrelease"))
            .map(|release| format!("Linux {}", release.trim()))
            .unwrap_or_else(|_| std::env::consts::OS.to_string()),
        arch: std::env::consts::ARCH.to_string(),
        details: Some(crate::details::read(
            &settings.disks_dir.join("system"),
            &settings.proc_dir,
        )),
        allowed: current.allowed.clone(),
        features: feature_words(old_file, bus_blocked),
        seat,
    };
    let mut cpu = crate::stats::Before::default();
    // What was found and copied for an import goes with this connection.
    let import_files = ghostship_engine::import_files::Connection::new(&settings.data);
    // #81: the machine's own addresses go out only when Ghostship is on the
    // host's network (otherwise they would be the container's), found out
    // once a connection.
    let mut on_host: Option<bool> = None;
    // Step 52: device names go out only after this session's NamesWanted
    // (an older Bottleship refuses them).
    let mut names_wanted = false;
    // Device kinds (Scanopy port): likewise, only after KindsWanted.
    let mut kinds_wanted = false;
    // SSH greetings (Scanopy port): likewise, only after GreetingsWanted.
    let mut greetings_wanted = false;
    // Identified app ports (Scanopy port, P3b): likewise, after IdentifyWanted.
    let mut identify_wanted = false;
    // Certificates on the https ports (S1): likewise, after CertsWanted.
    let mut certs_wanted = false;
    // Step 49d-2: system services go out only after this session's
    // UnitsWanted (an older Bottleship refuses the message).
    let mut units_wanted = false;
    // C2: update reports go out only after UpdatesWanted; each report once.
    let mut updates_wanted = false;
    let mut report_sent: u64 = 0;
    // Which pod each container is in, as Podman says it.
    let mut pod_names = ghostship_engine::pods::PodNames::default();
    let mut last_containers: Option<(i64, Vec<ghostship_proto::Container>)> = None;
    // Why the list couldn't be read, and when that was last sent (#520).
    let mut last_problem: Option<(i64, String)> = None;
    // The first reading after two seconds, so its CPU share covers some time.
    let mut stats_timer = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_secs(2),
        Duration::from_secs(STATS_SECONDS),
    );
    let mut containers_timer = tokio::time::interval(Duration::from_secs(CONTAINERS_SECONDS));
    // An engine that hangs takes longer than a round: the missed ones are not made up for.
    containers_timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // The network's devices (step 44): read every 10 minutes, swept hourly.
    let mut devices_timer = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_secs(20),
        Duration::from_secs(DEVICES_SECONDS),
    );
    // Allowed again after a long time off: one read, not one per missed tick.
    devices_timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // System services (step 49d-2): read every 30 seconds, once Bottleship
    // asked this session; one read at a time, beside the loop.
    let mut units_timer = tokio::time::interval(Duration::from_secs(UNITS_SECONDS));
    units_timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let reading_units = std::sync::Arc::new(tokio::sync::Semaphore::new(1));
    let mut state_timer = tokio::time::interval(Duration::from_secs(5));
    let mut heard = std::time::Instant::now();
    // The first CPU reading needs one before it.
    crate::stats::read(&current, &mut cpu, now());

    macro_rules! send {
        ($message:expr) => {{
            let sealed = match channel.seal(&$message) {
                Ok(sealed) => sealed,
                Err(error) => return lost(error.to_string()),
            };
            match tokio::time::timeout(
                Duration::from_secs(10),
                socket.send(Message::Binary(sealed.into())),
            )
            .await
            {
                Ok(Ok(())) => {}
                Ok(Err(error)) => return lost(error.to_string()),
                Err(_) => return lost("Bottleship stopped reading".to_string()),
            }
        }};
    }
    send!(hello);
    let mut known_keys = crate::approve::keys(&settings.data);
    let mut code_ready = paired.qr_shown;
    // What the start file gives Ghostship doesn't change while it runs.
    let by_code = crate::by_code::ready(settings).await;
    send!(allowed_now(
        settings,
        &current.allowed,
        unlocked_until,
        &by_code
    ));
    let mut clock = ghostship_proto::SessionClock::default();
    let own_id = crate::containers::own_id();
    // C6: the log and event alert rules this connection applies (stopped with it).
    // Kept to start them again when what the machine allows changes.
    let mut alert_rules: Option<ghostship_engine::logwatch::Watching> = None;
    let mut alert_rules_sent: Option<ghostship_proto::alerts::WatchRules> = None;
    // Actions run beside the loop (a container's stop can take minutes) and
    // answer through here, so pings and readings keep flowing meanwhile.
    // Update outcomes from an earlier session come through here too.
    let (finished_tx, mut finished) = tokio::sync::mpsc::channel::<FromGhostship>(4);
    crate::away::set_session(Some(finished_tx.clone()));
    let mut self_update_told = false;
    crate::away::heard(&settings.data, now());
    // What happened while away: one summary, kept until Bottleship says it
    // has it; cut down to fit one message (cleared things first, then the
    // oldest updates), or dropped if even that fails. It waits a moment for
    // Bottleship to say whether it reads request ids (its first asks); an
    // older one says nothing.
    let mut ids_wanted = false;
    // One waiting (refused as too soon, or its answer lost) is tried again
    // every few minutes while connected, not only on the next connection.
    let mut away_timer = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_secs(FIRST_AWAY_SECONDS),
        Duration::from_secs(AWAY_RETRY_SECONDS),
    );
    let running = std::sync::Arc::new(tokio::sync::Semaphore::new(ACTIONS_AT_ONCE));
    // C3: at most 6 systemd reloads a minute for stack changes.
    let reloads = std::sync::Arc::new(tokio::sync::Mutex::new(
        ghostship_engine::stacks_deploy::ReloadLimit::default(),
    ));
    // Log reads have places of their own: reading never blocks an action.
    let reading = std::sync::Arc::new(tokio::sync::Semaphore::new(LOGS_AT_ONCE));
    // One inventory at a time (step 51): another asked meanwhile is ignored.
    let gathering = std::sync::Arc::new(tokio::sync::Semaphore::new(1));
    // Stacks are listed one at a time too, with a place of their own:
    // Bottleship asks for them in the same tick as the inventory, so
    // sharing its place answered "busy" every time on a slow engine.
    let listing_stacks = std::sync::Arc::new(tokio::sync::Semaphore::new(1));
    // Host watch (step 51c): one at a time too, and each container asked
    // about privileged mode once.
    let watching_host = std::sync::Arc::new(tokio::sync::Semaphore::new(1));
    let privileged: crate::hostwatch::PrivilegedCache = std::sync::Arc::default();
    // At most one host watch read a minute, whatever Bottleship asks.
    let mut last_host_watch: Option<std::time::Instant> = None;
    // At most one service check answer a minute (step 52): asking never
    // starts a check.
    let mut last_services: Option<std::time::Instant> = None;
    let mut last_lldp: Option<std::time::Instant> = None;
    let mut last_vms: Option<std::time::Instant> = None;
    let mut last_scan: Option<std::time::Instant> = None;
    let mut last_snmp: Option<std::time::Instant> = None;

    // The answer to a request with an id.
    macro_rules! answer {
        ($id:expr, $result:expr) => {{
            let (ok, message) = match $result {
                Ok(done) => (true, done),
                Err(why) => (false, why),
            };
            send!(FromGhostship::Result {
                id: $id,
                ok,
                message
            });
        }};
    }
    // The saved state as it is now, if it is still this pairing.
    macro_rules! state_now {
        () => {
            match Paired::load(&settings.state_file()) {
                Some(now_paired) if now_paired.same_as(paired) => now_paired,
                _ => {
                    let _ = socket.close(None).await;
                    return lost("this machine was unpaired or paired again".to_string());
                }
            }
        };
    }
    // What a new allow list changes, whichever way it was approved.
    macro_rules! apply_allowed {
        () => {{
            if docker.is_none() && wants_docker(&current) {
                docker = crate::containers::connect(&settings.socket).ok();
            }
            // Open consoles were opened under the old list.
            crate::consoles::close_all();
            // The alert rules start again under the new allow list.
            drop(alert_rules.take());
            if let (Some(rules), Some(docker)) = (&alert_rules_sent, docker.clone()) {
                alert_rules = ghostship_engine::logwatch::start(
                    docker,
                    rules,
                    &current.allowed,
                    own_id.clone(),
                    finished_tx.clone(),
                );
            }
        }};
    }

    loop {
        tokio::select! {
            () = crate::host_trial::MOVED.notified() => {
                return lost("this machine's network settings changed".to_string());
            }
            _ = stats_timer.tick() => {
                if on_host.is_none() && current.allows("suricata") {
                    on_host = Some(crate::hostwatch::sees_host_network(docker.as_ref()).await);
                }
                let stats = read_stats(&current, &mut cpu, docker.as_ref(), on_host == Some(true)).await;
                send!(FromGhostship::Stats(stats));
            }
            _ = devices_timer.tick(), if current.allows("devices") => {
                let mut devices = crate::neighbours::read(&settings.proc_dir);
                // Their IPv6 addresses too (step 52, f151).
                crate::neighbours6::add_to(&mut devices);
                // Names only once Bottleship said, this session, that it reads them.
                crate::names::attach_if(&mut devices, names_wanted, kinds_wanted);
                // Too big for one message: cut until it fits.
                let sealed = loop {
                    match channel.seal(&FromGhostship::Devices { at: now(), devices: devices.clone() }) {
                        Ok(sealed) => break Some(sealed),
                        Err(_) if !devices.is_empty() => devices.truncate(devices.len() / 2),
                        Err(_) => break None,
                    }
                };
                if let Some(sealed) = sealed {
                    match tokio::time::timeout(Duration::from_secs(10), socket.send(Message::Binary(sealed.into()))).await {
                        Ok(Ok(())) => {}
                        Ok(Err(error)) => return lost(error.to_string()),
                        Err(_) => return lost("Bottleship stopped reading".to_string()),
                    }
                }
            }
            _ = containers_timer.tick(), if current.allows("containers") => {
                // The socket may have been missing when Ghostship started, or
                // gone since (Podman's socket stopped): every round asks for it
                // again, so it is found as soon as it is back.
                let mut cannot_reach: Option<String> = None;
                if docker.is_none() {
                    match crate::containers::connect(&settings.socket) {
                        Ok(found) => docker = Some(found),
                        Err(why) => cannot_reach = Some(why),
                    }
                }
                {
                    let listed = match &docker {
                        Some(docker) => match crate::containers::list_seen(docker).await {
                            Ok(listed) => {
                                // A quadlet's container goes when its unit stops: the
                                // name it was made from is remembered, so it stays on
                                // its image meanwhile (ghostship_engine::images).
                                if ghostship_engine::images::remember_seen(&settings.data, &listed.quadlets)
                                    && let Some(address) = settings.systemd.clone()
                                {
                                    let data = settings.data.clone();
                                    tokio::spawn(async move {
                                        if let Ok(bus) = crate::systemd::connect(&address).await {
                                            ghostship_engine::images::forget_gone(&data, &bus).await;
                                        }
                                    });
                                }
                                // The same for a protected container's volumes: they
                                // stay its own while it is stopped or made again.
                                ghostship_engine::create::note_protected(docker, &settings.data, &listed.protected, &listed.others).await;
                                Ok(listed.containers)
                            }
                            Err(why) => Err(why),
                        },
                        None => Err(cannot_reach.unwrap_or_default()),
                    };
                    match listed {
                        Ok(mut containers) => {
                            as_listed(&mut containers, &mut pod_names, settings).await;
                            let at = now();
                            let due = match &last_containers {
                                Some((sent_at, sent)) => *sent != containers || at - sent_at >= CONTAINERS_EVERY_SECONDS,
                                None => true,
                            };
                            if due {
                                // A list too big for one message is cut to fit.
                                let mut sent = containers.clone();
                                let sealed = loop {
                                    match channel.seal(&FromGhostship::Containers { at, containers: sent.clone(), problem: None }) {
                                        Ok(sealed) => break Some(sealed),
                                        Err(_) if !sent.is_empty() => sent.truncate(sent.len() / 2),
                                        Err(_) => break None,
                                    }
                                };
                                let Some(sealed) = sealed else { return lost("the container list couldn't be sent".to_string()) };
                                match tokio::time::timeout(Duration::from_secs(10), socket.send(Message::Binary(sealed.into()))).await {
                                    Ok(Ok(())) => {}
                                    Ok(Err(error)) => return lost(error.to_string()),
                                    Err(_) => return lost("Bottleship stopped reading".to_string()),
                                }
                                last_containers = Some((at, containers));
                            }
                            last_problem = None;
                            crate::own_file::solved();
                        }
                        Err(why) => {
                            eprintln!("{}", ghostship_engine::trouble::for_log(&why));
                            // Which Ghostship says it, and whether its file
                            // changed since (#623).
                            let found = crate::own_file::found();
                            let why = ghostship_proto::trouble::with_running(
                                &why,
                                &settings.socket,
                                crate::own_file::running(settings, found).await,
                            );
                            // Say so, sending the last good list so an older
                            // Bottleship doesn't take it for an empty machine.
                            let at = now();
                            let due = match &last_problem {
                                Some((sent_at, sent)) => *sent != why || at - sent_at >= CONTAINERS_EVERY_SECONDS,
                                None => true,
                            };
                            if due {
                                let kept = last_containers.as_ref().map(|(_, list)| list.clone()).unwrap_or_default();
                                let message = FromGhostship::Containers { at, containers: kept, problem: Some(why.chars().take(ghostship_proto::trouble::MAX_PROBLEM).collect()) };
                                if let Ok(sealed) = channel.seal(&message) {
                                    match tokio::time::timeout(Duration::from_secs(10), socket.send(Message::Binary(sealed.into()))).await {
                                        Ok(Ok(())) => {}
                                        Ok(Err(error)) => return lost(error.to_string()),
                                        Err(_) => return lost("Bottleship stopped reading".to_string()),
                                    }
                                }
                                last_problem = Some((at, why));
                            }
                        }
                    }
                }
            }
            _ = units_timer.tick(), if crate::units::due(units_wanted, &current) => {
                if let Ok(place) = std::sync::Arc::clone(&reading_units).try_acquire_owned() {
                    let (finished_tx, settings) = (finished_tx.clone(), current.clone());
                    tokio::spawn(async move {
                        let _place = place;
                        if let Some(units) = crate::units::read_within(&settings).await {
                            let _ = finished_tx.send(FromGhostship::Units { at: now(), units }).await;
                        }
                    });
                }
            }
            () = crate::away::news() => {
                if let Some(summary) = crate::away::summary_to_send(&settings.data, &current.allowed, ids_wanted, now()) {
                    send!(summary);
                }
                away_timer.reset();
            }
            _ = away_timer.tick() => {
                if let Some(summary) = crate::away::summary_to_send(&settings.data, &current.allowed, ids_wanted, now()) {
                    send!(summary);
                }
            }
            _ = state_timer.tick() => {
                // `ghostship unpair` on the host removed the keys, or a new
                // pairing replaced them: this connection ends.
                match crate::config::Paired::load(&settings.state_file()) {
                    None => {
                        let _ = socket.close(None).await;
                        return Ended::Forgotten;
                    }
                    Some(now_paired) if !now_paired.same_as(paired) => {
                        let _ = socket.close(None).await;
                        return lost("this machine was paired again".to_string());
                    }
                    Some(now_paired) => {
                        // `ghostship unlock` or `allow reset` on the host.
                        let allowed = now_paired.allowed(settings);
                        let now_keys = crate::approve::keys(&settings.data);
                        if allowed != current.allowed || now_paired.unlocked_until != unlocked_until || now_keys != known_keys || now_paired.qr_shown != code_ready {
                            code_ready = now_paired.qr_shown;
                            known_keys = now_keys;
                            current.allowed = allowed;
                            if docker.is_none() && wants_docker(&current) {
                                docker = crate::containers::connect(&settings.socket).ok();
                            }
                            unlocked_until = now_paired.unlocked_until;
                            send!(allowed_now(settings, &current.allowed, unlocked_until, &by_code));
                        }
                    }
                }
                // The newest update report, once, when Bottleship keeps them.
                if updates_wanted && current.allowed.iter().any(|word| word == "update")
                    && let Some((number, report)) = crate::update_check::latest()
                        && number != report_sent {
                            report_sent = number;
                            send!(FromGhostship::UpdateReport(report));
                        }
                // Bottleship pings every 45 seconds: two missed, it's gone.
                if heard.elapsed() > Duration::from_secs(120) {
                    let _ = socket.close(None).await;
                    return lost("Bottleship stopped answering".to_string());
                }
            }
            Some(message) = finished.recv() => {
                // Counters read while `snmp` was taken away are not sent.
                if matches!(message, FromGhostship::SnmpCounters(_)) && !current.allows("snmp") {
                    continue;
                }
                // The list an action or a change left behind, cut to fit. It
                // is sent again at the next round: an older Bottleship drops
                // a list that follows another too closely.
                if let FromGhostship::Containers { at, containers, .. } = &message {
                    if !current.allows("containers") {
                        continue;
                    }
                    let mut containers = containers.clone();
                    as_listed(&mut containers, &mut pod_names, settings).await;
                    let mut fits = containers.clone();
                    let sealed = loop {
                        match channel.seal(&FromGhostship::Containers { at: *at, containers: fits.clone(), problem: None }) {
                            Ok(sealed) => break Some(sealed),
                            Err(_) if !fits.is_empty() => fits.truncate(fits.len() / 2),
                            Err(_) => break None,
                        }
                    };
                    let Some(sealed) = sealed else { return lost("the container list couldn't be sent".to_string()) };
                    match tokio::time::timeout(Duration::from_secs(10), socket.send(Message::Binary(sealed.into()))).await {
                        Ok(Ok(())) => {}
                        Ok(Err(error)) => return lost(error.to_string()),
                        Err(_) => return lost("Bottleship stopped reading".to_string()),
                    }
                    // Sent at no time: due again.
                    last_containers = Some((0, containers));
                    continue;
                }
                send!(message);
            }
            message = socket.next() => {
                let bytes = match message {
                    Some(Ok(Message::Binary(bytes))) => bytes,
                    Some(Ok(Message::Close(_))) | None => return lost("Bottleship closed the connection".to_string()),
                    Some(Ok(_)) => continue,
                    Some(Err(error)) => return lost(error.to_string()),
                };
                let request: ToGhostship = match channel.open(&bytes) {
                    Ok(request) => {
                        heard = std::time::Instant::now();
                        crate::away::heard(&settings.data, now());
                        request
                    }
                    // Noise's counters no longer match: start again.
                    Err(error) => return lost(error.to_string()),
                };
                if !clock.is_fresh(&request) {
                    // Held back, or Bottleship's clock jumped: a new session
                    // learns its time again.
                    eprintln!("A request from Bottleship was refused: it was held back more than 2 minutes.");
                    let why = "the request was too old";
                    if let Some(line) = host_log::refused_early(&request, why) {
                        eprintln!("{line}");
                    }
                    if let Some(id) = request.id() {
                        answer!(id, Err::<String, String>(why.to_string()));
                    }
                    let _ = socket.close(None).await;
                    return lost("Bottleship's requests were out of time".to_string());
                }
                // Counted before the journal is looked for, and an update writes
                // its journal before it counts: one of the two sees the other.
                let changing = crate::self_update::host::changes(&request)
                    .then(crate::self_update::host::Changing::start);
                if changing.is_some()
                    && crate::self_update::open(&settings.data)
                    && let Some(id) = request.id()
                {
                    let why = "Ghostship is being updated: try again in a moment";
                    if let Some(line) = host_log::refused_early(&request, why) {
                        eprintln!("{line}");
                    }
                    answer!(id, Err::<String, String>(why.to_string()));
                    continue;
                }
                match request {
                    ToGhostship::Ping(_) => {}
                    ToGhostship::ServicesAsk(asked) => {
                        if last_services.is_some_and(|at| at.elapsed() < Duration::from_secs(60))
                            || !crate::services::allowed_now(settings)
                        {
                            continue;
                        }
                        last_services = Some(std::time::Instant::now());
                        send!(FromGhostship::Services(crate::services::report(
                            asked.id,
                            now(),
                            greetings_wanted,
                            identify_wanted && current.allows("identify"),
                            certs_wanted,
                        )));
                    }
                    ToGhostship::LldpAsk(asked) => {
                        // At most once a minute, and only with the host's word.
                        if last_lldp.is_some_and(|at| at.elapsed() < Duration::from_secs(60))
                            || !crate::lldp::allowed(&current)
                        {
                            continue;
                        }
                        last_lldp = Some(std::time::Instant::now());
                        let heard = tokio::task::spawn_blocking(crate::lldp::read)
                            .await
                            .ok()
                            .flatten();
                        // lldpd not there or not understood: no answer.
                        if let Some(neighbours) = heard {
                            send!(FromGhostship::Lldp(ghostship_proto::lldp::LldpReport {
                                id: asked.id,
                                at: now(),
                                neighbours,
                            }));
                        }
                    }
                    ToGhostship::VmsAsk(asked) => {
                        // S4: at most once a minute, and only with the host's word.
                        if last_vms.is_some_and(|at| at.elapsed() < Duration::from_secs(60))
                            || !crate::vms::allowed(&current)
                        {
                            continue;
                        }
                        last_vms = Some(std::time::Instant::now());
                        let listed = tokio::task::spawn_blocking(crate::vms::read)
                            .await
                            .ok()
                            .flatten();
                        // No libvirt socket, or no answer: nothing is sent, so
                        // what Bottleship knows stays.
                        if let Some(vms) = listed {
                            send!(FromGhostship::Vms(ghostship_proto::vms::VmsReport {
                                id: asked.id,
                                at: now(),
                                vms,
                            }));
                        }
                    }
                    ToGhostship::ScanAsk(asked) => {
                        // Scanopy port, P3 Scan: the sweeps' state, at most
                        // every 3 seconds; "Scan now" only as the host's own
                        // `sweep` and subnets allow (`crate::scans::ask`, one
                        // run at a time, a minute apart). A start is always
                        // answered: the page's own state asks came just before
                        // it and swallowed it (live run, 12-18).
                        if !asked.start && last_scan.is_some_and(|at| at.elapsed() < Duration::from_secs(3)) {
                            continue;
                        }
                        last_scan = Some(std::time::Instant::now());
                        let sweeps = current.allows("sweep") && !settings.subnets.is_empty();
                        let full = asked.full && crate::services::allowed_now(settings);
        let started = asked.start && crate::scans::ask(sweeps, full);
                        send!(FromGhostship::Scan(crate::scans::report(asked.id, now(), started, settings.sweep_every)));
                    }
                    ToGhostship::SnmpAsk(asked) => {
                        // S2: at most once a minute, only with the host's word,
                        // and only the switches the host listed.
                        if last_snmp.is_some_and(|at| at.elapsed() < Duration::from_secs(60))
                            || !current.allows("snmp")
                            || settings.snmp.is_empty()
                        {
                            continue;
                        }
                        last_snmp = Some(std::time::Instant::now());
                        let read = crate::snmp::read_all(&settings.snmp).await;
                        // Switches that answered, and why the others didn't (S6).
                        // What Bottleship knows of a silent switch stays.
                        if !read.switches.is_empty() || !read.problems.is_empty() {
                            send!(FromGhostship::Snmp(ghostship_proto::snmp::SnmpReport {
                                id: asked.id,
                                at: now(),
                                switches: read.switches,
                                problems: read.problems,
                            }));
                        }
                    }
                    ToGhostship::SnmpCountersAsk(asked) => {
                        // Only with the host's word and the switches the host
                        // listed; how often is decided in `count_all`, not by
                        // who asks.
                        if !current.allows("snmp") || settings.snmp.is_empty() {
                            continue;
                        }
                        // Beside this loop: a slow switch must not hold up a
                        // console, a container's logs or a restart.
                        let (finished_tx, targets) = (finished_tx.clone(), settings.snmp.clone());
                        tokio::spawn(async move {
                            if let Some(switches) = crate::snmp::count_all(&targets).await
                                && !switches.is_empty()
                            {
                                let _ = finished_tx.send(FromGhostship::SnmpCounters(ghostship_proto::snmp::SnmpCounters {
                                    id: asked.id,
                                    at: now(),
                                    switches,
                                })).await;
                            }
                        });
                    }
                    ToGhostship::Wake(asked) => {
                        let allowed = state_now!().allowed(settings);
                        if !allowed.iter().any(|word| word == "wake") {
                            answer!(asked.id, Err::<String, String>("this machine doesn't allow \"wake\"".to_string()));
                            continue;
                        }
                        let woke = crate::wake::wake(&settings.subnets, &asked.mac, now()).await;
                        answer!(asked.id, woke);
                    }
                    ToGhostship::WatchRules(rules) => {
                        // Decided from what the machine allows now; the old rules stop first.
                        drop(alert_rules.take());
                        let allowed = state_now!().allowed(settings);
                        if docker.is_none() {
                            docker = crate::containers::connect(&settings.socket).ok();
                        }
                        if let Some(docker) = docker.clone() {
                            alert_rules = ghostship_engine::logwatch::start(docker, &rules, &allowed, own_id.clone(), finished_tx.clone());
                        }
                        alert_rules_sent = Some(rules.clone());
                        eprintln!(
                            "Bottleship sent {} log, {} event and {} usage alert rules: {}",
                            rules.logs.len(),
                            rules.events.len(),
                            rules.metrics.len(),
                            if alert_rules.is_some() { "watching" } else { "nothing this machine allows to watch" }
                        );
                    }
                    ToGhostship::NamesWanted(_) => names_wanted = true,
                    ToGhostship::KindsWanted(_) => kinds_wanted = true,
                    ToGhostship::GreetingsWanted(_) => greetings_wanted = true,
                    ToGhostship::CertsWanted(_) => certs_wanted = true,
                    ToGhostship::IdentifyWanted(_) => identify_wanted = true,
                    ToGhostship::UnitsWanted(_) => units_wanted = true,
                    ToGhostship::TerminalOpen(asked) => {
                        // C5 Task 8: decided from the saved state as it is
                        // now; opening waits on the engine beside the loop.
                        let id = asked.id;
                        let allowed = state_now!().allowed(settings);
                        if !allowed.iter().any(|word| word == ghostship_proto::terminal::WORD) {
                            answer!(id, Err::<String, String>("this machine doesn't allow \"console\"".to_string()));
                            continue;
                        }
                        if docker.is_none() {
                            docker = crate::containers::connect(&settings.socket).ok();
                        }
                        let Some(docker) = docker.clone() else {
                            answer!(id, Err::<String, String>("this machine's container socket isn't available".to_string()));
                            continue;
                        };
                        let (finished_tx, own_id) = (finished_tx.clone(), own_id.clone());
                        tokio::spawn(async move {
                            let opening = crate::consoles::open(&docker, &allowed, &own_id, asked);
                            let opened = tokio::time::timeout(Duration::from_secs(30), opening)
                                .await
                                .unwrap_or_else(|_| Err("the container engine didn't answer in time".to_string()));
                            let (ok, message) = match opened {
                                Ok(message) => (true, message),
                                Err(message) => (false, message),
                            };
                            let _ = finished_tx.send(FromGhostship::Result { id, ok, message }).await;
                        });
                    }
                    ToGhostship::TerminalInput(typed) => crate::consoles::input(&typed),
                    ToGhostship::TerminalResize(resize) => {
                        crate::consoles::resize(&resize.session, resize.rows, resize.cols);
                    }
                    ToGhostship::TerminalClose(close) => crate::consoles::close(&close.session),
                    ToGhostship::SelfUpdateAsk(_) => {
                        if !self_update_told {
                            self_update_told = true;
                            tokio::spawn(crate::self_update::host::tell(current.clone(), finished_tx.clone()));
                        }
                    }
                    ToGhostship::SelfUpdate(asked) => {
                        // Beside the loop: the engine may be slow.
                        let (finished_tx, settings) = (finished_tx.clone(), current.clone());
                        tokio::spawn(async move {
                            let refused = crate::self_update::host::request(&settings, &asked).await;
                            let _ = finished_tx.send(FromGhostship::SelfUpdateAnswer { id: asked.id, refused }).await;
                        });
                    }
                    ToGhostship::SelfUpdateKept(kept) => crate::self_update::kept(&settings.data, kept.run),
                    ToGhostship::ProgressAsk(_) => {
                        crate::away::want_progress(finished_tx.clone());
                    }
                    ToGhostship::UpdatesWanted(_) => {
                        updates_wanted = true;
                        // The newest report goes out at the next tick.
                        report_sent = 0;
                    }
                    ToGhostship::RegistriesWanted(_) => {
                        let allowed = state_now!().allowed(settings);
                        if allowed.iter().any(|word| word == "registries") {
                            send!(crate::registries::report(&current, now()));
                        }
                    }
                    ToGhostship::RegistryLogin(asked) => {
                        let allowed = state_now!().allowed(settings);
                        if !allowed.iter().any(|word| word == "registries") {
                            answer!(asked.id, Err::<String, String>("this machine doesn't allow \"registries\"".to_string()));
                            continue;
                        }
                        // Like the allow list: only within the minutes a code
                        // from the authenticator opened.
                        if !state_now!().unlocked(now()) {
                            answer!(asked.id, Err::<String, String>(crate::config::LOCKED.to_string()));
                            continue;
                        }
                        let (finished_tx, settings) = (finished_tx.clone(), current.clone());
                        tokio::spawn(async move {
                            let _changing = changing;
                            let done = crate::registries::login(&settings, &asked, now()).await;
                            let (ok, message) = match done {
                                Ok(said) => (true, said),
                                Err(why) => (false, why),
                            };
                            let _ = finished_tx.send(FromGhostship::Result { id: asked.id, ok, message }).await;
                            let _ = finished_tx.send(crate::registries::report(&settings, now())).await;
                        });
                    }
                    ToGhostship::RegistryForget(asked) => {
                        let allowed = state_now!().allowed(settings);
                        if !allowed.iter().any(|word| word == "registries") {
                            answer!(asked.id, Err::<String, String>("this machine doesn't allow \"registries\"".to_string()));
                            continue;
                        }
                        // Like the allow list: only within the minutes a code
                        // from the authenticator opened.
                        if !state_now!().unlocked(now()) {
                            answer!(asked.id, Err::<String, String>(crate::config::LOCKED.to_string()));
                            continue;
                        }
                        answer!(asked.id, crate::registries::forget(&current, &asked.registry));
                        send!(crate::registries::report(&current, now()));
                    }
                    ToGhostship::OwnFile(asked) => {
                        // Only about itself, so no allow word: beside the
                        // loop, as the engine may be slow.
                        let (finished_tx, own_id, settings) = (finished_tx.clone(), own_id.clone(), current.clone());
                        tokio::spawn(async move {
                            let file = Box::new(crate::own_file::started_with(&settings, &own_id).await);
                            let _ = finished_tx.send(FromGhostship::OwnFile { id: asked.id, file }).await;
                        });
                    }
                    ToGhostship::CheckUpdates(asked) => {
                        let allowed = state_now!().allowed(settings);
                        if !allowed.iter().any(|word| word == "update") {
                            answer!(asked.id, Err::<String, String>("this machine doesn't allow \"update\"".to_string()));
                            continue;
                        }
                        if let Err(why) = crate::update_check::take_turn(now()) {
                            answer!(asked.id, Err::<String, String>(why));
                            continue;
                        }
                        if docker.is_none() {
                            docker = crate::containers::connect(&settings.socket).ok();
                        }
                        let Some(docker) = docker.clone() else {
                            answer!(asked.id, Err::<String, String>("this machine's container socket isn't available".to_string()));
                            continue;
                        };
                        let settings = current.clone();
                        tokio::spawn(async move {
                            crate::update_check::check_and_keep(&docker, &settings).await;
                        });
                        answer!(asked.id, Ok::<String, String>("checking for newer images".to_string()));
                    }
                    ToGhostship::ContainersNow(asked) => {
                        let allowed = state_now!().allowed(settings);
                        if !allowed.iter().any(|word| word == "containers") {
                            answer!(asked.id, Err::<String, String>("this machine doesn't allow \"containers\"".to_string()));
                            continue;
                        }
                        // Look for the socket again, say why if it still can't be
                        // read, and send the list even if it hasn't changed.
                        docker = None;
                        last_problem = None;
                        if let Some((sent_at, _)) = last_containers.as_mut() {
                            *sent_at = 0;
                        }
                        containers_timer.reset_immediately();
                        answer!(asked.id, Ok::<String, String>("reading the containers again".to_string()));
                    }
                    asked @ (ToGhostship::Inspect(_)
                    | ToGhostship::RawInspect(_)
                    | ToGhostship::Processes(_)
                    | ToGhostship::Reveal(_)
                    | ToGhostship::PodCreate(_)
                    | ToGhostship::ContainerStats(_)
                    | ToGhostship::Storage(_)
                    | ToGhostship::Prune(_)
                    | ToGhostship::LogsRange(_)
                    | ToGhostship::Pods(_)
                    | ToGhostship::PodAction(_)
                    | ToGhostship::ContainerChange(_)
                    | ToGhostship::EngineInfo(_)
                    | ToGhostship::StorageCreate(_)
                    | ToGhostship::Events(_)) => {
                        // C1 and C5: decided from the saved state as it is
                        // now, worked out beside the loop, one or two at a
                        // time (they share the log readers' places).
                        let Some(id) = asked.id() else { continue };
                        let allowed = state_now!().allowed(settings);
                        if docker.is_none() {
                            docker = crate::containers::connect(&settings.socket).ok();
                        }
                        let Some(docker) = docker.clone() else {
                            let why = "this machine's container socket isn't available";
                            if let Some(line) = host_log::refused_early(&asked, why) {
                                eprintln!("{line}");
                            }
                            answer!(id, Err::<String, String>(why.to_string()));
                            continue;
                        };
                        let Ok(place) = std::sync::Arc::clone(&reading).try_acquire_owned() else {
                            let why = "this machine is busy reading its containers: try again shortly";
                            if let Some(line) = host_log::refused_early(&asked, why) {
                                eprintln!("{line}");
                            }
                            answer!(id, Err::<String, String>(why.to_string()));
                            continue;
                        };
                        let (finished_tx, own_id, settings) = (finished_tx.clone(), own_id.clone(), current.clone());
                        let changes = matches!(asked, ToGhostship::ContainerChange(_)) && allowed.iter().any(|word| word == "containers");
                        tokio::spawn(async move {
                            let _changing = changing;
                            let _place = place;
                            let showing = host_log::reveal_asked(&asked);
                            let work = crate::engine_answers::answer(&docker, &settings, &allowed, &own_id, asked);
                            let answers = tokio::time::timeout(Duration::from_secs(crate::engine_answers::TIME_LIMIT_SECONDS), work)
                                .await
                                .unwrap_or_else(|_| vec![FromGhostship::Result { id, ok: false, message: "the container engine didn't answer in time".to_string() }]);
                            if let Some(what) = &showing {
                                eprintln!("{}", host_log::reveal_done(what, &answers));
                            }
                            if changes && let Some(list) = list_after_change(&docker).await {
                                let _ = finished_tx.send(list).await;
                            }
                            for answer in answers {
                                if finished_tx.send(answer).await.is_err() {
                                    break;
                                }
                            }
                        });
                    }
                    ToGhostship::UnitAction(asked) => {
                        // Decided here, from the saved state as it is now.
                        let allowed = state_now!().allowed(settings);
                        if let Some(why) = crate::units::refusal(settings, &allowed, &asked.unit) {
                            eprintln!("Bottleship asked to {} {}: refused ({why})", asked.action.word(), shown(&asked.unit));
                            answer!(asked.id, Err::<String, String>(why));
                            continue;
                        }
                        let Ok(place) = std::sync::Arc::clone(&running).try_acquire_owned() else {
                            answer!(asked.id, Err::<String, String>("this machine is busy with other actions: try again shortly".to_string()));
                            continue;
                        };
                        let (finished_tx, settings) = (finished_tx.clone(), settings.clone());
                        // Read again after, so the page shows the new state at once.
                        let reread = units_wanted && allowed.iter().any(|word| word == "units");
                        tokio::spawn(async move {
                            let _changing = changing;
                            let _place = place;
                            let result = tokio::time::timeout(
                                Duration::from_secs(ACTION_SECONDS),
                                crate::units::act(&settings, &allowed, asked.action, &asked.unit),
                            )
                            .await
                            .unwrap_or_else(|_| Err("systemd didn't finish in time: it may still be doing it".to_string()));
                            eprintln!("Bottleship asked to {} {}: {}", asked.action.word(), shown(&asked.unit), match &result { Ok(_) => "done".to_string(), Err(why) => format!("refused ({why})") });
                            let (ok, message) = match result {
                                Ok(done) => (true, done),
                                Err(why) => (false, why),
                            };
                            let _ = finished_tx.send(FromGhostship::Result { id: asked.id, ok, message }).await;
                            if reread {
                                let mut now_settings = settings.clone();
                                now_settings.allowed = allowed;
                                if let Some(units) = crate::units::read_within(&now_settings).await {
                                    let _ = finished_tx.send(FromGhostship::Units { at: now(), units }).await;
                                }
                            }
                        });
                    }
                    // Step 50: this Bottleship knows Suricata's messages;
                    // Suricata's lines held back from a summary go now.
                    // C3: the stacks list, with "containers"; never any text.
                    ToGhostship::StacksAsk(asked) => {
                        let allowed = state_now!().allowed(settings);
                        if !allowed.iter().any(|word| word == "containers") {
                            answer!(asked.id, Err::<String, String>("this machine doesn't allow \"containers\"".to_string()));
                            continue;
                        }
                        if docker.is_none() {
                            docker = crate::containers::connect(&settings.socket).ok();
                        }
                        let Ok(place) = std::sync::Arc::clone(&listing_stacks).try_acquire_owned() else {
                            answer!(asked.id, Err::<String, String>("busy reading this machine; try again in a moment".to_string()));
                            continue;
                        };
                        let (finished_tx, settings, docker) = (finished_tx.clone(), current.clone(), docker.clone());
                        tokio::spawn(async move {
                            let _place = place;
                            let (engine, selinux, stacks, cut) = match tokio::time::timeout(
                                Duration::from_secs(INVENTORY_SECONDS),
                                crate::stacks::summaries(&settings, &allowed, docker.as_ref()),
                            )
                            .await
                            {
                                Ok(found) => found,
                                Err(_) => {
                                    eprintln!("The stacks took too long to read.");
                                    (ghostship_proto::stacks::Engine::Unknown, None, Vec::new(), true)
                                }
                            };
                            for mut page in ghostship_proto::stacks::stacks_pages(asked.id, now(), engine, selinux, stacks, cut) {
                                page.bind_roots.clone_from(&settings.stack_bind_roots);
                                if finished_tx.send(FromGhostship::Stacks(page)).await.is_err() {
                                    return;
                                }
                            }
                        });
                    }
                    // A stack's files in full: only with "stack_read", which
                    // only the host's own GHOSTSHIP_ALLOW can give.
                    ToGhostship::StackRead(asked) => {
                        let allowed = state_now!().allowed(settings);
                        match crate::stacks::read(&current, &allowed, &asked.place) {
                            Ok(files) => {
                                for page in ghostship_proto::stacks::files_pages(asked.id, files) {
                                    send!(FromGhostship::StackFiles(page));
                                }
                            }
                            Err(why) => answer!(asked.id, Err::<String, String>(why)),
                        }
                    }
                    // Writing and acting on a stack: one at a time with the
                    // actions, checked against the allow list as it is now.
                    asked @ (ToGhostship::StackWrite(_) | ToGhostship::StackAct(_)) => {
                        let id = asked.id().unwrap_or(0);
                        let allowed = state_now!().allowed(settings);
                        let place = std::sync::Arc::clone(&running).try_acquire_owned().ok().filter(|_| !crate::winding_down::GATE.closed());
                        let Some(place) = place else {
                            let why = if crate::winding_down::GATE.closed() {
                                crate::winding_down::STOPPING
                            } else {
                                crate::stack_change::BUSY
                            };
                            if let Some(line) = host_log::refused_early(&asked, why) {
                                eprintln!("{line}");
                            }
                            send!(FromGhostship::StackDone(ghostship_proto::stacks::StackDone {
                                id,
                                ok: false,
                                message: why.to_string(),
                                watched: Vec::new(),
                                summary: None,
                                output: Vec::new(),
                            }));
                            continue;
                        };
                        if docker.is_none() && allowed.iter().any(|word| word == "containers") {
                            docker = crate::containers::connect(&settings.socket).ok();
                        }
                        let (finished_tx, settings, reloads, docker) =
                            (finished_tx.clone(), current.clone(), std::sync::Arc::clone(&reloads), docker.clone());
                        let work = crate::winding_down::GATE.begin();
                        tokio::spawn(async move {
                            let _changing = changing;
                            let (_place, _work) = (place, work);
                            let name = match &asked {
                                ToGhostship::StackWrite(write) => write.place.name.clone(),
                                ToGhostship::StackAct(act) => act.place.name.clone(),
                                _ => String::new(),
                            };
                            let telling = crate::progress::Telling::start(&name, true);
                            // For the host's own log, taken before the request is used up.
                            let what = host_log::stack_asked(&asked).unwrap_or_default();
                            // A deploy may first download what the host lacks.
                            let fetching = match &asked {
                                ToGhostship::StackWrite(write) if write.deploy => ghostship_proto::stacks::PRE_PULL_SECONDS,
                                ToGhostship::StackAct(act) if act.action.may_download() => ghostship_proto::stacks::PRE_PULL_SECONDS,
                                _ => 0,
                            };
                            let failed = |why: &str| ghostship_proto::stacks::StackDone {
                                id,
                                ok: false,
                                message: why.to_string(),
                                watched: Vec::new(),
                                summary: None,
                                output: Vec::new(),
                            };
                            let changing = tokio::time::timeout(
                                Duration::from_secs(crate::stack_change::STACK_SECONDS + fetching),
                                crate::stack_change::handle(&settings, &allowed, rootless, &reloads, docker.as_ref(), asked, &telling.tracker),
                            );
                            eprintln!("{}", host_log::stack_started(&what));
                            let answer = tokio::select! {
                                answer = changing => Some(answer.unwrap_or_else(|_| failed(crate::stack_change::TOOK_TOO_LONG))),
                                () = crate::winding_down::GATE.late() => None,
                            };
                            match answer {
                                Some(answer) => {
                                    eprintln!("{}", host_log::stack_done(&what, &answer));
                                    telling.end().await;
                                    let _ = finished_tx.send(FromGhostship::StackDone(answer)).await;
                                }
                                // Cut short: the answer goes first, there is little time left.
                                None => {
                                    let answer = failed(crate::winding_down::CUT_SHORT);
                                    eprintln!("{}", host_log::stack_done(&what, &answer));
                                    let _ = finished_tx.send(FromGhostship::StackDone(answer)).await;
                                    telling.end().await;
                                }
                            }
                        });
                    }
                    ToGhostship::HostLive(asked) => {
                        // The 1 minute view (read apart from the stored
                        // readings, which it never touches). Only the host's
                        // own `stats` setting allows it.
                        if !state_now!().allowed(settings).iter().any(|word| word == "stats") {
                            answer!(asked.id, Err::<String, String>("this machine doesn't allow \"stats\"".to_string()));
                            continue;
                        }
                        let (finished_tx, settings) = (finished_tx.clone(), current.clone());
                        // Container use is read apart (its own round, every
                        // few seconds, never waited for), only with `containers` allowed.
                        if settings.allows("containers") && docker.is_none() {
                            docker = crate::containers::connect(&settings.socket).ok();
                        }
                        let containers_docker = settings.allows("containers").then(|| docker.clone()).flatten();
                        tokio::spawn(async move {
                            let id = asked.id;
                            let read = tokio::task::spawn_blocking(move || {
                                crate::host_live::answer(&settings, crate::host_live::now_ms())
                            })
                            .await;
                            if let Ok(mut live) = read {
                                if let Some(docker) = containers_docker {
                                    let round = crate::usage::live_without_waiting(&docker);
                                    live.stats.container_usage = round.usage;
                                    live.containers_every = round.every;
                                    live.containers_at_ms = round.at_ms;
                                }
                                let _ = finished_tx.send(FromGhostship::HostLive { id, live }).await;
                            }
                        });
                    }
                    ToGhostship::System(asked) => {
                        // The host itself: decided from the saved state as it
                        // is now, worked out beside the loop, a few at a time.
                        let allowed = state_now!().allowed(settings);
                        let word = asked.ask.word();
                        if !allowed.iter().any(|given| given == word) {
                            answer!(asked.id, Err::<String, String>(format!("this machine doesn't allow \"{word}\"")));
                            continue;
                        }
                        let Ok(place) = std::sync::Arc::clone(&reading).try_acquire_owned() else {
                            answer!(asked.id, Err::<String, String>("this machine is busy reading: try again shortly".to_string()));
                            continue;
                        };
                        let (finished_tx, settings) = (finished_tx.clone(), current.clone());
                        tokio::spawn(async move {
                            let _place = place;
                            let _ = finished_tx.send(crate::system::answer(settings, asked, now()).await).await;
                        });
                    }
                    ToGhostship::SystemChange(asked) => {
                        // Its own word and its own code, each time.
                        let mut state = state_now!();
                        let allowed = state.allowed(settings);
                        let missing = asked.change.words().into_iter().find(|word| !allowed.iter().any(|given| given == word));
                        if let Some(word) = missing {
                            answer!(asked.id, Err::<String, String>(format!("this machine doesn't allow \"{word}\"")));
                            continue;
                        }
                        let what = asked.change.log();
                        // Before the code: it isn't used up for nothing.
                        if crate::winding_down::GATE.closed() {
                            answer!(asked.id, Err::<String, String>(crate::winding_down::STOPPING.to_string()));
                            continue;
                        }
                        let Ok(place) = std::sync::Arc::clone(&running).try_acquire_owned() else {
                            answer!(asked.id, Err::<String, String>("this machine is busy with other actions: try again shortly".to_string()));
                            continue;
                        };
                        if asked.change.needs_code() {
                            let right = state.code_for_one(&asked.code, now()).map_err(str::to_string);
                            if let Err(error) = state.save(&settings.state_file()) {
                                return lost(format!("the state couldn't be saved: {error}"));
                            }
                            if let Err(why) = right {
                                eprintln!("Bottleship asked to {}: refused ({why})", shown(&what));
                                answer!(asked.id, Err::<String, String>(why));
                                continue;
                            }
                        }
                        let (finished_tx, settings) = (finished_tx.clone(), settings.clone());
                        let work = crate::winding_down::GATE.begin();
                        tokio::spawn(async move {
                            let _changing = changing;
                            let (_place, _work) = (place, work);
                            let result = tokio::select! {
                                result = crate::host_change::act(&settings, asked.change) => result,
                                () = crate::winding_down::GATE.late() => Err(crate::winding_down::CUT_SHORT.to_string()),
                            };
                            eprintln!("Bottleship asked to {}: {}", shown(&what), match &result {
                                Ok(_) => "done".to_string(),
                                Err(why) if why == crate::winding_down::CUT_SHORT => format!("cut short ({why})"),
                                Err(why) => format!("refused ({why})"),
                            });
                            let (ok, message) = match result {
                                Ok(done) => (true, done),
                                Err(why) => (false, why),
                            };
                            let _ = finished_tx.send(FromGhostship::Result { id: asked.id, ok, message }).await;
                        });
                    }
                    ToGhostship::SecurityWanted(_) => {
                        crate::away::want_security();
                        if let Some(summary) = crate::away::summary_to_send(&settings.data, &current.allowed, ids_wanted, now()) {
                            send!(summary);
                        }
                    }
                    ToGhostship::HostWatch(asked) => {
                        // This Bottleship knows host watch: its away lines,
                        // held back till now, go too (#73).
                        if !crate::away::host_watch_wanted() {
                            crate::away::want_host_watch();
                            if let Some(summary) = crate::away::summary_to_send(&settings.data, &current.allowed, ids_wanted, now()) {
                                send!(summary);
                            }
                        }
                        // Refused if not allowed, before anything is read.
                        if !current.allows("hostwatch") {
                            answer!(asked.id, Err::<String, String>("this machine doesn't allow \"hostwatch\"".to_string()));
                            continue;
                        }
                        if last_host_watch.is_some_and(|at| at.elapsed() < Duration::from_secs(60)) {
                            continue;
                        }
                        let Ok(place) = std::sync::Arc::clone(&watching_host).try_acquire_owned() else {
                            continue;
                        };
                        last_host_watch = Some(std::time::Instant::now());
                        if docker.is_none() {
                            docker = crate::containers::connect(&settings.socket).ok();
                        }
                        let (docker, finished_tx, settings, privileged) =
                            (docker.clone(), finished_tx.clone(), settings.clone(), privileged.clone());
                        tokio::spawn(async move {
                            let _place = place;
                            let made = tokio::time::timeout(
                                Duration::from_secs(INVENTORY_SECONDS),
                                crate::hostwatch::report(docker.as_ref(), &settings, asked.id, now(), &privileged),
                            )
                            .await;
                            match made {
                                Ok(report) => {
                                    // What Bottleship got: the baseline while it's away (#73).
                                    crate::hostwatch::remember_sent(&settings.data, &report);
                                    let _ = finished_tx.send(FromGhostship::HostWatch(report)).await;
                                }
                                Err(_) => eprintln!("Host watch took too long to read the machine."),
                            }
                        });
                    }
                    ToGhostship::Inventory(asked) => {
                        // Step 51: gathered beside the loop, its pages sent
                        // through here; empty without "containers".
                        let allowed = state_now!().allowed(settings);
                        if docker.is_none() && allowed.iter().any(|word| word == "containers") {
                            docker = crate::containers::connect(&settings.socket).ok();
                        }
                        let docker = docker.clone().filter(|_| allowed.iter().any(|word| word == "containers"));
                        let Ok(place) = std::sync::Arc::clone(&gathering).try_acquire_owned() else {
                            continue;
                        };
                        let (finished_tx, settings) = (finished_tx.clone(), settings.clone());
                        tokio::spawn(async move {
                            let _place = place;
                            let empty = || (vec![
                                ghostship_proto::inventory::InventoryPart::Containers(Vec::new()),
                                ghostship_proto::inventory::InventoryPart::Images(Vec::new()),
                                ghostship_proto::inventory::InventoryPart::Networks(Vec::new()),
                                ghostship_proto::inventory::InventoryPart::Quadlets(Vec::new()),
                            ], false);
                            let (parts, cut) = match &docker {
                                Some(docker) => tokio::time::timeout(
                                    Duration::from_secs(INVENTORY_SECONDS),
                                    crate::inventory::gather(docker, &settings),
                                )
                                .await
                                .unwrap_or_else(|_| {
                                    eprintln!("The container map's details took too long to gather.");
                                    empty()
                                }),
                                None => empty(),
                            };
                            for page in ghostship_proto::inventory::pages(asked.id, now(), parts, cut) {
                                if finished_tx.send(FromGhostship::Inventory(page)).await.is_err() {
                                    return;
                                }
                            }
                        });
                    }
                    ToGhostship::AwayKept(kept) => crate::away::kept(&settings.data, kept.id),
                    ToGhostship::UpdateIds(_) => {
                        ids_wanted = true;
                        if let Some(summary) = crate::away::summary_to_send(&settings.data, &current.allowed, ids_wanted, now()) {
                            send!(summary);
                        }
                        away_timer.reset();
                    }
                    ToGhostship::Watch(watch) => {
                        let allowed = state_now!().allowed(settings);
                        match crate::watch::set(&settings.data, &allowed, &watch) {
                            Ok(()) if watch.to.is_empty() => eprintln!("This machine no longer watches Bottleship."),
                            Ok(()) => eprintln!("This machine watches Bottleship: it tells the owner if Bottleship stops answering."),
                            Err(why) => eprintln!("Bottleship's watcher settings were refused: {why}"),
                        }
                    }
                    asked @ (ToGhostship::ContainerCreate(_) | ToGhostship::Recreate(_)) => {
                        // C5 Task 4: like an update, answered once it starts
                        // and run to its end; the outcome follows as Updated.
                        let Some(id) = asked.id() else { continue };
                        let allowed = state_now!().allowed(settings);
                        if !allowed.iter().any(|word| word == ghostship_proto::create::WORD) {
                            answer!(id, Err::<String, String>(format!("this machine doesn't allow \"{}\"", ghostship_proto::create::WORD)));
                            continue;
                        }
                        if crate::winding_down::GATE.closed() {
                            answer!(id, Err::<String, String>(crate::winding_down::STOPPING.to_string()));
                            continue;
                        }
                        if docker.is_none() {
                            docker = crate::containers::connect(&settings.socket).ok();
                        }
                        let Some(docker) = docker.clone() else {
                            answer!(id, Err::<String, String>("this machine's container socket isn't available".to_string()));
                            continue;
                        };
                        let Ok(place) = std::sync::Arc::clone(&running).try_acquire_owned() else {
                            answer!(id, Err::<String, String>("this machine is busy with other actions: try again shortly".to_string()));
                            continue;
                        };
                        let (finished_tx, own_id, current_settings) = (finished_tx.clone(), own_id.clone(), settings.clone());
                        // Making one again has a journal; adding one has none.
                        let work = matches!(asked, ToGhostship::ContainerCreate(_)).then(|| crate::winding_down::GATE.begin());
                        tokio::spawn(async move {
                            let _changing = changing;
                            let (_place, _work) = (place, work);
                            let data = current_settings.data.clone();
                            let (name, started) = match &asked {
                                ToGhostship::ContainerCreate(made) => (
                                    made.spec.name.clone(),
                                    if made.replace {
                                        // Judged on the finished container.
                                        ghostship_proto::create::shape_refusal(&made.spec, &allowed)
                                    } else {
                                        ghostship_proto::create::refusal(&made.spec, &allowed, &current_settings.stack_bind_roots)
                                            // No folder it mounts is reached through a link.
                                            .or_else(|| crate::stack_change::folder_link(made.spec.binds.iter().map(|bind| bind.source.as_str()), &allowed, &current_settings.stack_bind_roots))
                                    },
                                ),
                                ToGhostship::Recreate(again) => (again.container.clone(), None),
                                _ => return,
                            };
                            if let Some(why) = started {
                                let _ = finished_tx.send(FromGhostship::Result { id, ok: false, message: why }).await;
                                return;
                            }
                            // An Edit that downloads nothing is judged before it
                            // is called under way, so that a refusal comes
                            // back to the filled-in form.
                            let judged_first = matches!(&asked, ToGhostship::ContainerCreate(made) if made.replace && !made.spec.pull);
                            // One that replaces a container is told of even if a
                            // restart cuts it short.
                            let replaces = !matches!(&asked, ToGhostship::ContainerCreate(made) if !made.replace);
                            let making_said = format!("making {name}: this can take a few minutes; the outcome goes in the activity log");
                            if !judged_first {
                                if replaces {
                                    crate::away::note_running(&data, id, &name);
                                }
                                let _ = finished_tx.send(FromGhostship::Result { id, ok: true, message: making_said.clone() }).await;
                            }
                            // Set by a "Recreate" or Edit that left the container behind.
                            let mut keeps_mark = false;
                            let (outcome, message) = match asked {
                                ToGhostship::ContainerCreate(made) => {
                                    let login = |image: &str| crate::registries::docker_login_for(&current_settings, image);
                                    let before = running_image(&docker, &made.spec.name).await;
                                    let held = held(&docker, made.spec.pull.then_some(&made.spec.image)).await;
                                    let walk = |folder: &str| crate::stack_change::folder_link(std::iter::once(folder), &allowed, &current_settings.stack_bind_roots);
                                    let (ready, mut waiting) = tokio::sync::oneshot::channel::<()>();
                                    let ready = std::sync::Mutex::new(Some(ready));
                                    let passed = || {
                                        if let Some(ready) = ready.lock().ok().and_then(|mut ready| ready.take()) {
                                            let _ = ready.send(());
                                        }
                                    };
                                    let own = crate::own_data::read(&current_settings, Some(&docker), &own_id).await;
                                    let making = ghostship_engine::create::create(&docker, &made, &allowed, &current_settings.stack_bind_roots, &own_id, &data, &login, &current_settings.socket, &walk, &own, &passed);
                                    let making = crate::update::CHANGING.scope(crate::away::changing_of(&data, id), making);
                                    // Adding one has no journal: a stop that can't wait says so now or never. An Edit has one and is told at the next start.
                                    tokio::pin!(making);
                                    let mut under_way = !judged_first;
                                    let ended = loop {
                                        tokio::select! {
                                            biased;
                                            Ok(()) = &mut waiting, if !under_way => {
                                                under_way = true;
                                                crate::away::note_running(&data, id, &name);
                                                let _ = finished_tx.send(FromGhostship::Result { id, ok: true, message: making_said.clone() }).await;
                                            }
                                            ended = &mut making => break Some(ended),
                                            () = crate::winding_down::GATE.late(), if !made.replace => break None,
                                        }
                                    };
                                    // Refused before anything changed: said to the
                                    // form, and no update is told of.
                                    if !under_way && let Some(ended) = &ended && waiting.try_recv().is_err() {
                                        let (ok, message) = match ended {
                                            Ok(said) => (true, said.clone()),
                                            Err(why) => (false, why.clone()),
                                        };
                                        let _ = finished_tx.send(FromGhostship::Result { id, ok, message }).await;
                                        return;
                                    }
                                    match ended {
                                        // Not "Broken": its alert speaks of an old version, and there was none.
                                        None => (ghostship_proto::UpdateOutcome::NotUpdated, format!("{name}: {}", crate::winding_down::CUT_SHORT)),
                                        Some(Ok(said)) => {
                                            // An Edit makes the container again, so what was said of a newer image goes as for "Recreate".
                                            if made.replace || made.spec.pull {
                                                keeps_mark = after_made(&docker, &data, &made.spec.name, Some(&made.spec.image), made.spec.pull, before).await;
                                            }
                                            (ghostship_proto::UpdateOutcome::Updated, said)
                                        }
                                        Some(Err(why)) => {
                                            after_failed(&docker, Some(&made.spec.image), held).await;
                                            (ghostship_proto::UpdateOutcome::NotUpdated, format!("{name} wasn't made: {why}"))
                                        }
                                    }
                                }
                                ToGhostship::Recreate(again) => {
                                    let target = match crate::containers::find(&docker, &again.container).await {
                                        Ok(target) => target,
                                        Err(why) => {
                                            crate::away::tell_update(&data, Some(id), &name, ghostship_proto::UpdateOutcome::NotUpdated, why, false).await;
                                            return;
                                        }
                                    };
                                    let refused = if ghostship_engine::containers::is_protected(&target, &own_id) {
                                        Some(format!("{} is protected", target.name))
                                    } else if crate::update::is_busy(&target) {
                                        Some(format!("{} is busy with another action", target.name))
                                    } else {
                                        None
                                    };
                                    match refused {
                                        Some(why) => (ghostship_proto::UpdateOutcome::NotUpdated, format!("{name} wasn't made again: {why}")),
                                        None => {
                                            let login = crate::registries::docker_login(&current_settings, &target);
                                            let before = running_image(&docker, &target.name).await;
                                            let image = target.images.first();
                                            let held = held(&docker, image.filter(|_| again.pull)).await;
                                            let telling = crate::progress::Telling::start(&target.name, false);
                                            let making = crate::update::recreate(&docker, &current_settings.socket, &target, &data, again.pull, login.as_ref(), &telling.tracker);
                                            let done = crate::update::CHANGING.scope(crate::away::changing_of(&data, id), making).await;
                                            telling.end().await;
                                            match done {
                                                done @ (crate::update::Outcome::Updated | crate::update::Outcome::UpdatedWith(_) | crate::update::Outcome::UpToDate) => {
                                                    keeps_mark = after_made(&docker, &data, &target.name, target.images.first().map(String::as_str), again.pull, before).await;
                                                    let left = match done {
                                                        crate::update::Outcome::UpdatedWith(left) => format!("; {left}"),
                                                        _ => String::new(),
                                                    };
                                                    (ghostship_proto::UpdateOutcome::Updated, format!("made {name} again{left}"))
                                                }
                                                other => {
                                                    after_failed(&docker, image, held).await;
                                                    other.report(&name)
                                                }
                                            }
                                        }
                                    }
                                }
                                _ => return,
                            };
                            eprintln!("Making {name}: {}", message.chars().take(200).collect::<String>());
                            crate::away::tell_update(&data, Some(id), &name, outcome, message, keeps_mark).await;
                        });
                    }
                    ToGhostship::Templates(asked) => {
                        // C5 Task 14: small files in the data folder, beside the loop.
                        let id = asked.id;
                        let allowed = state_now!().allowed(settings);
                        let word = ghostship_proto::custom_templates::WORD;
                        let refused = if allowed.iter().any(|given| given == word) {
                            ghostship_proto::custom_templates::problem(&asked.act).map(str::to_string)
                        } else {
                            Some(format!("this machine doesn't allow \"{word}\""))
                        };
                        if let Some(why) = refused {
                            answer!(id, Err::<String, String>(why));
                            continue;
                        }
                        let (finished_tx, data) = (finished_tx.clone(), settings.data.clone());
                        tokio::spawn(async move {
                            let _changing = changing;
                            let work = tokio::task::spawn_blocking(move || crate::engine_answers::templates(&data, asked));
                            let answer = work.await.unwrap_or_else(|_| FromGhostship::Result { id, ok: false, message: "the templates couldn't be read".to_string() });
                            let _ = finished_tx.send(answer).await;
                        });
                    }
                    ToGhostship::Images(asked) => {
                        // C5 Task 9: checked here; a pull is answered once it
                        // starts (its outcome follows as Updated), the rest
                        // beside the loop, saving and loading for up to 10
                        // minutes.
                        let id = asked.id;
                        let allowed = state_now!().allowed(settings);
                        let refused = ghostship_engine::images::refusal(&allowed)
                            .or_else(|| ghostship_proto::images::problem(&asked.act).map(str::to_string))
                            .or_else(|| ghostship_engine::images::act_refusal(&asked.act, &allowed))
                            .or_else(|| crate::winding_down::GATE.closed().then(|| crate::winding_down::STOPPING.to_string()));
                        if let Some(why) = refused {
                            answer!(id, Err::<String, String>(why));
                            continue;
                        }
                        if docker.is_none() {
                            docker = crate::containers::connect(&settings.socket).ok();
                        }
                        let Some(docker) = docker.clone() else {
                            answer!(id, Err::<String, String>("this machine's container socket isn't available".to_string()));
                            continue;
                        };
                        let (finished_tx, own_id, current_settings) = (finished_tx.clone(), own_id.clone(), settings.clone());
                        let allowed_now = allowed.clone();
                        if let ghostship_proto::images::ImageAct::Pull { image } = asked.act {
                            let Ok(place) = std::sync::Arc::clone(&running).try_acquire_owned() else {
                                answer!(id, Err::<String, String>("this machine is busy with other actions: try again shortly".to_string()));
                                continue;
                            };
                            answer!(id, Ok::<String, String>(format!("downloading {image}")));
                            tokio::spawn(async move {
                                let _changing = changing;
                                let _place = place;
                                let login = crate::registries::docker_login_for(&current_settings, &image);
                                let (outcome, message) = match ghostship_engine::create::pull(&docker, &image, login.as_ref()).await {
                                    Ok(()) => {
                                        forget_pulled(&docker, &image).await;
                                        (ghostship_proto::UpdateOutcome::Updated, format!("downloaded {image}"))
                                    }
                                    Err(why) => (ghostship_proto::UpdateOutcome::NotUpdated, format!("{image} wasn't downloaded: {why}")),
                                };
                                let name = ghostship_proto::images::OUTCOME_NAME;
                                crate::away::tell_update(&current_settings.data, Some(id), name, outcome, message, false).await;
                            });
                            continue;
                        }
                        // The end of an upload loads the image.
                        let loading = matches!(asked.act, ghostship_proto::images::ImageAct::ImportEnd { .. }).then(|| crate::winding_down::GATE.begin());
                        tokio::spawn(async move {
                            let _changing = changing;
                            let _loading = loading;
                            let work = crate::engine_answers::images(&docker, &current_settings, &allowed_now, &own_id, asked);
                            let failed = |why: &str| FromGhostship::Result { id, ok: false, message: why.to_string() };
                            // Only a load is waited for by a stop, so only it is told of one.
                            let answer = tokio::select! {
                                answer = tokio::time::timeout(Duration::from_secs(600), work) => answer.unwrap_or_else(|_| failed("the container engine didn't answer in time")),
                                () = crate::winding_down::GATE.late(), if _loading.is_some() => failed(crate::winding_down::CUT_SHORT),
                            };
                            let _ = finished_tx.send(answer).await;
                        });
                    }
                    ToGhostship::AppFiles(asked) => {
                        // Copying an app's file to import it: only with
                        // "app_files", which only the host can give.
                        let id = asked.id;
                        let allowed = state_now!().allowed(settings);
                        let refused = ghostship_engine::app_files::refusal(&allowed)
                            .or_else(|| ghostship_proto::app_files::problem(&asked.act).map(str::to_string));
                        // Written on the machine itself too, not only in
                        // Bottleship's Activity.
                        let copying = crate::engine_answers::copy_asked(&asked.act).map(|what| shown(&what));
                        if let Some(why) = refused {
                            if let Some(what) = copying {
                                eprintln!("Bottleship asked to {what}: refused ({why})");
                            }
                            answer!(id, Err::<String, String>(why));
                            continue;
                        }
                        if docker.is_none() {
                            docker = crate::containers::connect(&settings.socket).ok();
                        }
                        let Some(docker) = docker.clone() else {
                            answer!(id, Err::<String, String>("this machine's container socket isn't available".to_string()));
                            continue;
                        };
                        let (finished_tx, data) = (finished_tx.clone(), settings.data.clone());
                        tokio::spawn(async move {
                            let work = crate::engine_answers::app_files(&docker, &data, asked);
                            let answer = tokio::time::timeout(Duration::from_secs(600), work)
                                .await
                                .unwrap_or_else(|_| FromGhostship::Result { id, ok: false, message: "the container engine didn't answer in time".to_string() });
                            if let Some(what) = copying {
                                eprintln!("Bottleship asked to {what}: {}", shown(&crate::engine_answers::copy_outcome(&answer)));
                            }
                            let _ = finished_tx.send(answer).await;
                        });
                    }
                    ToGhostship::ImportFiles(asked) => {
                        // Files an import knows, in the one folder the host
                        // gave: only with "import_files", which only the host
                        // can give. Each search and copy is in its own log.
                        let allowed = state_now!()
                            .allowed(settings)
                            .iter()
                            .any(|word| word == ghostship_proto::import_files::WORD);
                        let (finished_tx, files) = (finished_tx.clone(), import_files.handle());
                        tokio::spawn(async move {
                            let id = asked.id;
                            let answered = files.answer(asked.act, allowed).await;
                            if let Some((what, how)) = answered.said {
                                eprintln!("Bottleship asked to {}: {}", shown(&what), shown(&how));
                            }
                            let _ = finished_tx.send(FromGhostship::ImportFiles { id, done: answered.done }).await;
                        });
                    }
                    ToGhostship::Action(asked) => {
                        // Decided here, from the saved state as it is now.
                        let state = state_now!();
                        let allowed = state.allowed(settings);
                        // Not allowed: refused before the socket is touched
                        // (Bottleship learns nothing about what is there).
                        if !allowed.iter().any(|word| word == asked.action.allow_word()) {
                            answer!(asked.id, Err::<String, String>(format!("this machine doesn't allow \"{}\"", asked.action.allow_word())));
                            continue;
                        }
                        if crate::winding_down::GATE.closed() {
                            answer!(asked.id, Err::<String, String>(crate::winding_down::STOPPING.to_string()));
                            continue;
                        }
                        if docker.is_none() {
                            docker = crate::containers::connect(&settings.socket).ok();
                        }
                        let Some(docker) = docker.clone() else {
                            answer!(asked.id, Err::<String, String>("this machine's container socket isn't available".to_string()));
                            continue;
                        };
                        let Ok(place) = std::sync::Arc::clone(&running).try_acquire_owned() else {
                            answer!(asked.id, Err::<String, String>("this machine is busy with other actions: try again shortly".to_string()));
                            continue;
                        };
                        let (finished_tx, own_id) = (finished_tx.clone(), own_id.clone());
                        let (systemd, data) = (settings.systemd.clone(), settings.data.clone());
                        let socket = std::path::PathBuf::from(&settings.socket);
                        let login_settings = settings.clone();
                        if asked.action == ghostship_proto::ContainerAction::Update {
                            // Answered once it has started; the outcome follows.
                            tokio::spawn(async move {
                                let _changing = changing;
                                let _place = place;
                                let checked = async {
                                    let target = crate::containers::find(&docker, &asked.container).await?;
                                    if let Some(why) = crate::containers::refusal(&target, asked.action, &allowed, &own_id) {
                                        return Err(why);
                                    }
                                    if crate::update::is_busy(&target) {
                                        return Err(format!("{} is being updated already", target.name));
                                    }
                                    if crate::containers::is_quadlet(&target) {
                                        let bus = crate::systemd::for_quadlet(systemd.as_deref(), &target.name).await?;
                                        crate::systemd::unit_for(&bus, &target.name, &target.labels).await?;
                                    }
                                    let login = crate::registries::docker_login(&login_settings, &target);
                                    if let Some(why) = crate::update::refusal(&docker, &login_settings.socket, &login_settings.data, &target, login.as_ref()).await? {
                                        return Err(why);
                                    }
                                    Ok(target)
                                };
                                let target = match tokio::time::timeout(Duration::from_secs(20), checked).await {
                                    Ok(Ok(target)) => target,
                                    Ok(Err(why)) => {
                                        eprintln!("Bottleship asked to update {}: refused ({why})", shown(&asked.container));
                                        let _ = finished_tx.send(FromGhostship::Result { id: asked.id, ok: false, message: why }).await;
                                        return;
                                    }
                                    Err(_) => {
                                        let _ = finished_tx.send(FromGhostship::Result { id: asked.id, ok: false, message: "Docker didn't answer in time".to_string() }).await;
                                        return;
                                    }
                                };
                                crate::away::note_running(&data, asked.id, &target.name);
                                let _ = finished_tx.send(FromGhostship::Result { id: asked.id, ok: true, message: format!("updating {}: this can take a few minutes; the outcome goes in the activity log", target.name) }).await;
                                // Not bounded as a whole: once the old container is touched,
                                // every step runs to its end (each has its own limit).
                                let login = crate::registries::docker_login(&login_settings, &target);
                                let image = target.images.first();
                                let held = held(&docker, image).await;
                                let telling = crate::progress::Telling::start(&target.name, false);
                                let updating = crate::update::update(&docker, &login_settings.socket, &target, systemd.as_deref(), &data, login.as_ref(), &telling.tracker);
                                let done = crate::update::CHANGING.scope(crate::away::changing_of(&data, asked.id), updating).await;
                                telling.end().await;
                                let (outcome, message) = done.report(&target.name);
                                eprintln!("Update of {}: {message}", target.name);
                                if matches!(outcome, ghostship_proto::UpdateOutcome::Updated | ghostship_proto::UpdateOutcome::UpToDate) {
                                    crate::update_check::updated(&data, &target.name, image.map(String::as_str), now());
                                } else {
                                    after_failed(&docker, image, held).await;
                                }
                                // Through whichever session is open now; with none, kept
                                // for when Bottleship is back.
                                crate::away::tell_update(&data, Some(asked.id), &target.name, outcome, message, false).await;
                            });
                            continue;
                        }
                        let listed = allowed.iter().any(|word| word == "containers");
                        tokio::spawn(async move {
                            let _changing = changing;
                            let _place = place;
                            let work = async {
                                let target = match crate::containers::find(&docker, &asked.container).await {
                                    Ok(target) => target,
                                    Err(why) => crate::systemd::stopped_target(&data, &asked.container).ok_or(why)?,
                                };
                                if let Some(why) = crate::containers::refusal(&target, asked.action, &allowed, &own_id) {
                                    return Err(why);
                                }
                                // Held for the whole action: an update can't start
                                // on it meanwhile (nor this run during one).
                                let Some(_claim) = crate::update::Claim::take(&target) else {
                                    return Err(format!("{} is busy (being updated, or another action): try again shortly", target.name));
                                };
                                use ghostship_proto::ContainerAction;
                                // C5: the health check is Podman's own call;
                                // pausing is the engine's even for a quadlet
                                // (systemd has no pause and doesn't fight it).
                                if asked.action == ContainerAction::HealthCheck {
                                    return crate::containers::health_check(&socket, &target).await;
                                }
                                let by_systemd = !matches!(asked.action, ContainerAction::Pause | ContainerAction::Resume);
                                if by_systemd && crate::containers::is_quadlet(&target) {
                                    let bus = crate::systemd::for_quadlet(systemd.as_deref(), &target.name).await?;
                                    let unit = crate::systemd::unit_for(&bus, &target.name, &target.labels).await?.unit;
                                    // A stopped one has no container: its unit would
                                    // replace whatever has the name by now.
                                    if target.id.is_empty()
                                        && matches!(asked.action, ContainerAction::Start | ContainerAction::Restart)
                                        && let Some(why) = name_taken(&socket.to_string_lossy(), &target.name, &unit).await
                                    {
                                        return Err(why);
                                    }
                                    crate::systemd::act(&bus, &unit, asked.action).await.map_err(|e| e.to_string())?;
                                    if matches!(asked.action, ContainerAction::Stop | ContainerAction::Kill) {
                                        crate::systemd::remember_stopped(&data, &target, &unit);
                                    } else {
                                        crate::systemd::forget_stopped(&data, &target.name);
                                    }
                                } else {
                                    crate::containers::perform(&docker, &target, asked.action).await?;
                                }
                                Ok(format!("{} {}", asked.action.word(), target.name))
                            };
                            let result = tokio::time::timeout(Duration::from_secs(ACTION_SECONDS), work)
                                .await
                                .unwrap_or_else(|_| Err("Docker didn't finish in time: it may still be doing it".to_string()));
                            eprintln!("Bottleship asked to {} {}: {}", asked.action.word(), shown(&asked.container), match &result { Ok(_) => "done".to_string(), Err(why) => format!("refused ({why})") });
                            let (ok, message) = match result {
                                Ok(done) => (true, done),
                                Err(why) => (false, why),
                            };
                            if listed && let Some(list) = list_after_change(&docker).await {
                                let _ = finished_tx.send(list).await;
                            }
                            let _ = finished_tx.send(FromGhostship::Result { id: asked.id, ok, message }).await;
                        });
                    }
                    ToGhostship::Logs(asked) => {
                        // The same checks as actions, from the saved state as
                        // it is now; read beside the loop.
                        let state = state_now!();
                        let allowed = state.allowed(settings);
                        if !allowed.iter().any(|word| word == "logs") {
                            answer!(asked.id, Err::<String, String>("this machine doesn't allow \"logs\"".to_string()));
                            continue;
                        }
                        if docker.is_none() {
                            docker = crate::containers::connect(&settings.socket).ok();
                        }
                        let Some(docker) = docker.clone() else {
                            answer!(asked.id, Err::<String, String>("this machine's container socket isn't available".to_string()));
                            continue;
                        };
                        let Ok(place) = std::sync::Arc::clone(&reading).try_acquire_owned() else {
                            answer!(asked.id, Err::<String, String>("this machine is busy reading logs: try again shortly".to_string()));
                            continue;
                        };
                        let (finished_tx, own_id) = (finished_tx.clone(), own_id.clone());
                        tokio::spawn(async move {
                            let _place = place;
                            let work = async {
                                let target = crate::containers::find(&docker, &asked.container).await?;
                                if let Some(why) = crate::containers::logs_refusal(&target, &allowed, &own_id) {
                                    return Err(why);
                                }
                                crate::containers::logs(&docker, &target, asked.since_ns, asked.lines).await
                            };
                            let answer = match tokio::time::timeout(Duration::from_secs(20), work).await {
                                Ok(Ok(lines)) => FromGhostship::LogLines { id: asked.id, lines },
                                Ok(Err(why)) => FromGhostship::Result { id: asked.id, ok: false, message: why },
                                Err(_) => FromGhostship::Result { id: asked.id, ok: false, message: "Docker didn't answer in time".to_string() },
                            };
                            let _ = finished_tx.send(answer).await;
                        });
                    }
                    ToGhostship::Unlock(asked) => {
                        let mut state = state_now!();
                        let was_until = state.unlocked_until;
                        let result = state.try_unlock(&asked.code, now()).map_err(str::to_string);
                        let extended = state.unlocked_until != was_until;
                        if let Err(error) = state.save(&settings.state_file()) {
                            return lost(format!("the state couldn't be saved: {error}"));
                        }
                        unlocked_until = state.unlocked_until;
                        answer!(
                            asked.id,
                            result.map(|()| if extended {
                                "unlocked for 15 minutes".to_string()
                            } else {
                                "still unlocked".to_string()
                            })
                        );
                        send!(allowed_now(settings, &current.allowed, unlocked_until, &by_code));
                    }
                    ToGhostship::SetAllowed(asked) => {
                        let mut state = state_now!();
                        let result = state.set_allowed(&asked.allowed, settings, &by_code, now());
                        let before = current.allowed.clone();
                        if result.is_ok() {
                            if let Err(error) = state.save(&settings.state_file()) {
                                eprintln!("{}", host_log::allowed_change(Approved::Code, &before, Err("the state couldn't be saved")));
                                return lost(format!("the state couldn't be saved: {error}"));
                            }
                            current.allowed = state.allowed(settings);
                        }
                        let after = result.as_ref().map(|()| current.allowed.as_slice()).map_err(String::as_str);
                        eprintln!("{}", host_log::allowed_change(Approved::Code, &before, after));
                        if result.is_ok() {
                            apply_allowed!();
                        }
                        answer!(asked.id, result.map(|()| "saved".to_string()));
                        send!(allowed_now(settings, &current.allowed, unlocked_until, &by_code));
                    }
                    ToGhostship::ApproveAllowed(asked) => {
                        let mut state = state_now!();
                        let machine = state.machine.clone();
                        // Before the approval, which counts only once.
                        let result = state
                            .passkey_may(&asked.allowed, settings)
                            .and_then(|()| {
                                crate::approve::approve(&settings.data, &machine, &asked.allowed, &asked.approval)
                                    .map_err(str::to_string)
                            })
                            .and_then(|()| state.set_approved(&asked.allowed, settings));
                        let before = current.allowed.clone();
                        if result.is_ok() {
                            if let Err(error) = state.save(&settings.state_file()) {
                                eprintln!("{}", host_log::allowed_change(Approved::Passkey, &before, Err("the state couldn't be saved")));
                                return lost(format!("the state couldn't be saved: {error}"));
                            }
                            current.allowed = state.allowed(settings);
                        }
                        let after = result.as_ref().map(|()| current.allowed.as_slice()).map_err(String::as_str);
                        eprintln!("{}", host_log::allowed_change(Approved::Passkey, &before, after));
                        if result.is_ok() {
                            apply_allowed!();
                        }
                        answer!(asked.id, result.map(|()| "saved".to_string()));
                        send!(allowed_now(settings, &current.allowed, unlocked_until, &by_code));
                    }
                    ToGhostship::Forget(_) => {
                        if let Err(error) = Paired::forget(&settings.state_file()) {
                            // Not "forgotten" if they weren't.
                            return lost(format!("Bottleship removed this machine, but the keys couldn't be removed: {error}"));
                        }
                        send!(FromGhostship::Forgotten);
                        let _ = socket.close(None).await;
                        eprintln!("Bottleship removed this machine: the keys are forgotten.");
                        return Ended::Forgotten;
                    }
                }
            }
        }
    }
}

/// What is allowed now, and what a passkey needs to approve a change.
fn allowed_now(
    settings: &Settings,
    allowed: &[String],
    unlocked_until: Option<i64>,
    by_code: &[String],
) -> FromGhostship {
    FromGhostship::Allowed {
        allowed: allowed.to_vec(),
        unlocked_until,
        passkeys: crate::approve::keys(&settings.data),
        passkey_once: crate::approve::once(&settings.data),
        code_ready: Paired::load(&settings.state_file()).map(|state| state.qr_shown),
        by_code: Some(by_code.to_vec()),
    }
}

/// One set of readings. The graphics cards are asked for apart (they can be
/// slow, or stuck), and the link never waits long for them.
async fn read_stats(
    current: &crate::config::Settings,
    cpu: &mut crate::stats::Before,
    docker: Option<&bollard::Docker>,
    on_host: bool,
) -> ghostship_proto::Stats {
    let mut stats = crate::stats::read(current, cpu, now());
    // Part of "stats", which is what fills the interfaces.
    crate::wifi::add(&mut stats.network).await;
    if current.allows("gpus") {
        stats.gpus = crate::gpus::read_without_waiting(current.sys_dir.clone()).await;
    }
    // Each container's use: measured apart, only the last result is given.
    if current.allows("containers")
        && let Some(docker) = docker
    {
        stats.container_usage = crate::usage::read_without_waiting(docker);
    }
    // A small file on a local disk, read with a size cap: no need to wait apart.
    if current.allows("drives") {
        if let Some(path) = &current.drives_file {
            let found = crate::drives::read(path, now());
            stats.drives = found.drives;
            stats.drives_read = Some(found.read);
        }
        // eMMC says its own wear through the kernel: no timer needed.
        stats.drives.extend(crate::drives::emmc(&current.sys_dir));
        stats.drives.truncate(ghostship_proto::drives::MAX_DRIVES);
    }
    if let Some(path) = &current.updates_file {
        stats.updates = crate::updates::read(path, now());
    }
    // Which alerts are aimed at this machine (#81).
    if on_host && current.allows("suricata") {
        stats.addresses = crate::own_addresses::read(&current.proc_dir);
    }
    // The message around it needs a little room too.
    crate::drives::fit(&mut stats, ghostship_proto::MAX_MESSAGE - 1024);
    stats
}

/// After a container was made again: whether what was said of a newer image
/// stands. Where it doesn't, Ghostship's own news is put right too.
async fn after_made(
    docker: &bollard::Docker,
    data: &std::path::Path,
    name: &str,
    image: Option<&str>,
    pull: bool,
    before: Option<Runs>,
) -> bool {
    // Without a download it moves at most to what the tag holds, which may
    // not be the newest.
    let changed = running_image(docker, name).await != before;
    let waits = image.is_some_and(crate::registry::waits);
    let (keeps_mark, old_answer) = crate::update_check::after_recreate(pull, changed, waits);
    if !keeps_mark {
        // Only a download says the tag now holds the newest.
        let fetched = image.filter(|_| pull);
        if let Some(fetched) = fetched {
            forget_pulled(docker, fetched).await;
        }
        crate::update_check::updated(data, name, fetched, now());
    } else if old_answer && let Some(image) = image {
        crate::registry::forget(image);
    }
    keeps_mark
}

/// The registry's answer for a tag just downloaded is old, under every name
/// the engine gives the image.
async fn forget_pulled(docker: &bollard::Docker, image: &str) {
    crate::registry::forget(image);
    let held = docker.inspect_image(image).await.ok();
    for tag in held.and_then(|held| held.repo_tags).unwrap_or_default() {
        crate::registry::forget(&tag);
    }
}

/// What an image's name holds here: the image's id and its digests. `Ok`
/// with nothing: no such image.
type Held = Result<Option<(String, Vec<String>)>, ()>;

/// How long the engine gets to say what a name holds.
const HELD_SECONDS: u64 = 10;

/// Asked before a download, to tell afterwards whether there was one.
async fn held(docker: &bollard::Docker, image: Option<&String>) -> Held {
    let image = image.ok_or(())?;
    let asked = docker.inspect_image(image);
    match tokio::time::timeout(Duration::from_secs(HELD_SECONDS), asked).await {
        Ok(Ok(found)) => {
            let mut digests = found.repo_digests.unwrap_or_default();
            digests.sort_unstable();
            Ok(Some((found.id.unwrap_or_default(), digests)))
        }
        Ok(Err(bollard::errors::Error::DockerResponseServerError {
            status_code: 404, ..
        })) => Ok(None),
        _ => Err(()),
    }
}

/// Whether something was downloaded between the two. Not when the engine
/// didn't say: an answer that may still be right is kept.
fn downloaded(before: &Held, after: &Held) -> bool {
    matches!((before, after), (Ok(before), Ok(Some(after))) if before.as_ref() != Some(after))
}

/// A container wasn't made, made again or updated. Its image may have been
/// downloaded all the same, and only then is the registry's answer old:
/// after a refusal or a failed download it still stands.
async fn after_failed(docker: &bollard::Docker, image: Option<&String>, before: Held) {
    let Some(image) = image.filter(|_| before.is_ok()) else {
        return;
    };
    if downloaded(&before, &held(docker, Some(image)).await) {
        forget_pulled(docker, image).await;
    }
}

/// The id of the image a container runs, and the name it was made from.
type Runs = (Option<String>, Option<String>);

/// Another name counts as a change too: an Edit to another tag of the very
/// same image has nothing to do with what was said of the old one.
async fn running_image(docker: &bollard::Docker, name: &str) -> Option<Runs> {
    let found = docker.inspect_container(name, None).await.ok()?;
    let name = found.config.and_then(|config| config.image);
    Some((found.image, name.map(crate::update_check::counted_name)))
}

/// The feature words of a Hello. Bottleship reads at most
/// [`ghostship_proto::MAX_FEATURES`], and 0.0.6 and older the first 64: a new
/// word goes at the end.
fn feature_words(old_file: bool, bus_blocked: bool) -> Vec<String> {
    // First: a flag every release since it came in must see.
    old_file
        .then_some(ghostship_proto::FEATURE_OLD_FILE)
        .into_iter()
        .chain([
            ghostship_proto::inventory::FEATURE_INVENTORY,
            ghostship_proto::FEATURE_SECURITY,
            ghostship_proto::inventory::FEATURE_HOSTWATCH,
            ghostship_proto::services::FEATURE_SERVICES,
            ghostship_proto::services::FEATURE_WAKE,
            ghostship_proto::FEATURE_NAMES,
            ghostship_proto::passkey::FEATURE_PASSKEY,
            ghostship_proto::trouble::FEATURE_CONTAINERS_NOW,
            ghostship_proto::kinds::FEATURE_KINDS,
            ghostship_proto::services::FEATURE_GREETINGS,
            ghostship_proto::services::FEATURE_CERTS,
            ghostship_proto::services::FEATURE_IDENTIFY,
            ghostship_proto::apps::FEATURE_APPS,
            ghostship_proto::lldp::FEATURE_LLDP,
            ghostship_proto::vms::FEATURE_VMS,
            ghostship_proto::scan::FEATURE_SCAN,
            ghostship_proto::snmp::FEATURE_SNMP,
            ghostship_proto::snmp::FEATURE_SNMP_COUNTERS,
            ghostship_proto::units::FEATURE_UNITS,
            ghostship_proto::inspect::FEATURE_INSPECT,
            ghostship_proto::raw_inspect::FEATURE_RAW_INSPECT,
            ghostship_proto::processes::FEATURE_PROCESSES,
            ghostship_proto::reveal::FEATURE_REVEAL,
            ghostship_proto::podman::FEATURE_POD_CREATE,
            ghostship_proto::create::FEATURE_CREATE,
            ghostship_proto::create::FEATURE_EDIT_KEEPS,
            ghostship_proto::create::FEATURE_PORT_ADDRESSES,
            ghostship_proto::terminal::FEATURE_CONSOLE,
            ghostship_proto::engine_info::FEATURE_ENGINE_INFO,
            ghostship_proto::storage_create::FEATURE_STORAGE_CREATE,
            ghostship_proto::events::FEATURE_EVENTS,
            ghostship_proto::images::FEATURE_IMAGES,
            ghostship_proto::app_files::FEATURE_APP_FILES,
            ghostship_proto::custom_templates::FEATURE_CUSTOM_TEMPLATES,
            ghostship_proto::inspect::FEATURE_CONTAINER_STATS,
            ghostship_proto::host_live::FEATURE_HOST_LIVE,
            ghostship_proto::system::FEATURE_SYSTEM_LOGS,
            ghostship_proto::host_sheets::FEATURE_DISKS,
            ghostship_proto::host_sheets::FEATURE_NETWORK,
            ghostship_proto::host_sheets::FEATURE_ACCOUNTS,
            ghostship_proto::host_changes::FEATURE_CHANGES,
            ghostship_proto::storage::FEATURE_STORAGE,
            ghostship_proto::storage::FEATURE_PRUNE,
            ghostship_proto::logs::FEATURE_LOG_SEARCH,
            ghostship_proto::logs::FEATURE_LOG_REGEX,
            ghostship_proto::logs::FEATURE_LOG_COUNTS,
            ghostship_proto::logs::FEATURE_LOG_FILTERS,
            ghostship_proto::storage::FEATURE_CONTAINER_SIZES,
            ghostship_proto::podman::FEATURE_PODS,
            ghostship_proto::alerts::FEATURE_ALERT_RULES,
            ghostship_proto::updates::FEATURE_UPDATE_CHECK,
            ghostship_proto::registries::FEATURE_REGISTRIES,
            ghostship_proto::stacks::FEATURE_STACKS,
            ghostship_proto::stacks::FEATURE_STACK_FILES,
            ghostship_proto::stacks::FEATURE_COMPOSE_DEPLOY,
            ghostship_proto::FEATURE_MORE_ACTIONS,
            // Since 0.0.7.
            ghostship_proto::own_file::FEATURE_OWN_FILE,
            ghostship_proto::import_files::FEATURE,
            ghostship_proto::progress::FEATURE_UPDATE_PROGRESS,
            ghostship_proto::FEATURE_UPDATE_IDS,
            ghostship_proto::self_update::FEATURE_SELF_UPDATE,
        ])
        .chain(bus_blocked.then_some(ghostship_proto::FEATURE_BUS_BLOCKED))
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_feature_words_reach_every_bottleship() {
        let words = feature_words(true, true);
        assert!(words.len() <= ghostship_proto::MAX_FEATURES);
        assert!(words.join(",").len() <= ghostship_proto::MAX_FEATURES_LENGTH);
        // The last word 0.0.6 knows stays within the 64 it reads.
        let last = words
            .iter()
            .position(|word| word == ghostship_proto::FEATURE_MORE_ACTIONS);
        assert!(last.is_some_and(|at| at < 64), "{last:?}");
    }

    #[test]
    fn only_a_download_makes_the_registrys_answer_old() {
        let held = |id: &str, digest: &str| Ok(Some((id.to_string(), vec![digest.to_string()])));
        let old = held("a", "web@sha256:1");
        // Another image, or the same one under a new digest.
        assert!(downloaded(&old, &held("b", "web@sha256:2")));
        assert!(downloaded(&old, &held("a", "web@sha256:2")));
        assert!(downloaded(&Ok(None), &old));
        // Refused, or the download failed.
        assert!(!downloaded(&old, &old));
        assert!(!downloaded(&Ok(None), &Ok(None)));
        // The engine didn't say, before or after.
        assert!(!downloaded(&Err(()), &old));
        assert!(!downloaded(&old, &Err(())));
    }

    #[test]
    fn the_hosts_own_name_comes_before_the_containers() {
        let dir = tempfile::tempdir().unwrap();
        let (root, proc_dir) = (dir.path().join("root"), dir.path().join("proc"));
        std::fs::create_dir_all(root.join("etc")).unwrap();
        std::fs::create_dir_all(proc_dir.join("sys/kernel")).unwrap();
        std::fs::write(proc_dir.join("sys/kernel/hostname"), "c843cc81c5a5\n").unwrap();
        assert_eq!(named(None, &root, &proc_dir), "c843cc81c5a5");
        std::fs::write(root.join("etc/hostname"), "media-server\n").unwrap();
        assert_eq!(named(None, &root, &proc_dir), "media-server");
        assert_eq!(named(Some(" ".into()), &root, &proc_dir), "media-server");
        assert_eq!(named(Some("Attic".into()), &root, &proc_dir), "Attic");
        assert_eq!(named(None, dir.path(), dir.path()), "this machine");
    }

    #[test]
    fn addresses_become_websocket_addresses() {
        assert_eq!(
            ws_url("http://192.168.1.10:8585", "pair").unwrap(),
            "ws://192.168.1.10:8585/ghostship/pair"
        );
        assert_eq!(
            ws_url("https://example.com/", "connect").unwrap(),
            "wss://example.com/ghostship/connect"
        );
        assert!(ws_url("example.com", "pair").is_err());
    }

    fn settings_for(bottleship: &str, data: &std::path::Path) -> Settings {
        Settings {
            stack_bind_roots: Vec::new(),
            stacks_host: Vec::new(),
            bottleship: bottleship.to_string(),
            allowed: Vec::new(),
            data: data.to_path_buf(),
            proc_dir: std::path::PathBuf::new(),
            sys_dir: std::path::PathBuf::new(),
            disks_dir: std::path::PathBuf::new(),
            journal: std::path::PathBuf::new(),
            system_bus: String::new(),
            socket: String::new(),
            systemd: None,
            subnets: Vec::new(),
            sweep_every: crate::neighbours::SWEEP_SECONDS,
            suricata_eve: None,
            quadlets: Vec::new(),
            compose: Vec::new(),
            ssh_file: None,
            drives_file: None,
            updates_file: None,
            autoupdate_file: None,
            registry_auth: Vec::new(),
            registry_hosts: Vec::new(),
            heartbeat: None,
            units: Vec::new(),
            snmp: Vec::new(),
            checks: Vec::new(),
            stacks: Vec::new(),
            compose_stacks: None,
        }
    }

    /// #444: a start file's code that can never work is told apart from a
    /// Bottleship that can't be reached yet, so only the second is tried
    /// again. Nothing is saved either way.
    #[tokio::test]
    async fn pairing_says_whether_trying_again_could_help() {
        let folder = tempfile::tempdir().unwrap();
        let code = "ABCD-EFGH-JKMN-PQRS";
        let no_address = settings_for("", folder.path());
        assert!(matches!(
            pair(&no_address, code).await,
            Err(PairFailed::Refused(_))
        ));
        // Port 9 on this machine: nothing listens there.
        let nobody = settings_for("http://127.0.0.1:9", folder.path());
        assert!(matches!(
            pair(&nobody, "not a code").await,
            Err(PairFailed::Refused(_))
        ));
        assert!(matches!(
            pair(&nobody, code).await,
            Err(PairFailed::Unreachable(_))
        ));
        assert!(Paired::load(&nobody.state_file()).is_none());
    }

    /// The code works once, so it isn't spent on keys that can't be saved.
    #[tokio::test]
    async fn pairing_with_an_unwritable_folder_keeps_the_code() {
        let folder = tempfile::tempdir().unwrap();
        // A file where the data folder should be: nobody can write there,
        // not even root.
        let data = folder.path().join("data");
        std::fs::write(&data, "").unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let bottleship = format!("http://{}", listener.local_addr().unwrap());
        let refused = pair(&settings_for(&bottleship, &data), "ABCD-EFGH-JKMN-PQRS").await;
        assert!(matches!(refused, Err(PairFailed::Refused(why)) if why.contains("still works")));
        let nobody_called =
            tokio::time::timeout(Duration::from_millis(100), listener.accept()).await;
        assert!(nobody_called.is_err());
    }

    /// `ghostship qr` shows the secret saved at pairing, under this
    /// machine's name.
    #[test]
    fn the_qr_address_carries_the_saved_secret() {
        let folder = tempfile::tempdir().unwrap();
        let uri = authenticator_uri(&settings_for("http://x", folder.path()), "MZXW6YTBOI");
        assert!(uri.starts_with("otpauth://totp/Ghostship:"));
        assert!(uri.contains("secret=MZXW6YTBOI&issuer=Ghostship"));
    }
}

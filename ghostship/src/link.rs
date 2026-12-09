//! The connection to Bottleship: pairing, and the long-lived channel that
//! carries readings out and Bottleship's requests in.

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use ghostship_proto::{
    BottleshipIntro, FromGhostship, GhostshipIntro, PairingCode, ToGhostship, key, pair_start,
    session_start,
};
use tokio_tungstenite::tungstenite::Message;

use crate::config::{Paired, Settings, base32};

/// How long to wait for Bottleship's answer to a handshake.
const ANSWER_SECONDS: u64 = 15;
/// Actions running at once, and the longest one may take.
const ACTIONS_AT_ONCE: usize = 2;
const ACTION_SECONDS: u64 = 300;
/// How often a summary of time away still waiting is sent again.
const AWAY_RETRY_SECONDS: u64 = 11 * 60;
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
            false,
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

/// Text from the other side made safe to print: no control characters and
/// no invisible formatting ones (right-to-left overrides and the like).
fn shown(text: &str) -> String {
    text.chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(u32::from(*c), 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x2069 | 0xFEFF | 0x061C)
        })
        .take(300)
        .collect()
}

pub fn hostname(settings: &Settings) -> String {
    std::env::var("GHOSTSHIP_NAME")
        .ok()
        .filter(|name| !name.trim().is_empty())
        .or_else(|| {
            std::fs::read_to_string(settings.proc_dir.join("sys/kernel/hostname"))
                .ok()
                .map(|name| name.trim().to_string())
        })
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
                eprintln!("{why}");
                None
            }
        }
    } else {
        None
    };
    let hello = FromGhostship::Hello {
        version: env!("CARGO_PKG_VERSION").to_string(),
        hostname: hostname(settings),
        os: std::fs::read_to_string(settings.proc_dir.join("sys/kernel/osrelease"))
            .map(|release| format!("Linux {}", release.trim()))
            .unwrap_or_else(|_| std::env::consts::OS.to_string()),
        arch: std::env::consts::ARCH.to_string(),
        allowed: current.allowed.clone(),
        features: vec![
            ghostship_proto::inventory::FEATURE_INVENTORY.to_string(),
            ghostship_proto::FEATURE_SECURITY.to_string(),
            ghostship_proto::inventory::FEATURE_HOSTWATCH.to_string(),
            ghostship_proto::services::FEATURE_SERVICES.to_string(),
            ghostship_proto::services::FEATURE_WAKE.to_string(),
            ghostship_proto::FEATURE_NAMES.to_string(),
            ghostship_proto::units::FEATURE_UNITS.to_string(),
        ],
    };
    let mut cpu = crate::stats::Before::default();
    // #81: the machine's own addresses go out only when Ghostship is on the
    // host's network (otherwise they would be the container's), found out
    // once a connection.
    let mut on_host: Option<bool> = None;
    // Step 52: device names go out only after this session's NamesWanted
    // (an older Bottleship refuses them).
    let mut names_wanted = false;
    // Step 49d-2: system services go out only after this session's
    // UnitsWanted (an older Bottleship refuses the message).
    let mut units_wanted = false;
    let mut last_containers: Option<(i64, Vec<ghostship_proto::Container>)> = None;
    // The first reading after two seconds, so its CPU share covers some time.
    let mut stats_timer = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_secs(2),
        Duration::from_secs(STATS_SECONDS),
    );
    let mut containers_timer = tokio::time::interval(Duration::from_secs(CONTAINERS_SECONDS));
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
    send!(FromGhostship::Allowed {
        allowed: current.allowed.clone(),
        unlocked_until,
    });
    let mut clock = ghostship_proto::SessionClock::default();
    let own_id = crate::containers::own_id();
    // Actions run beside the loop (a container's stop can take minutes) and
    // answer through here, so pings and readings keep flowing meanwhile.
    // Update outcomes from an earlier session come through here too.
    let (finished_tx, mut finished) = tokio::sync::mpsc::channel::<FromGhostship>(4);
    crate::away::set_session(Some(finished_tx.clone()));
    crate::away::heard(now());
    // What happened while away: one summary, kept until Bottleship says it
    // has it; cut down to fit one message (cleared things first, then the
    // oldest updates), or dropped if even that fails.
    if let Some(summary) = crate::away::summary_to_send(&settings.data, &current.allowed, now()) {
        send!(summary);
    }
    // One waiting (refused as too soon, or its answer lost) is tried again
    // every few minutes while connected, not only on the next connection.
    let mut away_timer = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_secs(AWAY_RETRY_SECONDS),
        Duration::from_secs(AWAY_RETRY_SECONDS),
    );
    let running = std::sync::Arc::new(tokio::sync::Semaphore::new(ACTIONS_AT_ONCE));
    // Log reads have places of their own: reading never blocks an action.
    let reading = std::sync::Arc::new(tokio::sync::Semaphore::new(LOGS_AT_ONCE));
    // One inventory at a time (step 51): another asked meanwhile is ignored.
    let gathering = std::sync::Arc::new(tokio::sync::Semaphore::new(1));
    // Host watch (step 51c): one at a time too, and each container asked
    // about privileged mode once.
    let watching_host = std::sync::Arc::new(tokio::sync::Semaphore::new(1));
    let privileged: crate::hostwatch::PrivilegedCache = std::sync::Arc::default();
    // At most one host watch read a minute, whatever Bottleship asks.
    let mut last_host_watch: Option<std::time::Instant> = None;
    // At most one service check answer a minute (step 52): asking never
    // starts a check.
    let mut last_services: Option<std::time::Instant> = None;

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

    loop {
        tokio::select! {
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
                crate::names::attach_if(&mut devices, names_wanted);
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
            _ = containers_timer.tick(), if docker.is_some() && current.allows("containers") => {
                if let Some(docker) = &docker {
                    match crate::containers::list(docker).await {
                        Ok(mut containers) => {
                            // Quadlets Bottleship stopped have no container (systemd
                            // removes it): listed as stopped, so they can be started.
                            crate::systemd::add_stopped(&mut containers, &settings.data);
                            let at = now();
                            let due = match &last_containers {
                                Some((sent_at, sent)) => *sent != containers || at - sent_at >= CONTAINERS_EVERY_SECONDS,
                                None => true,
                            };
                            if due {
                                // A list too big for one message is cut to fit.
                                let mut sent = containers.clone();
                                let sealed = loop {
                                    match channel.seal(&FromGhostship::Containers { at, containers: sent.clone() }) {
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
                        }
                        Err(why) => eprintln!("{why}"),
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
            _ = away_timer.tick() => {
                if let Some(summary) = crate::away::summary_to_send(&settings.data, &current.allowed, now()) {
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
                        if allowed != current.allowed || now_paired.unlocked_until != unlocked_until {
                            current.allowed = allowed;
                            if docker.is_none() && wants_docker(&current) {
                                docker = crate::containers::connect(&settings.socket).ok();
                            }
                            unlocked_until = now_paired.unlocked_until;
                            send!(FromGhostship::Allowed { allowed: current.allowed.clone(), unlocked_until });
                        }
                    }
                }
                // Bottleship pings every 45 seconds: two missed, it's gone.
                if heard.elapsed() > Duration::from_secs(120) {
                    let _ = socket.close(None).await;
                    return lost("Bottleship stopped answering".to_string());
                }
            }
            Some(message) = finished.recv() => {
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
                        crate::away::heard(now());
                        request
                    }
                    // Noise's counters no longer match: start again.
                    Err(error) => return lost(error.to_string()),
                };
                if !clock.is_fresh(&request) {
                    // Held back, or Bottleship's clock jumped: a new session
                    // learns its time again.
                    eprintln!("A request from Bottleship was refused: it was held back more than 2 minutes.");
                    if let Some(id) = request.id() {
                        answer!(id, Err::<String, String>("the request was too old".to_string()));
                    }
                    let _ = socket.close(None).await;
                    return lost("Bottleship's requests were out of time".to_string());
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
                        send!(FromGhostship::Services(crate::services::report(asked.id, now())));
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
                    ToGhostship::NamesWanted(_) => names_wanted = true,
                    ToGhostship::UnitsWanted(_) => units_wanted = true,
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
                    ToGhostship::SecurityWanted(_) => {
                        crate::away::want_security();
                        if let Some(summary) = crate::away::summary_to_send(&settings.data, &current.allowed, now()) {
                            send!(summary);
                        }
                    }
                    ToGhostship::HostWatch(asked) => {
                        // This Bottleship knows host watch: its away lines,
                        // held back till now, go too (#73).
                        if !crate::away::host_watch_wanted() {
                            crate::away::want_host_watch();
                            if let Some(summary) = crate::away::summary_to_send(&settings.data, &current.allowed, now()) {
                                send!(summary);
                            }
                        }
                        // Only the host's own setting allows it; refused
                        // otherwise, before anything is read.
                        if !settings.allows("hostwatch") {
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
                    ToGhostship::Watch(watch) => {
                        let allowed = state_now!().allowed(settings);
                        match crate::watch::set(&settings.data, &allowed, &watch) {
                            Ok(()) if watch.to.is_empty() => eprintln!("This machine no longer watches Bottleship."),
                            Ok(()) => eprintln!("This machine watches Bottleship: it tells the owner if Bottleship stops answering."),
                            Err(why) => eprintln!("Bottleship's watcher settings were refused: {why}"),
                        }
                    }
                    ToGhostship::Action(asked) => {
                        // Decided here, from the saved state as it is now.
                        let state = state_now!();
                        let allowed = state.allowed(settings);
                        // Not allowed: refused before the socket is touched
                        // (Bottleship learns nothing about what is there).
                        if !allowed.iter().any(|word| word == asked.action.word()) {
                            answer!(asked.id, Err::<String, String>(format!("this machine doesn't allow \"{}\"", asked.action.word())));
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
                        if asked.action == ghostship_proto::ContainerAction::Update {
                            // Answered once it has started; the outcome follows.
                            tokio::spawn(async move {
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
                                    if let Some(why) = crate::update::refusal(&docker, &target).await? {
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
                                let _ = finished_tx.send(FromGhostship::Result { id: asked.id, ok: true, message: format!("updating {}: this can take a few minutes; the outcome goes in the activity log", target.name) }).await;
                                // Not bounded as a whole: once the old container is touched,
                                // every step runs to its end (each has its own limit).
                                let done = crate::update::update(&docker, &target, systemd.as_deref(), &data).await;
                                let (outcome, message) = done.report(&target.name);
                                eprintln!("Update of {}: {message}", target.name);
                                // Through whichever session is open now; with none, kept
                                // for when Bottleship is back.
                                let told = crate::away::send_now(FromGhostship::Updated { container: target.name.clone(), outcome, message: message.clone() }).await;
                                if !told {
                                    crate::away::note_update(&data, &target.name, outcome, &message, now());
                                }
                            });
                            continue;
                        }
                        tokio::spawn(async move {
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
                                if crate::containers::is_quadlet(&target) {
                                    let bus = crate::systemd::for_quadlet(systemd.as_deref(), &target.name).await?;
                                    let unit = crate::systemd::unit_for(&bus, &target.name, &target.labels).await?.unit;
                                    crate::systemd::act(&bus, &unit, asked.action).await.map_err(|e| e.to_string())?;
                                    if asked.action == ghostship_proto::ContainerAction::Stop {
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
                        send!(FromGhostship::Allowed { allowed: current.allowed.clone(), unlocked_until });
                    }
                    ToGhostship::SetAllowed(asked) => {
                        let mut state = state_now!();
                        let result = state.set_allowed(&asked.allowed, now());
                        if result.is_ok() {
                            if let Err(error) = state.save(&settings.state_file()) {
                                return lost(format!("the state couldn't be saved: {error}"));
                            }
                            current.allowed = state.allowed(settings);
                            if docker.is_none() && wants_docker(&current) {
                                docker = crate::containers::connect(&settings.socket).ok();
                            }
                            eprintln!("Bottleship changed what this machine allows: {}", current.allowed.join(", "));
                        }
                        answer!(asked.id, result.map(|()| "saved".to_string()));
                        send!(FromGhostship::Allowed { allowed: current.allowed.clone(), unlocked_until });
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

/// One set of readings. The graphics cards are asked for apart (they can be
/// slow, or stuck), and the link never waits long for them.
async fn read_stats(
    current: &crate::config::Settings,
    cpu: &mut crate::stats::Before,
    docker: Option<&bollard::Docker>,
    on_host: bool,
) -> ghostship_proto::Stats {
    let mut stats = crate::stats::read(current, cpu, now());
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
            stats.drives = crate::drives::read(path, now());
        }
        // eMMC says its own wear through the kernel: no timer needed.
        stats.drives.extend(crate::drives::emmc(&current.sys_dir));
        stats.drives.truncate(crate::drives::MAX_DRIVES);
    }
    if let Some(path) = &current.updates_file {
        stats.updates = crate::updates::read(path, now());
    }
    // Which alerts are aimed at this machine (#81).
    if on_host && current.allows("suricata") {
        stats.addresses = crate::own_addresses::read(&current.proc_dir);
    }
    stats
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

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
            bottleship: bottleship.to_string(),
            allowed: Vec::new(),
            data: data.to_path_buf(),
            proc_dir: std::path::PathBuf::new(),
            sys_dir: std::path::PathBuf::new(),
            disks_dir: std::path::PathBuf::new(),
            socket: String::new(),
            systemd: None,
            subnets: Vec::new(),
            suricata_eve: None,
            quadlets: Vec::new(),
            compose: Vec::new(),
            ssh_file: None,
            drives_file: None,
            updates_file: None,
            heartbeat: None,
            units: Vec::new(),
            checks: Vec::new(),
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

//! Ghostship, the Bottleship agent (step 44). One per machine: it dials out to
//! Bottleship (no open port), pairs with a one-time code, and reports this
//! machine's readings over an encrypted, authenticated channel.

use std::path::Path;
use std::time::Duration;

mod approve;
mod away;
mod bus;
mod by_code;
mod certs;
mod checks;
mod config;
mod consoles;
mod details;
// The container engine lives in its own crate (C5 task 1); these names keep
// `crate::containers` and friends working for the rest of Ghostship.
use ghostship_engine::{containers, systemd, update, usage};
mod drives;
mod engine_answers;
mod gpus;
mod health;
mod host_accounts;
mod host_change;
mod host_disks;
mod host_live;
mod host_log;
mod host_network;
mod host_trial;
mod hostwatch;
mod inventory;
mod journal;
mod link;
mod lldp;
mod names;
mod neighbours;
mod neighbours6;
mod own_addresses;
mod own_data;
mod own_file;
mod progress;
mod registries;
mod registry;
mod scans;
mod seat;
mod self_update;
mod services;
mod snmp;
mod stack_change;
mod stacks;
mod stats;
mod suricata;
mod system;
mod totp;
mod units;
mod update_check;
mod updates;
mod vms;
mod wake;
mod watch;
mod wifi;
mod winding_down;

const HELP: &str = "Ghostship, the Bottleship agent.

  ghostship                run (in its container)
  ghostship pair <code>    pair with Bottleship by hand, using the code it shows
                           (usually not needed: GHOSTSHIP_PAIR_CODE pairs on the
                           first start). With - instead of the code, the code is
                           read from standard input, so it is in no process list.
  ghostship qr             show the QR code for an authenticator app, so
                           Bottleship can ask for its code before a change
  ghostship unpair         forget Bottleship's keys
  ghostship status         say whether it is paired, and what it may do
  ghostship healthcheck    exit 0 if it is running and, once paired, in touch with
                           Bottleship (what the container's health line runs)
  ghostship unlock         let Bottleship change what is allowed, for 15 minutes
  ghostship lock           stop Bottleship changing what is allowed, now
  ghostship allow reset    go back to what GHOSTSHIP_ALLOW says (and lock)
  ghostship passkey add <line>   let a passkey approve changes (the pk1: line
                           Bottleship shows); passkey list, passkey forget

Settings (environment): GHOSTSHIP_BOTTLESHIP (Bottleship's address),
GHOSTSHIP_PAIR_CODE (the code from Bottleship: pairs on the first start, then
ignored),
GHOSTSHIP_ALLOW (what this machine lets Bottleship do: the words are listed
below),
GHOSTSHIP_PASSKEY (pk1: lines of passkeys that may approve changes),
GHOSTSHIP_SUBNET (for sweep), GHOSTSHIP_SURICATA_EVE (for suricata: Suricata's
eve.json in a read-only mount),
GHOSTSHIP_NAME, GHOSTSHIP_DATA (/data), GHOSTSHIP_SOCKET
(/var/run/docker.sock), GHOSTSHIP_DISKS (/disks: one folder per disk),
GHOSTSHIP_QUADLETS (quadlet folders read for the container map, up to 4),
GHOSTSHIP_COMPOSE (compose folders host watch watches, up to 4),
GHOSTSHIP_SSH_FILE (the failed SSH logins file the host's timer writes),
GHOSTSHIP_DRIVES_FILE (for drives: the SMART file the host's timer writes),
GHOSTSHIP_STACKS (folders Ghostship writes quadlet stacks in, up to 4; needs
stack_write and GHOSTSHIP_SYSTEMD), GHOSTSHIP_COMPOSE_STACKS (the one folder
for compose stacks Ghostship owns, at the same path as on the host).";

/// `words` with commas, in lines of at most 76 letters, each after two
/// spaces.
fn wrapped(words: &[&str]) -> String {
    let mut lines: Vec<String> = Vec::new();
    for (at, word) in words.iter().enumerate() {
        let piece = if at + 1 == words.len() {
            (*word).to_string()
        } else {
            format!("{word},")
        };
        match lines.last_mut() {
            Some(line) if line.len() + 1 + piece.len() <= 76 => {
                line.push(' ');
                line.push_str(&piece);
            }
            _ => lines.push(format!("  {piece}")),
        }
    }
    lines.join("\n")
}

/// The help, with every word `GHOSTSHIP_ALLOW` takes: read from the list
/// Ghostship itself checks against, so none is left out.
fn help() -> String {
    let host_only = ghostship_proto::HOST_ONLY_WORDS;
    let others: Vec<&str> = ghostship_proto::ALLOW_WORDS
        .iter()
        .copied()
        .filter(|word| !host_only.contains(word))
        .collect();
    format!(
        "{HELP}\n\nWhat GHOSTSHIP_ALLOW takes (default {}):\n{}\n\nOnly GHOSTSHIP_ALLOW on this machine can give these (Bottleship can never\nadd them):\n{}",
        config::DEFAULT_ALLOW,
        wrapped(&others),
        wrapped(&host_only)
    )
}

/// What is still being written when Ghostship is told to stop gets this long.
const WRITING: Duration = Duration::from_secs(1);

fn main() -> std::process::ExitCode {
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("Ghostship couldn't start: {error}");
            return std::process::ExitCode::FAILURE;
        }
    };
    let code = runtime.block_on(command());
    // Waiting work is dropped where it is; a file being put in place on
    // another thread is finished first.
    runtime.shutdown_timeout(WRITING);
    code
}

async fn command() -> std::process::ExitCode {
    // TLS for a Bottleship behind https.
    let _ = rustls::crypto::ring::default_provider().install_default();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let settings = match config::Settings::from_env() {
        Ok(settings) => settings,
        Err(why) => {
            eprintln!("{why}");
            return std::process::ExitCode::FAILURE;
        }
    };
    if let Err(why) = approve::from_env() {
        eprintln!("{why}");
        return std::process::ExitCode::FAILURE;
    }
    let done = match args.first().map(String::as_str) {
        None | Some("run") => {
            // An update cut short by this is put right at the next start,
            // from its journal, as after a kill. Work with no journal gets a
            // few seconds to end.
            let data = settings.data.clone();
            let mut running = std::pin::pin!(run(settings));
            let told = tokio::select! {
                biased;
                () = told_to_stop() => true,
                () = &mut running => false,
            };
            if told {
                eprintln!("Ghostship was told to stop.");
                // Asked to, by the host's own people or by an update: noted,
                // so that the next start doesn't take it for a crash.
                ghostship_engine::import_files::stopping(&data);
                winding_down::GATE.close();
                winding_down::GATE
                    .finish(winding_down::WAIT, running)
                    .await;
            }
            Ok(())
        }
        Some("pair") => match args.get(1) {
            Some(code) if code == "-" => match code_from(std::io::stdin()) {
                Ok(code) => pair(&settings, &code).await,
                Err(why) => Err(why),
            },
            Some(code) => pair(&settings, code).await,
            None => Err("Give the code: ghostship pair XXXX-XXXX-XXXX-XXXX".to_string()),
        },
        Some("qr") => show_qr(&settings),
        Some("unpair") => config::Paired::forget(&settings.state_file())
            .inspect(|()| {
                away::forget(&settings.data);
                watch::forget(&settings.data);
                hostwatch::forget_sent(&settings.data);
            })
            .map(|()| {
                println!(
                    "Ghostship forgot Bottleship's keys. Remove this machine in Bottleship too."
                )
            })
            .map_err(|error| error.to_string()),
        Some("lock") => change_state(&settings, |paired, _| {
            paired.unlocked_until = None;
            "Locked: Bottleship can't change what this machine allows."
        }),
        Some("unlock") => change_state(&settings, |paired, now| {
            paired.unlocked_until = Some(now + config::UNLOCK_SECONDS);
            paired.wrong_codes.clear();
            paired.codes_refused = false;
            "Bottleship may change what this machine allows for the next 15 minutes."
        }),
        Some("allow") if args.get(1).map(String::as_str) == Some("reset") => {
            change_state(&settings, |paired, _| {
                paired.allowed = None;
                paired.code_on.clear();
                paired.code_off.clear();
                paired.unlocked_until = None;
                "Back to what GHOSTSHIP_ALLOW says, and locked."
            })
        }
        Some("passkey") => match (args.get(1).map(String::as_str), args.get(2)) {
            (Some("add"), Some(line)) => approve::add(&settings.data, line).map(|()| {
                println!("Added. That passkey may now approve changes to what this host allows.")
            }),
            (Some("list"), None) => {
                for key in approve::keys(&settings.data) {
                    println!("{key}");
                }
                Ok(())
            }
            (Some("forget"), None) => approve::forget(&settings.data).map(|()| {
                println!("Forgot the added passkeys. Those in GHOSTSHIP_PASSKEY stay until it is changed.")
            }),
            _ => Err("ghostship passkey add <pk1: line>, list, or forget".to_string()),
        },
        Some("status") => status(&settings),
        // The helper container's own command ("Update Ghostship").
        Some(self_update::COMMAND) => match (args.get(1), args.get(2)) {
            (Some(socket), Some(data)) => {
                let mut settings = settings.clone();
                settings.data = data.into();
                self_update::helper::run(&settings, socket).await
            }
            _ => Err("ghostship self-update is what the update's helper runs".to_string()),
        },
        Some("healthcheck") => health::check(&settings).map(|said| println!("{said}")),
        // Asked for: not a failure.
        Some("help" | "--help" | "-h") => {
            println!("{}", help());
            Ok(())
        }
        Some(_) => Err(help()),
    };
    match done {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// Its file is an old one ([`ghostship_proto::FEATURE_OLD_FILE`]).
const OLD_FILE: &str = "Ghostship's file is an old one: replace it. In Bottleship, this host's page in Host settings has the new file.";

/// Runs for ever: waits to be paired, then stays connected, trying again
/// after a growing wait (1 second up to a minute) when the connection drops.
async fn run(settings: config::Settings) {
    // Podman 4.9 gives a new data volume to Ghostship's user only at its
    // second start. Without it nothing can be saved, so it stops, and its
    // service starts it again. Not at once: systemd gives up on a service
    // that ends 5 times in 10 seconds, and a folder put right later has to
    // work too.
    if let Err(why) = data_ready(&settings.state_file()) {
        eprintln!("{why}");
        let stopped = tokio::time::timeout(STOP_WAIT, told_to_stop())
            .await
            .is_ok();
        std::process::exit(i32::from(!stopped));
    }
    if let Err(error) = ghostship_engine::images::clear_moves(&settings.data) {
        eprintln!("Ghostship could not remove old copies from its data folder: {error}");
    }
    if let Err(error) = ghostship_engine::import_files::begin(
        &settings.data,
        self_update::started_by_update(&settings.data, link::now()),
    ) {
        eprintln!("Ghostship could not remove old copies from its data folder: {error}");
    }
    own_file::started();
    if stats::started_with_old_file(&settings.disks_dir) {
        eprintln!("{OLD_FILE}");
    }
    // Watches the machine the whole time; keeps what happens while
    // Bottleship can't be reached.
    tokio::spawn(away::watch(settings.clone()));
    // The watcher (only if this machine was chosen): tells the owner when
    // Bottleship stops answering.
    tokio::spawn(watch::watch(settings.clone()));
    // Step 44: a sweep of one home subnet each hour, if the host allows it.
    tokio::spawn(neighbours::keep_sweeping(settings.clone()));
    // #73: host watch keeps looking while Bottleship is away.
    tokio::spawn(hostwatch::keep_watching_away(settings.clone()));
    // #71: which images have a newer one at their registry, once a day.
    tokio::spawn(registry::keep_checking(settings.clone()));
    // Step 50: Suricata's alerts, if the host allows it (read-only mount).
    tokio::spawn(suricata::keep_reading(settings.clone()));
    tokio::spawn(services::keep_checking(settings.clone()));
    // The owner's own network checks, if any are listed.
    tokio::spawn(checks::keep_checking(settings.clone()));
    tokio::spawn(checks::keep_beating(settings.clone()));
    // "Update Ghostship": a run whose helper is gone gets one again.
    tokio::spawn(self_update::host::keep_resumed(settings.clone()));
    // The heartbeat `ghostship healthcheck` reads.
    tokio::spawn(health::keep_writing(settings.clone()));
    // #444: the code from Bottleship's start file pairs this machine on
    // its first start. Once paired, it is ignored (a restart never pairs
    // again).
    if config::Paired::load(&settings.state_file()).is_none()
        && let Some(code) = start_file_code()
    {
        pair_on_first_start(&settings, &code).await;
    }
    tokio::spawn(keep_settling(settings.clone()));
    // A stop in the middle of a stack change leaves its compose helper.
    tokio::spawn(sweep_helpers(settings.clone()));
    tokio::spawn(say_roots_over_data(settings.clone()));
    let mut wait = 1;
    let mut said_unpaired = false;
    loop {
        // An update cut short (Ghostship or the machine stopped) is undone
        // first.
        settle_cut_short(&settings).await;
        let Some(paired) = config::Paired::load(&settings.state_file()) else {
            if !said_unpaired {
                eprintln!(
                    "Not paired yet. In Bottleship, add this machine and start Ghostship with the file it shows (GHOSTSHIP_PAIR_CODE), or run: podman exec ghostship ghostship pair <code> (or docker exec ...)"
                );
                said_unpaired = true;
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
            continue;
        };
        said_unpaired = false;
        let mut paired = paired;
        if paired.forget_old_offs(&settings)
            && let Err(error) = paired.save(&settings.state_file())
        {
            eprintln!("The state couldn't be saved: {error}");
        }
        let ended = link::connect(&settings, &paired).await;
        away::set_session(None);
        away::keep_unheard(&settings.data);
        consoles::close_all();
        match ended {
            link::Ended::Forgotten => {
                // Nothing kept for a Bottleship that forgot this machine.
                away::forget(&settings.data);
                watch::forget(&settings.data);
                hostwatch::forget_sent(&settings.data);
                wait = 1;
            }
            link::Ended::Lost { lasted, why } => {
                if lasted > 60 {
                    wait = 1;
                }
                // New network settings on trial: there is only a minute to
                // press Keep.
                if host_trial::now().0.is_some() {
                    wait = wait.min(2);
                }
                eprintln!("Not connected to Bottleship ({why}). Trying again in {wait} s.");
                tokio::time::sleep(Duration::from_secs(wait)).await;
                wait = (wait * 2).min(60);
            }
        }
    }
}

/// A bind root that holds Ghostship's own data is said in the log, once. It
/// still starts: a stack or container can't have the data folder itself.
async fn say_roots_over_data(settings: config::Settings) {
    if settings.stack_bind_roots.is_empty() {
        return;
    }
    let own = own_data::read(&settings, None, &containers::own_id()).await;
    for root in own.roots_over_data(&settings.stack_bind_roots) {
        eprintln!(
            "The bind root {root} holds Ghostship's own data folder, or is in it. That folder is given to no stack or container, and one above it only with \"stack_powers\": better keep them apart."
        );
    }
}

/// The helper a stop left may still be at work at the next start: looked for
/// again a minute later, and once no helper runs that long.
async fn sweep_helpers(settings: config::Settings) {
    let started = link::now();
    for wait in [0, 60, ghostship_engine::compose::HELPER_SECONDS] {
        tokio::time::sleep(Duration::from_secs(wait)).await;
        if settings.allows_now("containers")
            && let Ok(docker) = containers::connect(&settings.socket)
        {
            ghostship_engine::compose::sweep_helpers(&docker, started).await;
        }
    }
}

/// Undoes (or finishes) an update that was cut short and keeps what came of
/// it for Bottleship; `true` once one is settled. One at a time: a result
/// still being found mustn't be told as unknown.
async fn settle_cut_short(settings: &config::Settings) -> bool {
    static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    static SAID: std::sync::Mutex<Option<(String, std::time::Instant)>> =
        std::sync::Mutex::new(None);
    let _one = ONE.lock().await;
    let mut ended = None;
    if let Ok(docker) = containers::connect(&settings.socket)
        && let Some(found) = update::recover(&docker, &settings.data).await
    {
        let mut said = SAID
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if worth_saying(said.as_ref(), &found.said, std::time::Instant::now()) {
            eprintln!("{}", found.said);
            *said = Some((found.said, std::time::Instant::now()));
        }
        ended = found.ended.map(|(name, outcome)| {
            let (outcome, message) = outcome.report(&name);
            (name, outcome, message)
        });
    }
    let settled = ended.is_some();
    // Bottleship is told what came of it with the next summary.
    away::end_cut_short(
        &settings.data,
        ended,
        update::left_over(&settings.data).as_deref(),
        link::now(),
    );
    settled
}

/// The same words again only once an hour.
fn worth_saying(
    last: Option<&(String, std::time::Instant)>,
    said: &str,
    now: std::time::Instant,
) -> bool {
    last.is_none_or(|(before, at)| before != said || now.duration_since(*at) >= SAY_AGAIN)
}
const SAY_AGAIN: Duration = Duration::from_secs(60 * 60);

/// How soon an update left half way is tried again, and how far apart at most.
const SETTLE_AGAIN: (Duration, Duration) = (Duration::from_secs(60), Duration::from_secs(10 * 60));

/// The loop above stays in its session while connected: an update left half
/// way then is tried again from here, only while there is one.
async fn keep_settling(settings: config::Settings) {
    let (first, most) = SETTLE_AGAIN;
    let mut wait = first;
    loop {
        tokio::time::sleep(wait).await;
        if update::running() || update::left_over(&settings.data).is_none() {
            wait = first;
        } else if settle_cut_short(&settings).await {
            away::tell_soon();
            wait = first;
        } else {
            wait = (wait * 2).min(most);
        }
    }
}

/// How long an unpaired Ghostship that can't write waits before it stops.
const STOP_WAIT: Duration = Duration::from_secs(3);

/// Ends when this process is asked to stop. In a container it is process 1,
/// which the kernel only stops by a signal it listens for.
async fn told_to_stop() {
    use tokio::signal::unix::{SignalKind, signal};
    let (Ok(mut stop), Ok(mut interrupt)) = (
        signal(SignalKind::terminate()),
        signal(SignalKind::interrupt()),
    ) else {
        return std::future::pending().await;
    };
    tokio::select! {
        _ = stop.recv() => {}
        _ = interrupt.recv() => {}
    }
}

/// Not paired and not allowed to write in its data folder: it can't pair.
fn data_ready(state: &Path) -> Result<(), String> {
    if config::Paired::load(state).is_some() {
        return Ok(());
    }
    match config::Paired::can_save(state) {
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => Err(format!(
            "Ghostship can't write in {} yet, so it can't pair. It stops, for its service to start it again. If it doesn't come back, start it again. If this message keeps coming back, give that folder to the user Ghostship runs as.",
            state.parent().unwrap_or(state).display()
        )),
        _ => Ok(()),
    }
}

/// The code the start file gives (`GHOSTSHIP_PAIR_CODE`), if any.
fn start_file_code() -> Option<String> {
    std::env::var("GHOSTSHIP_PAIR_CODE")
        .ok()
        .map(|code| code.trim().to_string())
        .filter(|code| !code.is_empty())
}

/// How long a start file's code is worth trying: Bottleship's codes last
/// 10 minutes.
const PAIR_CODE_LASTS: Duration = Duration::from_secs(10 * 60);

/// Pairs with the start file's code (#444). Bottleship not answering yet
/// (the machine's network may still be coming up) is tried again, with a
/// growing wait, while the code can still work; a refused code is said
/// once and never sent again, so a bad file can't keep calling Bottleship.
/// Either way Ghostship goes on running.
async fn pair_on_first_start(settings: &config::Settings, code: &str) {
    let started = tokio::time::Instant::now();
    let mut wait = 5;
    loop {
        match link::pair(settings, code).await {
            Ok((paired, _)) => {
                forget_before_pairing(settings);
                eprintln!(
                    "Paired with Bottleship at {} (machine {}). To let Bottleship change what this machine allows later, run ghostship qr on it once and scan the code.",
                    paired.bottleship, paired.machine
                );
                return;
            }
            Err(link::PairFailed::Refused(why)) => {
                eprintln!(
                    "GHOSTSHIP_PAIR_CODE didn't pair: {why} Ghostship keeps running unpaired; pair it by hand with ghostship pair <code>."
                );
                return;
            }
            Err(link::PairFailed::Unreachable(why)) => {
                if started.elapsed() + Duration::from_secs(wait) >= PAIR_CODE_LASTS {
                    eprintln!(
                        "GHOSTSHIP_PAIR_CODE didn't pair: Bottleship couldn't be reached in 10 minutes ({why}). Make a new code in Bottleship and pair by hand with ghostship pair <code>."
                    );
                    return;
                }
                eprintln!("Couldn't reach Bottleship to pair ({why}). Trying again in {wait} s.");
                tokio::time::sleep(Duration::from_secs(wait)).await;
                wait = (wait * 2).min(60);
            }
        }
    }
}

/// A new pairing starts with nothing kept from before.
fn forget_before_pairing(settings: &config::Settings) {
    away::forget(&settings.data);
    watch::forget(&settings.data);
}

/// The code `ghostship pair -` reads: the first line of standard input, at
/// most 200 bytes of it, without its spaces.
fn code_from(input: impl std::io::Read) -> Result<String, String> {
    use std::io::BufRead;
    let mut line = String::new();
    std::io::BufReader::new(input.take(200))
        .read_line(&mut line)
        .map_err(|error| format!("The code couldn't be read from standard input: {error}"))?;
    let code = line.trim();
    if code.is_empty() {
        return Err("No code came in on standard input.".to_string());
    }
    Ok(code.to_string())
}

async fn pair(settings: &config::Settings, code: &str) -> Result<(), String> {
    let (paired, _) = link::pair(settings, code)
        .await
        .map_err(|why| why.to_string())?;
    forget_before_pairing(settings);
    println!("Paired with Bottleship at {}.", paired.bottleship);
    println!();
    println!("To let Bottleship change what this machine allows, run ghostship qr once and");
    println!("scan the code with an authenticator app. Readings work without it.");
    Ok(())
}

/// `ghostship qr` (#444 B): the authenticator QR code and key, shown on
/// this machine only, when wanted. From then on Bottleship may ask for its
/// codes.
fn show_qr(settings: &config::Settings) -> Result<(), String> {
    let path = settings.state_file();
    let mut paired = config::Paired::load(&path).ok_or("Not paired.")?;
    let uri = link::authenticator_uri(settings, &paired.totp_secret);
    println!("Scan this with an authenticator app (like the one you use for two-factor).");
    println!("Bottleship asks for its 6-digit code before it changes what this machine allows.");
    println!("Its secret stays on this machine only.");
    println!();
    print!("{}", qr(&uri));
    println!();
    println!("Or type this key into the app: {}", paired.totp_secret);
    if !paired.qr_shown {
        paired.qr_shown = true;
        paired.save(&path).map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// Changes the saved state from the host's own shell (which is the
/// authority over this machine).
fn change_state(
    settings: &config::Settings,
    change: impl Fn(&mut config::Paired, i64) -> &'static str,
) -> Result<(), String> {
    let path = settings.state_file();
    let mut paired = config::Paired::load(&path).ok_or("Not paired.")?;
    // The same in the copy a put-back would use, or it would be undone.
    let copy = self_update::copy_of(&settings.data, "ghostship.json");
    if let Some(mut kept) = config::Paired::load(&copy) {
        change(&mut kept, link::now());
        kept.save(&copy).map_err(|error| error.to_string())?;
    }
    let said = change(&mut paired, link::now());
    paired.save(&path).map_err(|error| error.to_string())?;
    println!("{said}");
    Ok(())
}

fn status(settings: &config::Settings) -> Result<(), String> {
    let allowed = match config::Paired::load(&settings.state_file()) {
        Some(paired) => {
            println!(
                "Paired with Bottleship at {} (machine {}).",
                paired.bottleship, paired.machine
            );
            let allowed = paired.allowed(settings);
            println!("Allowed: {}", allowed.join(", "));
            if paired.unlocked(link::now()) {
                println!("Bottleship may change what is allowed (unlocked).");
            }
            allowed
        }
        None => {
            data_ready(&settings.state_file())?;
            println!("Not paired.");
            println!("Allowed: {}", settings.allowed.join(", "));
            settings.allowed.clone()
        }
    };
    if stats::started_with_old_file(&settings.disks_dir) {
        println!("{OLD_FILE}");
    }
    // With the container list allowed: whether this account can open the
    // engine's socket, and what it found when it can't (#549).
    if allowed.iter().any(|word| word == "containers") {
        ghostship_engine::trouble::check_socket(&settings.socket)?;
        println!(
            "Container socket {}: Ghostship's account can open it.",
            settings.socket
        );
    }
    Ok(())
}

/// A QR code drawn with half-block characters: two rows per line, dark on
/// light, with the quiet border scanners need.
fn qr(text: &str) -> String {
    let Ok(code) = qrcodegen::QrCode::encode_text(text, qrcodegen::QrCodeEcc::Medium) else {
        return String::new();
    };
    let border = 2;
    let size = code.size();
    let dark = |x: i32, y: i32| x >= 0 && y >= 0 && x < size && y < size && code.get_module(x, y);
    let mut out = String::new();
    let mut y = -border;
    while y < size + border {
        for x in -border..size + border {
            out.push(match (dark(x, y), dark(x, y + 1)) {
                (false, false) => '█',
                (true, false) => '▄',
                (false, true) => '▀',
                (true, true) => ' ',
            });
        }
        out.push('\n');
        y += 2;
    }
    out
}

#[cfg(test)]
mod settle_tests {
    #[test]
    fn the_same_words_are_logged_again_only_after_a_while() {
        let start = std::time::Instant::now();
        let last = ("still left".to_string(), start);
        assert!(super::worth_saying(None, "still left", start));
        assert!(!super::worth_saying(Some(&last), "still left", start));
        assert!(super::worth_saying(Some(&last), "another reason", start));
        assert!(super::worth_saying(
            Some(&last),
            "still left",
            start + super::SAY_AGAIN
        ));
    }
}

#[cfg(test)]
mod help_tests {
    #[test]
    fn the_help_lists_every_word_a_machine_can_allow() {
        let help = super::help();
        for word in ghostship_proto::ALLOW_WORDS {
            let listed = help
                .split(|letter: char| !(letter.is_ascii_alphanumeric() || letter == '_'))
                .any(|part| part == *word);
            assert!(listed, "{word}");
        }
        let words = super::wrapped(ghostship_proto::ALLOW_WORDS);
        assert!(
            words.lines().all(|line| line.len() <= 78),
            "a line is too long"
        );
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod pair_code_tests {
    use super::{code_from, data_ready};

    #[test]
    fn a_data_folder_that_refuses_writing_is_said() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let state = folder.path().join("ghostship.json");
        assert!(data_ready(&state).is_ok());
        // Left behind by a process that was cut off: removed.
        for left in [
            "json.trial".to_string(),
            format!("json.trial-{}", std::process::id()),
        ] {
            std::fs::write(state.with_extension(left), "").unwrap();
        }
        assert!(data_ready(&state).is_ok());
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
        let mode = |mode| {
            std::fs::set_permissions(folder.path(), std::fs::Permissions::from_mode(mode)).unwrap();
        };
        mode(0o500);
        // Root may write there anyway.
        let refused = crate::config::Paired::can_save(&state).is_err();
        assert_eq!(data_ready(&state).is_err(), refused);
        mode(0o700);
    }

    #[test]
    fn the_code_is_the_first_line_of_standard_input() {
        assert_eq!(
            code_from(&b"AAAA-BBBB-CCCC-DDDD\nmore\n"[..]).as_deref(),
            Ok("AAAA-BBBB-CCCC-DDDD")
        );
        assert_eq!(
            code_from(&b"  AAAA-BBBB  \r\n"[..]).as_deref(),
            Ok("AAAA-BBBB")
        );
        assert!(code_from(&b""[..]).is_err());
        assert!(code_from(&b"\n\n"[..]).is_err());
        // Never more than 200 bytes are read.
        let long = "A".repeat(5_000);
        assert!(code_from(long.as_bytes()).is_ok_and(|code| code.len() == 200));
    }
}

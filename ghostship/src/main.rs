//! Ghostship, the Bottleship agent (step 44). One per machine: it dials out to
//! Bottleship (no open port), pairs with a one-time code, and reports this
//! machine's readings over an encrypted, authenticated channel.

use std::time::Duration;

mod away;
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
mod host_live;
mod hostwatch;
mod inventory;
mod link;
mod lldp;
mod names;
mod neighbours;
mod neighbours6;
mod own_addresses;
mod registries;
mod registry;
mod scans;
mod seat;
mod services;
mod snmp;
mod stack_change;
mod stacks;
mod stats;
mod suricata;
mod totp;
mod units;
mod update_check;
mod updates;
mod vms;
mod wake;
mod watch;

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

Settings (environment): GHOSTSHIP_BOTTLESHIP (Bottleship's address),
GHOSTSHIP_PAIR_CODE (the code from Bottleship: pairs on the first start, then
ignored),
GHOSTSHIP_ALLOW (default stats,temperatures,disks; also containers,
start, stop, restart, kill, pause, healthcheck, rename, reconfigure, remove, processes, create, storage_create, events, images, logs, update, watch, devices,
sweep, suricata, gpus, drives),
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

#[tokio::main]
async fn main() -> std::process::ExitCode {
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
    let done = match args.first().map(String::as_str) {
        None | Some("run") => {
            run(settings).await;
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
                paired.unlocked_until = None;
                "Back to what GHOSTSHIP_ALLOW says, and locked."
            })
        }
        Some("status") => status(&settings),
        Some("healthcheck") => health::check(&settings).map(|said| println!("{said}")),
        Some(_) => Err(HELP.to_string()),
    };
    match done {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// Runs for ever: waits to be paired, then stays connected, trying again
/// after a growing wait (1 second up to a minute) when the connection drops.
async fn run(settings: config::Settings) {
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
    let mut wait = 1;
    let mut said_unpaired = false;
    loop {
        // An update cut short (Ghostship or the machine stopped) is undone
        // first, and tried again each time until it is.
        if let Ok(docker) = containers::connect(&settings.socket)
            && let Some(said) = update::recover(&docker, &settings.data).await
        {
            eprintln!("{said}");
        }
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
        let ended = link::connect(&settings, &paired).await;
        away::set_session(None);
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
                eprintln!("Not connected to Bottleship ({why}). Trying again in {wait} s.");
                tokio::time::sleep(Duration::from_secs(wait)).await;
                wait = (wait * 2).min(60);
            }
        }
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
    change: impl FnOnce(&mut config::Paired, i64) -> &'static str,
) -> Result<(), String> {
    let path = settings.state_file();
    let mut paired = config::Paired::load(&path).ok_or("Not paired.")?;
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
            println!("Not paired.");
            println!("Allowed: {}", settings.allowed.join(", "));
            settings.allowed.clone()
        }
    };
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
mod pair_code_tests {
    use super::code_from;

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

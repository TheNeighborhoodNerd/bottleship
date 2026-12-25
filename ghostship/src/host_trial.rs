//! New network settings on trial (0.0.6): NetworkManager makes a checkpoint
//! first and goes back to it by itself after a minute, even if Ghostship is
//! gone by then. The new settings are only in memory until someone presses
//! Keep, so a restart of the machine brings the old ones back too.

use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use ghostship_proto::host_changes::{self as changes, CardAsk, TRIAL_SECONDS};
use tokio::sync::Notify;
use zbus::{Connection, OwnedObjectPath, OwnedVariant, Variant};

use crate::bus;
use crate::host_network::{self, MISSING, Profile, SERVICE};

const MANAGER_PATH: &str = "/org/freedesktop/NetworkManager";
const DEVICE: &str = "org.freedesktop.NetworkManager.Device";
const PROFILE: &str = "org.freedesktop.NetworkManager.Settings.Connection";
/// Update2's flags: kept on disk, or only until the machine restarts.
const TO_DISK: u32 = 0x1;
const IN_MEMORY: u32 = 0x2;

/// Long enough for the answer to leave before the card changes.
const ANSWER_FIRST: Duration = Duration::from_millis(700);

#[derive(Debug, Clone)]
struct Trial {
    checkpoint: String,
    profile: String,
    until: Instant,
}

static TRIAL: Mutex<Option<Trial>> = Mutex::new(None);
/// Why the last trial didn't start after all, for the page.
static FAILED: Mutex<Option<String>> = Mutex::new(None);

/// The machine's address may be another one now: the link to Bottleship
/// starts again rather than wait for the old one to be given up.
pub static MOVED: LazyLock<Notify> = LazyLock::new(Notify::new);

/// The trial that still runs. One that ran out is only cleared by its own
/// timer ([`trial_was`]), which then has the link start again.
fn trial() -> Option<Trial> {
    TRIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
        .filter(|trial| trial.until > Instant::now())
}

fn set(new: Option<Trial>) {
    *TRIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = new;
}

fn set_failed(why: Option<String>) {
    *FAILED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = why;
}

/// Seconds left of a trial, and why the last one didn't start.
pub fn now() -> (Option<u32>, Option<String>) {
    let left = trial().map(|trial| {
        let left = trial.until.saturating_duration_since(Instant::now());
        u32::try_from(left.as_secs()).unwrap_or(0)
    });
    let failed = FAILED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    (left, failed)
}

fn said(error: &zbus::Error) -> String {
    bus::said(error, "NetworkManager", MISSING)
}

fn owned(value: Variant<'_>) -> Result<OwnedVariant, String> {
    value
        .try_to_owned()
        .map_err(|_| "Ghostship couldn't put the settings together".to_string())
}

/// The profile with its IPv4 part set as asked. NetworkManager gives each
/// list twice, in an old form and a new one: the old ones go.
pub fn changed(mut profile: Profile, ask: &CardAsk) -> Result<Profile, String> {
    let four = profile.entry("ipv4".to_string()).or_default();
    match bus::text(four, "method").as_str() {
        "auto" | "manual" => {}
        _ => {
            return Err(
                "this card's address is set in a way Bottleship doesn't change".to_string(),
            );
        }
    }
    for old in ["addresses", "address-data", "gateway", "dns", "dns-data"] {
        four.remove(old);
    }
    // The route list's old form would win over the new one it repeats.
    if four.contains_key("route-data") {
        four.remove("routes");
    }
    let mut put = |name: &str, value: Variant<'_>| -> Result<(), String> {
        four.insert(name.to_string(), owned(value)?);
        Ok(())
    };
    put(
        "method",
        Variant::from(if ask.automatic { "auto" } else { "manual" }),
    )?;
    if !ask.automatic {
        let address: HashMap<String, Variant<'_>> = HashMap::from([
            ("address".to_string(), Variant::from(ask.address.as_str())),
            ("prefix".to_string(), Variant::from(u32::from(ask.prefix))),
        ]);
        put("address-data", Variant::from(vec![address]))?;
        if !ask.router.is_empty() {
            put("gateway", Variant::from(ask.router.as_str()))?;
        }
    }
    // As NetworkManager has always taken them: the address's bytes in order.
    let servers: Vec<u32> = ask
        .name_servers
        .iter()
        .filter_map(|server| server.parse::<Ipv4Addr>().ok())
        .map(|server| u32::from_ne_bytes(server.octets()))
        .collect();
    put("ignore-auto-dns", Variant::from(!servers.is_empty()))?;
    if !servers.is_empty() {
        put("dns", Variant::from(servers))?;
    }
    Ok(profile)
}

async fn update(bus: &Connection, path: &str, settings: &Profile, flags: u32) -> zbus::Result<()> {
    let _: HashMap<String, OwnedVariant> = bus::proxy(bus, SERVICE, path, PROFILE)
        .await?
        .call(
            "Update2",
            &(settings, flags, HashMap::<String, OwnedVariant>::new()),
        )
        .await?;
    Ok(())
}

async fn roll_back(bus: &Connection, checkpoint: &str) -> zbus::Result<()> {
    let path = zbus::ObjectPath::try_from(checkpoint)?;
    let _: HashMap<String, u32> = bus::proxy(bus, SERVICE, MANAGER_PATH, SERVICE)
        .await?
        .call("CheckpointRollback", &(path,))
        .await?;
    Ok(())
}

/// Starts a trial. It answers before the card changes: the answer may go
/// over that very card.
pub async fn start(bus: &Connection, address: &str, ask: &CardAsk) -> Result<String, String> {
    changes::card_ok(ask)?;
    if trial().is_some() {
        return Err("other new settings are on trial: keep them or go back first".to_string());
    }
    set_failed(None);
    let objects = host_network::objects(bus).await?;
    let sheet = host_network::read(bus).await?;
    if !sheet
        .cards
        .iter()
        .any(|card| card.name == ask.card && changes::may_change_card(card))
    {
        return Err("this card can't be changed from Bottleship".to_string());
    }
    let (device, path) = host_network::place_of(&objects, &ask.card)
        .ok_or("this card can't be changed from Bottleship")?;
    let old = host_network::profile(bus, &path)
        .await
        .map_err(|e| said(&e))?;
    let new = changed(old, ask)?;
    let device_path =
        zbus::ObjectPath::try_from(device.as_str()).map_err(|_| "this card has no place")?;
    let checkpoint: OwnedObjectPath = bus::proxy(bus, SERVICE, MANAGER_PATH, SERVICE)
        .await
        .map_err(|e| said(&e))?
        .call(
            "CheckpointCreate",
            &(vec![device_path], TRIAL_SECONDS, 0_u32),
        )
        .await
        .map_err(|e| said(&e))?;
    let checkpoint = checkpoint.as_str().to_string();
    let until = Instant::now() + Duration::from_secs(TRIAL_SECONDS.into());
    if let Err(error) = update(bus, &path, &new, IN_MEMORY).await {
        let _ = roll_back(bus, &checkpoint).await;
        return Err(said(&error));
    }
    set(Some(Trial {
        checkpoint: checkpoint.clone(),
        profile: path,
        until,
    }));
    let address = address.to_string();
    tokio::spawn(async move {
        tokio::time::sleep(ANSWER_FIRST).await;
        if let Err(why) = apply(&address, &device).await {
            eprintln!("The new network settings didn't start: {why}");
            set_failed(Some(why));
            set(None);
            if let Ok(bus) = bus::connect(&address).await {
                let _ = roll_back(&bus, &checkpoint).await;
            }
            return;
        }
        MOVED.notify_one();
        // Once NetworkManager has gone back by itself, the address is the
        // old one again.
        tokio::time::sleep(until.saturating_duration_since(Instant::now())).await;
        let ran_out = trial_was(&checkpoint);
        if ran_out {
            eprintln!(
                "Nobody kept the new network settings: this machine went back to the old ones."
            );
            tokio::time::sleep(Duration::from_secs(2)).await;
            MOVED.notify_one();
        }
    });
    Ok(format!(
        "{} has its new settings on trial for one minute: press Keep to keep them",
        ask.card
    ))
}

/// Whether this trial is still the one here (nobody kept or ended it); it
/// is over then.
fn trial_was(checkpoint: &str) -> bool {
    let mut trial = TRIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let same = trial
        .as_ref()
        .is_some_and(|trial| trial.checkpoint == checkpoint);
    if same {
        *trial = None;
    }
    same
}

async fn apply(address: &str, device: &str) -> Result<(), String> {
    let bus = bus::connect(address).await?;
    bus::proxy(&bus, SERVICE, device, DEVICE)
        .await
        .map_err(|e| said(&e))?
        // Empty: what the card's profile says now.
        .call::<_, _, ()>("Reapply", &(Profile::new(), 0_u64, 0_u32))
        .await
        .map_err(|e| said(&e))
}

const OVER: &str = "no new settings are on trial any more: this machine is on the old ones";

pub async fn keep(bus: &Connection) -> Result<String, String> {
    let trial = trial().ok_or(OVER)?;
    let path = zbus::ObjectPath::try_from(trial.checkpoint.as_str()).map_err(|_| OVER)?;
    // First, so it can't go back by itself any more.
    bus::proxy(bus, SERVICE, MANAGER_PATH, SERVICE)
        .await
        .map_err(|e| said(&e))?
        .call::<_, _, ()>("CheckpointDestroy", &(path,))
        .await
        .map_err(|_| OVER.to_string())?;
    set(None);
    update(bus, &trial.profile, &Profile::new(), TO_DISK)
        .await
        .map_err(|e| {
            format!(
                "the new settings stay until this machine restarts, but weren't saved: {}",
                said(&e)
            )
        })?;
    Ok("the new network settings are kept".to_string())
}

/// Answers before going back, as `start` does. Should it fail,
/// NetworkManager still goes back by itself when the minute is over.
pub fn undo(address: &str) -> Result<String, String> {
    let trial = trial().ok_or(OVER)?;
    set(None);
    let address = address.to_string();
    tokio::spawn(async move {
        tokio::time::sleep(ANSWER_FIRST).await;
        let back = match bus::connect(&address).await {
            Ok(bus) => roll_back(&bus, &trial.checkpoint)
                .await
                .map_err(|e| said(&e)),
            Err(why) => Err(why),
        };
        if let Err(why) = back {
            eprintln!(
                "Going back to the old network settings failed, so NetworkManager does it by itself: {why}"
            );
            tokio::time::sleep(trial.until.saturating_duration_since(Instant::now())).await;
        }
        MOVED.notify_one();
    });
    Ok(
        "the host is going back to the old network settings: look again in a few seconds"
            .to_string(),
    )
}

#[cfg(test)]
#[path = "host_trial_tests.rs"]
mod tests;

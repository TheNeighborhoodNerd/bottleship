//! Changes to the host itself (0.0.6), asked of its own services. The link
//! has checked the words and the code; what may be changed is decided here,
//! on what the host says now, and by the host's polkit rule after that.

use std::collections::HashMap;

use ghostship_proto::host_changes::{
    self as changes, AccountAsk, CHANGE_SECONDS, FormatAsk, SystemChange,
};
use zbus::{Connection, OwnedObjectPath, Variant};

use crate::bus;
use crate::config::Settings;
use crate::{host_accounts, host_disks, host_trial};

const BLOCK: &str = "org.freedesktop.UDisks2.Block";
const FILESYSTEM: &str = "org.freedesktop.UDisks2.Filesystem";
const TABLE: &str = "org.freedesktop.UDisks2.PartitionTable";

type Options<'a> = HashMap<&'a str, Variant<'a>>;

/// Does it, or says why not.
pub async fn act(settings: &Settings, change: SystemChange) -> Result<String, String> {
    let time = std::time::Duration::from_secs(CHANGE_SECONDS);
    tokio::time::timeout(time, done(settings, change))
        .await
        .unwrap_or_else(|_| {
            Err("the machine didn't finish in time: it may still be doing it".to_string())
        })
}

async fn done(settings: &Settings, change: SystemChange) -> Result<String, String> {
    let bus = bus::connect(&settings.system_bus).await?;
    match change {
        SystemChange::Mount { device } => mount(&bus, settings, &device).await,
        SystemChange::Unmount { device } => unmount(&bus, &device).await,
        SystemChange::Format(ask) => format(&bus, settings, &ask).await,
        SystemChange::Card(ask) => host_trial::start(&bus, &settings.system_bus, &ask).await,
        SystemChange::KeepCard => host_trial::keep(&bus).await,
        SystemChange::UndoCard => host_trial::undo(&settings.system_bus),
        change => account(&bus, change).await,
    }
}

fn disks_said(error: &zbus::Error) -> String {
    bus::said(error, "UDisks2", host_disks::MISSING)
}

async fn mount(bus: &Connection, settings: &Settings, device: &str) -> Result<String, String> {
    let objects = host_disks::objects(bus).await?;
    let mut sheet = host_disks::whole(&objects, &HashMap::new());
    let uses = host_disks::machine_disks(settings).await?;
    host_disks::mark_machines(&mut sheet, &objects, &uses);
    changes::may_mount(&sheet, device)?;
    if host_disks::used_itself(&objects, &uses, device) {
        return Err("a virtual machine uses this disk".to_string());
    }
    let path = host_disks::path_of(&objects, device).ok_or("this host has no such place")?;
    let place: String = bus::proxy(bus, host_disks::SERVICE, &path, FILESYSTEM)
        .await
        .map_err(|e| disks_said(&e))?
        .call("Mount", &(Options::new(),))
        .await
        .map_err(|e| disks_said(&e))?;
    Ok(format!("mounted {device} at {place}"))
}

async fn unmount(bus: &Connection, device: &str) -> Result<String, String> {
    let objects = host_disks::objects(bus).await?;
    let sheet = host_disks::whole(&objects, &HashMap::new());
    changes::may_unmount(&sheet, device)?;
    // Disks that work as one are mounted through one of them.
    let holder = host_disks::holder(&objects, &sheet, device);
    let path = host_disks::path_of(&objects, &holder).ok_or("this host has no such place")?;
    bus::proxy(bus, host_disks::SERVICE, &path, FILESYSTEM)
        .await
        .map_err(|e| disks_said(&e))?
        .call::<_, _, ()>("Unmount", &(Options::new(),))
        .await
        .map_err(|e| disks_said(&e))?;
    Ok(format!("unmounted {device}"))
}

/// A new partition table with one part over the whole disk.
async fn format(bus: &Connection, settings: &Settings, ask: &FormatAsk) -> Result<String, String> {
    // Asked first: it may take a while, and the disks are read after it.
    let uses = host_disks::machine_disks(settings).await?;
    let objects = host_disks::objects(bus).await?;
    let mut sheet = host_disks::whole(&objects, &HashMap::new());
    host_disks::mark_machines(&mut sheet, &objects, &uses);
    changes::format_ok(&sheet, ask)?;
    let path = host_disks::path_of(&objects, &ask.device).ok_or("this host has no such disk")?;
    bus::proxy(bus, host_disks::SERVICE, &path, BLOCK)
        .await
        .map_err(|e| disks_said(&e))?
        .call::<_, _, ()>("Format", &("gpt", Options::new()))
        .await
        .map_err(|e| disks_said(&e))?;
    let table = bus::proxy(bus, host_disks::SERVICE, &path, TABLE)
        .await
        .map_err(|e| disks_said(&e))?;
    let named: Options<'_> = if ask.label.is_empty() {
        Options::new()
    } else {
        HashMap::from([("label", Variant::from(ask.label.as_str()))])
    };
    // UDisks shows the new table a moment after it wrote it.
    let mut tries = 0;
    loop {
        let made: zbus::Result<OwnedObjectPath> = table
            .call(
                "CreatePartitionAndFormat",
                &(
                    0_u64,
                    0_u64,
                    "",
                    "",
                    Options::new(),
                    ask.kind.word(),
                    named.clone(),
                ),
            )
            .await;
        match made {
            Ok(_) => break,
            Err(error) if bus::not_there_yet(&error) && tries < 10 => {
                tries += 1;
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            }
            Err(error) => {
                return Err(format!(
                    "{} was erased, but not formatted: {}",
                    ask.device,
                    disks_said(&error)
                ));
            }
        }
    }
    Ok(format!("formatted {} as {}", ask.device, ask.kind.word()))
}

fn accounts_said(error: &zbus::Error) -> String {
    bus::said(error, "AccountsService", host_accounts::MISSING)
}

/// Whether someone is signed in, or has programs running, on the host.
async fn signed_in(bus: &Connection, name: &str) -> zbus::Result<bool> {
    let users: Vec<(u32, String, OwnedObjectPath)> = bus::proxy(
        bus,
        "org.freedesktop.login1",
        "/org/freedesktop/login1",
        "org.freedesktop.login1.Manager",
    )
    .await?
    .call("ListUsers", &())
    .await?;
    Ok(users.iter().any(|(_, user, _)| user == name))
}

async fn account(bus: &Connection, change: SystemChange) -> Result<String, String> {
    let sheet = host_accounts::everyone(bus).await?;
    changes::account_ok(&sheet, &change)?;
    let manager = bus::proxy(
        bus,
        host_accounts::SERVICE,
        host_accounts::MANAGER_PATH,
        host_accounts::SERVICE,
    )
    .await
    .map_err(|e| accounts_said(&e))?;
    let (name, add) = match &change {
        SystemChange::AddAccount(ask) => (ask.name.clone(), true),
        SystemChange::SaveAccount(ask) => (ask.name.clone(), false),
        SystemChange::LockAccount { name }
        | SystemChange::UnlockAccount { name }
        | SystemChange::RemoveAccount { name } => (name.clone(), false),
        _ => return Err("this isn't about an account".to_string()),
    };
    // Its name could be a service's, which the list leaves out.
    let found: zbus::Result<OwnedObjectPath> =
        manager.call("FindUserByName", &(name.as_str(),)).await;
    if add {
        if found.is_ok() {
            return Err("there is an account with that name".to_string());
        }
        let SystemChange::AddAccount(ask) = change else {
            return Err("this isn't about an account".to_string());
        };
        let path: OwnedObjectPath = manager
            .call(
                "CreateUser",
                &(
                    ask.name.as_str(),
                    ask.full_name.as_str(),
                    i32::from(ask.admin),
                ),
            )
            .await
            .map_err(|e| accounts_said(&e))?;
        set_password(bus, path.as_str(), &ask)
            .await
            .map_err(|why| {
                format!(
                    "the account {} was made, but without a password: {why}",
                    ask.name
                )
            })?;
        return Ok(format!("added the account {}", ask.name));
    }
    let path = found.map_err(|e| accounts_said(&e))?;
    let all = bus::properties(
        bus,
        host_accounts::SERVICE,
        path.as_str(),
        host_accounts::USER,
    )
    .await
    .map_err(|e| accounts_said(&e))?;
    let Some(now) = host_accounts::person(&all).filter(|person| person.name == name) else {
        return Err("this account isn't changed from Bottleship".to_string());
    };
    let user = bus::proxy(
        bus,
        host_accounts::SERVICE,
        path.as_str(),
        host_accounts::USER,
    )
    .await
    .map_err(|e| accounts_said(&e))?;
    match change {
        SystemChange::SaveAccount(ask) => {
            if ask.full_name != now.full_name {
                user.call::<_, _, ()>("SetRealName", &(ask.full_name.as_str(),))
                    .await
                    .map_err(|e| accounts_said(&e))?;
            }
            if ask.admin != now.admin {
                user.call::<_, _, ()>("SetAccountType", &(i32::from(ask.admin),))
                    .await
                    .map_err(|e| accounts_said(&e))?;
            }
            set_password(bus, path.as_str(), &ask).await?;
            Ok(format!("changed the account {name}"))
        }
        SystemChange::LockAccount { .. } | SystemChange::UnlockAccount { .. } => {
            let lock = matches!(change, SystemChange::LockAccount { .. });
            user.call::<_, _, ()>("SetLocked", &(lock,))
                .await
                .map_err(|e| accounts_said(&e))?;
            let word = if lock { "locked" } else { "unlocked" };
            Ok(format!("{word} the account {name}"))
        }
        SystemChange::RemoveAccount { .. } => {
            // Removing it would leave its programs running as nobody's.
            match signed_in(bus, &name).await {
                Ok(false) => {}
                Ok(true) => {
                    return Err(format!(
                        "the person is signed in, or {name} has programs running on this machine"
                    ));
                }
                Err(_) => {
                    return Err("this machine can't say whether they are signed in".to_string());
                }
            }
            let uid: u64 = bus::get(&all, "Uid").ok_or("this machine doesn't say its number")?;
            let uid = i64::try_from(uid).map_err(|_| "this machine doesn't say its number")?;
            // `false`: its files stay.
            manager
                .call::<_, _, ()>("DeleteUser", &(uid, false))
                .await
                .map_err(|e| accounts_said(&e))?;
            Ok(format!(
                "removed the account {name}; its files are still there"
            ))
        }
        _ => Err("this isn't about an account".to_string()),
    }
}

async fn set_password(bus: &Connection, path: &str, ask: &AccountAsk) -> Result<(), String> {
    let Some(hash) = &ask.password_hash else {
        return Ok(());
    };
    bus::proxy(bus, host_accounts::SERVICE, path, host_accounts::USER)
        .await
        .map_err(|e| accounts_said(&e))?
        // The second is a hint anyone could read: none.
        .call::<_, _, ()>("SetPassword", &(hash.as_str(), ""))
        .await
        .map_err(|e| accounts_said(&e))
}

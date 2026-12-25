//! Each machine's registry logins as its Ghostship last listed them
//! (containers C2, spec 4.5): kept in memory only, never a password (the
//! list has none), sent again by Ghostship each session and after each
//! change.

use std::collections::HashMap;
use std::sync::Mutex;

use ghostship_proto::registries::{MAX_LOGINS, RegistryLogin};

use super::words;

#[allow(clippy::type_complexity)]
static LISTS: Mutex<Option<HashMap<String, (i64, Vec<RegistryLogin>)>>> = Mutex::new(None);

/// Keeps a machine's list, cleaned and cut.
pub fn keep(machine: &str, at: i64, logins: &[RegistryLogin]) {
    let cleaned: Vec<RegistryLogin> = logins
        .iter()
        .take(MAX_LOGINS * 2)
        .map(|login| RegistryLogin {
            registry: login.registry.chars().take(260).collect(),
            username: words::redact(&login.username).chars().take(256).collect(),
            from_host_file: login.from_host_file,
            added_at: login.added_at,
            last_used_at: login.last_used_at,
            last_result: login
                .last_result
                .as_deref()
                .map(|result| words::redact(result).chars().take(200).collect()),
        })
        .collect();
    if let Ok(mut lists) = LISTS.lock() {
        lists
            .get_or_insert_with(HashMap::new)
            .insert(machine.to_string(), (at, cleaned));
    }
}

/// The machine's list and when it was sent, if one came since the start.
pub fn listed(machine: &str) -> Option<(i64, Vec<RegistryLogin>)> {
    LISTS.lock().ok()?.as_ref()?.get(machine).cloned()
}

/// Forgets a removed machine's list.
pub fn forget(machine: &str) {
    if let Ok(mut lists) = LISTS.lock()
        && let Some(lists) = lists.as_mut()
    {
        lists.remove(machine);
    }
}

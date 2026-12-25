//! The people with an account on the host (0.0.6), as AccountsService on
//! the host says. Accounts made for services aren't listed.

use std::collections::HashMap;

use ghostship_proto::host_sheets::{AccountSheet, PasswordState, Person, clean_accounts};
use zbus::{Connection, OwnedObjectPath, OwnedVariant};

use crate::bus;

pub const SERVICE: &str = "org.freedesktop.Accounts";
pub const MANAGER_PATH: &str = "/org/freedesktop/Accounts";
pub const USER: &str = "org.freedesktop.Accounts.User";
pub const MISSING: &str = "this machine doesn't have AccountsService, which Ghostship reads accounts with: install accountsservice (see the guide)";

/// One account, or nothing for a service's.
pub fn person(all: &HashMap<String, OwnedVariant>) -> Option<Person> {
    let name = bus::text(all, "UserName");
    let service = bus::get::<bool>(all, "SystemAccount").unwrap_or(true);
    if name.is_empty() || service || name == "root" {
        return None;
    }
    Some(Person {
        full_name: bus::text(all, "RealName"),
        admin: bus::get::<i32>(all, "AccountType") == Some(1),
        locked: bus::get(all, "Locked").unwrap_or(false),
        password: match bus::get::<i32>(all, "PasswordMode") {
            Some(1) => PasswordState::ChangeNext,
            Some(2) => PasswordState::None,
            _ => PasswordState::Set,
        },
        last_sign_in: bus::get::<i64>(all, "LoginTime").unwrap_or(0).max(0),
        local: bus::get(all, "LocalAccount").unwrap_or(true),
        name,
    })
}

pub async fn read(bus: &Connection) -> Result<AccountSheet, String> {
    everyone(bus).await.map(|sheet| clean_accounts(&sheet))
}

/// Everyone, not cut: what may be changed is decided on this.
pub async fn everyone(bus: &Connection) -> Result<AccountSheet, String> {
    let said = |e: zbus::Error| bus::said(&e, "AccountsService", MISSING);
    let users: Vec<OwnedObjectPath> = bus::proxy(bus, SERVICE, MANAGER_PATH, SERVICE)
        .await
        .map_err(said)?
        .call("ListCachedUsers", &())
        .await
        .map_err(said)?;
    let mut people = Vec::new();
    for user in &users {
        let all = bus::properties(bus, SERVICE, user.as_str(), USER)
            .await
            .map_err(said)?;
        people.extend(person(&all));
    }
    people.sort_by(|a, b| (!a.admin, &a.name).cmp(&(!b.admin, &b.name)));
    Ok(AccountSheet { people })
}

#[cfg(test)]
#[path = "host_accounts_tests.rs"]
mod tests;

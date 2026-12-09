//! Signing in with Jellyfin and importing its users (roadmap step 17, f53
//! and f54).
//!
//! Jellyfin checks the password and Bottleship trusts its answer; Bottleship never sees
//! more than it passes on, and never stores a Jellyfin password. Jellyfin
//! stays the master list of users. Bottleship reaches it with its own small HTTP
//! client ([`crate::fetch`]): plain http on the home network, with a time
//! limit and a size cap, as for app widgets (J11).
//!
//! An account from Jellyfin is linked by the Jellyfin user's **Id**, never by
//! name (J5, X's f57: linking is never automatic).

use std::fmt;

use rusqlite::OptionalExtension;

use crate::auth::JellyfinSealer;
use crate::db::{Db, DbError};
pub use crate::fetch::AppAddress;
use crate::fetch::{self, FetchError, Request};
use serde_json::Value;

/// How Bottleship names itself to Jellyfin. A fixed device, so signing people in
/// doesn't fill Jellyfin's device list.
const AUTHORIZATION: &str = concat!(
    "MediaBrowser Client=\"Bottleship\", Device=\"Bottleship sign-in\", DeviceId=\"bottleship-sign-in\", Version=\"",
    env!("CARGO_PKG_VERSION"),
    "\""
);

/// A Jellyfin user, as Jellyfin describes them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JellyfinUser {
    /// Jellyfin's own id for the user: what Bottleship links to.
    pub id: String,
    pub name: String,
    pub is_admin: bool,
    pub disabled: bool,
}

/// What Jellyfin says about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerInfo {
    pub name: String,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JellyfinError {
    /// Jellyfin said the name or password is wrong (or the user is disabled).
    WrongPassword,
    /// Nothing answered in time, or at all. Not a wrong password.
    Unreachable(String),
    /// Something answered, but not like Jellyfin.
    NotJellyfin,
    /// Jellyfin refused the API key.
    KeyRefused,
    /// No API key is saved (only needed for importing).
    NoKey,
    /// The address isn't a plain `http://` address.
    BadAddress,
    Db(String),
}

impl fmt::Display for JellyfinError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongPassword => write!(f, "Jellyfin refused the name or password"),
            Self::Unreachable(detail) => write!(f, "Jellyfin didn't answer: {detail}"),
            Self::NotJellyfin => write!(f, "that address answered, but not like Jellyfin"),
            Self::KeyRefused => write!(f, "Jellyfin refused the API key"),
            Self::NoKey => write!(f, "no Jellyfin API key is saved"),
            Self::BadAddress => write!(f, "the Jellyfin address must be like http://jellyfin:8096"),
            Self::Db(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for JellyfinError {}

impl From<DbError> for JellyfinError {
    fn from(error: DbError) -> Self {
        Self::Db(error.to_string())
    }
}

/// Says on the server what went wrong with Jellyfin.
pub fn log_failure(error: &JellyfinError) {
    eprintln!("Bottleship Jellyfin: {error}");
}

fn unreachable(error: FetchError) -> JellyfinError {
    match error {
        FetchError::BadAnswer => JellyfinError::NotJellyfin,
        other => JellyfinError::Unreachable(other.to_string()),
    }
}

fn user_from(value: &Value) -> Option<JellyfinUser> {
    let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_string);
    let policy = |key: &str| {
        value
            .get("Policy")
            .and_then(|policy| policy.get(key))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    };
    let id = text("Id")?;
    let name = text("Name")?;
    if id.is_empty() || name.is_empty() {
        return None;
    }
    Some(JellyfinUser {
        id,
        name,
        is_admin: policy("IsAdministrator"),
        disabled: policy("IsDisabled"),
    })
}

/// Asks Jellyfin who it is (no key needed).
pub async fn check(address: &AppAddress) -> Result<ServerInfo, JellyfinError> {
    let answer = fetch::send(
        address,
        &Request {
            method: "GET",
            path: "/System/Info/Public",
            headers: &[],
            json: None,
            form: None,
        },
    )
    .await
    .map_err(unreachable)?;
    let value =
        serde_json::from_str::<Value>(&answer.body).map_err(|_| JellyfinError::NotJellyfin)?;
    let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_string);
    match (answer.status, text("ServerName"), text("Version")) {
        (200, Some(name), Some(version)) => Ok(ServerInfo { name, version }),
        _ => Err(JellyfinError::NotJellyfin),
    }
}

/// Asks Jellyfin whether `password` is `username`'s. On yes, Jellyfin's
/// own session is ended at once: Bottleship keeps its own (J-notes: the token is
/// thrown away).
pub async fn authenticate(
    address: &AppAddress,
    username: &str,
    password: &str,
) -> Result<JellyfinUser, JellyfinError> {
    let body = serde_json::json!({ "Username": username, "Pw": password }).to_string();
    let answer = fetch::send(
        address,
        &Request {
            method: "POST",
            path: "/Users/AuthenticateByName",
            headers: &[("Authorization", AUTHORIZATION)],
            json: Some(&body),
            form: None,
        },
    )
    .await
    .map_err(unreachable)?;
    match answer.status {
        200 => {}
        401 | 403 => return Err(JellyfinError::WrongPassword),
        _ => return Err(JellyfinError::NotJellyfin),
    }
    let value =
        serde_json::from_str::<Value>(&answer.body).map_err(|_| JellyfinError::NotJellyfin)?;
    let user = value
        .get("User")
        .and_then(user_from)
        .ok_or(JellyfinError::NotJellyfin)?;
    if let Some(token) = value.get("AccessToken").and_then(Value::as_str) {
        // Not waited for: a slow Jellyfin mustn't slow down signing in.
        let (address, token) = (address.clone(), token.to_string());
        tokio::spawn(async move { sign_out(&address, &token).await });
    }
    if user.disabled {
        return Err(JellyfinError::WrongPassword);
    }
    Ok(user)
}

/// Ends a Jellyfin session Bottleship doesn't need. Best effort: a failure only
/// leaves a session Jellyfin ends by itself.
async fn sign_out(address: &AppAddress, token: &str) {
    if token.chars().any(|c| c.is_control() || c == '"') {
        return;
    }
    let header = format!("{AUTHORIZATION}, Token=\"{token}\"");
    let _ = fetch::send(
        address,
        &Request {
            method: "POST",
            path: "/Sessions/Logout",
            headers: &[("Authorization", &header)],
            json: None,
            form: None,
        },
    )
    .await;
}

/// Every Jellyfin user, for importing. Needs the API key.
pub async fn users(address: &AppAddress, key: &str) -> Result<Vec<JellyfinUser>, JellyfinError> {
    let header = format!("MediaBrowser Token=\"{key}\"");
    let answer = fetch::send(
        address,
        &Request {
            method: "GET",
            path: "/Users",
            headers: &[("Authorization", &header)],
            json: None,
            form: None,
        },
    )
    .await
    .map_err(unreachable)?;
    match answer.status {
        200 => {}
        401 | 403 => return Err(JellyfinError::KeyRefused),
        _ => return Err(JellyfinError::NotJellyfin),
    }
    let value =
        serde_json::from_str::<Value>(&answer.body).map_err(|_| JellyfinError::NotJellyfin)?;
    let list = value.as_array().ok_or(JellyfinError::NotJellyfin)?;
    Ok(list.iter().filter_map(user_from).collect())
}

/// Bottleship's Jellyfin connection: where it is, and the sealed API key.
#[derive(Clone)]
pub struct Jellyfin {
    db: Db,
    sealer: JellyfinSealer,
}

impl fmt::Debug for Jellyfin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Jellyfin")
    }
}

impl Jellyfin {
    pub fn new(db: Db, sealer: JellyfinSealer) -> Self {
        Self { db, sealer }
    }

    /// The address and API key (if one is saved), or `None` before an admin
    /// connects Jellyfin.
    pub async fn connection(&self) -> Result<Option<(AppAddress, Option<String>)>, JellyfinError> {
        let found = self
            .db
            .read(|connection| {
                connection
                    .query_row(
                        "SELECT address, sealed_api_key FROM jellyfin_settings WHERE id = 1",
                        [],
                        |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<Vec<u8>>>(1)?)),
                    )
                    .optional()
            })
            .await?;
        let Some((address, sealed)) = found else {
            return Ok(None);
        };
        let Some(address) = AppAddress::parse(&address) else {
            return Ok(None);
        };
        let key = sealed
            .and_then(|sealed| self.sealer.open(&sealed))
            .and_then(|bytes| String::from_utf8(bytes).ok());
        Ok(Some((address, key)))
    }

    /// The address as typed when saved, for the Jellyfin page.
    pub async fn saved_address(&self) -> Result<Option<String>, JellyfinError> {
        Ok(self
            .db
            .read(|connection| {
                connection
                    .query_row(
                        "SELECT address FROM jellyfin_settings WHERE id = 1",
                        [],
                        |row| row.get(0),
                    )
                    .optional()
            })
            .await?)
    }

    pub async fn is_connected(&self) -> bool {
        matches!(self.connection().await, Ok(Some(_)))
    }

    /// Saves the address; `key: None` keeps the saved key, if the address is
    /// the same (a key only goes to the server it was typed for).
    pub async fn save(&self, address: &str, key: Option<String>) -> Result<(), JellyfinError> {
        let address = address.trim().trim_end_matches('/').to_string();
        if AppAddress::parse(&address).is_none() {
            return Err(JellyfinError::BadAddress);
        }
        let sealed = match key.filter(|key| !key.trim().is_empty()) {
            Some(key) => Some(
                self.sealer
                    .seal(key.trim().as_bytes())
                    .map_err(|_| JellyfinError::Db("the random number source failed".into()))?,
            ),
            None => None,
        };
        self.db
            .call(move |connection| {
                let keep: Option<Vec<u8>> = connection
                    .query_row(
                        "SELECT sealed_api_key FROM jellyfin_settings WHERE id = 1 AND address = ?1",
                        [&address],
                        |row| row.get(0),
                    )
                    .optional()?
                    .flatten();
                connection.execute(
                    "INSERT OR REPLACE INTO jellyfin_settings (id, address, sealed_api_key, last_problem)
                     VALUES (1, ?1, ?2, NULL)",
                    rusqlite::params![address, sealed.or(keep)],
                )
            })
            .await?;
        Ok(())
    }

    /// Disconnects Jellyfin. Accounts from Jellyfin stay, but can't sign in
    /// until it is connected again.
    pub async fn forget(&self) -> Result<(), JellyfinError> {
        self.db
            .call(|connection| connection.execute("DELETE FROM jellyfin_settings", []))
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;

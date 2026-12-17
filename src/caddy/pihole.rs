//! "Send home devices straight to Caddy" with Pi-hole (step 28, 2026-11-18).
//!
//! At home, `sonarr.example.com` normally leads to the public address, and
//! the visit goes out to the router and back in: Caddy may then see the
//! router instead of the device, and home can't be told from outside.
//! Pi-hole's **local DNS records** give home devices Caddy's home address
//! instead, so Caddy sees each one's own address.
//!
//! Pi-hole 6's API: sign in with an app password for a session, read
//! `/api/config/dns/hosts` (lines like `192.168.1.5 sonarr.example.com`),
//! add with `PUT` and remove with `DELETE` on `/api/config/dns/hosts/<line>`,
//! then sign out. An app password may change settings only with Pi-hole's
//! "app_sudo" switched on; Pi-hole answers 403 otherwise.
//!
//! Bottleship adds one record per name it serves (its domain, each website,
//! each app), keeps a list of what it added, and removes only those. A name
//! Pi-hole already sends somewhere else is left alone and listed.

use std::net::IpAddr;

use serde_json::Value;

use super::{Caddy, DOMAIN_SETTING, read, write};
use crate::auth::{AuthError, Event, PiholeSealer, TwoStepAdminSession, record_admin_change};
use crate::fetch::{self, AppAddress, Request};

const ADDRESS_SETTING: &str = "pihole_address";
const PASSWORD_SETTING: &str = "pihole_password";
const CADDY_ADDRESS_SETTING: &str = "pihole_caddy_address";
/// The records Bottleship added, one `ip name` line each.
const RECORDS_SETTING: &str = "pihole_records";
/// The names Bottleship wanted when it last sent, to tell when they're out
/// of date.
const SENT_NAMES_SETTING: &str = "pihole_sent_names";
const HOSTS_PATH: &str = "/api/config/dns/hosts";
/// The most password Bottleship keeps.
pub const MAX_PASSWORD_BYTES: usize = 256;

/// What the Caddy page shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PiholeSettings {
    pub address: Option<String>,
    pub has_password: bool,
    pub caddy_address: Option<IpAddr>,
    /// What Bottleship added, as `(ip, name)`.
    pub records: Vec<(String, String)>,
    /// The names Bottleship serves now.
    pub wanted: Vec<String>,
    /// Sent before, and the names changed since.
    pub out_of_date: bool,
}

/// Why the Pi-hole settings weren't saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PiholeRefused {
    /// Not `http://host:port`.
    Address,
    /// Not an address on the home network.
    CaddyAddress,
    /// Too long, or has control characters.
    Password,
    /// The address changed and no password was typed: a saved password is
    /// never sent to a new address.
    PasswordAgain,
    /// Nothing answers on port 443 at Caddy's home address: sending would
    /// point home devices at nothing (Bottleship itself included).
    CaddyNotThere,
}

/// What happened when Bottleship talked to Pi-hole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PiholeOutcome {
    /// Pi-hole's address or Caddy's home address isn't set yet.
    NotSetUp,
    /// Pi-hole didn't answer. Holds what went wrong.
    Unreachable(String),
    /// Pi-hole refused the password.
    WrongPassword,
    /// The password works but may not change settings ("app_sudo" is off).
    NotAllowed,
    /// Done: how many were added, how many were there already, and names
    /// Pi-hole already sends elsewhere (left alone).
    Sent {
        added: usize,
        already: usize,
        elsewhere: Vec<(String, String)>,
    },
    /// Bottleship's records are gone from Pi-hole.
    Removed(usize),
    /// Pi-hole answered something Bottleship can't read.
    Odd(u16),
    /// Nothing answers on port 443 at Caddy's home address.
    CaddyNotThere,
}

fn record_lines(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| line.split_once(' '))
        .map(|(ip, name)| (ip.to_string(), name.to_string()))
        .collect()
}

fn lines_text(records: &[(String, String)]) -> String {
    records
        .iter()
        .map(|(ip, name)| format!("{ip} {name}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The names Bottleship serves: its domain, its websites and its apps.
fn wanted_names(db: &rusqlite::Connection) -> rusqlite::Result<Vec<String>> {
    let Some(domain) = read(db, DOMAIN_SETTING)? else {
        return Ok(Vec::new());
    };
    let mut names = vec![domain];
    names.extend(super::public_websites(db)?);
    let apps = db
        .prepare("SELECT address FROM apps WHERE found_in_caddy = 0 ORDER BY address")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    names.extend(apps);
    names.sort();
    names.dedup();
    Ok(names)
}

impl Caddy {
    pub async fn pihole_settings(&self) -> Result<PiholeSettings, AuthError> {
        self.read(|db| {
            let wanted = wanted_names(db)?;
            let sent = read(db, SENT_NAMES_SETTING)?;
            let out_of_date = sent
                .as_deref()
                .is_some_and(|sent| sent.lines().map(str::to_string).collect::<Vec<_>>() != wanted);
            Ok(PiholeSettings {
                address: read(db, ADDRESS_SETTING)?,
                has_password: read(db, PASSWORD_SETTING)?.is_some(),
                caddy_address: read(db, CADDY_ADDRESS_SETTING)?.and_then(|ip| ip.parse().ok()),
                records: record_lines(&read(db, RECORDS_SETTING)?.unwrap_or_default()),
                wanted,
                out_of_date,
            })
        })
        .await
    }

    /// Saves Pi-hole's address, its app password (an empty one keeps the
    /// one saved) and Caddy's home address.
    #[allow(clippy::too_many_arguments)]
    pub async fn save_pihole(
        &self,
        who: &TwoStepAdminSession,
        address: &str,
        password: &str,
        caddy_address: &str,
        sealer: &PiholeSealer,
        home_networks: &[crate::net::Network],
        from: IpAddr,
        now: i64,
    ) -> Result<Result<(), PiholeRefused>, AuthError> {
        let address = address.trim().trim_end_matches('/').to_string();
        if AppAddress::parse(&address).is_none() {
            return Ok(Err(PiholeRefused::Address));
        }
        let caddy: Option<IpAddr> = caddy_address.trim().parse().ok();
        let Some(caddy) = caddy.filter(|ip| crate::net::is_home_address(*ip, home_networks)) else {
            return Ok(Err(PiholeRefused::CaddyAddress));
        };
        if password.len() > MAX_PASSWORD_BYTES || password.chars().any(char::is_control) {
            return Ok(Err(PiholeRefused::Password));
        }
        // A saved password is only ever sent to the address it was saved
        // with (review, 2026-11-18): a new address needs it typed again.
        let saved_address = self.read(|db| read(db, ADDRESS_SETTING)).await?;
        let saved_password = self.read(|db| read(db, PASSWORD_SETTING)).await?;
        if password.is_empty()
            && saved_password.is_some()
            && saved_address.as_deref() != Some(address.as_str())
        {
            return Ok(Err(PiholeRefused::PasswordAgain));
        }
        let sealed = if password.is_empty() {
            None
        } else {
            match sealer.seal(password.as_bytes()) {
                Ok(sealed) => Some(crate::auth::hex(&sealed)),
                Err(_) => return Ok(Err(PiholeRefused::Password)),
            }
        };
        let admin = who.as_admin();
        self.run(move |db| {
            write(db, ADDRESS_SETTING, &address)?;
            write(db, CADDY_ADDRESS_SETTING, &caddy.to_string())?;
            if let Some(sealed) = &sealed {
                write(db, PASSWORD_SETTING, sealed)?;
            }
            record_admin_change(
                db,
                now,
                &admin,
                Event::SettingChanged,
                ADDRESS_SETTING,
                None,
                from,
            )?;
            Ok(())
        })
        .await?;
        Ok(Ok(()))
    }

    /// Adds a record for each name Bottleship serves, pointing at Caddy's home
    /// address.
    pub async fn send_to_pihole(
        &self,
        who: &TwoStepAdminSession,
        sealer: &PiholeSealer,
        from: IpAddr,
        now: i64,
    ) -> Result<PiholeOutcome, AuthError> {
        let settings = self.pihole_settings().await?;
        let Some((address, caddy)) = self.pihole_target(&settings) else {
            return Ok(PiholeOutcome::NotSetUp);
        };
        // Pointing every name at an address where nothing answers would
        // lock home devices out of Bottleship too (review, 2026-11-18).
        let reachable = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            tokio::net::TcpStream::connect((caddy, 443)),
        )
        .await;
        if !matches!(reachable, Ok(Ok(_))) {
            return Ok(PiholeOutcome::CaddyNotThere);
        }
        let password = self.pihole_password(sealer).await?;
        let session = match PiholeSession::open(&address, &password).await {
            Ok(session) => session,
            Err(outcome) => return Ok(outcome),
        };
        let result = async {
            let existing = session.hosts().await?;
            let caddy_text = caddy.to_string();
            // Only records Bottleship itself added go on its list, so
            // "Remove" never takes the owner's own (review, 2026-11-18).
            let mut kept: Vec<(String, String)> = Vec::new();
            let (mut added, mut already, mut elsewhere) = (0, 0, Vec::new());
            for name in &settings.wanted {
                let found: Vec<&(String, String)> = existing
                    .iter()
                    .filter(|(_, names)| {
                        names
                            .split_whitespace()
                            .any(|n| n.eq_ignore_ascii_case(name))
                    })
                    .collect();
                let ours = |ip: &str| {
                    settings
                        .records
                        .iter()
                        .any(|(kept_ip, kept_name)| kept_ip == ip && kept_name == name)
                };
                if found.iter().any(|(ip, _)| *ip == caddy_text) {
                    already += 1;
                    if ours(&caddy_text) {
                        kept.push((caddy_text.clone(), name.clone()));
                    }
                    continue;
                }
                // Bottleship's own record for an old Caddy address moves.
                let mut others = Vec::new();
                for (ip, names) in &found {
                    if names.trim() == name && ours(ip) {
                        session.remove(ip, name).await?;
                    } else {
                        others.push(ip.clone());
                    }
                }
                if let Some(ip) = others.first() {
                    elsewhere.push((name.clone(), ip.clone()));
                    continue;
                }
                session.add(&caddy_text, name).await?;
                added += 1;
                kept.push((caddy_text.clone(), name.clone()));
            }
            // Records of Bottleship's for names it no longer serves stay on
            // its list, so "Remove" still finds them.
            for record in &settings.records {
                if !settings.wanted.contains(&record.1) && !kept.contains(record) {
                    kept.push(record.clone());
                }
            }
            Ok::<_, PiholeOutcome>((added, already, elsewhere, kept))
        }
        .await;
        session.close().await;
        let (added, already, elsewhere, kept) = match result {
            Ok(done) => done,
            Err(outcome) => return Ok(outcome),
        };
        let admin = who.as_admin();
        let names = settings.wanted.join("\n");
        self.run(move |db| {
            write(db, RECORDS_SETTING, &lines_text(&kept))?;
            write(db, SENT_NAMES_SETTING, &names)?;
            record_admin_change(
                db,
                now,
                &admin,
                Event::SettingChanged,
                RECORDS_SETTING,
                None,
                from,
            )
        })
        .await?;
        Ok(PiholeOutcome::Sent {
            added,
            already,
            elsewhere,
        })
    }

    /// Takes away the records Bottleship added, and nothing else.
    pub async fn remove_from_pihole(
        &self,
        who: &TwoStepAdminSession,
        sealer: &PiholeSealer,
        from: IpAddr,
        now: i64,
    ) -> Result<PiholeOutcome, AuthError> {
        let settings = self.pihole_settings().await?;
        let Some(address) = settings.address.as_deref().and_then(AppAddress::parse) else {
            return Ok(PiholeOutcome::NotSetUp);
        };
        let password = self.pihole_password(sealer).await?;
        let session = match PiholeSession::open(&address, &password).await {
            Ok(session) => session,
            Err(outcome) => return Ok(outcome),
        };
        let result = async {
            let existing = session.hosts().await?;
            let mut removed = 0;
            for (ip, name) in &settings.records {
                let there = existing
                    .iter()
                    .any(|(have_ip, names)| have_ip == ip && names.trim() == name);
                if there {
                    session.remove(ip, name).await?;
                    removed += 1;
                }
            }
            Ok::<_, PiholeOutcome>(removed)
        }
        .await;
        session.close().await;
        let removed = match result {
            Ok(removed) => removed,
            Err(outcome) => return Ok(outcome),
        };
        let admin = who.as_admin();
        self.run(move |db| {
            super::clear(db, &[RECORDS_SETTING, SENT_NAMES_SETTING])?;
            record_admin_change(
                db,
                now,
                &admin,
                Event::SettingChanged,
                RECORDS_SETTING,
                None,
                from,
            )
        })
        .await?;
        Ok(PiholeOutcome::Removed(removed))
    }

    fn pihole_target(&self, settings: &PiholeSettings) -> Option<(AppAddress, IpAddr)> {
        let address = AppAddress::parse(settings.address.as_deref()?)?;
        Some((address, settings.caddy_address?))
    }

    async fn pihole_password(&self, sealer: &PiholeSealer) -> Result<String, AuthError> {
        let sealed = self.read(|db| read(db, PASSWORD_SETTING)).await?;
        Ok(sealed
            .and_then(|hex| unhex(&hex))
            .and_then(|bytes| sealer.open(&bytes))
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .unwrap_or_default())
    }

    /// A guess at Caddy's home address: where Caddy's visits come from, or
    /// else this machine's own address on the home network.
    pub fn suggested_caddy_address(&self) -> Option<IpAddr> {
        let peer = self.caddy_peer.lock().ok().and_then(|peer| *peer);
        peer.filter(|ip| worth_suggesting(*ip))
            .or_else(|| own_home_address().filter(|ip| worth_suggesting(*ip)))
    }
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok())
        .collect()
}

/// Not this machine's loopback, a router-looking `x.x.x.1`, or a container
/// network (Docker's 172.16.0.0/12): with Bottleship in a container, Caddy's
/// visits come from the bridge's gateway, which home devices can't reach.
fn worth_suggesting(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => {
            let [a, b, _, d] = v4.octets();
            !v4.is_loopback() && d != 1 && !(a == 172 && (16..=31).contains(&b))
        }
        IpAddr::V6(v6) => !v6.is_loopback(),
    }
}

/// This machine's address on the network it would use to go out (no
/// packet is sent: connecting a UDP socket only picks the route).
fn own_home_address() -> Option<IpAddr> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_unspecified() && !ip.is_loopback()).then_some(ip)
}

/// One signed-in conversation with Pi-hole.
struct PiholeSession {
    address: AppAddress,
    sid: String,
}

impl PiholeSession {
    async fn open(address: &AppAddress, password: &str) -> Result<Self, PiholeOutcome> {
        if password.is_empty() {
            // Pi-hole with no password needs no session.
            return Ok(Self {
                address: address.clone(),
                sid: String::new(),
            });
        }
        let body = serde_json::json!({ "password": password }).to_string();
        let answer = ask(address, "POST", "/api/auth", &[], Some(&body)).await?;
        let json: Value = serde_json::from_str(&answer.body).unwrap_or(Value::Null);
        if answer.status == 401
            || json.pointer("/session/valid").and_then(Value::as_bool) != Some(true)
        {
            return Err(PiholeOutcome::WrongPassword);
        }
        let sid = json
            .pointer("/session/sid")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        Ok(Self {
            address: address.clone(),
            sid,
        })
    }

    fn headers(&self) -> Vec<(&'static str, &str)> {
        if self.sid.is_empty() {
            Vec::new()
        } else {
            vec![("X-FTL-SID", self.sid.as_str())]
        }
    }

    /// Pi-hole's local records, as `(ip, names)`.
    async fn hosts(&self) -> Result<Vec<(String, String)>, PiholeOutcome> {
        let answer = ask(&self.address, "GET", HOSTS_PATH, &self.headers(), None).await?;
        match answer.status {
            200 => {}
            401 => return Err(PiholeOutcome::WrongPassword),
            403 => return Err(PiholeOutcome::NotAllowed),
            other => return Err(PiholeOutcome::Odd(other)),
        }
        let json: Value =
            serde_json::from_str(&answer.body).map_err(|_| PiholeOutcome::Odd(answer.status))?;
        let lines = json
            .pointer("/config/dns/hosts")
            .and_then(Value::as_array)
            .ok_or(PiholeOutcome::Odd(answer.status))?;
        Ok(lines
            .iter()
            .filter_map(Value::as_str)
            .filter_map(|line| line.trim().split_once(char::is_whitespace))
            .map(|(ip, names)| (ip.to_string(), names.trim().to_string()))
            .collect())
    }

    async fn change(&self, method: &str, ip: &str, name: &str) -> Result<(), PiholeOutcome> {
        let path = format!(
            "{HOSTS_PATH}/{}",
            crate::web::form::percent_encode(&format!("{ip} {name}"))
        );
        let answer = ask(&self.address, method, &path, &self.headers(), None).await?;
        match answer.status {
            200..=299 => Ok(()),
            401 => Err(PiholeOutcome::WrongPassword),
            403 => Err(PiholeOutcome::NotAllowed),
            other => Err(PiholeOutcome::Odd(other)),
        }
    }

    async fn add(&self, ip: &str, name: &str) -> Result<(), PiholeOutcome> {
        self.change("PUT", ip, name).await
    }

    async fn remove(&self, ip: &str, name: &str) -> Result<(), PiholeOutcome> {
        self.change("DELETE", ip, name).await
    }

    /// Best effort: an unclosed session simply runs out later.
    async fn close(self) {
        if !self.sid.is_empty() {
            let _ = ask(&self.address, "DELETE", "/api/auth", &self.headers(), None).await;
        }
    }
}

async fn ask(
    address: &AppAddress,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    json: Option<&str>,
) -> Result<fetch::Answer, PiholeOutcome> {
    fetch::send(
        address,
        &Request {
            method,
            path,
            headers,
            json,
            form: None,
        },
    )
    .await
    .map_err(|error| PiholeOutcome::Unreachable(format!("{error:?}")))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn container_and_router_addresses_are_never_suggested() {
        for ip in ["172.17.0.1", "172.20.0.5", "192.168.1.1", "127.0.0.1"] {
            assert!(!worth_suggesting(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["192.168.1.5", "192.168.104.20"] {
            assert!(worth_suggesting(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn hex_comes_back() {
        let bytes = [0u8, 1, 0xab, 0xff];
        assert_eq!(unhex(&crate::auth::hex(&bytes)), Some(bytes.to_vec()));
        assert_eq!(unhex("abc"), None);
        assert_eq!(unhex("zz"), None);
    }

    #[test]
    fn records_are_kept_one_per_line() {
        let records = vec![
            ("192.168.1.5".to_string(), "example.com".to_string()),
            ("192.168.1.5".to_string(), "sonarr.example.com".to_string()),
        ];
        assert_eq!(record_lines(&lines_text(&records)), records);
    }
}

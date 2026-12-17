//! Finding apps on the owner's machines (#522): what Ghostship already
//! reports about each machine's containers, matched against the exact image
//! names the built-in integrations list. Finding never sends a key, signs in
//! to anything or opens a connection: it only reads what is stored, and
//! nothing found is added without the admin's click.

use ghostship_proto::Container;

use crate::integrations::{Find, image_name};

/// How many published ports one container may list (a range is cut here).
const MAX_PORTS: usize = 100;

/// One published port: `0.0.0.0:8096->8096/tcp`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Published {
    /// The machine's side; where it listens.
    pub outside: u16,
    /// The container's side.
    pub inside: u16,
    /// Only listens on the machine itself (127.0.0.1 or ::1).
    pub local_only: bool,
}

/// The ports a container publishes, in Docker's words. IPv4, IPv6 and
/// ranges are read; a port that isn't published, UDP, or anything else is
/// left out.
pub fn published(ports: &[String]) -> Vec<Published> {
    let mut found = Vec::new();
    for text in ports {
        let Some((outer, rest)) = text.split_once("->") else {
            continue;
        };
        let Some((inner, protocol)) = rest.rsplit_once('/') else {
            continue;
        };
        if protocol != "tcp" {
            continue;
        }
        // The host part ends at the last colon: `[::]:8096`, `0.0.0.0:80`.
        let Some((host, outside)) = outer.rsplit_once(':') else {
            continue;
        };
        let host = host.trim_start_matches('[').trim_end_matches(']');
        let local_only = host == "127.0.0.1" || host == "::1";
        let (Some(outside), Some(inside)) = (range(outside), range(inner)) else {
            continue;
        };
        if outside.1 - outside.0 != inside.1 - inside.0 {
            continue;
        }
        for offset in 0..=(outside.1 - outside.0) {
            if found.len() >= MAX_PORTS {
                return found;
            }
            found.push(Published {
                outside: outside.0 + offset,
                inside: inside.0 + offset,
                local_only,
            });
        }
    }
    found
}

/// `8096` or `7000-7002`, as first and last. No port 0.
fn range(text: &str) -> Option<(u16, u16)> {
    let (first, last) = match text.split_once('-') {
        Some((first, last)) => (first.parse::<u16>().ok()?, last.parse::<u16>().ok()?),
        None => {
            let one = text.parse::<u16>().ok()?;
            (one, one)
        }
    };
    (first > 0 && last >= first).then_some((first, last))
}

/// Text safe to put in a link.
pub fn encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// The address that opens the Add form filled in from a found app.
pub fn add_link(base: &str, found: &Found) -> String {
    let mut link = format!("{base}?kind={}", encode(&found.kind));
    if let Some(address) = &found.address {
        link.push_str(&format!("&address={}", encode(address)));
    }
    link.push_str(&format!("&name={}#connection-form", encode(&found.name)));
    link
}

/// What the finder reads of one machine.
#[derive(Debug, Clone)]
pub struct MachineView {
    pub id: String,
    pub name: String,
    /// What the machine calls itself; the start of a suggested address.
    pub hostname: String,
    /// The address the admin gave for reaching its apps (empty: none).
    pub reach: String,
    pub containers: Vec<Container>,
}

/// One built-in app that can be found.
#[derive(Debug, Clone)]
pub struct Recognizer {
    pub kind: String,
    pub name: String,
    pub find: Find,
    /// The app needs a key or password; if not, it can be added in one click.
    pub needs_key: bool,
    /// Bottleship can't connect to this app (it has no reads): it is only
    /// recognised, for the privacy notice, and never offered for adding.
    pub recognise_only: bool,
}

/// An app Bottleship spotted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub machine: String,
    pub machine_name: String,
    pub kind: String,
    pub name: String,
    /// The container's image as its machine reported it, shown so the admin
    /// can see what is being suggested.
    pub image: Option<String>,
    /// `http://hostname:port`, or none when nothing is published.
    pub address: Option<String>,
    /// The part after the machine, for hiding: `host:port`, or empty.
    pub host_port: String,
    /// An image said so (false: only a port did).
    pub sure: bool,
    /// Published only to the machine itself: other machines can't reach it.
    pub local_only: bool,
    pub key_hint: String,
    /// The app needs a key or password before it answers.
    pub needs_key: bool,
    /// Only recognised: no Add button (see [`Recognizer::recognise_only`]).
    pub recognise_only: bool,
}

/// Everything found, and how many the admin hid.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Finding {
    pub apps: Vec<Found>,
    pub hidden: Vec<Found>,
    /// When a connected machine last sent its container list (the newest).
    pub last_looked: Option<i64>,
}

/// A host name that is safe to put in an address: letters, digits, dots and
/// hyphens, nothing else.
fn usable_host(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && host
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'-')
        && !host.starts_with(['.', '-'])
}

/// `host:port` of an app connection's address, lower case, for comparing.
pub fn host_port_of(address: &str) -> Option<String> {
    let rest = address
        .strip_prefix("http://")
        .or_else(|| address.strip_prefix("https://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let secure = address.starts_with("https://");
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) if port.bytes().all(|b| b.is_ascii_digit()) && !port.is_empty() => {
            (host, port.to_string())
        }
        _ => (authority, if secure { "443" } else { "80" }.to_string()),
    };
    Some(format!("{}:{port}", host.to_lowercase()))
}

/// Matches what machines report against what apps look like.
///
/// - Only an exact image name says it *is* the app; a port alone only says
///   it might be ("not sure"), and never when the container's image already
///   matched another app.
/// - The same app on the same machine and port is one row.
/// - A container with no published port is listed with no address.
/// - Stopped containers are not found.
/// - An app whose host and port an existing connection already has is not
///   offered; one the admin hid stays in `hidden`.
pub fn apps(
    machines: &[MachineView],
    recognizers: &[Recognizer],
    existing: &[String],
    hidden: &[(String, String, String)],
) -> Finding {
    let have: Vec<String> = existing
        .iter()
        .filter_map(|address| host_port_of(address))
        .collect();
    let mut out = Finding::default();
    let mut seen: Vec<(String, String, String)> = Vec::new();
    for machine in machines {
        for container in machine.containers.iter().filter(|c| c.state == "running") {
            let ports = published(&container.ports);
            let name = image_name(&container.image);
            let by_image: Vec<&Recognizer> = recognizers
                .iter()
                .filter(|r| r.find.images.contains(&name))
                .collect();
            let candidates: Vec<(&Recognizer, bool)> = if by_image.is_empty() {
                recognizers
                    .iter()
                    .filter(|r| {
                        r.find
                            .port
                            .is_some_and(|port| ports.iter().any(|p| p.inside == port))
                    })
                    .map(|r| (r, false))
                    .collect()
            } else {
                by_image.into_iter().map(|r| (r, true)).collect()
            };
            for (recognizer, sure) in candidates {
                // The port that app answers on, else the first published.
                let port = recognizer
                    .find
                    .port
                    .and_then(|inside| ports.iter().find(|p| p.inside == inside))
                    .or_else(|| ports.first());
                // What the admin typed to reach this machine's apps, else the
                // name the machine gave itself.
                let host = if machine.reach.is_empty() {
                    machine.hostname.as_str()
                } else {
                    machine.reach.as_str()
                };
                let (address, host_port, local_only) = match port {
                    Some(port) if usable_host(host) => {
                        let host_port = format!("{}:{}", host.to_lowercase(), port.outside);
                        (
                            Some(format!("http://{host_port}")),
                            host_port,
                            port.local_only,
                        )
                    }
                    Some(port) => (None, format!(":{}", port.outside), port.local_only),
                    None => (None, String::new(), false),
                };
                if have.contains(&host_port) {
                    continue;
                }
                let key = (
                    machine.id.clone(),
                    recognizer.kind.clone(),
                    host_port.clone(),
                );
                if seen.contains(&key) {
                    continue;
                }
                seen.push(key.clone());
                let found = Found {
                    machine: machine.id.clone(),
                    machine_name: machine.name.clone(),
                    kind: recognizer.kind.clone(),
                    name: recognizer.name.clone(),
                    image: Some(container.image.clone()),
                    address,
                    host_port,
                    sure,
                    local_only,
                    key_hint: recognizer.find.key_hint.clone(),
                    needs_key: recognizer.needs_key,
                    recognise_only: recognizer.recognise_only,
                };
                if hidden.contains(&key) {
                    out.hidden.push(found);
                } else {
                    out.apps.push(found);
                }
            }
        }
    }
    // Sure ones first, then by machine and name.
    out.apps.sort_by(|a, b| {
        (!a.sure, &a.machine_name, &a.name).cmp(&(!b.sure, &b.machine_name, &b.name))
    });
    out
}

/// What can be found, from what is stored: the machines the asker may see
/// (a Co-Admin doesn't see the Admin's own machines), the built-in apps that
/// are switched on, the connections already made, and what was hidden.
pub fn from_database(
    db: &rusqlite::Connection,
    co_admin: bool,
) -> rusqlite::Result<(Finding, bool)> {
    let all = crate::machines::list(db)?;
    let mut views = Vec::new();
    let mut any_paired = false;
    let mut last_looked: Option<i64> = None;
    for machine in all.into_iter().filter(|machine| machine.paired) {
        if co_admin && crate::machines::made_by_owner(db, &machine.id)? == Some(true) {
            continue;
        }
        any_paired = true;
        last_looked = last_looked.max(machine.containers_at);
        views.push(MachineView {
            id: machine.id,
            name: machine.name,
            hostname: machine.hostname,
            reach: machine.reach,
            containers: machine.containers,
        });
    }
    let mut recognizers: Vec<Recognizer> = crate::integrations::registry::available(db)?
        .into_iter()
        .filter(|item| item.on)
        .filter(|item| {
            crate::integrations::BUILT_IN
                .iter()
                .any(|(key, _)| *key == item.integration.key)
        })
        .filter_map(|item| {
            Some(Recognizer {
                kind: item.integration.key,
                name: item.integration.name,
                needs_key: item.integration.needs_key,
                find: item.integration.find?,
                recognise_only: false,
            })
        })
        .collect();
    // Apps Bottleship only recognises (no way to connect yet).
    let known: Vec<String> = recognizers.iter().map(|known| known.kind.clone()).collect();
    recognizers.extend(
        crate::integrations::registry::privacy_sheets()
            .into_iter()
            .filter(|app| app.sheet.is_some())
            .filter(|app| !known.contains(&app.key))
            .filter_map(|app| {
                Some(Recognizer {
                    kind: app.key,
                    name: app.name,
                    needs_key: false,
                    find: app.find?,
                    recognise_only: true,
                })
            }),
    );

    let existing: Vec<String> = db
        .prepare("SELECT address FROM app_connections")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let hidden: Vec<(String, String, String)> = db
        .prepare("SELECT machine, kind, host_port FROM found_hidden")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut finding = apps(&views, &recognizers, &existing, &hidden);
    finding.last_looked = last_looked;
    Ok((finding, any_paired))
}

/// Hides one found app, or shows it again. Only for a machine that exists.
pub fn set_hidden(
    db: &rusqlite::Connection,
    machine: &str,
    kind: &str,
    host_port: &str,
    hide: bool,
) -> rusqlite::Result<bool> {
    if hide {
        let changed = db.execute(
            "INSERT OR IGNORE INTO found_hidden (machine, kind, host_port)
             SELECT id, ?2, ?3 FROM machines WHERE id = ?1",
            (machine, kind, host_port),
        )?;
        Ok(changed > 0)
    } else {
        let changed = db.execute(
            "DELETE FROM found_hidden WHERE machine = ?1 AND kind = ?2 AND host_port = ?3",
            (machine, kind, host_port),
        )?;
        Ok(changed > 0)
    }
}

#[cfg(test)]
#[path = "find_tests.rs"]
mod tests;

//! "Open in Dozzle" and "Open in Grafana" for one container (containers
//! spec 3.6). Both are plain links to apps Bottleship already knows; no
//! Dozzle or Grafana key is ever kept.

use super::Machine;
use super::conditions::image_name;
use super::map::{MachineMap, MapApp};

/// Settings key for the Grafana address template.
pub const GRAFANA_SETTING: &str = "grafana_container_link";

/// The longest Grafana template kept.
pub const GRAFANA_TEMPLATE_MOST: usize = 500;

/// Turns an app's address (a host name, as apps keep it) into the start of
/// a link: the page's `site_link`, which knows https online and the port at
/// home. An address that already has a scheme is kept.
pub type Linker<'a> = &'a dyn Fn(&str) -> String;

fn base(address: &str, link: Linker<'_>) -> String {
    let full = if address.contains("://") {
        address.to_string()
    } else {
        link(address)
    };
    full.trim_end_matches('/').to_string()
}

/// The app's address and the machine its container runs on, for the app
/// whose container runs an image named `image` (as the map matches apps to
/// containers), or else the app named so (any case, machine unknown).
fn find_app(
    apps: &[MapApp],
    maps: &[(&Machine, &MachineMap)],
    image: &str,
) -> Option<(String, Option<String>)> {
    for (machine, map) in maps {
        for placed in map.groups.values().flatten() {
            if image_name(&placed.image) == image
                && let Some(path) = placed.paths_in.first()
            {
                return Some((path.address.clone(), Some(machine.id.clone())));
            }
        }
    }
    apps.iter()
        .find(|app| app.name.eq_ignore_ascii_case(image))
        .map(|app| (app.address.clone(), None))
}

/// `2026-12-13T12:00:00Z` for seconds since 1970, or `None` out of range.
fn rfc3339(seconds: i64) -> Option<String> {
    let at = jiff::Timestamp::from_second(seconds).ok()?;
    Some(at.strftime("%Y-%m-%dT%H:%M:%SZ").to_string())
}

/// Dozzle's page for this container when Dozzle runs on the same machine,
/// else Dozzle's home page; `None` without a Dozzle app. `since` (seconds)
/// opens it at the Logs tab's window.
pub fn dozzle_link(
    apps: &[MapApp],
    maps: &[(&Machine, &MachineMap)],
    link: Linker<'_>,
    machine: &Machine,
    container_id: &str,
    since: Option<i64>,
) -> Option<String> {
    let (address, runs_on) = find_app(apps, maps, "dozzle")?;
    let address = base(&address, link);
    let address = address.as_str();
    let short: String = container_id.chars().take(12).collect();
    let same_machine = runs_on.as_deref() == Some(machine.id.as_str());
    if !same_machine || short.len() != 12 || !short.chars().all(|c| c.is_ascii_hexdigit()) {
        return Some(address.to_string());
    }
    let mut link = format!("{address}/container/{short}");
    if let Some(start) = since.and_then(rfc3339) {
        link.push_str("?since=");
        link.push_str(&start);
    }
    Some(link)
}

/// Whether `template` may be kept: it starts with the Grafana app's address
/// (so it can't send people elsewhere) and names no placeholder but
/// `{machine}` and `{container}`.
pub fn grafana_template_ok(template: &str, grafana_address: &str) -> bool {
    let base = grafana_address.trim_end_matches('/');
    if base.is_empty()
        || template.len() > GRAFANA_TEMPLATE_MOST
        || template.chars().any(char::is_control)
    {
        return false;
    }
    // The address, then the end, a path, a query or a fragment: never
    // `https://grafana.example.com.evil.example`.
    let Some(rest) = template.strip_prefix(base) else {
        return false;
    };
    if !(rest.is_empty() || rest.starts_with(['/', '?', '#'])) {
        return false;
    }
    let without = template.replace("{machine}", "").replace("{container}", "");
    !without.contains(['{', '}'])
}

/// The Grafana app's address as a link's start, when there is one.
pub fn grafana_address(
    apps: &[MapApp],
    maps: &[(&Machine, &MachineMap)],
    link: Linker<'_>,
) -> Option<String> {
    find_app(apps, maps, "grafana").map(|(address, _)| base(&address, link))
}

/// The template filled in for this container, URL-encoded; `None` without
/// a Grafana app or a template that still passes [`grafana_template_ok`].
pub fn grafana_link(
    apps: &[MapApp],
    maps: &[(&Machine, &MachineMap)],
    link: Linker<'_>,
    template: &str,
    machine: &str,
    container: &str,
) -> Option<String> {
    let address = grafana_address(apps, maps, link)?;
    if template.is_empty() || !grafana_template_ok(template, &address) {
        return None;
    }
    let encode = crate::web::form::encode_value;
    Some(
        template
            .replace("{machine}", &encode(machine))
            .replace("{container}", &encode(container)),
    )
}

/// The admin's Grafana template, or empty.
pub fn grafana_template(db: &rusqlite::Connection) -> rusqlite::Result<String> {
    use rusqlite::OptionalExtension;
    Ok(db
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            [GRAFANA_SETTING],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .unwrap_or_default())
}

/// Keeps the Grafana template; empty removes it.
pub fn set_grafana_template(db: &rusqlite::Connection, template: &str) -> rusqlite::Result<()> {
    if template.is_empty() {
        db.execute("DELETE FROM settings WHERE key = ?1", [GRAFANA_SETTING])?;
    } else {
        db.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [GRAFANA_SETTING, template],
        )?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "links_tests.rs"]
mod tests;

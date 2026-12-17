//! Reading Homarr's files (step 45f, `f141`) into the import's list.
//!
//! Two files, told apart by shape:
//!
//! - Homarr 1.0 and later (checked with 2.13): the app list its API gives,
//!   `GET /api/apps`, a list of apps each with a name, link and icon. Homarr
//!   keeps apps apart from boards and has no board export, so there are no
//!   groups.
//! - Homarr before 1.0 (checked with 0.15.10): a board's config file
//!   (`default.json` in its `configs` folder), the file Homarr 1.0's own
//!   "import from before 1.0" takes. Its categories become groups.
//!
//! Only names, links, icons and category names are read. Everything else is
//! never looked at: an old board's apps keep their integrations' API keys
//! and passwords next to the link, and those stay where they are.

use std::collections::HashMap;

use serde_json::Value;

use super::{Found, MAX_SERVICES, NAME_MAX, found, is_web, json_text, tidy};

/// Reads either Homarr file, or `None` if the value is shaped like neither.
pub fn read(value: &Value) -> Option<Vec<Found>> {
    match value {
        Value::Array(apps) => read_app_list(apps),
        Value::Object(board) => {
            let apps = board.get("apps")?.as_array()?;
            let old = ["schemaVersion", "categories", "wrappers"]
                .iter()
                .any(|key| board.contains_key(*key));
            old.then(|| read_board(value, apps))
        }
        _ => None,
    }
}

/// Homarr 1.0+: `[{"name", "href", "iconUrl", ...}]`.
fn read_app_list(apps: &[Value]) -> Option<Vec<Found>> {
    let looks_right = |app: &Value| {
        app.get("name").is_some_and(Value::is_string)
            && (app.get("href").is_some() || app.get("iconUrl").is_some())
    };
    if !apps.iter().any(looks_right) {
        return None;
    }
    Some(
        apps.iter()
            .filter(|app| looks_right(app))
            .filter(|app| !json_text(app, "name").trim().is_empty())
            .take(MAX_SERVICES)
            .map(|app| {
                let mut item = found(
                    "",
                    &json_text(app, "name"),
                    &json_text(app, "href"),
                    &json_text(app, "iconUrl"),
                );
                item.description = described(&json_text(app, "description"));
                item
            })
            .collect(),
    )
}

/// Where an old board's app sits: `area.type` and `area.properties.id`.
fn area_of(app: &Value) -> (String, String) {
    let area = app.get("area");
    let kind = area.map(|area| json_text(area, "type")).unwrap_or_default();
    let id = area
        .and_then(|area| area.get("properties"))
        .map(|properties| json_text(properties, "id"))
        .unwrap_or_default();
    (kind, id)
}

/// The public address first (`behaviour.externalUrl`), else the one Homarr
/// itself uses (`url`).
fn link_of(app: &Value) -> String {
    let external = app
        .get("behaviour")
        .map(|behaviour| json_text(behaviour, "externalUrl"))
        .unwrap_or_default();
    let url = json_text(app, "url");
    if is_web(&external) || (!is_web(&url) && !external.trim().is_empty()) {
        external
    } else {
        url
    }
}

/// Before 1.0: apps placed in categories (named) and wrappers (unnamed),
/// in the board's order, then any in the sidebars.
///
/// Category names are cut when read, apps point at their area by index,
/// and the 300-app cap comes before any app is built, so a crafted board
/// (a huge name, thousands of apps) costs about its own size (review,
/// 2026-11-20).
fn read_board(board: &Value, apps: &[Value]) -> Vec<Found> {
    // (position, kind, id, name)
    let mut areas: Vec<(i64, &str, String, String)> = Vec::new();
    for (kind, key) in [("category", "categories"), ("wrapper", "wrappers")] {
        for area in board
            .get(key)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let position = area.get("position").and_then(Value::as_i64).unwrap_or(0);
            let name = if kind == "category" {
                tidy(&json_text(area, "name"), NAME_MAX)
            } else {
                String::new()
            };
            areas.push((position, kind, json_text(area, "id"), name));
        }
    }
    areas.sort_by_key(|area| area.0);
    let mut index: HashMap<(&str, &str), usize> = HashMap::new();
    for (at, area) in areas.iter().enumerate() {
        // The first of two areas with the same id wins, as before.
        index.entry((area.1, area.2.as_str())).or_insert(at);
    }
    let mut placed: Vec<(usize, &Value)> = apps
        .iter()
        .filter(|app| !json_text(app, "name").trim().is_empty())
        .map(|app| {
            let (kind, id) = area_of(app);
            let at = index
                .get(&(kind.as_str(), id.as_str()))
                .copied()
                .unwrap_or(areas.len());
            (at, app)
        })
        .collect();
    // Stable: apps keep the file's order inside an area.
    placed.sort_by_key(|place| place.0);
    placed.truncate(MAX_SERVICES);
    placed
        .into_iter()
        .map(|(at, app)| {
            let group = areas.get(at).map_or("", |area| area.3.as_str());
            let icon = app
                .get("appearance")
                .map(|appearance| json_text(appearance, "iconUrl"))
                .unwrap_or_default();
            let mut item = found(group, &json_text(app, "name"), &link_of(app), &icon);
            item.description = described(&json_text(app, "description"));
            item
        })
        .collect()
}

/// A description kept to one line of plain words, cut to what a tile keeps.
fn described(raw: &str) -> String {
    super::tidy(raw, crate::dashboards::MAX_DESCRIPTION_CHARS)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::super::{Refused, Skipped, Source, read_any};
    use super::*;

    /// From a real Homarr 2.13.1 (`GET /api/apps`).
    const APP_LIST: &str = include_str!("../../tests/data/homarr-apps.json");
    /// From a real Homarr 0.15.10, with apps in two categories and made-up
    /// integration secrets.
    const OLD_BOARD: &str = include_str!("../../tests/data/homarr-0.15-default.json");

    fn names(found: &[Found]) -> Vec<(&str, &str)> {
        found
            .iter()
            .map(|f| (f.group.as_str(), f.name.as_str()))
            .collect()
    }

    #[test]
    fn the_app_list_of_homarr_1_is_read() {
        let (source, found) = read_any(APP_LIST.as_bytes()).unwrap();
        assert_eq!(source, Source::Homarr);
        assert_eq!(found.len(), 9);
        let jellyfin = found.iter().find(|f| f.name == "Jellyfin").unwrap();
        assert_eq!(jellyfin.href, "https://jellyfin.example.com");
        assert!(jellyfin.icon.ends_with("jellyfin.svg"));
        assert_eq!(jellyfin.group, "");
        assert_eq!(jellyfin.skipped, None);
        let router = found.iter().find(|f| f.name == "Router").unwrap();
        assert_eq!(router.skipped, Some(Skipped::NoLink), "no link in Homarr");
        // The address Homarr pings isn't the app's link.
        assert!(!found.iter().any(|f| f.href.contains("jellyfin:8096")));
    }

    #[test]
    fn an_old_board_is_read_by_category() {
        let (source, found) = read_any(OLD_BOARD.as_bytes()).unwrap();
        assert_eq!(source, Source::Homarr);
        assert_eq!(
            names(&found),
            [
                ("", "Documentation"),
                ("", "Discord"),
                ("", "Contribute"),
                ("", "Donate"),
                // In a wrapper after the categories: put with the other
                // ungrouped apps, above every heading, not under "Network".
                ("", "Notes"),
                ("Media", "Jellyfin"),
                ("Media", "Sonarr"),
                ("Network", "Pi-hole"),
                ("Network", "Router"),
            ]
        );
        let link = |name: &str| found.iter().find(|f| f.name == name).unwrap();
        // The public address wins over the one Homarr uses inside.
        assert_eq!(link("Jellyfin").href, "https://jellyfin.example.com");
        assert_eq!(link("Pi-hole").href, "http://pihole.lan/admin");
        // No public address: the inside one.
        assert_eq!(link("Sonarr").href, "http://sonarr:8989");
        assert_eq!(link("Router").skipped, Some(Skipped::NoLink));
        assert!(link("Jellyfin").icon.ends_with("jellyfin.png"));
    }

    #[test]
    fn secrets_in_a_board_are_never_read() {
        assert!(OLD_BOARD.contains("FIXTURE-SECRET"), "the test has secrets");
        let (_, found) = read_any(OLD_BOARD.as_bytes()).unwrap();
        let everything = format!("{found:?}");
        assert!(!everything.contains("FIXTURE-SECRET"));
        // A link field holding a key elsewhere isn't read either.
        let list = br#"[{"name":"A","href":"http://a.lan","iconUrl":"","apiKey":"sekrit","password":"pw","pingUrl":"http://u:sekrit@a.lan"}]"#;
        let (_, found) = read_any(list).unwrap();
        assert!(!format!("{found:?}").contains("sekrit"));
    }

    #[test]
    fn odd_entries_are_passed_over() {
        let list = br#"[{"name":"","href":"http://a.lan","iconUrl":""},{"href":"http://b.lan"},7,{"name":"C","href":null,"iconUrl":5},{"name":"D\u0007","href":"http://d.lan","iconUrl":""}]"#;
        let (_, found) = read_any(list).unwrap();
        assert_eq!(names(&found), [("", "C"), ("", "D")]);
        assert_eq!(found[0].skipped, Some(Skipped::NoLink));
        assert_eq!(found[0].icon, "5");
        let board = br#"{"schemaVersion":1,"categories":[{"id":"c","name":"Mine","position":"x"}],"apps":[{"name":"E","url":"http://e.lan","area":{"type":"category","properties":{"id":"gone"}}},{"name":"F","url":"http://f.lan","area":{"type":"category","properties":{"id":"c"}}},{"name":"G"}]}"#;
        let (_, found) = read_any(board).unwrap();
        assert_eq!(names(&found), [("", "E"), ("", "G"), ("Mine", "F")]);
    }

    #[test]
    fn many_apps_stop_at_the_most_listed() {
        let mut list = String::from("[");
        for n in 0..400 {
            list.push_str(&format!(r#"{{"name":"A{n}","href":"http://a{n}.lan"}},"#));
        }
        list.push_str(r#"{"name":"last","href":"http://z.lan"}]"#);
        let (_, found) = read_any(list.as_bytes()).unwrap();
        assert_eq!(found.len(), MAX_SERVICES);
    }

    #[test]
    fn a_crafted_board_is_capped_without_blowing_up() {
        // A huge category name and thousands of apps in it: each app used
        // to copy the whole name before the cap.
        let name = "N".repeat(130_000);
        let apps: Vec<Value> = (0..4_500)
            .map(|n| {
                serde_json::json!({"name": format!("A{n}"), "url": format!("http://a{n}.lan"),
                    "area": {"type": "category", "properties": {"id": "c"}}})
            })
            .collect();
        let board = serde_json::json!({"schemaVersion": 1,
            "categories": [{"id": "c", "name": name, "position": 0}], "apps": apps});
        let found = read(&board).unwrap();
        assert_eq!(found.len(), MAX_SERVICES);
        assert_eq!(found[0].name, "A0", "the file's order");
        assert!(found.iter().all(|f| f.group.chars().count() == NAME_MAX));
    }

    #[test]
    fn other_json_is_not_homarr() {
        assert_eq!(read(&serde_json::json!([1, 2])), None);
        assert_eq!(read(&serde_json::json!({"apps": []})), None);
        assert_eq!(read(&serde_json::json!([{"name": "x"}])), None);
        assert_eq!(
            read_any(br#"{"schemaVersion":1,"apps":[]}"#),
            Err(Refused::NotServices)
        );
    }
}

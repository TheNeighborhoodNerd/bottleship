//! Reading Organizr's tabs (step 45f, `f141`) into the import's list.
//!
//! The file is what Organizr's API gives for `GET /api/v2/tabs` (checked
//! with Organizr 2.1): open that address while signed in to Organizr as an
//! admin and save the page. It holds `tabs` (each with a name, a public
//! `url`, a `url_local`, an image and a category) and `categories`.
//!
//! Only names, links, images, category names and who may see each tab are
//! read. Organizr's own pages (tab type 0, such as its Settings) aren't
//! apps, and tabs switched off aren't in use: both are left out.

use std::collections::HashMap;

use serde_json::Value;

use super::{Found, MAX_SERVICES, found, is_web, json_text, unescaped};
use crate::access::Access;
use crate::auth::Rank;
use crate::dashboards::TileAccess;

/// Reads Organizr's tabs, or `None` if the value isn't shaped like them.
/// Takes the whole answer (`{"response": {"data": ...}}`) or just `data`.
pub fn read(value: &Value) -> Option<Vec<Found>> {
    let data = value
        .get("response")
        .and_then(|response| response.get("data"))
        .unwrap_or(value);
    let tabs = data.get("tabs")?.as_array()?;
    // Category id → (its place in the list, its name).
    let mut categories: HashMap<String, (usize, String)> = HashMap::new();
    for (at, category) in data
        .get("categories")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
    {
        categories
            .entry(json_text(category, "category_id"))
            // Organizr keeps names with HTML's codes in them ("Movies &amp; TV").
            .or_insert_with(|| (at, unescaped(&json_text(category, "category"))));
    }
    let mut kept: Vec<(usize, &str, &Value)> = tabs
        .iter()
        .filter(|tab| tab.is_object() && json_text(tab, "type") != "0")
        .filter(|tab| !is_off(tab))
        .filter(|tab| !json_text(tab, "name").trim().is_empty())
        .map(|tab| {
            let (at, name) = categories
                .get(&json_text(tab, "category_id"))
                .map_or((usize::MAX, ""), |(at, name)| (*at, name.as_str()));
            (at, name, tab)
        })
        .collect();
    // By category, in the categories' order (unknown ones last), so each
    // heading comes once. Stable: the tabs' order inside a category.
    kept.sort_by_key(|tab| tab.0);
    kept.truncate(MAX_SERVICES);
    Some(
        kept.into_iter()
            .map(|(_, group, tab)| {
                let mut item = found(
                    group,
                    &unescaped(&json_text(tab, "name")),
                    &link_of(tab),
                    &json_text(tab, "image"),
                );
                item.access = access_of(tab);
                item
            })
            .collect(),
    )
}

/// A tab switched off in Organizr (`enabled` 0 or false).
fn is_off(tab: &Value) -> bool {
    match tab.get("enabled") {
        Some(Value::Bool(on)) => !on,
        _ => json_text(tab, "enabled").trim() == "0",
    }
}

/// Who sees a tab in Organizr, as a tile's access. A tab's `group_id` is
/// the lowest group that sees it, and Organizr's groups are ranks: 0 Admin,
/// 1 Co-Admin, 2 Super User, 3 Power User, 4 User, 999 Guest (anyone);
/// groups an admin added sit between them. No `group_id`: whoever sees the
/// dashboard. One that can't be read: admins only (it fails closed).
fn access_of(tab: &Value) -> TileAccess {
    if tab.get("group_id").is_none() {
        return TileAccess::Same;
    }
    match json_text(tab, "group_id").trim().parse::<i64>() {
        Ok(999..) => TileAccess::Same,
        Ok(4..) => TileAccess::Narrower(Access::SignedIn),
        Ok(3) => TileAccess::Narrower(Access::RankAndAbove(Rank::PowerUser)),
        Ok(2) => TileAccess::Narrower(Access::RankAndAbove(Rank::SuperUser)),
        _ => TileAccess::Narrower(Access::Admins),
    }
}

/// The public address (`url`) first, else the home one (`url_local`).
fn link_of(tab: &Value) -> String {
    let url = json_text(tab, "url");
    let local = json_text(tab, "url_local");
    if !is_web(&url) && is_web(&local) {
        local
    } else {
        url
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::super::{Refused, Skipped, Source, read_any};
    use super::*;

    /// From a real Organizr 2.1 (`GET /api/v2/tabs`), tabs in two categories.
    const TABS: &str = include_str!("../../tests/data/organizr-tabs.json");

    fn names(found: &[Found]) -> Vec<(&str, &str)> {
        found
            .iter()
            .map(|f| (f.group.as_str(), f.name.as_str()))
            .collect()
    }

    #[test]
    fn organizrs_tabs_are_read_by_category() {
        let (source, found) = read_any(TABS.as_bytes()).unwrap();
        assert_eq!(source, Source::Organizr);
        assert_eq!(
            names(&found),
            [
                ("Media", "Jellyfin"),
                ("Media", "Sonarr"),
                ("Media", "Radarr"),
                ("Network", "Pi-hole"),
                ("Network", "Router"),
            ],
            "Organizr's own Settings and Homepage tabs are left out"
        );
        assert_eq!(
            found[0].href, "https://jellyfin.example.com",
            "public first"
        );
        assert_eq!(found[0].icon, "plugins/images/tabs/jellyfin.png");
        assert_eq!(found[0].skipped, None);
        assert_eq!(found[2].skipped, Some(Skipped::NoLink), "a path only");
        assert_eq!(found[4].skipped, Some(Skipped::NoLink));
        // Organizr's default for a new tab is Co-Admin and above.
        assert!(
            found
                .iter()
                .all(|f| f.access == TileAccess::Narrower(Access::Admins))
        );
    }

    /// As a real Organizr 2.1 keeps them: names escaped, addresses not.
    #[test]
    fn names_are_shown_as_they_were_typed() {
        let file = serde_json::json!({"tabs": [
            {"name": "T\u{e9}st &amp; &quot;Q&quot; &#039;S&#039; &lt;x&gt; &amp;lt;", "type": 1, "enabled": 1,
             "url": "https://q.example/?a=1&b=2", "category_id": 3, "group_id": 4}],
            "categories": [{"category": "Movies &amp; TV", "category_id": 3}]});
        let found = read(&file).unwrap();
        assert_eq!(
            names(&found),
            [("Movies & TV", "T\u{e9}st & \"Q\" 'S' <x> &lt;")]
        );
        assert_eq!(found[0].href, "https://q.example/?a=1&b=2");
    }

    #[test]
    fn who_sees_a_tab_is_kept() {
        let tab = |group: &str| {
            let tabs =
                format!(r#"{{"tabs":[{{"name":"A","url":"http://a.lan","type":1{group}}}]}}"#);
            read_any(tabs.as_bytes()).unwrap().1[0].access.clone()
        };
        let narrower = TileAccess::Narrower;
        assert_eq!(tab(r#","group_id":0"#), narrower(Access::Admins));
        assert_eq!(tab(r#","group_id":"1""#), narrower(Access::Admins));
        assert_eq!(
            tab(r#","group_id":2"#),
            narrower(Access::RankAndAbove(Rank::SuperUser))
        );
        assert_eq!(
            tab(r#","group_id":3"#),
            narrower(Access::RankAndAbove(Rank::PowerUser))
        );
        assert_eq!(tab(r#","group_id":4"#), narrower(Access::SignedIn));
        assert_eq!(tab(r#","group_id":7"#), narrower(Access::SignedIn));
        assert_eq!(tab(r#","group_id":999"#), TileAccess::Same);
        assert_eq!(tab(""), TileAccess::Same);
        assert_eq!(tab(r#","group_id":"x""#), narrower(Access::Admins));
        assert_eq!(tab(r#","group_id":-1"#), narrower(Access::Admins));
    }

    #[test]
    fn tabs_switched_off_are_left_out() {
        let tabs = br#"{"tabs":[{"name":"Off","url":"http://a.lan","type":1,"enabled":0},{"name":"Off too","url":"http://b.lan","type":1,"enabled":false},{"name":"On","url":"http://c.lan","type":1,"enabled":"1"}]}"#;
        let (_, found) = read_any(tabs).unwrap();
        assert_eq!(names(&found), [("", "On")]);
    }

    #[test]
    fn each_heading_comes_once() {
        let tabs = br#"{"tabs":[
            {"name":"A","url":"http://a.lan","type":1,"category_id":2},
            {"name":"B","url":"http://b.lan","type":1,"category_id":1},
            {"name":"C","url":"http://c.lan","type":1,"category_id":2},
            {"name":"D","url":"http://d.lan","type":1,"category_id":9},
            {"name":"E","url":"http://e.lan","type":1,"category_id":1}],
            "categories":[{"category_id":1,"category":"One"},{"category_id":2,"category":"Two"}]}"#;
        let (_, found) = read_any(tabs).unwrap();
        assert_eq!(
            names(&found),
            [
                ("", "D"),
                ("One", "B"),
                ("One", "E"),
                ("Two", "A"),
                ("Two", "C")
            ]
        );
    }

    #[test]
    fn the_home_address_is_used_when_theres_no_public_one() {
        let tabs = br#"{"tabs":[{"name":"NAS","url":"","url_local":"http://nas.lan","type":2,"category_id":9}],"categories":[]}"#;
        let (_, found) = read_any(tabs).unwrap();
        assert_eq!(found[0].href, "http://nas.lan");
        assert_eq!(found[0].group, "", "an unknown category: no heading");
    }

    #[test]
    fn secret_looking_fields_are_never_read() {
        let tabs = br#"{"response":{"data":{"tabs":[{"name":"A","url":"http://a.lan","type":1,"category_id":0,"token":"sekrit-token","apiKey":"sekrit-key","password":"sekrit-pw","splash":"sekrit"}],"categories":[{"category_id":0,"category":"Unsorted","api_key":"sekrit"}]},"token":"sekrit"}}"#;
        let (_, found) = read_any(tabs).unwrap();
        assert_eq!(names(&found), [("Unsorted", "A")]);
        assert!(!format!("{found:?}").contains("sekrit"));
    }

    #[test]
    fn odd_tabs_are_passed_over() {
        let tabs = br#"{"tabs":[1,null,{"name":"  "},{"name":"B","url":"javascript:alert(1)","type":"1"},{"name":"C","url":"http://u:pw@c.lan","type":1}]}"#;
        let (_, found) = read_any(tabs).unwrap();
        assert_eq!(names(&found), [("", "B"), ("", "C")]);
        assert_eq!(found[0].skipped, Some(Skipped::NoLink));
        assert_eq!(found[1].skipped, Some(Skipped::Password));
    }

    #[test]
    fn many_tabs_stop_at_the_most_listed() {
        let tabs: Vec<Value> = (0..400)
            .map(|n| serde_json::json!({"name": format!("T{n}"), "url": format!("http://t{n}.lan"), "type": 1}))
            .collect();
        let found = read(&serde_json::json!({ "tabs": tabs })).unwrap();
        assert_eq!(found.len(), MAX_SERVICES);
    }

    #[test]
    fn other_json_is_not_organizr() {
        assert_eq!(read(&serde_json::json!({"tab": []})), None);
        assert_eq!(read(&serde_json::json!({"tabs": {}})), None);
        assert_eq!(
            read_any(br#"{"response":{"data":{"tabs":[]}}}"#),
            Err(Refused::NotServices)
        );
        assert_eq!(
            read_any(br#"{"tabs":[{"name":"Settings","url":"api/v2/page/settings","type":0}]}"#),
            Err(Refused::NotServices),
            "only Organizr's own pages"
        );
    }
}

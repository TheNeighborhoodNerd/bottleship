//! What a Homarr board becomes in Bottleship (#261): which items, with which
//! options and where, and what is left out and why. Only decides; nothing is
//! saved here ([`super::homarr_write`] does that), so the review page and
//! the saved board can't differ.
//!
//! Homarr's side rails are columns beside the main grid, counted in the
//! layout's columns, so they become the outermost columns of one grid and
//! everything stays where it was.

use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use std::collections::HashMap;

use super::homarr_db::{Board, Homarr, Item, Layout, Part, Place, Role};
use crate::boards::grid::{self, Rect};
use crate::boards::look::{self, BoardLook, LookRefused};
use crate::boards::widgets;
use crate::boards::{BASE_BREAKPOINT, BASE_COLUMNS, MOBILE_COLUMNS};
use crate::machines::range::Range;
use crate::machines::words;

/// Most items on one board (edit mode's limit too), and the longest spent
/// finding free places.
const MAX_ITEMS: usize = crate::boards::save::MAX_ITEMS;
const MAX_FITTING: Duration = Duration::from_secs(3);
/// Most layouts brought over.
const MAX_LAYOUTS: usize = 10;

/// Why something wasn't brought over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Why {
    /// Bottleship has no such item (yet).
    NoSuchItem,
    /// Its app or integration is gone, or is one Bottleship can't read.
    NothingToShow,
    /// Its address can't be used here (no web address, a password or key in
    /// it, or somewhere Bottleship never reads from).
    Address,
    /// It has nothing in it.
    Empty,
    /// The board already has as many items as a board can.
    TooMany,
    /// Bottleship no longer supports that app (it was removed on purpose).
    Removed,
}

/// What an item becomes.
#[derive(Debug, Clone, PartialEq)]
pub enum What {
    /// An app item for this app ([`Homarr::apps`]).
    App {
        app: usize,
        options: Map<String, Value>,
    },
    /// An item that is all options. `apps` and `connections` are put into
    /// the options once they have numbers here.
    Item {
        kind: &'static str,
        options: Map<String, Value>,
        apps: Vec<usize>,
        connections: Vec<Connection>,
    },
    /// Live news from one integration.
    Widget {
        connection: Connection,
        title: String,
    },
}

/// An app connection to make, or use if it is already there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connection {
    pub name: String,
    pub kind: &'static str,
    pub address: String,
    /// The weather's place, a stock symbol, a game server's name or a
    /// GitHub `owner/repo`: the connection's "key", which Homarr keeps in the
    /// item and which is no secret. No other key ever comes from Homarr.
    pub place: Option<String>,
}

/// Where something sits on the new board: a tab (by its turn) or a container
/// (by its place in [`BoardPlan::containers`]) (#261).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Parent {
    Tab(usize),
    Container(usize),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Planned {
    pub what: What,
    /// Its tab or container, the same in every layout.
    pub parent: Parent,
    /// One place per layout of the plan, in its parent.
    pub places: Vec<Rect>,
}

/// A Homarr container, as one of Bottleship's (#261).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanContainer {
    pub name: String,
    pub collapsible: bool,
    /// Always earlier in the list than itself, when a container.
    pub parent: Parent,
    pub places: Vec<Rect>,
    /// A card deck: whether it rotates, and the seconds on each card. Its
    /// cards are the containers that follow it (#583).
    pub deck: Option<(bool, u16)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanLayout {
    pub name: String,
    pub role: Role,
    pub columns: u16,
    pub breakpoint: u16,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BoardPlan {
    pub name: String,
    pub look: BoardLook,
    pub layouts: Vec<PlanLayout>,
    /// The tabs' names, the first tab first (at least one).
    pub tabs: Vec<String>,
    pub containers: Vec<PlanContainer>,
    pub items: Vec<Planned>,
    /// Homarr's name for each item left out, and why.
    pub left_out: Vec<(String, Why)>,
    /// The background picture, and whether there was one that can't come.
    pub picture: Option<Vec<u8>>,
    pub background_left_out: bool,
    pub css_left_out: bool,
    pub colours_left_out: bool,
}

/// Which of Bottleship's integrations reads a Homarr integration.
pub fn service_for(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "sonarr" => "sonarr",
        "radarr" => "radarr",
        "lidarr" => "lidarr",
        // Bookshelf is Readarr's successor and answers the same way.
        "readarr" => "bookshelf",
        "sportarr" => "sportarr",
        "prowlarr" => "prowlarr",
        "seerr" | "jellyseerr" | "overseerr" => "seerr",
        "jellyfin" => "jellyfin",
        "plex" => "plex",
        "qBittorrent" => "qbittorrent",
        "nzbGet" => "nzbget",
        "transmission" => "transmission",
        "piHole" => "pihole",
        "adGuardHome" => "adguardhome",
        "bazarr" => "bazarr",
        "stash" => "stash",
        "komga" => "komga",
        "immich" => "immich",
        "audiobookshelf" => "audiobookshelf",
        "unifiController" => "unifi",
        "proxmox" => "proxmox",
        "glances" => "glances",
        "nextcloud" => "nextcloud",
        "speedtestTracker" => "speedtest-tracker",
        "paperlessNgx" => "paperless-ngx",
        "traefik" => "traefik",
        "wud" => "wud",
        "gluetun" => "gluetun",
        "coolify" => "coolify",
        "sabNzbd" => "sabnzbd",
        "homeAssistant" => "homeassistant",
        "netdata" => "netdata",
        "peaNut" | "peanut" => "peanut",
        "youtarr" => "youtarr",
        "frigate" => "frigate",
        "prometheus" => "prometheus",
        "dockhand" => "dockhand",
        "freshrss" => "freshrss",
        "recasaos" => "recasaos",
        "llamaCpp" | "llamacpp" => "llamacpp",
        "opnsense" => "opnsense",
        "pfsense" => "pfsense",
        "tdarr" => "tdarr",
        "patchmon" => "patchmon",
        "thingport" => "thingport",
        "umami" => "umami",
        "wazuh" => "wazuh",
        "archiveTeamWarrior" => "archiveteam-warrior",
        _ => return None,
    })
}

/// Homarr's items that show their integrations' news, as Bottleship's own
/// widgets do (with fewer choices).
fn shows_news(kind: &str) -> bool {
    matches!(
        kind,
        // Homarr's two general items show one reading of any of ~100 apps;
        // here each connected app shows its own news.
        "stats"
            | "metricGraph"
            | "bazarr"
            | "immich-serverStats"
            | "audioStats"
            | "networkControllerSummary"
            | "networkControllerStatus"
            | "healthMonitoring"
            | "systemResources"
            | "speedtestTracker"
            | "paperlessNgx"
            | "traefik"
            | "wud"
            | "vpn"
            | "coolify"
            // Home Assistant's three items and Immich's picture carousel:
            // each connected app shows its own news (Home Assistant's
            // controls are on the app's own page, not on the board).
            | "ups"
            | "firewall"
            | "mediaTranscoding"
            | "llamacpp"
            | "patchmon"
            | "umami"
            | "wazuh"
            | "archiveTeamWarrior"
            | "thingport-libraryStats"
            | "thingport-models"
            | "thingport-featuredModel"
            | "thingport-activityHeatmap"
            | "smartHome-controls"
            | "smartHome-entityState"
            | "smartHome-executeAutomation"
            | "immich-albumCarousel"
    )
}

/// Homarr's items that are an item here too, shown from app connections.
fn connected_item(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "mediaServer" => "mediaserver",
        "downloads" => "downloads",
        "mediaMissing" => "mediamissing",
        "mediaReleases" => "latest",
        "dnsHoleSummary" | "dnsHoleControls" => "dnshole",
        "mediaRequests-requestList" | "mediaRequests-requestStats" => "requests",
        "indexerManager" => "indexers",
        _ => return None,
    })
}

/// The options of `kind` that Homarr's `given` has valid values for.
fn options_for(kind: &str, given: &Map<String, Value>) -> Map<String, Value> {
    let mut kept = Map::new();
    let Some(definition) = widgets::definition(kind) else {
        return kept;
    };
    for spec in definition.options {
        let Some(value) = given.get(spec.key).filter(|value| !value.is_null()) else {
            continue;
        };
        // One at a time, so one Bottleship can't take doesn't cost the rest.
        if let Ok(clean) = widgets::clean_options(definition, &json!({ spec.key: value }))
            && let Some(value) = clean.get(spec.key)
        {
            kept.insert(spec.key.to_string(), value.clone());
        }
    }
    kept
}

fn word<'a>(options: &'a Map<String, Value>, key: &str) -> &'a str {
    options.get(key).and_then(Value::as_str).unwrap_or("")
}

/// The address in an `<a …>` tag as it was written, when a note's link can
/// hold it: nothing in it ends the link early.
fn href(tag: &str) -> Option<String> {
    let at = tag.to_ascii_lowercase().find("href=\"")? + "href=\"".len();
    let value = tag.get(at..)?.split('"').next()?;
    let address = super::unescaped(value);
    let ends_it = |c: char| c.is_whitespace() || matches!(c, '(' | ')' | '<' | '>' | '\\');
    (!address.contains(ends_it)).then_some(address)
}

/// The words of Homarr's notebook, which keeps HTML: its tags are dropped,
/// and the ends of paragraphs, lines and list entries become line ends.
fn html_words(html: &str) -> String {
    let mut out = String::new();
    // Where each open link goes (`None`: not one a note may have), and the
    // next number of each open list (`None`: one with dots).
    let mut links: Vec<Option<String>> = Vec::new();
    let mut lists: Vec<Option<usize>> = Vec::new();
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let Some(end) = after.find('>') else {
            rest = "";
            break;
        };
        let written = &after[..end];
        let tag = written.to_ascii_lowercase();
        let name = tag
            .split(|c: char| c.is_whitespace() || c == '/')
            .find(|part| !part.is_empty())
            .unwrap_or("");
        let closes = tag.starts_with('/');
        match (name, closes) {
            ("br", _) => out.push('\n'),
            ("ul" | "ol", true) => {
                lists.pop();
                out.push_str("\n\n");
            }
            ("ul", false) => lists.push(None),
            ("ol", false) => lists.push(Some(1)),
            ("p" | "blockquote" | "pre" | "tr", true) => out.push_str("\n\n"),
            ("h1", false) => out.push_str("# "),
            ("h2", false) => out.push_str("## "),
            ("h3" | "h4" | "h5" | "h6", false) => out.push_str("### "),
            ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", true) => out.push_str("\n\n"),
            ("li", false) => {
                if tag.contains("data-checked=\"true\"") {
                    out.push_str("- [x] ");
                } else if tag.contains("data-checked") {
                    out.push_str("- [ ] ");
                } else if let Some(Some(number)) = lists.last_mut() {
                    out.push_str(&format!("{number}. "));
                    *number += 1;
                } else {
                    out.push_str("- ");
                }
            }
            ("li", true) => out.push('\n'),
            ("strong" | "b", _) => out.push_str("**"),
            ("em" | "i", _) => out.push('*'),
            ("s" | "del" | "strike", _) => out.push_str("~~"),
            ("a", false) => {
                let goes_to = href(written).filter(|to| super::link(to).1.is_none());
                if goes_to.is_some() {
                    out.push('[');
                }
                links.push(goes_to);
            }
            ("a", true) => {
                if let Some(Some(to)) = links.pop() {
                    // Its codes are read once more below, with the rest.
                    out.push_str(&["](", &to.replace('&', "&amp;"), ")"].concat());
                }
            }
            ("td" | "th", true) => out.push(' '),
            _ => {}
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    let plain = super::unescaped(&out);
    // A paragraph inside a list entry leaves an empty line; at most one stays.
    let mut lines: Vec<&str> = Vec::new();
    for line in plain.lines().map(str::trim_end) {
        if !(line.is_empty() && lines.last().is_none_or(|last| last.is_empty())) {
            lines.push(line);
        }
    }
    lines.join("\n").trim().to_string()
}

/// `items` of a countdown as lines in UTC's date and time.
fn countdown_lines(options: &Map<String, Value>, zone: &jiff::tz::TimeZone) -> Vec<String> {
    options
        .get("events")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .filter_map(|event| {
            let name = word(event, "label").replace('|', "/");
            // Homarr 2.16 stores `targetUtc`.
            let at: jiff::Timestamp = ["targetUtc", "target", "targetDate", "date"]
                .iter()
                .find_map(|key| word(event, key).parse().ok())?;
            let when = at
                .to_zoned_datetime(zone.clone())
                .strftime("%Y-%m-%d %H:%M");
            let yearly = match word(event, "recurrence") {
                "yearly" => " | yearly",
                _ => "",
            };
            let line = format!("{} | {when}{yearly}", name.trim());
            widgets::event_parts(&line).map(|_| line)
        })
        .take(20)
        .collect()
}

struct Planner<'a> {
    homarr: &'a Homarr,
    /// Integrations that are available and on here.
    available: &'a [String],
    zone: &'a jiff::tz::TimeZone,
}

impl Planner<'_> {
    /// The connections for an item's integrations that `wanted` accepts.
    fn connections(&self, item: &Item, wanted: impl Fn(&str) -> bool) -> Vec<Connection> {
        item.integrations
            .iter()
            .filter_map(|&at| self.homarr.integrations.get(at))
            .filter_map(|integration| {
                let kind = service_for(&integration.kind)?;
                let usable = self.available.iter().any(|on| on == kind) && wanted(kind);
                let address = crate::fetch::AppAddress::parse_connection(&integration.address)?;
                let address = address.to_string();
                (usable && address.len() <= crate::connections::MAX_ADDRESS_CHARS).then(|| {
                    Connection {
                        name: integration.name.clone(),
                        kind,
                        address,
                        place: None,
                    }
                })
            })
            .collect()
    }

    /// A metric graph as a Graph item, when every value it draws is one the
    /// item can keep (#585). Its readings name their connection by its place
    /// among the item's; the writer puts the real number there.
    fn graph(&self, item: &Item) -> Option<What> {
        let given = &item.options;
        let entries = given.get("entries")?.as_array()?;
        if entries.is_empty() || entries.len() > 4 {
            return None;
        }
        let mut connections: Vec<Connection> = Vec::new();
        let mut readings: Vec<Value> = Vec::new();
        for entry in entries {
            let word = |key: &str| entry.get(key).and_then(Value::as_str);
            if word("source")? != "stats" {
                return None;
            }
            let id = word("integrationId")?;
            let at = *item.integrations.iter().find(|&&at| {
                self.homarr
                    .integrations
                    .get(at)
                    .is_some_and(|integration| integration.id == id)
            })?;
            let only = Item {
                integrations: vec![at],
                ..item.clone()
            };
            let connection = self.connections(&only, |_| true).pop()?;
            let number = match (connection.kind, word("metric")?) {
                ("pihole", "dnsQueriesToday") => "queries",
                ("pihole", "adsBlockedToday") => "blocked",
                ("qbittorrent", "download") => "download",
                ("qbittorrent", "upload") => "upload",
                ("jellyfin", "sessions") => "count",
                _ => return None,
            };
            let place = connections
                .iter()
                .position(|known| *known == connection)
                .unwrap_or_else(|| {
                    connections.push(connection);
                    connections.len() - 1
                });
            let reading = json!(format!("app:{place}:{number}"));
            if !readings.contains(&reading) {
                readings.push(reading);
            }
        }
        let range = match given.get("timeRange").and_then(Value::as_str) {
            Some("6h") => Range::HalfDay,
            Some("24h") => Range::Day,
            _ => Range::Hour,
        };
        let layout = if given.get("layout") == Some(&json!("combined")) {
            words::GRAPH_TOGETHER
        } else {
            words::GRAPH_EACH
        };
        let mut options = Map::new();
        options.insert("readings".to_string(), Value::Array(readings));
        options.insert("range".to_string(), json!(words::range_label(range)));
        options.insert("layout".to_string(), json!(layout));
        Some(What::Item {
            kind: "graph",
            options,
            apps: Vec::new(),
            connections,
        })
    }

    /// An app whose address a tile can have.
    fn app(&self, at: usize) -> Result<usize, Why> {
        let app = self.homarr.apps.get(at).ok_or(Why::NothingToShow)?;
        match super::link(&app.address).1 {
            None => Ok(at),
            Some(_) => Err(Why::Address),
        }
    }

    /// What one item becomes: usually one item, one per integration for news.
    fn becomes(&self, item: &Item) -> Result<Vec<What>, Why> {
        let given = &item.options;
        let one = |kind: &'static str, options, apps, connections| {
            Ok(vec![What::Item {
                kind,
                options,
                apps,
                connections,
            }])
        };
        match item.kind.as_str() {
            "app" => {
                let app = self.app(*item.apps.first().ok_or(Why::NothingToShow)?)?;
                Ok(vec![What::App {
                    app,
                    options: options_for("app", given),
                }])
            }
            "bookmarks" => {
                let apps: Vec<usize> = item
                    .apps
                    .iter()
                    .filter_map(|&at| self.app(at).ok())
                    .collect();
                if apps.is_empty() {
                    return Err(Why::Empty);
                }
                let mut options = options_for("bookmarks", given);
                options.remove("apps");
                one("bookmarks", options, apps, Vec::new())
            }
            "clock" => one("clock", options_for("clock", given), Vec::new(), Vec::new()),
            "timer" => one("timer", options_for("timer", given), Vec::new(), Vec::new()),
            "countdown" => {
                let lines = countdown_lines(given, self.zone);
                if lines.is_empty() {
                    return Err(Why::Empty);
                }
                let mut options = options_for("countdown", given);
                options.insert("events".to_string(), json!(lines));
                one("countdown", options, Vec::new(), Vec::new())
            }
            "notebook" => {
                let words: String = html_words(word(given, "content"))
                    .chars()
                    .take(crate::dashboards::MAX_NOTE_CHARS)
                    .collect();
                if words.trim().is_empty() {
                    return Err(Why::Empty);
                }
                let mut options = options_for("note", given);
                options.insert(crate::boards::notes::CONTENT.to_string(), json!(words));
                one("note", options, Vec::new(), Vec::new())
            }
            "iframe" => {
                if super::link(word(given, "embedUrl")).1.is_some() {
                    return Err(Why::Address);
                }
                one(
                    "iframe",
                    options_for("iframe", given),
                    Vec::new(),
                    Vec::new(),
                )
            }
            "video" => {
                // Homarr's `feedUrl` is the address; ours checks it the same.
                if super::link(word(given, "feedUrl")).1.is_some() {
                    return Err(Why::Address);
                }
                one("video", options_for("video", given), Vec::new(), Vec::new())
            }
            // Homarr's Beszel items and system disks read Bottleship's machines.
            "beszelSystemTable" => one(
                "machines",
                options_for("machines", given),
                Vec::new(),
                Vec::new(),
            ),
            "beszelSystemGrid" | "beszelSystemStats" | "systemDisks" => {
                let mut options = options_for("machines", given);
                options.insert(
                    "face".into(),
                    Value::String(
                        if item.kind == "systemDisks" {
                            "drives"
                        } else {
                            "list"
                        }
                        .into(),
                    ),
                );
                one("machines", options, Vec::new(), Vec::new())
            }
            "dockerContainers" => one(
                "containers",
                options_for("containers", given),
                Vec::new(),
                Vec::new(),
            ),
            // Homarr's notifications and Beszel alerts show what is wrong here.
            "notifications" | "beszelAlerts" => one(
                "alerts",
                options_for("alerts", given),
                Vec::new(),
                Vec::new(),
            ),
            // Homarr's Uptime Kuma item shows Bottleship's own status checks.
            "uptimeKuma" => one(
                "checks",
                options_for("checks", given),
                Vec::new(),
                Vec::new(),
            ),
            "calendar" => {
                let accepted = widgets::definition("calendar").map_or(&[][..], |d| d.integrations);
                let connections = self.connections(item, |kind| accepted.contains(&kind));
                if connections.is_empty() {
                    return Err(Why::NothingToShow);
                }
                one("calendar", Map::new(), Vec::new(), connections)
            }
            "rssFeed" => {
                let feeds: Vec<Connection> = given
                    .get("feedUrls")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .filter(|url| super::link(url).1.is_none())
                    .filter_map(|url| {
                        let parsed = crate::fetch::AppAddress::parse_connection(url)?;
                        let address = parsed.to_string();
                        let fits = address.len() <= crate::connections::MAX_ADDRESS_CHARS;
                        fits.then(|| Connection {
                            name: parsed.host.clone(),
                            kind: "rss",
                            address,
                            place: None,
                        })
                    })
                    .take(10)
                    .collect();
                if feeds.is_empty() {
                    return Err(Why::Address);
                }
                one("rss", options_for("rss", given), Vec::new(), feeds)
            }
            "weather" => {
                // Homarr's own default when the item stored no place: Paris.
                let paris = json!({"name": "Paris", "latitude": 48.85341, "longitude": 2.3488});
                let location = given
                    .get("location")
                    .and_then(Value::as_object)
                    .or_else(|| paris.as_object());
                let number = |key: &str| location.and_then(|l| l.get(key)).and_then(Value::as_f64);
                let (Some(latitude), Some(longitude)) = (number("latitude"), number("longitude"))
                else {
                    return Err(Why::Empty);
                };
                let unit = match given.get("isFormatFahrenheit").and_then(Value::as_bool) {
                    Some(true) => ",F",
                    _ => "",
                };
                let place =
                    crate::integrations::place_kept(&format!("{latitude},{longitude}{unit}"))
                        .ok_or(Why::Empty)?;
                let name = location
                    .and_then(|location| location.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let connection = Connection {
                    name: if name.is_empty() {
                        "Weather".to_string()
                    } else {
                        name.to_string()
                    },
                    kind: "weather",
                    address: "https://api.open-meteo.com".to_string(),
                    place: Some(place),
                };
                one("weather", Map::new(), Vec::new(), vec![connection])
            }
            // s65: the same place, Open-Meteo's air quality host, and the
            // item's own choices (their names are Homarr's).
            "airQuality" => {
                // Homarr's own default when the item stored no place: Paris.
                let paris = json!({"name": "Paris", "latitude": 48.85341, "longitude": 2.3488});
                let location = given
                    .get("location")
                    .and_then(Value::as_object)
                    .or_else(|| paris.as_object());
                let number = |key: &str| location.and_then(|l| l.get(key)).and_then(Value::as_f64);
                let (Some(latitude), Some(longitude)) = (number("latitude"), number("longitude"))
                else {
                    return Err(Why::Empty);
                };
                let place = crate::integrations::place_kept(&format!("{latitude},{longitude}"))
                    .ok_or(Why::Empty)?;
                let name = location
                    .and_then(|location| location.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let connection = Connection {
                    name: if name.is_empty() {
                        "Air quality".to_string()
                    } else {
                        name.to_string()
                    },
                    kind: "airquality",
                    address: "https://air-quality-api.open-meteo.com".to_string(),
                    place: Some(place),
                };
                one(
                    "airquality",
                    options_for("airquality", given),
                    Vec::new(),
                    vec![connection],
                )
            }
            // Items that ask a service on the internet for one thing: the
            // thing (a symbol, a server, repositories) becomes the "key" of a
            // connection to that service, shown by an App news item.
            "stockPrice" => {
                let typed = word(given, "stock").trim().to_ascii_uppercase();
                let symbol = if typed.is_empty() {
                    "AAPL".to_string()
                } else {
                    typed
                };
                if !crate::integrations::path_key_ok(&symbol) {
                    return Err(Why::Empty);
                }
                let connection = Connection {
                    name: format!("Stock {symbol}"),
                    kind: "stock",
                    address: "https://query1.finance.yahoo.com".to_string(),
                    place: Some(symbol),
                };
                one("appnews", Map::new(), Vec::new(), vec![connection])
            }
            "timetable" => {
                // search.ch's stop board (or the same on a source of the
                // person's own); the stop's id or name is the key.
                let stop = word(given, "station").trim().to_string();
                if !crate::integrations::path_key_ok(&stop) {
                    return Err(Why::Empty);
                }
                let base = word(given, "baseUrl").trim();
                let address = if base.is_empty() {
                    Some("https://search.ch".to_string())
                } else {
                    crate::fetch::AppAddress::parse_connection(base)
                        .map(|address| address.to_string())
                        .filter(|address| address.len() <= crate::connections::MAX_ADDRESS_CHARS)
                };
                let Some(address) = address else {
                    return Err(Why::Address);
                };
                let connection = Connection {
                    name: format!("Timetable {stop}"),
                    kind: "timetable",
                    address,
                    place: Some(stop),
                };
                one("appnews", Map::new(), Vec::new(), vec![connection])
            }
            "minecraftServerStatus" => {
                // The status service reads Java servers by name; Bedrock
                // servers have another address on it, not carried over.
                if given.get("isBedrockServer").and_then(Value::as_bool) == Some(true) {
                    return Err(Why::NoSuchItem);
                }
                let domain = word(given, "domain").trim().to_ascii_lowercase();
                let domain = if domain.is_empty() {
                    "hypixel.net".to_string()
                } else {
                    domain
                };
                if !crate::integrations::path_key_ok(&domain) {
                    return Err(Why::Empty);
                }
                let title = word(given, "title").trim().to_string();
                let connection = Connection {
                    name: if title.is_empty() {
                        domain.clone()
                    } else {
                        title
                    },
                    kind: "minecraft",
                    address: "https://api.mcsrvstat.us".to_string(),
                    place: Some(domain),
                };
                one("appnews", Map::new(), Vec::new(), vec![connection])
            }
            "releases" => {
                // GitHub's repositories, up to six to an item; other
                // providers (Docker Hub, GitLab and so on) aren't read.
                let repositories = given
                    .get("repositories")
                    .and_then(Value::as_array)
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                let connections: Vec<Connection> = repositories
                    .iter()
                    .filter(|repository| {
                        repository.get("provider").and_then(Value::as_str) == Some("github")
                    })
                    .filter_map(|repository| {
                        let identifier =
                            repository.get("identifier").and_then(Value::as_str)?.trim();
                        (identifier.matches('/').count() == 1
                            && crate::integrations::path_key_ok(identifier))
                        .then(|| Connection {
                            name: repository
                                .get("name")
                                .and_then(Value::as_str)
                                .filter(|name| !name.trim().is_empty())
                                .unwrap_or(identifier)
                                .to_string(),
                            kind: "releases",
                            address: "https://api.github.com".to_string(),
                            place: Some(identifier.to_string()),
                        })
                    })
                    .collect();
                if connections.is_empty() {
                    return Err(Why::NothingToShow);
                }
                Ok(connections
                    .chunks(6)
                    .map(|apps| What::Item {
                        kind: "appnews",
                        options: Map::new(),
                        apps: Vec::new(),
                        connections: apps.to_vec(),
                    })
                    .collect())
            }
            kind if connected_item(kind).is_some() => {
                let here = connected_item(kind).unwrap_or("widget");
                let accepted = widgets::definition(here).map_or(&[][..], |d| d.integrations);
                let connections = self.connections(item, |kind| accepted.contains(&kind));
                // An app the item can't show (a plugin's Transmission or
                // AdGuard Home) still shows its own news beside it.
                // Not for the newest media: that news is who plays what.
                let others = match kind {
                    "mediaReleases" => Vec::new(),
                    _ => self.connections(item, |kind| !accepted.contains(&kind)),
                };
                let mut made = Vec::new();
                if !connections.is_empty() {
                    let mut options = options_for(here, given);
                    if here == "downloads" {
                        // Homarr has a choice for each sort of app, and more places.
                        let shown = |key: &str| given.get(key) != Some(&json!(false));
                        let completed = connections.iter().any(|connection| {
                            shown(match connection.kind {
                                "nzbget" => "showCompletedUsenet",
                                _ => "showCompletedTorrent",
                            })
                        });
                        options.insert("showCompleted".to_string(), json!(completed));
                        options
                            .entry("limitPerIntegration")
                            .or_insert_with(|| json!(50));
                    }
                    made.extend(one(here, options, Vec::new(), connections)?);
                }
                made.extend(others.into_iter().map(|connection| What::Widget {
                    title: connection.name.clone(),
                    connection,
                }));
                if made.is_empty() {
                    return Err(Why::NothingToShow);
                }
                Ok(made)
            }
            // Tracearr was taken out of Bottleship (2026-12-17): it is about
            // media streams, which this project is not about.
            "tracearr" => Err(Why::Removed),
            kind if shows_news(kind) => {
                if kind == "metricGraph"
                    && let Some(graph) = self.graph(item)
                {
                    return Ok(vec![graph]);
                }
                let connections = self.connections(item, |_| true);
                if connections.is_empty() {
                    return Err(Why::NothingToShow);
                }
                // The board's App news item, up to six apps to an item.
                Ok(connections
                    .chunks(6)
                    .map(|apps| What::Item {
                        kind: "appnews",
                        options: Map::new(),
                        apps: Vec::new(),
                        connections: apps.to_vec(),
                    })
                    .collect())
            }
            // No match yet: left off the board and named in the import's
            // list of what wasn't carried over (no card that does nothing).
            _ => Err(Why::NoSuchItem),
        }
    }
}

/// A cell count from the file, in bounds.
fn cells(number: i64) -> u16 {
    u16::try_from(number.clamp(1, i64::from(grid::MAX_CELLS))).unwrap_or(1)
}

/// The board's layouts here: one Mobile, one Base, then its custom ones, with
/// the place of each in Homarr's list.
fn layouts(board: &Board) -> Vec<(PlanLayout, Option<usize>)> {
    let find = |role: Role| board.layouts.iter().position(|layout| layout.role == role);
    let mobile = find(Role::Mobile);
    let base = find(Role::Base).or_else(|| {
        // Older boards have no roles: the widest is Base.
        (0..board.layouts.len())
            .filter(|&at| Some(at) != mobile)
            .max_by_key(|&at| board.layouts[at].columns)
    });
    let made = |at: Option<usize>, role, name: &str, columns, breakpoint| {
        let from = at.and_then(|at| board.layouts.get(at));
        (
            PlanLayout {
                name: name.to_string(),
                role,
                columns: from.map_or(columns, |layout| cells(layout.columns)),
                breakpoint: from.map_or(breakpoint, |layout| breakpoint_of(layout, role)),
            },
            at,
        )
    };
    let mut all = vec![
        made(mobile, Role::Mobile, "Mobile", MOBILE_COLUMNS, 0),
        made(base, Role::Base, "Base", BASE_COLUMNS, BASE_BREAKPOINT),
    ];
    for (at, layout) in board.layouts.iter().enumerate() {
        if Some(at) == mobile || Some(at) == base || all.len() >= MAX_LAYOUTS {
            continue;
        }
        let breakpoint = breakpoint_of(layout, Role::Custom);
        // Two layouts can't start at the same width.
        if all.iter().any(|(kept, _)| kept.breakpoint == breakpoint) {
            continue;
        }
        let name: String = layout.name.trim().chars().take(32).collect();
        all.push((
            PlanLayout {
                name: if name.is_empty() {
                    format!("{breakpoint} px")
                } else {
                    name
                },
                role: Role::Custom,
                columns: cells(layout.columns),
                breakpoint,
            },
            Some(at),
        ));
    }
    all
}

fn breakpoint_of(layout: &Layout, role: Role) -> u16 {
    match role {
        Role::Mobile => 0,
        _ => u16::try_from(layout.breakpoint.clamp(1, 32_767)).unwrap_or(BASE_BREAKPOINT),
    }
}

/// How far down each section's items start on the first tab: sections
/// that become nothing of their own ([`Becomes::Flat`]) go below its main
/// part and rails, in the board's order.
fn section_tops(board: &Board, layout: usize, becomes: &[Becomes]) -> Vec<i64> {
    let mut heights = vec![0i64; board.sections.len()];
    for place in board.items.iter().flat_map(|item| &item.places) {
        if place.layout == layout
            && let Some(height) = heights.get_mut(place.section)
        {
            *height = (*height).max(place.y + place.h);
        }
    }
    // A container takes room in its parent too.
    for (at, section) in board.sections.iter().enumerate() {
        if !matches!(becomes.get(at), Some(Becomes::Container(_))) {
            continue;
        }
        for place in section.places.iter().filter(|place| place.layout == layout) {
            if let Some(height) = heights.get_mut(place.parent) {
                *height = (*height).max(place.y + place.h);
            }
        }
    }
    let first = |at: usize| matches!(becomes.get(at), Some(Becomes::Rail | Becomes::Tab(0)));
    let flat = |at: usize| matches!(becomes.get(at), Some(Becomes::Flat) | None);
    let mut tops = vec![0i64; board.sections.len()];
    let mut next = heights
        .iter()
        .enumerate()
        .filter(|(at, _)| first(*at))
        .map(|(_, height)| *height)
        .max()
        .unwrap_or(0);
    for at in 0..board.sections.len() {
        if flat(at) {
            tops[at] = next;
            next += heights[at];
        }
    }
    tops
}

/// What a Homarr section becomes here (#261).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Becomes {
    /// A tab, by its turn (the main lane's first root is the first tab).
    Tab(usize),
    /// A side rail: the first tab's outermost columns.
    Rail,
    /// A container, by its place in the plan's list.
    Container(usize),
    /// Nothing of its own: what is in it goes below the first tab's main
    /// part (an old category, a sixth tab, a container nested too deep).
    Flat,
}

/// The board's sections as tabs and containers: the tabs' names, what each
/// section becomes, and each container's section and parent (a parent
/// always comes before its children).
fn sections_of(
    board: &Board,
    base: Option<usize>,
) -> (Vec<String>, Vec<Becomes>, Vec<(usize, Parent)>) {
    let mut becomes = vec![Becomes::Flat; board.sections.len()];
    let mut tabs = Vec::new();
    let main = board
        .sections
        .iter()
        .position(|section| section.part == Part::Main);
    tabs.push(main.map_or(String::new(), |at| cut(&board.sections[at].name, 32)));
    if let Some(main) = main {
        becomes[main] = Becomes::Tab(0);
    }
    for (at, section) in board.sections.iter().enumerate() {
        match section.part {
            Part::LeftRail | Part::RightRail => becomes[at] = Becomes::Rail,
            Part::Tab if tabs.len() < crate::boards::MAX_TABS => {
                becomes[at] = Becomes::Tab(tabs.len());
                tabs.push(cut(&section.name, 32));
            }
            _ => {}
        }
    }
    // Containers, parents first; one nested deeper than a board allows, or
    // in something that isn't a tab or a container, is flattened.
    let mut containers: Vec<(usize, Parent)> = Vec::new();
    let mut depth: Vec<usize> = Vec::new();
    let mut waiting: Vec<usize> = (0..board.sections.len())
        .filter(|&at| board.sections[at].part == Part::Container)
        .collect();
    for _ in 0..=crate::boards::save::MAX_DEPTH {
        let mut still = Vec::new();
        for at in waiting {
            let section = &board.sections[at];
            let place = section
                .places
                .iter()
                .find(|place| Some(place.layout) == base)
                .or_else(|| section.places.first());
            let Some(place) = place else {
                continue;
            };
            let (parent, level) = match becomes.get(place.parent) {
                Some(Becomes::Tab(tab)) => (Parent::Tab(*tab), 1),
                Some(Becomes::Rail) => (Parent::Tab(0), 1),
                Some(Becomes::Container(of)) => (Parent::Container(*of), depth[*of] + 1),
                _ if board
                    .sections
                    .get(place.parent)
                    .is_some_and(|p| p.part == Part::Container) =>
                {
                    still.push(at);
                    continue;
                }
                _ => continue,
            };
            if level > crate::boards::save::MAX_DEPTH
                || containers.len() >= crate::boards::save::MAX_CONTAINERS
            {
                continue;
            }
            becomes[at] = Becomes::Container(containers.len());
            containers.push((at, parent));
            depth.push(level);
        }
        waiting = still;
    }
    (tabs, becomes, containers)
}

/// How deep something in `parent` sits: 1 on a tab.
fn level_of(containers: &[PlanContainer], parent: Parent) -> usize {
    let mut at = parent;
    let mut level = 1;
    while let Parent::Container(of) = at {
        let Some(container) = containers.get(of) else {
            break;
        };
        at = container.parent;
        level += 1;
    }
    level
}

/// The decks that use their last row, so need one more under the names of
/// their cards: (Homarr's parent, layout, the deck's bottom, its section).
fn taller_decks(
    board: &Board,
    sections: &[(usize, Parent)],
    layouts: &[(PlanLayout, Option<usize>)],
    wanted: &impl Fn(usize, u16, usize, &Place) -> Option<(Parent, Rect)>,
) -> Vec<(Parent, usize, u16, usize)> {
    let mut taller = Vec::new();
    for (at, parent) in sections {
        let section = &board.sections[*at];
        if section.deck.is_none() {
            continue;
        }
        for (index, (layout, from)) in layouts.iter().enumerate() {
            let Some(from) = *from else {
                continue;
            };
            let Some(place) = section.places.iter().find(|place| place.layout == from) else {
                continue;
            };
            let full = board.items.iter().any(|item| {
                item.places.iter().any(|inside| {
                    inside.layout == from
                        && inside.section == *at
                        && inside.y.saturating_add(inside.h) >= place.h
                })
            });
            let as_item = Place {
                layout: from,
                section: place.parent,
                x: place.x,
                y: place.y,
                w: place.w,
                h: place.h,
            };
            if let Some((there, rect)) = wanted(from, layout.columns, place.parent, &as_item)
                && full
                && there == *parent
            {
                taller.push((*parent, index, rect.y.saturating_add(rect.h), *at));
            }
        }
    }
    taller
}

/// Where a place is on the one grid, if it fits it.
fn on_grid(
    board: &Board,
    layout: &Layout,
    columns: u16,
    tops: &[i64],
    place: &Place,
) -> Option<Rect> {
    let section = board.sections.get(place.section)?;
    let x = match section.part {
        Part::LeftRail => place.x,
        Part::Main | Part::Tab | Part::Container | Part::Other => layout.left + place.x,
        Part::RightRail => layout.columns - layout.right + place.x,
    };
    let y = tops.get(place.section)? + place.y;
    let rect = Rect::new(
        u16::try_from(x).ok()?,
        u16::try_from(y).ok()?,
        u16::try_from(place.w).ok()?,
        u16::try_from(place.h).ok()?,
    );
    grid::check(&[rect], columns, None).is_ok().then_some(rect)
}

/// A place shared by `count` items: one above another, else side by side.
fn shared(rect: Rect, count: u16) -> Option<Vec<Rect>> {
    if count <= 1 {
        return Some(vec![rect]);
    }
    if rect.h >= count {
        let each = rect.h / count;
        return Some(
            (0..count)
                .map(|at| {
                    let y = rect.y + at * each;
                    let h = if at + 1 == count {
                        rect.h - at * each
                    } else {
                        each
                    };
                    Rect::new(rect.x, y, rect.w, h)
                })
                .collect(),
        );
    }
    if rect.w >= count {
        let each = rect.w / count;
        return Some(
            (0..count)
                .map(|at| {
                    let x = rect.x + at * each;
                    let w = if at + 1 == count {
                        rect.w - at * each
                    } else {
                        each
                    };
                    Rect::new(x, rect.y, w, rect.h)
                })
                .collect(),
        );
    }
    None
}

/// The board's look, as far as it fits.
fn look_of(board: &Board) -> (BoardLook, bool) {
    let mut look = BoardLook {
        page_title: cut(&board.page_title, look::MAX_TITLE_CHARS),
        meta_title: cut(&board.meta_title, look::MAX_TITLE_CHARS),
        primary_color: board.primary.clone(),
        secondary_color: board.secondary.clone(),
        opacity: u8::try_from(board.opacity.clamp(0, 100)).unwrap_or(100),
        item_radius: board.radius.clone(),
        container_opacity: board
            .container_opacity
            .and_then(|solid| u8::try_from(solid.clamp(0, 100)).ok()),
        status_off: board.status_off,
        background_attachment: board.background_attachment.clone(),
        background_repeat: board.background_repeat.clone(),
        background_size: board.background_size.clone(),
        ..BoardLook::default()
    };
    let mut colours_left_out = false;
    if let Err(refused) = look::check(&look) {
        for problem in refused {
            match problem {
                LookRefused::NotAColour {
                    field: "secondary_color",
                } => look.secondary_color.clear(),
                LookRefused::NotAColour { .. } | LookRefused::PrimaryUnreadable => {
                    look.primary_color.clear();
                }
                LookRefused::UnknownRadius => {
                    look.item_radius.clear();
                    continue;
                }
                _ => continue,
            }
            colours_left_out = true;
        }
    }
    // The tidied copy: the table takes colours in lower case only.
    match look::check(&look) {
        Ok(tidy) => (tidy, colours_left_out),
        Err(_) => (BoardLook::default(), true),
    }
}

/// Finds each thing its places, layout by layout, in its parent: where
/// Homarr had it if that is free, else the first free cells. A container
/// that doesn't fit something in some layout sends it to its tab instead,
/// where there is always room (below everything).
struct Fitter {
    /// Each layout's columns.
    columns: Vec<u16>,
    /// What is taken in each parent, in each layout.
    taken: Vec<HashMap<Parent, Vec<Rect>>>,
    /// Each container's places so far, and its parent.
    boxes: Vec<Vec<Rect>>,
    parents: Vec<Parent>,
    started: Instant,
}

impl Fitter {
    fn tab_of(&self, parent: Parent) -> Parent {
        let mut at = parent;
        for _ in 0..=crate::boards::save::MAX_DEPTH {
            match at {
                Parent::Tab(_) => return at,
                Parent::Container(of) => {
                    at = self.parents.get(of).copied().unwrap_or(Parent::Tab(0))
                }
            }
        }
        Parent::Tab(0)
    }

    /// Columns and rows of `parent` in layout `layout` (a tab grows).
    fn room(&self, parent: Parent, layout: usize) -> (u16, Option<u16>) {
        match parent {
            Parent::Tab(_) => (self.columns[layout], None),
            Parent::Container(of) => self
                .boxes
                .get(of)
                .and_then(|places| places.get(layout))
                .map_or((1, Some(1)), |rect| (rect.w, Some(rect.h))),
        }
    }

    fn one(
        &self,
        parent: Parent,
        layout: usize,
        want: Option<Rect>,
        size: (u16, u16),
    ) -> Option<Rect> {
        let (columns, rows) = self.room(parent, layout);
        let taken = self.taken[layout]
            .get(&parent)
            .map_or(&[][..], Vec::as_slice);
        if let Some(rect) = want
            && grid::check(&[rect], columns, rows).is_ok()
            && !taken.iter().any(|done| done.overlaps(rect))
        {
            return Some(rect);
        }
        let w = size.0.min(columns);
        let h = rows.map_or(size.1, |rows| size.1.min(rows));
        let free = if self.started.elapsed() < MAX_FITTING {
            grid::first_free(taken, columns, w, h, rows)
        } else {
            None
        };
        match (free, rows) {
            (Some(rect), _) => Some(rect),
            (None, None) => Some(below(taken, w, h)),
            (None, Some(_)) => None,
        }
    }

    fn fit(
        &mut self,
        parent: Parent,
        wants: &[Option<Rect>],
        size: (u16, u16),
    ) -> (Parent, Vec<Rect>) {
        let all = |parent: Parent, me: &Self| -> Option<Vec<Rect>> {
            (0..me.columns.len())
                .map(|layout| me.one(parent, layout, wants.get(layout).copied().flatten(), size))
                .collect()
        };
        let (parent, places) = match all(parent, self) {
            Some(places) => (parent, places),
            None => {
                let tab = self.tab_of(parent);
                let places = (0..self.columns.len())
                    .map(|layout| {
                        self.one(tab, layout, None, size)
                            .unwrap_or_else(|| Rect::new(0, 0, 1, 1))
                    })
                    .collect();
                (tab, places)
            }
        };
        for (layout, rect) in places.iter().enumerate() {
            self.taken[layout].entry(parent).or_default().push(*rect);
        }
        (parent, places)
    }
}

/// A place below everything else.
fn below(taken: &[Rect], w: u16, h: u16) -> Rect {
    let lowest = taken.iter().map(|place| place.bottom()).max().unwrap_or(0);
    let y = u16::try_from(lowest).unwrap_or(grid::MAX_ROW);
    Rect::new(0, y.min(grid::MAX_ROW - h), w, h)
}

fn cut(text: &str, max: usize) -> String {
    text.trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(max)
        .collect()
}

/// What `board` becomes. `available`: the integrations that are on here.
pub fn plan(
    homarr: &Homarr,
    board: &Board,
    available: &[String],
    zone: &jiff::tz::TimeZone,
) -> BoardPlan {
    let planner = Planner {
        homarr,
        available,
        zone,
    };
    let layouts = layouts(board);
    let mut left_out = Vec::new();
    // Each thing made, with the Homarr item it comes from and its turn there.
    let mut made: Vec<(usize, u16, u16, What)> = Vec::new();
    for (at, item) in board.items.iter().enumerate() {
        match planner.becomes(item) {
            Err(why) => left_out.push((item.kind.clone(), why)),
            Ok(all) => {
                let count = u16::try_from(all.len()).unwrap_or(1);
                if made.len() + all.len() > MAX_ITEMS {
                    left_out.push((item.kind.clone(), Why::TooMany));
                    continue;
                }
                for (turn, what) in (0..count).zip(all) {
                    made.push((at, turn, count, what));
                }
            }
        }
    }
    let started = Instant::now();
    let base_from = layouts
        .iter()
        .find(|(layout, _)| layout.role == Role::Base)
        .and_then(|(_, from)| *from);
    let (tabs, becomes, sections) = sections_of(board, base_from);
    let mut fitter = Fitter {
        columns: layouts.iter().map(|(layout, _)| layout.columns).collect(),
        taken: vec![HashMap::new(); layouts.len()],
        boxes: Vec::new(),
        parents: Vec::new(),
        started,
    };
    // How far down each section starts on the first tab, once for each of
    // Homarr's layouts in use (not for every place: a crafted file has many).
    let tops_of: HashMap<usize, Vec<i64>> = layouts
        .iter()
        .filter_map(|(_, from)| *from)
        .map(|from| (from, section_tops(board, from, &becomes)))
        .collect();
    // Where Homarr had something in one of its layouts, on the new board:
    // its parent there, and its cells in that parent.
    let wanted =
        |from: usize, columns: u16, section: usize, place: &Place| -> Option<(Parent, Rect)> {
            let homarrs = board.layouts.get(from)?;
            let lane = |x: i64| -> Option<u16> { u16::try_from(homarrs.left + x).ok() };
            let size = (cells(place.w), cells(place.h));
            match becomes.get(section)? {
                Becomes::Tab(tab) if *tab > 0 => Some((
                    Parent::Tab(*tab),
                    Rect::new(lane(place.x)?, u16::try_from(place.y).ok()?, size.0, size.1),
                )),
                Becomes::Container(at) => Some((
                    Parent::Container(*at),
                    Rect::new(
                        u16::try_from(place.x).ok()?,
                        u16::try_from(place.y).ok()?,
                        size.0,
                        size.1,
                    ),
                )),
                _ => {
                    let tops = tops_of.get(&from)?;
                    on_grid(board, homarrs, columns, tops, place).map(|rect| (Parent::Tab(0), rect))
                }
            }
        };
    // Card decks that need a row more here than they had, for the names of
    // their cards: (parent, layout, bottom as Homarr had it).
    let taller = taller_decks(board, &sections, &layouts, &wanted);
    let lower = |layout: usize, parent: Parent, rect: Rect| {
        let by = taller
            .iter()
            .filter(|deck| deck.0 == parent && deck.1 == layout && deck.2 <= rect.y)
            .count();
        Rect::new(
            rect.x,
            rect.y.saturating_add(u16::try_from(by).unwrap_or(0)),
            rect.w,
            rect.h,
        )
    };
    // Containers first, parents before children. A deck is followed by its
    // cards, so `made_as` says where each of Homarr's containers ended up.
    let mut containers: Vec<PlanContainer> = Vec::new();
    let mut made_as: Vec<usize> = Vec::new();
    let mut cards_of: HashMap<usize, Vec<usize>> = HashMap::new();
    // Something inside a deck goes on a card: the one that lists it, else
    // the first, as in Homarr.
    let into = |parent: Parent,
                item: Option<usize>,
                made_as: &[usize],
                cards_of: &HashMap<usize, Vec<usize>>| {
        let Parent::Container(of) = parent else {
            return parent;
        };
        let at = made_as.get(of).copied().unwrap_or(0);
        let Some(cards) = cards_of.get(&at) else {
            return Parent::Container(at);
        };
        let listed = sections
            .get(of)
            .and_then(|(section, _)| board.sections[*section].deck.as_ref())
            .zip(item)
            .and_then(|(deck, item)| deck.cards.iter().position(|c| c.items.contains(&item)));
        Parent::Container(cards[listed.unwrap_or(0).min(cards.len() - 1)])
    };
    for (nth, (at, raw)) in sections.iter().enumerate() {
        let section = &board.sections[*at];
        let parent = into(*raw, None, &made_as, &cards_of);
        // A deck's cards are one level further in.
        let deck = section.deck.as_ref().filter(|deck| {
            level_of(&containers, parent) + 2 <= crate::boards::save::MAX_DEPTH
                && containers.len() + deck.cards.len() + (sections.len() - nth)
                    <= crate::boards::save::MAX_CONTAINERS
        });
        let first = section.places.first();
        let mut size = first.map_or((4, 2), |place| (cells(place.w), cells(place.h)));
        let wants: Vec<Option<Rect>> = layouts
            .iter()
            .enumerate()
            .map(|(index, (layout, from))| {
                let from = (*from)?;
                let place = section.places.iter().find(|place| place.layout == from)?;
                let as_item = Place {
                    layout: from,
                    section: place.parent,
                    x: place.x,
                    y: place.y,
                    w: place.w,
                    h: place.h,
                };
                wanted(from, layout.columns, place.parent, &as_item)
                    .filter(|(there, _)| there == raw)
                    .map(|(_, rect)| {
                        let mut down = lower(index, *raw, rect);
                        if deck.is_some() && taller.iter().any(|t| t.3 == *at && t.1 == index) {
                            down.h = down.h.saturating_add(1);
                        }
                        down
                    })
            })
            .collect();
        if deck.is_some() && taller.iter().any(|t| t.3 == *at) {
            size.1 = size.1.saturating_add(1);
        }
        let (parent, places) = fitter.fit(parent, &wants, size);
        fitter.boxes.push(places.clone());
        fitter.parents.push(parent);
        let me = containers.len();
        made_as.push(me);
        containers.push(PlanContainer {
            name: cut(&section.name, crate::dashboards::MAX_NAME_CHARS),
            collapsible: section.collapsible && deck.is_none(),
            parent,
            places: places.clone(),
            deck: deck.map(|deck| (deck.rotate, deck.seconds)),
        });
        for card in deck.iter().flat_map(|deck| &deck.cards) {
            // A card fills its deck, under the row of names.
            let inside: Vec<Rect> = places
                .iter()
                .map(|deck| Rect::new(0, 0, deck.w, deck.h.saturating_sub(1).max(1)))
                .collect();
            cards_of.entry(me).or_default().push(containers.len());
            fitter.boxes.push(inside.clone());
            fitter.parents.push(Parent::Container(me));
            containers.push(PlanContainer {
                name: cut(&card.name, crate::dashboards::MAX_NAME_CHARS),
                collapsible: false,
                parent: Parent::Container(me),
                places: inside,
                deck: None,
            });
        }
    }
    let mut planned = Vec::new();
    for (item, turn, count, what) in made {
        let homarrs = &board.items[item];
        let size = homarrs
            .places
            .first()
            .map_or((1, 1), |place| (cells(place.w), cells(place.h)));
        // Its parent is where it is in Base (else its first place).
        let home = homarrs
            .places
            .iter()
            .find(|place| Some(place.layout) == base_from)
            .or_else(|| homarrs.places.first());
        let parent = home
            .zip(
                layouts
                    .iter()
                    .find(|(_, from)| home.is_some_and(|h| Some(h.layout) == *from)),
            )
            .and_then(|(place, (layout, _))| {
                wanted(place.layout, layout.columns, place.section, place)
            })
            .map_or(Parent::Tab(0), |(parent, _)| {
                into(parent, Some(item), &made_as, &cards_of)
            });
        let wants: Vec<Option<Rect>> = layouts
            .iter()
            .enumerate()
            .map(|(index, (layout, from))| {
                let from = (*from)?;
                let place = homarrs.places.iter().find(|place| place.layout == from)?;
                wanted(from, layout.columns, place.section, place)
                    .filter(|(there, _)| into(*there, Some(item), &made_as, &cards_of) == parent)
                    .map(|(there, rect)| (there, lower(index, there, rect)))
                    .and_then(|(_, rect)| shared(rect, count))
                    .and_then(|all| all.get(usize::from(turn)).copied())
            })
            .collect();
        let (parent, places) = fitter.fit(parent, &wants, size);
        planned.push(Planned {
            what,
            parent,
            places,
        });
    }
    let (look, colours_left_out) = look_of(board);
    BoardPlan {
        name: cut(&board.name, crate::dashboards::MAX_NAME_CHARS),
        look,
        layouts: layouts.into_iter().map(|(layout, _)| layout).collect(),
        tabs,
        containers,
        items: planned,
        left_out,
        picture: board.picture.clone(),
        background_left_out: board.background && board.picture.is_none(),
        css_left_out: board.css,
        colours_left_out,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]
    use super::super::homarr_db::{App, Integration, Section};
    use super::*;

    fn map(value: Value) -> Map<String, Value> {
        match value {
            Value::Object(map) => map,
            _ => Map::new(),
        }
    }

    fn item(kind: &str, options: Value, places: &[(usize, usize, i64, i64, i64, i64)]) -> Item {
        Item {
            kind: kind.to_string(),
            options: map(options),
            apps: Vec::new(),
            integrations: Vec::new(),
            places: places
                .iter()
                .map(|&(layout, section, x, y, w, h)| Place {
                    layout,
                    section,
                    x,
                    y,
                    w,
                    h,
                })
                .collect(),
        }
    }

    fn section(part: Part) -> Section {
        Section {
            kind: "empty".to_string(),
            part,
            name: String::new(),
            collapsible: false,
            places: Vec::new(),
            deck: None,
        }
    }

    /// Both rails, a 24-column Base and Mobile, as a real board has.
    fn board(items: Vec<Item>) -> Board {
        Board {
            name: "home".to_string(),
            page_title: "Home".to_string(),
            meta_title: String::new(),
            primary: "#7950f2".to_string(),
            secondary: "nonsense".to_string(),
            opacity: 60,
            container_opacity: None,
            radius: "md".to_string(),
            status_off: false,
            css: true,
            background: true,
            picture: None,
            background_attachment: "scroll".to_string(),
            background_repeat: "odd".to_string(),
            background_size: "contain".to_string(),
            layouts: vec![
                Layout {
                    name: "Mobile".to_string(),
                    role: Role::Mobile,
                    columns: 3,
                    breakpoint: 0,
                    left: 0,
                    right: 0,
                },
                Layout {
                    name: "Desktop".to_string(),
                    role: Role::Base,
                    columns: 24,
                    breakpoint: 770,
                    left: 1,
                    right: 1,
                },
            ],
            sections: vec![
                section(Part::LeftRail),
                section(Part::Main),
                section(Part::RightRail),
            ],
            items,
        }
    }

    fn homarr() -> Homarr {
        let app = |name: &str, address: &str| App {
            name: name.to_string(),
            address: address.to_string(),
            ..App::default()
        };
        let integration = |name: &str, kind: &str, address: &str| Integration {
            id: name.to_string(),
            name: name.to_string(),
            kind: kind.to_string(),
            address: address.to_string(),
        };
        Homarr {
            apps: vec![
                app("Jellyfin", "https://jf.example"),
                app("Key", "https://x.example/?apikey=1"),
            ],
            integrations: vec![
                integration("Shows", "sonarr", "http://192.168.113.1:8989"),
                integration("Torrents", "qBittorrent", "http://192.168.113.1:8080"),
                integration("News", "nzbGet", "http://192.168.113.1:6789"),
                integration("House", "homeAssistant", "http://192.168.113.1:8123"),
                integration("Plugin", "transmission", "http://192.168.113.1:9091"),
            ],
            ..Homarr::default()
        }
    }

    fn planned(items: Vec<Item>) -> BoardPlan {
        let available: Vec<String> = ["sonarr", "qbittorrent", "nzbget", "transmission"]
            .map(str::to_string)
            .to_vec();
        plan(
            &homarr(),
            &board(items),
            &available,
            &jiff::tz::TimeZone::UTC,
        )
    }

    fn app(at: usize, places: &[(usize, usize, i64, i64, i64, i64)]) -> Item {
        Item {
            apps: vec![at],
            ..item(
                "app",
                json!({"openIn": "currentTab", "layout": null}),
                places,
            )
        }
    }

    #[test]
    fn rails_become_the_outer_columns_and_nothing_moves() {
        let plan = planned(vec![
            app(0, &[(1, 0, 0, 2, 1, 1), (0, 1, 0, 0, 1, 1)]),
            app(0, &[(1, 2, 0, 1, 1, 1), (0, 1, 1, 0, 1, 1)]),
            item(
                "clock",
                json!({}),
                &[(1, 1, 4, 0, 3, 2), (0, 1, 0, 1, 2, 1)],
            ),
        ]);
        let base: Vec<Rect> = plan.items.iter().map(|item| item.places[1]).collect();
        assert_eq!(
            base,
            [
                Rect::new(0, 2, 1, 1),
                Rect::new(23, 1, 1, 1),
                Rect::new(5, 0, 3, 2)
            ]
        );
        assert_eq!(plan.layouts[1].columns, 24);
        assert_eq!(plan.layouts[1].breakpoint, 770);
        for at in 0..2 {
            let all: Vec<Rect> = plan.items.iter().map(|item| item.places[at]).collect();
            assert_eq!(grid::check(&all, plan.layouts[at].columns, None), Ok(()));
        }
        assert_eq!(plan.look.primary_color, "#7950f2");
        assert_eq!(plan.look.secondary_color, "");
        assert!(plan.colours_left_out && plan.css_left_out && plan.background_left_out);
        assert!(matches!(&plan.items[0].what, What::App { app: 0, options }
            if options.get("openIn") == Some(&json!("currentTab")) && !options.contains_key("layout")));
    }

    #[test]
    fn colours_are_tidied_and_long_feeds_left_out() {
        let mut upper = board(vec![item(
            "rssFeed",
            json!({"feedUrls": [format!("https://feed.example/{}", "x".repeat(400)), " https://feed.example/rss "]}),
            &[],
        )]);
        upper.primary = " #FA5252".to_string();
        upper.secondary = "#FD7E14".to_string();
        let plan = plan(
            &homarr(),
            &upper,
            &["rss".to_string()],
            &jiff::tz::TimeZone::UTC,
        );
        // Too light for words on it, so it goes; the other is tidied.
        assert!(["", "#fa5252"].contains(&plan.look.primary_color.as_str()));
        assert_eq!(plan.look.secondary_color, "#fd7e14");
        assert!(matches!(&plan.items[0].what, What::Item { connections, .. }
            if connections.len() == 1 && connections[0].address.len() < 60));
    }

    /// A container section, in `parent` at x, y, w, h in both layouts
    /// (no wider than a phone's 3 columns there).
    fn boxed(parent: usize, place: (i64, i64, i64, i64)) -> Section {
        let (x, y, w, h) = place;
        Section {
            kind: "container".to_string(),
            part: Part::Container,
            name: "Box".to_string(),
            collapsible: false,
            deck: None,
            places: (0..2)
                .map(|layout| super::super::homarr_db::SectionPlace {
                    layout,
                    parent,
                    x,
                    y,
                    w: if layout == 0 { w.min(3) } else { w },
                    h,
                })
                .collect(),
        }
    }

    /// #583: a deck comes as a deck, with a row more for the card names
    /// when it used its last one.
    #[test]
    fn a_card_deck_comes_as_a_deck() {
        let at = |section, x, y| {
            item(
                "clock",
                json!({}),
                &[(0, section, x, y, 1, 1), (1, section, x, y, 1, 1)],
            )
        };
        let mut decked = board(vec![at(3, 0, 0), at(3, 0, 5), at(1, 0, 6)]);
        let mut deck = boxed(1, (0, 0, 6, 6));
        deck.deck = Some(super::super::homarr_db::Deck {
            rotate: true,
            seconds: 20,
            cards: ["One", "Two"]
                .iter()
                .zip([Vec::new(), vec![1]])
                .map(|(name, items)| {
                    let mut card = super::super::homarr_db::DeckCard::default();
                    card.name = (*name).to_string();
                    card.items = items;
                    card
                })
                .collect(),
        });
        decked.sections.push(deck);
        let plan = planned_board(&decked);
        let names: Vec<&str> = plan.containers.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["Box", "One", "Two"]);
        assert_eq!(plan.containers[0].deck, Some((true, 20)));
        assert_eq!(plan.items[0].parent, Parent::Container(1), "listed nowhere");
        assert_eq!(plan.items[1].parent, Parent::Container(2));
        assert_eq!(plan.items[1].places[1].y, 5);
        let deck = plan.containers[0].places[1];
        assert_eq!(deck.h, 7);
        assert_eq!(plan.containers[2].places[1], Rect::new(0, 0, deck.w, 6));
        assert_eq!(plan.items[2].places[1].y, deck.y + deck.h, "moved down");
        all_fit(&plan);
    }

    fn planned_board(board: &Board) -> BoardPlan {
        plan(&homarr(), board, &[], &jiff::tz::TimeZone::UTC)
    }

    /// Nothing overlaps or spills in any tab or container, in any layout,
    /// and every container's parent comes before it.
    fn all_fit(plan: &BoardPlan) {
        for (layout, shape) in plan.layouts.iter().enumerate() {
            let mut parents: Vec<Parent> = (0..plan.tabs.len()).map(Parent::Tab).collect();
            parents.extend((0..plan.containers.len()).map(Parent::Container));
            for parent in parents {
                // A deck's cards lie on one another: one shows at a time.
                if let Parent::Container(at) = parent
                    && plan.containers[at].deck.is_some()
                {
                    continue;
                }
                let (columns, rows) = match parent {
                    Parent::Tab(_) => (shape.columns, None),
                    Parent::Container(at) => {
                        let rect = plan.containers[at].places[layout];
                        (rect.w, Some(rect.h))
                    }
                };
                let mut inside: Vec<Rect> = plan
                    .items
                    .iter()
                    .filter(|item| item.parent == parent)
                    .map(|item| item.places[layout])
                    .collect();
                inside.extend(
                    plan.containers
                        .iter()
                        .filter(|c| c.parent == parent)
                        .map(|c| c.places[layout]),
                );
                assert_eq!(
                    grid::check(&inside, columns, rows),
                    Ok(()),
                    "{parent:?} in {layout}"
                );
            }
        }
        for (at, container) in plan.containers.iter().enumerate() {
            if let Parent::Container(of) = container.parent {
                assert!(of < at, "a parent comes first");
            }
        }
    }

    /// #261: tabs and containers, the edge cases a crafted or odd file has.
    #[test]
    fn tabs_and_containers_come_over_within_bounds() {
        // Seven tabs: five come; what is on the others goes on the first.
        let mut many = board(vec![
            item("clock", json!({}), &[(1, 3, 0, 0, 2, 2)]),
            item("clock", json!({}), &[(1, 9, 0, 0, 2, 2)]),
        ]);
        for at in 0..7 {
            many.sections.push(Section {
                name: format!("Tab {at}"),
                ..section(Part::Tab)
            });
        }
        let plan = planned_board(&many);
        assert_eq!(plan.tabs.len(), crate::boards::MAX_TABS);
        assert_eq!(plan.items[0].parent, Parent::Tab(1));
        assert_eq!(plan.items[1].parent, Parent::Tab(0), "the seventh tab's");
        all_fit(&plan);

        // Two containers in each other: neither comes, and what is in them
        // goes on the first tab.
        let mut cycle = board(vec![item("clock", json!({}), &[(1, 3, 0, 0, 1, 1)])]);
        cycle.sections.push(boxed(4, (0, 0, 4, 4)));
        cycle.sections.push(boxed(3, (0, 0, 4, 4)));
        let plan = planned_board(&cycle);
        assert!(plan.containers.is_empty());
        assert_eq!(plan.items[0].parent, Parent::Tab(0));
        all_fit(&plan);

        // Six deep, listed deepest first: four come, the rest are flattened.
        let mut deep = board(vec![item("clock", json!({}), &[(1, 3, 0, 0, 1, 1)])]);
        for at in 3..9 {
            let parent = if at == 8 { 1 } else { at + 1 };
            deep.sections.push(boxed(parent, (0, 0, 6, 6)));
        }
        let plan = planned_board(&deep);
        assert_eq!(plan.containers.len(), crate::boards::save::MAX_DEPTH);
        assert_eq!(plan.items[0].parent, Parent::Tab(0));
        all_fit(&plan);

        // A full container: the item that doesn't fit goes to its tab, in
        // every layout.
        let mut full = board(vec![
            item(
                "clock",
                json!({}),
                &[(0, 3, 0, 0, 1, 1), (1, 3, 0, 0, 1, 1)],
            ),
            item(
                "clock",
                json!({}),
                &[(0, 3, 0, 0, 1, 1), (1, 3, 0, 0, 1, 1)],
            ),
        ]);
        full.sections.push(boxed(1, (0, 0, 1, 1)));
        let plan = planned_board(&full);
        assert_eq!(plan.containers.len(), 1);
        assert_eq!(plan.items[0].parent, Parent::Container(0));
        assert_eq!(plan.items[1].parent, Parent::Tab(0));
        all_fit(&plan);
    }

    #[test]
    fn a_crafted_board_is_bounded() {
        let many: Vec<Item> = (0..600).map(|_| item("clock", json!({}), &[])).collect();
        let started = Instant::now();
        let plan = planned(many);
        assert_eq!(plan.items.len(), MAX_ITEMS);
        assert_eq!(plan.left_out.len(), 600 - MAX_ITEMS);
        assert_eq!(plan.left_out[0].1, Why::TooMany);
        // All as big and as far down as a file can say, so free places are
        // costly to find.
        let big: Vec<Item> = (0..500)
            .map(|at| {
                item(
                    "clock",
                    json!({}),
                    &[(1, 1, at % 3, at * 13 % 9_000, 20, 24)],
                )
            })
            .collect();
        let plan = planned(big);
        for at in 0..2 {
            let all: Vec<Rect> = plan.items.iter().map(|item| item.places[at]).collect();
            assert_eq!(grid::check(&all, plan.layouts[at].columns, None), Ok(()));
        }
        assert!(started.elapsed() < Duration::from_secs(30));
    }

    #[test]
    fn places_that_clash_or_dont_fit_get_the_first_free_one() {
        let plan = planned(vec![
            item("clock", json!({}), &[(1, 1, 0, 0, 4, 2)]),
            item("clock", json!({}), &[(1, 1, 1, 1, 4, 2)]),
            item("clock", json!({}), &[(1, 1, 20, 0, 9, 1)]),
            item("clock", json!({}), &[]),
            item(
                "clock",
                json!({}),
                &[(1, 1, 0, 9_000, 40, 40), (0, 1, 0, 0, 9, 1)],
            ),
        ]);
        assert_eq!(plan.items.len(), 5);
        for at in 0..2 {
            let all: Vec<Rect> = plan.items.iter().map(|item| item.places[at]).collect();
            assert_eq!(
                grid::check(&all, plan.layouts[at].columns, None),
                Ok(()),
                "{all:?}"
            );
        }
        assert_eq!(plan.items[0].places[1], Rect::new(1, 0, 4, 2));
    }

    #[test]
    fn news_is_one_app_news_item_holding_the_apps_it_reads() {
        let mut health = item(
            "healthMonitoring",
            json!({}),
            &[(1, 1, 0, 0, 7, 5), (0, 1, 0, 0, 3, 1)],
        );
        health.integrations = vec![1, 2, 3];
        let plan = planned(vec![health]);
        // Home Assistant isn't one Bottleship reads for this item, so two of
        // the three apps are held by one App news item in the place given.
        assert_eq!(plan.items.len(), 1);
        assert_eq!(plan.items[0].places[1], Rect::new(1, 0, 7, 5));
        assert!(
            matches!(&plan.items[0].what, What::Item { kind: "appnews", connections, .. }
            if connections.len() == 2 && connections[0].kind == "qbittorrent")
        );
    }

    #[test]
    fn downloads_and_missing_media_are_one_item_with_their_apps() {
        let mut downloads = item(
            "downloads",
            json!({"limitPerIntegration": 30, "columns": ["name"],
                "showCompletedTorrent": false, "showCompletedUsenet": false}),
            &[(1, 1, 0, 0, 7, 5)],
        );
        downloads.integrations = vec![1, 2, 3];
        let mut missing = item(
            "mediaMissing",
            json!({"pageSize": "20", "showQueued": false}),
            &[],
        );
        missing.integrations = vec![0];
        let plan = planned(vec![downloads, missing]);
        assert!(
            matches!(&plan.items[0].what, What::Item { kind: "downloads", connections, options, .. }
            if connections.len() == 2 && options["limitPerIntegration"] == json!(30)
                && options["showCompleted"] == json!(false))
        );
        assert_eq!(plan.items[0].places[1], Rect::new(1, 0, 7, 5));
        assert!(
            matches!(&plan.items[1].what, What::Item { kind: "mediamissing", connections, options, .. }
            if connections.len() == 1 && options["pageSize"] == json!("20") && options["showQueued"] == json!(false))
        );
    }

    /// Transmission comes from a plugin: no item shows it, its own news does.
    #[test]
    fn an_app_its_item_cant_show_keeps_its_own_news() {
        let downloads = |apps: &[usize]| {
            let mut one = item("downloads", json!({}), &[(1, 1, 0, 0, 7, 5)]);
            one.integrations = apps.to_vec();
            planned(vec![one]).items
        };
        let mixed = downloads(&[1, 4]);
        assert_eq!(mixed.len(), 2);
        assert!(
            matches!(&mixed[0].what, What::Item { kind: "downloads", connections, .. } if connections.len() == 1)
        );
        let alone = downloads(&[4]);
        assert_eq!(alone.len(), 1);
        assert!(matches!(&mixed[0].what, What::Item { options, .. }
            if options["showCompleted"] == json!(true) && options["limitPerIntegration"] == json!(50)));
        for made in [&mixed[1], &alone[0]] {
            assert!(
                matches!(&made.what, What::Widget { connection, .. } if connection.kind == "transmission")
            );
        }
    }

    #[test]
    fn stock_game_server_and_release_items_become_news_that_keeps_their_key() {
        let plan = planned(vec![
            item("stockPrice", json!({"stock": "msft"}), &[]),
            item(
                "minecraftServerStatus",
                json!({"domain": "Play.Example.org", "title": "Home server"}),
                &[],
            ),
            item(
                "minecraftServerStatus",
                json!({"domain": "bedrock.example.org", "isBedrockServer": true}),
                &[],
            ),
            item(
                "releases",
                json!({"repositories": [
                    {"provider": "github", "identifier": "homarr-labs/homarr", "name": "Homarr"},
                    {"provider": "dockerHub", "identifier": "library/nginx"},
                    {"provider": "github", "identifier": "../evil"}
                ]}),
                &[],
            ),
        ]);
        assert_eq!(
            plan.left_out,
            [("minecraftServerStatus".to_string(), Why::NoSuchItem)]
        );
        assert_eq!(plan.items.len(), 3);
        let keys: Vec<(&str, Option<&str>, &str)> = plan
            .items
            .iter()
            .map(|made| match &made.what {
                What::Item {
                    kind: "appnews",
                    connections,
                    ..
                } if connections.len() == 1 => (
                    connections[0].kind,
                    connections[0].place.as_deref(),
                    connections[0].name.as_str(),
                ),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            keys,
            [
                ("stock", Some("MSFT"), "Stock MSFT"),
                ("minecraft", Some("play.example.org"), "Home server"),
                ("releases", Some("homarr-labs/homarr"), "Homarr"),
            ]
        );
        let stop = planned(vec![item(
            "timetable",
            json!({"station": "8503000", "baseUrl": "https://search.ch"}),
            &[],
        )]);
        assert!(matches!(&stop.items[0].what, What::Item { connections, .. }
            if connections[0].kind == "timetable"
                && connections[0].place.as_deref() == Some("8503000")));
        assert_eq!(service_for("wazuh"), Some("wazuh"));
    }

    #[test]
    fn what_cant_come_is_named() {
        let mut calendar = item("calendar", json!({}), &[]);
        calendar.integrations = vec![0, 3];
        let mut empty = item("calendar", json!({}), &[]);
        empty.integrations = vec![3];
        let plan = planned(vec![
            item("aWidgetFromAFutureHomarr", json!({}), &[]),
            app(1, &[]),
            app(9, &[]),
            item("app", json!({}), &[]),
            calendar,
            empty,
            item("iframe", json!({"embedUrl": "javascript:1"}), &[]),
            item("notebook", json!({"content": "<p></p>"}), &[]),
            item("video", json!({"feedUrl": "javascript:1"}), &[]),
        ]);
        assert_eq!(
            plan.left_out,
            [
                ("aWidgetFromAFutureHomarr".to_string(), Why::NoSuchItem),
                ("app".to_string(), Why::Address),
                ("app".to_string(), Why::NothingToShow),
                ("app".to_string(), Why::NothingToShow),
                ("calendar".to_string(), Why::NothingToShow),
                ("iframe".to_string(), Why::Address),
                ("notebook".to_string(), Why::Empty),
                ("video".to_string(), Why::Address),
            ]
        );
        assert!(
            matches!(&plan.items[0].what, What::Item { kind: "calendar", connections, .. }
            if connections.len() == 1 && connections[0].kind == "sonarr")
        );
    }

    #[test]
    fn notes_weather_and_countdowns_come_across() {
        // An address is read once, not twice.
        assert_eq!(
            html_words("<a href=\"https://example.org/?a=1&amp;amp;b=2\">x</a>"),
            "[x](https://example.org/?a=1&amp;b=2)"
        );
        let plan = planned(vec![
            item(
                "notebook",
                json!({"content": "<h1>Top</h1><p>One<br>two &amp; <strong>three</strong></p><p><em>four</em> <s>five</s> <a target=\"_blank\" href=\"https://example.org/Six?a=1&amp;b=2\">six</a> <a href=\"javascript:1\">seven</a></p><ol><li><p>First</p></li><li><p>Second</p></li></ol><ul data-type=\"taskList\"><li data-checked=\"true\"><p>Milk</p></li><li data-checked=\"false\"><p>Eggs</p></li></ul><script>x</script>"}),
                &[],
            ),
            item(
                "weather",
                json!({"location": {"name": "Berlin", "latitude": 52.5201, "longitude": 13.4049}, "isFormatFahrenheit": true}),
                &[],
            ),
            item(
                "countdown",
                json!({"events": [{"id": "a", "label": "Party|x", "targetUtc": "2027-01-31T18:00:00.000Z", "timeZone": "Europe/Berlin", "recurrence": "yearly"}, {"label": "", "target": "soon"}]}),
                &[],
            ),
        ]);
        let options = |at: usize| match &plan.items[at].what {
            What::Item { options, .. } => Some(options.clone()),
            _ => None,
        };
        let note = options(0).and_then(|o| o["content"].as_str().map(str::to_string));
        let note = note.unwrap_or_default();
        assert!(
            note.starts_with(
                "# Top\n\nOne\ntwo & **three**\n\n*four* ~~five~~ [six](https://example.org/Six?a=1&b=2) seven\n\n1. First"
            ),
            "{note}"
        );
        assert!(
            note.contains("2. Second") && note.contains("- [x] Milk"),
            "{note}"
        );
        assert!(note.contains("- [ ] Eggs") && !note.contains('<'), "{note}");
        assert!(matches!(&plan.items[1].what, What::Item { connections, .. }
            if connections[0].place.as_deref() == Some("52.5,13.4,F")));
        assert_eq!(
            options(2).map(|o| o["events"].clone()),
            Some(json!(["Party/x | 2027-01-31 18:00 | yearly"]))
        );
    }
    #[test]
    fn air_quality_comes_across_with_its_place_and_choices() {
        let plan = planned(vec![
            item(
                "airQuality",
                json!({"location": {"name": "Paris", "latitude": 48.8566, "longitude": 2.3522},
                       "aqiStandard": "us", "showUv": true, "showPollutants": false, "showPollen": true}),
                &[],
            ),
            item("airQuality", json!({"location": {"name": "Nowhere"}}), &[]),
        ]);
        assert_eq!(plan.items.len(), 1, "one without a place is left out");
        assert!(
            matches!(&plan.items[0].what, What::Item { kind, options, connections, .. }
            if *kind == "airquality"
                && options["aqiStandard"] == "us"
                && options["showPollutants"] == false
                && connections.len() == 1
                && connections[0].kind == "airquality"
                && connections[0].address == "https://air-quality-api.open-meteo.com"
                && connections[0].place.as_deref() == Some("48.9,2.4"))
        );
    }

    /// Every one of Homarr 2.16's 68 widget kinds, with no options and no
    /// connections: each comes across or is named in the left-out list (one
    /// with no match yet is "no such item"), and none is lost unseen.
    #[test]
    fn every_homarr_kind_comes_across_or_says_why() {
        let kinds: [&str; 68] = [
            "airQuality",
            "anchorNote",
            "app",
            "archiveTeamWarrior",
            "assistant",
            "audioStats",
            "bazarr",
            "beszelAlerts",
            "beszelSystemGrid",
            "beszelSystemStats",
            "beszelSystemTable",
            "bookmarks",
            "calendar",
            "clock",
            "coolify",
            "countdown",
            "customApi",
            "dnsHoleControls",
            "dnsHoleSummary",
            "dockerContainers",
            "downloads",
            "firewall",
            "healthMonitoring",
            "iframe",
            "immich-albumCarousel",
            "immich-serverStats",
            "indexerManager",
            "llamacpp",
            "mediaMissing",
            "mediaReleases",
            "mediaRequests-requestList",
            "mediaRequests-requestStats",
            "mediaServer",
            "mediaTranscoding",
            "metricGraph",
            "minecraftServerStatus",
            "networkControllerStatus",
            "networkControllerSummary",
            "notebook",
            "notifications",
            "paperlessNgx",
            "patchmon",
            "releases",
            "rssFeed",
            "smartHome-controls",
            "smartHome-entityState",
            "smartHome-executeAutomation",
            "speedtestTracker",
            "stats",
            "stockPrice",
            "systemDisks",
            "systemResources",
            "thingport-activityHeatmap",
            "thingport-featuredModel",
            "thingport-libraryStats",
            "thingport-models",
            "timer",
            "timetable",
            "tracearr",
            "traefik",
            "umami",
            "ups",
            "uptimeKuma",
            "video",
            "vpn",
            "wazuh",
            "weather",
            "wud",
        ];
        let plan = planned(
            kinds
                .iter()
                .map(|kind| item(kind, json!({}), &[]))
                .collect(),
        );
        // Only kinds Bottleship has no widget for are "no such item", and
        // a kind that has a widget is never among them.
        for (kind, why) in &plan.left_out {
            if *why == Why::NoSuchItem {
                assert!(
                    !matches!(kind.as_str(), "clock" | "weather" | "app" | "notebook"),
                    "{kind}"
                );
            }
        }
        let shown = plan.items.len() + plan.left_out.len();
        assert!(shown >= kinds.len(), "{shown} of {}", kinds.len());
    }

    #[test]
    fn a_weather_item_with_no_stored_place_uses_homarrs_default_paris() {
        let plan = planned(vec![item("weather", json!({}), &[])]);
        assert!(plan.left_out.is_empty(), "{:?}", plan.left_out);
        assert!(matches!(&plan.items[0].what,
            What::Item { kind: "weather", connections, .. }
            if connections.len() == 1 && connections[0].name == "Paris"));
    }

    #[test]
    fn homarrs_general_stats_items_become_each_apps_own_news() {
        for kind in ["stats", "metricGraph"] {
            let mut many = item(kind, json!({}), &[]);
            many.integrations = vec![0, 1];
            let plan = planned(vec![many]);
            assert!(plan.left_out.is_empty(), "{:?}", plan.left_out);
            // One App news item holds both apps.
            assert_eq!(plan.items.len(), 1, "{kind}");
            assert!(matches!(&plan.items[0].what,
                What::Item { kind: "appnews", connections, .. } if connections.len() == 2));
        }
    }

    #[test]
    fn the_newer_apps_and_their_items_are_recognised() {
        for (homarr, ours) in [
            ("peanut", "peanut"),
            // Homarr spells it so.
            ("peaNut", "peanut"),
            ("youtarr", "youtarr"),
            ("frigate", "frigate"),
            ("prometheus", "prometheus"),
            ("dockhand", "dockhand"),
            ("freshrss", "freshrss"),
            ("recasaos", "recasaos"),
            ("llamaCpp", "llamacpp"),
            ("opnsense", "opnsense"),
            ("pfsense", "pfsense"),
            ("tdarr", "tdarr"),
            ("patchmon", "patchmon"),
            ("thingport", "thingport"),
            ("umami", "umami"),
        ] {
            assert_eq!(service_for(homarr), Some(ours), "{homarr}");
            assert!(
                crate::integrations::built_in(ours).is_some_and(|app| !app.recognise_only()),
                "{ours}"
            );
        }
        for kind in [
            "ups",
            "firewall",
            "mediaTranscoding",
            "llamacpp",
            "patchmon",
            "umami",
            "thingport-models",
            "smartHome-entityState",
            "immich-albumCarousel",
        ] {
            assert!(shows_news(kind), "{kind}");
        }
        assert_eq!(connected_item("dnsHoleControls"), Some("dnshole"));
    }

    #[test]
    fn a_metric_graph_of_readings_it_can_keep_becomes_a_graph() {
        let entry = |metric: &str| json!({"source": "stats", "integrationId": "Torrents", "metric": metric});
        let options = json!({"entries": [entry("download"), entry("upload")],
            "timeRange": "6h", "layout": "combined"});
        let mut graph = item("metricGraph", options, &[]);
        graph.integrations = vec![0];
        let mut homarr = Homarr::default();
        homarr.integrations.push(Integration {
            id: "Torrents".to_string(),
            name: "Torrents".to_string(),
            kind: "qBittorrent".to_string(),
            address: "http://10.0.0.2:8080".to_string(),
        });
        let available = ["qbittorrent".to_string()];
        let planner = Planner {
            homarr: &homarr,
            available: &available,
            zone: &jiff::tz::TimeZone::UTC,
        };
        let Some(What::Item {
            kind: "graph",
            options,
            connections,
            ..
        }) = planner.graph(&graph)
        else {
            panic!("not a graph");
        };
        assert_eq!(connections.len(), 1);
        assert_eq!(
            options["readings"],
            json!(["app:0:download", "app:0:upload"])
        );
        assert_eq!(options["range"], json!("12 hours"));
        assert_eq!(options["layout"], json!("One graph together"));
    }

    #[test]
    fn a_tracearr_item_is_left_out_as_no_longer_supported() {
        let plan = planned(vec![item("tracearr", json!({}), &[(1, 3, 0, 0, 2, 2)])]);
        assert!(plan.items.is_empty(), "{:?}", plan.items);
        assert_eq!(plan.left_out, [("tracearr".to_string(), Why::Removed)]);
    }

    #[test]
    fn an_uptime_kuma_item_becomes_the_status_checks_item() {
        let plan = planned(vec![item(
            "uptimeKuma",
            json!({"sortBy": "name", "showUptime": false}),
            &[],
        )]);
        assert!(plan.left_out.is_empty(), "{:?}", plan.left_out);
        assert!(
            matches!(&plan.items[0].what, What::Item { kind: "checks", options, .. }
            if options.get("sortBy").and_then(Value::as_str) == Some("name")
                && options.get("showUptime").and_then(Value::as_bool) == Some(false))
        );
    }

    #[test]
    fn homarrs_machine_and_container_items_become_ours() {
        let plan = planned(vec![
            item("beszelSystemTable", json!({}), &[]),
            item("systemDisks", json!({}), &[]),
            item("dockerContainers", json!({"showOnlyRunning": true}), &[]),
        ]);
        assert!(plan.left_out.is_empty(), "{:?}", plan.left_out);
        let kinds: Vec<&str> = plan
            .items
            .iter()
            .filter_map(|item| match &item.what {
                What::Item { kind, .. } => Some(*kind),
                _ => None,
            })
            .collect();
        assert_eq!(kinds, ["machines", "machines", "containers"]);
        assert!(matches!(&plan.items[1].what, What::Item { options, .. }
            if options.get("face").and_then(Value::as_str) == Some("drives")));
    }

    #[test]
    fn homarrs_notifications_and_beszel_alerts_become_the_alerts_item() {
        let plan = planned(vec![
            item("notifications", json!({}), &[]),
            item("beszelAlerts", json!({}), &[]),
        ]);
        assert_eq!(plan.items.len(), 2, "{:?}", plan.items.len());
        assert!(
            plan.items
                .iter()
                .all(|i| matches!(&i.what, What::Item { kind, .. } if *kind == "alerts"))
        );
    }
}

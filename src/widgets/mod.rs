//! App widgets (roadmap step 13, f82): dashboard tiles with live news from
//! apps on the home network. What's playing on Jellyfin, Pi-hole's blocked
//! count, and what's coming up in Sonarr and Radarr.
//!
//! How it works:
//!
//! - An admin adds a widget tile, saying which app, where Bottleship reads it from
//!   (a home-network address, like `http://localhost:8096`) and the app's
//!   key. The key is sealed with Bottleship's key file and tied to the tile
//!   ([`crate::auth::WidgetSealer`]); it is never sent to a browser.
//! - Every [`EVERY`] seconds, from the server, Bottleship asks each app
//!   ([`apps`]) and keeps what it made of the answer: a few [`Line`]s.
//! - Visitors see only those lines, on tiles they may see (the same rules as
//!   every tile), drawn as text. The dashboard script refreshes them.
//!
//! Every widget shows the same shape, so the page and the script stay
//! simple: a short list of lines, each with a main text and a smaller one,
//! and maybe a moment (an air date) shown in the site's time zone.

pub mod apps;

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tokio::time::sleep;

use crate::dashboards::{Asked, Dashboards};
use crate::integrations::queries::{self, Trouble};
use crate::web::text::Text;
use serde_json::{Value, json};

/// How often each app is asked.
pub const EVERY: Duration = Duration::from_secs(30);
/// The most lines a widget keeps. A tile shows fewer, by its height.
pub const MAX_LINES: usize = 12;
/// The longest a line's text may be; apps' titles are cut to this.
pub const MAX_TEXT_CHARS: usize = 200;

/// Which app a widget reads: an integration's key (step 31: any integration
/// available, built in or from a plugin; `crate::integrations::registry`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Service(String);

impl Service {
    /// A key of the right shape. Whether such an integration is available is
    /// checked where the database is at hand
    /// ([`crate::integrations::registry::find`]).
    pub fn from_key(key: &str) -> Option<Self> {
        let ok = !key.is_empty()
            && key.len() <= 32
            && key
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
        ok.then(|| Self(key.to_string()))
    }

    pub fn key(&self) -> &str {
        &self.0
    }

    /// What the tile says when the app answered with nothing to show.
    pub fn empty(&self) -> Text {
        match self.0.as_str() {
            "jellyfin" | "plex" => Text::WidgetNothingPlaying,
            "pihole"
            | "adguardhome"
            | "bazarr"
            | "prowlarr"
            | "qbittorrent"
            | "transmission"
            | "seerr"
            | "openwrt"
            | "unifi"
            | "unifi-os"
            | "omada"
            | "kapowarr"
            | "listenarr"
            | "komga"
            | "stash"
            | "audiobookshelf"
            | "vaultwarden"
            | "nzbget"
            | "immich"
            | "nextcloud"
            | "nextcloud-info"
            | "peertube"
            | "invoiceninja"
            | "synapse"
            | "tuwunel"
            | "weather"
            | "airquality"
            | "grimoire"
            | "logchef"
            | "stalwart"
            | "stalwart-lock"
            | "warpgate"
            | "proxmox"
            | "homeassistant"
            | "forgejo"
            | "matomo"
            | "ollama"
            | "worldmonitor"
            | "glances"
            | "netdata"
            | "frigate"
            | "recasaos"
            | "geometrikks"
            | "freshrss"
            | "prometheus"
            | "grafana"
            | "speedtest-tracker"
            | "paperless-ngx"
            | "traefik"
            | "wud"
            | "gluetun"
            | "coolify"
            | "dockhand"
            | "youtarr"
            | "sabnzbd"
            | "peanut"
            | "llamacpp"
            | "opnsense"
            | "pfsense"
            | "tdarr"
            | "patchmon"
            | "thingport"
            | "umami"
            | "wazuh"
            | "minecraft"
            | "stock"
            | "releases"
            | "timetable"
            | "archiveteam-warrior" => Text::WidgetNoCounts,
            "sonarr" | "radarr" | "lidarr" | "whisparr" | "whisparr3" | "sportarr"
            | "bookshelf" => Text::WidgetNothingComingSoon,
            _ => Text::WidgetNothingToShow,
        }
    }
}

/// How a line looks on its tile (step 30's tile shapes): the integration
/// file says which.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Look {
    /// A line of text, with its moment (today's widgets).
    #[default]
    Plain,
    /// A big number (`main`) over its label (`sub`), in a box.
    Number,
    /// A bar: `value` of `max`, labelled by `main` and `sub`.
    Bar { value: u64, max: u64 },
    /// A calendar entry, under a heading for its day.
    Day,
    /// Something that happened (a news item): its moment is shown, and it
    /// isn't left out once that moment has passed.
    Past,
}

impl Look {
    fn key(self) -> &'static str {
        match self {
            Self::Plain => "plain",
            Self::Number => "number",
            Self::Bar { .. } => "bar",
            Self::Day => "day",
            Self::Past => "past",
        }
    }
}

/// One named value on a line, a column in the table face: its header and
/// its text, both already in words (the connection's templates format
/// speeds, sizes and times).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell {
    pub label: String,
    pub text: String,
}

/// The most cells a line keeps.
pub const MAX_CELLS: usize = 8;

/// The most numbers a line's graph keeps.
pub const MAX_GRAPH: usize = 48;

/// The longest name a file may give a graph.
pub const MAX_GRAPH_NAME_CHARS: usize = 60;

/// The highest a file may set the least top of a graph's scale: a graph's
/// numbers stay under it.
pub const MAX_GRAPH_TOP: u64 = 1_000_000_000_000;

/// A graph's name from a file: fixed words, so nothing an app answers can get
/// into it.
pub fn graph_name_ok(name: &str) -> bool {
    !name.trim().is_empty()
        && name.chars().count() <= MAX_GRAPH_NAME_CHARS
        && !name
            .chars()
            .any(|c| c.is_control() || matches!(c, '{' | '}'))
}

/// One line on a widget.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub main: String,
    pub sub: String,
    /// A moment (seconds since 1970, UTC) shown before `sub`, such as an air
    /// date. Lines whose moment has passed are left out when shown.
    pub at: Option<i64>,
    pub look: Look,
    /// Named values, for the table face (widget faces, part 1).
    pub cells: Vec<Cell>,
    /// A total for the lines above it (total speed): drawn last, as a
    /// footer, and never cut by the tile's height.
    pub total: bool,
    /// The path of a picture on the app it came from (widget faces, part 4):
    /// kept on the server, never sent to a browser. Only ever a path
    /// [`crate::boards::line_pictures::path_ok`] allows.
    pub picture: Option<String>,
    /// The picture's key on pages, made once the line's connection is known
    /// (never stored; see [`crate::boards::line_pictures::key`]).
    pub picture_key: Option<String>,
    /// Where the line leads on the app: a path from the integration, made
    /// whole (the connection's address in front) when read. That address is
    /// the app's home address, so the link is for admins only (decided
    /// 2026-12-15, a review): [`Line::for_everyone`] takes it out, and
    /// everyone who isn't an admin sees the line without it.
    pub link: Option<String>,
    /// What the line is about, as a two-letter code (a country, for the
    /// Visitor map's map; GeoMetrikks part 3). Only `A`–`Z`, two of them.
    pub code: Option<String>,
    /// The last day's numbers, oldest first, for a small graph under the
    /// line (0.0.5); empty for none. At most [`MAX_GRAPH`].
    pub graph: Vec<i64>,
    /// The graph's name, when it isn't the last day's.
    pub graph_label: Option<String>,
    /// The least the top of the graph's scale may be; `None` for the usual.
    pub graph_top: Option<u64>,
    /// A heading the line stands under (#588), drawn once over the lines
    /// that share it. A line with no `main` is only its heading.
    pub heading: Option<String>,
    /// Where the line says it is from itself: a news feed's own title.
    pub from: Option<String>,
    /// The app it came from, when an item shows several (set when shown,
    /// never stored; the table face shows it under the name).
    pub source: String,
    /// The line as everyone but admins sees it (#396): `sub` without who
    /// is watching or connected, and the cells (by place) left out. `None`
    /// when the whole line is for everyone.
    pub shared: Option<Shared>,
}

/// What a line keeps from everyone but admins (#396).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shared {
    /// `None` when the main text is for everyone.
    pub main: Option<String>,
    pub sub: String,
    pub hidden_cells: Vec<usize>,
}

impl Line {
    /// Gives the line a small graph: the newest [`MAX_GRAPH`] numbers.
    #[must_use]
    pub fn with_graph(mut self, mut numbers: Vec<i64>) -> Self {
        numbers.drain(..numbers.len().saturating_sub(MAX_GRAPH));
        self.graph = numbers;
        self
    }

    /// Names the graph and sets the least top of its scale; what is empty or
    /// out of range is left as usual.
    #[must_use]
    pub fn graph_shown_as(mut self, name: Option<&str>, least_top: Option<u64>) -> Self {
        self.graph_label = name
            .map(|name| name.trim().chars().take(MAX_TEXT_CHARS).collect::<String>())
            .filter(|name| !name.is_empty());
        self.graph_top = least_top.filter(|top| (1..=MAX_GRAPH_TOP).contains(top));
        self
    }

    /// Puts the line under a heading.
    #[must_use]
    pub fn headed(mut self, heading: Option<String>) -> Self {
        self.heading = heading.map(|words| words.trim().chars().take(MAX_TEXT_CHARS).collect());
        self
    }

    /// Says where the line is from, in its own words.
    #[must_use]
    pub fn named_from(mut self, from: Option<String>) -> Self {
        self.from = from
            .map(|from| from.trim().chars().take(MAX_TEXT_CHARS).collect::<String>())
            .filter(|from| !from.is_empty());
        self
    }

    pub fn new(main: &str, sub: &str, at: Option<i64>) -> Self {
        let cut = |text: &str| text.trim().chars().take(MAX_TEXT_CHARS).collect::<String>();
        Self {
            main: cut(main),
            sub: cut(sub),
            at,
            look: Look::Plain,
            cells: Vec::new(),
            total: false,
            picture: None,
            picture_key: None,
            link: None,
            code: None,
            graph: Vec::new(),
            graph_label: None,
            graph_top: None,
            heading: None,
            from: None,
            source: String::new(),
            shared: None,
        }
    }

    /// The same line, with what everyone but admins sees: `sub` without the
    /// admins-only words, and the cells at these places left out. A line
    /// that hides nothing stays for everyone.
    pub fn shared_as(mut self, main: Option<&str>, sub: &str, hidden_cells: Vec<usize>) -> Self {
        let cut = |text: &str| text.trim().chars().take(MAX_TEXT_CHARS).collect::<String>();
        let main = main.map(cut).filter(|main| *main != self.main);
        let sub = cut(sub);
        if main.is_some() || sub != self.sub || !hidden_cells.is_empty() {
            self.shared = Some(Shared {
                main,
                sub,
                hidden_cells,
            });
        }
        self
    }

    /// [`Line::shared_as`], from what [`to_stored_up_to`] wrote.
    fn shared_as_stored(self, stored: Option<&Value>) -> Self {
        let Some(stored) = stored.filter(|stored| !stored.is_null()) else {
            return self;
        };
        let main = stored.get("main").and_then(Value::as_str);
        let sub = stored.get("sub").and_then(Value::as_str).unwrap_or("");
        let hidden_cells = stored
            .get("hidden_cells")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .filter_map(|at| usize::try_from(at.as_u64()?).ok())
            .collect();
        self.shared_as(main, sub, hidden_cells)
    }

    /// The line for someone who isn't an admin (#396): what only admins see
    /// is taken out here, before any page or answer is made from it.
    pub fn for_everyone(mut self) -> Self {
        // The link is the app's home address (see `link`).
        self.link = None;
        if let Some(shared) = self.shared.take() {
            if let Some(main) = shared.main {
                self.main = main;
            }
            self.sub = shared.sub;
            self.cells = self
                .cells
                .into_iter()
                .enumerate()
                .filter(|(at, _)| !shared.hidden_cells.contains(at))
                .map(|(_, cell)| cell)
                .collect();
        }
        self
    }

    /// The same line with these cells (at most [`MAX_CELLS`], each text cut
    /// like `main`).
    pub fn with_cells(mut self, cells: Vec<Cell>) -> Self {
        let cut = |text: &str| text.trim().chars().take(MAX_TEXT_CHARS).collect::<String>();
        self.cells = cells
            .into_iter()
            .take(MAX_CELLS)
            .map(|cell| Cell {
                label: cut(&cell.label),
                text: cut(&cell.text),
            })
            .collect();
        self
    }

    /// The same line with a picture, if `path` is one that may be fetched.
    pub fn with_picture(mut self, path: Option<String>) -> Self {
        self.picture = path.filter(|path| crate::boards::line_pictures::path_ok(path));
        self
    }

    /// The same line with a link path, if it is one that may be opened.
    pub fn with_link(mut self, path: Option<String>) -> Self {
        self.link = path.filter(|path| crate::boards::line_pictures::path_ok(path));
        self
    }

    /// The same line with a code, if it is two capital letters.
    pub fn with_code(mut self, code: Option<String>) -> Self {
        self.code =
            code.filter(|code| code.len() == 2 && code.bytes().all(|b| b.is_ascii_uppercase()));
        self
    }

    /// The same line, marked as a total.
    pub fn as_total(mut self, total: bool) -> Self {
        self.total = total;
        self
    }

    /// The same line with another look.
    pub fn looking(mut self, look: Look) -> Self {
        self.look = look;
        self
    }
}

/// Why the last try didn't work, for the admin. Visitors only see that the
/// widget isn't available.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// Nothing answered, or not in time. Holds the reason.
    Unreachable(String),
    /// The app said the key or password is wrong.
    Refused,
    /// The app answered with an error code.
    Status(u16),
    /// The answer wasn't what this app sends.
    Unreadable,
    /// No key saved, or the saved one can't be opened (a different key
    /// file): it needs entering again.
    NoKey,
    /// Its integration is switched off or gone (step 31).
    Unavailable,
    /// An account with that name is already in the app (step 45d).
    Taken,
    /// The member's username doesn't fit the app's names (step 45d).
    NameUnfit,
    /// The app needs a confirmed email the member hasn't got (step 45d).
    EmailNeeded,
    /// The connection has no account domain, and this app needs one.
    DomainNeeded,
    /// Another service handles the app's sign-in, so it makes no accounts.
    SignInElsewhere,
    /// The connection's account domain isn't one the mail server holds
    /// (step 45, Stalwart).
    DomainUnknown,
    /// The account behind a stored id now has another name (the app gave
    /// the id out again): left alone.
    NotTheSame,
    /// The key can do more than Bottleship needs (it can write); a key that
    /// can only read is asked for.
    KeyTooStrong,
    /// Making an account changed one that was already there instead (step
    /// 45d): someone made the same name in between. Never kept as the
    /// member's; the admin is told.
    Changed,
}

impl Problem {
    /// How it is stored: `unreachable:connection refused`, `status:500`.
    pub fn to_stored(&self) -> String {
        match self {
            Self::Unreachable(detail) => format!("unreachable:{detail}"),
            Self::Refused => "refused".to_string(),
            Self::Status(code) => format!("status:{code}"),
            Self::Unreadable => "unreadable".to_string(),
            Self::NoKey => "no_key".to_string(),
            Self::Unavailable => "unavailable".to_string(),
            Self::Taken => "taken".to_string(),
            Self::Changed => "changed".to_string(),
            Self::NameUnfit => "name_unfit".to_string(),
            Self::EmailNeeded => "email_needed".to_string(),
            Self::DomainNeeded => "domain_needed".to_string(),
            Self::SignInElsewhere => "sign_in_elsewhere".to_string(),
            Self::DomainUnknown => "domain_unknown".to_string(),
            Self::NotTheSame => "not_the_same".to_string(),
            Self::KeyTooStrong => "key_too_strong".to_string(),
        }
    }

    pub fn from_stored(stored: &str) -> Self {
        match stored.split_once(':') {
            Some(("unreachable", detail)) => Self::Unreachable(detail.to_string()),
            Some(("status", code)) => code.parse().map_or(Self::Unreadable, Self::Status),
            _ => match stored {
                "refused" => Self::Refused,
                "no_key" => Self::NoKey,
                "unavailable" => Self::Unavailable,
                "taken" => Self::Taken,
                "changed" => Self::Changed,
                "name_unfit" => Self::NameUnfit,
                "email_needed" => Self::EmailNeeded,
                "domain_needed" => Self::DomainNeeded,
                "sign_in_elsewhere" => Self::SignInElsewhere,
                "domain_unknown" => Self::DomainUnknown,
                "not_the_same" => Self::NotTheSame,
                "key_too_strong" => Self::KeyTooStrong,
                _ => Self::Unreadable,
            },
        }
    }

    /// In words, for the admin's editing page.
    pub fn text(&self) -> Text {
        match self {
            Self::Unreachable(_) => Text::WidgetProblemUnreachable,
            Self::Refused => Text::WidgetProblemRefused,
            Self::Status(code) => Text::WidgetProblemStatus { code: *code },
            Self::Unreadable => Text::WidgetProblemUnreadable,
            Self::NoKey => Text::WidgetProblemNoKey,
            Self::Unavailable => Text::WidgetProblemUnavailable,
            Self::Taken => Text::AppAccountTaken,
            Self::Changed => Text::AppAccountChanged,
            Self::NameUnfit => Text::AppAccountNameUnfit,
            Self::EmailNeeded => Text::AppAccountEmailNeeded,
            Self::DomainNeeded => Text::AppAccountDomainNeeded,
            Self::SignInElsewhere => Text::AppAccountSignInElsewhere,
            Self::DomainUnknown => Text::AppAccountDomainUnknown,
            Self::NotTheSame => Text::AppAccountNotTheSame,
            Self::KeyTooStrong => Text::WidgetProblemKeyTooStrong,
        }
    }

    /// The system's own words, when there are some ("connection refused").
    pub fn detail(&self) -> Option<&str> {
        match self {
            Self::Unreachable(detail) if !detail.is_empty() => Some(detail),
            _ => None,
        }
    }
}

/// The lines as Bottleship stores them: its own small JSON,
/// `{"lines":[{"main":"…","sub":"…","at":1794572230}]}`.
pub fn to_stored(lines: &[Line]) -> String {
    to_stored_up_to(lines, MAX_LINES)
}

/// [`to_stored`], with another most.
pub fn to_stored_up_to(lines: &[Line], most: usize) -> String {
    let lines: Vec<Value> = lines
        .iter()
        .take(most)
        .map(|line| {
            let bar = match line.look {
                Look::Bar { value, max } => Some([value, max]),
                _ => None,
            };
            let cells: Vec<[&str; 2]> = line
                .cells
                .iter()
                .map(|cell| [cell.label.as_str(), cell.text.as_str()])
                .collect();
            json!({ "main": line.main, "sub": line.sub, "at": line.at,
                    "look": line.look.key(), "bar": bar,
                    "cells": cells, "total": line.total, "picture": line.picture, "link": line.link,
                    "code": line.code, "graph": line.graph, "from": line.from,
                    "graph_label": line.graph_label, "graph_top": line.graph_top,
                    "heading": line.heading,
                    "shared": line.shared.as_ref().map(|shared| json!({
                        "main": shared.main, "sub": shared.sub, "hidden_cells": shared.hidden_cells })) })
        })
        .collect();
    json!({ "lines": lines }).to_string()
}

/// Reads stored lines back. Anything odd reads as no lines.
pub fn from_stored(stored: &str) -> Vec<Line> {
    from_stored_up_to(stored, MAX_LINES)
}

/// [`from_stored`], with another most.
pub fn from_stored_up_to(stored: &str, most: usize) -> Vec<Line> {
    let Ok(value) = serde_json::from_str::<Value>(stored) else {
        return Vec::new();
    };
    value
        .get("lines")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|line| {
            let bar = line.get("bar").and_then(Value::as_array);
            let look = match line.get("look").and_then(Value::as_str) {
                Some("number") => Look::Number,
                Some("day") => Look::Day,
                Some("past") => Look::Past,
                Some("bar") => {
                    let number = |at: usize| bar.and_then(|bar| bar.get(at)?.as_u64());
                    Look::Bar {
                        value: number(0)?,
                        max: number(1)?,
                    }
                }
                _ => Look::Plain,
            };
            // Lines stored before cells and totals read as none and no.
            let cells = line
                .get("cells")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or_default()
                .iter()
                .filter_map(|cell| {
                    let pair = cell.as_array()?;
                    Some(Cell {
                        label: pair.first()?.as_str()?.to_string(),
                        text: pair.get(1)?.as_str()?.to_string(),
                    })
                })
                .collect();
            let text = |name: &str| line.get(name).and_then(Value::as_str).map(str::to_string);
            Some(
                Line::new(
                    line.get("main")?.as_str()?,
                    line.get("sub").and_then(Value::as_str).unwrap_or(""),
                    line.get("at").and_then(Value::as_i64),
                )
                .looking(look)
                .with_cells(cells)
                .as_total(line.get("total").and_then(Value::as_bool).unwrap_or(false))
                // Checked again as it is read, whatever a backup says.
                .with_picture(
                    line.get("picture")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                )
                .with_link(line.get("link").and_then(Value::as_str).map(str::to_string))
                .with_code(line.get("code").and_then(Value::as_str).map(str::to_string))
                .with_graph(
                    line.get("graph")
                        .and_then(Value::as_array)
                        .map(|all| all.iter().filter_map(Value::as_i64).collect())
                        .unwrap_or_default(),
                )
                .named_from(line.get("from").and_then(Value::as_str).map(str::to_string))
                .headed(text("heading"))
                .graph_shown_as(
                    text("graph_label").as_deref(),
                    line.get("graph_top").and_then(Value::as_u64),
                )
                .shared_as_stored(line.get("shared")),
            )
        })
        .take(most)
        .collect()
}

/// The lines to show now, for a tile `height` cells tall: those whose
/// moment hasn't passed (with an hour's grace, for something just started),
/// at most three per cell. A [`Look::Past`] line stays: its moment is
/// when it happened.
/// Most lines a widget draws. A card shows all of them and scrolls (parity
/// with Homarr, which never cuts a list at its height).
pub const MAX_SHOWN: usize = 50;

pub fn showing(lines: &[Line], _height: u8, now: i64) -> Vec<Line> {
    lines
        .iter()
        .filter(|line| {
            line.look == Look::Past || line.at.is_none_or(|at| at.saturating_add(3600) > now)
        })
        .take(MAX_SHOWN)
        .cloned()
        .collect()
}

/// A number with thousands separated: `52310` becomes `52,310`.
pub fn grouped(number: i64) -> String {
    let digits = number.unsigned_abs().to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    if number < 0 { format!("-{out}") } else { out }
}

/// Whether a widget is due to be read: always, unless its integration asks
/// for longer between reads than [`EVERY`] and that time hasn't passed.
fn due(
    integration: Option<&crate::integrations::Integration>,
    fetched_at: Option<i64>,
    now: i64,
) -> bool {
    let every = integration.and_then(|integration| integration.every);
    match (every, fetched_at) {
        // Most apps, and anything never read: every beat.
        (None, _) | (_, None) => true,
        // A last read "in the future" (the clock stepped back): read now
        // rather than wait for the clock to catch up (review, 2026-11-20).
        (Some(_), Some(last)) if last > now => true,
        // No slack: an app that limits sign-ins must never be asked early.
        (Some(every), Some(last)) => {
            now.saturating_sub(last) >= i64::try_from(every).unwrap_or(i64::MAX)
        }
    }
}

/// Asks every widget's app once and records what came back.
pub async fn fetch_all(dashboards: &Dashboards, now: i64) {
    let jobs = match dashboards.widget_jobs().await {
        Ok(jobs) => jobs,
        Err(error) => {
            crate::web::log_problem(&error);
            return;
        }
    };
    let mut asking = JoinSet::new();
    for job in jobs {
        // An app that limits sign-ins (Vaultwarden: 3 in 5 minutes) is read
        // only as often as its integration says, even after a failure.
        if !due(job.integration.as_ref(), job.fetched_at, now) {
            continue;
        }
        asking.spawn(async move {
            let found = match &job.secret {
                // A key that was saved but won't open needs entering again.
                Err(()) => Err(Problem::NoKey),
                Ok(secret) => match crate::fetch::AppAddress::parse_connection(&job.fetch_from) {
                    None => Err(Problem::Unreachable(String::new())),
                    Some(address) => {
                        let target = apps::Target {
                            address,
                            trusted: job.trusted.clone(),
                        };
                        apps::read_with_numbers(
                            job.integration.as_ref(),
                            &target,
                            secret.as_deref(),
                            now,
                        )
                        .await
                    }
                },
            };
            (
                Asked {
                    tile: job.tile,
                    service: job.service.clone(),
                    fetch_from: job.fetch_from,
                },
                found,
            )
        });
    }
    let mut results: Vec<(Asked, crate::dashboards::Read)> = Vec::new();
    while let Some(result) = asking.join_next().await {
        if let Ok(result) = result {
            results.push(result);
        }
    }
    if let Err(error) = dashboards.record_reads(results, now).await {
        crate::web::log_problem(&error);
    }
}

/// Asks every app connection board items show (weather, feeds, calendars),
/// each once, and records what came back.
pub async fn fetch_connections(dashboards: &Dashboards, now: i64) {
    let jobs = match dashboards.connection_jobs().await {
        Ok(jobs) => jobs,
        Err(error) => {
            crate::web::log_problem(&error);
            return;
        }
    };
    let mut asking = JoinSet::new();
    for job in jobs {
        if !due(job.integration.as_ref(), job.fetched_at, now) {
            continue;
        }
        asking.spawn(async move {
            let mut numbers = Vec::new();
            let found = match &job.secret {
                Err(()) => Err(Problem::NoKey),
                Ok(secret) => match &job.integration {
                    None => Err(Problem::Unavailable),
                    // A graph's view is kept as numbers, not lines.
                    Some(integration) if job.view == crate::boards::reads::GRAPH_VIEW => {
                        crate::integrations::run_graph(
                            integration,
                            &job.target,
                            secret.as_deref(),
                            now,
                        )
                        .await
                        .map(|read| {
                            numbers = read;
                            Vec::new()
                        })
                    }
                    Some(integration) => {
                        crate::integrations::run_view(
                            integration,
                            &job.view,
                            &job.target,
                            secret.as_deref(),
                            now,
                            job.pictures
                                .then_some((job.connection, job.address.as_str())),
                        )
                        .await
                    }
                },
            };
            crate::boards::reads::Found {
                connection: job.connection,
                view: job.view,
                service: job.service,
                address: job.address,
                result: found,
                numbers,
            }
        });
    }
    let mut found = Vec::new();
    while let Some(result) = asking.join_next().await {
        if let Ok(result) = result {
            found.push(result);
        }
    }
    if found.is_empty() {
        return;
    }
    if let Err(error) = dashboards.record_connections(found, now).await {
        crate::web::log_problem(&error);
    }
}

/// How many saved graphs one app is asked for at the same time.
const GRAPHS_AT_ONCE: usize = 4;

/// Asks for the saved graphs on dashboards (0.0.6) whose answers have aged:
/// a few at a time from each app, and no more of one that can't be reached.
/// What failed waits as long as an answer would before it is asked again.
pub async fn fetch_query_graphs(dashboards: &Dashboards, now: i64) {
    let jobs = match dashboards.query_graph_jobs(now).await {
        Ok(jobs) => jobs,
        Err(error) => {
            crate::web::log_problem(&error);
            return;
        }
    };
    let mut apps: HashMap<i64, (Arc<Semaphore>, Arc<AtomicBool>)> = HashMap::new();
    let mut asking = JoinSet::new();
    for job in jobs {
        let (places, gone) = apps
            .entry(job.connection)
            .or_insert_with(|| {
                (
                    Arc::new(Semaphore::new(GRAPHS_AT_ONCE)),
                    Arc::new(AtomicBool::new(false)),
                )
            })
            .clone();
        asking.spawn(async move {
            let _place = places.acquire_owned().await;
            // Its turn may come long after `now`.
            let at = crate::web::now();
            let drawn = if gone.load(Ordering::Relaxed) {
                None
            } else {
                let drawn = queries::draw(
                    &job.integration,
                    &job.target,
                    job.secret.as_deref(),
                    &job.query,
                    at - job.span.seconds(),
                    at,
                )
                .await;
                if let Err(Trouble::App(Problem::Unreachable(_))) = &drawn {
                    gone.store(true, Ordering::Relaxed);
                }
                drawn.ok()
            };
            crate::dashboards::query_graphs::Answered {
                graph: job.graph,
                connection: job.connection,
                query: job.query,
                span: job.span,
                address: job.address,
                drawn,
            }
        });
    }
    // Each is kept as it comes, so a slow one holds up no other.
    while let Some(one) = asking.join_next().await {
        let Ok(answered) = one else { continue };
        let at = crate::web::now();
        if let Err(error) = dashboards.record_query_graph(answered, at).await {
            crate::web::log_problem(&error);
        }
    }
}

static READ_WAKE: tokio::sync::Notify = tokio::sync::Notify::const_new();
static GRAPHS_WAKE: tokio::sync::Notify = tokio::sync::Notify::const_new();

/// Reads soon, not at the next beat: an imported board's weather, or any
/// item that was just given an app, shows at once. Asked for more often, the
/// reads still go out one round at a time.
pub fn read_soon() {
    READ_WAKE.notify_one();
    GRAPHS_WAKE.notify_one();
}

/// How long an early round waits for the save that asked for it to commit.
const SETTLE: Duration = Duration::from_secs(2);

/// Runs for as long as Bottleship does: straight away, then every [`EVERY`],
/// and soon after [`read_soon`].
pub async fn keep_fetching(dashboards: Dashboards) {
    let apps = async {
        loop {
            fetch_all(&dashboards, crate::web::now()).await;
            fetch_connections(&dashboards, crate::web::now()).await;
            next_round(&READ_WAKE).await;
        }
    };
    // On their own, so that slow queries hold up no other item.
    let graphs = async {
        loop {
            fetch_query_graphs(&dashboards, crate::web::now()).await;
            next_round(&GRAPHS_WAKE).await;
        }
    };
    tokio::join!(apps, graphs);
}

async fn next_round(wake: &tokio::sync::Notify) {
    tokio::select! {
        () = sleep(EVERY) => {}
        () = wake.notified() => sleep(SETTLE).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_integration_can_ask_to_be_read_less_often() {
        let mut job = crate::dashboards::WidgetJob {
            tile: crate::dashboards::TileId::new(1),
            service: Service::from_key("vaultwarden").unwrap_or_else(|| unreachable!()),
            fetch_from: String::new(),
            secret: Ok(None),
            trusted: None,
            integration: crate::integrations::built_in("vaultwarden"),
            fetched_at: None,
        };
        let now = 1_000_000;
        // Never read: due now.
        assert!(due(job.integration.as_ref(), job.fetched_at, now));
        // Vaultwarden asks for 10 minutes: not a second early, yes after.
        job.fetched_at = Some(now - 30);
        assert!(!due(job.integration.as_ref(), job.fetched_at, now));
        job.fetched_at = Some(now - 599);
        assert!(!due(job.integration.as_ref(), job.fetched_at, now));
        job.fetched_at = Some(now - 600);
        assert!(due(job.integration.as_ref(), job.fetched_at, now));
        // The clock stepped back: read now, not in an hour.
        job.fetched_at = Some(now + 3600);
        assert!(due(job.integration.as_ref(), job.fetched_at, now));
        // Any other app: every beat, whatever the clock did.
        job.integration = crate::integrations::built_in("sonarr");
        for last in [now - 30, now - 1, now + 3600] {
            job.fetched_at = Some(last);
            assert!(due(job.integration.as_ref(), job.fetched_at, now));
        }
    }

    #[test]
    fn lines_survive_being_stored() {
        let lines = vec![
            Line::new("Test \"Pattern\" </script>", "owner on TV · 25%", None),
            Line::new(
                "The Simpsons",
                "S38E07 · Dream Scenari-Moe",
                Some(1_794_800_000),
            ),
        ];
        assert_eq!(from_stored(&to_stored(&lines)), lines);
        assert_eq!(from_stored("not json"), Vec::new());
        assert_eq!(
            from_stored("{\"lines\":[{\"sub\":\"no main\"}]}"),
            Vec::new()
        );
    }

    #[test]
    fn long_titles_are_cut_and_lists_are_capped() {
        let long = "x".repeat(MAX_TEXT_CHARS + 50);
        assert_eq!(
            Line::new(&long, "", None).main.chars().count(),
            MAX_TEXT_CHARS
        );
        let many: Vec<Line> = (0..30)
            .map(|n| Line::new(&n.to_string(), "", None))
            .collect();
        assert_eq!(from_stored(&to_stored(&many)).len(), MAX_LINES);
    }

    #[test]
    fn past_lines_drop_off_and_tall_tiles_show_more() {
        let now = 1_000_000;
        let lines = vec![
            Line::new("aired yesterday", "", Some(now - 86_400)),
            Line::new("just started", "", Some(now - 600)),
            Line::new("tomorrow", "", Some(now + 86_400)),
            Line::new("no date", "", None),
            Line::new("five", "", None),
            Line::new("six", "", None),
        ];
        let shown: Vec<String> = showing(&lines, 1, now)
            .into_iter()
            .map(|l| l.main)
            .collect();
        // Every line that is still current shows, whatever the height: the
        // card scrolls.
        assert_eq!(
            shown,
            ["just started", "tomorrow", "no date", "five", "six"]
        );
        assert_eq!(showing(&lines, 2, now).len(), 5);
    }

    #[test]
    fn problems_survive_being_stored() {
        for problem in [
            Problem::Unreachable("connection refused".into()),
            Problem::Refused,
            Problem::Status(503),
            Problem::Unreadable,
            Problem::NoKey,
        ] {
            assert_eq!(Problem::from_stored(&problem.to_stored()), problem);
        }
        assert_eq!(Problem::from_stored("nonsense"), Problem::Unreadable);
    }

    #[test]
    fn numbers_are_grouped_in_threes() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(52_310), "52,310");
        assert_eq!(grouped(1_234_567), "1,234,567");
        assert_eq!(grouped(-4_000), "-4,000");
    }

    #[test]
    fn cells_and_totals_survive_being_stored_and_old_lines_read_without_them() {
        let lines = vec![
            Line::new("ubuntu.iso", "Downloading", None)
                .looking(Look::Bar { value: 5, max: 10 })
                .with_cells(vec![
                    Cell {
                        label: "Down".into(),
                        text: "1.2 MB/s".into(),
                    },
                    Cell {
                        label: "Left".into(),
                        text: "3 minutes".into(),
                    },
                ]),
            Line::new("All", "", None)
                .with_cells(vec![Cell {
                    label: "Down".into(),
                    text: "1.2 MB/s".into(),
                }])
                .as_total(true),
        ];
        assert_eq!(from_stored(&to_stored(&lines)), lines);
        // Stored before cells existed.
        let old = from_stored(
            r#"{"lines":[{"main":"a","sub":"b","at":null,"look":"plain","bar":null}]}"#,
        );
        assert_eq!(old, vec![Line::new("a", "b", None)]);
        // At most eight cells, each cut like main.
        let many = (0..20)
            .map(|i| Cell {
                label: i.to_string(),
                text: "x".repeat(1000),
            })
            .collect();
        let line = Line::new("m", "", None).with_cells(many);
        assert_eq!(line.cells.len(), MAX_CELLS);
        assert!(line.cells[0].text.chars().count() <= MAX_TEXT_CHARS);
    }
}

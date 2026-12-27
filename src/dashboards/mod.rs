//! Dashboards (roadmap step 9: f35 dashboards, f36 built-in widgets, f37
//! app tiles).
//!
//! Admins build dashboards of tiles; everyone else only looks. Who may see
//! a dashboard uses the same rule as websites ([`Access`]), and each tile can
//! be narrowed further. A dashboard can also be kept to the home network,
//! even from admins who are away.
//!
//! App tiles show whether the app is up. For now that is a simple check:
//! does anything answer on the app's address and port (see [`check`])? A
//! history, response times and alerts come with uptime monitoring.
//!
//! Widget tiles (step 13) show live news from an app, read by Bottleship from the
//! server (see [`crate::widgets`]). Their settings live in the `widgets`
//! table; the app's key is sealed and never leaves the server.

pub mod check;
pub mod graph;
pub mod graph_words;
pub mod home_boards;
pub mod query_graphs;
pub mod words;

use std::net::IpAddr;

use rusqlite::{Connection, OptionalExtension};

use crate::access::{Access, Viewer, Visibility, may_see};
use crate::auth::{
    AdminSession, AuthError, Event, GroupId, TwoStepAdminSession, WidgetSealer, record_admin_change,
};
use crate::db::Db;
use crate::hub_site::HubSiteId;
use crate::widgets::{Line, Problem, Service};

/// Longest dashboard name or tile title, in characters.
pub const MAX_NAME_CHARS: usize = 60;
/// Longest address on an app or link tile, in bytes.
pub const MAX_ADDRESS_BYTES: usize = 2_000;
/// Longest note, in characters.
pub const MAX_NOTE_CHARS: usize = 2_000;
/// Longest one-line description on an app or link tile, in characters.
pub const MAX_DESCRIPTION_CHARS: usize = 160;
/// Longest app key or password a widget takes, in bytes.
pub const MAX_SECRET_BYTES: usize = crate::connections::MAX_SECRET_BYTES;
/// Widest and tallest a tile can be, in grid cells.
pub const MAX_WIDTH: u8 = 4;
pub const MAX_HEIGHT: u8 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DashboardId(i64);

impl DashboardId {
    pub fn new(id: i64) -> Self {
        Self(id)
    }

    pub fn get(self) -> i64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TileId(i64);

impl TileId {
    pub fn new(id: i64) -> Self {
        Self(id)
    }

    pub fn get(self) -> i64 {
        self.0
    }
}

/// What a tile shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TileKind {
    /// Opens an app in a new tab, with an up or down light.
    App,
    /// Opens any web address.
    Link,
    /// Words the admin wrote.
    Note,
    /// A group's name across the whole row, with no card: what an import
    /// makes of a group (#527). Full-row, and only one cell tall.
    Heading,
    /// The time, in the site's time zone, ticking.
    Clock,
    /// Live news from an app (step 13).
    Widget,
    /// A paired Ghostship machine's health: its latest readings and
    /// warnings (step 45e). Not an integration: read from what Bottleship
    /// already keeps.
    Machine,
    /// Links to shared apps and other addresses (step 48, 64c). Everything
    /// about it is in its options, so it is added from edit mode.
    Bookmarks,
    /// Dates and how long until each (step 48, 64e). All in its options too.
    Countdown,
    /// A timer or Pomodoro, kept by the visitor's own browser (64e).
    Timer,
    /// Another page shown inside the board, where the board allows it (64e).
    Frame,
    /// What connected apps say, through their connections (64e): a place's
    /// weather, feeds' posts, and what comes next.
    Weather,
    Feeds,
    Calendar,
    /// The same, for media, downloads and more (64f).
    MediaServer,
    Downloads,
    MediaMissing,
    Latest,
    /// Frigate's cameras and what they saw last (0.0.6).
    Cameras,
    DnsHole,
    Requests,
    Indexers,
    /// What any connected app says about itself (the board's App news).
    AppNews,
    /// Open-Meteo's air quality for a connected place (s65).
    AirQuality,
    /// Visitors' countries and numbers from GeoMetrikks (2026-11-30).
    VisitorMap,
    /// A video from a web address, in a player on the board (s65).
    Video,
    /// Bottleship's own status checks (Homarr's Uptime Kuma item), read from
    /// what Bottleship keeps, not from a connection.
    Checks,
    /// Every paired machine's health, as a table, cards or drives (Homarr's
    /// Beszel and system disks items), read from what Bottleship keeps.
    Machines,
    /// What runs in the containers Ghostship reports (Homarr's Docker item).
    Containers,
    /// What is wrong now: machines' warnings and checks that are down
    /// (Homarr's notifications and Beszel alerts items).
    Alerts,
    /// Up to four host readings over time (#585).
    Graph,
}

impl TileKind {
    pub const ALL: [TileKind; 31] = [
        Self::App,
        Self::Link,
        Self::Note,
        Self::Heading,
        Self::Clock,
        Self::Widget,
        Self::Machine,
        Self::Bookmarks,
        Self::Countdown,
        Self::Timer,
        Self::Frame,
        Self::Weather,
        Self::Feeds,
        Self::Calendar,
        Self::MediaServer,
        Self::Downloads,
        Self::MediaMissing,
        Self::Latest,
        Self::Cameras,
        Self::DnsHole,
        Self::Requests,
        Self::Indexers,
        Self::AppNews,
        Self::AirQuality,
        Self::VisitorMap,
        Self::Video,
        Self::Checks,
        Self::Machines,
        Self::Containers,
        Self::Alerts,
        Self::Graph,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::App => "app",
            Self::Link => "link",
            Self::Note => "note",
            Self::Heading => "heading",
            Self::Clock => "clock",
            Self::Widget => "widget",
            Self::Machine => "machine",
            Self::Checks => "checks",
            Self::Machines => "machines",
            Self::Containers => "containers",
            Self::Alerts => "alerts",
            Self::Graph => "graph",
            Self::Bookmarks => "bookmarks",
            Self::Countdown => "countdown",
            Self::Timer => "timer",
            Self::Frame => "iframe",
            Self::Weather => "weather",
            Self::Feeds => "rss",
            Self::Calendar => "calendar",
            Self::MediaServer => "mediaserver",
            Self::Downloads => "downloads",
            Self::MediaMissing => "mediamissing",
            Self::Latest => "latest",
            Self::Cameras => "cameras",
            Self::DnsHole => "dnshole",
            Self::Requests => "requests",
            Self::Indexers => "indexers",
            Self::AppNews => "appnews",
            Self::AirQuality => "airquality",
            Self::VisitorMap => "visitormap",
            Self::Video => "video",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.key() == key)
    }

    /// It shows what Bottleship itself keeps (its checks), loaded with the
    /// board.
    pub fn is_local(self) -> bool {
        matches!(
            self,
            Self::Checks | Self::Machines | Self::Containers | Self::Alerts | Self::Graph
        )
    }

    /// It shows what app connections say.
    pub fn is_connected(self) -> bool {
        matches!(
            self,
            Self::Weather
                | Self::Feeds
                | Self::Calendar
                | Self::MediaServer
                | Self::Downloads
                | Self::MediaMissing
                | Self::Latest
                | Self::Cameras
                | Self::DnsHole
                | Self::Requests
                | Self::Indexers
                | Self::AppNews
                | Self::AirQuality
                | Self::VisitorMap
        )
    }

    /// Apps, links and widgets can show an icon.
    pub fn takes_icon(self) -> bool {
        matches!(self, Self::App | Self::Link | Self::Widget)
    }

    /// Step 9's admin form offers it (the others are made in edit mode).
    pub fn on_admin_form(self) -> bool {
        matches!(
            self,
            Self::App | Self::Link | Self::Note | Self::Clock | Self::Widget | Self::Machine
        )
    }

    /// Apps and links need an address.
    pub fn has_address(self) -> bool {
        matches!(self, Self::App | Self::Link)
    }
}

/// One link of a bookmarks item: a shared app's, or a plain one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bookmark {
    pub name: String,
    pub address: String,
    /// For a shared app: its last check (`None`: not checked, or a plain link).
    pub up: Option<bool>,
}

/// Who may see a tile, on top of who may see its dashboard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TileAccess {
    /// Whoever may see the dashboard.
    Same,
    /// Only some of them. Never wider than the dashboard: both must allow.
    Narrower(Access),
}

/// One tile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tile {
    pub id: TileId,
    pub kind: TileKind,
    pub title: String,
    pub address: String,
    /// For a shared app: what people on the home network open instead.
    /// Kept only for admins (the editor); everyone else gets `address_here`.
    pub home_address: String,
    /// What a click opens for this viewer: the home address when the viewer
    /// is on the home network and the app has one, else `address`. Made when
    /// a board is read for a viewer.
    pub address_here: String,
    pub body: String,
    pub width: u8,
    pub height: u8,
    pub access: TileAccess,
    /// For apps: the last check, `None` until the first one.
    pub up: Option<bool>,
    /// For widgets: what it reads and what it last found.
    pub widget: Option<Widget>,
    /// For apps, links and widgets: the picture before the title.
    pub icon: Option<crate::sidebar::Icon>,
    /// For machine tiles: which machine (`None` once it was removed).
    pub machine_id: Option<String>,
    /// For machine tiles: what Bottleship last heard from it (`None` once it
    /// was removed).
    pub machine: Option<MachineHealth>,
    /// Its options (step 48), checked against its kind when saved.
    pub options: serde_json::Map<String, serde_json::Value>,
    /// For bookmarks: its links, apps first, as they are now.
    pub bookmarks: Vec<Bookmark>,
    /// For weather, feeds and calendars: what their connections last said.
    pub reads: Vec<crate::boards::reads::Read>,
    /// For Bottleship's own items (status checks): what they show now. Only
    /// loaded for those, and only as much as this tile's visitors may see.
    pub local: Option<Local>,
}

/// What a local item shows, as plain data (nothing is asked at draw time).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Local {
    Checks(Vec<CheckRow>),
    Machines(Vec<MachineHealth>),
    Containers(Vec<ContainerRow>),
    Alerts(Vec<AlertRow>),
    /// The alerts of whoever looks. The page puts them in: a board is read
    /// the same for everyone.
    OwnAlerts(Vec<crate::notifications::Notification>),
    Graph(graph::Graph),
}

/// One thing that is wrong now, on an alerts item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlertRow {
    /// The machine or check it is about.
    pub source: String,
    pub detail: String,
    pub critical: bool,
    pub since: i64,
}

/// One container on a board item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerRow {
    pub machine: String,
    pub name: String,
    pub image: String,
    pub state: String,
    /// healthy, unhealthy, starting.
    pub health: Option<String>,
    /// Share of one core, in tenths of a percent, when Ghostship measured it.
    pub cpu_tenths: Option<i64>,
    pub memory_used: Option<u64>,
    /// Why the machine's containers couldn't be read the last time: the row
    /// is then from the last good list.
    pub problem: Option<String>,
}

/// How one status check is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckState {
    Up,
    Down,
    /// Missed once or more, not yet down.
    Pending,
    Paused,
    Maintenance,
    /// Never answered yet.
    Unknown,
}

/// One status check on a board item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckRow {
    pub name: String,
    pub state: CheckState,
    pub last_ms: Option<i64>,
    /// Uptime over 30 days in hundredths of a percent, `None` with no checks.
    pub month: Option<i64>,
    /// Its last checks, oldest first, for the bars.
    pub beats: Vec<crate::uptime::pulse::Mark>,
}

/// A machine tile's machine, as last heard from. Numbers are rounded here
/// (whole percent, whole degrees) so a tile compares and shows cleanly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MachineHealth {
    pub name: String,
    /// Ghostship has paired (it is not still waiting for its code).
    pub paired: bool,
    /// When Ghostship last connected or reported, if ever.
    pub last_seen: Option<i64>,
    /// The latest reading, if any.
    pub reading: Option<MachineReading>,
    /// What is wrong now, worst first (not "not heard from": the tile says
    /// that itself, from `last_seen`).
    pub warnings: Vec<MachineWarning>,
    /// The last 24 hours, one reading for each half hour, oldest first:
    /// when, the processor, the memory and the fullest disk (`None` when the
    /// reading had no disks), in whole percent.
    pub day: Vec<(i64, u8, u8, Option<u8>)>,
}

/// One reading, rounded for the tile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MachineReading {
    pub at: i64,
    /// Whole percent, 0 to 100.
    pub cpu: u64,
    pub memory_used: u64,
    pub memory_total: u64,
    /// Name, used and total bytes, fullest first.
    pub disks: Vec<(String, u64, u64)>,
    /// Name and whole degrees Celsius, hottest first.
    pub temperatures: Vec<(String, i64)>,
}

/// One thing wrong on a machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MachineWarning {
    pub critical: bool,
    pub detail: String,
}

impl MachineHealth {
    /// Whether the machine has gone quiet: never heard from, or not for
    /// longer than the machines page counts as offline.
    pub fn silent(&self, now: i64) -> bool {
        self.last_seen
            .is_none_or(|seen| seen < now - crate::machines::conditions::OFFLINE_SECONDS)
    }
}

/// A widget tile's settings and its last result. The key itself is never
/// read into this: only whether one is saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Widget {
    pub service: Service,
    /// Where Bottleship reads the app from. For the admin's eyes only.
    pub fetch_from: String,
    pub has_secret: bool,
    /// What the app last said, `None` until the first answer.
    pub lines: Option<Vec<Line>>,
    /// Why the last try failed, `None` when it worked.
    pub problem: Option<Problem>,
}

/// What the form says about a widget's key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretChange {
    /// Left empty: keep what is saved (none, for a new tile).
    Keep,
    Set(String),
}

/// What an admin typed for a widget.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WidgetForm {
    pub service: Option<Service>,
    pub fetch_from: String,
    pub secret: SecretChange,
    /// The app connection the admin picked for it (#651), if any: the
    /// widget reads through that one, which must be this app at this
    /// address. `None`: typed by hand, or an edit that picks nothing.
    pub connection: Option<i64>,
}

/// Which widget an answer is for, and what it was asked as. An answer is
/// only kept while the widget still reads that app at that address, so news
/// fetched just before an admin changed it never lands on the changed tile.
#[derive(Debug, Clone)]
pub struct Asked {
    pub tile: TileId,
    pub service: Service,
    pub fetch_from: String,
}

/// A tile's history, as [`Dashboards::tile_history`] reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct TileHistory {
    pub dashboard: DashboardId,
    pub dashboard_name: String,
    pub title: String,
    pub numbers: Vec<crate::history::NumberHistory>,
    /// [`crate::history::MAX_SERIES`] numbers are kept: no new ones are.
    pub full: bool,
    /// Not every signed-in person may see the tile.
    pub private: bool,
}

/// What an admin typed for a board item (step 48).
#[derive(Debug, Clone)]
pub struct ItemForm {
    pub title: String,
    /// Its options, not checked yet.
    pub options: serde_json::Value,
    /// The admin signed in with two-factor.
    pub two_step: bool,
}

/// What one read of a widget found: its lines and its summary numbers.
pub type Read = Result<(Vec<Line>, crate::history::Kept), Problem>;

/// One widget for the fetcher: its app, where, and its key (`Err` if a
/// saved key won't open).
pub struct WidgetJob {
    pub tile: TileId,
    pub service: Service,
    pub fetch_from: String,
    pub secret: Result<Option<String>, ()>,
    /// The certificate its connection's admin confirmed, if any (step 29).
    pub trusted: Option<Vec<u8>>,
    /// The integration it reads with, if available and on (step 31).
    pub integration: Option<crate::integrations::Integration>,
    /// When it was last read (or tried), if ever.
    pub fetched_at: Option<i64>,
}

/// An item being set up in edit mode, as typed ([`Dashboards::preview_item`]).
#[derive(Debug, Clone)]
pub struct ItemDraft {
    pub board: DashboardId,
    /// The stored item, or none for one being added.
    pub tile: Option<TileId>,
    pub kind: String,
    pub title: String,
    pub address: String,
    /// For a new app card: which board app.
    pub app: Option<i64>,
    pub options: serde_json::Value,
    pub two_step: bool,
}

impl Tile {
    /// One with nothing in it yet, for edit mode to show.
    fn blank(kind: TileKind) -> Self {
        Self {
            id: TileId::new(0),
            kind,
            title: String::new(),
            address: String::new(),
            home_address: String::new(),
            address_here: String::new(),
            body: String::new(),
            width: 1,
            height: 1,
            access: TileAccess::Same,
            up: None,
            widget: None,
            icon: None,
            machine_id: None,
            machine: None,
            options: serde_json::Map::new(),
            bookmarks: Vec::new(),
            reads: Vec::new(),
            local: None,
        }
    }

    /// Its classes on the page: what it is and its size in grid cells
    /// (`tile kind-app w2 h1`). Classes, not inline styles, because Bottleship's
    /// pages allow no inline styles.
    pub fn css_classes(&self) -> String {
        format!(
            "tile kind-{} w{} h{}",
            self.kind.key(),
            self.width,
            self.height
        )
    }
}

/// A dashboard, with the tiles the asker may see (all of them for the
/// admin's editing page).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dashboard {
    pub id: DashboardId,
    pub name: String,
    pub access: Access,
    pub home_only: bool,
    pub tiles: Vec<Tile>,
}

/// What an admin set for a dashboard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DashboardForm {
    pub name: String,
    pub access: Access,
    pub home_only: bool,
}

/// What an admin typed for a tile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TileForm {
    pub kind: TileKind,
    pub title: String,
    pub address: String,
    pub body: String,
    pub width: u8,
    pub height: u8,
    pub access: TileAccess,
    /// For widgets; ignored for other kinds.
    pub widget: Option<WidgetForm>,
    /// For machine tiles: the chosen machine's id; ignored for other kinds.
    pub machine: Option<String>,
}

/// Why a dashboard's changes were refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveRefused {
    Name(NameRefused),
    /// A Co-Admin changing who sees a dashboard that holds a server health
    /// tile of the Admin's machine, shown to more than admins: changing the
    /// dashboard would change who sees that machine. The tile's title.
    AdminsMachineTile(String),
}

/// Why a dashboard name was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameRefused {
    Missing,
    TooLong,
}

/// Why a tile was refused. Several can apply at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TileRefused {
    TitleMissing,
    TitleTooLong,
    AddressMissing,
    /// Not an `http://` or `https://` address. Anything else (such as
    /// `javascript:`) could run code when clicked.
    AddressNotWeb,
    NoteTooLong,
    /// A widget without an app chosen.
    ServiceMissing,
    /// A widget's "read from" isn't `http://host:port`.
    FetchFromNotPlain,
    /// A widget's "read from" holds this character in its path.
    FetchFromCharacter(char),
    /// A widget for an app that needs a key, and none saved or typed.
    SecretMissing,
    /// A key with spaces, quotes or odd characters, or too long.
    SecretOdd,
    /// The app or its address changed and a key is saved: the key must be
    /// typed again, never sent somewhere new.
    SecretNeededAgain,
    /// A key typed for an app connection other tiles share: changed on the
    /// App connections page instead (step 29 review).
    SharedConnectionKey,
    /// The picked app connection is gone, or is another app or address
    /// than the widget's (#651).
    ConnectionOtherApp,
    /// A widget's address leads to Bottleship's own back rooms or a link-local
    /// address ([`crate::fetch::forbidden`]).
    FetchFromForbidden,
    /// An app tile's address leads to the same places.
    AddressForbidden,
    /// An address nobody looked up, handed to [`vetted`]: not saved.
    NotLookedUp,
    /// Adding a widget or changing its app, address or key needs an admin
    /// who signed in with two-factor, like Apps.
    WidgetNeedsTwoStep,
    /// A machine tile with no machine chosen, or one that was removed.
    MachineMissing,
    /// A Co-Admin showing the Admin's machine to more than admins (the rank
    /// rule: nobody acts on what a higher rank made).
    MachineHigherRank,
}

/// One step up or down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Earlier,
    Later,
}

/// Checks a name: trimmed, not empty, not too long.
pub fn check_name(name: &str) -> Result<String, NameRefused> {
    let name = name.trim();
    if name.is_empty() {
        Err(NameRefused::Missing)
    } else if name.chars().count() > MAX_NAME_CHARS {
        Err(NameRefused::TooLong)
    } else {
        Ok(name.to_string())
    }
}

/// Checks a web address for an app or link tile. Only `http://` and
/// `https://` with a host; no spaces or control characters.
pub fn check_address(address: &str) -> Result<String, TileRefused> {
    let address = address.trim();
    if address.is_empty() {
        return Err(TileRefused::AddressMissing);
    }
    let lower = address.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
        .ok_or(TileRefused::AddressNotWeb)?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty()
        || host.contains('@')
        || address.len() > MAX_ADDRESS_BYTES
        || address.chars().any(|c| c.is_control() || c.is_whitespace())
        // The same reading the up/down check uses: a machine and a port
        // that can exist.
        || check::target(address).is_none()
    {
        return Err(TileRefused::AddressNotWeb);
    }
    Ok(address.to_string())
}

/// Checks a whole tile form, returning every problem at once.
pub fn check_tile(form: &TileForm) -> Result<TileForm, Vec<TileRefused>> {
    let mut refused = Vec::new();
    let title = form.title.trim().to_string();
    if title.is_empty() {
        refused.push(TileRefused::TitleMissing);
    } else if title.chars().count() > MAX_NAME_CHARS {
        refused.push(TileRefused::TitleTooLong);
    }
    let address = if form.kind.has_address() {
        match check_address(&form.address) {
            Ok(address) => address,
            Err(problem) => {
                refused.push(problem);
                String::new()
            }
        }
    } else if form.kind == TileKind::Widget && !form.address.trim().is_empty() {
        // A widget's own address (what its title opens) is optional.
        match check_address(&form.address) {
            Ok(address) => address,
            Err(problem) => {
                refused.push(problem);
                String::new()
            }
        }
    } else {
        String::new()
    };
    let widget = if form.kind == TileKind::Widget {
        Some(check_widget(form.widget.as_ref(), &mut refused))
    } else {
        None
    };
    let machine = if form.kind == TileKind::Machine {
        match form.machine.as_deref().map(str::trim) {
            Some(id) if !id.is_empty() && id.len() <= 40 => Some(id.to_string()),
            _ => {
                refused.push(TileRefused::MachineMissing);
                None
            }
        }
    } else {
        None
    };
    let body = if form.kind == TileKind::App {
        // An app's one-line description (#528): plain words, one line, cut
        // to what a tile keeps; never HTML (the page escapes it).
        form.body
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(MAX_DESCRIPTION_CHARS)
            .collect()
    } else if form.kind == TileKind::Note {
        let body = form.body.trim().replace("\r\n", "\n");
        if body.chars().count() > MAX_NOTE_CHARS {
            refused.push(TileRefused::NoteTooLong);
        }
        body
    } else {
        String::new()
    };
    if !refused.is_empty() {
        return Err(refused);
    }
    // An "everyone" tile is the same as the dashboard's own rule.
    let access = match &form.access {
        TileAccess::Narrower(Access::Everyone) => TileAccess::Same,
        other => other.clone(),
    };
    Ok(TileForm {
        kind: form.kind,
        title,
        address,
        body,
        width: form.width.clamp(1, MAX_WIDTH),
        height: form.height.clamp(1, MAX_HEIGHT),
        access,
        widget,
        machine,
    })
}

/// Whether a typed key can be used. API keys go into a request header
/// (Jellyfin's inside quotes), so only printable characters without spaces,
/// quotes or backslashes. Pi-hole's is a password, sent inside escaped JSON:
/// anything but control characters.
fn secret_fits(service: Option<&Service>, secret: &str) -> bool {
    // The weather's "key" is a place, typed as the connection form takes
    // it (`52.52003, 13.40495`, as maps copy it) and kept rounded.
    if service.is_some_and(|service| crate::integrations::key_is_place_for(service.key(), None)) {
        return secret.len() <= MAX_SECRET_BYTES && crate::integrations::place(secret).is_some();
    }
    if service.is_some_and(|service| crate::integrations::key_is_path_for(service.key(), None)) {
        return crate::integrations::path_key_ok(secret);
    }
    secret.len() <= MAX_SECRET_BYTES
        && if password_style(service, secret) {
            !secret.chars().any(char::is_control)
        } else {
            secret
                .chars()
                .all(|c| c.is_ascii_graphic() && c != '"' && c != '\\')
        }
}

/// Whether this app's key is a password (Pi-hole's): kept as typed, spaces
/// allowed, never sent in a header. Known from the built-in integration
/// file; a plugin's integration takes plain keys.
fn password_style(service: Option<&Service>, secret: &str) -> bool {
    // A built-in file says; a plugin's is checked again where the database
    // is at hand ([`key_fits`]), so here it is let through.
    service.is_some_and(|service| {
        crate::integrations::built_in(service.key())
            .is_none_or(|integration| integration.signing_in_with(secret).key_is_password())
    })
}

/// Whether a typed key suits the integration in use for this app (review,
/// 2026-11-18): a password (sent in JSON or Basic) may hold anything but
/// control characters; any other key goes into a header and must be plain.
fn key_fits(db: &Connection, service: &Service, secret: &str) -> rusqlite::Result<bool> {
    let integration = crate::integrations::registry::find(db, service.key())?;
    // The weather's "key" is a place (step 45e).
    if crate::integrations::key_is_place_for(service.key(), integration.as_ref()) {
        return Ok(crate::integrations::place(secret).is_some());
    }
    if crate::integrations::key_is_path_for(service.key(), integration.as_ref()) {
        return Ok(crate::integrations::path_key_ok(secret));
    }
    // Where two ways work, the one this secret is sent by.
    let password = integration
        .is_some_and(|integration| integration.signing_in_with(secret).key_is_password());
    Ok(if password {
        !secret.chars().any(char::is_control)
    } else {
        secret
            .chars()
            .all(|c| c.is_ascii_graphic() && c != '"' && c != '\\')
    })
}

/// Checks a widget's settings. Whether a key is needed but missing is
/// checked where the saved tile is known ([`Dashboards::add_tile`] and
/// [`Dashboards::save_tile`]).
fn check_widget(form: Option<&WidgetForm>, refused: &mut Vec<TileRefused>) -> WidgetForm {
    let empty = WidgetForm {
        service: None,
        fetch_from: String::new(),
        secret: SecretChange::Keep,
        connection: None,
    };
    let form = form.unwrap_or(&empty);
    if form.service.is_none() {
        refused.push(TileRefused::ServiceMissing);
    }
    let fetch_from = match crate::fetch::AppAddress::parse_connection(&form.fetch_from)
        .filter(|_| form.fetch_from.trim().len() <= crate::connections::MAX_ADDRESS_CHARS)
    {
        Some(address) => address.to_string(),
        None => {
            refused.push(
                match crate::fetch::AppAddress::refused_character(&form.fetch_from) {
                    Some(character) => TileRefused::FetchFromCharacter(character),
                    None => TileRefused::FetchFromNotPlain,
                },
            );
            String::new()
        }
    };
    let secret = match &form.secret {
        SecretChange::Set(typed) if !typed.trim().is_empty() => {
            let typed = if password_style(form.service.as_ref(), typed) {
                // A password: kept as typed (spaces are allowed in it), and
                // sent inside escaped JSON, never in a header.
                typed.as_str()
            } else {
                typed.trim()
            };
            if !secret_fits(form.service.as_ref(), typed) {
                refused.push(TileRefused::SecretOdd);
            }
            SecretChange::Set(typed.to_string())
        }
        _ => SecretChange::Keep,
    };
    WidgetForm {
        service: form.service.clone(),
        fetch_from,
        secret,
        connection: form.connection,
    }
}

/// The machines and ports a checked tile has Bottleship connect to, each
/// with the refusal to give if it may not.
fn places(checked: &TileForm) -> Vec<(String, u16, TileRefused)> {
    let mut places = Vec::new();
    if let Some(widget) = &checked.widget
        && let Some(address) = crate::fetch::AppAddress::parse_connection(&widget.fetch_from)
    {
        places.push((address.host, address.port, TileRefused::FetchFromForbidden));
    }
    if checked.kind == TileKind::App
        && let Some((host, port)) = check::target(&checked.address)
    {
        places.push((host, port, TileRefused::AddressForbidden));
    }
    places
}

/// What to look up ([`check::look_up_all`]) before [`vetted`] can answer for
/// this tile: the places of the tile as it would be saved. None for a tile
/// the checks refuse.
pub fn places_to_look_up(form: &TileForm) -> Vec<(String, u16)> {
    check_tile(form).map_or_else(
        |_| Vec::new(),
        |checked| {
            places(&checked)
                .into_iter()
                .map(|(host, port, _)| (host, port))
                .collect()
        },
    )
}

/// A tile that passed [`check_tile`] and whose places were looked up: the
/// only way into [`Dashboards::import_tiles`]. Made only by [`vetted`].
#[derive(Debug, Clone)]
pub struct Vetted {
    form: TileForm,
    unchecked: bool,
}

impl Vetted {
    /// Whether a name of it wasn't looked up in time. It is saved all the
    /// same: every connection Bottleship makes checks the address again.
    pub fn unchecked(&self) -> bool {
        self.unchecked
    }

    /// What was checked: its name, address and who sees it (#481: an
    /// import can make menu links of them instead of tiles).
    pub fn form(&self) -> &TileForm {
        &self.form
    }
}

/// Checks a tile for the batch save, against places already looked up: the
/// same rules as [`Dashboards::add_tile`], without waiting for the network.
/// An address that was never looked up is refused; one not looked up in time
/// is let through (see [`Vetted::unchecked`]). [`check::look_up_all`] never
/// says "not in time" of a protected port or a number: those are refused.
pub fn vetted(form: &TileForm, looked: &check::LookUps) -> Result<Vetted, Vec<TileRefused>> {
    let form = check_tile(form)?;
    let mut unchecked = false;
    for (host, port, refused) in places(&form) {
        match looked.of(&host, port) {
            Some(check::LookedUp::Fine) => {}
            Some(check::LookedUp::NotInTime) => unchecked = true,
            Some(check::LookedUp::Forbidden) => return Err(vec![refused]),
            None => return Err(vec![TileRefused::NotLookedUp]),
        }
    }
    Ok(Vetted { form, unchecked })
}

/// Looks up where a tile's addresses lead and refuses the ones Bottleship never
/// reads from (it is checked again at every read: a name can change what
/// it points to). A name that doesn't resolve now is let through: the read
/// itself will say so.
async fn forbidden_addresses(form: &TileForm) -> Option<TileRefused> {
    for (host, port, refused) in places(form) {
        if matches!(
            crate::fetch::vet(&host, port).await,
            Err(crate::fetch::FetchError::NotAllowed)
        ) {
            return Some(refused);
        }
    }
    None
}

/// The checks on a new tile that need the database: the widget's app and
/// key, and the machine's rank rule.
fn rules_in_the_database(
    db: &Connection,
    who: &AdminSession,
    form: &TileForm,
) -> rusqlite::Result<Option<TileRefused>> {
    // A typed key for a connection other tiles share is changed on
    // the App connections page (step 29 review).
    // The app must be an integration that is available and on.
    if let Some(widget) = &form.widget
        && let Some(service) = &widget.service
        && crate::integrations::registry::find(db, service.key())?.is_none()
    {
        return Ok(Some(TileRefused::ServiceMissing));
    }
    // A picked connection is checked here, on the server, before anything
    // else looks at it (#651).
    if let Some(widget) = &form.widget
        && !picked_fits(db, widget)?
    {
        return Ok(Some(TileRefused::ConnectionOtherApp));
    }
    if let Some(widget) = &form.widget
        && let Some(service) = &widget.service
        && let SecretChange::Set(secret) = &widget.secret
        && !key_fits(db, service, secret)?
    {
        return Ok(Some(TileRefused::SecretOdd));
    }
    if let Some(widget) = &form.widget
        && let Some(service) = &widget.service
        && matches!(widget.secret, SecretChange::Set(_))
        && crate::connections::shared_with_others(
            db,
            0,
            service,
            &widget.fetch_from,
            widget.connection,
        )?
    {
        return Ok(Some(TileRefused::SharedConnectionKey));
    }
    // No key typed: fine if the app's connection already has one
    // (step 29: an app is set up once).
    if let Some(widget) = &form.widget
        && let Some(service) = &widget.service
        && needs_key(db, service)?
        && widget.secret == SecretChange::Keep
        && !connection_has_key(db, service, &widget.fetch_from, widget.connection)?
    {
        return Ok(Some(TileRefused::SecretMissing));
    }
    if let Some(machine) = &form.machine
        && let Some(refused) = machine_refused(db, who, machine, &form.access)?
    {
        return Ok(Some(refused));
    }
    Ok(None)
}

/// A checked tile to write at the end of a dashboard.
struct NewTile<'a> {
    dashboard: DashboardId,
    /// The dashboard's name, for Activity.
    name: &'a str,
    form: &'a TileForm,
    /// An import's heading above it: the tile goes at or below that row.
    after: Option<TileId>,
    /// An app or link as Homarr places one: a square, one cell on a phone.
    square: bool,
    /// No height was chosen on the form: an app widget starts as tall as
    /// what it shows ([`crate::boards::card_height`]).
    fit: bool,
}

/// Who is writing, from where and when.
struct Writing<'a> {
    site: HubSiteId,
    sealer: &'a WidgetSealer,
    who: &'a AdminSession,
    from: IpAddr,
    now: i64,
}

/// Writes a new tile, inside the caller's transaction. The checks come
/// first: [`check_tile`] and [`rules_in_the_database`].
fn insert_tile(db: &Connection, by: &Writing<'_>, new: &NewTile<'_>) -> rusqlite::Result<TileId> {
    let NewTile {
        dashboard,
        name,
        form,
        after,
        square,
        fit,
    } = *new;
    let fitted = match form.widget.as_ref().and_then(|w| w.service.as_ref()) {
        Some(service) if fit => Some(
            crate::integrations::registry::find(db, service.key())?
                .map_or(crate::boards::card_height::LEAST, |found| {
                    crate::boards::card_height::starting_cells(&found)
                }),
        ),
        _ => None,
    };
    // The old form's height goes no further than its own choices; the board
    // takes all of a fitted one.
    let height = fitted.map_or(form.height, |cells| {
        u8::try_from(cells).map_or(MAX_HEIGHT, |cells| cells.min(MAX_HEIGHT))
    });
    db.prepare(
        "INSERT INTO tiles (dashboard_id, position, kind, title, address, body, width, height,
                            machine_id)
         VALUES (?1, (SELECT COALESCE(MAX(position), 0) + 1 FROM tiles WHERE dashboard_id = ?1),
                 ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )?
    .execute((
        dashboard.get(),
        form.kind.key(),
        &form.title,
        &form.address,
        &form.body,
        form.width,
        height,
        &form.machine,
    ))?;
    let tile = TileId::new(db.last_insert_rowid());
    // A heading is the whole row, one cell tall; every layout clamps to its
    // own columns, so it spans a Base of 8 or 10 and a Mobile of 3 alike.
    let (w, h) = if form.kind == TileKind::Heading {
        (crate::boards::grid::MAX_CELLS, 1)
    } else if form.kind == TileKind::Graph {
        // Room for a whole chart with its names, which the old form's
        // three rows aren't.
        (8, 5)
    } else {
        (
            u16::from(form.width) * crate::boards::OLD_FORM_WIDTH_FACTOR,
            fitted.unwrap_or_else(|| u16::from(form.height)),
        )
    };
    let square = square && matches!(form.kind, TileKind::App | TileKind::Link);
    let (size, on_phone) = if square {
        ((w, h.max(w)), (1, 1))
    } else if fitted.is_some() {
        ((w, h), (w, crate::boards::card_height::phone_rows(h)))
    } else {
        ((w, h), (w, h))
    };
    crate::boards::shape::place_new_item_after(
        db,
        dashboard.get(),
        tile.get(),
        size,
        on_phone,
        after.map(TileId::get),
    )?;
    crate::boards::apps::sync_from_tile(db, tile.get())?;
    write_tile_access(db, tile, &form.access)?;
    if let Some(widget) = &form.widget {
        write_widget(db, by.sealer, tile, widget)?;
    }
    let change = format!("added a tile: {}", form.title);
    record_admin_change(
        db,
        by.now,
        by.who,
        Event::DashboardChanged,
        name,
        Some(("", change.as_str())),
        by.from,
    )?;
    Ok(tile)
}

/// Writes a new dashboard with a checked name, inside the caller's
/// transaction.
fn insert_dashboard(
    db: &Connection,
    by: &Writing<'_>,
    name: &str,
) -> rusqlite::Result<DashboardId> {
    let number = crate::boards::next_number(db)?;
    crate::boards::keep_number(db, number)?;
    db.prepare(
        "INSERT INTO dashboards (id, name, position, created_at, hub_site_id)
         VALUES (?4, ?1,
                 (SELECT COALESCE(MAX(position), 0) + 1 FROM dashboards
                  WHERE hub_site_id = ?3),
                 ?2, ?3)",
    )?
    .execute((name, by.now, by.site, number))?;
    let id = DashboardId::new(number);
    crate::boards::set_up_new_board(db, id.get(), name)?;
    record_admin_change(
        db,
        by.now,
        by.who,
        Event::DashboardAdded,
        name,
        None,
        by.from,
    )?;
    Ok(id)
}

/// Where an import's tiles go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportInto {
    Existing(DashboardId),
    /// A new dashboard of this name, made only if a tile goes in.
    New(String),
}

/// One tile to import, and the heading it goes under.
#[derive(Debug, Clone)]
pub struct ImportTile {
    pub heading: Option<Vetted>,
    pub tile: Vetted,
    /// The icon word (`selfhst:sonarr`) for the tile, already kept. Left off
    /// if no such icon is kept by the time the tile is saved.
    pub icon: Option<String>,
    /// An icon was matched and the admin left it out: the app keeps its
    /// letter.
    pub letter: bool,
}

/// What an import saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Imported {
    /// The dashboard and its name; `None` when a new one wasn't needed.
    pub dashboard: Option<(DashboardId, String)>,
    /// How many tiles went in, headings not counted.
    pub added: usize,
}

/// Why an import saved nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportRefused {
    /// The chosen dashboard isn't on this site (deleted meanwhile, say).
    DashboardGone,
    Name(NameRefused),
    /// Something other than an app tile or a note: those have rules of their
    /// own and are added one at a time.
    NotImportable,
}

/// For the server's log; admins are shown their own words.
impl std::fmt::Display for ImportRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "an import was refused: {self:?}")
    }
}

/// Whether the batch save takes this tile: apps and notes only, which have
/// no widget and no machine, so [`rules_in_the_database`] has nothing to
/// add to what [`vetted`] checked.
fn importable(form: &TileForm) -> bool {
    matches!(
        form.kind,
        TileKind::App | TileKind::Note | TileKind::Heading
    ) && form.widget.is_none()
        && form.machine.is_none()
}

/// May this viewer see this dashboard from where they are?
pub fn may_see_dashboard(dashboard: &Dashboard, viewer: &Viewer, at_home: bool) -> bool {
    (!dashboard.home_only || at_home) && may_see(&dashboard.access.visibility(), viewer)
}

fn may_see_tile(tile: &Tile, viewer: &Viewer) -> bool {
    match &tile.access {
        TileAccess::Same => true,
        TileAccess::Narrower(access) => may_see(&access.visibility(), viewer),
    }
}

/// Takes out of a tile's lines what only admins see (#396: who is
/// watching or connected, and on what), for anyone who isn't an admin, so
/// no page, refresh or search is made with it.
fn for_viewer(tile: &mut Tile, viewer: &Viewer, at_home: bool) {
    // A person on the home network opens the app's home address; an away
    // viewer never gets it (only an admin keeps it, for the editor).
    if at_home && !tile.home_address.is_empty() {
        tile.address_here = tile.home_address.clone();
    }
    if matches!(viewer, Viewer::Admin) {
        return;
    }
    tile.home_address.clear();
    if let Some(widget) = &mut tile.widget {
        widget.lines = widget
            .lines
            .take()
            .map(|lines| lines.into_iter().map(Line::for_everyone).collect());
    }
    for read in &mut tile.reads {
        read.lines = read
            .lines
            .take()
            .map(|lines| lines.into_iter().map(Line::for_everyone).collect());
    }
}

/// Keeps an item that now shows something private to admins, unless who may
/// see it was already narrowed by hand.
fn keep_to_admins(db: &Connection, tile: TileId) -> rusqlite::Result<()> {
    let (word, min_rank): (String, String) = db.query_row(
        "SELECT visibility, min_rank FROM tiles WHERE id = ?1",
        [tile.get()],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if matches!(
        tile_access(db, tile.get(), &word, &min_rank)?,
        TileAccess::Same | TileAccess::Narrower(Access::Everyone)
    ) {
        write_tile_access(db, tile, &TileAccess::Narrower(Access::Admins))?;
    }
    Ok(())
}

/// Whether a tile is for admins only, however that was said.
fn admins_only(access: &TileAccess) -> bool {
    matches!(access, TileAccess::Narrower(rule) if rule.visibility() == Visibility::Groups(Vec::new()))
}

/// Why this admin can't put this machine on a tile with this access, if
/// they can't: the machine is gone, or it is the Admin's and a Co-Admin
/// would show it to more than admins. Every admin may see every machine
/// (the Hosts page), so an admins-only tile is always allowed.
fn machine_refused(
    db: &Connection,
    who: &AdminSession,
    machine: &str,
    access: &TileAccess,
) -> rusqlite::Result<Option<TileRefused>> {
    let Some(owners) = crate::machines::made_by_owner(db, machine)? else {
        return Ok(Some(TileRefused::MachineMissing));
    };
    if owners && !admins_only(access) && crate::auth::co_admin_name(db, who.account_id())?.is_some()
    {
        return Ok(Some(TileRefused::MachineHigherRank));
    }
    Ok(None)
}

/// The dashboards, kept in Bottleship's database.
#[derive(Clone)]
pub struct Dashboards {
    db: Db,
    sealer: WidgetSealer,
    /// The site being shown or edited: the main site unless [`Self::in_site`].
    site: HubSiteId,
}

impl Dashboards {
    pub fn new(db: Db, sealer: WidgetSealer) -> Self {
        Self {
            db,
            sealer,
            site: HubSiteId::MAIN,
        }
    }

    /// The same, for one site of the hub.
    pub fn in_site(mut self, site: HubSiteId) -> Self {
        self.site = site;
        self
    }

    async fn run<T, F>(&self, work: F) -> Result<T, AuthError>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static,
    {
        self.db
            .call(move |connection| {
                let transaction = connection.transaction()?;
                let result = work(&transaction)?;
                transaction.commit()?;
                Ok(result)
            })
            .await
            .map_err(AuthError::Db)
    }

    /// Like `run`, on a read-only connection that runs alongside other
    /// reads and writes (issue #12). For work that changes nothing.
    async fn read<T, F>(&self, work: F) -> Result<T, AuthError>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static,
    {
        self.db.read(work).await.map_err(AuthError::Db)
    }

    // ----- for everyone ---------------------------------------------------

    /// When these app items (ids and names) were down in the last 24 hours,
    /// for Default's summary at the top of a dashboard; `None` when the
    /// board's owner turned that summary off. The caller passes only items
    /// the viewer may see.
    pub async fn day_outages(
        &self,
        dashboard: DashboardId,
        apps: Vec<(i64, String)>,
        now: i64,
    ) -> Result<Option<Vec<crate::uptime::day::Outage>>, AuthError> {
        self.read(move |db| {
            let off: Option<bool> = db
                .query_row(
                    "SELECT top_off FROM dashboards WHERE id = ?1",
                    [dashboard.get()],
                    |row| row.get(0),
                )
                .optional()?;
            if off.unwrap_or(true) {
                return Ok(None);
            }
            Ok(Some(crate::uptime::day::outages(db, &apps, now)?))
        })
        .await
    }

    /// The dashboards this viewer may see from where they are, in menu
    /// order, without tiles.
    pub async fn menu(&self, viewer: &Viewer, at_home: bool) -> Result<Vec<Dashboard>, AuthError> {
        let site = self.site;
        let viewer = viewer.clone();
        self.read(move |db| {
            Ok(read_dashboards(db, site, None, false)?
                .into_iter()
                .filter(|dashboard| may_see_dashboard(dashboard, &viewer, at_home))
                .collect())
        })
        .await
    }

    /// One dashboard with the tiles this viewer may see, or `None` if it
    /// doesn't exist or isn't for them (the two look the same).
    pub async fn view(
        &self,
        id: DashboardId,
        viewer: &Viewer,
        at_home: bool,
    ) -> Result<Option<Dashboard>, AuthError> {
        let site = self.site;
        let viewer = viewer.clone();
        self.read(move |db| {
            let Some(mut dashboard) = read_dashboards(db, site, Some(id), true)?
                .into_iter()
                .next()
            else {
                return Ok(None);
            };
            if !may_see_dashboard(&dashboard, &viewer, at_home) {
                return Ok(None);
            }
            dashboard.tiles.retain(|tile| may_see_tile(tile, &viewer));
            for tile in &mut dashboard.tiles {
                for_viewer(tile, &viewer, at_home);
            }
            Ok(Some(dashboard))
        })
        .await
    }

    /// The integrations that are available and on, for an import.
    pub async fn integrations_on(&self) -> Result<Vec<String>, AuthError> {
        self.read(|db| {
            Ok(crate::integrations::registry::available(db)?
                .into_iter()
                .filter(|item| item.on)
                .map(|item| item.integration.key)
                .collect())
        })
        .await
    }

    /// Saves boards planned from Homarr's database (#261), all or nothing.
    pub async fn import_homarr(
        &self,
        who: &crate::auth::TwoStepAdminSession,
        plans: Vec<crate::homepage::homarr_plan::BoardPlan>,
        apps: Vec<crate::homepage::homarr_db::App>,
        engines: Vec<crate::homepage::homarr_db::Engine>,
        from: IpAddr,
        now: i64,
    ) -> Result<crate::homepage::homarr_write::Made, AuthError> {
        use crate::homepage::homarr_write::{Saving, write};
        let who = who.as_admin();
        let sealer = self.sealer.clone();
        let site = self.site;
        self.run(move |db| {
            let saving = Saving {
                sealer: &sealer,
                site,
                who: &who,
                from,
                now,
            };
            let made = write(db, &saving, &plans, &apps, &engines)?;
            // The import looks for these itself, as soon as they are saved.
            for (tile, _) in &made.app_items {
                crate::icons::queue::skip_tile(db, *tile)?;
            }
            Ok(made)
        })
        .await
    }

    /// Every dashboard this viewer may see, with only the tiles they may see,
    /// for search (64g): one read, however many there are.
    pub async fn searchable(
        &self,
        viewer: &Viewer,
        at_home: bool,
    ) -> Result<Vec<Dashboard>, AuthError> {
        let viewer = viewer.clone();
        let site = self.site;
        self.read(move |db| {
            let mut all = read_dashboards(db, site, None, true)?;
            all.retain(|dashboard| may_see_dashboard(dashboard, &viewer, at_home));
            for dashboard in &mut all {
                dashboard.tiles.retain(|tile| may_see_tile(tile, &viewer));
                for tile in &mut dashboard.tiles {
                    for_viewer(tile, &viewer, at_home);
                }
            }
            Ok(all)
        })
        .await
    }

    /// Saves a whole board from edit mode (step 48, 64b): checked against
    /// the board as it is inside the same transaction, then written, or
    /// refused whole with every problem found.
    pub async fn save_board(
        &self,
        who: &AdminSession,
        saved: crate::boards::save::SaveBoard,
        two_step: bool,
        from: IpAddr,
        now: i64,
    ) -> Result<Result<(), Vec<crate::boards::save::SaveRefused>>, AuthError> {
        use crate::boards::{save, store};
        let who = who.clone();
        let site = self.site;
        self.run(move |db| {
            // Only this site's boards: a board number from another site is
            // as good as a missing one.
            let Some(name) = board_name(db, site, DashboardId::new(saved.board))? else {
                return Ok(Err(vec![save::SaveRefused::WrongBoard]));
            };
            let Some(existing) = store::read_existing(db, saved.board)? else {
                return Ok(Err(vec![save::SaveRefused::WrongBoard]));
            };
            let checked = match save::check(&saved, &existing) {
                Ok(checked) => checked,
                Err(refused) => return Ok(Err(refused)),
            };
            let missing = store::missing_apps(db, site, &checked)?;
            if !missing.is_empty() {
                return Ok(Err(missing
                    .iter()
                    .map(|id| save::SaveRefused::App { id: save::show(id) })
                    .collect()));
            }
            let new = store::new_connections(db, saved.board, &checked, two_step)?;
            if !new.refused.is_empty() {
                use crate::boards::widgets::OptionRefused;
                return Ok(Err(new
                    .refused
                    .into_iter()
                    .map(|(id, refused)| match refused {
                        OptionRefused::NeedsTwoStep { .. } => save::SaveRefused::Connections {
                            id: save::show(&id),
                        },
                        other => save::SaveRefused::Options {
                            id: save::show(&id),
                            problems: vec![other],
                        },
                    })
                    .collect()));
            }
            let numbers = store::apply(db, saved.board, &checked)?;
            // New items read their apps now, not at the next beat.
            crate::widgets::read_soon();
            for id in &new.private {
                if let Some(&number) = numbers.get(id) {
                    keep_to_admins(db, TileId::new(number))?;
                }
            }
            let change = format!(
                "edited the board: {} tabs, {} containers, {} items, {} removed",
                checked.tabs.len(),
                checked.containers.len(),
                checked.items.len(),
                checked.removed_items.len()
            );
            record_admin_change(
                db,
                now,
                &who,
                Event::DashboardChanged,
                &name,
                Some(("", change.as_str())),
                from,
            )?;
            Ok(Ok(()))
        })
        .await
    }

    /// One change from the board's no-JavaScript forms (step 48, 64b),
    /// made into a whole save and checked and written exactly as edit
    /// mode's save is. Answers the new item's id when one was added.
    pub async fn edit_board(
        &self,
        who: &AdminSession,
        board: DashboardId,
        changes: i64,
        edit: crate::boards::edits::Edit,
        from: IpAddr,
        now: i64,
    ) -> Result<Result<Option<i64>, crate::boards::edits::Refused>, AuthError> {
        use crate::boards::edits::{self, Refused};
        use crate::boards::{save, shape, store};
        let who = who.clone();
        let site = self.site;
        self.run(move |db| {
            let Some(name) = board_name(db, site, board)? else {
                return Ok(Err(Refused::Save(vec![save::SaveRefused::WrongBoard])));
            };
            let Some(existing) = store::read_existing(db, board.get())? else {
                return Ok(Err(Refused::Save(vec![save::SaveRefused::WrongBoard])));
            };
            let board_shape = shape::read_shape(db, board.get())?;
            let saved = match edits::save_for(&board_shape, &existing, changes, &edit) {
                Ok(saved) => saved,
                Err(refused) => return Ok(Err(Refused::Edit(refused))),
            };
            let checked = match save::check(&saved, &existing) {
                Ok(checked) => checked,
                Err(refused) => return Ok(Err(Refused::Save(refused))),
            };
            store::apply(db, board.get(), &checked)?;
            let added = if matches!(edit, edits::Edit::AddItem { .. }) {
                let mut statement = db.prepare("SELECT id FROM tiles WHERE dashboard_id = ?1")?;
                let ids = statement
                    .query_map([board.get()], |row| row.get::<_, i64>(0))?
                    .collect::<rusqlite::Result<Vec<i64>>>()?;
                ids.into_iter().find(|id| !existing.items.contains_key(id))
            } else {
                None
            };
            // Bottleship's own data (machines, containers, checks, alerts)
            // starts for admins only here too, as a board save does.
            if let (Some(tile), edits::Edit::AddItem { kind, .. }) = (added, &edit)
                && crate::boards::reads::local_starts_private(kind)
            {
                keep_to_admins(db, TileId::new(tile))?;
            }
            record_admin_change(
                db,
                now,
                &who,
                Event::DashboardChanged,
                &name,
                Some(("", edits::summary(&edit))),
                from,
            )?;
            Ok(Ok(added))
        })
        .await
    }

    /// An item as edit mode would show it, with a title and options that
    /// aren't saved: checked as a save checks them, and nothing is written.
    /// `Ok(Ok(None))` when the board or the item is gone.
    pub async fn preview_item(
        &self,
        _who: &AdminSession,
        draft: ItemDraft,
    ) -> Result<Result<Option<Tile>, Vec<crate::boards::widgets::OptionRefused>>, AuthError> {
        use crate::boards::reads::{self, NewChoice};
        use crate::boards::widgets;
        let site = self.site;
        self.read(move |db| {
            if board_name(db, site, draft.board)?.is_none() {
                return Ok(Ok(None));
            }
            let (Some(definition), Some(kind)) = (
                widgets::definition(&draft.kind),
                TileKind::from_key(&draft.kind),
            ) else {
                return Ok(Ok(None));
            };
            let options = match widgets::clean_options(definition, &draft.options) {
                Ok(options) => options,
                Err(refused) => return Ok(Err(refused)),
            };
            let (mut tile, before) = match draft.tile {
                None if !definition.addable_in_edit_mode() => return Ok(Ok(None)),
                None => (Tile::blank(kind), serde_json::Map::new()),
                Some(id) => {
                    let stored = read_tiles(db, draft.board)?
                        .into_iter()
                        .find(|tile| tile.id == id && tile.kind == kind);
                    match stored {
                        None => return Ok(Ok(None)),
                        Some(tile) => {
                            let before = tile.options.clone();
                            (tile, before)
                        }
                    }
                }
            };
            let ids = reads::chosen(&before);
            for checked in [
                reads::check_new(db, definition, &options, &ids, draft.two_step)?,
                reads::check_new_graphs(definition, &options, &before, draft.two_step),
            ] {
                if let NewChoice::Refused(refused) = checked {
                    return Ok(Err(vec![refused]));
                }
            }
            if kind == TileKind::Note {
                tile.body = options
                    .get(crate::boards::notes::CONTENT)
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
                    .to_string();
            }
            if kind == TileKind::Bookmarks {
                tile.bookmarks = bookmarks_of(db, draft.board, Some(&options))?;
            }
            if kind.is_connected() {
                tile.reads = reads::of_item(db, kind.key(), &options)?;
            }
            // The graphs show while their readings are being chosen.
            if kind == TileKind::Graph {
                tile.local = Some(Local::Graph(graph::read(
                    db,
                    &options,
                    crate::web::now(),
                    true,
                )?));
            }
            // A shared app's name is the app's, not the card's.
            if kind != TileKind::App || draft.tile.is_none() {
                tile.title = draft.title;
            }
            if kind == TileKind::Link || draft.tile.is_none() {
                tile.address = draft.address;
            }
            if let Some(app) = draft
                .app
                .filter(|_| kind == TileKind::App && draft.tile.is_none())
            {
                type AppRow = (String, String, Option<String>, Option<bool>);
                let row: Option<AppRow> = db
                    .query_row(
                        "SELECT name, address, icon, up FROM board_apps
                          WHERE id = ?1 AND hub_site_id = ?2",
                        (app, site),
                        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                    )
                    .optional()?;
                if let Some((name, address, icon, up)) = row {
                    tile.title = name;
                    tile.address = address;
                    tile.up = up;
                    // Its kept picture is served by card, so a card that
                    // isn't saved yet shows its letter instead.
                    tile.icon = icon
                        .and_then(|word| crate::sidebar::Icon::parse(&word))
                        .filter(|icon| matches!(icon, crate::sidebar::Icon::Ui(_)));
                }
            }
            tile.options = options;
            Ok(Ok(Some(tile)))
        })
        .await
    }

    /// The app connections an item can show (64e): number and name.
    pub async fn connections_for_item(
        &self,
        _who: &AdminSession,
        kind: &str,
    ) -> Result<Vec<(i64, String)>, AuthError> {
        let kind = kind.to_string();
        self.read(move |db| crate::boards::reads::choices(db, &kind))
            .await
    }

    /// How tall, in Base's cells, a new app card reading this connection
    /// starts ([`crate::boards::card_height`]).
    pub async fn app_card_cells(
        &self,
        _who: &AdminSession,
        connection: i64,
    ) -> Result<Option<u16>, AuthError> {
        self.read(move |db| {
            let kind: Option<String> = db
                .prepare("SELECT kind FROM app_connections WHERE id = ?1")?
                .query_row([connection], |row| row.get(0))
                .optional()?;
            let Some(kind) = kind else {
                return Ok(None);
            };
            Ok(crate::integrations::registry::find(db, &kind)?
                .map(|found| crate::boards::card_height::starting_cells(&found)))
        })
        .await
    }

    /// The connections of one kind of app, for a new card that starts with it.
    pub async fn connections_of_app(
        &self,
        _who: &AdminSession,
        app: &str,
    ) -> Result<Vec<i64>, AuthError> {
        let app = app.to_string();
        self.read(move |db| {
            db.prepare("SELECT id FROM app_connections WHERE kind = ?1")?
                .query_map([app], |row| row.get(0))?
                .collect()
        })
        .await
    }

    /// The kinds of app that have a connection, for the picker's "needs a
    /// connection" marker.
    pub async fn connected_kinds(&self) -> Result<Vec<String>, AuthError> {
        self.read(|db| {
            db.prepare("SELECT DISTINCT kind FROM app_connections")?
                .query_map([], |row| row.get(0))?
                .collect()
        })
        .await
    }

    /// The connections board items show, for [`crate::widgets::fetch_all`].
    pub async fn connection_jobs(&self) -> Result<Vec<crate::boards::reads::Job>, AuthError> {
        let sealer = self.sealer.clone();
        self.run(move |db| crate::boards::reads::jobs(db, &sealer))
            .await
    }

    /// Records what reading them found.
    pub async fn record_connections(
        &self,
        found: Vec<crate::boards::reads::Found>,
        now: i64,
    ) -> Result<(), AuthError> {
        self.run(move |db| {
            for found in &found {
                crate::boards::reads::record(db, found, now)?;
            }
            Ok(())
        })
        .await
    }

    /// What to ask for the saved graphs on dashboards (0.0.6).
    pub async fn query_graph_jobs(&self, now: i64) -> Result<Vec<query_graphs::Job>, AuthError> {
        let sealer = self.sealer.clone();
        self.run(move |db| query_graphs::jobs(db, &sealer, now))
            .await
    }

    /// Records what asking for one found.
    pub async fn record_query_graph(
        &self,
        answered: query_graphs::Answered,
        now: i64,
    ) -> Result<(), AuthError> {
        self.run(move |db| query_graphs::record(db, &answered, now))
            .await
    }

    /// Saves a graph of the Graphs page and, with `board`, puts it on that
    /// dashboard for admins only. `None` when the graph or the dashboard is
    /// refused: then nothing is saved.
    pub async fn save_query_graph(
        &self,
        who: &TwoStepAdminSession,
        graph: query_graphs::QueryGraph,
        board: Option<DashboardId>,
        from: IpAddr,
        now: i64,
    ) -> Result<Option<query_graphs::Saved>, AuthError> {
        let site = self.site;
        let sealer = self.sealer.clone();
        let who = who.as_admin();
        self.run(move |db| {
            let on = match board {
                None => None,
                Some(board) => match dashboard_name(db, site, board)? {
                    None => return Ok(None),
                    Some(name) => Some((board, name)),
                },
            };
            let Some(saved) = query_graphs::save(db, &graph, now)? else {
                return Ok(None);
            };
            let title = graph.name.trim().to_string();
            let change = words::query_graph_saved(&title, saved.narrowed);
            record_admin_change(
                db,
                now,
                &who,
                Event::SettingChanged,
                words::QUERY_GRAPH,
                Some(("", change.as_str())),
                from,
            )?;
            if let Some((board, name)) = on {
                let form = TileForm {
                    kind: TileKind::Graph,
                    title: title.clone(),
                    address: String::new(),
                    body: String::new(),
                    width: 3,
                    height: MAX_HEIGHT,
                    access: TileAccess::Narrower(Access::Admins),
                    widget: None,
                    machine: None,
                };
                let by = Writing {
                    site,
                    sealer: &sealer,
                    who: &who,
                    from,
                    now,
                };
                let new = NewTile {
                    dashboard: board,
                    name: &name,
                    form: &form,
                    after: None,
                    square: false,
                    fit: false,
                };
                let tile = insert_tile(db, &by, &new)?;
                crate::boards::store::write_item(
                    db,
                    tile.get(),
                    &title,
                    &graph::item_of(saved.id, graph.span),
                )?;
            }
            Ok(Some(saved))
        })
        .await
    }

    /// Removes a graph of the Graphs page.
    pub async fn remove_query_graph(
        &self,
        who: &TwoStepAdminSession,
        id: i64,
        from: IpAddr,
        now: i64,
    ) -> Result<(), AuthError> {
        let who = who.as_admin();
        self.run(move |db| {
            if let Some(name) = query_graphs::remove(db, id)? {
                record_admin_change(
                    db,
                    now,
                    &who,
                    Event::SettingChanged,
                    words::QUERY_GRAPH,
                    Some((name.as_str(), "")),
                    from,
                )?;
            }
            Ok(())
        })
        .await
    }

    /// An item's settings (step 48): its board, kind, title and options.
    pub async fn item_settings(
        &self,
        _who: &AdminSession,
        tile: TileId,
    ) -> Result<Option<(DashboardId, String, String, serde_json::Value)>, AuthError> {
        let site = self.site;
        self.read(move |db| {
            Ok(crate::boards::store::read_item(db, site, tile.get())?.map(
                |(board, kind, title, options)| (DashboardId::new(board), kind, title, options),
            ))
        })
        .await
    }

    /// Every reading of every host and app, for a graph item's settings.
    pub async fn graph_choices(
        &self,
        _who: &AdminSession,
    ) -> Result<Vec<(String, String)>, AuthError> {
        self.read(graph::choices).await
    }

    /// Saves an item's title and options, checked against its kind.
    /// `Ok(Ok(None))` when the item is gone.
    pub async fn save_item_settings(
        &self,
        who: &AdminSession,
        tile: TileId,
        form: ItemForm,
        from: IpAddr,
        now: i64,
    ) -> Result<Result<Option<DashboardId>, Vec<crate::boards::widgets::OptionRefused>>, AuthError>
    {
        let who = who.clone();
        let site = self.site;
        self.run(move |db| {
            let Some((board, kind, _, stored)) =
                crate::boards::store::read_item(db, site, tile.get())?
            else {
                return Ok(Ok(None));
            };
            let name = board_name(db, site, DashboardId::new(board))?.unwrap_or_default();
            let Some(definition) = crate::boards::widgets::definition(&kind) else {
                return Ok(Ok(None));
            };
            let options = match crate::boards::widgets::clean_options(definition, &form.options) {
                Ok(options) => options,
                Err(refused) => return Ok(Err(refused)),
            };
            use crate::boards::reads::{self, NewChoice};
            let before = stored.as_object().cloned().unwrap_or_default();
            let ids = reads::chosen(&before);
            let mut private = false;
            for checked in [
                reads::check_new(db, definition, &options, &ids, form.two_step)?,
                reads::check_new_graphs(definition, &options, &before, form.two_step),
            ] {
                match checked {
                    NewChoice::Refused(refused) => return Ok(Err(vec![refused])),
                    NewChoice::Fine { private: one } => private |= one,
                }
            }
            let title: String = form.title.trim().chars().take(MAX_NAME_CHARS).collect();
            // Step 9's kinds keep their title required on the old form; an
            // empty one here keeps the old title rather than blanking it.
            let title = if title.is_empty() {
                crate::boards::store::read_item(db, site, tile.get())?
                    .map_or_else(String::new, |(_, _, old, _)| old)
            } else {
                title
            };
            if !crate::boards::store::write_item(db, tile.get(), &title, &options)? {
                return Ok(Ok(None));
            }
            // As for a new widget (step 13): what a private app says is the
            // admins' unless one of them says otherwise afterwards.
            if private {
                keep_to_admins(db, tile)?;
            }
            let change = format!("changed the settings of {title}");
            record_admin_change(
                db,
                now,
                &who,
                Event::DashboardChanged,
                &name,
                Some(("", change.as_str())),
                from,
            )?;
            Ok(Ok(Some(DashboardId::new(board))))
        })
        .await
    }

    /// Ticks (or unticks) a notebook's task box. `None` when the words have
    /// changed since, the note doesn't allow it, or it is gone. Returns its
    /// board.
    pub async fn tick_task(
        &self,
        who: &AdminSession,
        tile: TileId,
        task: usize,
        seen: String,
        from: IpAddr,
        now: i64,
    ) -> Result<Option<DashboardId>, AuthError> {
        let who = who.clone();
        let site = self.site;
        self.run(move |db| {
            let Some((board, title)) =
                crate::boards::store::tick_task(db, site, tile.get(), task, &seen)?
            else {
                return Ok(None);
            };
            let board = DashboardId::new(board);
            let name = board_name(db, site, board)?.unwrap_or_default();
            let change = format!("ticked a box in {title}");
            record_admin_change(
                db,
                now,
                &who,
                Event::DashboardChanged,
                &name,
                Some(("", change.as_str())),
                from,
            )?;
            Ok(Some(board))
        })
        .await
    }

    /// A board's name and look (step 48, 64d), for its settings page.
    pub async fn board_look(
        &self,
        _who: &AdminSession,
        id: DashboardId,
    ) -> Result<Option<(String, crate::boards::look::BoardLook)>, AuthError> {
        let site = self.site;
        self.read(move |db| {
            let Some(name) = board_name(db, site, id)? else {
                return Ok(None);
            };
            Ok(crate::boards::look::read(db, id.get())?.map(|look| (name, look)))
        })
        .await
    }

    /// Saves a board's look; `Ok(Ok(false))` when the board is gone.
    pub async fn save_board_look(
        &self,
        who: &AdminSession,
        id: DashboardId,
        look: crate::boards::look::BoardLook,
        from: IpAddr,
        now: i64,
    ) -> Result<Result<bool, Vec<crate::boards::look::LookRefused>>, AuthError> {
        let look = match crate::boards::look::check(&look) {
            Ok(look) => look,
            Err(refused) => return Ok(Err(refused)),
        };
        let who = who.clone();
        let site = self.site;
        self.run(move |db| {
            let Some(name) = board_name(db, site, id)? else {
                return Ok(Ok(false));
            };
            if !crate::boards::look::write(db, id.get(), &look)? {
                return Ok(Ok(false));
            }
            record_admin_change(
                db,
                now,
                &who,
                Event::DashboardChanged,
                &name,
                Some(("", "changed the board's look")),
                from,
            )?;
            Ok(Ok(true))
        })
        .await
    }

    /// Keeps or (with `None`) removes a board's background picture. `false`:
    /// the board is gone, had none, or it isn't a picture a board can have.
    pub async fn save_board_picture(
        &self,
        who: &AdminSession,
        id: DashboardId,
        picture: Option<Vec<u8>>,
        from: IpAddr,
        now: i64,
    ) -> Result<bool, AuthError> {
        use crate::boards::pictures;
        let who = who.clone();
        let site = self.site;
        self.run(move |db| {
            let Some(name) = board_name(db, site, id)? else {
                return Ok(false);
            };
            let (changed, change) = match &picture {
                Some(bytes) => (
                    pictures::write(db, id.get(), bytes)?,
                    "changed the board's background picture",
                ),
                None => (
                    pictures::remove(db, id.get())?,
                    "removed the board's background picture",
                ),
            };
            if changed {
                record_admin_change(
                    db,
                    now,
                    &who,
                    Event::DashboardChanged,
                    &name,
                    Some(("", change)),
                    from,
                )?;
            }
            Ok(changed)
        })
        .await
    }

    /// A board's background picture, for a viewer who may see the board.
    pub async fn board_picture(
        &self,
        id: DashboardId,
        viewer: &Viewer,
        at_home: bool,
    ) -> Result<Option<crate::boards::pictures::Picture>, AuthError> {
        let viewer = viewer.clone();
        let site = self.site;
        self.read(move |db| {
            let may = read_dashboards(db, site, Some(id), false)?
                .first()
                .is_some_and(|dashboard| may_see_dashboard(dashboard, &viewer, at_home));
            if may {
                crate::boards::pictures::read(db, id.get())
            } else {
                Ok(None)
            }
        })
        .await
    }

    /// Every app boards can show (step 48, 64c), for the Apps page.
    pub async fn board_apps(
        &self,
        _who: &AdminSession,
    ) -> Result<Vec<crate::boards::apps::BoardApp>, AuthError> {
        let site = self.site;
        self.read(move |db| crate::boards::apps::list(db, site))
            .await
    }

    /// The apps an item may show: those on its board's site (step 48b).
    pub async fn board_apps_for_item(
        &self,
        _who: &AdminSession,
        tile: TileId,
    ) -> Result<Vec<crate::boards::apps::BoardApp>, AuthError> {
        self.read(move |db| {
            let site: Option<HubSiteId> = db
                .query_row(
                    "SELECT d.hub_site_id FROM tiles t JOIN dashboards d ON d.id = t.dashboard_id
                     WHERE t.id = ?1",
                    [tile.get()],
                    |row| Ok(HubSiteId(row.get(0)?)),
                )
                .optional()?;
            match site {
                Some(site) => crate::boards::apps::list(db, site),
                None => Ok(Vec::new()),
            }
        })
        .await
    }

    /// Adds an app (`id` none) or changes one; `Ok(Ok(None))` when the app
    /// to change is gone.
    pub async fn save_board_app(
        &self,
        who: &AdminSession,
        id: Option<i64>,
        form: crate::boards::apps::AppForm,
        from: IpAddr,
        now: i64,
    ) -> Result<Result<Option<i64>, Vec<crate::boards::apps::AppRefused>>, AuthError> {
        let form = match crate::boards::apps::check_form(&form) {
            Ok(form) => form,
            Err(refused) => return Ok(Err(refused)),
        };
        let who = who.clone();
        let site = self.site;
        self.run(move |db| {
            let saved = crate::boards::apps::save(db, site, id, &form)?;
            if saved.is_some() {
                let change = if id.is_some() {
                    "changed the app"
                } else {
                    "added the app"
                };
                record_admin_change(
                    db,
                    now,
                    &who,
                    Event::DashboardChanged,
                    &form.name,
                    Some(("", change)),
                    from,
                )?;
            }
            Ok(Ok(saved))
        })
        .await
    }

    /// Saves a reviewed Uptime Kuma import (#486) in one transaction, into
    /// this site's app list, planning it again against what exists now (see
    /// [`crate::uptime::kuma::apply`]), and logs it.
    pub async fn import_kuma(
        &self,
        who: &crate::auth::TwoStepAdminSession,
        checks: Vec<crate::uptime::kuma::KumaCheck>,
        reviewed: Vec<crate::uptime::kuma::Planned>,
        forbidden: std::collections::HashSet<(String, u16)>,
        from: IpAddr,
        now: i64,
    ) -> Result<crate::uptime::kuma::Made, AuthError> {
        let who = who.as_admin();
        let site = self.site;
        self.run(move |db| {
            let made = crate::uptime::kuma::apply(db, &checks, &reviewed, &forbidden, site, now)?;
            // The import looks for these itself, as soon as they are saved.
            for (app, _, _) in &made.apps {
                crate::icons::queue::skip(db, *app)?;
            }
            if !made.apps.is_empty() || !made.checks.is_empty() {
                record_admin_change(
                    db,
                    now,
                    &who,
                    Event::SettingChanged,
                    crate::uptime::probes::LOG_SUBJECT,
                    Some(("", &made.log_entry())),
                    from,
                )?;
            }
            Ok(made)
        })
        .await
    }

    /// Gives an app of this site an icon that Bottleship has (#486: the
    /// import's matched icons), only where it has none: the search for one
    /// runs behind the page (#673), and never replaces what an admin chose
    /// meanwhile. `false` if nothing was written.
    pub async fn set_board_app_icon(
        &self,
        _who: &AdminSession,
        id: i64,
        icon: &str,
    ) -> Result<bool, AuthError> {
        let Some(icon) = crate::sidebar::Icon::parse(icon).map(|icon| icon.word()) else {
            return Ok(false);
        };
        let site = self.site;
        self.run(move |db| {
            if !crate::sidebar::icon_exists(db, &icon)? {
                return Ok(false);
            }
            let changed = db.execute(
                "UPDATE board_apps SET icon = ?1
                  WHERE id = ?2 AND hub_site_id = ?3 AND icon IS NULL",
                rusqlite::params![icon, id, site],
            )?;
            Ok(changed == 1)
        })
        .await
    }

    /// Removes an app; `false` when it was already gone.
    pub async fn remove_board_app(
        &self,
        who: &AdminSession,
        id: i64,
        from: IpAddr,
        now: i64,
    ) -> Result<bool, AuthError> {
        let who = who.clone();
        let site = self.site;
        self.run(move |db| {
            let Some(name) = crate::boards::apps::remove(db, site, id)? else {
                return Ok(false);
            };
            record_admin_change(
                db,
                now,
                &who,
                Event::DashboardChanged,
                &name,
                Some(("", "removed the app")),
                from,
            )?;
            Ok(true)
        })
        .await
    }

    /// A board's layouts, tabs, containers and places (step 48, 64a). Only
    /// for drawing a board the viewer was already allowed to see by
    /// [`Self::view`]: it holds no item contents, and the page and the
    /// stylesheet keep only the items `view` returned.
    pub async fn shape(&self, id: DashboardId) -> Result<crate::boards::shape::Shape, AuthError> {
        self.read(move |db| crate::boards::shape::read_shape(db, id.get()))
            .await
    }

    /// A tile's kept numbers (step 49b): the last 24 hours of readings and
    /// the daily summaries of each, or `None` if the tile doesn't exist or
    /// this viewer may not see it (the two look the same). Every page that
    /// shows a history reads it here, so it gets the tile's own checks.
    pub async fn tile_history(
        &self,
        viewer: &Viewer,
        at_home: bool,
        tile: TileId,
        now: i64,
    ) -> Result<Option<TileHistory>, AuthError> {
        let site = self.site;
        let viewer = viewer.clone();
        self.read(move |db| {
            let Some((dashboard, _)) = tile_dashboard(db, site, tile)? else {
                return Ok(None);
            };
            let Some(board) = read_dashboards(db, site, Some(dashboard), true)?
                .into_iter()
                .next()
            else {
                return Ok(None);
            };
            if !may_see_dashboard(&board, &viewer, at_home) {
                return Ok(None);
            }
            let Some(found) = board.tiles.iter().find(|found| found.id == tile) else {
                return Ok(None);
            };
            if !may_see_tile(found, &viewer) {
                return Ok(None);
            }
            let mut numbers = Vec::new();
            for series in crate::history::series(db, tile.get())? {
                let day = crate::history::readings(db, series.id, now - 24 * 60 * 60)?;
                let days = crate::history::days(db, series.id)?;
                let rules = crate::history::rules::rules(db, series.id)?;
                numbers.push(crate::history::NumberHistory {
                    series,
                    rules,
                    day,
                    days,
                });
            }
            Ok(Some(TileHistory {
                // Anything narrower than everyone who signs in (step 49c:
                // the rule form says its alerts tell every place).
                private: !matches!(found.access, TileAccess::Same)
                    || !matches!(board.access, Access::Everyone | Access::SignedIn),
                full: crate::history::full(db)?,
                dashboard: board.id,
                dashboard_name: board.name.clone(),
                title: found.title.clone(),
                numbers,
            }))
        })
        .await
    }

    // ----- for admins -----------------------------------------------------

    /// Every dashboard, without tiles, for the admin's list.
    pub async fn all(&self, _who: &AdminSession) -> Result<Vec<Dashboard>, AuthError> {
        let site = self.site;
        self.read(move |db| read_dashboards(db, site, None, false))
            .await
    }

    /// One dashboard with every tile, for the editing page.
    pub async fn get(
        &self,
        _who: &AdminSession,
        id: DashboardId,
    ) -> Result<Option<Dashboard>, AuthError> {
        let site = self.site;
        self.read(move |db| {
            Ok(read_dashboards(db, site, Some(id), true)?
                .into_iter()
                .next())
        })
        .await
    }

    /// Adds a dashboard, for admins only until the admin says otherwise.
    pub async fn add(
        &self,
        who: &AdminSession,
        name: &str,
        from: IpAddr,
        now: i64,
    ) -> Result<Result<DashboardId, NameRefused>, AuthError> {
        let site = self.site;
        let name = match check_name(name) {
            Ok(name) => name,
            Err(refused) => return Ok(Err(refused)),
        };
        let who = who.clone();
        let sealer = self.sealer.clone();
        self.run(move |db| {
            let by = Writing {
                site,
                sealer: &sealer,
                who: &who,
                from,
                now,
            };
            Ok(Ok(insert_dashboard(db, &by, &name)?))
        })
        .await
    }

    /// Renames a dashboard and sets who may see it. Returns `Ok(false)` if
    /// it is gone.
    pub async fn save(
        &self,
        who: &AdminSession,
        id: DashboardId,
        form: DashboardForm,
        from: IpAddr,
        now: i64,
    ) -> Result<Result<bool, SaveRefused>, AuthError> {
        let site = self.site;
        let DashboardForm {
            name,
            access,
            home_only,
        } = form;
        let name = match check_name(&name) {
            Ok(name) => name,
            Err(refused) => return Ok(Err(SaveRefused::Name(refused))),
        };
        let who = who.clone();
        self.run(move |db| {
            let Some(before) = read_dashboards(db, site, Some(id), false)?
                .into_iter()
                .next()
            else {
                return Ok(Ok(false));
            };
            // The rank rule (step 45e): a tile's audience is also its
            // dashboard's, so a Co-Admin changing who sees the dashboard
            // (other than to admins only) must not change who sees the
            // Admin's machine. Any change counts, not only a wider one:
            // simpler to check, and it fails safe.
            let changes_audience = access != before.access || (before.home_only && !home_only);
            if changes_audience
                && access.visibility() != Visibility::Groups(Vec::new())
                && crate::auth::co_admin_name(db, who.account_id())?.is_some()
                && let Some(title) = admins_machine_tile(db, id)?
            {
                return Ok(Err(SaveRefused::AdminsMachineTile(title)));
            }
            db.prepare(
                "UPDATE dashboards SET name = ?1, visibility = ?2, min_rank = ?3, home_only = ?4
                 WHERE id = ?5 AND hub_site_id = ?6",
            )?
            .execute((
                &name,
                access.word(),
                access.min_rank_word(),
                i64::from(home_only),
                id.get(),
                site,
            ))?;
            write_groups(db, "dashboard_groups", "dashboard_id", id.get(), &access)?;
            let after = read_dashboards(db, site, Some(id), false)?
                .into_iter()
                .next();
            if let Some(after) = after {
                let (old, new) = (describe(db, &before)?, describe(db, &after)?);
                if old != new {
                    let change = Some((old.as_str(), new.as_str()));
                    record_admin_change(
                        db,
                        now,
                        &who,
                        Event::DashboardChanged,
                        &name,
                        change,
                        from,
                    )?;
                }
            }
            Ok(Ok(true))
        })
        .await
    }

    /// Deletes a dashboard and its tiles. Returns false if it was gone.
    pub async fn delete(
        &self,
        who: &AdminSession,
        id: DashboardId,
        from: IpAddr,
        now: i64,
    ) -> Result<bool, AuthError> {
        let site = self.site;
        let who = who.clone();
        self.run(move |db| {
            let name: Option<String> = db
                .prepare("SELECT name FROM dashboards WHERE id = ?1 AND hub_site_id = ?2")?
                .query_row((id.get(), site), |row| row.get(0))
                .optional()?;
            let Some(name) = name else {
                return Ok(false);
            };
            // Also for one made before numbers were kept.
            crate::boards::keep_number(db, id.get())?;
            db.prepare("DELETE FROM dashboards WHERE id = ?1 AND hub_site_id = ?2")?
                .execute((id.get(), site))?;
            record_admin_change(db, now, &who, Event::DashboardDeleted, &name, None, from)?;
            Ok(true)
        })
        .await
    }

    /// Adds a tile at the end of a dashboard. `Ok(Ok(None))` if the
    /// dashboard is gone.
    pub async fn add_tile(
        &self,
        who: &AdminSession,
        dashboard: DashboardId,
        form: TileForm,
        two_step: bool,
        from: IpAddr,
        now: i64,
    ) -> Result<Result<Option<TileId>, Vec<TileRefused>>, AuthError> {
        let site = self.site;
        // A height of 0 is the form's "Automatic"; the check makes it 1.
        let fit = form.height == 0;
        let form = match check_tile(&form) {
            Ok(form) => form,
            Err(refused) => return Ok(Err(refused)),
        };
        if form.widget.is_some() && !two_step {
            return Ok(Err(vec![TileRefused::WidgetNeedsTwoStep]));
        }
        if let Some(refused) = forbidden_addresses(&form).await {
            return Ok(Err(vec![refused]));
        }
        let who = who.clone();
        let sealer = self.sealer.clone();
        self.run(move |db| {
            if let Some(refused) = rules_in_the_database(db, &who, &form)? {
                return Ok(Err(vec![refused]));
            }
            let Some(name) = dashboard_name(db, site, dashboard)? else {
                return Ok(Ok(None));
            };
            let by = Writing {
                site,
                sealer: &sealer,
                who: &who,
                from,
                now,
            };
            let new = NewTile {
                dashboard,
                name: &name,
                form: &form,
                after: None,
                square: false,
                fit,
            };
            Ok(Ok(Some(insert_tile(db, &by, &new)?)))
        })
        .await
    }

    /// Adds an import's tiles in one transaction, with no network: all of
    /// them or, on any problem, nothing. Each group's heading goes in above
    /// the first of its tiles, and tiles without one go in first, so none
    /// lands under another group's heading.
    pub async fn import_tiles(
        &self,
        who: &AdminSession,
        into: ImportInto,
        mut tiles: Vec<ImportTile>,
        from: IpAddr,
        now: i64,
    ) -> Result<Result<Imported, ImportRefused>, AuthError> {
        let every_one_importable = tiles.iter().all(|item| {
            importable(&item.tile.form)
                && item
                    .heading
                    .as_ref()
                    .is_none_or(|heading| importable(&heading.form))
        });
        if !every_one_importable {
            return Ok(Err(ImportRefused::NotImportable));
        }
        let into = match into {
            ImportInto::New(name) => match check_name(&name) {
                Ok(name) => ImportInto::New(name),
                Err(refused) => return Ok(Err(ImportRefused::Name(refused))),
            },
            existing => existing,
        };
        // Stable: otherwise in the order given.
        tiles.sort_by_key(|item| item.heading.is_some());
        let site = self.site;
        let who = who.clone();
        let sealer = self.sealer.clone();
        self.run(move |db| {
            let by = Writing {
                site,
                sealer: &sealer,
                who: &who,
                from,
                now,
            };
            let (id, name) = match into {
                // This site's only: another site's number is a missing one.
                ImportInto::Existing(id) => match dashboard_name(db, site, id)? {
                    Some(name) => (id, name),
                    None => return Ok(Err(ImportRefused::DashboardGone)),
                },
                ImportInto::New(name) => {
                    if tiles.is_empty() {
                        return Ok(Ok(Imported {
                            dashboard: None,
                            added: 0,
                        }));
                    }
                    (insert_dashboard(db, &by, &name)?, name)
                }
            };
            let mut under: Option<&str> = None;
            let mut heading_tile: Option<TileId> = None;
            for item in &tiles {
                if let Some(heading) = &item.heading
                    && under != Some(heading.form.title.as_str())
                {
                    let new = NewTile {
                        dashboard: id,
                        name: &name,
                        form: &heading.form,
                        after: heading_tile,
                        square: false,
                        fit: false,
                    };
                    heading_tile = Some(insert_tile(db, &by, &new)?);
                    under = Some(&heading.form.title);
                }
                let new = NewTile {
                    dashboard: id,
                    name: &name,
                    form: &item.tile.form,
                    after: heading_tile,
                    square: true,
                    fit: false,
                };
                let tile = insert_tile(db, &by, &new)?;
                // The review chose its icon, or none.
                crate::icons::queue::skip_tile(db, tile.get())?;
                if item.letter {
                    crate::boards::apps::clear_icon(db, tile.get())?;
                }
                if let Some(word) = &item.icon
                    && crate::sidebar::icon_exists(db, word)?
                {
                    db.execute(
                        "UPDATE tiles SET icon = ?1 WHERE id = ?2",
                        (word, tile.get()),
                    )?;
                    crate::boards::apps::sync_from_tile(db, tile.get())?;
                }
            }
            Ok(Ok(Imported {
                added: tiles.len(),
                dashboard: Some((id, name)),
            }))
        })
        .await
    }

    /// Changes a tile. Returns its dashboard, or `None` if it is gone.
    pub async fn save_tile(
        &self,
        who: &AdminSession,
        tile: TileId,
        form: TileForm,
        two_step: bool,
        from: IpAddr,
        now: i64,
    ) -> Result<Result<Option<DashboardId>, Vec<TileRefused>>, AuthError> {
        let site = self.site;
        let form = match check_tile(&form) {
            Ok(form) => form,
            Err(refused) => return Ok(Err(refused)),
        };
        if let Some(refused) = forbidden_addresses(&form).await {
            return Ok(Err(vec![refused]));
        }
        let who = who.clone();
        let sealer = self.sealer.clone();
        self.run(move |db| {
            let Some((dashboard, name)) = tile_dashboard(db, site, tile)? else {
                return Ok(Ok(None));
            };
            if let Some(machine) = &form.machine {
                // Saving a machine tile as it already is, or narrower, gives
                // nobody anything new: a Co-Admin may rename a tile the
                // Admin made wide, but not widen it, nor point it at
                // another machine of the Admin's.
                let (saved_machine, saved_access) = stored_machine_tile(db, tile)?;
                let unchanged = saved_machine.as_deref() == Some(machine.as_str())
                    && (form.access == saved_access || admins_only(&form.access));
                let refused = machine_refused(db, &who, machine, &form.access)?;
                if let Some(refused) = refused
                    && !(unchanged && refused == TileRefused::MachineHigherRank)
                {
                    return Ok(Err(vec![refused]));
                }
            }
            if let Some(widget) = &form.widget {
                let saved: Option<(String, String, bool)> = db
                    .prepare(
                        "SELECT service, fetch_from, secret IS NOT NULL OR EXISTS (
                             SELECT 1 FROM app_connections c WHERE c.id = widgets.connection_id
                                 AND c.secret IS NOT NULL AND c.secret_for = widgets.fetch_from)
                         FROM widgets WHERE tile_id = ?1",
                    )?
                    .query_row([tile.get()], |row| {
                        Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                    })
                    .optional()?;
                // A picked connection is checked here, on the server (#651).
                if !picked_fits(db, widget)? {
                    return Ok(Err(vec![TileRefused::ConnectionOtherApp]));
                }
                // Picking the connection the tile already reads through
                // changes nothing; picking another one is a move, as much
                // as another address is.
                let own: Option<i64> = db
                    .prepare("SELECT connection_id FROM widgets WHERE tile_id = ?1")?
                    .query_row([tile.get()], |row| row.get(0))
                    .optional()?
                    .flatten();
                let repicked = widget.connection.is_some() && widget.connection != own;
                // A new widget, another app, address or connection, or a new
                // key: only with two-factor (as Apps), so a stolen password
                // alone can't point Bottleship, or a key, somewhere new.
                let changes_widget = widget.secret != SecretChange::Keep
                    || repicked
                    || saved.as_ref().is_none_or(|(service, fetch_from, _)| {
                        widget.service.as_ref().map(Service::key) != Some(service.as_str())
                            || widget.fetch_from != *fetch_from
                    });
                if changes_widget && !two_step {
                    return Ok(Err(vec![TileRefused::WidgetNeedsTwoStep]));
                }
                // A changed app must be available and on (review, 2026-11-18).
                let new_app = saved.as_ref().is_none_or(|(service, _, _)| {
                    widget.service.as_ref().map(Service::key) != Some(service.as_str())
                });
                if new_app
                    && let Some(service) = &widget.service
                    && crate::integrations::registry::find(db, service.key())?.is_none()
                {
                    return Ok(Err(vec![TileRefused::ServiceMissing]));
                }
                if let Some(service) = &widget.service
                    && let SecretChange::Set(secret) = &widget.secret
                    && !key_fits(db, service, secret)?
                {
                    return Ok(Err(vec![TileRefused::SecretOdd]));
                }
                if let Some(service) = &widget.service
                    && matches!(widget.secret, SecretChange::Set(_))
                    && crate::connections::shared_with_others(
                        db,
                        tile.get(),
                        service,
                        &widget.fetch_from,
                        widget.connection,
                    )?
                {
                    return Ok(Err(vec![TileRefused::SharedConnectionKey]));
                }
                if widget.secret == SecretChange::Keep {
                    let (has_key, moved) = match &saved {
                        None => (false, false),
                        Some((service, fetch_from, has_key)) => (
                            *has_key,
                            repicked
                                || widget.service.as_ref().map(Service::key)
                                    != Some(service.as_str())
                                || widget.fetch_from != *fetch_from,
                        ),
                    };
                    // A saved key is only ever sent where it was typed for:
                    // pointing the widget at another app or address asks
                    // for the key again, so no admin can send someone
                    // else's key to a machine of their choosing.
                    // Moving to an app whose connection has its own key is
                    // fine: that key was typed for that address.
                    let there = match &widget.service {
                        Some(service) => {
                            connection_has_key(db, service, &widget.fetch_from, widget.connection)?
                        }
                        None => false,
                    };
                    if has_key && moved && !there {
                        return Ok(Err(vec![TileRefused::SecretNeededAgain]));
                    }
                    let needed = match &widget.service {
                        Some(service) => needs_key(db, service)?,
                        None => false,
                    };
                    if needed && !(has_key && !moved) && !there {
                        return Ok(Err(vec![TileRefused::SecretMissing]));
                    }
                }
            }
            // The kind stays what it was: changing it would leave an app's
            // address on a note, say. Delete and add instead.
            db.prepare(
                "UPDATE tiles SET title = ?1, address = ?2, body = ?3, width = ?4, height = ?5,
                    up = CASE WHEN address = ?2 THEN up ELSE NULL END,
                    machine_id = CASE WHEN kind = 'machine' THEN ?7 ELSE machine_id END
                 WHERE id = ?6",
            )?
            .execute((
                &form.title,
                &form.address,
                &form.body,
                form.width,
                form.height,
                tile.get(),
                &form.machine,
            ))?;
            crate::boards::apps::sync_from_tile(db, tile.get())?;
            write_tile_access(db, tile, &form.access)?;
            if let Some(widget) = &form.widget {
                write_widget(db, &sealer, tile, widget)?;
            }
            let change = format!("changed a tile: {}", form.title);
            record_admin_change(
                db,
                now,
                &who,
                Event::DashboardChanged,
                &name,
                Some(("", change.as_str())),
                from,
            )?;
            Ok(Ok(Some(dashboard)))
        })
        .await
    }

    /// Deletes a tile. Returns its dashboard, or `None` if it was gone.
    pub async fn delete_tile(
        &self,
        who: &AdminSession,
        tile: TileId,
        from: IpAddr,
        now: i64,
    ) -> Result<Option<DashboardId>, AuthError> {
        let site = self.site;
        let who = who.clone();
        self.run(move |db| {
            let Some((dashboard, name)) = tile_dashboard(db, site, tile)? else {
                return Ok(None);
            };
            let title: String = db
                .prepare("SELECT title FROM tiles WHERE id = ?1")?
                .query_row([tile.get()], |row| row.get(0))?;
            db.prepare("DELETE FROM tiles WHERE id = ?1")?
                .execute([tile.get()])?;
            let change = format!("deleted a tile: {title}");
            record_admin_change(
                db,
                now,
                &who,
                Event::DashboardChanged,
                &name,
                Some(("", change.as_str())),
                from,
            )?;
            Ok(Some(dashboard))
        })
        .await
    }

    /// Moves a tile one place earlier or later. Returns its dashboard.
    /// Moving and resizing aren't logged: they change nobody's access.
    pub async fn move_tile(
        &self,
        _who: &AdminSession,
        tile: TileId,
        direction: Direction,
    ) -> Result<Option<DashboardId>, AuthError> {
        let site = self.site;
        self.run(move |db| {
            let Some((dashboard, _)) = tile_dashboard(db, site, tile)? else {
                return Ok(None);
            };
            let mut order = tile_order(db, dashboard)?;
            if let Some(at) = order.iter().position(|id| *id == tile) {
                let to = match direction {
                    Direction::Earlier => at.checked_sub(1),
                    Direction::Later => (at + 1 < order.len()).then_some(at + 1),
                };
                if let Some(to) = to {
                    order.swap(at, to);
                    write_order(db, &order)?;
                }
            }
            Ok(Some(dashboard))
        })
        .await
    }

    /// Puts a dashboard's tiles in this order (from dragging). Tiles not in
    /// the list keep their order after those that are; numbers that aren't
    /// this dashboard's tiles are ignored. Returns false if it is gone.
    pub async fn arrange(
        &self,
        _who: &AdminSession,
        dashboard: DashboardId,
        wanted: Vec<TileId>,
    ) -> Result<bool, AuthError> {
        let site = self.site;
        self.run(move |db| {
            if dashboard_name(db, site, dashboard)?.is_none() {
                return Ok(false);
            }
            let current = tile_order(db, dashboard)?;
            let mut order: Vec<TileId> = Vec::with_capacity(current.len());
            for tile in wanted {
                if current.contains(&tile) && !order.contains(&tile) {
                    order.push(tile);
                }
            }
            for tile in current {
                if !order.contains(&tile) {
                    order.push(tile);
                }
            }
            write_order(db, &order)?;
            Ok(true)
        })
        .await
    }

    /// Sets a tile's size, kept within the grid. Returns its dashboard.
    pub async fn resize_tile(
        &self,
        _who: &AdminSession,
        tile: TileId,
        width: u8,
        height: u8,
    ) -> Result<Option<DashboardId>, AuthError> {
        let site = self.site;
        self.run(move |db| {
            let Some((dashboard, _)) = tile_dashboard(db, site, tile)? else {
                return Ok(None);
            };
            db.prepare("UPDATE tiles SET width = ?1, height = ?2 WHERE id = ?3")?
                .execute((
                    width.clamp(1, MAX_WIDTH),
                    height.clamp(1, MAX_HEIGHT),
                    tile.get(),
                ))?;
            Ok(Some(dashboard))
        })
        .await
    }

    /// Which dashboard a tile is on, and its title (for the icon picker).
    pub async fn tile_title(
        &self,
        _who: &AdminSession,
        tile: TileId,
    ) -> Result<Option<(DashboardId, String, TileKind)>, AuthError> {
        let site = self.site;
        self.read(move |db| {
            let found: Option<(i64, String, String)> = db
                .prepare(
                    "SELECT tiles.dashboard_id, tiles.title, tiles.kind FROM tiles
                     JOIN dashboards d ON d.id = tiles.dashboard_id
                     WHERE tiles.id = ?1 AND d.hub_site_id = ?2",
                )?
                .query_row((tile.get(), site), |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })
                .optional()?;
            Ok(found.and_then(|(dashboard, title, kind)| {
                TileKind::from_key(&kind).map(|kind| (DashboardId::new(dashboard), title, kind))
            }))
        })
        .await
    }

    /// Sets a tile's icon (`None` or empty: none). Refused when the icon
    /// isn't built in or kept, or the tile can't show one. Gives the tile's
    /// dashboard.
    pub async fn set_tile_icon(
        &self,
        _who: &AdminSession,
        tile: TileId,
        icon: Option<&str>,
    ) -> Result<Result<DashboardId, crate::sidebar::Refused>, AuthError> {
        self.put_tile_icon(tile, icon, false).await
    }

    /// An import's icon for a tile it made. An app that has one already keeps
    /// it, and the tile shows that one.
    pub async fn give_tile_icon(
        &self,
        _who: &AdminSession,
        tile: TileId,
        icon: &str,
    ) -> Result<Result<DashboardId, crate::sidebar::Refused>, AuthError> {
        self.put_tile_icon(tile, Some(icon), true).await
    }

    async fn put_tile_icon(
        &self,
        tile: TileId,
        icon: Option<&str>,
        only_if_bare: bool,
    ) -> Result<Result<DashboardId, crate::sidebar::Refused>, AuthError> {
        use crate::sidebar::{Icon, Refused};
        let icon = match icon.filter(|icon| !icon.is_empty()) {
            None => None,
            Some(text) => match Icon::parse(text) {
                Some(icon) => Some(icon.word()),
                None => return Ok(Err(Refused::Icon)),
            },
        };
        let site = self.site;
        self.run(move |db| {
            let found: Option<(i64, String)> = db
                .prepare(
                    "SELECT tiles.dashboard_id, tiles.kind FROM tiles
                     JOIN dashboards d ON d.id = tiles.dashboard_id
                     WHERE tiles.id = ?1 AND d.hub_site_id = ?2",
                )?
                .query_row((tile.get(), site), |row| Ok((row.get(0)?, row.get(1)?)))
                .optional()?;
            let Some((dashboard, kind)) = found.and_then(|(dashboard, kind)| {
                TileKind::from_key(&kind).map(|kind| (DashboardId::new(dashboard), kind))
            }) else {
                return Ok(Err(Refused::Missing));
            };
            if icon.is_some() && !kind.takes_icon() {
                return Ok(Err(Refused::Icon));
            }
            if let Some(word) = &icon
                && !crate::sidebar::icon_exists(db, word)?
            {
                return Ok(Err(Refused::Icon));
            }
            if only_if_bare && crate::boards::apps::tile_app_has_icon(db, tile.get())? {
                return Ok(Ok(dashboard));
            }
            db.execute(
                "UPDATE tiles SET icon = ?1 WHERE id = ?2",
                (&icon, tile.get()),
            )?;
            crate::boards::apps::sync_from_tile(db, tile.get())?;
            if icon.is_none() {
                crate::boards::apps::clear_icon(db, tile.get())?;
            }
            Ok(Ok(dashboard))
        })
        .await
    }

    /// Which dashboard a tile is on, and what kind it is.
    pub async fn tile_kind(
        &self,
        _who: &AdminSession,
        tile: TileId,
    ) -> Result<Option<(DashboardId, TileKind)>, AuthError> {
        let site = self.site;
        self.read(move |db| {
            let found: Option<(i64, String)> = db
                .prepare(
                    "SELECT tiles.dashboard_id, tiles.kind FROM tiles
                     JOIN dashboards d ON d.id = tiles.dashboard_id
                     WHERE tiles.id = ?1 AND d.hub_site_id = ?2",
                )?
                .query_row((tile.get(), site), |row| Ok((row.get(0)?, row.get(1)?)))
                .optional()?;
            Ok(found.and_then(|(dashboard, kind)| {
                TileKind::from_key(&kind).map(|kind| (DashboardId::new(dashboard), kind))
            }))
        })
        .await
    }

    // ----- for the up/down check ------------------------------------------

    // ----- for the widget fetcher ----------------------------------------

    /// Every widget, with its key opened, for [`crate::widgets::fetch_all`].
    pub async fn widget_jobs(&self) -> Result<Vec<WidgetJob>, AuthError> {
        let sealer = self.sealer.clone();
        self.run(move |db| {
            let rows: Vec<StoredWidget> = db
                .prepare(
                    "SELECT tile_id, service, fetch_from, secret, connection_id, fetched_at
                     FROM widgets ORDER BY tile_id",
                )?
                .query_map([], |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                    ))
                })?
                .collect::<rusqlite::Result<_>>()?;
            let available = crate::integrations::registry::available(db)?;
            let mut jobs = Vec::new();
            for (tile, service, fetch_from, sealed, connection, fetched_at) in rows {
                let Some(service) = Service::from_key(&service) else {
                    continue;
                };
                // Through the app's connection (step 29): its address, its
                // key (only if saved for that address) and its certificate.
                let (fetch_from, secret, trusted) = match connection {
                    Some(id) => match crate::connections::target(db, &sealer, id)? {
                        Some((target, secret)) => {
                            (target.address.to_string(), secret, target.trusted)
                        }
                        None => (fetch_from, Ok(None), None),
                    },
                    None => {
                        let secret = match sealed {
                            None => Ok(None),
                            Some(sealed) => sealer.open(tile, &sealed).map(Some).ok_or(()),
                        };
                        (fetch_from, secret, None)
                    }
                };
                // A connection of another kind is never read with this app's
                // integration (review, 2026-11-18): the tile says unavailable.
                let kind_matches = match connection {
                    None => true,
                    Some(id) => db
                        .prepare("SELECT kind FROM app_connections WHERE id = ?1")?
                        .query_row([id], |row| row.get::<_, String>(0))
                        .optional()?
                        .is_none_or(|kind| kind == service.key()),
                };
                let integration = available
                    .iter()
                    .filter(|_| kind_matches)
                    .find(|item| item.on && item.integration.key == service.key())
                    .map(|item| item.integration.clone());
                jobs.push(WidgetJob {
                    tile: TileId::new(tile),
                    service,
                    fetch_from,
                    secret,
                    trusted,
                    integration,
                    fetched_at,
                });
            }
            Ok(jobs)
        })
        .await
    }

    /// Records what [`crate::widgets::fetch_all`] found. A failed try keeps
    /// the last lines (shown as they were), with the problem noted.
    pub async fn record_widgets(
        &self,
        results: Vec<(Asked, Result<Vec<Line>, Problem>)>,
        now: i64,
    ) -> Result<(), AuthError> {
        let results = results
            .into_iter()
            .map(|(asked, result)| (asked, result.map(|lines| (lines, Default::default()))))
            .collect();
        self.record_reads(results, now).await
    }

    /// [`Self::record_widgets`], keeping the reads' numbers in the history
    /// (step 49b), only while the widget still reads that app at that
    /// address.
    pub async fn record_reads(
        &self,
        results: Vec<(Asked, Read)>,
        now: i64,
    ) -> Result<(), AuthError> {
        self.run(move |db| {
            let mut worked = db.prepare(
                "UPDATE widgets SET result = ?1, fetched_at = ?2, problem = NULL
                 WHERE tile_id = ?3 AND service = ?4 AND fetch_from = ?5",
            )?;
            let mut failed = db.prepare(
                // An integration switched off or gone also takes the last
                // lines off the tile (review, 2026-11-18).
                "UPDATE widgets SET problem = ?1, fetched_at = ?2,
                     result = CASE WHEN ?1 = 'unavailable' THEN NULL ELSE result END
                 WHERE tile_id = ?3 AND service = ?4 AND fetch_from = ?5",
            )?;
            for (asked, result) in results {
                let (tile, service) = (asked.tile.get(), asked.service.key());
                match result {
                    Ok((lines, kept)) => {
                        let changed = worked.execute((
                            crate::widgets::to_stored(&lines),
                            now,
                            tile,
                            service,
                            &asked.fetch_from,
                        ))?;
                        // Only while the widget still reads that app at
                        // that address (a fetch running while an admin
                        // changed it changes nothing). An empty file name:
                        // nothing known about numbers, so nothing changes.
                        if changed == 1 && !kept.file.is_empty() {
                            let source =
                                crate::history::source(service, &asked.fetch_from, &kept.file);
                            let place = crate::history::place(service, &asked.fetch_from);
                            // In a savepoint of its own: if keeping the
                            // numbers fails, all of it is undone and the
                            // tile's lines are still saved.
                            if let Err(error) = crate::history::record_apart(
                                db,
                                tile,
                                (&source, &place),
                                &kept.numbers,
                                now,
                            ) {
                                eprintln!("Bottleship couldn't keep a widget's numbers: {error}");
                            }
                        }
                        changed
                    }
                    Err(problem) => failed.execute((
                        problem.to_stored(),
                        now,
                        tile,
                        service,
                        &asked.fetch_from,
                    ))?,
                };
            }
            Ok(())
        })
        .await
    }
}

mod store;
pub use store::shows_own_alerts;
use store::*;

#[cfg(test)]
mod tests;

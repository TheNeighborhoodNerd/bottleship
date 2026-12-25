//! What each kind of board item is (step s64, 64b): its name, its default
//! size, its options, which integrations it reads and how often it
//! refreshes. The picker, the option forms and the save check are all made
//! from this one list, so they can't disagree.
//!
//! Options follow Homarr's for each widget (docs/plans/reference/
//! 2026-11-21-homarr-2.14-dissection.md, section 3), stored as a JSON object
//! with the same camelCase keys. Saving keeps only known keys, fills in
//! defaults and checks every value ([`clean_options`]): nothing a page sends
//! can put an unchecked value in the database.
//!
//! The six kinds from step 9 keep their keys (`app`, `link`, `note`,
//! `clock`, `widget`, `machine`) so converted boards work unchanged.

use serde_json::{Map, Value};

/// A clock's and a bookmark list's own title (Homarr's boards bring them):
/// with the card's title above, only asked for where one is in use.
pub fn second_title(key: &str, options: &Map<String, Value>) -> bool {
    let said = |key: &str| {
        options
            .get(key)
            .and_then(Value::as_str)
            .is_some_and(|title| !title.is_empty())
    };
    match key {
        "title" | "customTitle" => !said(key),
        "customTitleToggle" => !said("customTitle"),
        _ => false,
    }
}

/// What kind of value an option takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptionKind {
    /// On or off.
    Switch { default: bool },
    /// One line of text, at most `max` characters.
    Text { default: &'static str, max: usize },
    /// A whole number from `min` to `max`.
    Number { default: i64, min: i64, max: i64 },
    /// One of `choices`.
    Select {
        default: &'static str,
        choices: &'static [&'static str],
    },
    /// Up to `max_items` lines, each at most `max_len` characters.
    TextList { max_items: usize, max_len: usize },
    /// An IANA time zone name, or "" for the site's.
    TimeZone,
    /// Up to `max_items` of the shared apps, by number (step 48, 64c).
    Apps { max_items: usize },
    /// Up to `max_items` plain links, each `Name | http(s)://address`.
    Links { max_items: usize },
    /// Up to `max_items` dates to count down to, each `Name | 2027-01-31`,
    /// with a time (`2027-01-31 18:00`) and `| yearly` if wanted.
    Events { max_items: usize },
    /// Many lines of words, at most `max` characters.
    LongText { max: usize },
    /// Up to `max_items` app connections, by number, of the apps the kind
    /// reads. Whether they exist is checked where the database is at hand
    /// ([`super::reads::check_new`]).
    Connections { max_items: usize },
    /// Up to `max_items` host readings, each `<host id>:<what>` (#585).
    Readings { max_items: usize },
    /// One `http(s)://` address a frame may show, or "" for none yet.
    FrameAddress,
}

/// One option of a kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OptionSpec {
    /// The JSON key (Homarr's name for it).
    pub key: &'static str,
    /// What the option form calls it.
    pub label: &'static str,
    pub kind: OptionKind,
}

/// One kind of item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Definition {
    pub kind: &'static str,
    /// What the picker calls it, and one line on what it shows.
    pub name: &'static str,
    pub description: &'static str,
    /// Its size when first placed, in cells.
    pub width: u16,
    pub height: u16,
    pub options: &'static [OptionSpec],
    /// Integration keys (`integrations/<key>.json`) it can read. Empty: none.
    pub integrations: &'static [&'static str],
    /// Seconds between refreshes, or `None` for none (or a manual refresh).
    pub refresh: Option<u32>,
}

const fn switch(key: &'static str, label: &'static str, default: bool) -> OptionSpec {
    OptionSpec {
        key,
        label,
        kind: OptionKind::Switch { default },
    }
}

const fn select(
    key: &'static str,
    label: &'static str,
    default: &'static str,
    choices: &'static [&'static str],
) -> OptionSpec {
    OptionSpec {
        key,
        label,
        kind: OptionKind::Select { default, choices },
    }
}

const fn text(
    key: &'static str,
    label: &'static str,
    default: &'static str,
    max: usize,
) -> OptionSpec {
    OptionSpec {
        key,
        label,
        kind: OptionKind::Text { default, max },
    }
}

// The clock's time formats (H§3.1 clock), as shown to the admin.
use super::faces::TIME_FORMATS;

const CLOCK: &[OptionSpec] = &[
    switch("customTitleToggle", "Show a title of its own", false),
    text("customTitle", "Title", "", 64),
    switch("useCustomTimezone", "Use another time zone", false),
    OptionSpec {
        key: "timezone",
        label: "Time zone",
        kind: OptionKind::TimeZone,
    },
    switch("showDate", "Show the date", true),
    select("customTimeFormat", "Time format", "HH:mm", TIME_FORMATS),
    OptionSpec {
        key: "worldClockCities",
        label: "Other time zones (one per line, up to 6)",
        kind: OptionKind::TextList {
            max_items: 6,
            max_len: 64,
        },
    },
];

const APP: &[OptionSpec] = &[
    select(
        "openIn",
        "Opens in",
        "newTab",
        &["currentTab", "newTab", "newWindow"],
    ),
    switch("showTitle", "Show the name", true),
    select(
        "descriptionDisplayMode",
        "Description",
        "normal",
        &["normal", "tooltip", "hidden"],
    ),
    select(
        "layout",
        "Layout",
        "column",
        &["column", "column-reverse", "row", "row-reverse"],
    ),
    switch("pingEnabled", "Show its status", true),
];

const LINK: &[OptionSpec] = &[
    select(
        "openIn",
        "Opens in",
        "newTab",
        &["currentTab", "newTab", "newWindow"],
    ),
    switch("showTitle", "Show the name", true),
    text("description", "Description (one line)", "", 160),
    select(
        "descriptionDisplayMode",
        "Description shown",
        "normal",
        &["normal", "tooltip", "hidden"],
    ),
];

// Homarr's `showToolbar` is left out: the words are written on the settings
// page, so there is no toolbar to show.
const NOTE: &[OptionSpec] = &[
    OptionSpec {
        key: super::notes::CONTENT,
        label: "Words",
        kind: OptionKind::LongText {
            max: crate::dashboards::MAX_NOTE_CHARS,
        },
    },
    switch(
        "allowReadOnlyCheck",
        "Admins can tick task boxes while not editing",
        true,
    ),
];

// Homarr's, every permission off (H§3.1 iframe). What each one gives the
// page is in `faces::frame`.
const IFRAME: &[OptionSpec] = &[
    OptionSpec {
        key: "embedUrl",
        label: "Address of the page to show",
        kind: OptionKind::FrameAddress,
    },
    switch("allowScrolling", "It may scroll", true),
    switch("allowFullScreen", "It may fill the screen", false),
    switch(
        "allowAutoPlay",
        "It may play sound and video by itself",
        false,
    ),
    switch("allowModals", "It may show pop-up questions", false),
    switch("allowPayment", "It may ask for payments", false),
    switch("allowMicrophone", "It may ask for the microphone", false),
    switch("allowCamera", "It may ask for the camera", false),
    switch("allowGeolocation", "It may ask where you are", false),
];

const VIDEO: &[OptionSpec] = &[
    OptionSpec {
        key: "feedUrl",
        label: "Address of the video",
        kind: OptionKind::FrameAddress,
    },
    switch(
        "hasAutoPlay",
        "Start playing by itself (without sound)",
        false,
    ),
    switch("isMuted", "Play without sound", true),
    switch("hasControls", "Show the play controls", false),
];

const BOOKMARKS: &[OptionSpec] = &[
    text("title", "Title", "", 64),
    select("layout", "Layout", "grid", &["grid", "column", "row"]),
    switch("openNewTab", "Open in a new tab", true),
    switch("hideHostname", "Hide the addresses", false),
    OptionSpec {
        key: "apps",
        label: "Apps",
        kind: OptionKind::Apps { max_items: 50 },
    },
    OptionSpec {
        key: "links",
        label: "Other links (one per line: Name | address)",
        kind: OptionKind::Links { max_items: 30 },
    },
];

const COUNTDOWN: &[OptionSpec] = &[
    OptionSpec {
        key: "events",
        label: "Dates (one per line: Name | 2027-01-31 18:00, then | yearly or | from 2026-12-01 for a progress bar if you like)",
        kind: OptionKind::Events { max_items: 20 },
    },
    switch("showSeconds", "Show seconds", false),
];

const fn minutes(key: &'static str, label: &'static str, default: i64, max: i64) -> OptionSpec {
    OptionSpec {
        key,
        label,
        kind: OptionKind::Number {
            default,
            min: 1,
            max,
        },
    }
}

const TIMER: &[OptionSpec] = &[
    select("mode", "Kind", "pomodoro", &["timer", "pomodoro"]),
    minutes("timerMinutes", "Timer: minutes", 10, 1440),
    minutes("focusMinutes", "Pomodoro: focus minutes", 25, 240),
    minutes("shortBreakMinutes", "Pomodoro: short break minutes", 5, 120),
    minutes("longBreakMinutes", "Pomodoro: long break minutes", 15, 240),
    minutes(
        "sessionsBeforeLongBreak",
        "Pomodoro: focus times before a long break",
        4,
        12,
    ),
    switch(
        "autoStartBreaks",
        "Pomodoro: start breaks by themselves",
        false,
    ),
    switch(
        "autoStartFocus",
        "Pomodoro: start focus times by themselves",
        false,
    ),
];

const fn count(key: &'static str, label: &'static str, default: i64, max: i64) -> OptionSpec {
    OptionSpec {
        key,
        label,
        kind: OptionKind::Number {
            default,
            min: 1,
            max,
        },
    }
}

const fn connections(label: &'static str, max_items: usize) -> OptionSpec {
    OptionSpec {
        key: super::reads::CONNECTIONS,
        label,
        kind: OptionKind::Connections { max_items },
    }
}

// Units and the place are the weather connection's own (`40.7,-74.0,F`).
const WEATHER: &[OptionSpec] = &[connections("Place", 1)];

// Homarr's names, so its boards' choices come over (s65). The place is the
// connection's, as for the weather.
const AIR_QUALITY: &[OptionSpec] = &[
    connections("Place", 1),
    select(
        "aqiStandard",
        "Air quality index",
        "auto",
        &["auto", "european", "us"],
    ),
    switch("showUv", "Show the UV index", true),
    switch("showPollutants", "Show the pollutants", true),
    switch("showPollen", "Show the pollen", true),
];

const RSS: &[OptionSpec] = &[
    connections("Feeds", 10),
    count("maximumAmountPosts", "At most this many posts", 10, 60),
    switch("hideFeedTitle", "Hide the feeds' names", false),
];

const CALENDAR: &[OptionSpec] = &[
    connections("Apps and calendars", 10),
    count("daysAhead", "Days ahead", 14, 31),
    count("maximumEvents", "At most this many entries", 20, 100),
    switch("showSource", "Show which app each is from", true),
];

const STREAMS: &[OptionSpec] = &[
    connections("Media servers", 5),
    count("maximum", "At most this many", 10, 50),
    // Widget faces, part 2: the library's counts as big numbers above what
    // is playing (a real Homarr board). Off, so boards don't change by
    // themselves.
    switch("showLibrary", "Show library counts", false),
    // Widget faces, part 3: what is playing as a table (user, player,
    // quality, progress). The list stays the default.
    // Widget faces, part 4: each stream a card with its poster.
    select("face", "Look", "list", &["list", "table", "rich"]),
];

const DOWNLOADS: &[OptionSpec] = &[
    connections("Download apps", 5),
    count(
        "limitPerIntegration",
        "At most this many from each app",
        20,
        50,
    ),
    switch("showCompleted", "Show finished ones", true),
    // Widget faces, part 1: Bottleship's own option (not Homarr's), so an
    // imported item has none and keeps the list.
    select("face", "Look", "list", &["list", "table"]),
];

const MISSING: &[OptionSpec] = &[
    connections("Apps", 10),
    switch("showMissing", "Show what is missing", true),
    switch("showQueued", "Show what is on its way", true),
    select(
        "pageSize",
        "At most this many of each",
        "10",
        &["10", "20", "30", "50"],
    ),
];

/// GeoMetrikks (2026-11-30; plan 2026-11-30-geometrikks.md).
const VISITOR_MAP: &[OptionSpec] = &[
    connections("GeoMetrikks", 3),
    select("window", "Over the last", "day", &["day", "week", "month"]),
    // A view keeps at most 60 lines, numbers included.
    count("maximum", "At most this many countries", 10, 50),
    // GeoMetrikks part 3: a world map above the countries' table.
    select("face", "Look", "list", &["list", "table", "map"]),
];

const LATEST: &[OptionSpec] = &[
    connections("Media servers", 5),
    count("maximumAmountPosts", "At most this many", 10, 60),
    switch("hideFeedTitle", "Hide the servers' names", false),
    // Widget faces, part 4: each new item a card with its poster.
    select("face", "Look", "list", &["list", "rich"]),
];

const CAMERAS: &[OptionSpec] = &[
    connections("Frigate", 5),
    count("maximum", "At most this many", 12, 50),
    select("face", "Look", "list", &["list", "rich"]),
];

const DNS: &[OptionSpec] = &[connections("DNS blockers", 5)];
const REQUESTS: &[OptionSpec] = &[connections("Request apps", 5)];
const INDEXERS: &[OptionSpec] = &[connections("Indexer managers", 5)];

// App news: what any connected app says about itself, one item for up to six apps.
const APP_NEWS: &[OptionSpec] = &[connections("Apps", 6)];

/// Every app an App news item can show: all of the built-in integrations
/// (a test keeps this the same as the list in `integrations/`).
pub const APP_NEWS_APPS: &[&str] = &[
    "airquality",
    "archiveteam-warrior",
    "audiobookshelf",
    "bookshelf",
    "coolify",
    "dockhand",
    "forgejo",
    "freshrss",
    "frigate",
    "geometrikks",
    "glances",
    "gluetun",
    "grafana",
    "grimoire",
    "homeassistant",
    "immich",
    "invoiceninja",
    "jellyfin",
    "kapowarr",
    "komga",
    "lidarr",
    "listenarr",
    "llamacpp",
    "logchef",
    "mastodon",
    "mastodon-admin",
    "matomo",
    "mikrotik",
    "minecraft",
    "netdata",
    "recasaos",
    "nextcloud",
    "nextcloud-calendar",
    "nextcloud-info",
    "nzbget",
    "octoprint",
    "ollama",
    "openwrt",
    "opnsense",
    "paperless-ngx",
    "patchmon",
    "peanut",
    "peertube",
    "pfsense",
    "pihole",
    "plex",
    "prometheus",
    "prowlarr",
    "proxmox",
    "qbittorrent",
    "radarr",
    "releases",
    "rss",
    "sabnzbd",
    "seerr",
    "sonarr",
    "speedtest-tracker",
    "sportarr",
    "stalwart",
    "stalwart-lock",
    "stash",
    "stock",
    "synapse",
    "tdarr",
    "thingport",
    "timetable",
    "traefik",
    "tuwunel",
    "umami",
    "unifi",
    "unifi-os",
    "omada",
    "vaultwarden",
    "warpgate",
    "wazuh",
    "weather",
    "whisparr",
    "whisparr3",
    "worldmonitor",
    "wud",
    "youtarr",
];

// Homarr's Uptime Kuma item, read from Bottleship's own status checks.
const CHECKS: &[OptionSpec] = &[
    select("sortBy", "Order", "status", &["status", "name", "uptime"]),
    switch("showUptime", "Show uptime over 30 days", true),
    switch("showResponseTime", "Show how fast it answers", true),
    switch("showBars", "Show the last checks as bars", true),
    select("face", "Look", "list", &["list", "table"]),
];

// Homarr's Beszel and system disks items, read from Bottleship's machines.
const MACHINES: &[OptionSpec] = &[
    select(
        "face",
        "Look",
        "table",
        &["table", "list", "drives", "compare"],
    ),
    select(
        "reading",
        "Compare look shows",
        "processor",
        &["processor", "memory", "disk"],
    ),
];

// Homarr's Docker item, without its start and stop buttons.
const CONTAINERS: &[OptionSpec] = &[
    switch("runningOnly", "Only the running ones", false),
    select("face", "Look", "table", &["table", "list"]),
];

const ALERTS: &[OptionSpec] = &[
    select(
        "show",
        "Show",
        "What is wrong now",
        &["What is wrong now", "My alerts, as in the bell"],
    ),
    switch(
        "sound",
        "Play a sound for new alerts while this dashboard is open",
        false,
    ),
];

const GRAPH: &[OptionSpec] = &[
    OptionSpec {
        key: "readings",
        label: "Readings, up to four",
        kind: OptionKind::Readings { max_items: 4 },
    },
    select(
        "range",
        "Time shown first",
        "1 hour",
        &["1 hour", "12 hours", "24 hours"],
    ),
    select(
        "layout",
        "Layout",
        "One graph each",
        &["One graph each", "One graph together"],
    ),
];

const NONE: &[OptionSpec] = &[];

/// Every kind there is, in the picker's order.
pub const DEFINITIONS: &[Definition] = &[
    Definition {
        kind: "app",
        name: "App",
        description: "Opens one of your apps, with a green or red light for whether it answers.",
        width: 1,
        height: 1,
        options: APP,
        integrations: &[],
        refresh: Some(30),
    },
    Definition {
        kind: "link",
        name: "Link",
        description: "Opens any web address.",
        width: 1,
        height: 1,
        options: LINK,
        integrations: &[],
        refresh: None,
    },
    Definition {
        kind: "note",
        name: "Notebook",
        description: "Words you write, with headings, lists and task boxes.",
        width: 2,
        height: 2,
        options: NOTE,
        integrations: &[],
        refresh: None,
    },
    Definition {
        kind: "heading",
        name: "Heading",
        description: "A group's name across the whole row, with no card around it.",
        width: super::grid::MAX_CELLS,
        height: 1,
        options: NONE,
        integrations: &[],
        refresh: None,
    },
    Definition {
        kind: "clock",
        name: "Date and time",
        description: "The time and date, ticking, here or in other time zones.",
        width: 2,
        height: 1,
        options: CLOCK,
        integrations: &[],
        refresh: None,
    },
    Definition {
        kind: "bookmarks",
        name: "Bookmarks",
        description: "A set of links: your apps and any other addresses.",
        width: 2,
        height: 2,
        options: BOOKMARKS,
        integrations: &[],
        refresh: Some(30),
    },
    Definition {
        kind: "countdown",
        name: "Countdowns",
        description: "How long until the dates you choose, once or every year.",
        // Taller than Homarr's 2 by 1, which can't show one date (checked live).
        width: 2,
        height: 2,
        options: COUNTDOWN,
        integrations: &[],
        refresh: None,
    },
    Definition {
        kind: "timer",
        name: "Timer",
        description: "A countdown timer, or Pomodoro: focus times with breaks between.",
        // Room for its buttons (Homarr's is 2 by 1).
        width: 3,
        height: 2,
        options: TIMER,
        integrations: &[],
        refresh: None,
    },
    Definition {
        kind: "iframe",
        name: "Frame",
        description: "Another page, shown inside the board. Switch frames on in the board's settings first.",
        width: 4,
        height: 3,
        options: IFRAME,
        integrations: &[],
        refresh: None,
    },
    Definition {
        kind: "video",
        name: "Video",
        description: "A video file or live stream (MP4, WebM, or HLS in Safari), played on the board. Switch frames on in the board's settings first.",
        width: 3,
        height: 2,
        options: VIDEO,
        integrations: &[],
        refresh: None,
    },
    Definition {
        kind: "weather",
        name: "Weather",
        description: "The weather now and today's high and low, for a place you connected.",
        // Room for its lines (Homarr's is 2 by 1).
        width: 3,
        height: 2,
        options: WEATHER,
        integrations: &["weather"],
        refresh: Some(600),
    },
    Definition {
        kind: "airquality",
        name: "Air quality",
        description: "The air quality index, the UV index, pollutants and pollen, for a place you connected.",
        // Room for its lines (Homarr's is 2 by 1).
        width: 2,
        height: 2,
        options: AIR_QUALITY,
        integrations: &["airquality"],
        refresh: Some(900),
    },
    Definition {
        kind: "visitormap",
        name: "Visitor map",
        description: "Where your visitors come from and how many, from GeoMetrikks: countries and counts, never addresses.",
        width: 3,
        height: 3,
        options: VISITOR_MAP,
        integrations: &["geometrikks"],
        refresh: Some(300),
    },
    Definition {
        kind: "rss",
        name: "News feeds",
        description: "The newest posts from the feeds you connected, together.",
        width: 3,
        height: 3,
        options: RSS,
        integrations: &["rss"],
        refresh: Some(900),
    },
    Definition {
        kind: "calendar",
        name: "Calendar",
        description: "What comes next, day by day: episodes, films, albums and your own calendar.",
        width: 3,
        height: 3,
        options: CALENDAR,
        integrations: &[
            "bookshelf",
            "lidarr",
            "nextcloud-calendar",
            "radarr",
            "sonarr",
            "sportarr",
            "whisparr",
            "whisparr3",
        ],
        refresh: Some(30),
    },
    Definition {
        kind: "mediaserver",
        name: "Streams",
        description: "What is being watched or listened to now.",
        width: 3,
        height: 2,
        options: STREAMS,
        integrations: &["jellyfin", "plex"],
        refresh: Some(30),
    },
    Definition {
        kind: "downloads",
        name: "Downloads",
        description: "What is being downloaded, and how far along each is.",
        width: 4,
        height: 3,
        options: DOWNLOADS,
        integrations: &["nzbget", "qbittorrent"],
        refresh: Some(30),
    },
    Definition {
        kind: "mediamissing",
        name: "Missing and queued media",
        description: "What your apps still look for, and what is on its way.",
        width: 3,
        height: 3,
        options: MISSING,
        integrations: &["lidarr", "radarr", "sonarr"],
        refresh: Some(30),
    },
    Definition {
        kind: "latest",
        name: "Newest media",
        description: "What was added to your media server last.",
        width: 3,
        height: 3,
        options: LATEST,
        integrations: &["jellyfin"],
        refresh: Some(30),
    },
    Definition {
        kind: "cameras",
        name: "Cameras",
        description: "Which cameras are online, and what they saw last.",
        width: 3,
        height: 3,
        options: CAMERAS,
        integrations: &["frigate"],
        refresh: Some(30),
    },
    Definition {
        kind: "dnshole",
        name: "DNS blocking",
        description: "How many look-ups were blocked.",
        width: 3,
        height: 3,
        options: DNS,
        integrations: &["pihole"],
        refresh: Some(30),
    },
    Definition {
        kind: "requests",
        name: "Media requests",
        description: "How many requests are waiting, on their way and there.",
        width: 3,
        height: 2,
        options: REQUESTS,
        integrations: &["seerr"],
        refresh: Some(30),
    },
    Definition {
        kind: "indexers",
        name: "Indexers",
        description: "How many indexers there are, and how many fail.",
        width: 3,
        height: 2,
        options: INDEXERS,
        integrations: &["prowlarr"],
        refresh: Some(30),
    },
    Definition {
        kind: "appnews",
        name: "App news",
        description: "Shows one of your connections (Settings → Apps): its counts, status, what is playing.",
        width: 3,
        height: 2,
        options: APP_NEWS,
        integrations: APP_NEWS_APPS,
        refresh: Some(30),
    },
    Definition {
        kind: "checks",
        name: "Status checks",
        description: "Which of your checks are up, how long they stayed up and how fast they answer.",
        width: 3,
        height: 3,
        options: CHECKS,
        integrations: &[],
        refresh: Some(30),
    },
    Definition {
        kind: "machines",
        name: "Hosts",
        description: "How each host with Ghostship is doing: processor, memory, drives and heat.",
        width: 4,
        height: 3,
        options: MACHINES,
        integrations: &[],
        refresh: Some(30),
    },
    Definition {
        kind: "graph",
        name: "Graph",
        description: "Up to four readings from hosts, apps and saved graphs over the last hour, 12 hours or day.",
        width: 6,
        height: 4,
        options: GRAPH,
        integrations: &["pihole", "qbittorrent", "jellyfin", "unifi", "unifi-os"],
        refresh: Some(30),
    },
    Definition {
        kind: "alerts",
        name: "Alerts",
        description: "What is wrong now (host warnings and checks that are down), or each person's own alerts, as in the bell.",
        width: 3,
        height: 3,
        options: ALERTS,
        integrations: &[],
        refresh: Some(30),
    },
    Definition {
        kind: "containers",
        name: "Containers",
        description: "What runs in your containers, and whether it is well.",
        width: 4,
        height: 3,
        options: CONTAINERS,
        integrations: &[],
        refresh: Some(30),
    },
    Definition {
        kind: "widget",
        name: "App news",
        description: "Live information from an app you connected.",
        width: 2,
        height: 2,
        options: NONE,
        integrations: &[
            "audiobookshelf",
            "bookshelf",
            "grimoire",
            "immich",
            "invoiceninja",
            "jellyfin",
            "kapowarr",
            "komga",
            "lidarr",
            "listenarr",
            "logchef",
            "nextcloud",
            "nextcloud-info",
            "nzbget",
            "openwrt",
            "peertube",
            "pihole",
            "plex",
            "prowlarr",
            "qbittorrent",
            "radarr",
            "rss",
            "seerr",
            "sonarr",
            "sportarr",
            "stash",
            "synapse",
            "tuwunel",
            "unifi",
            "vaultwarden",
            "weather",
            "airquality",
            "geometrikks",
            "prometheus",
            "grafana",
            "freshrss",
            "speedtest-tracker",
            "paperless-ngx",
            "traefik",
            "wud",
            "peanut",
            "llamacpp",
            "opnsense",
            "pfsense",
            "tdarr",
            "patchmon",
            "thingport",
            "umami",
            "wazuh",
            "minecraft",
            "stock",
            "releases",
            "timetable",
            "archiveteam-warrior",
            "gluetun",
            "coolify",
            "dockhand",
            "frigate",
            "recasaos",
            "youtarr",
            "sabnzbd",
            "whisparr",
            "whisparr3",
        ],
        refresh: Some(30),
    },
    Definition {
        kind: "machine",
        name: "Host health",
        description: "A paired Ghostship host's latest readings and warnings.",
        width: 2,
        height: 2,
        options: NONE,
        integrations: &[],
        refresh: Some(30),
    },
];

impl Definition {
    /// Whether edit mode can add this kind by itself: everything about it is
    /// in its options. Step 9's app, link, widget and machine items keep an
    /// address, a key or a machine outside them, so until later parts move
    /// those into options they are added on the admin page.
    pub fn addable_on_the_board(&self) -> bool {
        matches!(
            self.kind,
            "note"
                | "heading"
                | "clock"
                | "bookmarks"
                | "countdown"
                | "timer"
                | "iframe"
                | "video"
                | "weather"
                | "airquality"
                | "visitormap"
                | "rss"
                | "calendar"
                | "mediaserver"
                | "downloads"
                | "mediamissing"
                | "latest"
                | "cameras"
                | "dnshole"
                | "requests"
                | "indexers"
                | "appnews"
                | "checks"
                | "machines"
                | "graph"
                | "containers"
        )
    }

    /// Whether the board's own editor can add this kind: all of the above,
    /// and app and link cards, whose app or address it sends along.
    pub fn addable_in_edit_mode(&self) -> bool {
        self.addable_on_the_board() || matches!(self.kind, "app" | "link")
    }

    /// Whether the pickers offer this kind (stage 3): machine items wait for
    /// a paired machine, Containers for one that allows containers. An item
    /// already on a board keeps drawing as before.
    pub fn offered_with(&self, ghostship: &crate::machines::reach::GhostshipReach) -> bool {
        match self.kind {
            "machine" | "machines" => ghostship.paired,
            "containers" => ghostship.allows("containers"),
            _ => true,
        }
    }

    /// Whether an item of this kind can show a connection to `app`. App news
    /// shows any connected app, a plugin's or an admin-made one too (#597):
    /// it draws only the lines the app's own integration gives. Not one
    /// saved as "Other", which nothing reads.
    pub fn shows(&self, app: &str) -> bool {
        (self.kind == "appnews" && app != crate::connections::OTHER)
            || self.integrations.contains(&app)
    }

    /// How many connected apps an item of this kind may show (0: none).
    pub fn most_connections(&self) -> usize {
        self.options
            .iter()
            .find_map(|spec| match spec.kind {
                OptionKind::Connections { max_items } => Some(max_items),
                _ => None,
            })
            .unwrap_or(0)
    }
}

/// The definition of `kind`, if it is one.
pub fn definition(kind: &str) -> Option<&'static Definition> {
    DEFINITIONS
        .iter()
        .find(|definition| definition.kind == kind)
}

/// Whether an item of `kind` with these options shows pictures: its kind
/// offers the rich face and the item chose it (widget faces, part 4).
pub fn shows_pictures(kind: &str, options: &serde_json::Map<String, serde_json::Value>) -> bool {
    let offers = definition(kind).is_some_and(|definition| {
        definition.options.iter().any(|spec| {
            spec.key == "face"
                && matches!(spec.kind, OptionKind::Select { choices, .. } if choices.contains(&"rich"))
        })
    });
    offers && options.get("face").and_then(serde_json::Value::as_str) == Some("rich")
}

/// Why an option was refused. Carries the option's label, for the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OptionRefused {
    /// Not the right kind of value (text for a switch, a fraction, …).
    WrongType {
        label: &'static str,
    },
    TooLong {
        label: &'static str,
        max: usize,
    },
    OutOfRange {
        label: &'static str,
        min: i64,
        max: i64,
    },
    NotAChoice {
        label: &'static str,
    },
    TooMany {
        label: &'static str,
        max: usize,
    },
    UnknownTimeZone {
        label: &'static str,
    },
    /// A link that isn't `Name | http(s)://address`.
    NotALink {
        label: &'static str,
    },
    /// A date line that isn't `Name | date`, `Name | date time`, either with
    /// `| yearly`.
    NotADate {
        label: &'static str,
    },
    /// Not an `http(s)://` address a frame can show.
    NotAFrameAddress {
        label: &'static str,
    },
    /// Choosing connected apps needs an admin signed in with two-factor.
    NeedsTwoStep {
        label: &'static str,
    },
    /// Not a connection of an app this kind shows.
    NotThatApp {
        label: &'static str,
    },
    /// The options aren't a JSON object at all.
    NotAnObject,
}

/// The options to store for `definition`: every option it has, from `given`
/// where `given` has a valid value and the default where it has none.
/// Unknown keys are dropped. A value of the wrong type or out of bounds is
/// refused, not quietly replaced: the admin should see that it didn't take.
pub fn clean_options(
    definition: &Definition,
    given: &Value,
) -> Result<Map<String, Value>, Vec<OptionRefused>> {
    let empty = Map::new();
    let given = match given {
        Value::Object(map) => map,
        Value::Null => &empty,
        _ => return Err(vec![OptionRefused::NotAnObject]),
    };
    let mut clean = Map::new();
    let mut refused = Vec::new();
    for spec in definition.options {
        match clean_one(spec, given.get(spec.key)) {
            Ok(value) => {
                clean.insert(spec.key.to_string(), value);
            }
            Err(problem) => refused.push(problem),
        }
    }
    // A graph's apps are named like any item's, so they are checked, read
    // and counted as theirs.
    if definition.kind == "graph" {
        let apps = crate::dashboards::graph::connections(&clean);
        if !apps.is_empty() {
            clean.insert(
                super::reads::CONNECTIONS.to_string(),
                apps.into_iter().map(Value::from).collect(),
            );
        }
    }
    if refused.is_empty() {
        Ok(clean)
    } else {
        Err(refused)
    }
}

fn clean_one(spec: &OptionSpec, given: Option<&Value>) -> Result<Value, OptionRefused> {
    let label = spec.label;
    let given = given.filter(|value| !value.is_null());
    match spec.kind {
        OptionKind::Switch { default } => match given {
            None => Ok(Value::Bool(default)),
            Some(Value::Bool(on)) => Ok(Value::Bool(*on)),
            Some(_) => Err(OptionRefused::WrongType { label }),
        },
        OptionKind::Text { default, max } => match given {
            None => Ok(Value::String(default.to_string())),
            Some(Value::String(words)) if words.chars().count() <= max => {
                Ok(Value::String(words.trim().to_string()))
            }
            Some(Value::String(_)) => Err(OptionRefused::TooLong { label, max }),
            Some(_) => Err(OptionRefused::WrongType { label }),
        },
        OptionKind::Number { default, min, max } => match given {
            None => Ok(Value::from(default)),
            Some(Value::Number(number)) => match number.as_i64() {
                Some(whole) if (min..=max).contains(&whole) => Ok(Value::from(whole)),
                Some(_) => Err(OptionRefused::OutOfRange { label, min, max }),
                None => Err(OptionRefused::WrongType { label }),
            },
            Some(_) => Err(OptionRefused::WrongType { label }),
        },
        OptionKind::Select { default, choices } => match given {
            None => Ok(Value::String(default.to_string())),
            Some(Value::String(choice)) if choices.contains(&choice.as_str()) => {
                Ok(Value::String(choice.clone()))
            }
            Some(Value::String(_)) => Err(OptionRefused::NotAChoice { label }),
            Some(_) => Err(OptionRefused::WrongType { label }),
        },
        OptionKind::TextList { max_items, max_len } => match given {
            None => Ok(Value::Array(Vec::new())),
            Some(Value::Array(lines)) => {
                let mut kept = Vec::new();
                for line in lines {
                    let Value::String(line) = line else {
                        return Err(OptionRefused::WrongType { label });
                    };
                    let line = line.trim();
                    if line.is_empty() {
                        continue;
                    }
                    if line.chars().count() > max_len {
                        return Err(OptionRefused::TooLong {
                            label,
                            max: max_len,
                        });
                    }
                    kept.push(Value::String(line.to_string()));
                }
                if kept.len() > max_items {
                    return Err(OptionRefused::TooMany {
                        label,
                        max: max_items,
                    });
                }
                Ok(Value::Array(kept))
            }
            Some(_) => Err(OptionRefused::WrongType { label }),
        },
        OptionKind::Apps { max_items } | OptionKind::Connections { max_items } => match given {
            None => Ok(Value::Array(Vec::new())),
            Some(Value::Array(ids)) => {
                let mut kept: Vec<i64> = Vec::new();
                for id in ids {
                    match id.as_i64() {
                        Some(id) if id > 0 => {
                            if !kept.contains(&id) {
                                kept.push(id);
                            }
                        }
                        _ => return Err(OptionRefused::WrongType { label }),
                    }
                }
                if kept.len() > max_items {
                    return Err(OptionRefused::TooMany {
                        label,
                        max: max_items,
                    });
                }
                Ok(Value::Array(kept.into_iter().map(Value::from).collect()))
            }
            Some(_) => Err(OptionRefused::WrongType { label }),
        },
        OptionKind::Readings { max_items } => match given {
            None => Ok(Value::Array(Vec::new())),
            Some(Value::Array(choices)) => {
                let mut kept: Vec<Value> = Vec::new();
                for choice in choices {
                    let Some(choice) = choice.as_str() else {
                        return Err(OptionRefused::WrongType { label });
                    };
                    if choice.len() > 128 || crate::dashboards::graph::parse(choice).is_none() {
                        return Err(OptionRefused::NotAChoice { label });
                    }
                    let choice = Value::String(choice.to_string());
                    if !kept.contains(&choice) {
                        kept.push(choice);
                    }
                }
                if kept.len() > max_items {
                    return Err(OptionRefused::TooMany {
                        label,
                        max: max_items,
                    });
                }
                Ok(Value::Array(kept))
            }
            Some(_) => Err(OptionRefused::WrongType { label }),
        },
        OptionKind::Links { max_items } => match given {
            None => Ok(Value::Array(Vec::new())),
            Some(Value::Array(lines)) => {
                let mut kept = Vec::new();
                for line in lines {
                    let Value::String(line) = line else {
                        return Err(OptionRefused::WrongType { label });
                    };
                    if line.trim().is_empty() {
                        continue;
                    }
                    let Some(link) = clean_link(line) else {
                        return Err(OptionRefused::NotALink { label });
                    };
                    kept.push(Value::String(link));
                }
                if kept.len() > max_items {
                    return Err(OptionRefused::TooMany {
                        label,
                        max: max_items,
                    });
                }
                Ok(Value::Array(kept))
            }
            Some(_) => Err(OptionRefused::WrongType { label }),
        },
        OptionKind::Events { max_items } => match given {
            None => Ok(Value::Array(Vec::new())),
            Some(Value::Array(lines)) => {
                let mut kept = Vec::new();
                for line in lines {
                    let Value::String(line) = line else {
                        return Err(OptionRefused::WrongType { label });
                    };
                    if line.trim().is_empty() {
                        continue;
                    }
                    let Some(event) = event_parts(line) else {
                        return Err(OptionRefused::NotADate { label });
                    };
                    kept.push(Value::String(event.line()));
                }
                if kept.len() > max_items {
                    return Err(OptionRefused::TooMany {
                        label,
                        max: max_items,
                    });
                }
                Ok(Value::Array(kept))
            }
            Some(_) => Err(OptionRefused::WrongType { label }),
        },
        OptionKind::LongText { max } => match given {
            None => Ok(Value::String(String::new())),
            Some(Value::String(words)) => {
                // Browsers send line ends as two characters; count and keep one.
                let words = words.replace("\r\n", "\n");
                let words = words.trim();
                if words.chars().count() > max {
                    Err(OptionRefused::TooLong { label, max })
                } else {
                    Ok(Value::String(words.to_string()))
                }
            }
            Some(_) => Err(OptionRefused::WrongType { label }),
        },
        OptionKind::FrameAddress => match given {
            None => Ok(Value::String(String::new())),
            Some(Value::String(address)) if address.trim().is_empty() => {
                Ok(Value::String(String::new()))
            }
            Some(Value::String(address)) => {
                let address = address.trim();
                if super::faces::frame_origin(address).is_some() {
                    Ok(Value::String(address.to_string()))
                } else {
                    Err(OptionRefused::NotAFrameAddress { label })
                }
            }
            Some(_) => Err(OptionRefused::WrongType { label }),
        },
        OptionKind::TimeZone => match given {
            None => Ok(Value::String(String::new())),
            Some(Value::String(zone)) if zone.is_empty() => Ok(Value::String(String::new())),
            Some(Value::String(zone)) if crate::auth::time_zone(zone).is_some() => {
                Ok(Value::String(zone.clone()))
            }
            Some(Value::String(_)) => Err(OptionRefused::UnknownTimeZone { label }),
            Some(_) => Err(OptionRefused::WrongType { label }),
        },
    }
}

/// `Name | address` tidied, or `None` when the name is missing or too long
/// or the address isn't a plain web address.
fn clean_link(line: &str) -> Option<String> {
    let (name, address) = line.split_once('|')?;
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 64 {
        return None;
    }
    let address = crate::dashboards::check_address(address.trim()).ok()?;
    Some(format!("{name} | {address}"))
}

/// One date to count down to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub name: String,
    /// In the site's time zone; midnight when no time was given.
    pub at: jiff::civil::DateTime,
    pub yearly: bool,
    /// When the wait began, for a progress bar.
    pub from: Option<jiff::civil::DateTime>,
}

/// How an event's date is written and stored.
const EVENT_TIME: &str = "%Y-%m-%d %H:%M";

impl Event {
    /// The line it is stored as.
    fn line(&self) -> String {
        let at = self.at.strftime(EVENT_TIME);
        let yearly = if self.yearly { " | yearly" } else { "" };
        let from = self.from.map_or_else(String::new, |from| {
            format!(" | from {}", from.strftime(EVENT_TIME))
        });
        format!("{} | {at}{yearly}{from}", self.name)
    }
}

/// A date, with or without a time (midnight). Four-digit years only: far-off
/// dates have no use here and some zones can't hold them.
fn event_time(when: &str) -> Option<jiff::civil::DateTime> {
    jiff::civil::DateTime::strptime(EVENT_TIME, when)
        .ok()
        .or_else(|| {
            let day = jiff::civil::Date::strptime("%Y-%m-%d", when).ok()?;
            Some(day.to_datetime(jiff::civil::Time::midnight()))
        })
        .filter(|at| (1900..=2999).contains(&at.year()))
}

/// `Name | date`, `Name | date time`, either with `| yearly` or `| from date`
/// (not both), or `None` when it isn't one.
pub fn event_parts(line: &str) -> Option<Event> {
    let mut parts = line.split('|').map(str::trim);
    let (name, when) = (parts.next()?, parts.next()?);
    let (mut yearly, mut from) = (false, None);
    for part in parts {
        match part.split_once(char::is_whitespace) {
            None if part.eq_ignore_ascii_case("yearly") && !yearly => yearly = true,
            Some((word, when)) if word.eq_ignore_ascii_case("from") && from.is_none() => {
                from = Some(event_time(when.trim())?);
            }
            _ => return None,
        }
    }
    // A line break in a name would split the line in the settings form.
    if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
        return None;
    }
    let at = event_time(when)?;
    // A yearly one has no single start.
    if from.is_some_and(|from| yearly || from >= at) {
        return None;
    }
    Some(Event {
        name: name.to_string(),
        at,
        yearly,
        from,
    })
}

/// A link option's name and address.
pub fn link_parts(link: &str) -> Option<(&str, &str)> {
    let (name, address) = link.split_once(" | ")?;
    Some((name, address))
}

/// A choice's words: `newTab` → "New tab", `column-reverse` → "Column
/// reverse". Choices that aren't plain words (`HH:mm`) are shown as they are.
pub fn choice_words(choice: &str) -> String {
    // Words that the rule below would get wrong.
    match choice {
        "auto" => return "Automatic".to_string(),
        "us" => return "US".to_string(),
        // Widget faces, part 4.
        "rich" => return "Cards with pictures".to_string(),
        _ => {}
    }
    let plain = choice
        .chars()
        .next()
        .is_some_and(|first| first.is_ascii_lowercase())
        && choice
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !plain {
        return choice.to_string();
    }
    let mut words = String::new();
    for character in choice.chars() {
        if character == '-' || character == '_' {
            words.push(' ');
        } else if character.is_ascii_uppercase() {
            words.push(' ');
            words.push(character.to_ascii_lowercase());
        } else {
            words.push(character);
        }
    }
    let mut chars = words.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn app_news_can_show_every_built_in_app_and_nothing_else() {
        // A recognise-only file has nothing to show (privacy notice only).
        let mut built: Vec<&str> = crate::integrations::BUILT_IN
            .iter()
            .filter(|(_, text)| {
                crate::integrations::read_any(text.as_bytes())
                    .is_ok_and(|found| !found.recognise_only())
            })
            .map(|(key, _)| *key)
            .collect();
        built.sort_unstable();
        let mut listed: Vec<&str> = APP_NEWS_APPS.to_vec();
        listed.sort_unstable();
        assert_eq!(listed, built);
    }

    #[test]
    fn every_kind_is_listed_once_and_has_a_sane_size_and_options()
    -> Result<(), Box<dyn std::error::Error>> {
        for (index, definition) in DEFINITIONS.iter().enumerate() {
            assert!(
                DEFINITIONS[..index]
                    .iter()
                    .all(|other| other.kind != definition.kind),
                "{} twice",
                definition.kind
            );
            assert!((1..=super::super::grid::MAX_CELLS).contains(&definition.width));
            assert!((1..=super::super::grid::MAX_CELLS).contains(&definition.height));
            // The defaults pass their own check.
            assert!(
                clean_options(definition, &Value::Null).is_ok(),
                "{}",
                definition.kind
            );
            for spec in definition.options {
                if let OptionKind::Select { default, choices } = spec.kind {
                    assert!(
                        choices.contains(&default),
                        "{}.{}",
                        definition.kind,
                        spec.key
                    );
                }
            }
        }
        Ok(())
    }

    #[test]
    fn every_integration_a_widget_names_exists() -> Result<(), Box<dyn std::error::Error>> {
        for definition in DEFINITIONS {
            for key in definition.integrations {
                let path = format!("{}/integrations/{key}.json", env!("CARGO_MANIFEST_DIR"));
                assert!(
                    std::path::Path::new(&path).exists(),
                    "{}: {key}",
                    definition.kind
                );
            }
        }
        Ok(())
    }

    #[test]
    fn options_are_cleaned_defaults_filled_and_unknown_keys_dropped()
    -> Result<(), Box<dyn std::error::Error>> {
        let clock = definition("clock").ok_or("clock")?;
        let clean = clean_options(
            clock,
            &json!({"showDate": false, "customTitle": "  Kitchen  ", "evil": "<script>",
                    "worldClockCities": ["Europe/Berlin", "", " Asia/Tokyo "]}),
        )
        .map_err(|refused| format!("{refused:?}"))?;
        assert_eq!(clean["showDate"], json!(false));
        assert_eq!(clean["customTitle"], json!("Kitchen"));
        assert_eq!(clean["customTimeFormat"], json!("HH:mm"));
        assert_eq!(
            clean["worldClockCities"],
            json!(["Europe/Berlin", "Asia/Tokyo"])
        );
        assert!(!clean.contains_key("evil"));
        Ok(())
    }

    #[test]
    fn bookmarks_keep_apps_once_and_only_good_links() -> Result<(), Box<dyn std::error::Error>> {
        let bookmarks = definition("bookmarks").ok_or("bookmarks")?;
        let clean = clean_options(
            bookmarks,
            &json!({"apps": [3, 3, 7], "links": ["Docs | https://docs.example.org/x", " "]}),
        )
        .map_err(|refused| format!("{refused:?}"))?;
        assert_eq!(clean["apps"], json!([3, 7]));
        assert_eq!(clean["links"], json!(["Docs | https://docs.example.org/x"]));
        assert_eq!(
            link_parts("Docs | https://docs.example.org/x"),
            Some(("Docs", "https://docs.example.org/x"))
        );
        for bad in [
            json!({"links": ["no bar here"]}),
            json!({"links": ["Trap | javascript:alert(1)"]}),
            json!({"links": [" | https://x.org"]}),
        ] {
            assert!(
                clean_options(bookmarks, &bad).is_err_and(|refused| refused.contains(
                    &OptionRefused::NotALink {
                        label: "Other links (one per line: Name | address)"
                    }
                )),
                "{bad}"
            );
        }
        assert!(clean_options(bookmarks, &json!({"apps": [-1]})).is_err());
        assert!(clean_options(bookmarks, &json!({"apps": ["1"]})).is_err());
        Ok(())
    }

    #[test]
    fn countdowns_keep_good_dates_and_refuse_others() -> Result<(), Box<dyn std::error::Error>> {
        let countdown = definition("countdown").ok_or("countdown")?;
        let clean = clean_options(
            countdown,
            &json!({"events": ["Holiday | 2027-07-01", " Party|2027-01-31 18:30 |Yearly ", " ", "Trip | 2027-06-01 | From 2026-12-01"]}),
        )
        .map_err(|refused| format!("{refused:?}"))?;
        assert_eq!(
            clean["events"],
            json!([
                "Holiday | 2027-07-01 00:00",
                "Party | 2027-01-31 18:30 | yearly",
                "Trip | 2027-06-01 00:00 | from 2026-12-01 00:00"
            ])
        );
        assert_eq!(clean["showSeconds"], json!(false));
        // What was stored reads back the same.
        let again = clean_options(countdown, &json!({"events": clean["events"]}))
            .map_err(|refused| format!("{refused:?}"))?;
        assert_eq!(again["events"], clean["events"]);
        for bad in [
            "no bar",
            " | 2027-01-31",
            "Never | soon",
            "Leap | 2027-02-29",
            "Odd | 2027-01-31 25:00",
            "Far | 9999-12-31",
            "Word | 2027-01-31 | weekly",
            "More | 2027-01-31 | yearly | x",
            "Two\nlines | 2027-01-31",
            "Late | 2027-01-31 | from 2027-02-01",
            "When | 2027-01-31 | from soon",
            "Both | 2027-01-31 | yearly | from 2026-12-01",
        ] {
            assert!(
                clean_options(countdown, &json!({"events": [bad]})).is_err(),
                "{bad}"
            );
        }
        let many = vec!["A | 2027-01-31"; 21];
        assert!(clean_options(countdown, &json!({"events": many})).is_err());
        Ok(())
    }

    #[test]
    fn a_timer_takes_whole_minutes_in_bounds() -> Result<(), Box<dyn std::error::Error>> {
        let timer = definition("timer").ok_or("timer")?;
        let clean = clean_options(timer, &json!({"mode": "timer", "timerMinutes": 90}))
            .map_err(|refused| format!("{refused:?}"))?;
        assert_eq!(clean["timerMinutes"], json!(90));
        assert_eq!(clean["focusMinutes"], json!(25));
        for bad in [
            json!({"timerMinutes": 0}),
            json!({"timerMinutes": 1441}),
            json!({"focusMinutes": 2.5}),
            json!({"mode": "alarm"}),
            json!({"autoStartFocus": "yes"}),
        ] {
            assert!(clean_options(timer, &bad).is_err(), "{bad}");
        }
        Ok(())
    }

    #[test]
    fn a_note_keeps_its_lines_and_a_frame_its_address() -> Result<(), Box<dyn std::error::Error>> {
        let note = definition("note").ok_or("note")?;
        let clean = clean_options(note, &json!({"content": " # A\r\n\r\n- [ ] b\r\n"}))
            .map_err(|refused| format!("{refused:?}"))?;
        assert_eq!(clean["content"], json!("# A\n\n- [ ] b"));
        // 2,000 characters fit however the browser ends lines.
        let lines = "a\r\n".repeat(1_000);
        assert!(clean_options(note, &json!({"content": lines})).is_ok());
        assert!(clean_options(note, &json!({"content": "a".repeat(2_001)})).is_err());

        let frame = definition("iframe").ok_or("iframe")?;
        let clean = clean_options(
            frame,
            &json!({"embedUrl": " https://grafana.lan/d/1?kiosk "}),
        )
        .map_err(|refused| format!("{refused:?}"))?;
        assert_eq!(clean["embedUrl"], json!("https://grafana.lan/d/1?kiosk"));
        for (key, value) in &clean {
            if key.starts_with("allow") {
                assert_eq!(*value, json!(key == "allowScrolling"), "{key}");
            }
        }
        for bad in [
            "javascript:alert(1)",
            "//x.org",
            "data:text/html,x",
            "https://x.org; script-src *",
        ] {
            assert_eq!(
                clean_options(frame, &json!({"embedUrl": bad})),
                Err(vec![OptionRefused::NotAFrameAddress {
                    label: "Address of the page to show"
                }]),
                "{bad}"
            );
        }
        Ok(())
    }

    #[test]
    fn bad_values_are_refused_with_their_label() -> Result<(), Box<dyn std::error::Error>> {
        let clock = definition("clock").ok_or("clock")?;
        let refused = clean_options(
            clock,
            &json!({"showDate": "yes", "customTimeFormat": "%H", "timezone": "Mars/Olympus",
                    "customTitle": "x".repeat(65),
                    "worldClockCities": ["a", "b", "c", "d", "e", "f", "g"]}),
        )
        .err()
        .ok_or("refused")?;
        assert!(refused.contains(&OptionRefused::WrongType {
            label: "Show the date"
        }));
        assert!(refused.contains(&OptionRefused::NotAChoice {
            label: "Time format"
        }));
        assert!(refused.contains(&OptionRefused::UnknownTimeZone { label: "Time zone" }));
        assert!(refused.contains(&OptionRefused::TooLong {
            label: "Title",
            max: 64
        }));
        assert!(
            refused
                .iter()
                .any(|problem| matches!(problem, OptionRefused::TooMany { max: 6, .. }))
        );
        assert_eq!(
            clean_options(clock, &json!([1, 2])),
            Err(vec![OptionRefused::NotAnObject])
        );
        Ok(())
    }

    #[test]
    fn choices_read_as_words() {
        assert_eq!(choice_words("newTab"), "New tab");
        assert_eq!(choice_words("column-reverse"), "Column reverse");
        assert_eq!(choice_words("HH:mm"), "HH:mm");
        assert_eq!(choice_words("h:mm A"), "h:mm A");
    }
}

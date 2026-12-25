//! What the clock and bookmarks items' stored options mean for drawing them
//! (step 48, f161 and 64c). The page draws; this reads the options, so the
//! option names and time patterns stay out of the screens (`tests/screens.rs`
//! looks there for words typed straight in).

use serde_json::{Map, Value};

/// What `text/css` pages are sent as.
pub const CSS_CONTENT_TYPE: &str = "text/css; charset=utf-8";

/// A board's stylesheet differs per visitor (hidden items are left out),
/// so no cache may keep it.
pub const PER_VISITOR_CACHE: &str = "private, no-store";

/// A board's picture, kept by the visitor's own browser for an hour.
pub const PICTURE_CACHE: &str = "private, max-age=3600";

/// The time formats a clock offers, as its options store them (and as the
/// dashboard script reads them). The first is the default.
pub const TIME_FORMATS: &[&str] = &["HH:mm", "HH:mm:ss", "h:mm A", "h:mm:ss A"];

/// At most this many more zones on one clock.
pub const MAX_WORLD_CLOCKS: usize = 6;

fn flag(options: &Map<String, Value>, key: &str, default: bool) -> bool {
    options.get(key).and_then(Value::as_bool).unwrap_or(default)
}

fn word<'a>(options: &'a Map<String, Value>, key: &str) -> &'a str {
    options.get(key).and_then(Value::as_str).unwrap_or("")
}

/// The date under a clock's time: "Thursday, November 26".
pub const CLOCK_DATE: &str = "%A, %B %-d";

/// How one clock is drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clock {
    /// Its own title, when it has one switched on; otherwise the item's.
    pub title: Option<String>,
    /// The zone its main time is in.
    pub zone: String,
    /// One of [`TIME_FORMATS`].
    pub format: &'static str,
    pub with_date: bool,
    /// No zone of its own was chosen: the viewer's browser shows its own
    /// time (as Homarr's clock does); the server writes the site's (#288).
    pub viewer_zone: bool,
    /// More zones, each known to `is_zone`, at most [`MAX_WORLD_CLOCKS`].
    pub others: Vec<String>,
}

/// Reads a clock's options. `site_zone` is used unless another zone is
/// switched on and known; `is_zone` says whether a zone name is known.
pub fn clock(
    options: &Map<String, Value>,
    site_zone: &str,
    is_zone: impl Fn(&str) -> bool,
) -> Clock {
    let title = (flag(options, "customTitleToggle", false)
        && !word(options, "customTitle").is_empty())
    .then(|| word(options, "customTitle").to_string());
    let custom = word(options, "timezone");
    let chosen_zone = flag(options, "useCustomTimezone", false) && is_zone(custom);
    let zone = if chosen_zone {
        custom.to_string()
    } else {
        site_zone.to_string()
    };
    let chosen = word(options, "customTimeFormat");
    let format = TIME_FORMATS
        .iter()
        .copied()
        .find(|known| *known == chosen)
        .unwrap_or(TIME_FORMATS[0]);
    let others = options
        .get("worldClockCities")
        .and_then(Value::as_array)
        .map(|zones| {
            zones
                .iter()
                .filter_map(Value::as_str)
                .filter(|&zone| is_zone(zone))
                .take(MAX_WORLD_CLOCKS)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    Clock {
        title,
        zone,
        format,
        with_date: flag(options, "showDate", true),
        viewer_zone: !chosen_zone,
        others,
    }
}

/// The `strftime` pattern the server writes a clock's time with; the
/// dashboard script writes the same from `format`.
pub fn time_pattern(format: &str, with_date: bool) -> &'static str {
    match (format, with_date) {
        ("HH:mm:ss", false) => "%H:%M:%S",
        ("h:mm A", false) => "%-I:%M %p",
        ("h:mm:ss A", false) => "%-I:%M:%S %p",
        (_, false) => "%H:%M",
        ("HH:mm:ss", true) => "%A, %B %-d, %H:%M:%S",
        ("h:mm A", true) => "%A, %B %-d, %-I:%M %p",
        ("h:mm:ss A", true) => "%A, %B %-d, %-I:%M:%S %p",
        (_, true) => "%A, %B %-d, %H:%M",
    }
}

/// A zone's place name, as people say it: `America/New_York` is New York.
pub fn zone_place(zone: &str) -> String {
    zone.rsplit('/').next().unwrap_or(zone).replace('_', " ")
}

/// One date on a countdown item, as it is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Left {
    pub name: String,
    /// When it comes, in seconds since 1970.
    pub at: i64,
    /// Seconds until then, or `None` once it has passed.
    pub seconds: Option<i64>,
    /// For a yearly one, the time after `at`: an open page goes on to it.
    pub then: Option<i64>,
    /// When the wait began, for the progress bar.
    pub from: Option<i64>,
}

/// Reads a countdown's dates, the next one first and passed ones last. A
/// yearly one is its next time; its date is in `zone`, the site's.
pub fn countdown(
    options: &Map<String, Value>,
    now: jiff::Timestamp,
    zone: &jiff::tz::TimeZone,
) -> Vec<Left> {
    let mut all: Vec<Left> = options
        .get("events")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter_map(super::widgets::event_parts)
        .filter_map(|event| {
            let at = next_time(&event, now, zone)?;
            let seconds = at.as_second().saturating_sub(now.as_second());
            let then = event
                .yearly
                .then(|| next_time(&event, at, zone))
                .flatten()
                .map(|then| then.as_second());
            let from = event
                .from
                .and_then(|from| from.to_zoned_datetime(zone.clone()).ok())
                .map(|from| from.timestamp().as_second());
            Some(Left {
                then,
                from,
                name: event.name,
                at: at.as_second(),
                seconds: (seconds > 0).then_some(seconds),
            })
        })
        .collect();
    all.sort_by_key(|left| (left.seconds.is_none(), left.at));
    all
}

/// When an event comes next. 29 February is 28 February in other years.
fn next_time(
    event: &super::widgets::Event,
    now: jiff::Timestamp,
    zone: &jiff::tz::TimeZone,
) -> Option<jiff::Timestamp> {
    let on = |at: jiff::civil::DateTime| {
        at.to_zoned_datetime(zone.clone())
            .ok()
            .map(|at| at.timestamp())
    };
    let first = on(event.at)?;
    if !event.yearly || first > now {
        return Some(first);
    }
    let years = now
        .to_zoned_datetime(zone.clone())
        .year()
        .checked_sub(event.at.year())?;
    (years..=years.saturating_add(1)).find_map(|years| {
        let at = event
            .at
            .checked_add(jiff::Span::new().try_years(years).ok()?)
            .ok()?;
        on(at).filter(|at| *at > now)
    })
}

/// Whether a countdown shows seconds.
pub fn countdown_seconds(options: &Map<String, Value>) -> bool {
    flag(options, "showSeconds", false)
}

/// The time left put into `words`, which has `{d}`, `{h}`, `{m}` and maybe
/// `{s}`. The dashboard script fills the same words in as it ticks.
pub fn time_left(words: &str, seconds: i64) -> String {
    words
        .replace("{d}", &(seconds / 86_400).to_string())
        .replace("{h}", &(seconds / 3_600 % 24).to_string())
        .replace("{m}", &(seconds / 60 % 60).to_string())
        .replace("{s}", &(seconds % 60).to_string())
}

/// What a timer item's script needs, in seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timer {
    pub pomodoro: bool,
    /// A plain timer's length, or a focus time's.
    pub first: i64,
    pub short_break: i64,
    pub long_break: i64,
    /// Focus times before a long break.
    pub sessions: i64,
    pub auto_breaks: bool,
    pub auto_focus: bool,
}

/// Reads a timer's options.
pub fn timer(options: &Map<String, Value>) -> Timer {
    let number = |key: &str, default: i64| {
        options
            .get(key)
            .and_then(Value::as_i64)
            .filter(|number| (1..=1440).contains(number))
            .unwrap_or(default)
    };
    let pomodoro = word(options, "mode") != "timer";
    let first = if pomodoro {
        number("focusMinutes", 25)
    } else {
        number("timerMinutes", 10)
    };
    Timer {
        pomodoro,
        first: first * 60,
        short_break: number("shortBreakMinutes", 5) * 60,
        long_break: number("longBreakMinutes", 15) * 60,
        sessions: number("sessionsBeforeLongBreak", 4),
        auto_breaks: flag(options, "autoStartBreaks", false),
        auto_focus: flag(options, "autoStartFocus", false),
    }
}

/// A timer's time as `25:00`, or `1:30:00` from an hour up. The dashboard
/// script writes it the same way.
pub fn timer_time(seconds: i64) -> String {
    let (hours, minutes, seconds) = (seconds / 3_600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

/// How one bookmarks item is drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bookmarks {
    /// Its own title, when it has one; otherwise the item's.
    pub title: Option<String>,
    /// The stylesheet class for a grid, a column or a row.
    pub layout_class: &'static str,
    pub new_tab: bool,
    pub show_host: bool,
}

/// Reads a bookmarks item's options.
pub fn bookmarks(options: &Map<String, Value>) -> Bookmarks {
    let title = word(options, "title");
    Bookmarks {
        title: (!title.is_empty()).then(|| title.to_string()),
        layout_class: match word(options, "layout") {
            "column" => "bookmarks-column",
            "row" => "bookmarks-row",
            _ => "bookmarks-grid",
        },
        new_tab: flag(options, "openNewTab", true),
        show_host: !flag(options, "hideHostname", false),
    }
}

/// How one app or link item is drawn (Homarr's app options).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppFace {
    /// Opens in a new tab or window. A page cannot size a window, so
    /// "new window" is a new tab too.
    pub new_tab: bool,
    /// Its name is shown; when off it stays for screen readers.
    pub show_title: bool,
    /// Its up or down light is shown.
    pub show_status: bool,
    /// How its one-line description is drawn (#528).
    pub description: DescriptionMode,
}

/// Homarr's `descriptionDisplayMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DescriptionMode {
    /// Under the name, where the card has room.
    Normal,
    /// Only in the link's title, when pointed at.
    Tooltip,
    Hidden,
}

/// What the link's title says when pointed at: its name, and its description
/// after it when the item shows the description as a tooltip.
pub fn hover_title(title: &str, description: &str, mode: DescriptionMode) -> String {
    if mode == DescriptionMode::Tooltip && !description.is_empty() {
        [title, ": ", description].concat()
    } else {
        title.to_string()
    }
}

/// Reads an app or link item's options. Items made before these options
/// existed have none, and keep their old look: a new tab, name and light.
pub fn app_face(options: &Map<String, Value>) -> AppFace {
    AppFace {
        new_tab: word(options, "openIn") != "currentTab",
        show_title: flag(options, "showTitle", true),
        show_status: flag(options, "pingEnabled", true),
        // No choice made (an import or an older item): a description that
        // is there is shown.
        description: match word(options, "descriptionDisplayMode") {
            "hidden" => DescriptionMode::Hidden,
            "tooltip" => DescriptionMode::Tooltip,
            _ => DescriptionMode::Normal,
        },
    }
}

/// Whether a notebook's boxes can be ticked outside edit mode.
pub fn note_ticking(options: &Map<String, Value>) -> bool {
    flag(options, "allowReadOnlyCheck", true)
}

/// How one frame item is drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub address: String,
    /// The one place its board's content policy lets it load from.
    pub origin: String,
    /// The `sandbox` attribute: never anything that could move the whole
    /// page somewhere else.
    pub sandbox: &'static str,
    /// The `allow` attribute.
    pub allow: String,
    pub scrolling: bool,
}

const SANDBOX: &str = "allow-scripts allow-same-origin allow-forms allow-popups \
                       allow-popups-to-escape-sandbox allow-downloads";
const SANDBOX_MODALS: &str = "allow-scripts allow-same-origin allow-forms allow-popups \
                              allow-popups-to-escape-sandbox allow-downloads allow-modals";

/// Reads a frame's options; `None` while it has no address it can show.
pub fn frame(options: &Map<String, Value>) -> Option<Frame> {
    let address = word(options, "embedUrl");
    let origin = frame_origin(address)?;
    let allow: Vec<&str> = [
        ("allowFullScreen", "fullscreen"),
        ("allowAutoPlay", "autoplay"),
        ("allowPayment", "payment"),
        ("allowMicrophone", "microphone"),
        ("allowCamera", "camera"),
        ("allowGeolocation", "geolocation"),
    ]
    .into_iter()
    // Each is off for the frame unless it was switched on.
    .filter(|(key, _)| flag(options, key, false))
    .map(|(_, feature)| feature)
    .collect();
    Some(Frame {
        address: address.to_string(),
        origin,
        sandbox: if flag(options, "allowModals", false) {
            SANDBOX_MODALS
        } else {
            SANDBOX
        },
        allow: allow.join("; "),
        scrolling: flag(options, "allowScrolling", true),
    })
}

/// The scheme, machine and port of a web address, as a content policy names
/// them: `https://grafana.lan:3000`. `None` for anything else. Only plain
/// characters, so nothing typed can end the policy's list or add to it.
pub fn frame_origin(address: &str) -> Option<String> {
    crate::dashboards::check_address(address).ok()?;
    let (scheme, rest) = address.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let host = rest.split(['/', '?', '#']).next()?.to_ascii_lowercase();
    let plain = !host.is_empty()
        && host
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b".-_:[]".contains(&byte));
    (plain && matches!(scheme.as_str(), "http" | "https")).then(|| format!("{scheme}://{host}"))
}

/// How one video item is drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Video {
    pub address: String,
    /// The one place its board's content policy lets it load from.
    pub origin: String,
    pub autoplay: bool,
    pub muted: bool,
    pub controls: bool,
}

/// Reads a video item's options; `None` while it has no address it can
/// play. Homarr's defaults: no autoplay, muted, no controls. A browser
/// only autoplays a muted video, so autoplay with sound is not offered.
pub fn video(options: &Map<String, Value>) -> Option<Video> {
    let address = word(options, "feedUrl");
    let origin = frame_origin(address)?;
    Some(Video {
        address: address.to_string(),
        origin,
        autoplay: flag(options, "hasAutoPlay", false),
        muted: flag(options, "isMuted", true),
        controls: flag(options, "hasControls", false),
    })
}

/// The most places one board's frames may load from.
pub const MAX_FRAME_ORIGINS: usize = 50;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_video_needs_a_plain_web_address_and_defaults_to_quiet() -> Result<(), &'static str> {
        assert_eq!(video(&map(json!({}))), None);
        assert_eq!(video(&map(json!({"feedUrl": "javascript:1"}))), None);
        let plain = video(&map(json!({"feedUrl": "https://Cam.lan:8080/a.mp4"})));
        let plain = plain.ok_or("a plain address plays")?;
        assert_eq!(plain.origin, "https://cam.lan:8080");
        assert!(!plain.autoplay && plain.muted && !plain.controls);
        Ok(())
    }

    #[test]
    fn an_app_item_keeps_its_old_look_until_told_otherwise() {
        let old = app_face(&map(json!({})));
        assert!(old.new_tab && old.show_title && old.show_status);
        let changed = app_face(&map(
            json!({"openIn": "currentTab", "showTitle": false, "pingEnabled": false}),
        ));
        assert!(!changed.new_tab && !changed.show_title && !changed.show_status);
        assert!(app_face(&map(json!({"openIn": "newWindow"}))).new_tab);
    }

    fn map(value: Value) -> Map<String, Value> {
        match value {
            Value::Object(map) => map,
            _ => Map::new(),
        }
    }

    fn known(zone: &str) -> bool {
        matches!(zone, "Asia/Tokyo" | "America/New_York" | "UTC")
    }

    #[test]
    fn a_clock_falls_back_to_the_site_and_its_defaults() {
        let plain = clock(&map(json!({})), "UTC", known);
        assert_eq!(plain.title, None);
        assert_eq!(plain.zone, "UTC");
        assert_eq!(plain.format, "HH:mm");
        assert!(plain.with_date);
        assert!(plain.others.is_empty());
        assert!(plain.viewer_zone, "no zone of its own: the viewer's (#288)");

        let odd = clock(
            &map(json!({"useCustomTimezone": true, "timezone": "Mars/Base",
                    "customTimeFormat": "<b>", "customTitle": "Kitchen"})),
            "UTC",
            known,
        );
        assert_eq!(odd.zone, "UTC", "an unknown zone is never used");
        assert!(odd.viewer_zone, "nor does it stop the viewer's zone");
        assert_eq!(odd.format, "HH:mm", "an unknown format is never used");
        assert_eq!(odd.title, None, "a title of its own needs its switch");
    }

    #[test]
    fn a_clock_uses_what_it_was_given() {
        let set = clock(
            &map(json!({"useCustomTimezone": true, "timezone": "Asia/Tokyo",
                    "customTimeFormat": "h:mm A", "showDate": false,
                    "customTitleToggle": true, "customTitle": "Tokyo office",
                    "worldClockCities": ["America/New_York", "Nowhere", 3,
                                         "UTC", "UTC", "UTC", "UTC", "UTC", "UTC"]})),
            "UTC",
            known,
        );
        assert_eq!(set.title.as_deref(), Some("Tokyo office"));
        assert_eq!(set.zone, "Asia/Tokyo");
        assert!(!set.viewer_zone, "a chosen zone is everyone's");
        assert_eq!(set.format, "h:mm A");
        assert!(!set.with_date);
        assert_eq!(set.others.len(), MAX_WORLD_CLOCKS);
        assert_eq!(set.others[0], "America/New_York");
        assert_eq!(time_pattern(set.format, set.with_date), "%-I:%M %p");
        assert_eq!(zone_place("America/New_York"), "New York");
        assert_eq!(zone_place("UTC"), "UTC");
    }

    #[test]
    fn a_frame_gets_only_what_was_switched_on() -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(frame(&map(json!({}))), None);
        let plain = frame(&map(json!({"embedUrl": "http://Pi.lan:3000/d?x=1"}))).ok_or("frame")?;
        assert_eq!(plain.origin, "http://pi.lan:3000");
        assert_eq!(plain.allow, "");
        assert!(plain.scrolling);
        let all = frame(&map(
            json!({"embedUrl": "https://x.org", "allowFullScreen": true,
            "allowCamera": true, "allowModals": true, "allowScrolling": false}),
        ))
        .ok_or("frame")?;
        assert_eq!(all.allow, "fullscreen; camera");
        assert!(all.sandbox.contains("allow-modals"));
        assert!(!all.scrolling);
        for frame in [plain, all] {
            assert!(
                !frame.sandbox.contains("top-navigation"),
                "{}",
                frame.sandbox
            );
        }
        Ok(())
    }

    #[test]
    fn a_frame_origin_is_plain_or_nothing() {
        assert_eq!(
            frame_origin("HTTPS://Grafana.lan/a;b").as_deref(),
            Some("https://grafana.lan")
        );
        assert_eq!(
            frame_origin("http://[fd00::1]:8080/x").as_deref(),
            Some("http://[fd00::1]:8080")
        );
        for bad in [
            "",
            "grafana.lan",
            "ftp://x.org",
            "javascript:alert(1)",
            "https://*.x.org",
            "https://x.org;script-src",
            "https://x.org,y.org",
            "https://x.org'",
            "https://a@x.org",
            "https://x.org\\evil.org",
            "https://b\u{fc}cher.example",
            "https://x.org y.org",
        ] {
            assert_eq!(frame_origin(bad), None, "{bad}");
        }
    }

    #[test]
    fn countdowns_put_the_next_first_and_repeat_yearly() -> Result<(), Box<dyn std::error::Error>> {
        let zone = jiff::tz::TimeZone::UTC;
        let now: jiff::Timestamp = "2026-11-25T12:00:00Z".parse()?;
        let events = json!({"events": ["Gone | 2026-11-01", "Later | 2027-01-01",
                    "Soon | 2026-11-26 13:01", "Birthday | 1990-03-04 | yearly",
                    "Today | 2020-11-25 13:00 | yearly", "bad"]});
        let left = countdown(&map(events), now, &zone);
        let names: Vec<&str> = left.iter().map(|one| one.name.as_str()).collect();
        assert_eq!(names, ["Today", "Soon", "Later", "Birthday", "Gone"]);
        assert_eq!(left[0].seconds, Some(3_600));
        assert_eq!(left[4].seconds, None, "passed, and not yearly");
        let birthday: jiff::Timestamp = "2027-03-04T00:00:00Z".parse()?;
        assert_eq!(left[3].at, birthday.as_second());
        let after: jiff::Timestamp = "2028-03-04T00:00:00Z".parse()?;
        assert_eq!(left[3].then, Some(after.as_second()));
        assert_eq!(left[1].then, None, "not yearly");
        assert_eq!(
            time_left("{d} d {h} h {m} min {s} s", left[1].seconds.ok_or("soon")?),
            "1 d 1 h 1 min 0 s"
        );
        assert!(!countdown_seconds(&map(json!({}))));
        assert!(countdown_seconds(&map(json!({"showSeconds": true}))));
        Ok(())
    }

    #[test]
    fn a_yearly_countdown_on_a_leap_day_still_comes_every_year()
    -> Result<(), Box<dyn std::error::Error>> {
        let zone = jiff::tz::TimeZone::UTC;
        let now: jiff::Timestamp = "2026-11-25T12:00:00Z".parse()?;
        let leap = json!({"events": ["Leap | 2024-02-29 | yearly"]});
        let left = countdown(&map(leap), now, &zone);
        let next: jiff::Timestamp = "2027-02-28T00:00:00Z".parse()?;
        assert_eq!(left.first().map(|one| one.at), Some(next.as_second()));
        Ok(())
    }

    #[test]
    fn a_timer_reads_its_lengths_and_ignores_odd_ones() {
        let plain = timer(&map(json!({})));
        assert!(plain.pomodoro);
        assert_eq!((plain.first, plain.sessions), (1_500, 4));
        assert!(!plain.auto_breaks && !plain.auto_focus);
        let set = timer(&map(json!({"mode": "timer", "timerMinutes": 90,
                    "shortBreakMinutes": -3, "longBreakMinutes": 99999})));
        assert!(!set.pomodoro);
        assert_eq!(
            (set.first, set.short_break, set.long_break),
            (5_400, 300, 900)
        );
        assert_eq!(timer_time(set.first), "1:30:00");
        assert_eq!(timer_time(65), "01:05");
    }

    #[test]
    fn bookmarks_read_their_layout_and_switches() {
        let plain = bookmarks(&map(json!({})));
        assert_eq!(plain.title, None);
        assert_eq!(plain.layout_class, "bookmarks-grid");
        assert!(plain.new_tab && plain.show_host);
        let set = bookmarks(&map(json!({"title": "Media", "layout": "row",
                                    "openNewTab": false, "hideHostname": true})));
        assert_eq!(set.title.as_deref(), Some("Media"));
        assert_eq!(set.layout_class, "bookmarks-row");
        assert!(!set.new_tab && !set.show_host);
    }
}
